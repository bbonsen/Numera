//! `dictionary`: keys mapped to values, as MATLAB's dictionary (R2022b).
//!
//! Unlike `containers.Map`, a dictionary is a value: `d2 = d; d2("x") = 1` leaves `d` as
//! it was. It lives in a [`Value::Handle`] holding an [`Object`], as categorical arrays
//! do, and indexed assignment makes a new one (see `assign`). The entries are shared
//! through an `Rc`, so passing a dictionary around copies nothing.
//!
//! Keys are numbers, logicals or strings (characters count as strings); values are of
//! one type, set by the first entry or by `configureDictionary`. Entries keep the order
//! they were added in, as MATLAB shows them.

use crate::containers::{CellArray, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// A number, as the bits of the double (-0 is stored as 0).
    Num(u64),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyType {
    Double,
    Logical,
    String,
}

impl KeyType {
    fn name(self) -> &'static str {
        match self {
            KeyType::Double => "double",
            KeyType::Logical => "logical",
            KeyType::String => "string",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Data {
    key_type: Option<KeyType>,
    /// The class of the values ("double", "string", "cell", "struct", …).
    value_type: Option<String>,
    keys: Vec<Key>,
    vals: Vec<Value>,
    index: HashMap<Key, usize>,
}

/// The entries sit in a `RefCell` so that a dictionary held by one variable alone can take
/// a new entry in place (see [`assign_in_place`]); everywhere else a change makes a copy.
#[derive(Clone, Debug)]
pub struct Dict(Rc<RefCell<Data>>);

impl Dict {
    fn data(&self) -> std::cell::Ref<'_, Data> {
        self.0.borrow()
    }
}

/// The dictionary in `v`, if it holds one.
pub fn of(v: &Value) -> Option<Dict> {
    object_ref::<Dict>(v)
}

// ---------------------------------------------------------------- keys and values in, out

/// The keys in a value, with their type.
fn keys_of(v: &Value) -> Result<(KeyType, Vec<Key>, (usize, usize))> {
    let num = |x: f64| -> Result<Key> {
        if x.is_nan() {
            return Err(Error::msg("dictionary: NaN cannot be a key"));
        }
        Ok(Key::Num(if x == 0.0 { 0f64.to_bits() } else { x.to_bits() }))
    };
    Ok(match v {
        Value::Num(m) => (KeyType::Double, m.data.iter().map(|&x| num(x)).collect::<Result<_>>()?, (m.rows, m.cols)),
        Value::Bool(m) => (KeyType::Logical, m.data.iter().map(|&x| num(x)).collect::<Result<_>>()?, (m.rows, m.cols)),
        Value::Str(s) | Value::Char(s) => (KeyType::String, vec![Key::Str(s.clone())], (1, 1)),
        Value::Strs(a) => (KeyType::String, a.data.iter().map(|s| Key::Str(s.clone())).collect(), (a.rows, a.cols)),
        Value::Cell(c) if c.data.iter().all(|x| x.text().is_some()) => {
            (KeyType::String, c.data.iter().map(|x| Key::Str(x.text().unwrap_or_default().to_string())).collect(), (c.rows, c.cols))
        }
        Value::Typed(t) => (KeyType::Double, t.m.data.iter().map(|&x| num(x)).collect::<Result<_>>()?, (t.m.rows, t.m.cols)),
        other => return Err(Error::msg(format!("dictionary keys are numbers, logicals or strings, not a {}", other.type_name()))),
    })
}

/// The key as a value.
fn key_value(k: &Key, t: KeyType) -> Value {
    match (k, t) {
        (Key::Num(b), KeyType::Logical) => Value::boolean(f64::from_bits(*b) != 0.0),
        (Key::Num(b), _) => Value::scalar(f64::from_bits(*b)),
        (Key::Str(s), _) => Value::Str(s.clone()),
    }
}

/// The class a value's elements are stored as.
fn class_of(v: &Value) -> String {
    match v {
        Value::Char(_) | Value::Str(_) | Value::Strs(_) => "string".into(),
        Value::Struct(s) => s.class.as_deref().unwrap_or("struct").to_string(),
        v => v.type_name().to_string(),
    }
}

/// The elements of a value, one per key: numbers one by one, a text or each string of a
/// string array, each cell of a cell array (as a 1×1 cell), one struct.
fn elements(v: &Value) -> Result<Vec<Value>> {
    Ok(match v {
        Value::Num(m) => m.data.iter().map(|&x| Value::scalar(x)).collect(),
        Value::Bool(m) => m.data.iter().map(|&x| Value::boolean(x != 0.0)).collect(),
        Value::Str(s) | Value::Char(s) => vec![Value::Str(s.clone())],
        Value::Strs(a) => a.data.iter().map(|s| Value::Str(s.clone())).collect(),
        Value::Cell(c) => c.data.iter().map(|x| Value::Cell(Rc::new(CellArray::new(1, 1, vec![x.clone()])))).collect(),
        Value::Struct(s) if s.numel() == 1 => vec![v.clone()],
        Value::Struct(s) => (0..s.numel())
            .map(|k| Value::Struct(Rc::new(StructArray { rows: 1, cols: 1, fields: s.fields.clone(), elems: vec![s.elems[k].clone()], nd: vec![], class: s.class.clone() })))
            .collect(),
        v => vec![v.clone()],
    })
}

/// Elements of one class put together in the shape `r`×`c`.
fn combine(it: &mut Interpreter, vals: Vec<Value>, class: Option<&str>, r: usize, c: usize) -> Result<Value> {
    Ok(match class {
        Some("double") | None => Value::Num(Matrix::new(r, c, vals.iter().map(|v| v.as_scalar().unwrap_or(f64::NAN)).collect())),
        Some("logical") => Value::Bool(Matrix::new(r, c, vals.iter().map(|v| v.as_scalar().unwrap_or(0.0)).collect())),
        Some("string") => {
            let data: Vec<String> = vals.iter().map(|v| v.text().unwrap_or_default().to_string()).collect();
            if r * c == 1 {
                Value::Str(data.into_iter().next().unwrap_or_default())
            } else {
                crate::strings::value(r, c, data)
            }
        }
        Some("cell") => Value::Cell(Rc::new(CellArray::new(
            r,
            c,
            vals.into_iter()
                .map(|v| match v {
                    Value::Cell(one) => one.data.first().cloned().unwrap_or_else(crate::containers::empty),
                    v => v,
                })
                .collect(),
        ))),
        Some(_) if vals.len() == 1 => vals.into_iter().next().unwrap_or_else(crate::containers::empty),
        Some(_) => {
            let joined = it.call_named(if c == 1 { "vertcat" } else { "horzcat" }, vals, 1)?;
            joined.into_iter().next().unwrap_or_else(crate::containers::empty)
        }
    })
}

/// `v` as a value of `class`, for storing in a dictionary of that value type.
fn convert(v: Value, class: &str) -> Result<Value> {
    let got = class_of(&v);
    if got == class {
        return Ok(v);
    }
    match (class, &v) {
        ("double", Value::Bool(_) | Value::Typed(_)) => Ok(Value::scalar(v.as_scalar()?)),
        ("logical", Value::Num(_)) => Ok(Value::boolean(v.as_scalar()? != 0.0)),
        ("string", Value::Num(_)) => Ok(Value::Str(crate::strings::short_num(v.as_scalar()?))),
        // any value goes into a dictionary of cells, in a cell of its own
        ("cell", _) => Ok(Value::Cell(Rc::new(CellArray::new(1, 1, vec![v])))),
        _ => Err(Error::msg(format!("the dictionary holds {class} values, not {got}")).hint("make it with configureDictionary(keyType, \"cell\") to hold values of any type")),
    }
}

impl Data {
    fn check_keys(&mut self, t: KeyType) -> Result<()> {
        match self.key_type {
            None => {
                self.key_type = Some(t);
                Ok(())
            }
            // numbers and logicals mix as numbers
            Some(k) if k == t || k == KeyType::Double && t == KeyType::Logical => Ok(()),
            Some(k) => Err(Error::msg(format!("the dictionary's keys are {}, not {}", k.name(), t.name()))),
        }
    }

    fn insert(&mut self, k: Key, v: Value) -> Result<()> {
        let v = match &self.value_type {
            None => {
                self.value_type = Some(class_of(&v));
                v
            }
            Some(c) => convert(v, &c.clone())?,
        };
        match self.index.get(&k) {
            Some(&i) => self.vals[i] = v,
            None => {
                self.index.insert(k.clone(), self.keys.len());
                self.keys.push(k);
                self.vals.push(v);
            }
        }
        Ok(())
    }

    fn remove(&mut self, k: &Key) {
        if let Some(i) = self.index.remove(k) {
            self.keys.remove(i);
            self.vals.remove(i);
            for j in self.index.values_mut() {
                if *j > i {
                    *j -= 1;
                }
            }
        }
    }

    /// Add keys and values (one value for all keys, or one per key).
    fn add(&mut self, keys: &Value, vals: &Value) -> Result<()> {
        let (t, ks, _) = keys_of(keys)?;
        self.check_keys(t)?;
        let vs = elements(vals)?;
        if vs.len() != ks.len() && vs.len() != 1 {
            return Err(Error::msg(format!("dictionary: {} keys but {} values", ks.len(), vs.len())).hint("give one value per key, or one value for all of them"));
        }
        for (i, k) in ks.into_iter().enumerate() {
            let v = if vs.len() == 1 { vs[0].clone() } else { vs[i].clone() };
            self.insert(k, v)?;
        }
        Ok(())
    }

    fn get(&self, k: &Key) -> Result<&Value> {
        self.index.get(k).map(|&i| &self.vals[i]).ok_or_else(|| {
            let shown = match k {
                Key::Num(b) => crate::strings::short_num(f64::from_bits(*b)),
                Key::Str(s) => format!("\"{s}\""),
            };
            Error::msg(format!("the key {shown} is not in the dictionary")).hint("check with isKey(d, key), or use lookup(d, key, \"FallbackValue\", v)")
        })
    }
}

/// How a value shows in the entry list.
fn short(v: &Value) -> String {
    match v {
        Value::Str(s) if crate::strings::is_missing(s) => "<missing>".into(),
        Value::Str(s) => format!("\"{s}\""),
        Value::Num(m) | Value::Bool(m) if m.data.len() == 1 => crate::value::fmt_num(m.data[0]),
        Value::Cell(c) if c.data.len() == 1 => format!("{{{}}}", match &c.data[0] {
            Value::Num(m) | Value::Bool(m) if m.data.len() == 1 => format!("[{}]", crate::value::fmt_num(m.data[0])),
            Value::Char(s) => format!("'{s}'"),
            x => short(x),
        }),
        v => {
            let d = v.dims();
            format!("{} {}", d.iter().map(usize::to_string).collect::<Vec<_>>().join("×"), v.type_name())
        }
    }
}

impl Object for Dict {
    fn class(&self) -> &'static str {
        "dictionary"
    }
    fn display(&self, name: &str) -> String {
        let d = self.data();
        let (Some(kt), Some(vt)) = (d.key_type, &d.value_type) else {
            return format!("{name} =\n\n  dictionary with unset key and value types.\n\n");
        };
        let head = format!("dictionary ({} ⟼ {vt})", kt.name());
        if d.keys.is_empty() {
            return format!("{name} =\n\n  {head} with no entries.\n\n");
        }
        let n = d.keys.len();
        let mut out = format!("{name} =\n\n  {head} with {n} entr{}:\n\n", if n == 1 { "y" } else { "ies" });
        for (k, v) in d.keys.iter().zip(&d.vals) {
            out.push_str(&format!("    {} ⟼ {}\n", short(&key_value(k, kt)), short(v)));
        }
        out.push('\n');
        out
    }
    fn describe(&self) -> String {
        let d = self.data();
        match (d.key_type, &d.value_type) {
            (Some(k), Some(v)) => format!("dictionary ({} ⟼ {v}), {} entries", k.name(), d.keys.len()),
            _ => "dictionary (unset types)".into(),
        }
    }
    fn index(&self, it: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some((|| {
            let [k] = args.as_slice() else { return Err(Error::msg("index a dictionary with one key (or an array of keys): d(key)")) };
            let (_, ks, (r, c)) = keys_of(k)?;
            let vals = ks.iter().map(|k| self.data().get(k).cloned()).collect::<Result<Vec<_>>>()?;
            let vt = self.data().value_type.clone();
            combine(it, vals, vt.as_deref(), r, c)
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn dict_val(d: Data) -> Value {
    object_val(Dict(Rc::new(RefCell::new(d))))
}

/// `d(keys) = vals` on the value of a variable, changed where it is when that variable
/// alone holds the dictionary (the usual case when it is built in a loop). None when the
/// value is not such a dictionary, so the general path (which makes a copy) runs.
pub fn assign_in_place(var: &Value, keys: &[Value], rhs: &Value) -> Option<Result<()>> {
    let Value::Handle(h) = var else { return None };
    if Rc::strong_count(h) != 1 {
        return None;
    }
    let d = of(var)?;
    let [k] = keys else { return None };
    let mut data = d.0.borrow_mut();
    let removing = matches!(rhs, Value::Num(m) if m.is_empty()) && data.value_type.as_deref() != Some("cell");
    if removing {
        return None;
    }
    // add to a copy first when the change could fail half-way, so an error changes nothing
    let (_, ks, _) = match keys_of(k) {
        Ok(x) => x,
        Err(e) => return Some(Err(e)),
    };
    if ks.len() > 1 {
        let mut copy = data.clone();
        return Some(copy.add(k, rhs).map(|_| *data = copy));
    }
    Some(data.add(k, rhs))
}

/// `d(keys) = vals`: a new dictionary (a dictionary is a value). `d(keys) = []` removes them.
pub fn assign(d: &Dict, keys: &[Value], rhs: &Value) -> Result<Value> {
    let [k] = keys else { return Err(Error::msg("assign into a dictionary with one key (or an array of keys): d(key) = value")) };
    let mut data = d.data().clone();
    let removing = matches!(rhs, Value::Num(m) if m.is_empty()) && data.value_type.as_deref() != Some("cell");
    if removing {
        for key in keys_of(k)?.1 {
            data.remove(&key);
        }
    } else {
        data.add(k, rhs)?;
    }
    Ok(dict_val(data))
}

// ---------------------------------------------------------------- builtins

const DICTIONARY_HELP: &str = "d = dictionary(keys, values) — map each key to a value (one value for all keys works too); dictionary(k1, v1, k2, v2, …);\n  dictionary() is empty with its types set by the first entry. Keys are numbers, logicals or strings; values are of one type\n  (numbers, strings, logicals, cells, structs, …). d(key) gives the value (an array of keys gives an array of values),\n  d(key) = v adds or changes an entry, d(key) = [] removes it. A dictionary is a value: a copy does not change with the original.\n  keys(d), values(d), values(d, keys), isKey(d, keys), remove(d, keys), insert(d, keys, values), lookup(d, keys, \"FallbackValue\", v),\n  numEntries(d), entries(d) (a table), types(d), isConfigured(d); configureDictionary(keyType, valueType) makes an empty one.\n  Example: d = dictionary([\"pump\" \"valve\"], [3 5]); d(\"fan\") = 2; d(\"valve\")";

pub(crate) fn register(it: &mut Interpreter) {
    it.register("dictionary", DICTIONARY_HELP, |_, a, _| {
        let mut d = Data::default();
        if a.len() % 2 != 0 {
            return Err(Error::msg("dictionary takes keys and values in pairs: dictionary(keys, values)"));
        }
        for p in a.chunks(2) {
            d.add(&p[0], &p[1])?;
        }
        Ok(vec![dict_val(d)])
    });
    it.register(
        "configureDictionary",
        "d = configureDictionary(keyType, valueType) — an empty dictionary with those types, e.g. configureDictionary(\"string\", \"double\");\n  valueType \"cell\" holds values of any type",
        |_, a, _| {
            let [k, v] = a.as_slice() else { return Err(Error::msg("configureDictionary takes a key type and a value type")) };
            let kt = match k.text().map(str::to_ascii_lowercase).as_deref() {
                Some("double" | "single" | "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64") => KeyType::Double,
                Some("logical") => KeyType::Logical,
                Some("string" | "char") => KeyType::String,
                _ => return Err(Error::msg("configureDictionary: the key type is \"double\", \"logical\", \"string\" or an integer type")),
            };
            let vt = v.text().ok_or_else(|| Error::msg("configureDictionary: the value type must be text"))?;
            let vt = if vt == "char" { "string" } else { vt };
            Ok(vec![dict_val(Data { key_type: Some(kt), value_type: Some(vt.to_string()), ..Default::default() })])
        },
    );
    it.register("numEntries", "numEntries(d) — the number of entries in the dictionary d", |_, a, _| Ok(vec![Value::scalar(dict_arg(&a)?.data().keys.len() as f64)]));
    it.register("isConfigured", "isConfigured(d) — true once the dictionary d has its key and value types", |_, a, _| {
        let d = dict_arg(&a)?;
        Ok(vec![Value::boolean(d.data().key_type.is_some() && d.data().value_type.is_some())])
    });
    it.register("types", "[keyType, valueType] = types(d) — the key and value types of the dictionary d, as strings", |_, a, _| {
        let d = dict_arg(&a)?;
        let (Some(k), Some(v)) = (d.data().key_type, &d.data().value_type) else { return Err(Error::msg("types: the dictionary has no types yet")) };
        Ok(vec![Value::Str(k.name().into()), Value::Str(v.clone())])
    });
    it.register("entries", "entries(d) — the entries of the dictionary d as a table with the variables Key and Value", |it, a, _| {
        let d = dict_arg(&a)?;
        let (k, v) = columns(it, &d)?;
        let names = Value::Cell(Rc::new(CellArray::new(1, 2, vec![Value::Char("Key".into()), Value::Char("Value".into())])));
        it.call_named("table", vec![k, v, Value::Char("VariableNames".into()), names], 1)
    });
    it.register("insert", "d = insert(d, keys, values) — the dictionary d with entries added or changed", |_, a, _| {
        let [d, k, v] = a.as_slice() else { return Err(Error::msg("insert takes a dictionary, keys and values")) };
        let d = of(d).ok_or_else(|| Error::msg("insert needs a dictionary"))?;
        let mut data = d.data().clone();
        data.add(k, v)?;
        Ok(vec![dict_val(data)])
    });
    it.register(
        "lookup",
        "v = lookup(d, keys) — the values of keys in the dictionary d, as d(keys); lookup(d, keys, \"FallbackValue\", x) gives x for keys it does not have",
        |it, a, _| {
            let d = dict_arg(&a)?;
            let k = a.get(1).ok_or_else(|| Error::msg("lookup needs keys"))?;
            let fallback = match (a.get(2), a.get(3)) {
                (Some(n), Some(v)) if n.text().is_some_and(|n| n.eq_ignore_ascii_case("fallbackvalue")) => Some(v.clone()),
                (None, None) => None,
                _ => return Err(Error::msg("lookup: the only option is \"FallbackValue\"")),
            };
            let (_, ks, (r, c)) = keys_of(k)?;
            let vals = ks
                .iter()
                .map(|k| match (d.data().get(k), &fallback) {
                    (Ok(v), _) => Ok(v.clone()),
                    (Err(_), Some(f)) => Ok(f.clone()),
                    (Err(e), None) => Err(e),
                })
                .collect::<Result<Vec<_>>>()?;
            let vt = d.data().value_type.clone();
            Ok(vec![combine(it, vals, vt.as_deref(), r, c)?])
        },
    );
    // keys, values, isKey and remove also take a dictionary (they already take a containers.Map)
    wrap(it, "keys", |it, d, _| {
        let (k, _) = columns(it, d)?;
        Ok(vec![k])
    });
    wrap(it, "values", |it, d, a| match a.get(1) {
        None => Ok(vec![columns(it, d)?.1]),
        Some(k) => {
            let (_, ks, (r, c)) = keys_of(k)?;
            let vals = ks.iter().map(|k| d.data().get(k).cloned()).collect::<Result<Vec<_>>>()?;
            let vt = d.data().value_type.clone();
            Ok(vec![combine(it, vals, vt.as_deref(), r, c)?])
        }
    });
    wrap(it, "isKey", |_, d, a| {
        let k = a.get(1).ok_or_else(|| Error::msg("isKey needs keys"))?;
        let (_, ks, (r, c)) = keys_of(k)?;
        Ok(vec![Value::Bool(Matrix::new(r, c, ks.iter().map(|k| d.data().index.contains_key(k) as u8 as f64).collect()))])
    });
    wrap(it, "remove", |_, d, a| {
        let k = a.get(1).ok_or_else(|| Error::msg("remove needs keys"))?;
        let mut data = d.data().clone();
        for key in keys_of(k)?.1 {
            data.remove(&key);
        }
        Ok(vec![dict_val(data)])
    });
}

type DictFn = fn(&mut Interpreter, &Dict, &[Value]) -> Result<Vec<Value>>;

/// Put `f` in front of the builtin `name` when its first argument is a dictionary.
fn wrap(it: &mut Interpreter, name: &'static str, f: DictFn) {
    let old = it.builtin_fn(name);
    let help = it.builtin_help(name).unwrap_or(DICTIONARY_HELP);
    it.register(name, help, move |it, a, nargout| match a.first().and_then(of) {
        Some(d) => f(it, &d, &a),
        None => match &old {
            Some(g) => g(it, a, nargout),
            None => Err(Error::msg(format!("{name} needs a dictionary"))),
        },
    });
}

fn dict_arg(a: &[Value]) -> Result<Dict> {
    a.first().and_then(of).ok_or_else(|| Error::msg("this function needs a dictionary as its first argument"))
}

/// The keys and the values of a dictionary, each as a column.
fn columns(it: &mut Interpreter, d: &Dict) -> Result<(Value, Value)> {
    let n = d.data().keys.len();
    let kt = d.data().key_type.unwrap_or(KeyType::Double);
    let keys: Vec<Value> = d.data().keys.iter().map(|k| key_value(k, kt)).collect();
    let k = combine(it, keys, Some(if kt == KeyType::String { "string" } else if kt == KeyType::Logical { "logical" } else { "double" }), n, 1)?;
    let v = combine(it, d.data().vals.clone(), d.data().value_type.as_deref(), n, 1)?;
    Ok((k, v))
}
