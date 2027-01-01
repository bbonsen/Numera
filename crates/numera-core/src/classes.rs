//! `classdef`: user classes.
//!
//! A value class's object is a struct array whose `class` is the class name: its fields
//! are the stored properties, it is copied like any value, and `p(3) = Point(…)`, `[p.x]`
//! and `p(2).x = 1` work on arrays of them. A handle class (`classdef Name < handle`)
//! gives a shared [`HandleObj`]: every copy sees a change.
//!
//! Supported: `properties` blocks with defaults, `Constant` and `Dependent` properties,
//! validation (`x (1,3) double {mustBePositive}`), `GetAccess`/`SetAccess`/`Access`
//! (`private`, `protected`, `immutable`), `get.x`/`set.x` methods; `methods` blocks with
//! the constructor (its output starts out as the object with its defaults), `Static`
//! and `Access` attributes, `obj.m(args)` and `m(obj, args)`, a `disp` method, operators
//! through `plus`, `minus`, `mtimes`, `eq`, … methods; inheritance from one user class,
//! with `obj@Super(args)` in a constructor and `m@Super(obj, args)` in a method (a
//! constructor that does not call its superclass's constructor has it called with no
//! arguments first; a class without a constructor passes its arguments to the nearest
//! one above it); `@Name` class folders, with methods in their own files; enumerations;
//! arrays of handle objects (a struct array tagged with the class, one handle per
//! element in a hidden field); `events`, `notify`, `addlistener`/`listener`; several user
//! superclasses; objects saved in MAT files ([`Interpreter::saved_form`],
//! [`Interpreter::restored_form`], with `saveobj`/`loadobj`); property events
//! (`SetObservable`/`GetObservable`); `delete` and `isvalid`; `copy` for
//! `matlab.mixin.Copyable`; `Hidden` properties; abstract classes; `dynamicprops` and
//! `addprop`; `metaclass`. Not yet: `?Name`, `findobj`/`findprop`, `Sealed`.

use crate::ast::{BinOp, ClassDef, Expr, FuncDef, PropDef, UnOp, Visibility};
use crate::containers::{struct_val, summary, StructArray};
use crate::error::{Error, Result};
use crate::handles::{handle_val, Handle, Object, ObjRef};
use crate::ast::Access;
use crate::interp::{Interpreter, LocalFunctions};
use crate::search_path::{Origin, Unit};
use crate::value::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

/// A class ready to use: its definition, where it came from, and the functions its
/// methods can call by name (its methods and the file's local functions).
pub(crate) struct ClassInfo {
    pub def: Rc<ClassDef>,
    pub origin: Option<Rc<Origin>>,
    pub scope: LocalFunctions,
    /// The user classes this one is derived from (`classdef C < A & B`), in order.
    pub parents: Vec<Rc<ClassInfo>>,
    pub handle: bool,
    /// Defined in a classdef file (found again on the path each time it is used).
    pub from_file: bool,
    /// Methods in their own files in the class's `@Name` folder, with their files.
    extra: Vec<(Rc<FuncDef>, Rc<Origin>)>,
    /// Some property of this class or one above has a get or set method, validation,
    /// restricted access or is `Dependent`: reading and setting properties go through
    /// [`Interpreter::object_get`] and [`Interpreter::object_set`].
    guarded: bool,
    /// For each parent: the constructor calls that class's constructor itself (`obj@A(…)`).
    calls_super: Vec<bool>,
}

