//! `classdef`: user classes, a first step.
//!
//! A value class's object is a 1×1 struct array whose `class` is the class name: its
//! fields are the properties, and it is copied like any value. A handle class
//! (`classdef Name < handle`) gives a shared [`HandleObj`]: every copy sees a change.
//!
//! Supported: `properties` blocks with defaults (and `Constant` properties, read as
//! `Name.P` or `obj.P`), `methods` blocks with the constructor (a method named like the
//! class: its output starts out as the object with its defaults), `methods (Static)`
//! (`Name.m(args)`), `obj.m(args)` and `m(obj, args)`, a `disp` method (used to show the
//! object), operators through `plus`, `minus`, `times`, `mtimes`, `eq`, … methods, and
//! inheritance of properties and methods from another user class (`classdef B < A`).
//! Not yet: calling a superclass constructor (`obj@A(args)`), property access attributes
//! and validation (they are read and ignored), `get.`/`set.` methods, events,
//! enumerations, methods in their own files (`@Name` folders), object arrays.

use crate::ast::{BinOp, ClassDef, FuncDef, UnOp};
use crate::containers::{struct_val, summary, StructArray};
use crate::error::{Error, Result};
use crate::handles::{handle_val, Handle, Object, ObjRef};
use crate::interp::{Interpreter, LocalFunctions};
use crate::search_path::Origin;
use crate::value::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A class ready to use: its definition, where it came from, and the functions its
/// methods can call by name (its methods and the file's local functions).
pub(crate) struct ClassInfo {
    pub def: Rc<ClassDef>,
    pub origin: Option<Rc<Origin>>,
    pub scope: LocalFunctions,
    pub parent: Option<Rc<ClassInfo>>,
    pub handle: bool,
    /// Defined in a classdef file (found again on the path each time it is used).
    pub from_file: bool,
}

impl ClassInfo {
    /// The ordinary method `name` of this class or the nearest class above it.
    fn method(self: &Rc<Self>, name: &str) -> Option<(Rc<FuncDef>, Rc<ClassInfo>)> {
        if name != self.def.name {
            if let Some(f) = self.def.methods.iter().find(|f| f.name == name) {
                return Some((f.clone(), self.clone()));
            }
        }
        self.parent.as_ref().and_then(|p| p.method(name))
    }
    fn static_method(self: &Rc<Self>, name: &str) -> Option<(Rc<FuncDef>, Rc<ClassInfo>)> {
        match self.def.statics.iter().find(|f| f.name == name) {
            Some(f) => Some((f.clone(), self.clone())),
            None => self.parent.as_ref().and_then(|p| p.static_method(name)),
        }
    }
    fn constructor(&self) -> Option<Rc<FuncDef>> {
        self.def.methods.iter().find(|f| f.name == self.def.name).cloned()
    }
    /// This class and every class above it.
    fn lineage(self: &Rc<Self>) -> Vec<Rc<ClassInfo>> {
        let mut out = vec![self.clone()];
        while let Some(p) = out.last().and_then(|c| c.parent.clone()) {
            out.push(p);
        }
        out
    }
    fn is_a(self: &Rc<Self>, name: &str) -> bool {
        (name == "handle" && self.handle) || self.lineage().iter().any(|c| c.def.name == name)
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
            for f in c.def.methods.iter().chain(&c.def.statics) {
                if !out.contains(&f.name) {
                    out.push(f.name.clone());
                }
            }
        }
        out
    }
}

/// Run `f` with the class file's text as the source of error lines.
fn in_origin<T>(it: &mut Interpreter, c: &ClassInfo, f: impl FnOnce(&mut Interpreter) -> Result<T>) -> Result<T> {
    match &c.origin {
        Some(o) => it.with_origin(o.clone(), f),
        None => f(it),
    }
}

