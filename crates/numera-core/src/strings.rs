//! String arrays: `["a" "b"]`, `string`, `split`, `contains`, `==` and friends.
//!
//! A 1×1 string array is an ordinary [`Value::Str`]; larger ones are [`Value::Strs`].
//! A matrix literal makes a string array when one of its elements is a double-quoted
//! literal or a string array (MATLAB's `["a" "b"]`); rows of single-quoted literals or
//! plain string variables still concatenate as characters (`['ab' 'cd']` is `'abcd'`).

use crate::ast::{BinOp, Expr};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::rc::Rc;

/// A rows × cols array of strings, stored column by column like [`Matrix`].
#[derive(Clone, Debug, PartialEq)]
pub struct StrArray {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<String>,
}

impl StrArray {
    pub fn get(&self, r: usize, c: usize) -> &str {
        &self.data[c * self.rows + r]
    }
}

/// A string-array value; 1×1 becomes a plain string.
pub fn value(rows: usize, cols: usize, data: Vec<String>) -> Value {
    debug_assert_eq!(rows * cols, data.len());
    if rows == 1 && cols == 1 {
        Value::Str(data.into_iter().next().expect("one element"))
    } else {
        Value::Strs(Rc::new(StrArray { rows, cols, data }))
    }
}

/// `s'`: rows become columns.
pub fn transpose(a: &StrArray) -> Value {
    let data = (0..a.rows).flat_map(|r| (0..a.cols).map(move |c| (r, c))).map(|(r, c)| a.get(r, c).to_string()).collect();
    value(a.cols, a.rows, data)
}

/// A column of strings (table text columns, `split`).
pub fn column(data: Vec<String>) -> Value {
    let n = data.len();
    value(n, 1, data)
}

/// The elements of a string or string array, with its shape.
pub fn elems(v: &Value) -> Option<(usize, usize, Vec<String>)> {
    match v {
        Value::Str(s) => Some((1, 1, vec![s.clone()])),
        Value::Strs(a) => Some((a.rows, a.cols, a.data.clone())),
        _ => None,
    }
}

/// Strings from a string, string array, or number(s) (formatted).
pub fn to_strings(v: &Value) -> Result<(usize, usize, Vec<String>)> {
    if let Some(e) = elems(v) {
        return Ok(e);
    }
    let m = v.to_matrix()?;
    Ok((m.rows, m.cols, m.data.iter().map(|&x| short_num(x)).collect()))
}

/// A number as text without trailing zeros: 2.5 → "2.5", pi → "3.1416".
pub fn short_num(x: f64) -> String {
    let s = fmt_num(x);
    if s.contains('.') && !s.contains('e') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// A list of labels: a string array, or one string split at commas (outside `$…$`).
pub fn label_list(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::Strs(a) => Ok(a.data.clone()),
        Value::Str(s) => Ok(crate::tex::split_outside_math(s, ',').into_iter().map(|l| l.trim().to_string()).collect()),
        other => Err(Error::msg(format!("expected labels as text, got a {}", other.type_name()))
            .hint("give a string array such as [\"a\" \"b\"], or one string \"a, b\"")),
    }
}

pub(crate) fn not_a_number() -> Error {
    Error::msg("Cannot use a string array as numbers").hint("compare with ==, count with numel, or convert with str2double(s)")
}

pub(crate) fn not_one_string(a: &StrArray) -> Error {
    Error::msg(format!("Expected one string, got a {}×{} string array", a.rows, a.cols))
        .hint("pick one with s(k), or join them with join(s, \", \")")
}

pub fn display(a: &StrArray, name: &str) -> String {
    format!("{name} = {}×{} string array\n\n{}\n", a.rows, a.cols, grid(a, "    "))
}

/// The strings in quotes, one line per row, columns aligned.
pub fn grid(a: &StrArray, indent: &str) -> String {
    let cells: Vec<String> = a.data.iter().map(|x| format!("\"{x}\"")).collect();
    let mut s = String::new();
    for r in 0..a.rows {
        let row: Vec<String> = (0..a.cols)
            .map(|c| {
                let width = (0..a.rows).map(|r| cells[c * a.rows + r].chars().count()).max().unwrap_or(0);
                format!("{:<width$}", cells[c * a.rows + r])
            })
            .collect();
        s.push_str(&format!("{indent}{}\n", row.join("    ").trim_end()));
    }
    s
}