impl ClassInfo {
    fn methods(&self) -> impl Iterator<Item = &Rc<FuncDef>> {
        self.def.methods.iter().chain(self.extra.iter().map(|e| &e.0).filter(|f| !self.def.declared_static.contains(&f.name)))
    }
    fn statics(&self) -> impl Iterator<Item = &Rc<FuncDef>> {
        self.def.statics.iter().chain(self.extra.iter().map(|e| &e.0).filter(|f| self.def.declared_static.contains(&f.name)))
    }
    /// The ordinary method `name` of this class or the nearest class above it.
    pub(crate) fn method(self: &Rc<Self>, name: &str) -> Option<(Rc<FuncDef>, Rc<ClassInfo>)> {
        if name != self.def.name {
            if let Some(f) = self.methods().find(|f| f.name == name) {
                return Some((f.clone(), self.clone()));
            }
        }
        self.parents.iter().find_map(|p| p.method(name))
    }
    /// The abstract methods of this class and those above it that no class defines.
    fn abstract_missing(self: &Rc<Self>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in self.lineage() {
            for n in &c.def.abstract_methods {
                if self.method(n).is_none() && self.static_method(n).is_none() && !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }
    /// Does this class or one above it name `sup` after `<` (a built-in class such as
    /// `matlab.mixin.Copyable`)?
    fn derives_from(self: &Rc<Self>, sup: &str) -> bool {
        self.lineage().iter().any(|c| c.def.supers.iter().any(|s| s == sup))
    }
    fn static_method(self: &Rc<Self>, name: &str) -> Option<(Rc<FuncDef>, Rc<ClassInfo>)> {
        match self.statics().find(|f| f.name == name) {
            Some(f) => Some((f.clone(), self.clone())),
            None => self.parents.iter().find_map(|p| p.static_method(name)),
        }
    }
    fn constructor(&self) -> Option<Rc<FuncDef>> {
        self.methods().find(|f| f.name == self.def.name).cloned()
    }
    /// The file a method came from (its own file for a method in the class folder).
    fn origin_of(&self, f: &Rc<FuncDef>) -> Option<Rc<Origin>> {
        match self.extra.iter().find(|e| Rc::ptr_eq(&e.0, f)) {
            Some(e) => Some(e.1.clone()),
            None => self.origin.clone(),
        }
    }
    /// This class and every class above it.
    fn lineage(self: &Rc<Self>) -> Vec<Rc<ClassInfo>> {
        // depth first, each class once
        let mut out: Vec<Rc<ClassInfo>> = Vec::new();
        let mut todo = vec![self.clone()];
        while let Some(c) = todo.pop() {
            if out.iter().any(|o| o.def.name == c.def.name) {
                continue;
            }
            todo.extend(c.parents.iter().rev().cloned());
            out.push(c);
        }
        out
    }
    /// Every class above this one and then this one, each before the classes derived from
    /// it, left to right (`C < A & B`: A's, B's, C's): the order properties are listed in.
    fn ancestry(self: &Rc<Self>) -> Vec<Rc<ClassInfo>> {
        let mut out: Vec<Rc<ClassInfo>> = Vec::new();
        fn visit(c: &Rc<ClassInfo>, out: &mut Vec<Rc<ClassInfo>>) {
            for p in &c.parents {
                visit(p, out);
            }
            if !out.iter().any(|o| o.def.name == c.def.name) {
                out.push(c.clone());
            }
        }
        visit(self, &mut out);
        out
    }
    fn is_a(self: &Rc<Self>, name: &str) -> bool {
        (name == "handle" && self.handle) || self.lineage().iter().any(|c| c.def.name == name)
    }
    /// The class that declares property `name` (this one or one above), and its index there.
    fn prop(self: &Rc<Self>, name: &str) -> Option<(Rc<ClassInfo>, usize)> {
        self.lineage().into_iter().find_map(|c| c.def.props.iter().position(|p| p.name == name).map(|k| (c, k)))
    }
    fn constant(self: &Rc<Self>, it: &mut Interpreter, name: &str) -> Option<Result<Value>> {
        for c in self.lineage() {
            if let Some(p) = c.def.props.iter().find(|p| p.constant && p.name == name) {
                return Some(match &p.default {
                    Some(e) => in_origin(it, &c, |it| it.eval_expr(e)),
                    None => Ok(crate::containers::empty()),
                });
            }
        }
        None
    }
    fn method_names(self: &Rc<Self>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in self.lineage() {
            for f in c.methods().chain(c.statics()) {
                // get.x and set.x are not called by name
                if !out.contains(&f.name) && !f.name.contains('.') {
                    out.push(f.name.clone());
                }
            }
        }
        out
    }
    /// Who may call method `name` of this class (declared here).
    fn method_access(&self, name: &str) -> Visibility {
        self.def.method_access.iter().find(|(n, _)| n == name).map(|a| a.1).unwrap_or_default()
    }
}

/// A property has a size, class or validator functions to check.
fn validated(p: &PropDef) -> bool {
    p.size.is_some() || p.class.is_some() || !p.validators.is_empty()
}

/// Run `f` with the class file's text as the source of error lines.
fn in_origin<T>(it: &mut Interpreter, c: &ClassInfo, f: impl FnOnce(&mut Interpreter) -> Result<T>) -> Result<T> {
    match &c.origin {
        Some(o) => it.with_origin(o.clone(), f),
        None => f(it),
    }
}

/// The class method running now: the class that defines it, and whether it is the
/// constructor or a property's get or set method (which read and write the stored
/// value directly).
pub(crate) struct MethodCtx {
    class: Rc<ClassInfo>,
    /// The constructor's output variable, when this is a constructor.
    ctor_out: Option<String>,
    /// `get.x` or `set.x`: the property.
    accessor: Option<String>,
}

impl MethodCtx {
    /// The context of a user function called from this method: the class that defines
    /// it when it is a method of this class or one above (`helper(obj)`), else none.
    pub(crate) fn for_call(&self, f: &Rc<FuncDef>) -> Option<Rc<MethodCtx>> {
        let owner = self.class.lineage().into_iter().find(|c| c.methods().chain(c.statics()).any(|m| Rc::ptr_eq(m, f)))?;
        Some(Rc::new(MethodCtx { class: owner, ctor_out: None, accessor: None }))
    }
}

fn access_word(v: Visibility) -> &'static str {
    match v {
        Visibility::Private => "private",
        Visibility::Protected => "protected",
        Visibility::Immutable => "immutable (set only in the constructor)",
        Visibility::Public => "public",
    }
}

/// The object of a handle class: its properties, shared by every copy of the handle.
#[derive(Debug)]
pub(crate) struct HandleObj {
    class: &'static str,
    props: RefCell<StructArray>,
    /// The listeners `addlistener` attached, for `notify`.
    listeners: RefCell<Vec<Rc<ListenerObj>>>,
    /// Set by `delete(obj)`: the object can no longer be used.
    deleted: std::cell::Cell<bool>,
}

impl HandleObj {
    fn new(class: &'static str, props: StructArray) -> HandleObj {
        HandleObj { class, props: RefCell::new(props), listeners: RefCell::new(Vec::new()), deleted: std::cell::Cell::new(false) }
    }
}

/// A listener: what `addlistener(obj, "Event", @callback)` gives back. `notify` calls the
/// callback with the source object and the event data while `Enabled` is true;
/// `delete(lh)` detaches it.
#[derive(Debug)]
pub(crate) struct ListenerObj {
    event: String,
    /// For `PreSet`/`PostSet`/`PreGet`/`PostGet`: the properties it listens to (empty for
    /// other events).
    properties: Vec<String>,
    callback: Value,
    enabled: std::cell::Cell<bool>,
    /// Set by `delete(lh)` and by deleting its object.
    ended: std::cell::Cell<bool>,
    /// The objects it listens to (`addlistener(objs, …)` on an object array gives one
    /// listener for all of them).
    sources: Vec<std::rc::Weak<dyn Object>>,
}

impl ListenerObj {
    /// Whether any of its objects is still there and not deleted.
    fn has_live_source(&self) -> bool {
        self.sources.iter().filter_map(std::rc::Weak::upgrade).any(|o| o.as_any().downcast_ref::<HandleObj>().is_none_or(|h| !h.deleted.get()))
    }
}

impl Object for ListenerObj {
    fn class(&self) -> &'static str {
        "event.listener"
    }
    fn display(&self, name: &str) -> String {
        let mut out = if name.is_empty() { String::new() } else { format!("{name} =\n") };
        let objs = if self.sources.len() > 1 { format!(" on {} objects", self.sources.len()) } else { String::new() };
        match self.properties.as_slice() {
            [] => out.push_str(&format!("  listener for event `{}`{objs} (Enabled: {})\n", self.event, self.enabled.get())),
            [p] => out.push_str(&format!("  listener for `{}` of property `{p}`{objs} (Enabled: {})\n", self.event, self.enabled.get())),
            ps => out.push_str(&format!("  listener for `{}` of properties {}{objs} (Enabled: {})\n", self.event, ps.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", "), self.enabled.get())),
        }
        out
    }
    fn describe(&self) -> String {
        "1×1 event.listener".into()
    }
    fn property(&self, name: &str) -> Option<Value> {
        Some(match name {
            "EventName" => Value::Char(self.event.clone()),
            "Enabled" => Value::boolean(self.enabled.get()),
            "Callback" => self.callback.clone(),
            "Source" => {
                let objs: Vec<Value> = self.sources.iter().filter_map(std::rc::Weak::upgrade).map(|o| handle_val(Handle::Object(ObjRef(o)))).collect();
                match objs.len() {
                    0 => crate::containers::empty(),
                    1 => objs.into_iter().next().unwrap_or_else(crate::containers::empty),
                    _ => crate::containers::cell_val(crate::containers::CellArray::column(objs)),
                }
            }
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        match name {
            "Enabled" => Some(v.to_matrix().map(|m| self.enabled.set(m.data.first().is_some_and(|&x| x != 0.0)))),
            _ => Some(Err(Error::msg(format!("A listener's `{name}` cannot be set")).hint("only Enabled can be changed"))),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Object for HandleObj {
    fn class(&self) -> &'static str {
        self.class
    }
    fn display(&self, name: &str) -> String {
        if self.deleted.get() {
            let head = if name.is_empty() { String::new() } else { format!("{name} =\n") };
            return format!("{head}  handle to deleted {}\n", self.class);
        }
        object_text(name, self.class, &self.props.borrow())
    }
    fn describe(&self) -> String {
        format!("1×1 {}", self.class)
    }
    fn property(&self, name: &str) -> Option<Value> {
        self.props.borrow().get(0, name).cloned()
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        if self.deleted.get() {
            return Some(Err(deleted_error(self.class)));
        }
        let mut p = self.props.borrow_mut();
        Some(match p.field_index(name) {
            Some(f) => {
                p.elems[0][f] = v.clone();
                Ok(())
            }
            None => Err(unknown_property(self.class, name)),
        })
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A class name with a static lifetime, for [`Object::class`]: each name is kept once.
fn intern(name: &str) -> &'static str {
    thread_local! {
        static NAMES: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(&s) = n.get(name) {
            return s;
        }
        let s: &'static str = Box::leak(name.to_string().into_boxed_str());
        n.insert(s);
        s
    })
}

/// What an object shows: `p =`, then `Point with properties:` and one line each.
pub(crate) fn object_text(name: &str, class: &str, props: &StructArray) -> String {
    let mut out = if name.is_empty() { String::new() } else { format!("{name} =\n") };
    if let Some(k) = props.field_index(MEMBER) {
        // an enumeration member, or an array of them
        let dims = crate::containers::dims_text(&props.dims());
        out.push_str(&if props.numel() == 1 { format!("  {class} enumeration\n\n") } else { format!("  {dims} {class} enumeration array\n\n") });
        for e in &props.elems {
            out.push_str(&format!("    {}\n", e[k].text().unwrap_or_default()));
        }
        return out;
    }
    if props.numel() != 1 || props.field_index(HANDLE).is_some() {
        out.push_str(&format!("  {} {class} array with properties:\n\n", crate::containers::dims_text(&props.dims())));
        // an array of handles: the first object's properties
        let names = match props.field_index(HANDLE).and_then(|k| props.elems.first().map(|e| props_of(&e[k]))) {
            Some(p) => p.fields,
            None => props.fields.clone(),
        };
        for f in &names {
            out.push_str(&format!("    {f}\n"));
        }
        return out;
    }
    out.push_str(&format!("  {class} with properties:\n"));
    let w = props.fields.iter().map(|f| f.chars().count()).max().unwrap_or(0);
    if let Some(e) = props.elems.first() {
        for (f, v) in props.fields.iter().zip(e).filter(|(f, _)| *f != MEMBER) {
            out.push_str(&format!("    {f:>w$}: {}\n", summary(v)));
        }
    }
    out
}

fn unknown_property(class: &str, name: &str) -> Error {
    Error::msg(format!("Unrecognized property `{name}` for class `{class}`")).hint("declare it in a properties block of the classdef")
}

thread_local! {
    /// The (object, property) pairs whose property-event listeners are running now.
    static FIRING: RefCell<Vec<(usize, String)>> = const { RefCell::new(Vec::new()) };
}

fn deleted_error(class: &str) -> Error {
    Error::msg(format!("Invalid or deleted object of class `{class}`")).hint("delete(obj) ended it; isvalid(obj) tells whether an object can still be used")
}

/// Is `v` (or an element of it) a handle object that `delete` ended?
fn deleted_in(v: &Value) -> Option<&'static str> {
    let one = |h: &Value| handle_obj(h).and_then(|o| o.as_any().downcast_ref::<HandleObj>().filter(|h| h.deleted.get()).map(|h| h.class));
    match handle_elems(v) {
        Some(hs) => hs.iter().find_map(one),
        None => one(v),
    }
}

/// The handle object in `v`, if it is one of a user class.
fn handle_obj(v: &Value) -> Option<Rc<dyn Object>> {
    let Value::Handle(h) = v else { return None };
    let Handle::Object(o) = &*h.borrow() else { return None };
    o.0.as_any().downcast_ref::<HandleObj>().map(|_| o.0.clone())
}

/// The class of an object of a user class, or None for any other value.
pub(crate) fn class_of(v: &Value) -> Option<String> {
    match v {
        Value::Struct(s) => s.class.as_deref().map(str::to_string),
        Value::Handle(_) => handle_obj(v).map(|o| o.class().to_string()),
        _ => None,
    }
}

/// Is `v` an object of a user class? (Cheap: called on every argument of a call.)
pub(crate) fn is_object(v: &Value) -> bool {
    match v {
        Value::Struct(s) => s.class.is_some(),
        Value::Handle(_) => handle_obj(v).is_some(),
        _ => false,
    }
}

/// The hidden field that holds an enumeration member's name.
const MEMBER: &str = "#member";

/// A property's stored value.
fn stored(obj: &Value, name: &str) -> Option<Value> {
    match obj {
        Value::Struct(st) => st.get(0, name).cloned(),
        _ => handle_obj(obj).and_then(|o| o.property(name)),
    }
}

impl Interpreter {
    /// Make `def` usable: `Name(args)` constructs, methods dispatch on its objects.
    pub(crate) fn define_class(&mut self, def: &Rc<ClassDef>, origin: Option<Rc<Origin>>, locals: Option<&HashMap<String, Rc<FuncDef>>>, from_file: bool) -> Result<Rc<ClassInfo>> {
        self.define_class_with(def, origin, locals, from_file, Vec::new())
    }

    fn define_class_with(
        &mut self,
        def: &Rc<ClassDef>,
        origin: Option<Rc<Origin>>,
        locals: Option<&HashMap<String, Rc<FuncDef>>>,
        from_file: bool,
        extra: Vec<(Rc<FuncDef>, Rc<Origin>)>,
    ) -> Result<Rc<ClassInfo>> {
        if let Some(c) = self.classes.get(&def.name) {
            if Rc::ptr_eq(&c.def, def) {
                return Ok(c.clone());
            }
        }
        let mut parents: Vec<Rc<ClassInfo>> = Vec::new();
        let mut handle = false;
        for s in &def.supers {
            match s.as_str() {
                "handle" => handle = true,
                // mixins that change nothing here
                "matlab.mixin.Copyable" | "matlab.mixin.CustomDisplay" | "matlab.mixin.SetGet" => handle = true,
                // addprop(obj, "name") adds properties to its objects
                "dynamicprops" => handle = true,
                // event data: a handle class with EventName and Source (set by notify)
                "event.EventData" => handle = true,
                other => {
                    let p = self.class_info(other)?.ok_or_else(|| Error::msg(format!("{}: superclass `{other}` is not defined", def.name)))?;
                    if p.def.sealed {
                        return Err(Error::msg(format!("`{}` cannot derive from `{other}`: that class is Sealed", def.name)));
                    }
                    let own = def.methods.iter().map(|f| f.name.as_str()).chain(extra.iter().map(|e| e.0.name.as_str()));
                    for m in own {
                        if let Some(c) = p.lineage().into_iter().find(|c| c.def.sealed_methods.iter().any(|s| s == m)) {
                            return Err(Error::msg(format!("`{}` cannot redefine the method `{m}`: it is Sealed in `{}`", def.name, c.def.name)));
                        }
                    }
                    handle |= p.handle;
                    parents.push(p);
                }
            }
        }
        let mut scope: HashMap<String, Rc<FuncDef>> = locals.cloned().unwrap_or_default();
        // the constructor is not in the scope: `Name(…)` in a method makes a new object
        for f in def.methods.iter().chain(&def.statics).chain(extra.iter().map(|e| &e.0)).filter(|f| f.name != def.name) {
            scope.insert(f.name.clone(), f.clone());
        }
        let guarded = parents.iter().any(|p| p.guarded)
            || def.props.iter().any(|p| p.dependent || p.hidden || p.set_observable || p.get_observable || p.get_access != Visibility::Public || p.set_access != Visibility::Public || validated(p))
            || def.methods.iter().chain(extra.iter().map(|e| &e.0)).any(|f| f.name.starts_with("get.") || f.name.starts_with("set."));
        let calls_super = parents.iter().map(|p| origin.as_ref().is_some_and(|o| o.text.contains(&format!("@{}", p.def.name)))).collect();
        let info = Rc::new(ClassInfo { def: def.clone(), origin, scope: Rc::new(scope), parents, handle, from_file, extra, guarded, calls_super });
        self.classes.insert(def.name.clone(), info.clone());
        Ok(info)
    }

    /// The class `name`: defined in the running code, or in a classdef file on the path.
    pub(crate) fn class_info(&mut self, name: &str) -> Result<Option<Rc<ClassInfo>>> {
        if let Some(c) = self.classes.get(name).filter(|c| !c.from_file) {
            return Ok(Some(c.clone()));
        }
        match self.find_file(name) {
            Some(path) => self.class_from_file(&path),
            None => Ok(self.classes.get(name).cloned()),
        }
    }

    /// The class in the classdef file `path`, with the methods in their own files when
    /// the file is in a class folder `@Name`.
    pub(crate) fn class_from_file(&mut self, path: &Path) -> Result<Option<Rc<ClassInfo>>> {
        let loaded = self.load_file(path)?;
        let Unit::Class { def, locals } = &loaded.unit else { return Ok(None) };
        let (def, mut locals, origin) = (def.clone(), locals.clone(), loaded.origin.clone());
        if let Some(c) = self.classes.get(&def.name) {
            if Rc::ptr_eq(&c.def, &def) {
                return Ok(Some(c.clone()));
            }
        }
        let mut extra = Vec::new();
        let folder = format!("@{}", def.name);
        if let Some(dir) = path.parent().filter(|d| d.file_name().and_then(|n| n.to_str()) == Some(folder.as_str())) {
            let mut files: Vec<_> = std::fs::read_dir(dir)
                .map(|r| r.flatten().map(|e| e.path()).collect())
                .unwrap_or_else(|_| Vec::new())
                .into_iter()
                .filter(|p: &std::path::PathBuf| p.as_path() != path && p.is_file() && matches!(p.extension().and_then(|x| x.to_str()), Some("m" | "nm")))
                .collect();
            files.sort();
            for f in files {
                let l = self.load_file(&f)?;
                match &l.unit {
                    Unit::Function { main, locals: own } => {
                        for (n, g) in own.iter().filter(|(n, _)| **n != main.name) {
                            locals.insert(n.clone(), g.clone());
                        }
                        extra.push((main.clone(), l.origin.clone()));
                    }
                    _ => return Err(Error::msg(format!("{}: a file in a class folder must be a function (a method of `{}`)", f.display(), def.name))),
                }
            }
        }
        self.define_class_with(&def, Some(origin), Some(&locals), true, extra).map(Some)
    }

    /// `Name(args)`: a new object with its defaults, given to the constructor.
    pub(crate) fn construct(&mut self, info: &Rc<ClassInfo>, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        if !info.def.enums.is_empty() && !self.method_ctx.as_ref().is_some_and(|c| c.class.is_a(&info.def.name)) {
            let members: Vec<&str> = info.def.enums.iter().map(|e| e.0.as_str()).collect();
            return Err(Error::msg(format!("`{}` is an enumeration: use one of its members, such as {}.{}", info.def.name, info.def.name, members[0]))
                .hint(format!("its members: {}", members.join(", "))));
        }
        let missing = info.abstract_missing();
        if info.def.abstract_class || !missing.is_empty() {
            let why = if missing.is_empty() { String::new() } else { format!(": it does not define {}", missing.join(", ")) };
            return Err(Error::msg(format!("Cannot make an object of the abstract class `{}`{why}", info.def.name)).hint("make an object of a subclass that defines every abstract method"));
        }
        let obj = self.default_object(info)?;
        self.construct_into(info, obj, args, nargout)
    }

    /// An object of class `info` with every property at its default.
    fn default_object(&mut self, info: &Rc<ClassInfo>) -> Result<Value> {
        // properties of the classes above first, then this class's own
        let mut props: Vec<(String, Value)> = Vec::new();
        if info.lineage().iter().any(|c| c.def.supers.iter().any(|s| s == "event.EventData")) {
            props.push(("EventName".into(), Value::Char(String::new())));
            props.push(("Source".into(), crate::containers::empty()));
        }
        for c in info.ancestry().into_iter() {
            for p in c.def.props.iter().filter(|p| !p.constant && !p.dependent) {
                let v = match &p.default {
                    Some(e) => {
                        let v = in_origin(self, &c, |it| it.eval_expr(e))?;
                        if validated(p) { self.validate(&c, p, v)? } else { v }
                    }
                    None => self.implicit_default(p)?,
                };
                match props.iter_mut().find(|(n, _)| *n == p.name) {
                    Some(slot) => slot.1 = v,
                    None => props.push((p.name.clone(), v)),
                }
            }
        }
        let mut st = StructArray::scalar(props);
        Ok(if info.handle {
            handle_val(Handle::Object(ObjRef(Rc::new(HandleObj::new(intern(&info.def.name), st)))))
        } else {
            st.class = Some(Rc::from(info.def.name.as_str()));
            struct_val(st)
        })
    }

    /// The default of a property without one: zeros of its fixed size and numeric class
    /// (`x (1,1) double` starts at 0), else `[]`.
    fn implicit_default(&mut self, p: &PropDef) -> Result<Value> {
        let numeric = |c: &str| matches!(c, "double" | "single" | "logical" | "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64");
        match (&p.size, p.class.as_deref()) {
            (Some(size), c) if size.iter().all(Option::is_some) && c.is_none_or(numeric) => {
                let dims: Vec<Value> = size.iter().map(|d| Value::scalar(d.unwrap_or(0) as f64)).collect();
                let z = self.call_named("zeros", dims, 1)?.swap_remove(0);
                match c {
                    Some(c) if c != "double" => Ok(self.call_named(c, vec![z], 1)?.swap_remove(0)),
                    _ => Ok(z),
                }
            }
            (_, Some("char")) => Ok(Value::Char(String::new())),
            _ => Ok(crate::containers::empty()),
        }
    }

    /// Run the constructor of `info`, or of the nearest class above it that has one, on `obj`.
    fn construct_into(&mut self, info: &Rc<ClassInfo>, obj: Value, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        // no constructor of its own and several superclasses: each one's, with no arguments
        if info.constructor().is_none() && info.parents.len() > 1 {
            if !args.is_empty() {
                return Err(Error::msg(format!("{}: a class with several superclasses needs its own constructor to take arguments", info.def.name))
                    .hint(format!("add `function obj = {}(…)` that calls obj@Super(…) for each superclass", info.def.name)));
            }
            let mut obj = obj;
            for p in info.parents.clone() {
                obj = self.construct_into(&p, obj, Vec::new(), 1)?.into_iter().next().unwrap_or_else(crate::containers::empty);
            }
            return Ok(vec![obj]);
        }
        let Some((ctor, owner)) = info.lineage().into_iter().find_map(|c| c.constructor().map(|f| (f, c))) else {
            if !args.is_empty() {
                return Err(Error::msg(format!("{}: the class has no constructor, so it takes no arguments", info.def.name))
                    .hint(format!("add `function obj = {}(…)` to a methods block", info.def.name)));
            }
            return Ok(vec![obj]);
        };
        // a constructor that does not call its superclass's constructor has it called first
        let mut obj = obj;
        for (parent, called) in owner.parents.clone().into_iter().zip(owner.calls_super.clone()) {
            if !called && parent.lineage().iter().any(|c| c.constructor().is_some()) {
                obj = self.construct_into(&parent, obj, Vec::new(), 1)?.into_iter().next().unwrap_or_else(crate::containers::empty);
            }
        }
        let out = ctor.outputs.first().cloned();
        self.next_ctx = Some(Rc::new(MethodCtx { class: owner.clone(), ctor_out: out.clone(), accessor: None }));
        let origin = owner.origin_of(&ctor);
        match out {
            None => {
                self.call_user_in(&ctor, origin, Some(owner.scope.clone()), args, 0)?;
                Ok(vec![obj])
            }
            Some(out) => {
                self.preset = Some((out, obj));
                let r = self.call_user_in(&ctor, origin, Some(owner.scope.clone()), args, nargout.max(1));
                self.preset = None;
                r
            }
        }
    }

    /// Run method `f` of class `owner` as a member of that class.
    fn run_method(&mut self, f: &Rc<FuncDef>, owner: &Rc<ClassInfo>, args: Vec<Value>, nargout: usize, accessor: Option<String>) -> Result<Vec<Value>> {
        self.next_ctx = Some(Rc::new(MethodCtx { class: owner.clone(), ctor_out: None, accessor }));
        self.call_user_in(f, owner.origin_of(f), Some(owner.scope.clone()), args, nargout)
    }

    /// Do properties of class `name` need [`Interpreter::object_get`] to be read? (Yes for
    /// a class not known.)
    pub(crate) fn guarded_class(&self, name: &str) -> bool {
        self.classes.get(name).is_none_or(|i| i.guarded)
    }

    /// May the code running now use a member of class `decl` with this access?
    fn may_access(&self, v: Visibility, decl: &Rc<ClassInfo>) -> bool {
        let here = self.method_ctx.as_ref();
        match v {
            Visibility::Public => true,
            Visibility::Private => here.is_some_and(|c| c.class.def.name == decl.def.name),
            Visibility::Protected => here.is_some_and(|c| c.class.is_a(&decl.def.name)),
            Visibility::Immutable => here.is_some_and(|c| c.ctor_out.is_some() && c.class.is_a(&decl.def.name)),
        }
    }

    fn check_method_access(&self, owner: &Rc<ClassInfo>, name: &str) -> Result<()> {
        let v = owner.method_access(name);
        if self.may_access(v, owner) {
            return Ok(());
        }
        Err(Error::msg(format!("Cannot call the {} method `{name}` of class `{}`", access_word(v), owner.def.name))
            .hint(if v == Visibility::Private { "only the class's own methods can call it" } else { "only methods of the class and its subclasses can call it" }))
    }

    /// `name(args)` as a method of the first object argument whose class has one; the
    /// arguments come back when there is none.
    pub(crate) fn call_method(&mut self, name: &str, args: Vec<Value>, nargout: usize) -> Result<std::result::Result<Vec<Value>, Vec<Value>>> {
        if name == "delete" && args.len() == 1 && (is_user_handle(&args[0]) || handle_elems(&args[0]).is_some()) {
            let hs = handle_elems(&args[0]).unwrap_or_else(|| vec![args[0].clone()]);
            for h in hs {
                self.delete_handle(&h)?;
            }
            return Ok(Ok(vec![]));
        }
        let mut found = None;
        for a in &args {
            if let Some(class) = class_of(a) {
                if let Some(info) = self.classes.get(&class).cloned() {
                    if let Some(m) = info.method(name) {
                        found = Some(m);
                        break;
                    }
                }
            }
        }
        let Some((f, info)) = found else {
            // set and get of matlab.mixin.SetGet, unless the class defines its own
            if matches!(name, "set" | "get") && args.first().is_some_and(|a| self.is_setget(a)) {
                return self.set_get(name, args, nargout).map(Ok);
            }
            return Ok(Err(args));
        };
        if let Some(c) = args.iter().find_map(deleted_in) {
            return Err(deleted_error(c));
        }
        self.check_method_access(&info, name)?;
        self.run_method(&f, &info, args, nargout, None).map(Ok)
    }

    /// Whether `v` is an object (or array of objects) of a class derived from
    /// `matlab.mixin.SetGet`.
    fn is_setget(&self, v: &Value) -> bool {
        class_of(v).and_then(|c| self.classes.get(&c).cloned()).is_some_and(|i| i.derives_from("matlab.mixin.SetGet"))
    }

    /// `get(h, …)` and `set(h, …)` for a `matlab.mixin.SetGet` object or array of them.
    /// Property names may be partial and in any case, as long as they name one property.
    fn set_get(&mut self, name: &str, mut args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        let objs = args.remove(0);
        if let Some(c) = deleted_in(&objs) {
            return Err(deleted_error(c));
        }
        let class = class_of(&objs).unwrap_or_default();
        let elems = object_elems(&objs);
        let names = readable_names(self, &elems[0]);
        let resolve = |n: &str| -> Result<String> {
            if let Some(p) = names.iter().find(|p| p.eq_ignore_ascii_case(n)) {
                return Ok(p.clone());
            }
            let lower = n.to_lowercase();
            let hits: Vec<&String> = names.iter().filter(|p| p.to_lowercase().starts_with(&lower)).collect();
            match hits.as_slice() {
                [p] if !n.is_empty() => Ok((*p).clone()),
                [] | [_] => Err(unknown_property(&class, n)),
                many => Err(Error::msg(format!("`{n}` names more than one property of class `{class}`: {}", many.iter().map(|p| p.as_str()).collect::<Vec<_>>().join(", ")))),
            }
        };
        let read = |it: &mut Interpreter, e: &Value, n: &str| -> Result<Value> {
            match it.object_get(e, n)? {
                Some(v) => Ok(v.into_iter().next().unwrap_or_else(crate::containers::empty)),
                None => stored(e, n).ok_or_else(|| unknown_property(&class, n)),
            }
        };
        if name == "get" {
            match args.first() {
                // get(h): every property, as a struct (printed with no output asked for)
                None => {
                    let mut rows = Vec::new();
                    for e in &elems {
                        let mut row = Vec::new();
                        for n in &names {
                            row.push((n.clone(), read(self, e, n)?));
                        }
                        rows.push(row);
                    }
                    let fields: Vec<String> = names.clone();
                    let n = rows.len();
                    let st = StructArray { nd: Vec::new(), class: None, rows: n, cols: 1, fields, elems: rows.into_iter().map(|r| r.into_iter().map(|(_, v)| v).collect()).collect() };
                    let v = struct_val(st);
                    if nargout == 0 {
                        let s = v.display("");
                        self.print(&s);
                        return Ok(vec![]);
                    }
                    Ok(vec![v])
                }
                Some(Value::Cell(c)) => {
                    let wanted: Vec<String> = c.data.iter().map(|x| x.text().ok_or_else(|| Error::msg("get: property names must be text")).and_then(resolve)).collect::<Result<_>>()?;
                    let (r, m) = (elems.len(), wanted.len());
                    let mut data = vec![crate::containers::empty(); r * m];
                    for (i, e) in elems.iter().enumerate() {
                        for (j, n) in wanted.iter().enumerate() {
                            data[j * r + i] = read(self, e, n)?;
                        }
                    }
                    Ok(vec![crate::containers::cell_val(crate::containers::CellArray::new(r, m, data))])
                }
                Some(v) => {
                    let n = resolve(v.text().ok_or_else(|| Error::msg("get: the property name must be text"))?)?;
                    if elems.len() == 1 {
                        return Ok(vec![read(self, &elems[0], &n)?]);
                    }
                    let vals = elems.iter().map(|e| read(self, e, &n)).collect::<Result<Vec<_>>>()?;
                    Ok(vec![crate::containers::cell_val(crate::containers::CellArray::column(vals))])
                }
            }
        } else {
            // set(h): the properties that can be set, each with {} (no fixed list of values)
            let pairs: Vec<(String, Value)> = match args.as_slice() {
                [] => {
                    let info = self.classes.get(&class).cloned();
                    let settable: Vec<String> = names.iter().filter(|n| info.as_ref().and_then(|i| i.prop(n)).is_none_or(|(d, k)| self.may_access(d.def.props[k].set_access, &d) && !d.def.props[k].dependent || d.def.methods.iter().any(|f| f.name == format!("set.{n}")))).cloned().collect();
                    if nargout == 0 {
                        let s: String = settable.iter().map(|n| format!("    {n}\n")).collect();
                        self.print(&s);
                        return Ok(vec![]);
                    }
                    let st = StructArray::scalar(settable.into_iter().map(|n| (n, crate::containers::cell_val(crate::containers::CellArray::new(0, 0, vec![])))).collect());
                    return Ok(vec![struct_val(st)]);
                }
                [Value::Struct(st)] if st.class.is_none() && st.numel() == 1 => st.fields.iter().cloned().zip(st.elems[0].iter().cloned()).collect(),
                list if list.len() % 2 == 0 => {
                    let mut out = Vec::new();
                    for pair in list.chunks(2) {
                        let n = pair[0].text().ok_or_else(|| Error::msg("set: give property names and values in pairs"))?;
                        out.push((n.to_string(), pair[1].clone()));
                    }
                    out
                }
                _ => return Err(Error::msg("set: give property names and values in pairs").hint("set(h, \"Name\", value, …) or set(h, s) with a struct")),
            };
            for (n, v) in pairs {
                let n = resolve(&n)?;
                for e in &elems {
                    if let Err((Value::Handle(hh), v)) = self.object_set(e.clone(), &n, &[], v.clone())? {
                        crate::handles::set_property(&hh, &n, &v)?;
                    }
                }
            }
            if nargout > 0 {
                return Err(Error::msg("set gives no output"));
            }
            Ok(vec![])
        }
    }

    /// `delete(h)` for one handle object: its class's `delete` methods (the class's own
    /// first, then those of the classes above), then the `ObjectBeingDestroyed` listeners;
    /// after that the object cannot be used. Deleting it again does nothing.
    fn delete_handle(&mut self, h: &Value) -> Result<()> {
        let Some(o) = handle_obj(h) else { return Ok(()) };
        let Some(ho) = o.as_any().downcast_ref::<HandleObj>() else { return Ok(()) };
        if ho.deleted.get() {
            return Ok(());
        }
        if let Some(info) = self.classes.get(o.class()).cloned() {
            for c in info.lineage() {
                let own = c.def.methods.iter().chain(c.extra.iter().map(|e| &e.0)).find(|f| f.name == "delete").cloned();
                if let Some(f) = own {
                    self.run_method(&f, &c, vec![h.clone()], 0, None)?;
                }
            }
        }
        let mut data = StructArray::scalar(vec![("EventName".into(), Value::Char("ObjectBeingDestroyed".into())), ("Source".into(), h.clone())]);
        data.class = Some(Rc::from("event.EventData"));
        self.fire(&o, "ObjectBeingDestroyed", None, h.clone(), struct_val(data))?;
        if let Some(ho) = o.as_any().downcast_ref::<HandleObj>() {
            ho.deleted.set(true);
            for l in ho.listeners.borrow_mut().drain(..) {
                // a listener on several objects goes on while one of them is there
                if l.has_live_source() {
                    continue;
                }
                l.enabled.set(false);
                l.ended.set(true);
            }
        }
        Ok(())
    }

    /// `obj@Super(args)` in a constructor (the superclass's constructor, run on the object
    /// being made) and `m@Super(obj, args)` in a method (the superclass's method `m`).
    pub(crate) fn call_super(&mut self, name: &str, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        let (left, sup) = name.split_once('@').unwrap_or((name, ""));
        if (left, sup) == ("copyElement", "matlab.mixin.Copyable") {
            return Ok(vec![shallow_copy(args.first().unwrap_or(&crate::containers::empty()))]);
        }
        let Some(ctx) = self.method_ctx.clone() else {
            return Err(Error::msg(format!("`{name}` can only be used in a method of a subclass of `{sup}`")));
        };
        let Some(sinfo) = ctx.class.parents.iter().find_map(|p| p.lineage().into_iter().find(|c| c.def.name == sup)) else {
            return Err(Error::msg(format!("`{sup}` is not a superclass of `{}`", ctx.class.def.name)).hint("name the class after `<` in the classdef line"));
        };
        if ctx.ctor_out.as_deref() == Some(left) {
            let obj = self.get_var(left).cloned().ok_or_else(|| Error::msg(format!("`{left}` is not defined")))?;
            return self.construct_into(&sinfo, obj, args, nargout);
        }
        let Some((f, owner)) = sinfo.method(left) else {
            return Err(Error::msg(format!("Class `{sup}` has no method `{left}`")));
        };
        self.check_method_access(&owner, left)?;
        self.run_method(&f, &owner, args, nargout, None)
    }

    /// `Name.m(args)` and `Name.P` for a class `Name` (no variable of that name): a static
    /// method, a constant property or an enumeration member. None when `Name` is not a class.
    pub(crate) fn class_member(&mut self, class: &str, name: &str, args: Option<Vec<Value>>, nargout: usize) -> Result<Option<Vec<Value>>> {
        if self.get_var(class).is_some() {
            return Ok(None);
        }
        let Some(info) = self.class_info(class)? else { return Ok(None) };
        if let Some((f, owner)) = info.static_method(name) {
            self.check_method_access(&owner, name)?;
            return self.run_method(&f, &owner, args.unwrap_or_default(), nargout, None).map(Some);
        }
        if let Some(v) = info.constant(self, name) {
            return Ok(Some(vec![v?]));
        }
        if let Some(v) = self.enum_member(&info, name)? {
            return Ok(Some(vec![v]));
        }
        Err(Error::msg(format!("`{name}` is not a static method or constant property of class `{class}`")))
    }

    /// Member `name` of enumeration class `info`: an object made with the member's
    /// constructor arguments, which knows its member name.
    fn enum_member(&mut self, info: &Rc<ClassInfo>, name: &str) -> Result<Option<Value>> {
        let Some((_, args)) = info.def.enums.iter().find(|e| e.0 == name).cloned() else { return Ok(None) };
        let args = in_origin(self, info, |it| args.iter().map(|e| it.eval_expr(e)).collect::<Result<Vec<_>>>())?;
        let Value::Struct(mut st) = self.default_object(info)? else {
            return Err(Error::msg(format!("{}: an enumeration cannot be a handle class yet", info.def.name)));
        };
        let s = Rc::make_mut(&mut st);
        s.fields.push(MEMBER.to_string());
        s.elems[0].push(Value::Char(name.to_string()));
        let obj = Value::Struct(st);
        Ok(self.construct_into(info, obj, args, 1)?.into_iter().next())
    }

    /// The field values (in `fields` order) of a new element of an array of class
    /// `class`: the object `Name()` makes, or the class's defaults when that fails.
    pub(crate) fn default_element(&mut self, class: &str, fields: &[String]) -> Option<Vec<Value>> {
        let info = self.class_info(class).ok()??;
        let obj = match self.construct(&info, Vec::new(), 1) {
            Ok(mut v) if !v.is_empty() => v.swap_remove(0),
            _ => self.default_object(&info).ok()?,
        };
        if fields == [HANDLE] && is_user_handle(&obj) {
            return Some(vec![obj]);
        }
        let Value::Struct(st) = obj else { return None };
        Some(fields.iter().map(|f| st.get(0, f).cloned().unwrap_or_else(crate::containers::empty)).collect())
    }

    /// `obj.name` or `obj.name(args)` where `name` is not a property of `obj`: a method
    /// call, or a constant property.
    pub(crate) fn object_member(&mut self, obj: &Value, name: &str, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        let class = class_of(obj).unwrap_or_default();
        let Some(info) = self.classes.get(&class).cloned() else {
            // methods of the built-in MException class: ME.rethrow(), ME.getReport(), ME.addCause(c)
            if class == "MException" && matches!(name, "rethrow" | "throw" | "throwAsCaller" | "getReport" | "addCause") {
                let mut a = vec![obj.clone()];
                a.extend(args);
                return self.call_named(name, a, nargout);
            }
            return Err(unknown_property(&class, name));
        };
        if info.method(name).is_some() {
            let mut a = vec![obj.clone()];
            a.extend(args);
            return match self.call_method(name, a, nargout)? {
                Ok(out) => Ok(out),
                Err(_) => Err(unknown_property(&class, name)),
            };
        }
        if let Some(v) = info.constant(self, name) {
            return Ok(vec![v?]);
        }
        Err(unknown_property(&class, name))
    }

    /// `obj.name` for an object of a class with property methods, validation or access
    /// rules: access checked, `get.name` called. None to read it the ordinary way (any
    /// other class, a method, a constant).
    pub(crate) fn object_get(&mut self, obj: &Value, name: &str) -> Result<Option<Vec<Value>>> {
        let Some(info) = class_of(obj).and_then(|c| self.classes.get(&c).cloned()) else { return Ok(None) };
        if let Some(c) = deleted_in(obj) {
            return Err(deleted_error(c));
        }
        if let Some(hs) = handle_elems(obj) {
            // [h.x]: each object's value
            if info.prop(name).is_none_or(|(d, k)| d.def.props[k].constant) {
                return Ok(None);
            }
            let mut out = Vec::new();
            for h in hs {
                match self.object_get(&h, name)? {
                    Some(v) => out.extend(v),
                    None => out.push(stored(&h, name).ok_or_else(|| unknown_property(&info.def.name, name))?),
                }
            }
            return Ok(Some(out));
        }
        if !info.guarded {
            return Ok(None);
        }
        let Some((decl, k)) = info.prop(name) else { return Ok(None) };
        let p = &decl.def.props[k];
        if p.constant {
            return Ok(None);
        }
        if let Value::Struct(st) = obj {
            if st.numel() != 1 {
                // [p.x]: each element's value
                let mut out = Vec::new();
                for i in 0..st.numel() {
                    out.extend(self.object_get(&struct_val(st.element(i)), name)?.unwrap_or_default());
                }
                return Ok(Some(out));
            }
        }
        if !self.may_access(p.get_access, &decl) {
            return Err(Error::msg(format!("Cannot read the {} property `{name}` of class `{}`", access_word(p.get_access), info.def.name))
                .hint("only methods of the class can read it"));
        }
        let inside = self.method_ctx.as_ref().is_some_and(|c| c.accessor.as_deref() == Some(name) && c.class.is_a(&decl.def.name));
        let observed = p.get_observable && !inside;
        if observed {
            self.property_event(obj, &decl, name, "PreGet")?;
        }
        let v = 'get: {
            if !inside {
                if let Some((f, owner)) = info.method(&format!("get.{name}")) {
                    let out = self.run_method(&f, &owner, vec![obj.clone()], 1, Some(name.to_string()))?;
                    break 'get out.into_iter().next().ok_or_else(|| Error::msg(format!("get.{name} gave no value")))?;
                }
            }
            if p.dependent {
                return Err(Error::msg(format!("The dependent property `{name}` of class `{}` has no get method", info.def.name))
                    .hint(format!("add `function v = get.{name}(obj)` to a methods block")));
            }
            stored(obj, name).ok_or_else(|| unknown_property(&info.def.name, name))?
        };
        if observed {
            self.property_event(obj, &decl, name, "PostGet")?;
        }
        Ok(Some(vec![v]))
    }

    /// Call the listeners of property event `event` (`PreSet`, `PostSet`, `PreGet` or
    /// `PostGet`) of property `name` of handle object `obj`. A listener's own reads and
    /// sets of that property fire no events again.
    fn property_event(&mut self, obj: &Value, decl: &Rc<ClassInfo>, name: &str, event: &str) -> Result<()> {
        let Some(o) = handle_obj(obj) else { return Ok(()) };
        let key = (Rc::as_ptr(&o) as *const () as usize, name.to_string());
        if FIRING.with(|f| f.borrow().contains(&key)) {
            return Ok(());
        }
        let mut meta = StructArray::scalar(vec![("Name".into(), Value::Char(name.into())), ("DefiningClass".into(), Value::Char(decl.def.name.clone()))]);
        meta.class = Some(Rc::from("meta.property"));
        let meta = struct_val(meta);
        let mut data = StructArray::scalar(vec![("EventName".into(), Value::Char(event.into())), ("Source".into(), meta.clone()), ("AffectedObject".into(), obj.clone())]);
        data.class = Some(Rc::from("event.PropertyEvent"));
        FIRING.with(|f| f.borrow_mut().push(key.clone()));
        let r = self.fire(&o, event, Some(name), meta, struct_val(data));
        FIRING.with(|f| f.borrow_mut().retain(|k| *k != key));
        r
    }

    /// Call the enabled listeners of `event` (of property `prop`, for property events) on
    /// object `o` with `(src, data)`.
    fn fire(&mut self, o: &Rc<dyn Object>, event: &str, prop: Option<&str>, src: Value, data: Value) -> Result<()> {
        let listeners: Vec<Rc<ListenerObj>> = o.as_any().downcast_ref::<HandleObj>().map(|h| h.listeners.borrow().clone()).unwrap_or_default();
        for l in listeners.iter().filter(|l| l.event == event && l.enabled.get() && match prop {
            Some(p) => l.properties.iter().any(|q| q == p),
            None => l.properties.is_empty(),
        }) {
            if let Value::Func(f) = &l.callback {
                self.call_function(f, vec![src.clone(), data.clone()], 0)?;
            }
        }
        Ok(())
    }

    /// `obj.f<rest> = rhs` for an object: access checked, the value validated, `set.f`
    /// called. Gives the object and value back when the ordinary path should set it.
    #[allow(clippy::type_complexity)]
    pub(crate) fn object_set(&mut self, obj: Value, f: &str, rest: &[Access], rhs: Value) -> Result<std::result::Result<Value, (Value, Value)>> {
        let Some(info) = class_of(&obj).and_then(|c| self.classes.get(&c).cloned()) else { return Ok(Err((obj, rhs))) };
        if let Some(c) = deleted_in(&obj) {
            return Err(deleted_error(c));
        }
        if let Some(hs) = handle_elems(&obj) {
            if hs.len() != 1 {
                return Err(Error::msg(format!("Cannot set `.{f}` on an array of {} {} objects all at once", hs.len(), info.def.name))
                    .hint(format!("set one element: h(k).{f} = value")));
            }
            let h = hs.into_iter().next().unwrap_or_else(crate::containers::empty);
            return match self.object_set(h, f, rest, rhs)? {
                Ok(_) => Ok(Ok(obj)),
                Err((h, v)) => {
                    let new = if rest.is_empty() { v } else { self.assign_path(stored(&h, f), rest, v)? };
                    if let Value::Handle(hh) = &h {
                        crate::handles::set_property(hh, f, &new)?;
                    }
                    Ok(Ok(obj))
                }
            };
        }
        let Some((decl, k)) = info.prop(f) else { return Ok(Err((obj, rhs))) };
        let p = &decl.def.props[k];
        if p.constant {
            return Err(Error::msg(format!("Cannot set the constant property `{f}` of class `{}`", info.def.name)));
        }
        if !info.guarded {
            return Ok(Err((obj, rhs)));
        }
        if !self.may_access(p.set_access, &decl) {
            return Err(Error::msg(format!("Cannot set the {} property `{f}` of class `{}`", access_word(p.set_access), info.def.name)).hint(
                if p.set_access == Visibility::Immutable { "only the class's constructor can set it" } else { "only methods of the class can set it" },
            ));
        }
        let inside = self.method_ctx.as_ref().is_some_and(|c| c.accessor.as_deref() == Some(f) && c.class.is_a(&decl.def.name));
        if !(p.set_observable && !inside && info.handle) {
            return self.set_checked(&info, &decl, k, obj, f, rest, rhs);
        }
        let target = obj.clone();
        self.property_event(&target, &decl, f, "PreSet")?;
        let out = self.set_checked(&info, &decl, k, obj, f, rest, rhs)?;
        // the value the ordinary path sets is set here, so that PostSet sees it
        let out = match out {
            Err((Value::Handle(h), v)) => {
                crate::handles::set_property(&h, f, &v)?;
                Ok(Value::Handle(h))
            }
            other => other,
        };
        self.property_event(&target, &decl, f, "PostSet")?;
        Ok(out)
    }

    /// The rest of [`object_set`](Self::object_set), after the access check.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn set_checked(&mut self, info: &Rc<ClassInfo>, decl: &Rc<ClassInfo>, k: usize, obj: Value, f: &str, rest: &[Access], rhs: Value) -> Result<std::result::Result<Value, (Value, Value)>> {
        let p = &decl.def.props[k];
        let new = if rest.is_empty() {
            rhs
        } else {
            let old = match self.object_get(&obj, f)? {
                Some(mut v) if v.len() == 1 => Some(v.swap_remove(0)),
                _ => stored(&obj, f),
            };
            self.assign_path(old, rest, rhs)?
        };
        let new = if validated(p) { self.validate(decl, p, new)? } else { new };
        let inside = self.method_ctx.as_ref().is_some_and(|c| c.accessor.as_deref() == Some(f) && c.class.is_a(&decl.def.name));
        if !inside {
            if let Some((m, owner)) = info.method(&format!("set.{f}")) {
                let out = self.run_method(&m, &owner, vec![obj.clone(), new], 1, Some(f.to_string()))?;
                if info.handle {
                    return Ok(Ok(obj));
                }
                return match out.into_iter().next() {
                    Some(v) if class_of(&v).as_deref() == Some(info.def.name.as_str()) => Ok(Ok(v)),
                    _ => Err(Error::msg(format!("set.{f} must return the object")).hint(format!("start it with `function obj = set.{f}(obj, value)`"))),
                };
            }
        }
        if p.dependent {
            return Err(Error::msg(format!("The dependent property `{f}` of class `{}` has no set method", info.def.name))
                .hint(format!("add `function obj = set.{f}(obj, value)` to a methods block")));
        }
        match obj {
            Value::Struct(mut st) => {
                let Some(i) = st.field_index(f) else { return Err(unknown_property(&info.def.name, f)) };
                Rc::make_mut(&mut st).elems[0][i] = new;
                Ok(Ok(Value::Struct(st)))
            }
            Value::Handle(h) => {
                crate::handles::set_property(&h, f, &new)?;
                Ok(Ok(Value::Handle(h)))
            }
            other => Ok(Err((other, new))),
        }
    }

    /// Check `v` against property `p`'s size, class and validator functions; a value of
    /// another numeric class is converted, a scalar expanded to a fixed size.
    fn validate(&mut self, decl: &Rc<ClassInfo>, p: &PropDef, v: Value) -> Result<Value> {
        let class = decl.def.name.clone();
        in_origin(self, decl, |it| it.validate_value(p, v))
            .map_err(|e| Error { message: format!("Cannot set property `{}` of class `{class}`: {}", p.name, e.message), ..e })
    }

    fn validate_value(&mut self, p: &PropDef, mut v: Value) -> Result<Value> {
        if let Some(c) = &p.class {
            let have = self.call_named("class", vec![v.clone()], 1)?.into_iter().next().and_then(|x| x.text().map(str::to_string)).unwrap_or_default();
            if have != *c {
                let convertible = matches!(
                    c.as_str(),
                    "double" | "single" | "logical" | "char" | "string" | "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64"
                );
                if self.class_info(c)?.is_some() {
                    let ok = class_of(&v).and_then(|k| self.classes.get(&k).cloned()).is_some_and(|k| k.is_a(c));
                    if !ok {
                        return Err(Error::msg(format!("Value must be a `{c}`, not a `{have}`")));
                    }
                } else if convertible {
                    v = match self.call_named(c, vec![v], 1) {
                        Ok(mut out) if !out.is_empty() => out.swap_remove(0),
                        _ => return Err(Error::msg(format!("Value must be convertible to `{c}`; it is a `{have}`"))),
                    };
                } else {
                    return Err(Error::msg(format!("Value must be a `{c}`, not a `{have}`")));
                }
            }
        }
        if let Some(size) = &p.size {
            let d = v.dims();
            let fits = (0..size.len().max(d.len())).all(|i| {
                let have = d.get(i).copied().unwrap_or(1);
                match size.get(i) {
                    Some(Some(w)) => have == *w,
                    Some(None) => true,
                    None => have == 1,
                }
            });
            if !fits {
                if d.iter().product::<usize>() == 1 && size.iter().all(Option::is_some) {
                    let reps = Value::Num(crate::matrix::Matrix::row_vec(size.iter().map(|s| s.unwrap_or(1) as f64).collect()));
                    v = self.call_named("repmat", vec![v, reps], 1)?.swap_remove(0);
                } else {
                    let want: Vec<String> = size.iter().map(|s| s.map_or(":".to_string(), |n| n.to_string())).collect();
                    let have: Vec<String> = d.iter().map(usize::to_string).collect();
                    return Err(Error::msg(format!("Value must be of size {}; it is {}", want.join("×"), have.join("×"))));
                }
            }
        }
        for e in &p.validators {
            match e.strip() {
                Expr::Ident(n) => {
                    self.call_named(n, vec![v.clone()], 0)?;
                }
                Expr::Call(callee, args) if matches!(callee.strip(), Expr::Ident(_)) => {
                    let Expr::Ident(n) = callee.strip() else { unreachable!() };
                    // the property's own name stands for the value; else the value goes first
                    let mut a = Vec::new();
                    let mut used = false;
                    for x in args {
                        if matches!(x.strip(), Expr::Ident(i) if *i == p.name) {
                            a.push(v.clone());
                            used = true;
                        } else {
                            a.push(self.eval_expr(x)?);
                        }
                    }
                    if !used {
                        a.insert(0, v.clone());
                    }
                    self.call_named(n, a, 0)?;
                }
                _ => return Err(Error::msg("A property validator is a function name, or a call such as mustBeLessThan(x, 10)")),
            }
        }
        Ok(v)
    }

    /// A binary operator with an object operand: the class's `plus`, `minus`, … method.
    /// `==` and `~=` of handles without such a method compare identity.
    pub(crate) fn object_binary(&mut self, op: BinOp, a: Value, b: Value) -> Result<Value> {
        let name = match op {
            BinOp::Add => "plus",
            BinOp::Sub => "minus",
            BinOp::MatMul => "mtimes",
            BinOp::MatDiv => "mrdivide",
            BinOp::MatLDiv => "mldivide",
            BinOp::MatPow => "mpower",
            BinOp::ElMul => "times",
            BinOp::ElDiv => "rdivide",
            BinOp::ElLDiv => "ldivide",
            BinOp::ElPow => "power",
            BinOp::Eq => "eq",
            BinOp::Ne => "ne",
            BinOp::Lt => "lt",
            BinOp::Le => "le",
            BinOp::Gt => "gt",
            BinOp::Ge => "ge",
            BinOp::And | BinOp::AndAnd => "and",
            BinOp::Or | BinOp::OrOr => "or",
        };
        match self.call_method(name, vec![a, b], 1)? {
            Ok(mut out) if !out.is_empty() => Ok(out.swap_remove(0)),
            Ok(_) => Err(Error::msg(format!("`{name}` gave no value"))),
            Err(args) => {
                // handles (and arrays of them) compare by identity, element by element
                if let (BinOp::Eq | BinOp::Ne, Some((xs, dx)), Some((ys, dy))) = (op, handle_ids(&args[0]), handle_ids(&args[1])) {
                    if xs.len() == ys.len() || xs.len() == 1 || ys.len() == 1 {
                        let n = xs.len().max(ys.len());
                        let dims = if xs.len() >= ys.len() { dx } else { dy };
                        let pick = |v: &[*const u8], i: usize| v[if v.len() == 1 { 0 } else { i }];
                        let data = (0..n).map(|i| ((pick(&xs, i) == pick(&ys, i)) == (op == BinOp::Eq)) as u8 as f64).collect();
                        return Ok(Value::Bool(crate::matrix::Matrix::nd(&dims, data)));
                    }
                }
                // enumeration members compare by member, element by element
                if let (BinOp::Eq | BinOp::Ne, Some((xs, dx)), Some((ys, dy))) = (op, members(&args[0]), members(&args[1])) {
                    if class_of(&args[0]) == class_of(&args[1]) && (xs.len() == ys.len() || xs.len() == 1 || ys.len() == 1) {
                        let n = xs.len().max(ys.len());
                        let dims = if xs.len() >= ys.len() { dx } else { dy };
                        let data = (0..n).map(|i| ((xs[if xs.len() == 1 { 0 } else { i }] == ys[if ys.len() == 1 { 0 } else { i }]) == (op == BinOp::Eq)) as u8 as f64).collect();
                        return Ok(Value::Bool(crate::matrix::Matrix::nd(&dims, data)));
                    }
                }
                let class = args.iter().find_map(class_of).unwrap_or_default();
                Err(Error::msg(format!("Operator `{name}` is not defined for class `{class}`")).hint(format!("define a method {name}(a, b) in the class")))
            }
        }
    }

    /// `-obj`, `+obj`, `~obj`: the class's `uminus`, `uplus` or `not` method.
    pub(crate) fn object_unary(&mut self, op: UnOp, v: Value) -> Result<Value> {
        let name = match op {
            UnOp::Neg => "uminus",
            UnOp::Plus => "uplus",
            UnOp::Not => "not",
        };
        match self.call_method(name, vec![v], 1)? {
            Ok(mut out) if !out.is_empty() => Ok(out.swap_remove(0)),
            Ok(_) => Err(Error::msg(format!("`{name}` gave no value"))),
            Err(args) => Err(Error::msg(format!("Operator `{name}` is not defined for class `{}`", class_of(&args[0]).unwrap_or_default()))
                .hint(format!("define a method {name}(a) in the class"))),
        }
    }

    /// Show `obj` as `name = …` with the class's own `disp` method, if it has one.
    pub(crate) fn display_object(&mut self, name: &str, v: &Value) -> Option<Result<()>> {
        let class = class_of(v)?;
        let info = self.classes.get(&class).cloned()?;
        if let (Some(o), Some(_)) = (handle_obj(v), deleted_in(v)) {
            self.print(&o.display(name));
            return Some(Ok(()));
        }
        if info.method("disp").is_none() {
            // the properties code here may read, dependent ones computed
            let st = self.visible_props(&info, v)?;
            return Some(st.map(|st| self.print(&object_text(name, &class, &st))));
        }
        self.print(&format!("{name} =\n"));
        Some(self.call_method("disp", vec![v.clone()], 0).map(|_| ()))
    }

    /// The properties of 1×1 object `v` shown here, for a class with private, protected
    /// or dependent properties; None to show the stored ones.
    fn visible_props(&mut self, info: &Rc<ClassInfo>, v: &Value) -> Option<Result<StructArray>> {
        if !info.guarded || matches!(v, Value::Struct(st) if st.numel() != 1) {
            return None;
        }
        let mut props: Vec<(String, Value)> = Vec::new();
        for c in info.ancestry().into_iter() {
            for p in c.def.props.iter().filter(|p| !p.constant) {
                if !self.may_access(p.get_access, &c) || p.hidden {
                    continue;
                }
                let value = match self.object_get(v, &p.name) {
                    Ok(Some(mut x)) if x.len() == 1 => x.swap_remove(0),
                    Ok(_) => continue,
                    Err(e) => return Some(Err(e)),
                };
                match props.iter_mut().find(|(n, _)| *n == p.name) {
                    Some(slot) => slot.1 = value,
                    None => props.push((p.name.clone(), value)),
                }
            }
        }
        // properties addprop added
        let stored = props_of(v);
        for (k, f) in stored.fields.iter().enumerate() {
            if info.prop(f).is_none() && f != HANDLE {
                props.push((f.clone(), stored.elems.first().map(|e| e[k].clone()).unwrap_or_else(crate::containers::empty)));
            }
        }
        Some(Ok(StructArray::scalar(props)))
    }
}

