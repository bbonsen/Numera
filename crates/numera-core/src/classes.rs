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
//! superclasses; objects saved in MAT files ([`saved_form`], [`Interpreter::restored_form`]).
//! Not yet: property events (`SetObservable`), deleting handle objects (`isvalid`),
//! `saveobj`/`loadobj`.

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
}

/// A listener: what `addlistener(obj, "Event", @callback)` gives back. `notify` calls the
/// callback with the source object and the event data while `Enabled` is true;
/// `delete(lh)` detaches it.
#[derive(Debug)]
pub(crate) struct ListenerObj {
    event: String,
    callback: Value,
    enabled: std::cell::Cell<bool>,
    source: std::rc::Weak<dyn Object>,
}

impl Object for ListenerObj {
    fn class(&self) -> &'static str {
        "event.listener"
    }
    fn display(&self, name: &str) -> String {
        let mut out = if name.is_empty() { String::new() } else { format!("{name} =\n") };
        out.push_str(&format!("  listener for event `{}` (Enabled: {})\n", self.event, self.enabled.get()));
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
            "Source" => self.source.upgrade().map(|o| handle_val(Handle::Object(ObjRef(o)))).unwrap_or_else(crate::containers::empty),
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
        object_text(name, self.class, &self.props.borrow())
    }
    fn describe(&self) -> String {
        format!("1×1 {}", self.class)
    }
    fn property(&self, name: &str) -> Option<Value> {
        self.props.borrow().get(0, name).cloned()
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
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
                // event data: a handle class with EventName and Source (set by notify)
                "event.EventData" => handle = true,
                other => {
                    let p = self.class_info(other)?.ok_or_else(|| Error::msg(format!("{}: superclass `{other}` is not defined", def.name)))?;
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
            || def.props.iter().any(|p| p.dependent || p.get_access != Visibility::Public || p.set_access != Visibility::Public || validated(p))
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
            handle_val(Handle::Object(ObjRef(Rc::new(HandleObj { class: intern(&info.def.name), props: RefCell::new(st), listeners: RefCell::new(Vec::new()) }))))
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
        let Some((f, info)) = found else { return Ok(Err(args)) };
        self.check_method_access(&info, name)?;
        self.run_method(&f, &info, args, nargout, None).map(Ok)
    }

    /// `obj@Super(args)` in a constructor (the superclass's constructor, run on the object
    /// being made) and `m@Super(obj, args)` in a method (the superclass's method `m`).
    pub(crate) fn call_super(&mut self, name: &str, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        let (left, sup) = name.split_once('@').unwrap_or((name, ""));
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
        let Some(info) = self.classes.get(&class).cloned() else { return Err(unknown_property(&class, name)) };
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
        if !inside {
            if let Some((f, owner)) = info.method(&format!("get.{name}")) {
                let out = self.run_method(&f, &owner, vec![obj.clone()], 1, Some(name.to_string()))?;
                return match out.into_iter().next() {
                    Some(v) => Ok(Some(vec![v])),
                    None => Err(Error::msg(format!("get.{name} gave no value"))),
                };
            }
        }
        if p.dependent {
            return Err(Error::msg(format!("The dependent property `{name}` of class `{}` has no get method", info.def.name))
                .hint(format!("add `function v = get.{name}(obj)` to a methods block")));
        }
        Ok(Some(vec![stored(obj, name).ok_or_else(|| unknown_property(&info.def.name, name))?]))
    }

    /// `obj.f<rest> = rhs` for an object: access checked, the value validated, `set.f`
    /// called. Gives the object and value back when the ordinary path should set it.
    #[allow(clippy::type_complexity)]
    pub(crate) fn object_set(&mut self, obj: Value, f: &str, rest: &[Access], rhs: Value) -> Result<std::result::Result<Value, (Value, Value)>> {
        let Some(info) = class_of(&obj).and_then(|c| self.classes.get(&c).cloned()) else { return Ok(Err((obj, rhs))) };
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
        let new = if rest.is_empty() {
            rhs
        } else {
            let old = match self.object_get(&obj, f)? {
                Some(mut v) if v.len() == 1 => Some(v.swap_remove(0)),
                _ => stored(&obj, f),
            };
            self.assign_path(old, rest, rhs)?
        };
        let new = if validated(p) { self.validate(&decl, p, new)? } else { new };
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
                if !self.may_access(p.get_access, &c) {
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
        let info = it.classes.get(&class_of(&a[0])?).cloned()?;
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
        let (Some(src), Some(event), Some(cb)) = (a.first(), a.get(1).and_then(Value::text), a.get(2)) else {
            return Err(Error::msg("addlistener needs an object, an event name and a callback").hint("addlistener(obj, \"Changed\", @(src, evt) disp(evt.EventName))"));
        };
        let (o, info) = event_source(it, src, event)?;
        if !matches!(cb, Value::Func(_)) {
            return Err(Error::msg("The callback must be a function handle, such as @(src, evt) …"));
        }
        let _ = info;
        let l = Rc::new(ListenerObj { event: event.to_string(), callback: cb.clone(), enabled: std::cell::Cell::new(true), source: Rc::downgrade(&o) });
        if let Some(h) = o.as_any().downcast_ref::<HandleObj>() {
            h.listeners.borrow_mut().push(l.clone());
        }
        Ok(vec![handle_val(Handle::Object(ObjRef(l)))])
    };
    it.register("addlistener", "lh = addlistener(obj, \"Event\", @(src, evt) …) — call the function each time notify(obj, \"Event\") runs; delete(lh) stops it", move |it, a, _| add(it, a));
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
        let listeners: Vec<Rc<ListenerObj>> = o.as_any().downcast_ref::<HandleObj>().map(|h| h.listeners.borrow().clone()).unwrap_or_default();
        for l in listeners.iter().filter(|l| l.event == event && l.enabled.get()) {
            if let Value::Func(f) = &l.callback {
                it.call_function(f, vec![src.clone(), data.clone()], 0)?;
            }
        }
        Ok(vec![])
    });
    // delete(lh) detaches a listener; delete(obj) runs the class's delete method if any
    let detach = |a: &[Value]| -> bool {
        let Some(Value::Handle(h)) = a.first() else { return false };
        let Handle::Object(o) = &*h.borrow() else { return false };
        let Some(l) = o.0.as_any().downcast_ref::<ListenerObj>() else { return false };
        if let Some(src) = l.source.upgrade() {
            if let Some(ho) = src.as_any().downcast_ref::<HandleObj>() {
                ho.listeners.borrow_mut().retain(|x| !std::ptr::eq(Rc::as_ptr(x), l));
            }
        }
        l.enabled.set(false);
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
            (Some(o), Some(n)) if is_object(o) => readable_names(it, o).iter().any(|p| p == n),
            (Some(Value::Handle(h)), Some(n)) => crate::handles::property(&h.borrow(), n).is_some(),
            _ => false,
        };
        Ok(vec![Value::boolean(has)])
    });
}

