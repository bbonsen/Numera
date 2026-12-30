//! `jsondecode` and `jsonencode`, with MATLAB's mapping between JSON and values.
//!
//! The parser is written here rather than taken from serde_json, whose maps sort their keys:
//! struct fields keep the order of the file, as in MATLAB.
//!
//! Decoding: null → [] (NaN inside an array of numbers), true/false → logical, a number →
//! double, a string → char row, an object → scalar struct (keys made valid field names). An
//! array becomes a column of numbers or logicals when all its elements are, a matrix (one row
//! per element) when all are arrays of numbers of one length, a struct array (a column) when
//! all are objects with the same keys, and otherwise a cell column.
//!
//! Encoding is the reverse: numeric vectors are arrays, matrices arrays of rows, NaN and Inf
//! null, cells and string arrays arrays, structs objects (struct arrays arrays of objects),
//! tables arrays of one object per row.

use numera_core::containers::{cell_val, struct_val, CellArray, StructArray};
use numera_core::error::{Error, Result};
use numera_core::value::Value;
use numera_core::{Interpreter, Matrix};

/// A JSON value with object keys in file order.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl P<'_> {
    fn err(&self, what: &str) -> Error {
        // the line and column of the position, for the message
        let before = &self.s[..self.i.min(self.s.len())];
        let line = before.iter().filter(|&&c| c == b'\n').count() + 1;
        let col = before.iter().rev().take_while(|&&c| c != b'\n').count() + 1;
        Error::msg(format!("not valid JSON: {what} at line {line}, column {col}"))
    }
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn word(&mut self, w: &str, v: Json) -> Result<Json> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(self.err("an unexpected word"))
        }
    }
    fn value(&mut self) -> Result<Json> {
        self.ws();
        if self.depth > 512 {
            return Err(self.err("nesting deeper than 512 levels"));
        }
        match self.s.get(self.i) {
            None => Err(self.err("the text ends where a value should be")),
            Some(b'n') => self.word("null", Json::Null),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                self.depth += 1;
                let mut out = Vec::new();
                if !self.eat(b']') {
                    loop {
                        out.push(self.value()?);
                        if self.eat(b',') {
                            continue;
                        }
                        if self.eat(b']') {
                            break;
                        }
                        return Err(self.err("expected , or ] in an array"));
                    }
                }
                self.depth -= 1;
                Ok(Json::Arr(out))
            }
            Some(b'{') => {
                self.i += 1;
                self.depth += 1;
                let mut out: Vec<(String, Json)> = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        if self.s.get(self.i) != Some(&b'"') {
                            return Err(self.err("expected a key in quotes"));
                        }
                        let k = self.string()?;
                        if !self.eat(b':') {
                            return Err(self.err("expected : after a key"));
                        }
                        let v = self.value()?;
                        // a repeated key keeps the last value, in the first one's place
                        match out.iter_mut().find(|(n, _)| *n == k) {
                            Some(slot) => slot.1 = v,
                            None => out.push((k, v)),
                        }
                        if self.eat(b',') {
                            continue;
                        }
                        if self.eat(b'}') {
                            break;
                        }
                        return Err(self.err("expected , or } in an object"));
                    }
                }
                self.depth -= 1;
                Ok(Json::Obj(out))
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let start = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                t.parse::<f64>().map(Json::Num).map_err(|_| {
                    self.i = start;
                    self.err("a malformed number")
                })
            }
            Some(_) => Err(self.err("an unexpected character")),
        }
    }
    fn hex4(&mut self) -> Result<u32> {
        let h = self.s.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok());
        self.i += 4;
        h.ok_or_else(|| self.err("a malformed \\u escape"))
    }
    fn string(&mut self) -> Result<String> {
        self.i += 1; // the opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return Err(self.err("a string that does not end")) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return Err(self.err("a string that does not end")) };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&hi) && self.s.get(self.i..self.i + 2) == Some(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                0x10000 + ((hi - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff)
                            } else {
                                hi
                            };
                            char::from_u32(code).unwrap_or('\u{fffd}')
                        }
                        _ => return Err(self.err("an unknown escape in a string")),
                    };
                    let mut b = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                }
                _ => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