/// Builtins that know about objects: `class`, `isa`, `isobject`, `isstruct`, `struct`,
/// `fieldnames`, `disp`, `properties`, `methods`, `ismethod`, `isprop`. Called after
/// every builtin is registered, so it wraps the final versions.
/// An object-aware part of a builtin: None to leave the call to the builtin itself.
type ObjectCase = fn(&mut Interpreter, &[Value]) -> Option<Result<Vec<Value>>>;

pub(crate) fn register(it: &mut Interpreter) {
    let wrap = |it: &mut Interpreter, name: &str, f: ObjectCase| {
        let Some(orig) = it.builtin_fn(name) else { return };
        let help = it.builtin_help(name).unwrap_or("");
        it.register(name, help, move |it, a, nargout| match a.first().filter(|v| is_object(v)).and_then(|_| f(it, &a)) {
            Some(r) => r,
            None => orig(it, a, nargout),
        });
    };
    wrap(it, "class", |_, a| Some(Ok(vec![Value::Str(class_of(&a[0])?)])));
    wrap(it, "isa", |it, a| {
        let want = a.get(1)?.text()?.to_string();
        let class = class_of(&a[0])?;
        // a built-in class with no classdef (MException): its own name
        let Some(info) = it.classes.get(&class).cloned() else { return Some(Ok(vec![Value::boolean(class == want)])) };
        Some(Ok(vec![Value::boolean(info.is_a(&want))]))
    });
    wrap(it, "isobject", |_, _| Some(Ok(vec![Value::boolean(true)])));
    // char(c), string(c) of enumeration members: their names
    wrap(it, "char", |_, a| {
        let (names, _) = members(&a[0])?;
        Some(Ok(vec![if names.len() == 1 { Value::Char(names[0].clone()) } else { names_cell(&names) }]))
    });
    wrap(it, "string", |it, a| {
        let (names, _) = members(&a[0])?;
        Some(it.call_named("string", vec![names_cell(&names)], 1))
    });
    wrap(it, "isstruct", |_, _| Some(Ok(vec![Value::boolean(false)])));
    wrap(it, "struct", |_, a| {
        // struct(obj): the properties as a plain struct
        if a.len() != 1 {
            return None;
        }
        Some(Ok(vec![struct_val(props_of(&a[0]))]))
    });
    wrap(it, "fieldnames", |it, a| Some(Ok(vec![names_cell(&readable_names(it, &a[0]))])));
    wrap(it, "disp", |it, a| {
        let class = class_of(&a[0])?;
        let shown = match it.classes.get(&class).cloned().and_then(|info| it.visible_props(&info, &a[0])) {
            Some(Ok(st)) => st,
            Some(Err(e)) => return Some(Err(e)),
            None => props_of(&a[0]),
        };
        let text = object_text("", &class, &shown);
        it.print(&text);
        Some(Ok(vec![]))
    });
    it.register("properties", "properties(obj) — the property names of an object, as a cell column; properties(\"Name\") for a class", |it, a, _| {
        if let Some(o) = a.first().filter(|v| is_object(v)) {
            return Ok(vec![names_cell(&readable_names(it, o))]);
        }
        let Some(name) = a.first().and_then(Value::text) else { return Err(Error::msg("properties needs an object or a class name")) };
        let info = it.class_info(name)?.ok_or_else(|| Error::msg(format!("`{name}` is not a class")))?;
        let mut names: Vec<String> = Vec::new();
        for c in info.ancestry().into_iter() {
            for p in c.def.props.iter().filter(|p| !p.constant) {
                if it.may_access(p.get_access, &c) && !names.contains(&p.name) {
                    names.push(p.name.clone());
                }
            }
        }
        Ok(vec![names_cell(&names)])
    });
    it.register("methods", "methods(obj) — the method names of an object's class, as a cell column; methods(\"Name\") for a class", |it, a, _| {
        let info = match a.first() {
            Some(v) if is_object(v) => it.classes.get(&class_of(v).unwrap_or_default()).cloned(),
            Some(v) => match v.text() {
                Some(n) => it.class_info(n)?,
                None => None,
            },
            None => None,
        };
        let info = info.ok_or_else(|| Error::msg("methods needs an object or a class name"))?;
        Ok(vec![names_cell(&info.method_names())])
    });
    it.register("enumeration", "m = enumeration(\"Name\") or enumeration(obj) — the members of an enumeration class, as a column; [m, names] = … also gives their names", |it, a, nargout| {
        let name = match a.first() {
            Some(v) if is_object(v) => class_of(v).unwrap_or_default(),
            Some(v) => v.text().map(str::to_string).ok_or_else(|| Error::msg("enumeration needs a class name or an object"))?,
            None => return Err(Error::msg("enumeration needs a class name or an object")),
        };
        let info = it.class_info(&name)?.ok_or_else(|| Error::msg(format!("`{name}` is not a class")))?;
        let names: Vec<String> = info.def.enums.iter().map(|e| e.0.clone()).collect();
        let mut vals = Vec::new();
        for n in &names {
            vals.extend(it.enum_member(&info, n)?);
        }
        let all = if vals.is_empty() { crate::containers::empty() } else { it.call_named("vertcat", vals, 1)?.swap_remove(0) };
        let mut out = vec![all];
        if nargout > 1 {
            out.push(names_cell(&names));
        }
        Ok(out)
    });
    let add = |it: &mut Interpreter, a: Vec<Value>| -> Result<Vec<Value>> {
        // addlistener(obj, "Event", cb) or addlistener(obj, "Prop", "PostSet", cb)
        // the property names: one text, or several in a cell array or string array
        let names = |v: &Value| -> Option<Vec<String>> {
            match v {
                Value::Cell(c) => c.data.iter().map(|x| x.text().map(str::to_string)).collect(),
                Value::Strs(s) => Some(s.data.clone()),
                v => v.text().map(|t| vec![t.to_string()]),
            }
        };
        let (props, event, cb) = match (a.get(1), a.get(2), a.get(3)) {
            (Some(p), Some(e), Some(cb)) if e.text().is_some() && names(p).is_some_and(|n| !n.is_empty()) => (names(p).unwrap_or_default(), e.text().unwrap_or_default().to_string(), cb),
            (Some(e), Some(cb), None) if e.text().is_some() => (Vec::new(), e.text().unwrap_or_default().to_string(), cb),
            _ => {
                return Err(Error::msg("addlistener needs an object, an event name and a callback")
                    .hint("addlistener(obj, \"Changed\", @(src, evt) …) or addlistener(obj, \"Prop\", \"PostSet\", @(src, evt) …)"))
            }
        };
        let Some(src) = a.first() else { return Err(Error::msg("addlistener needs an object")) };
        // an array of objects: one listener on each of them
        let srcs = handle_elems(src).unwrap_or_else(|| vec![src.clone()]);
        if srcs.is_empty() {
            return Err(Error::msg("addlistener needs at least one object"));
        }
        let mut objs = Vec::new();
        for s in &srcs {
            if props.is_empty() {
                objs.push(event_source(it, s, &event)?.0);
            } else {
                for p in &props {
                    let o = property_source(it, s, p, &event)?;
                    if !objs.iter().any(|x: &Rc<dyn Object>| Rc::ptr_eq(x, &o)) {
                        objs.push(o);
                    }
                }
            }
        }
        if !matches!(cb, Value::Func(_)) {
            return Err(Error::msg("The callback must be a function handle, such as @(src, evt) …"));
        }
        let sources = objs.iter().map(Rc::downgrade).collect();
        let l = Rc::new(ListenerObj { event, properties: props, callback: cb.clone(), enabled: std::cell::Cell::new(true), ended: std::cell::Cell::new(false), sources });
        for o in &objs {
            if let Some(h) = o.as_any().downcast_ref::<HandleObj>() {
                h.listeners.borrow_mut().push(l.clone());
            }
        }
        Ok(vec![handle_val(Handle::Object(ObjRef(l)))])
    };
    it.register(
        "addlistener",
        "lh = addlistener(obj, \"Event\", @(src, evt) …) — call the function each time notify(obj, \"Event\") runs; delete(lh) stops it.\n  addlistener(obj, \"Prop\", \"PostSet\", @(src, evt) …) — each time property Prop (SetObservable) is set; also PreSet,\n  and PreGet/PostGet for a GetObservable property. src.Name is the property, evt.AffectedObject the object.\n  Every handle class has the event ObjectBeingDestroyed, which delete(obj) fires.\n  obj may be an array of objects and Prop a list of names ({\"A\", \"B\"}): one listener for all of them.",
        move |it, a, _| add(it, a),
    );
    it.register("listener", "lh = listener(obj, \"Event\", @(src, evt) …) — the same as addlistener here", move |it, a, _| add(it, a));
    it.register("notify", "notify(obj, \"Event\") or notify(obj, \"Event\", data) — call the listeners of an event; data is an object of a class derived from event.EventData", |it, a, _| {
        let (Some(src), Some(event)) = (a.first().cloned(), a.get(1).and_then(Value::text).map(str::to_string)) else {
            return Err(Error::msg("notify needs an object and an event name"));
        };
        let (o, _) = event_source(it, &src, &event)?;
        // the event data: the object given, or an event.EventData with EventName and Source
        let data = match a.get(2) {
            Some(d) if is_user_handle(d) => {
                if let Value::Handle(h) = d {
                    crate::handles::set_property(h, "EventName", &Value::Char(event.clone()))?;
                    crate::handles::set_property(h, "Source", &src)?;
                }
                d.clone()
            }
            Some(_) => return Err(Error::msg("notify: the event data must be an object of a class derived from event.EventData")),
            None => {
                let mut st = StructArray::scalar(vec![("EventName".into(), Value::Char(event.clone())), ("Source".into(), src.clone())]);
                st.class = Some(Rc::from("event.EventData"));
                struct_val(st)
            }
        };
        it.fire(&o, &event, None, src, data)?;
        Ok(vec![])
    });
    it.register("copy", "c = copy(obj) — a new handle object with the same property values, for a class derived from matlab.mixin.Copyable;\n  its copyElement method, if it has one, makes each copy (start it with cp = copyElement@matlab.mixin.Copyable(obj))", |it, a, _| {
        let Some(v) = a.first() else { return Err(Error::msg("copy needs an object")) };
        let info = class_of(v).and_then(|c| it.classes.get(&c).cloned()).filter(|i| i.derives_from("matlab.mixin.Copyable"));
        let Some(info) = info else {
            return Err(Error::msg("copy needs an object of a class derived from matlab.mixin.Copyable").hint("start the class with `classdef Name < matlab.mixin.Copyable`"));
        };
        if let Some(c) = deleted_in(v) {
            return Err(deleted_error(c));
        }
        let mut outs = Vec::new();
        for e in object_elems(v) {
            outs.push(match info.method("copyElement") {
                Some((f, owner)) => it.run_method(&f, &owner, vec![e], 1, None)?.into_iter().next().unwrap_or_else(crate::containers::empty),
                None => shallow_copy(&e),
            });
        }
        let dims = v.dims();
        Ok(vec![it.joined_objects(outs, &dims)?])
    });
    it.register("addprop", "p = addprop(obj, \"name\") — give the object a new property, [] at first, for a class derived from dynamicprops", |it, a, _| {
        let (Some(v), Some(n)) = (a.first(), a.get(1).and_then(Value::text)) else { return Err(Error::msg("addprop needs an object and a property name")) };
        let info = class_of(v).and_then(|c| it.classes.get(&c).cloned()).filter(|i| i.derives_from("dynamicprops"));
        let (Some(info), Some(o)) = (info, handle_obj(v)) else {
            return Err(Error::msg("addprop needs an object of a class derived from dynamicprops").hint("start the class with `classdef Name < dynamicprops`"));
        };
        let valid = n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(Error::msg(format!("`{n}` is not a valid property name")));
        }
        if info.prop(n).is_some() || o.property(n).is_some() {
            return Err(Error::msg(format!("The object already has a property `{n}`")));
        }
        if let Some(h) = o.as_any().downcast_ref::<HandleObj>() {
            if h.deleted.get() {
                return Err(deleted_error(h.class));
            }
            let mut p = h.props.borrow_mut();
            p.fields.push(n.to_string());
            p.elems.iter_mut().for_each(|e| e.push(crate::containers::empty()));
        }
        let mut meta = StructArray::scalar(vec![("Name".into(), Value::Char(n.into()))]);
        meta.class = Some(Rc::from("meta.DynamicProperty"));
        Ok(vec![struct_val(meta)])
    });
    it.register("metaclass", "m = metaclass(obj) or metaclass(\"Name\") — what the class declares: m.Name, m.SuperclassList (names), m.Abstract, m.Handle,\n  m.PropertyList and m.MethodList (struct arrays with Name and attributes), m.EventList", |it, a, _| {
        let info = match a.first() {
            Some(v) if is_object(v) => it.classes.get(&class_of(v).unwrap_or_default()).cloned(),
            Some(v) => match v.text() {
                Some(n) => it.class_info(n)?,
                None => None,
            },
            None => None,
        };
        let info = info.ok_or_else(|| Error::msg("metaclass needs an object or the name of a class"))?;
        Ok(vec![meta_class(&info)])
    });
    it.register("isvalid", "isvalid(h) — true for each handle object that delete has not ended (a logical array the size of h)", |_, a, _| {
        let Some(v) = a.first() else { return Err(Error::msg("isvalid needs a handle object")) };
        let alive = |h: &Value| match handle_obj(h) {
            Some(o) => o.as_any().downcast_ref::<HandleObj>().is_none_or(|h| !h.deleted.get()),
            // a listener is valid until delete(lh) or the end of its object
            None => match h {
                Value::Handle(hh) => match &*hh.borrow() {
                    Handle::Object(o) => o.0.as_any().downcast_ref::<ListenerObj>().is_none_or(|l| !l.ended.get()),
                    _ => true,
                },
                _ => true,
            },
        };
        if let Some(hs) = handle_elems(v) {
            let d = v.dims();
            let m = crate::matrix::Matrix::new(d.first().copied().unwrap_or(1), d.get(1).copied().unwrap_or(1), hs.iter().map(|h| if alive(h) { 1.0 } else { 0.0 }).collect());
            return Ok(vec![Value::Bool(m)]);
        }
        match v {
            Value::Handle(_) => Ok(vec![Value::boolean(alive(v))]),
            _ => Err(Error::msg("isvalid needs handle objects").hint("only objects of handle classes can be deleted")),
        }
    });
    // delete(lh) detaches a listener; delete(obj) runs the class's delete method if any
    let detach = |a: &[Value]| -> bool {
        let Some(Value::Handle(h)) = a.first() else { return false };
        let Handle::Object(o) = &*h.borrow() else { return false };
        let Some(l) = o.0.as_any().downcast_ref::<ListenerObj>() else { return false };
        for src in l.sources.iter().filter_map(std::rc::Weak::upgrade) {
            if let Some(ho) = src.as_any().downcast_ref::<HandleObj>() {
                ho.listeners.borrow_mut().retain(|x| !std::ptr::eq(Rc::as_ptr(x), l));
            }
        }
        l.enabled.set(false);
        l.ended.set(true);
        true
    };
    match it.builtin_fn("delete") {
        Some(orig) => {
            let help = it.builtin_help("delete").unwrap_or("").to_string() + "\n  delete(lh) detaches the listener lh.";
            it.register("delete", Box::leak(help.into_boxed_str()), move |it, a, nargout| if detach(&a) { Ok(vec![]) } else { orig(it, a, nargout) });
        }
        None => it.register("delete", "delete(lh) — detach the listener lh", move |_, a, _| {
            if detach(&a) {
                Ok(vec![])
            } else {
                Err(Error::msg("delete needs a listener here"))
            }
        }),
    }
    it.register("ismethod", "ismethod(obj, \"name\") — true if the object's class has that method", |it, a, _| {
        let has = match (a.first().and_then(class_of), a.get(1).and_then(Value::text)) {
            (Some(c), Some(n)) => it.classes.get(&c).cloned().is_some_and(|i| i.method_names().iter().any(|m| m == n)),
            _ => false,
        };
        Ok(vec![Value::boolean(has)])
    });
    it.register("isprop", "isprop(obj, \"name\") — true if the object has that property and the caller may read it", |it, a, _| {
        let has = match (a.first(), a.get(1).and_then(Value::text)) {
            (Some(o), Some(n)) if is_object(o) => {
                // hidden properties are properties too
                let hidden = class_of(o).and_then(|c| it.classes.get(&c).cloned()).and_then(|i| i.prop(n)).is_some_and(|(d, k)| d.def.props[k].hidden && it.may_access(d.def.props[k].get_access, &d));
                hidden || readable_names(it, o).iter().any(|p| p == n)
            }
            (Some(Value::Handle(h)), Some(n)) => crate::handles::property(&h.borrow(), n).is_some(),
            _ => false,
        };
        Ok(vec![Value::boolean(has)])
    });
    it.register("findprop", "p = findprop(obj, \"name\") — the property's description (p.Name, p.GetAccess, p.SetObservable, p.DefiningClass, …)\n  as in metaclass(obj).PropertyList; [] when the object has no such property", |it, a, _| {
        let (Some(v), Some(n)) = (a.first(), a.get(1).and_then(Value::text)) else { return Err(Error::msg("findprop needs an object and a property name")) };
        let Some(info) = class_of(v).and_then(|c| it.classes.get(&c).cloned()) else { return Err(Error::msg("findprop needs an object of a class")) };
        let Value::Struct(meta) = meta_class(&info) else { return Ok(vec![crate::containers::empty()]) };
        if let Some(Value::Struct(list)) = meta.get(0, "PropertyList") {
            if let Some(k) = (0..list.numel()).find(|&k| list.get(k, "Name").and_then(Value::text) == Some(n)) {
                let mut p = list.element(k);
                p.class = Some(Rc::from("meta.property"));
                return Ok(vec![struct_val(p)]);
            }
        }
        // a property added by addprop
        if handle_obj(v).is_some_and(|o| o.property(n).is_some()) {
            let mut p = StructArray::scalar(vec![("Name".into(), Value::Char(n.into()))]);
            p.class = Some(Rc::from("meta.DynamicProperty"));
            return Ok(vec![struct_val(p)]);
        }
        Ok(vec![crate::containers::empty()])
    });
    it.register(
        "findobj",
        "h = findobj(objs, \"Prop\", value, …) — the handle objects of objs whose property Prop equals value (every pair must match)\n  findobj(objs, \"-property\", \"Prop\") — those that have the property; findobj(objs, \"-regexp\", \"Prop\", pattern) — whose text matches;\n  join tests with \"-and\" (the default), \"-or\" and \"-xor\", and put \"-not\" before one to turn it round. findobj(objs) gives all of them, as a column",
        |it, a, _| {
            let Some(v) = a.first() else { return Err(Error::msg("findobj needs handle objects")) };
            let elems = match handle_elems(v) {
                Some(hs) => hs,
                None if is_user_handle(v) => vec![v.clone()],
                None => return Err(Error::msg("findobj needs handle objects (of a class derived from handle)")),
            };
            // the tests, each joined to the ones before by -and, -or or -xor, and maybe negated
            enum Test {
                Equals(String, Value),
                Has(String),
                Matches(String, Value),
            }
            #[derive(Clone, Copy)]
            enum Join {
                And,
                Or,
                Xor,
            }
            let mut tests: Vec<(Join, bool, Test)> = Vec::new();
            let (mut join, mut not) = (Join::And, false);
            let mut rest = a[1..].iter();
            while let Some(k) = rest.next() {
                let key = k.text().ok_or_else(|| Error::msg("findobj: give property names and values in pairs"))?;
                let name = |rest: &mut std::slice::Iter<Value>, what: &str| rest.next().and_then(Value::text).map(str::to_string).ok_or_else(|| Error::msg(format!("findobj: \"{what}\" needs a property name")));
                let test = match key.to_ascii_lowercase().as_str() {
                    "-and" => {
                        join = Join::And;
                        continue;
                    }
                    "-or" => {
                        join = Join::Or;
                        continue;
                    }
                    "-xor" => {
                        join = Join::Xor;
                        continue;
                    }
                    "-not" => {
                        not = !not;
                        continue;
                    }
                    "-property" => Test::Has(name(&mut rest, "-property")?),
                    "-regexp" => {
                        let n = name(&mut rest, "-regexp")?;
                        let pat = rest.next().ok_or_else(|| Error::msg("findobj: \"-regexp\" needs a property name and a pattern"))?;
                        Test::Matches(n, pat.clone())
                    }
                    o if o.starts_with('-') => return Err(Error::msg(format!("findobj: the option `{key}` is not supported here")).hint("use \"Prop\", value pairs, \"-property\", \"-regexp\", \"-and\", \"-or\", \"-xor\" and \"-not\"")),
                    _ => {
                        let val = rest.next().ok_or_else(|| Error::msg(format!("findobj: the property `{key}` needs a value")))?;
                        Test::Equals(key.to_string(), val.clone())
                    }
                };
                tests.push((join, not, test));
                (join, not) = (Join::And, false);
            }
            let mut found = Vec::new();
            for e in elems {
                if deleted_in(&e).is_some() {
                    continue;
                }
                // a property the caller may not read counts as missing
                let get = |it: &mut Interpreter, n: &str| match it.object_get(&e, n) {
                    Ok(Some(v)) => v.into_iter().next(),
                    Ok(None) => stored(&e, n),
                    Err(_) => None,
                };
                let mut acc: Option<bool> = None;
                for (join, not, test) in &tests {
                    let r = match test {
                        Test::Has(n) => get(it, n).is_some(),
                        Test::Equals(n, w) => match get(it, n) {
                            Some(g) => it.call_named("isequal", vec![g, w.clone()], 1)?.first().is_some_and(Value::is_true),
                            None => false,
                        },
                        Test::Matches(n, pat) => match get(it, n) {
                            Some(g) if g.text().is_some() => {
                                let m = it.call_named("regexp", vec![g, pat.clone(), Value::Char("once".into())], 1)?;
                                m.first().is_some_and(|v| { let (r, c) = v.size(); r * c > 0 })
                            }
                            _ => false,
                        },
                    } != *not;
                    acc = Some(match (acc, join) {
                        (None, _) => r,
                        (Some(x), Join::And) => x && r,
                        (Some(x), Join::Or) => x || r,
                        (Some(x), Join::Xor) => x != r,
                    });
                }
                if acc.unwrap_or(true) {
                    found.push(e);
                }
            }
            let n = found.len();
            if n == 0 {
                return Ok(vec![crate::containers::empty()]);
            }
            Ok(vec![it.joined_objects(found, &[n, 1])?])
        },
    );
}

