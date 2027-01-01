//! Handle objects: `containers.Map` and `inputParser`.
//!
//! Both are MATLAB handle classes: copies of a handle refer to the same object, so
//! `m2 = m; m2("a") = 1` changes `m` too. They live in [`Value::Handle`] as
//! `Rc<RefCell<Handle>>`. Properties read with `m.Count`, methods are called either as
//! `keys(m)` or as `m.keys()`.

use crate::containers::{cell_val, struct_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
// an inputParser is large (its results are structs) but rare and long-lived
#[allow(clippy::large_enum_variant)]
pub enum Handle {
    Map(MapObj),
    Parser(ParserObj),
    /// An object a crate outside numera-core defines, such as numera-data's lazy table.
    Object(ObjRef),
}

impl Handle {
    pub fn class(&self) -> &'static str {
        match self {
            Handle::Map(_) => "containers.Map",
            Handle::Parser(_) => "inputParser",
            Handle::Object(o) => o.0.class(),
        }
    }
}

/// An object type defined outside numera-core (numera-data's `lazytable`). It is read only:
/// functions that change it return a new object. Builtins find their own type again with
/// [`object_ref`].
pub trait Object: std::fmt::Debug {
    /// The class name `class(x)` gives.
    fn class(&self) -> &'static str;
    /// What `x` shows without a semicolon.
    fn display(&self, name: &str) -> String;
    /// One line for the variable browser and `whos`.
    fn describe(&self) -> String;
    /// `x.Name`.
    fn property(&self, _name: &str) -> Option<Value> {
        None
    }
    /// `x(args)` (None: it cannot be indexed). `:` arrives as the text ":". An argument that
    /// uses `x` itself, as the rows in `L(L.price > 100, :)`, arrives as a function of `x`:
    /// here `@(L) L.price > 100`.
    fn index(&self, _it: &mut crate::interp::Interpreter, _args: Vec<Value>) -> Option<Result<Value>> {
        None
    }
    /// `x.Name = v`, for objects with settable properties (None: not settable).
    fn set_property(&self, _name: &str, _v: &Value) -> Option<Result<()>> {
        None
    }
    /// `x.Name = v` for an object that cannot change: the new object that takes its place
    /// in the handle (None: not settable this way).
    fn replaced(&self, _name: &str, _v: &Value) -> Option<Result<Rc<dyn Object>>> {
        None
    }
    /// `[a, b] = x(args)` for an object that acts as a function with several outputs
    /// (MATLAB's System objects): `callable` says so, `call` runs it.
    fn callable(&self) -> bool {
        false
    }
    fn call(&self, _it: &mut crate::interp::Interpreter, _args: Vec<Value>, _nargout: usize) -> Option<Result<Vec<Value>>> {
        None
    }
    /// `size(x)`: (1, 1) unless the object is an array.
    fn size(&self) -> (usize, usize) {
        (1, 1)
    }
    fn as_any(&self) -> &dyn std::any::Any;
}

/// A shared [`Object`]; two are equal when they are the same object.
#[derive(Clone, Debug)]
pub struct ObjRef(pub Rc<dyn Object>);

impl PartialEq for ObjRef {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

/// A value holding an [`Object`].
pub fn object_val(o: impl Object + 'static) -> Value {
    handle_val(Handle::Object(ObjRef(Rc::new(o))))
}

/// The object of type `T` in `v`, if it holds one.
pub fn object_ref<T: Object + Clone + 'static>(v: &Value) -> Option<T> {
    match v {
        Value::Handle(h) => match &*h.borrow() {
            Handle::Object(o) => o.0.as_any().downcast_ref::<T>().cloned(),
            _ => None,
        },
        _ => None,
    }
}

/// The object in `v`, if it holds one.
pub fn object_of(v: &Value) -> Option<ObjRef> {
    match v {
        Value::Handle(h) => match &*h.borrow() {
            Handle::Object(o) => Some(o.clone()),
            _ => None,
        },
        _ => None,
    }
}

pub fn handle_val(h: Handle) -> Value {
    Value::Handle(Rc::new(RefCell::new(h)))
}

// ---------------------------------------------------------------- containers.Map

/// A map key: text for KeyType char, a number for numeric key types.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Num(f64),
    Text(String),
}

impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Self) -> Ordering {
        match (self, o) {
            (Key::Num(a), Key::Num(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            (Key::Num(_), Key::Text(_)) => Ordering::Less,
            (Key::Text(_), Key::Num(_)) => Ordering::Greater,
        }
    }
}

impl Key {
    fn value(&self) -> Value {
        match self {
            Key::Num(x) => Value::scalar(*x),
            Key::Text(s) => Value::Char(s.clone()),
        }
    }
    fn describe(&self) -> String {
        match self {
            Key::Num(x) => fmt_num(*x),
            Key::Text(s) => format!("'{s}'"),
        }
    }
}

const NUMERIC_KEY_TYPES: &[&str] = &["double", "single", "int32", "uint32", "int64", "uint64"];

#[derive(Clone, Debug, PartialEq)]
pub struct MapObj {
    /// "char" or one of the numeric key types.
    pub key_type: String,
    /// "any", "char", "double", "logical", …
    pub value_type: String,
    pub entries: BTreeMap<Key, Value>,
}

impl MapObj {
    fn new(key_type: String, value_type: String) -> MapObj {
        MapObj { key_type, value_type, entries: BTreeMap::new() }
    }
    fn numeric_keys(&self) -> bool {
        self.key_type != "char"
    }
    /// One key from a value, checked against the key type.
    fn key(&self, v: &Value) -> Result<Key> {
        if self.numeric_keys() {
            match v {
                Value::Num(m) | Value::Bool(m) if m.is_scalar() => Ok(Key::Num(m.data[0])),
                _ => Err(Error::msg(format!("Specified key type does not match the type expected for this container: the keys are numbers ({}), got a {}", self.key_type, v.type_name()))),
            }
        } else {
            match v.text() {
                Some(s) => Ok(Key::Text(s.to_string())),
                None => Err(Error::msg(format!("Specified key type does not match the type expected for this container: the keys are text, got a {}", v.type_name()))
                    .hint("make a map with numeric keys with containers.Map('KeyType', 'double', 'ValueType', 'any')")),
            }
        }
    }
    /// Several keys: a cell array of keys, or one key.
    fn keys_of(&self, v: &Value) -> Result<Vec<Key>> {
        match v {
            Value::Cell(c) => c.data.iter().map(|k| self.key(k)).collect(),
            Value::Num(m) if self.numeric_keys() && !m.is_scalar() => Ok(m.data.iter().map(|&x| Key::Num(x)).collect()),
            Value::Strs(a) if !self.numeric_keys() => Ok(a.data.iter().map(|s| Key::Text(s.clone())).collect()),
            v => Ok(vec![self.key(v)?]),
        }
    }
    pub fn get(&self, key: &Value) -> Result<Value> {
        let k = self.key(key)?;
        self.entries
            .get(&k)
            .cloned()
            .ok_or_else(|| Error::msg(format!("The specified key {} is not present in this container", k.describe())).hint("check first with isKey(m, key)"))
    }
    pub fn set(&mut self, key: &Value, v: Value) -> Result<()> {
        let k = self.key(key)?;
        self.check_value(&v)?;
        self.entries.insert(k, v);
        Ok(())
    }
    fn check_value(&self, v: &Value) -> Result<()> {
        let ok = match self.value_type.as_str() {
            "any" => true,
            "char" => matches!(v, Value::Char(_) | Value::Str(_)),
            "logical" => matches!(v, Value::Bool(m) if m.is_scalar()),
            _ => matches!(v, Value::Num(m) | Value::Bool(m) if m.is_scalar()),
        };
        if ok {
            Ok(())
        } else {
            Err(Error::msg(format!("Specified value type does not match the type expected for this container ({}), got a {}", self.value_type, v.type_name()))
                .hint("make the map with 'ValueType', 'any' to store any value"))
        }
    }
    fn display(&self, name: &str) -> String {
        format!(
            "{name} =\n  containers.Map with properties:\n\n        Count: {}\n      KeyType: {}\n    ValueType: {}\n\n",
            self.entries.len(),
            self.key_type,
            self.value_type
        )
    }
}

/// `containers.Map(...)`: empty, from keys and values, or with key and value types.
fn new_map(a: &[Value]) -> Result<Value> {
    const NAMES: &[&str] = &["KeyType", "ValueType", "UniformValues"];
    // containers.Map('KeyType', …) needs the full option name: containers.Map('key', 1) is a key
    let is_option = |v: &Value| v.text().is_some_and(|t| NAMES.iter().any(|n| n.eq_ignore_ascii_case(t)));
    let (positional, opts) = if a.len().is_multiple_of(2) && a.first().is_some_and(is_option) {
        (vec![], crate::options::name_values(a, NAMES)?)
    } else {
        let k = 2.min(a.len());
        (a[..k].to_vec(), crate::options::name_values(&a[k..], NAMES)?)
    };
    let keys = positional.first();
    let vals = positional.get(1);
    if positional.len() == 1 || positional.len() > 2 {
        return Err(Error::msg("containers.Map takes keys and values together").hint("e.g. containers.Map({'a', 'b'}, {1, 2}), or containers.Map() for an empty map"));
    }
    // key type: given, or from the keys (numbers make a numeric map)
    let key_type = match opts.text("KeyType")? {
        Some(t) if t == "char" || NUMERIC_KEY_TYPES.contains(&t.as_str()) => t,
        Some(t) => return Err(Error::msg(format!("unknown KeyType \"{t}\"")).hint("use 'char' or 'double'")),
        None => {
            let first_key = match keys {
                Some(Value::Cell(c)) => c.data.first().cloned(),
                k => k.cloned(),
            };
            match first_key {
                Some(Value::Num(_) | Value::Bool(_)) => "double".to_string(),
                _ => "char".to_string(),
            }
        }
    };
    let value_type = opts.text("ValueType")?.unwrap_or_else(|| "any".into());
    let mut map = MapObj::new(key_type, value_type);
    if let (Some(k), Some(v)) = (keys, vals) {
        let ks = map.keys_of(k)?;
        let vs: Vec<Value> = match v {
            Value::Cell(c) if matches!(k, Value::Cell(_)) || ks.len() != 1 => c.data.clone(),
            Value::Num(m) | Value::Bool(m) if ks.len() > 1 && m.numel() == ks.len() => m.data.iter().map(|&x| Value::scalar(x)).collect(),
            v => vec![v.clone()],
        };
        if vs.len() != ks.len() {
            return Err(Error::msg(format!("containers.Map got {} keys and {} values", ks.len(), vs.len())).hint("give one value per key"));
        }
        for (k, v) in ks.into_iter().zip(vs) {
            map.check_value(&v)?;
            map.entries.insert(k, v);
        }
    }
    Ok(handle_val(Handle::Map(map)))
}

// ---------------------------------------------------------------- inputParser

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub default: Value,
    pub validator: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ParserObj {
    pub function_name: String,
    pub case_sensitive: bool,
    pub keep_unmatched: bool,
    pub partial_matching: bool,
    pub struct_expand: bool,
    pub required: Vec<Param>,
    pub optional: Vec<Param>,
    pub parameters: Vec<Param>,
    pub results: Option<StructArray>,
    pub unmatched: Option<StructArray>,
    pub using_defaults: Vec<String>,
}

impl ParserObj {
    fn new() -> ParserObj {
        ParserObj { partial_matching: true, struct_expand: true, ..Default::default() }
    }
    fn names(&self) -> impl Iterator<Item = &str> {
        self.required.iter().chain(&self.optional).chain(&self.parameters).map(|p| p.name.as_str())
    }
    fn prefix(&self) -> String {
        if self.function_name.is_empty() { String::new() } else { format!("{}: ", self.function_name) }
    }
    /// The parameter `given` names, honouring CaseSensitive and PartialMatching.
    fn find_param(&self, given: &str) -> Result<Option<usize>> {
        let eq = |a: &str, b: &str| if self.case_sensitive { a == b } else { a.eq_ignore_ascii_case(b) };
        if let Some(k) = self.parameters.iter().position(|p| eq(&p.name, given)) {
            return Ok(Some(k));
        }
        if !self.partial_matching || given.is_empty() {
            return Ok(None);
        }
        let starts = |name: &str| if self.case_sensitive { name.starts_with(given) } else { name.to_ascii_lowercase().starts_with(&given.to_ascii_lowercase()) };
        let hits: Vec<usize> = (0..self.parameters.len()).filter(|&k| starts(&self.parameters[k].name)).collect();
        match hits.as_slice() {
            [] => Ok(None),
            [k] => Ok(Some(*k)),
            many => Err(Error::msg(format!(
                "{}'{given}' matches several parameter names: {}",
                self.prefix(),
                many.iter().map(|&k| self.parameters[k].name.clone()).collect::<Vec<_>>().join(", ")
            ))),
        }
    }
    fn add(&mut self, kind: &str, p: Param) -> Result<()> {
        let taken = |a: &str| self.names().any(|n| if self.case_sensitive { n == a } else { n.eq_ignore_ascii_case(a) });
        if taken(&p.name) {
            return Err(Error::msg(format!("{}a parameter named '{}' already exists", self.prefix(), p.name)));
        }
        if kind == "required" && (!self.optional.is_empty() || !self.parameters.is_empty()) {
            return Err(Error::msg("required arguments must come before optional ones and parameters").hint("call addRequired first"));
        }
        if kind == "optional" && !self.parameters.is_empty() {
            return Err(Error::msg("optional arguments must come before name-value parameters").hint("call addOptional before addParameter"));
        }
        match kind {
            "required" => self.required.push(p),
            "optional" => self.optional.push(p),
            _ => self.parameters.push(p),
        }
        Ok(())
    }
}

/// Run a validator on a value: it passes when it returns true or nothing, and fails when
/// it returns false or raises an error.
fn validate(it: &mut Interpreter, prefix: &str, p: &Param, v: &Value) -> Result<()> {
    let Some(Value::Func(f)) = &p.validator else { return Ok(()) };
    let fail = |why: String| Error::msg(format!("{prefix}The value of '{}' is invalid. {why}", p.name));
    match it.call_function(f, vec![v.clone()], 1) {
        Ok(out) => match out.first() {
            None => Ok(()),
            Some(r) if r.is_true() => Ok(()),
            Some(_) => Err(fail(format!("It must satisfy the function: {}.", f.describe()))),
        },
        // a validator that returns nothing is called for its errors only
        Err(e) if e.message.contains("no value") || e.message.contains("never assigned") => {
            it.call_function(f, vec![v.clone()], 0).map(|_| ()).map_err(|e| fail(e.message))
        }
        Err(e) => Err(fail(e.message)),
    }
}

/// `parse(p, args...)`.
fn parse(it: &mut Interpreter, h: &Rc<RefCell<Handle>>, args: Vec<Value>) -> Result<()> {
    let p = match &*h.borrow() {
        Handle::Parser(p) => p.clone(),
        _ => unreachable!(),
    };
    let prefix = p.prefix();
    let mut results: Vec<(String, Value)> = Vec::new();
    let mut unmatched: Vec<(String, Value)> = Vec::new();
    let mut given: Vec<String> = Vec::new();
    let mut k = 0;
    for r in &p.required {
        let Some(v) = args.get(k) else {
            return Err(Error::msg(format!("{prefix}Not enough input arguments: '{}' is required", r.name)));
        };
        validate(it, &prefix, r, v)?;
        results.push((r.name.clone(), v.clone()));
        given.push(r.name.clone());
        k += 1;
    }
    // optional positional arguments: taken unless the argument names a parameter or
    // fails the validator (then the name-value part starts there)
    for o in &p.optional {
        let Some(v) = args.get(k) else { break };
        if v.text().is_some_and(|t| matches!(p.find_param(t), Ok(Some(_)))) {
            break;
        }
        if o.validator.is_some() && validate(it, &prefix, o, v).is_err() {
            if v.text().is_some() || matches!(v, Value::Struct(_)) {
                break;
            }
            validate(it, &prefix, o, v)?;
        }
        results.push((o.name.clone(), v.clone()));
        given.push(o.name.clone());
        k += 1;
    }
    // name-value pairs, or structs of them
    let mut rest: Vec<(String, Value)> = Vec::new();
    while k < args.len() {
        match &args[k] {
            Value::Struct(s) if p.struct_expand && s.numel() == 1 => {
                for f in &s.fields {
                    rest.push((f.clone(), s.get(0, f).cloned().unwrap_or_else(crate::containers::empty)));
                }
                k += 1;
            }
            v => {
                let Some(name) = v.text() else {
                    return Err(Error::msg(format!("{prefix}Too many input arguments, or a parameter name is missing: expected a name, got a {}", v.type_name())));
                };
                let Some(val) = args.get(k + 1) else {
                    return Err(Error::msg(format!("{prefix}No value was given for '{name}'")).hint("name-value arguments come in pairs"));
                };
                rest.push((name.to_string(), val.clone()));
                k += 2;
            }
        }
    }
    for (name, v) in rest {
        match p.find_param(&name)? {
            Some(i) => {
                let par = &p.parameters[i];
                validate(it, &prefix, par, &v)?;
                results.retain(|(n, _)| n != &par.name);
                results.push((par.name.clone(), v));
                given.push(par.name.clone());
            }
            None if p.keep_unmatched => unmatched.push((name, v)),
            None => {
                let valid: Vec<&str> = p.parameters.iter().map(|q| q.name.as_str()).collect();
                let mut e = Error::msg(format!("{prefix}'{name}' is not a recognized parameter"));
                if !valid.is_empty() {
                    e = e.hint(format!("the parameters are {}", valid.join(", ")));
                }
                return Err(e);
            }
        }
    }
    let mut defaults = Vec::new();
    for q in p.optional.iter().chain(&p.parameters) {
        if !given.contains(&q.name) {
            results.push((q.name.clone(), q.default.clone()));
            defaults.push(q.name.clone());
        }
    }
    // MATLAB lists Results fields in alphabetical order
    results.sort_by_key(|r| r.0.to_ascii_lowercase());
    if let Handle::Parser(q) = &mut *h.borrow_mut() {
        q.results = Some(StructArray::scalar(results));
        q.unmatched = Some(StructArray::scalar(unmatched));
        q.using_defaults = defaults;
    }
    Ok(())
}

// ---------------------------------------------------------------- properties

/// `h.name` for a property; None if `name` is not a property (it may be a method).
pub fn property(h: &Handle, name: &str) -> Option<Value> {
    if let Handle::Object(o) = h {
        return o.0.property(name);
    }
    let chars = |v: &[String]| cell_val(CellArray::row(v.iter().map(|s| Value::Char(s.clone())).collect()));
    Some(match (h, name) {
        (Handle::Map(m), "Count") => Value::scalar(m.entries.len() as f64),
        (Handle::Map(m), "KeyType") => Value::Char(m.key_type.clone()),
        (Handle::Map(m), "ValueType") => Value::Char(m.value_type.clone()),
        (Handle::Parser(p), "Results") => struct_val(p.results.clone().unwrap_or_else(|| StructArray::scalar(vec![]))),
        (Handle::Parser(p), "Unmatched") => struct_val(p.unmatched.clone().unwrap_or_else(|| StructArray::scalar(vec![]))),
        (Handle::Parser(p), "UsingDefaults") => chars(&p.using_defaults),
        (Handle::Parser(p), "Parameters") => {
            let mut names: Vec<String> = p.names().map(String::from).collect();
            names.sort_by_key(|n| n.to_ascii_lowercase());
            chars(&names)
        }
        (Handle::Parser(p), "FunctionName") => Value::Char(p.function_name.clone()),
        (Handle::Parser(p), "CaseSensitive") => Value::boolean(p.case_sensitive),
        (Handle::Parser(p), "KeepUnmatched") => Value::boolean(p.keep_unmatched),
        (Handle::Parser(p), "PartialMatching") => Value::boolean(p.partial_matching),
        (Handle::Parser(p), "StructExpand") => Value::boolean(p.struct_expand),
        _ => return None,
    })
}

/// `h.name = v` for a settable property.
pub fn set_property(h: &Rc<RefCell<Handle>>, name: &str, v: &Value) -> Result<()> {
    let mut b = h.borrow_mut();
    if let Handle::Object(o) = &*b {
        if let Some(r) = o.0.set_property(name, v) {
            return r;
        }
        if let Some(r) = o.0.replaced(name, v) {
            *b = Handle::Object(ObjRef(r?));
            return Ok(());
        }
    }
    match (&mut *b, name) {
        (Handle::Parser(p), "FunctionName") => p.function_name = v.text().ok_or_else(|| Error::msg("FunctionName must be text"))?.to_string(),
        (Handle::Parser(p), "CaseSensitive") => p.case_sensitive = v.is_true(),
        (Handle::Parser(p), "KeepUnmatched") => p.keep_unmatched = v.is_true(),
        (Handle::Parser(p), "PartialMatching") => p.partial_matching = v.is_true(),
        (Handle::Parser(p), "StructExpand") => p.struct_expand = v.is_true(),
        (h, _) => {
            let class = h.class();
            return Err(match property(h, name) {
                Some(_) => Error::msg(format!("The {name} property of a {class} cannot be set")),
                None => Error::msg(format!("A {class} has no property `{name}`")),
            });
        }
    }
    Ok(())
}

pub fn display(h: &Handle, name: &str) -> String {
    match h {
        Handle::Object(o) => o.0.display(name),
        Handle::Map(m) => m.display(name),
        Handle::Parser(p) => {
            let names: Vec<String> = p.names().map(|n| format!("'{n}'")).collect();
            format!(
                "{name} =\n  inputParser with properties:\n\n     FunctionName: '{}'\n    CaseSensitive: {}\n    KeepUnmatched: {}\n  PartialMatching: {}\n     StructExpand: {}\n       Parameters: {{{}}}\n\n",
                p.function_name,
                p.case_sensitive as u8,
                p.keep_unmatched as u8,
                p.partial_matching as u8,
                p.struct_expand as u8,
                names.join(" ")
            )
        }
    }
}

// ---------------------------------------------------------------- builtins

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn handle_arg<'a>(a: &'a [Value], what: &str) -> Result<&'a Rc<RefCell<Handle>>> {
    match a.first() {
        Some(Value::Handle(h)) => Ok(h),
        Some(v) => Err(Error::msg(format!("the first argument must be a {what}, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("missing the {what}"))),
    }
}

fn with_map<T>(a: &[Value], f: impl FnOnce(&mut MapObj) -> Result<T>) -> Result<T> {
    let h = handle_arg(a, "containers.Map")?;
    let mut b = h.borrow_mut();
    match &mut *b {
        Handle::Map(m) => f(m),
        other => Err(Error::msg(format!("expected a containers.Map, got an {}", other.class()))),
    }
}

fn with_parser<T>(a: &[Value], f: impl FnOnce(&mut ParserObj) -> Result<T>) -> Result<T> {
    let h = handle_arg(a, "inputParser")?;
    let mut b = h.borrow_mut();
    match &mut *b {
        Handle::Parser(p) => f(p),
        other => Err(Error::msg(format!("expected an inputParser, got a {}", other.class()))),
    }
}

fn name_of(v: &Value) -> Result<String> {
    match v.text() {
        Some(s) if !s.is_empty() && s.chars().next().is_some_and(|c| c.is_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || c == '_') => Ok(s.to_string()),
        Some(s) => Err(Error::msg(format!("'{s}' is not a valid parameter name")).hint("names start with a letter and use letters, digits and _")),
        None => Err(Error::msg(format!("a parameter name must be text, got a {}", v.type_name()))),
    }
}

fn validator_of(v: Option<&Value>) -> Result<Option<Value>> {
    match v {
        None => Ok(None),
        Some(f @ Value::Func(_)) => Ok(Some(f.clone())),
        Some(v) => Err(Error::msg(format!("a validator must be a function handle, got a {}", v.type_name())).hint("e.g. @(x) isnumeric(x) && x > 0")),
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "containers.Map",
        "m = containers.Map() — an empty map from text keys to any values; containers.Map(keys, values) with keys and values as cell arrays (or one key and one value);\n  containers.Map('KeyType', 'double', 'ValueType', 'any') for numeric keys. m(key) reads, m(key) = v writes; keys(m), values(m), isKey(m, k), remove(m, k), m.Count.\n  A map is a handle: m2 = m shares the same map.",
        |_, a, _| Ok(vec![new_map(&a)?]),
    );
    it.register("keys", "keys(m) — the keys of a containers.Map as a 1×n cell array, sorted", |_, a, _| {
        with_map(&a, |m| Ok(vec![cell_val(CellArray::row(m.entries.keys().map(Key::value).collect()))]))
    });
    it.register("values", "values(m) — the values of a containers.Map as a cell array, in key order; values(m, keys) for the given keys", |_, a, _| {
        with_map(&a, |m| {
            let vals = match a.get(1) {
                None => m.entries.values().cloned().collect(),
                Some(Value::Cell(c)) => c.data.iter().map(|k| m.get(k)).collect::<Result<Vec<_>>>()?,
                Some(v) => return Err(Error::msg(format!("values(m, keys) needs the keys as a cell array, got a {}", v.type_name())).hint("e.g. values(m, {'a', 'b'})")),
            };
            Ok(vec![cell_val(CellArray::row(vals))])
        })
    });
    it.register("isKey", "isKey(m, key) — true if the containers.Map has the key; with a cell array of keys, one answer per key", |_, a, _| {
        let k = arg(&a, 1)?.clone();
        with_map(&a, |m| match &k {
            Value::Cell(c) => {
                let hits = c.data.iter().map(|x| m.key(x).map(|x| m.entries.contains_key(&x) as u8 as f64).unwrap_or(0.0)).collect();
                Ok(vec![Value::Bool(Matrix::new(c.rows, c.cols, hits))])
            }
            k => Ok(vec![Value::boolean(m.key(k).is_ok_and(|x| m.entries.contains_key(&x)))]),
        })
    });
    it.register("remove", "remove(m, key) — delete a key (or a cell array of keys) from a containers.Map; returns the map", |_, a, _| {
        let k = arg(&a, 1)?.clone();
        with_map(&a, |m| {
            for key in m.keys_of(&k)? {
                if m.entries.remove(&key).is_none() {
                    return Err(Error::msg(format!("The specified key {} is not present in this container", key.describe())));
                }
            }
            Ok(())
        })?;
        Ok(vec![a[0].clone()])
    });

    it.register(
        "inputParser",
        "p = inputParser — parse a function's arguments by name. addRequired(p, name, validator), addOptional(p, name, default, validator),\n  addParameter(p, name, default, validator), then parse(p, varargin{:}) and read p.Results.name. Properties: FunctionName, CaseSensitive,\n  KeepUnmatched, PartialMatching, StructExpand; after parsing, Results, Unmatched and UsingDefaults.",
        |_, _, _| Ok(vec![handle_val(Handle::Parser(ParserObj::new()))]),
    );
    it.register("addRequired", "addRequired(p, name) / addRequired(p, name, validator) — a required positional argument of an inputParser", |_, a, _| {
        let par = Param { name: name_of(arg(&a, 1)?)?, default: crate::containers::empty(), validator: validator_of(a.get(2))? };
        with_parser(&a, |p| p.add("required", par))?;
        Ok(vec![])
    });
    it.register("addOptional", "addOptional(p, name, default) / addOptional(p, name, default, validator) — an optional positional argument of an inputParser", |_, a, _| {
        let par = Param { name: name_of(arg(&a, 1)?)?, default: arg(&a, 2)?.clone(), validator: validator_of(a.get(3))? };
        with_parser(&a, |p| p.add("optional", par))?;
        Ok(vec![])
    });
    for name in ["addParameter", "addParamValue"] {
        it.register(name, "addParameter(p, name, default) / addParameter(p, name, default, validator) — a name-value argument of an inputParser", |_, a, _| {
            let par = Param { name: name_of(arg(&a, 1)?)?, default: arg(&a, 2)?.clone(), validator: validator_of(a.get(3))? };
            // trailing options such as 'PartialMatchPriority' are accepted and ignored
            with_parser(&a, |p| p.add("parameter", par))?;
            Ok(vec![])
        });
    }
    it.register("parse", "parse(p, args...) — parse arguments with an inputParser; read the results from p.Results", |it, a, _| {
        let h = handle_arg(&a, "inputParser")?.clone();
        if !matches!(&*h.borrow(), Handle::Parser(_)) {
            return Err(Error::msg("parse needs an inputParser"));
        }
        parse(it, &h, a[1..].to_vec())?;
        Ok(vec![])
    });
}

/// Describe a handle for function-handle style messages (used by `class` and display).
pub fn describe(h: &Handle) -> String {
    match h {
        Handle::Map(m) => format!("containers.Map ({} entries)", m.entries.len()),
        Handle::Parser(p) => format!("inputParser ({} parameters)", p.names().count()),
        Handle::Object(o) => o.0.describe(),
    }
}