/// `[...]` with strings: a string array if any element is a double-quoted literal or a
/// string array. Returns `None` to fall back to numeric/character concatenation.
pub(crate) fn concat(rows: &[Vec<Expr>], vals: &[Vec<Value>]) -> Option<Result<Value>> {
    let any_dq = rows.iter().flatten().any(|e| matches!(e, Expr::DStr(_)));
    let any_arr = vals.iter().flatten().any(|v| matches!(v, Value::Strs(_)));
    let any_str = vals.iter().flatten().any(|v| matches!(v, Value::Str(_) | Value::Strs(_)));
    if !(any_str && (any_dq || any_arr)) {
        return None;
    }
    Some((|| {
        // each row: horizontally join the pieces (same number of rows each)
        let mut blocks: Vec<(usize, usize, Vec<String>)> = Vec::new();
        for row in vals {
            let mut parts: Vec<(usize, usize, Vec<String>)> = Vec::new();
            for v in row {
                let p = to_strings(v)?;
                if p.0 * p.1 > 0 {
                    parts.push(p);
                }
            }
            if parts.is_empty() {
                continue;
            }
            let r = parts[0].0;
            if let Some(bad) = parts.iter().find(|p| p.0 != r) {
                return Err(Error::msg(format!("Horizontal concatenation: row counts differ ({r} vs {})", bad.0)));
            }
            let cols = parts.iter().map(|p| p.1).sum();
            blocks.push((r, cols, parts.into_iter().flat_map(|p| p.2).collect()));
        }
        let Some(cols) = blocks.first().map(|b| b.1) else { return Ok(Value::Strs(Rc::new(StrArray { rows: 0, cols: 0, data: vec![] }))) };
        if blocks.iter().any(|b| b.1 != cols) {
            return Err(Error::msg("Vertical concatenation: column counts differ").hint("each row of a string array must have the same number of strings"));
        }
        let rows: usize = blocks.iter().map(|b| b.0).sum();
        let mut data = vec![String::new(); rows * cols];
        let mut r0 = 0;
        for (br, _, bd) in &blocks {
            for c in 0..cols {
                for r in 0..*br {
                    data[c * rows + r0 + r] = bd[c * br + r].clone();
                }
            }
            r0 += br;
        }
        Ok(value(rows, cols, data))
    })())
}

/// `==`, `~=` and `+` (join) on string arrays, element by element with a scalar
/// broadcast. Also `==`/`~=` between two strings, which compares whole strings
/// (`"ab" == "abc"` is false rather than a size error).
pub(crate) fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let both_text = matches!(a, Value::Str(_)) && matches!(b, Value::Str(_)) && matches!(op, BinOp::Eq | BinOp::Ne);
    if !matches!(a, Value::Strs(_)) && !matches!(b, Value::Strs(_)) && !both_text {
        return None;
    }
    Some((|| {
        let (ar, ac, ad) = to_strings(a)?;
        let (br, bc, bd) = to_strings(b)?;
        let (rows, cols) = if ad.len() == 1 {
            (br, bc)
        } else if bd.len() == 1 || (ar, ac) == (br, bc) {
            (ar, ac)
        } else {
            return Err(Error::msg(format!("String arrays of sizes {ar}×{ac} and {br}×{bc} do not match")));
        };
        let n = rows * cols;
        let pick = |d: &Vec<String>, k: usize| if d.len() == 1 { d[0].clone() } else { d[k].clone() };
        match op {
            BinOp::Eq | BinOp::Ne => {
                let eq = op == BinOp::Eq;
                Ok(Value::Bool(Matrix::new(rows, cols, (0..n).map(|k| ((pick(&ad, k) == pick(&bd, k)) == eq) as u8 as f64).collect())))
            }
            BinOp::Add => Ok(value(rows, cols, (0..n).map(|k| pick(&ad, k) + &pick(&bd, k)).collect())),
            _ => Err(Error::msg("This operator does not work on string arrays").hint("strings support ==, ~= and + (joining)")),
        }
    })())
}

impl Interpreter {
    /// `s(idx)` on a string array: index the element positions like a matrix.
    pub(crate) fn index_strings(&mut self, a: &StrArray, args: &[Expr]) -> Result<Value> {
        let pos = Matrix::new(a.rows, a.cols, (0..a.data.len()).map(|k| k as f64).collect());
        let picked = self.index_value(&Value::Num(pos), args)?.to_matrix()?;
        Ok(value(picked.rows, picked.cols, picked.data.iter().map(|&k| a.data[k as usize].clone()).collect()))
    }