/// The object behind `src` and its class, when the class (or one above) declares `event`.
fn event_source(it: &Interpreter, src: &Value, event: &str) -> Result<(Rc<dyn Object>, Rc<ClassInfo>)> {
    let Some(o) = handle_obj(src) else {
        return Err(Error::msg("Events need an object of a handle class").hint("start the class with `classdef Name < handle`"));
    };
    if let Some(c) = deleted_in(src) {
        return Err(deleted_error(c));
    }
    let info = it.classes.get(o.class()).cloned().ok_or_else(|| Error::msg(format!("`{}` is not a known class", o.class())))?;
    if event != "ObjectBeingDestroyed" && !info.lineage().iter().any(|c| c.def.events.iter().any(|e| e == event)) {
        return Err(Error::msg(format!("Class `{}` has no event `{event}`", info.def.name)).hint("declare it in an events block of the classdef"));
    }
    Ok((o, info))
}

/// A new handle object with `v`'s property values (no listeners); any other value as it is.
fn shallow_copy(v: &Value) -> Value {
    match handle_obj(v) {
        Some(o) => match o.as_any().downcast_ref::<HandleObj>() {
            Some(h) => handle_val(Handle::Object(ObjRef(Rc::new(HandleObj::new(h.class, h.props.borrow().clone()))))),
            None => v.clone(),
        },
        None => v.clone(),
    }
}