/// Parse JSON text.
pub fn parse(text: &str) -> Result<Json> {
    let mut p = P { s: text.as_bytes(), i: 0, depth: 0 };
    // a byte order mark is allowed before the value
    if text.starts_with('\u{feff}') {
        p.i = 3;
    }
    let v = p.value()?;
    p.ws();
    if p.i < p.s.len() {
        return Err(p.err("more text after the value"));
    }
    Ok(v)
}

/// A valid field name, as matlab.lang.makeValidName: other characters become "_", and a
/// name that does not start with a letter gets "x" in front.
pub fn valid_name(k: &str) -> String {
    let mut s: String = k.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        s.insert(0, 'x');
    }
    s
}

fn num_of(j: &Json) -> Option<f64> {
    match j {
        Json::Num(x) => Some(*x),
        Json::Null => Some(f64::NAN),
        _ => None,
    }
}

/// The value MATLAB's jsondecode gives.
pub fn to_value(j: &Json) -> Value {
    match j {
        Json::Null => Value::Num(Matrix::zeros(0, 0)),
        Json::Bool(b) => Value::boolean(*b),
        Json::Num(x) => Value::scalar(*x),
        Json::Str(s) => Value::Char(s.clone()),
        Json::Obj(kv) => struct_val(StructArray::scalar(kv.iter().map(|(k, v)| (valid_name(k), to_value(v))).collect())),
        Json::Arr(a) if a.is_empty() => Value::Num(Matrix::zeros(0, 0)),
        Json::Arr(a) => {
            // numbers (null among them is NaN; all null stays a cell)
            if a.iter().all(|x| num_of(x).is_some()) && a.iter().any(|x| matches!(x, Json::Num(_))) {
                return Value::Num(Matrix::col_vec(a.iter().filter_map(num_of).collect()));
            }
            if a.iter().all(|x| matches!(x, Json::Bool(_))) {
                return Value::Bool(Matrix::col_vec(a.iter().map(|x| matches!(x, Json::Bool(true)) as u8 as f64).collect()));
            }
            // a matrix: arrays of numbers, all of one length
            let rows: Option<Vec<Vec<f64>>> = a
                .iter()
                .map(|x| match x {
                    Json::Arr(r) if !r.is_empty() && r.iter().all(|y| num_of(y).is_some()) && r.iter().any(|y| matches!(y, Json::Num(_))) => Some(r.iter().filter_map(num_of).collect()),
                    _ => None,
                })
                .collect();
            if let Some(rows) = rows.filter(|r| r.iter().all(|x| x.len() == r[0].len())) {
                return Value::Num(Matrix::from_rows(&rows));
            }
            // a struct array: objects with the same keys
            if let Some(Json::Obj(first)) = a.first() {
                let keys: Vec<&String> = first.iter().map(|(k, _)| k).collect();
                let same = a.iter().all(|x| matches!(x, Json::Obj(kv) if kv.len() == keys.len() && kv.iter().zip(&keys).all(|((k, _), k0)| k == *k0)));
                if same {
                    let fields = keys.iter().map(|k| valid_name(k)).collect();
                    let elems = a.iter().map(|x| if let Json::Obj(kv) = x { kv.iter().map(|(_, v)| to_value(v)).collect() } else { vec![] }).collect();
                    return struct_val(StructArray { nd: Vec::new(), class: None, rows: a.len(), cols: 1, fields, elems });
                }
            }
            cell_val(CellArray::new(a.len(), 1, a.iter().map(to_value).collect()))
        }
    }
}

struct Enc {
    pretty: bool,
    nan_as_null: bool,
}