/// The object behind `src` and its class, when the class (or one above) declares `event`.
fn event_source(it: &Interpreter, src: &Value, event: &str) -> Result<(Rc<dyn Object>, Rc<ClassInfo>)> {
    let Some(o) = handle_obj(src) else {
        return Err(Error::msg("Events need an object of a handle class").hint("start the class with `classdef Name < handle`"));
    };
    let info = it.classes.get(o.class()).cloned().ok_or_else(|| Error::msg(format!("`{}` is not a known class", o.class())))?;
    if !info.lineage().iter().any(|c| c.def.events.iter().any(|e| e == event)) {
        return Err(Error::msg(format!("Class `{}` has no event `{event}`", info.def.name)).hint("declare it in an events block of the classdef"));
    }
    Ok((o, info))
}

/// The property names of object `v` the code running now may read (dependent ones too).
fn readable_names(it: &Interpreter, v: &Value) -> Vec<String> {
    let Some(info) = class_of(v).and_then(|c| it.classes.get(&c).cloned()) else { return props_of(v).fields };
    let mut names: Vec<String> = Vec::new();
    for c in info.ancestry().into_iter() {
        for p in c.def.props.iter().filter(|p| !p.constant) {
            if it.may_access(p.get_access, &c) && !names.contains(&p.name) {
                names.push(p.name.clone());
            }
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

/// `v` as `save` writes it: a handle object, or an array of them, as a struct array of
/// its properties tagged with its class (as value objects are); inside cells and struct
/// fields too.
pub(crate) fn saved_form(v: &Value) -> Value {
    if let Some(o) = handle_obj(v) {
        let mut st = o.as_any().downcast_ref::<HandleObj>().map(|h| h.props.borrow().clone()).unwrap_or_default();
        st.class = Some(Rc::from(o.class()));
        return saved_form(&struct_val(st));
    }
    match v {
        Value::Struct(arr) if handle_elems(v).is_some() => {
            let parts: Vec<StructArray> = handle_elems(v)
                .unwrap_or_default()
                .iter()
                .map(|h| match saved_form(h) {
                    Value::Struct(s) => (*s).clone(),
                    _ => StructArray::default(),
                })
                .collect();
            let fields = parts.first().map(|p| p.fields.clone()).unwrap_or_default();
            let elems = parts.into_iter().map(|p| p.elems.into_iter().next().unwrap_or_default()).collect();
            struct_val(StructArray { nd: Vec::new(), class: arr.class.clone(), rows: arr.rows, cols: arr.cols, fields, elems }.with_dims(&arr.dims()))
        }
        Value::Struct(st) => {
            let mut st = (**st).clone();
            for f in st.fields.iter_mut().filter(|f| *f == MEMBER) {
                *f = SAVED_MEMBER.to_string();
            }
            st.elems.iter_mut().flatten().for_each(|x| *x = saved_form(x));
            struct_val(st)
        }
        Value::Cell(c) => {
            let mut c = (**c).clone();
            c.data.iter_mut().for_each(|x| *x = saved_form(x));
            crate::containers::cell_val(c)
        }
        _ => v.clone(),
    }
}

impl Interpreter {
    /// A value `load` read, with the objects `saved_form` wrote made again: a struct tagged
    /// with a handle class becomes handle objects (new ones), an enumeration member gets
    /// its member back. A class not on the path leaves a struct tagged with its name.
    pub(crate) fn restored_form(&mut self, v: Value) -> Value {
        match v {
            Value::Cell(c) => {
                let mut c = (*c).clone();
                for x in c.data.iter_mut() {
                    *x = self.restored_form(std::mem::replace(x, crate::containers::empty()));
                }
                crate::containers::cell_val(c)
            }
            Value::Struct(st) => {
                let mut st = (*st).clone();
                for x in st.elems.iter_mut().flatten() {
                    *x = self.restored_form(std::mem::replace(x, crate::containers::empty()));
                }
                let Some(class) = st.class.clone() else { return struct_val(st) };
                for f in st.fields.iter_mut().filter(|f| *f == SAVED_MEMBER) {
                    *f = MEMBER.to_string();
                }
                // a MAT file's text is char: an object's char properties stay char
                for x in st.elems.iter_mut().flatten() {
                    if let Value::Str(t) = x {
                        *x = Value::Char(std::mem::take(t));
                    }
                }
                match self.class_info(&class) {
                    Ok(Some(info)) if info.handle => {
                        let hs: Vec<Value> = (0..st.numel())
                            .map(|k| {
                                let mut e = st.element(k);
                                e.class = None;
                                handle_val(Handle::Object(ObjRef(Rc::new(HandleObj { class: intern(&class), props: RefCell::new(e), listeners: RefCell::new(Vec::new()) }))))
                            })
                            .collect();
                        let arr = StructArray { nd: Vec::new(), class: Some(class), rows: st.rows, cols: st.cols, fields: vec![HANDLE.into()], elems: hs.into_iter().map(|h| vec![h]).collect() };
                        from_handle_form(struct_val(arr.with_dims(&st.dims())))
                    }
                    _ => struct_val(st),
                }
            }
            v => v,
        }
    }
}

fn members(v: &Value) -> Option<(Vec<String>, Vec<usize>)> {
    let Value::Struct(st) = v else { return None };
    let k = st.field_index(MEMBER)?;
    Some((st.elems.iter().map(|e| e[k].text().unwrap_or_default().to_string()).collect(), st.dims()))
}

fn names_cell(names: &[String]) -> Value {
    crate::containers::cell_val(crate::containers::CellArray::column(names.iter().map(|n| Value::Char(n.clone())).collect()))
}