/// `metaclass(obj)`: a struct tagged `meta.class` describing class `info`.
fn meta_class(info: &Rc<ClassInfo>) -> Value {
    let text = |s: &str| Value::Char(s.to_string());
    let tagged = |mut st: StructArray, class: &str| {
        st.class = Some(Rc::from(class));
        struct_val(st)
    };
    let list = |rows: Vec<Vec<(String, Value)>>, class: &str| {
        let fields: Vec<String> = rows.first().map(|r| r.iter().map(|(n, _)| n.clone()).collect()).unwrap_or_default();
        let n = rows.len();
        let elems = rows.into_iter().map(|r| r.into_iter().map(|(_, v)| v).collect()).collect();
        tagged(StructArray { nd: Vec::new(), class: None, rows: n, cols: if n == 0 { 0 } else { 1 }, fields, elems }, class)
    };
    let mut props = Vec::new();
    for c in info.ancestry() {
        for p in &c.def.props {
            if props.iter().any(|r: &Vec<(String, Value)>| matches!(&r[0].1, Value::Char(n) if *n == p.name)) {
                continue;
            }
            props.push(vec![
                ("Name".into(), text(&p.name)),
                ("GetAccess".into(), text(visibility_name(p.get_access))),
                ("SetAccess".into(), text(visibility_name(p.set_access))),
                ("Dependent".into(), Value::boolean(p.dependent)),
                ("Constant".into(), Value::boolean(p.constant)),
                ("Hidden".into(), Value::boolean(p.hidden)),
                ("SetObservable".into(), Value::boolean(p.set_observable)),
                ("GetObservable".into(), Value::boolean(p.get_observable)),
                ("DefiningClass".into(), text(&c.def.name)),
            ]);
        }
    }
    let mut methods = Vec::new();
    for c in info.lineage() {
        let own = c.methods().map(|f| (f.name.clone(), false)).chain(c.statics().map(|f| (f.name.clone(), true))).chain(c.def.abstract_methods.iter().map(|n| (n.clone(), false)));
        for (n, is_static) in own {
            if n.starts_with("get.") || n.starts_with("set.") || methods.iter().any(|r: &Vec<(String, Value)>| matches!(&r[0].1, Value::Char(m) if *m == n)) {
                continue;
            }
            let access = c.def.method_access.iter().find(|(m, _)| *m == n).map(|(_, a)| *a).unwrap_or_default();
            methods.push(vec![
                ("Name".into(), text(&n)),
                ("Static".into(), Value::boolean(is_static)),
                ("Abstract".into(), Value::boolean(c.def.abstract_methods.contains(&n))),
                ("Sealed".into(), Value::boolean(c.def.sealed_methods.contains(&n))),
                ("Access".into(), text(visibility_name(access))),
                ("DefiningClass".into(), text(&c.def.name)),
            ]);
        }
    }
    let mut events = Vec::new();
    for c in info.lineage() {
        for e in &c.def.events {
            events.push(vec![("Name".into(), text(e)), ("DefiningClass".into(), text(&c.def.name))]);
        }
    }
    let supers: Vec<Value> = info.def.supers.iter().map(|s| text(s)).collect();
    let st = StructArray::scalar(vec![
        ("Name".into(), text(&info.def.name)),
        ("Abstract".into(), Value::boolean(info.def.abstract_class || !info.abstract_missing().is_empty())),
        ("Sealed".into(), Value::boolean(info.def.sealed)),
        ("Handle".into(), Value::boolean(info.handle)),
        ("Enumeration".into(), Value::boolean(!info.def.enums.is_empty())),
        ("SuperclassList".into(), crate::containers::cell_val(crate::containers::CellArray::column(supers))),
        ("PropertyList".into(), list(props, "meta.property")),
        ("MethodList".into(), list(methods, "meta.method")),
        ("EventList".into(), list(events, "meta.event")),
    ]);
    tagged(st, "meta.class")
}