impl Enc {
    fn num(&self, x: f64, out: &mut String) {
        if x.is_finite() {
            if x == x.trunc() && x.abs() < 1e15 {
                out.push_str(&format!("{}", x as i64));
            } else {
                out.push_str(&format!("{x}"));
            }
        } else if self.nan_as_null {
            out.push_str("null");
        } else {
            out.push_str(if x.is_nan() { "NaN" } else if x > 0.0 { "Infinity" } else { "-Infinity" });
        }
    }
    fn nl(&self, out: &mut String, depth: usize) {
        if self.pretty {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    }
    fn list(&self, items: &[Value], out: &mut String, depth: usize) -> Result<()> {
        out.push('[');
        for (k, v) in items.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            self.nl(out, depth + 1);
            self.value(v, out, depth + 1)?;
        }
        if !items.is_empty() {
            self.nl(out, depth);
        }
        out.push(']');
        Ok(())
    }
    fn object(&self, fields: &[String], vals: &[Value], out: &mut String, depth: usize) -> Result<()> {
        out.push('{');
        for (k, (f, v)) in fields.iter().zip(vals).enumerate() {
            if k > 0 {
                out.push(',');
            }
            self.nl(out, depth + 1);
            string(f, out);
            out.push(':');
            if self.pretty {
                out.push(' ');
            }
            self.value(v, out, depth + 1)?;
        }
        if !fields.is_empty() {
            self.nl(out, depth);
        }
        out.push('}');
        Ok(())
    }
    fn matrix(&self, m: &Matrix, logical: bool, out: &mut String, depth: usize) -> Result<()> {
        let one = |x: f64, out: &mut String| {
            if logical {
                out.push_str(if x != 0.0 { "true" } else { "false" });
            } else {
                self.num(x, out);
            }
        };
        if m.ndims() > 2 {
            return Err(Error::msg("jsonencode takes numbers of at most two dimensions"));
        }
        if m.is_scalar() {
            one(m.data[0], out);
        } else if m.is_vector() || m.is_empty() {
            out.push('[');
            for (k, &x) in m.data.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                one(x, out);
            }
            out.push(']');
        } else {
            out.push('[');
            for r in 0..m.rows {
                if r > 0 {
                    out.push(',');
                }
                self.nl(out, depth + 1);
                out.push('[');
                for c in 0..m.cols {
                    if c > 0 {
                        out.push(',');
                    }
                    one(m.get(r, c), out);
                }
                out.push(']');
            }
            self.nl(out, depth);
            out.push(']');
        }
        Ok(())
    }
    fn value(&self, v: &Value, out: &mut String, depth: usize) -> Result<()> {
        if depth > 512 {
            return Err(Error::msg("jsonencode: the value is nested more than 512 levels deep"));
        }
        match v {
            Value::Char(s) | Value::Str(s) => string(s, out),
            Value::Strs(a) => {
                if a.data.len() == 1 {
                    string(&a.data[0], out);
                } else {
                    self.list(&a.data.iter().map(|s| Value::Str(s.clone())).collect::<Vec<_>>(), out, depth)?;
                }
            }
            Value::CharMat(_) => self.list(&numera_core::value::char_rows(match v {
                Value::CharMat(m) => m,
                _ => unreachable!(),
            })
            .into_iter()
            .map(Value::Char)
            .collect::<Vec<_>>(), out, depth)?,
            Value::Bool(m) => self.matrix(m, true, out, depth)?,
            Value::Cell(c) => self.list(&c.data, out, depth)?,
            Value::Struct(s) => {
                if s.numel() == 1 {
                    self.object(&s.fields, &s.elems[0], out, depth)?;
                } else {
                    out.push('[');
                    for (k, e) in s.elems.iter().enumerate() {
                        if k > 0 {
                            out.push(',');
                        }
                        self.nl(out, depth + 1);
                        self.object(&s.fields, e, out, depth + 1)?;
                    }
                    if !s.elems.is_empty() {
                        self.nl(out, depth);
                    }
                    out.push(']');
                }
            }
            Value::Table(t) => {
                // one object per row
                let names = t.names.clone();
                let n = t.nrows();
                out.push('[');
                for r in 0..n {
                    if r > 0 {
                        out.push(',');
                    }
                    self.nl(out, depth + 1);
                    let vals: Vec<Value> = t
                        .cols
                        .iter()
                        .map(|c| match c {
                            numera_core::data::Column::Num(v) => Value::scalar(v[r]),
                            numera_core::data::Column::Str(v) => Value::Str(v[r].clone()),
                            // datetimes and durations as their text, complex numbers too
                            c => Value::Str(c.cell(r)),
                        })
                        .collect();
                    self.object(&names, &vals, out, depth + 1)?;
                }
                if n > 0 {
                    self.nl(out, depth);
                }
                out.push(']');
            }
            v => match v.to_matrix() {
                Ok(m) => self.matrix(&m, false, out, depth)?,
                Err(_) => return Err(Error::msg(format!("jsonencode cannot encode a {}", v.type_name()))),
            },
        }
        Ok(())
    }
}