    /// `s(idx) = "x"` on a string array (or a new variable): assign element positions.
    pub(crate) fn assign_strings(&mut self, name: &str, cur: Option<&StrArray>, args: &[Expr], rhs: &Value) -> Result<()> {
        let (rr, rc, rd) = to_strings(rhs)?;
        let old: Vec<String> = cur.map(|a| a.data.clone()).unwrap_or_default();
        let (r, c) = cur.map_or((0, 0), |a| (a.rows, a.cols));
        // positions: k + 1 = old element k, -(j + 1) = new element j, 0 = grown and empty
        let tmp = "\u{0}strpos";
        self.set_var(tmp, Value::Num(Matrix::new(r, c, (1..=old.len()).map(|k| k as f64).collect())));
        let rhs_pos = Value::Num(Matrix::new(rr, rc, (1..=rd.len()).map(|j| -(j as f64)).collect()));
        let res = self.assign_index(tmp, args, rhs_pos);
        let pos = self.get_var(tmp).cloned();
        self.remove_var(tmp);
        res?;
        let pos = pos.expect("assigned").to_matrix()?;
        let data = pos
            .data
            .iter()
            .map(|&p| if p > 0.0 { old[p as usize - 1].clone() } else if p < 0.0 { rd[(-p) as usize - 1].clone() } else { String::new() })
            .collect();
        self.set_var(name, value(pos.rows, pos.cols, data));
        Ok(())
    }
}

// ---------------------------------------------------------------- builtins

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn text(a: &[Value], i: usize, what: &str) -> Result<String> {
    match arg(a, i)? {
        Value::Str(s) => Ok(s.clone()),
        Value::Strs(x) => Err(not_one_string(x)),
        v => Err(Error::msg(format!("{what} must be a string, got a {}", v.type_name()))),
    }
}

/// Apply `f` to every string of argument 0, keeping the shape.
fn map_strings(a: &[Value], f: impl Fn(&str) -> String) -> Result<Vec<Value>> {
    let (r, c, d) = to_strings(arg(a, 0)?)?;
    Ok(vec![value(r, c, d.iter().map(|s| f(s)).collect())])
}

/// Apply a test to every string of argument 0, giving a logical array.
fn test_strings(a: &[Value], f: impl Fn(&str) -> bool) -> Result<Vec<Value>> {
    let (r, c, d) = to_strings(arg(a, 0)?)?;
    Ok(vec![Value::Bool(Matrix::new(r, c, d.iter().map(|s| f(s) as u8 as f64).collect()))])
}

/// The patterns of argument `i`: one string or a string array (any of them matches).
fn patterns(a: &[Value], i: usize) -> Result<Vec<String>> {
    match arg(a, i)? {
        Value::Str(s) => Ok(vec![s.clone()]),
        Value::Strs(x) => Ok(x.data.clone()),
        v => Err(Error::msg(format!("the pattern must be a string, got a {}", v.type_name()))),
    }
}

fn ignore_case(a: &[Value], from: usize) -> Result<bool> {
    match (a.get(from), a.get(from + 1)) {
        (Some(Value::Str(k)), Some(v)) if k.eq_ignore_ascii_case("ignorecase") => Ok(v.is_true()),
        (None, _) => Ok(false),
        _ => Err(Error::msg("the only option is \"IgnoreCase\", true")),
    }
}