/// The word MATLAB's metaclass shows for an access level.
fn visibility_name(v: Visibility) -> &'static str {
    match v {
        Visibility::Public => "public",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
        Visibility::Immutable => "immutable",
    }
}

/// The object behind `src` for a listener of property event `event` of property `prop`.
fn property_source(it: &Interpreter, src: &Value, prop: &str, event: &str) -> Result<Rc<dyn Object>> {
    let Some(o) = handle_obj(src) else {
        return Err(Error::msg("Property events need an object of a handle class").hint("start the class with `classdef Name < handle`"));
    };
    if let Some(c) = deleted_in(src) {
        return Err(deleted_error(c));
    }
    let info = it.classes.get(o.class()).cloned().ok_or_else(|| Error::msg(format!("`{}` is not a known class", o.class())))?;
    let Some((decl, k)) = info.prop(prop) else { return Err(unknown_property(&info.def.name, prop)) };
    let p = &decl.def.props[k];
    let (ok, attr) = match event {
        "PreSet" | "PostSet" => (p.set_observable, "SetObservable"),
        "PreGet" | "PostGet" => (p.get_observable, "GetObservable"),
        _ => return Err(Error::msg(format!("`{event}` is not a property event")).hint("use PreSet, PostSet, PreGet or PostGet")),
    };
    if !ok {
        return Err(Error::msg(format!("Property `{prop}` of class `{}` is not {attr}", info.def.name)).hint(format!("declare it in a `properties ({attr})` block")));
    }
    Ok(o)
}