/// The object of a handle class: its properties, shared by every copy of the handle.
#[derive(Debug)]
pub(crate) struct HandleObj {
    class: &'static str,
    props: RefCell<StructArray>,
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
    out.push_str(&format!("  {class} with properties:\n"));
    let w = props.fields.iter().map(|f| f.chars().count()).max().unwrap_or(0);
    if let Some(e) = props.elems.first() {
        for (f, v) in props.fields.iter().zip(e) {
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

impl Interpreter {
    /// Make `def` usable: `Name(args)` constructs, methods dispatch on its objects.
    pub(crate) fn define_class(&mut self, def: &Rc<ClassDef>, origin: Option<Rc<Origin>>, locals: Option<&HashMap<String, Rc<FuncDef>>>, from_file: bool) -> Result<Rc<ClassInfo>> {
        if let Some(c) = self.classes.get(&def.name) {
            if Rc::ptr_eq(&c.def, def) {
                return Ok(c.clone());
            }
        }
        let mut parent = None;
        let mut handle = false;
        for s in &def.supers {
            match s.as_str() {
                "handle" => handle = true,
                // mixins that change nothing here
                "matlab.mixin.Copyable" | "matlab.mixin.CustomDisplay" | "matlab.mixin.SetGet" => handle = true,
                other => {
                    if parent.is_some() {
                        return Err(Error::msg(format!("{}: more than one user superclass is not supported yet", def.name)));
                    }
                    let p = self.class_info(other)?.ok_or_else(|| Error::msg(format!("{}: superclass `{other}` is not defined", def.name)))?;
                    handle |= p.handle;
                    parent = Some(p);
                }
            }
        }
        let mut scope: HashMap<String, Rc<FuncDef>> = locals.cloned().unwrap_or_default();
        for f in def.methods.iter().chain(&def.statics) {
            scope.insert(f.name.clone(), f.clone());
        }
        let info = Rc::new(ClassInfo { def: def.clone(), origin, scope: Rc::new(scope), parent, handle, from_file });
        self.classes.insert(def.name.clone(), info.clone());
        Ok(info)
    }

    /// The class `name`: defined in the running code, or in a classdef file on the path.
    pub(crate) fn class_info(&mut self, name: &str) -> Result<Option<Rc<ClassInfo>>> {
        if let Some(c) = self.classes.get(name).filter(|c| !c.from_file) {
            return Ok(Some(c.clone()));
        }
        let Some(path) = self.find_file(name) else { return Ok(self.classes.get(name).cloned()) };
        let loaded = self.load_file(&path)?;
        match &loaded.unit {
            crate::search_path::Unit::Class { def, locals } => {
                let (def, locals, origin) = (def.clone(), locals.clone(), loaded.origin.clone());
                self.define_class(&def, Some(origin), Some(&locals), true).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// `Name(args)`: a new object with its defaults, given to the constructor if there is one.
    pub(crate) fn construct(&mut self, info: &Rc<ClassInfo>, args: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
        // properties of the classes above first, then this class's own
        let mut props: Vec<(String, Value)> = Vec::new();
        for c in info.lineage().into_iter().rev() {
            for p in c.def.props.iter().filter(|p| !p.constant) {
                let v = match &p.default {
                    Some(e) => in_origin(self, &c, |it| it.eval_expr(e))?,
                    None => crate::containers::empty(),
                };
                match props.iter_mut().find(|(n, _)| *n == p.name) {
                    Some(slot) => slot.1 = v,
                    None => props.push((p.name.clone(), v)),
                }
            }
        }
        let mut st = StructArray::scalar(props);
        let obj = if info.handle {
            handle_val(Handle::Object(ObjRef(Rc::new(HandleObj { class: intern(&info.def.name), props: RefCell::new(st) }))))
        } else {
            st.class = Some(Rc::from(info.def.name.as_str()));
            struct_val(st)
        };
        let Some(ctor) = info.constructor() else {
            if !args.is_empty() {
                return Err(Error::msg(format!("{}: the class has no constructor, so it takes no arguments", info.def.name))
                    .hint(format!("add `function obj = {}(…)` to a methods block", info.def.name)));
            }
            return Ok(vec![obj]);
        };
        let Some(out) = ctor.outputs.first() else {
            self.call_user_in(&ctor, info.origin.clone(), Some(info.scope.clone()), args, 0)?;
            return Ok(vec![obj]);
        };
        self.preset = Some((out.clone(), obj));
        let r = self.call_user_in(&ctor, info.origin.clone(), Some(info.scope.clone()), args, nargout.max(1));
        self.preset = None;
        r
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
        self.call_user_in(&f, info.origin.clone(), Some(info.scope.clone()), args, nargout).map(Ok)
    }

    /// `Name.m(args)` and `Name.P` for a class `Name` (no variable of that name): a static
    /// method or a constant property. None when `Name` is not a class.
    pub(crate) fn class_member(&mut self, class: &str, name: &str, args: Option<Vec<Value>>, nargout: usize) -> Result<Option<Vec<Value>>> {
        if self.get_var(class).is_some() {
            return Ok(None);
        }
        let Some(info) = self.class_info(class)? else { return Ok(None) };
        if let Some((f, info)) = info.static_method(name) {
            return self.call_user_in(&f, info.origin.clone(), Some(info.scope.clone()), args.unwrap_or_default(), nargout).map(Some);
        }
        if let Some(v) = info.constant(self, name) {
            return Ok(Some(vec![v?]));
        }
        Err(Error::msg(format!("`{name}` is not a static method or constant property of class `{class}`")))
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
                if let (BinOp::Eq | BinOp::Ne, Some(x), Some(y)) = (op, handle_obj(&args[0]), handle_obj(&args[1])) {
                    return Ok(Value::boolean(Rc::ptr_eq(&x, &y) == (op == BinOp::Eq)));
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
        info.method("disp")?;
        self.print(&format!("{name} =\n"));
        Some(self.call_method("disp", vec![v.clone()], 0).map(|_| ()))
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
    wrap(it, "isstruct", |_, _| Some(Ok(vec![Value::boolean(false)])));
    wrap(it, "struct", |_, a| {
        // struct(obj): the properties as a plain struct
        if a.len() != 1 {
            return None;
        }
        Some(Ok(vec![struct_val(props_of(&a[0]))]))
    });
    wrap(it, "fieldnames", |_, a| Some(Ok(vec![names_cell(&props_of(&a[0]).fields)])));
    wrap(it, "disp", |it, a| {
        let text = object_text("", &class_of(&a[0])?, &props_of(&a[0]));
        it.print(&text);
        Some(Ok(vec![]))
    });
    it.register("properties", "properties(obj) — the property names of an object, as a cell column; properties(\"Name\") for a class", |it, a, _| {
        if let Some(o) = a.first().filter(|v| is_object(v)) {
            return Ok(vec![names_cell(&props_of(o).fields)]);
        }
        let Some(name) = a.first().and_then(Value::text) else { return Err(Error::msg("properties needs an object or a class name")) };
        let info = it.class_info(name)?.ok_or_else(|| Error::msg(format!("`{name}` is not a class")))?;
        let mut names: Vec<String> = Vec::new();
        for c in info.lineage().into_iter().rev() {
            names.extend(c.def.props.iter().filter(|p| !p.constant && !names.contains(&p.name)).map(|p| p.name.clone()).collect::<Vec<_>>());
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
    it.register("ismethod", "ismethod(obj, \"name\") — true if the object's class has that method", |it, a, _| {
        let has = match (a.first().and_then(class_of), a.get(1).and_then(Value::text)) {
            (Some(c), Some(n)) => it.classes.get(&c).cloned().is_some_and(|i| i.method_names().iter().any(|m| m == n)),
            _ => false,
        };
        Ok(vec![Value::boolean(has)])
    });
    it.register("isprop", "isprop(obj, \"name\") — true if the object has that property", |_, a, _| {
        let has = match (a.first(), a.get(1).and_then(Value::text)) {
            (Some(o), Some(n)) if is_object(o) => props_of(o).field_index(n).is_some(),
            (Some(Value::Handle(h)), Some(n)) => crate::handles::property(&h.borrow(), n).is_some(),
            _ => false,
        };
        Ok(vec![Value::boolean(has)])
    });
}

/// An object's properties as a plain struct.
fn props_of(v: &Value) -> StructArray {
    match v {
        Value::Struct(s) => StructArray { class: None, ..(**s).clone() },
        _ => match handle_obj(v) {
            Some(o) => o.as_any().downcast_ref::<HandleObj>().map(|h| h.props.borrow().clone()).unwrap_or_default(),
            None => StructArray::default(),
        },
    }
}

fn names_cell(names: &[String]) -> Value {
    crate::containers::cell_val(crate::containers::CellArray::column(names.iter().map(|n| Value::Char(n.clone())).collect()))
}