pub fn register(it: &mut Interpreter) {
    it.register("string", "string(x) — numbers or text as a string array of the same shape, e.g. string([1 2 3])", |_, a, _| {
        let (r, c, d) = to_strings(arg(&a, 0)?)?;
        Ok(vec![value(r, c, d)])
    });
    it.register("strings", "strings(n) / strings(r, c) — a string array of empty strings", |_, a, _| {
        let get = |i: usize| -> Result<usize> {
            let v = arg(&a, i)?.as_scalar()?;
            if v < 0.0 || v.fract() != 0.0 {
                return Err(Error::msg("sizes must be non-negative whole numbers"));
            }
            Ok(v as usize)
        };
        let (r, c) = match a.len() {
            0 => (1, 1),
            1 => (get(0)?, get(0)?),
            _ => (get(0)?, get(1)?),
        };
        Ok(vec![value(r, c, vec![String::new(); r * c])])
    });
    it.register("isstring", "isstring(x) — true for strings and string arrays", |_, a, _| {
        Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Str(_) | Value::Strs(_)))])
    });
    it.register(
        "strcat",
        "strcat(a, b, ...) — join strings; with string arrays, element by element (a scalar joins every element)",
        |_, a, _| {
            let mut acc: Option<Value> = None;
            for v in &a {
                let v = match v {
                    Value::Str(_) | Value::Strs(_) => v.clone(),
                    other => {
                        let (r, c, d) = to_strings(other)?;
                        value(r, c, d)
                    }
                };
                acc = Some(match acc {
                    None => v,
                    Some(p) => match binary(BinOp::Add, &p, &v) {
                        Some(r) => r?,
                        None => Value::Str(format!("{}{}", p.as_str()?, v.as_str()?)),
                    },
                });
            }
            Ok(vec![acc.unwrap_or_else(|| Value::Str(String::new()))])
        },
    );
    it.register("upper", "upper(s) — uppercase (strings and string arrays)", |_, a, _| map_strings(&a, str::to_uppercase));
    it.register("lower", "lower(s) — lowercase (strings and string arrays)", |_, a, _| map_strings(&a, str::to_lowercase));
    it.register("strtrim", "strtrim(s) — remove leading and trailing white space", |_, a, _| map_strings(&a, |s| s.trim().to_string()));
    it.register("strlength", "strlength(s) — number of characters of each string", |_, a, _| {
        let (r, c, d) = to_strings(arg(&a, 0)?)?;
        Ok(vec![Value::Num(Matrix::new(r, c, d.iter().map(|s| s.chars().count() as f64).collect()))])
    });
    it.register(
        "contains",
        "contains(s, pattern) — true where s contains the pattern (or any of a string array of patterns); option \"IgnoreCase\", true",
        |_, a, _| {
            let pats = patterns(&a, 1)?;
            if ignore_case(&a, 2)? {
                let pats: Vec<String> = pats.iter().map(|p| p.to_lowercase()).collect();
                test_strings(&a, |s| {
                    let s = s.to_lowercase();
                    pats.iter().any(|p| s.contains(p.as_str()))
                })
            } else {
                test_strings(&a, |s| pats.iter().any(|p| s.contains(p.as_str())))
            }
        },
    );
    it.register("startsWith", "startsWith(s, prefix) — true where s starts with the prefix", |_, a, _| {
        let pats = patterns(&a, 1)?;
        test_strings(&a, |s| pats.iter().any(|p| s.starts_with(p.as_str())))
    });
    it.register("endsWith", "endsWith(s, suffix) — true where s ends with the suffix", |_, a, _| {
        let pats = patterns(&a, 1)?;
        test_strings(&a, |s| pats.iter().any(|p| s.ends_with(p.as_str())))
    });
    it.register("replace", "replace(s, old, new) — replace every occurrence of old by new", |_, a, _| {
        let (old, new) = (text(&a, 1, "the text to replace")?, text(&a, 2, "the replacement")?);
        map_strings(&a, |s| s.replace(&old, &new))
    });
    it.register("strrep", "strrep(s, old, new) — same as replace", |_, a, _| {
        let (old, new) = (text(&a, 1, "the text to replace")?, text(&a, 2, "the replacement")?);
        map_strings(&a, |s| s.replace(&old, &new))
    });
    for name in ["split", "strsplit"] {
        it.register(
            name,
            "split(s) / split(s, delimiter) — split one string at white space (or the delimiter) into a column of strings",
            move |_, a, _| {
                let s = text(&a, 0, "the text to split")?;
                let parts: Vec<String> = match a.get(1) {
                    None => s.split_whitespace().map(String::from).collect(),
                    Some(_) => {
                        let d = text(&a, 1, "the delimiter")?;
                        if d.is_empty() {
                            return Err(Error::msg("the delimiter cannot be empty"));
                        }
                        s.split(d.as_str()).map(String::from).collect()
                    }
                };
                // MATLAB: split gives a column, strsplit a row
                let n = parts.len();
                Ok(vec![if name == "split" { value(n, 1, parts) } else { value(1, n, parts) }])
            },
        );
    }
    it.register("strjoin", "strjoin(s) / strjoin(s, delimiter) — join a string array into one string (default delimiter \" \")", |_, a, _| join(&a));
    it.register("str2double", "str2double(s) — numbers from strings, NaN where a string is not a number", |_, a, _| {
        let (r, c, d) = to_strings(arg(&a, 0)?)?;
        Ok(vec![Value::Num(Matrix::new(r, c, d.iter().map(|s| s.trim().parse::<f64>().unwrap_or(f64::NAN)).collect()))])
    });
}

/// `join(s, delimiter)` on strings (`join` on tables is the table join).
pub(crate) fn join(a: &[Value]) -> Result<Vec<Value>> {
    let (_, _, d) = to_strings(arg(a, 0)?)?;
    let sep = match a.get(1) {
        Some(_) => text(a, 1, "the delimiter")?,
        None => " ".into(),
    };
    Ok(vec![Value::Str(d.join(&sep))])
}