/// The property names of object `v` the code running now may read (dependent ones too).
fn readable_names(it: &Interpreter, v: &Value) -> Vec<String> {
    let Some(info) = class_of(v).and_then(|c| it.classes.get(&c).cloned()) else { return props_of(v).fields };
    let mut names: Vec<String> = Vec::new();
    for c in info.ancestry().into_iter() {
        for p in c.def.props.iter().filter(|p| !p.constant && !p.hidden) {
            if it.may_access(p.get_access, &c) && !names.contains(&p.name) {
                names.push(p.name.clone());
            }
        }
    }
    // properties addprop added
    for f in props_of(v).fields {
        if info.prop(&f).is_none() && !names.contains(&f) {
            names.push(f);
        }
    }
    names
}

/// An object's properties as a plain struct.
fn props_of(v: &Value) -> StructArray {
    match v {
        Value::Struct(s) => {
            let mut st = StructArray { class: None, ..(**s).clone() };
            if let Some(k) = st.field_index(MEMBER) {
                st.fields.remove(k);
                st.elems.iter_mut().for_each(|e| {
                    e.remove(k);
                });
            }
            st
        }
        _ => match handle_obj(v) {
            Some(o) => o.as_any().downcast_ref::<HandleObj>().map(|h| h.props.borrow().clone()).unwrap_or_default(),
            None => StructArray::default(),
        },
    }
}