fn string(s: &str, out: &mut String) {
    // a missing string is null, as in MATLAB
    if numera_core::strings::is_missing(s) {
        out.push_str("null");
        return;
    }
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// JSON text for a value.
pub fn encode(v: &Value, pretty: bool, nan_as_null: bool) -> Result<String> {
    let mut out = String::new();
    Enc { pretty, nan_as_null }.value(v, &mut out, 0)?;
    Ok(out)
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "jsondecode",
        "v = jsondecode(text) — the value of JSON text: objects become structs, arrays of numbers column vectors (arrays of rows matrices),\n  arrays of objects with the same keys struct arrays, other arrays cell arrays; null is [] (NaN among numbers).\n  Example: s = jsondecode(fileread(\"config.json\")); s.name",
        |_, a, _| {
            let t = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg("jsondecode needs JSON text").hint("e.g. jsondecode(fileread(\"data.json\"))"))?;
            Ok(vec![to_value(&parse(t)?)])
        },
    );
    it.register(
        "jsonencode",
        "text = jsonencode(v) — JSON text for a value: structs become objects, vectors arrays, matrices arrays of rows, cells arrays, NaN and Inf null.\n  jsonencode(v, \"PrettyPrint\", true) indents it; \"ConvertInfAndNaN\", false writes NaN and Infinity instead of null.",
        |_, a, _| {
            let v = a.first().ok_or_else(|| Error::msg("jsonencode needs a value"))?;
            let (mut pretty, mut null) = (false, true);
            let mut i = 1;
            while i < a.len() {
                let k = a[i].text().ok_or_else(|| Error::msg("jsonencode: expected an option name"))?.to_lowercase();
                let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{k}\" has no value")))?;
                match k.as_str() {
                    "prettyprint" => pretty = val.is_true(),
                    "convertinfandnan" => null = val.is_true(),
                    _ => return Err(Error::msg(format!("unknown option \"{k}\"")).hint("the options are \"PrettyPrint\" and \"ConvertInfAndNaN\"")),
                }
                i += 2;
            }
            Ok(vec![Value::Char(encode(v, pretty, null)?)])
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_order_and_escapes() {
        let j = parse(r#"{"b": 1, "a": [1, 2.5, null], "s": "x\u00e9\ud83d\ude00\n", "t": true}"#).unwrap();
        let Json::Obj(kv) = &j else { panic!() };
        assert_eq!(kv.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["b", "a", "s", "t"]);
        assert_eq!(kv[2].1, Json::Str("xé😀\n".into()));
        assert!(parse("[1, 2").is_err());
        assert!(parse("{\"a\": 1} x").is_err());
        assert!(parse(&"[".repeat(10_000)).is_err());
    }

    #[test]
    fn names() {
        assert_eq!(valid_name("first name"), "first_name");
        assert_eq!(valid_name("1x"), "x1x");
        assert_eq!(valid_name("_a"), "x_a");
    }
}