/// The member names of an array of enumeration members, with its dims.
/// The objects of a handle or an array of handles (as addresses), with the dims.
fn handle_ids(v: &Value) -> Option<(Vec<*const u8>, Vec<usize>)> {
    let addr = |h: &Value| handle_obj(h).map(|o| Rc::as_ptr(&o) as *const u8);
    if let Some(a) = addr(v) {
        return Some((vec![a], vec![1, 1]));
    }
    let Value::Struct(st) = v else { return None };
    let k = st.field_index(HANDLE)?;
    Some((st.elems.iter().map(|e| addr(&e[k])).collect::<Option<_>>()?, st.dims()))
}

/// The hidden field of an array of handle objects: an array of handles is a struct array
/// tagged with the class, one handle per element in this field. One element alone is
/// always kept as the handle itself.
const HANDLE: &str = "#handle";

/// A handle object as a 1×1 array of handles; any other value as it is.
pub(crate) fn handle_form(v: Value) -> Value {
    match handle_obj(&v) {
        Some(o) => {
            let mut st = StructArray::scalar(vec![(HANDLE.to_string(), v)]);
            st.class = Some(Rc::from(o.class()));
            struct_val(st)
        }
        None => v,
    }
}

/// A 1×1 array of handles as the handle itself; any other value as it is.
pub(crate) fn from_handle_form(v: Value) -> Value {
    match &v {
        Value::Struct(st) if st.numel() == 1 && st.fields.len() == 1 && st.fields[0] == HANDLE && st.class.is_some() => st.elems[0][0].clone(),
        _ => v,
    }
}

/// Is `v` a handle object of a user class?
pub(crate) fn is_user_handle(v: &Value) -> bool {
    matches!(v, Value::Handle(_)) && handle_obj(v).is_some()
}

/// The handles of an array of handles, in order.
fn handle_elems(v: &Value) -> Option<Vec<Value>> {
    let Value::Struct(st) = v else { return None };
    let k = st.field_index(HANDLE).filter(|_| st.class.is_some())?;
    Some(st.elems.iter().map(|e| e[k].clone()).collect())
}

/// The field an enumeration member's name is saved in (a MAT file's field names are
/// MATLAB names).
const SAVED_MEMBER: &str = "EnumerationMember_";

/// The field that marks a struct a class's `saveobj` method gave: `load` passes it to the
/// class's `loadobj`.
const BY_SAVEOBJ: &str = "SavedBySaveobj_";

/// The elements of an object array, each as a value of its own.
fn object_elems(v: &Value) -> Vec<Value> {
    match (handle_elems(v), v) {
        (Some(hs), _) => hs,
        (None, Value::Struct(st)) if st.numel() != 1 => (0..st.numel()).map(|k| struct_val(st.element(k))).collect(),
        _ => vec![v.clone()],
    }
}

impl Interpreter {
    /// `v` as `save` writes it: an object (value or handle, or an array of them) as a
    /// struct array of its properties tagged with its class, inside cells and struct fields
    /// too. A class with a `saveobj` method gets each object through it first; a struct it
    /// gives is saved marked for `loadobj`.
    pub(crate) fn saved_form(&mut self, v: &Value) -> Result<Value> {
        let info = class_of(v).and_then(|c| self.classes.get(&c).cloned()).filter(|i| i.def.enums.is_empty());
        let Some((info, (f, owner))) = info.and_then(|i| i.method("saveobj").map(|m| (i, m))) else { return self.plain_saved(v) };
        let mut parts = Vec::new();
        for e in object_elems(v) {
            let out = self.run_method(&f, &owner, vec![e], 1, None)?.into_iter().next().unwrap_or_else(crate::containers::empty);
            let st = match &out {
                Value::Struct(s) if s.class.is_none() && s.numel() == 1 => {
                    let mut s = (**s).clone();
                    s.fields.push(BY_SAVEOBJ.into());
                    s.elems[0].push(Value::boolean(true));
                    for x in s.elems.iter_mut().flatten() {
                        *x = self.saved_form(x)?;
                    }
                    s
                }
                _ if class_of(&out).as_deref() == Some(info.def.name.as_str()) => match self.plain_saved(&out)? {
                    Value::Struct(s) => (*s).clone(),
                    _ => StructArray::default(),
                },
                _ => {
                    return Err(Error::msg(format!("saveobj of class `{}` must return a struct or the object", info.def.name)));
                }
            };
            parts.push(st);
        }
        let mut whole = joined(parts, &info.def.name)?;
        if whole.numel() == v.dims().iter().product::<usize>() {
            whole = whole.with_dims(&v.dims());
        }
        Ok(struct_val(whole))
    }

    /// [`saved_form`](Self::saved_form) without the `saveobj` method for `v` itself.
    fn plain_saved(&mut self, v: &Value) -> Result<Value> {
        if let Some(o) = handle_obj(v) {
            let mut st = o.as_any().downcast_ref::<HandleObj>().map(|h| h.props.borrow().clone()).unwrap_or_default();
            st.class = Some(Rc::from(o.class()));
            return self.plain_saved(&struct_val(st));
        }
        Ok(match v {
            Value::Struct(arr) if handle_elems(v).is_some() => {
                let mut parts = Vec::new();
                for h in handle_elems(v).unwrap_or_default() {
                    if let Value::Struct(s) = self.plain_saved(&h)? {
                        parts.push((*s).clone());
                    }
                }
                struct_val(joined(parts, arr.class.as_deref().unwrap_or_default())?.with_dims(&arr.dims()))
            }
            Value::Struct(st) => {
                let mut st = (**st).clone();
                for f in st.fields.iter_mut().filter(|f| *f == MEMBER) {
                    *f = SAVED_MEMBER.to_string();
                }
                for x in st.elems.iter_mut().flatten() {
                    *x = self.saved_form(x)?;
                }
                struct_val(st)
            }
            Value::Cell(c) => {
                let mut c = (**c).clone();
                for x in c.data.iter_mut() {
                    *x = self.saved_form(x)?;
                }
                crate::containers::cell_val(c)
            }
            _ => v.clone(),
        })
    }

    /// A value `load` read, with the objects `saved_form` wrote made again: a struct tagged
    /// with a handle class becomes handle objects (new ones), an enumeration member gets
    /// its member back, and a class's static `loadobj` method gets each object (or the
    /// struct its `saveobj` gave). A class not on the path leaves a struct tagged with
    /// its name.
    pub(crate) fn restored_form(&mut self, v: Value) -> Result<Value> {
        Ok(match v {
            Value::Cell(c) => {
                let mut c = (*c).clone();
                for x in c.data.iter_mut() {
                    *x = self.restored_form(std::mem::replace(x, crate::containers::empty()))?;
                }
                crate::containers::cell_val(c)
            }
            Value::Struct(st) => {
                let mut st = (*st).clone();
                for x in st.elems.iter_mut().flatten() {
                    *x = self.restored_form(std::mem::replace(x, crate::containers::empty()))?;
                }
                let Some(class) = st.class.clone() else { return Ok(struct_val(st)) };
                let hooked = st.remove_field(BY_SAVEOBJ);
                for f in st.fields.iter_mut().filter(|f| *f == SAVED_MEMBER) {
                    *f = MEMBER.to_string();
                }
                // a MAT file's text is char: an object's char properties stay char
                for x in st.elems.iter_mut().flatten() {
                    if let Value::Str(t) = x {
                        *x = Value::Char(std::mem::take(t));
                    }
                }
                let info = self.class_info(&class).ok().flatten();
                let loadobj = info.as_ref().and_then(|i| i.static_method("loadobj").or_else(|| i.method("loadobj")));
                let dims = st.dims();
                if hooked {
                    // the struct saveobj gave goes to loadobj; with no loadobj it stays a struct
                    st.class = None;
                    let Some((f, owner)) = loadobj else { return Ok(struct_val(st)) };
                    let mut outs = Vec::new();
                    for k in 0..st.numel() {
                        let out = self.run_method(&f, &owner, vec![struct_val(st.element(k))], 1, None)?;
                        outs.push(out.into_iter().next().unwrap_or_else(crate::containers::empty));
                    }
                    return self.joined_objects(outs, &dims);
                }
                let obj = match &info {
                    Some(info) if info.handle => {
                        let hs: Vec<Value> = (0..st.numel())
                            .map(|k| {
                                let mut e = st.element(k);
                                e.class = None;
                                handle_val(Handle::Object(ObjRef(Rc::new(HandleObj::new(intern(&class), e)))))
                            })
                            .collect();
                        let arr = StructArray { nd: Vec::new(), class: Some(class), rows: st.rows, cols: st.cols, fields: vec![HANDLE.into()], elems: hs.into_iter().map(|h| vec![h]).collect() };
                        from_handle_form(struct_val(arr.with_dims(&dims)))
                    }
                    _ => struct_val(st),
                };
                match loadobj {
                    Some((f, owner)) => {
                        let mut outs = Vec::new();
                        for e in object_elems(&obj) {
                            let out = self.run_method(&f, &owner, vec![e], 1, None)?;
                            outs.push(out.into_iter().next().unwrap_or_else(crate::containers::empty));
                        }
                        self.joined_objects(outs, &dims)?
                    }
                    None => obj,
                }
            }
            v => v,
        })
    }

    /// Objects `loadobj` gave, one per element, as one array of size `dims`.
    fn joined_objects(&mut self, mut outs: Vec<Value>, dims: &[usize]) -> Result<Value> {
        if outs.len() == 1 {
            return Ok(outs.swap_remove(0));
        }
        let row = self.call_named("horzcat", outs, 1)?.swap_remove(0);
        if dims.len() <= 2 && dims.first() == Some(&1) {
            return Ok(row);
        }
        let d = Value::Num(crate::matrix::Matrix::new(1, dims.len(), dims.iter().map(|&x| x as f64).collect()));
        Ok(self.call_named("reshape", vec![row, d], 1)?.swap_remove(0))
    }
}

/// Scalar structs with the same fields as one 1×N struct array tagged with `class`.
fn joined(parts: Vec<StructArray>, class: &str) -> Result<StructArray> {
    let fields = parts.first().map(|p| p.fields.clone()).unwrap_or_default();
    if parts.iter().any(|p| p.fields != fields) {
        return Err(Error::msg(format!("Cannot save the `{class}` array: its elements were saved with different fields")).hint("saveobj must give each element a struct with the same fields"));
    }
    let n = parts.len();
    let elems = parts.into_iter().map(|p| p.elems.into_iter().next().unwrap_or_default()).collect();
    Ok(StructArray { nd: Vec::new(), class: Some(Rc::from(class)), rows: 1, cols: n, fields, elems })
}

fn members(v: &Value) -> Option<(Vec<String>, Vec<usize>)> {
    let Value::Struct(st) = v else { return None };
    let k = st.field_index(MEMBER)?;
    Some((st.elems.iter().map(|e| e[k].text().unwrap_or_default().to_string()).collect(), st.dims()))
}

fn names_cell(names: &[String]) -> Value {
    crate::containers::cell_val(crate::containers::CellArray::column(names.iter().map(|n| Value::Char(n.clone())).collect()))
}
