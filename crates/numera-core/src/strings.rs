//! String arrays: `["a" "b"]`, `string`, `split`, `contains`, `==` and friends.
//!
//! A 1×1 string array is an ordinary [`Value::Str`]; larger ones are [`Value::Strs`].
//! Single-quoted text is a character row ([`Value::Char`]), as in MATLAB. A matrix
//! literal makes a string array when one of its elements is a string or string array
//! (`["a" 'b']`); character rows alone concatenate as characters (`['ab' 'cd']` is `'abcd'`).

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

/// A missing string (`<missing>`, from `string(NaN)` or `string(missing)`): a text no one
/// types, so string arrays need no other kind of element.
pub const MISSING: &str = "\u{FFFF}<missing>\u{FFFF}";

/// True for the missing string.
pub fn is_missing(s: &str) -> bool {
    s == MISSING
}

/// Strings for a string-array result: like [`to_strings`], but NaN gives a missing string.
pub(crate) fn strings_of(v: &Value) -> Result<(usize, usize, Vec<String>)> {
    if let Value::Num(m) = v {
        return Ok((m.rows, m.cols, m.data.iter().map(|&x| if x.is_nan() { MISSING.to_string() } else { short_num(x) }).collect()));
    }
    // a cell of text and numbers ({"a", NaN, 2}): each element one string, NaN missing
    if let Value::Cell(c) = v {
        if c.data.iter().any(|x| x.text().is_none()) {
            let data = c
                .data
                .iter()
                .map(|x| match x {
                    Value::Num(m) if m.data.len() == 1 => Ok(if m.data[0].is_nan() { MISSING.to_string() } else { short_num(m.data[0]) }),
                    Value::Bool(b) if b.data.len() == 1 => Ok(if b.data[0] != 0.0 { "true" } else { "false" }.to_string()),
                    x => x.text().map(str::to_string).ok_or_else(|| Error::msg(format!("Cannot turn a {} in a cell array into a string", x.type_name())).hint("each element must be text or one number")),
                })
                .collect::<Result<Vec<_>>>()?;
            return Ok((c.rows, c.cols, data));
        }
    }
    to_strings(v)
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
        Value::Str(s) | Value::Char(s) => Some((1, 1, vec![s.clone()])),
        Value::Strs(a) => Some((a.rows, a.cols, a.data.clone())),
        _ => None,
    }
}

/// Strings from a string, string array, or number(s) (formatted).
pub fn to_strings(v: &Value) -> Result<(usize, usize, Vec<String>)> {
    if let Some(e) = elems(v) {
        return Ok(e);
    }
    // a cell array of text ({'a', 'b'}), as MATLAB's string functions take it
    if let Value::Cell(c) = v {
        if let Some(d) = c.data.iter().map(|x| x.text().map(str::to_string)).collect::<Option<Vec<_>>>() {
            return Ok((c.rows, c.cols, d));
        }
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
    let cells: Vec<String> = a.data.iter().map(|x| if is_missing(x) { "<missing>".to_string() } else { format!("\"{x}\"") }).collect();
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
    // a string (not characters) anywhere makes a string array, as in MATLAB
    let _ = rows;
    if !vals.iter().flatten().any(|v| matches!(v, Value::Str(_) | Value::Strs(_))) {
        return None;
    }
    Some((|| {
        // each row: horizontally join the pieces (same number of rows each)
        let mut blocks: Vec<(usize, usize, Vec<String>)> = Vec::new();
        for row in vals {
            let mut parts: Vec<(usize, usize, Vec<String>)> = Vec::new();
            for v in row {
                // ["a" NaN] and ["a" missing]: NaN is a missing string, as string(NaN) gives
                let p = strings_of(v)?;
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
    // a string compared with a string or characters compares whole texts; two char rows
    // compare character by character (the numeric code handles that)
    let both_text = matches!((a, b), (Value::Str(_), Value::Str(_) | Value::Char(_)) | (Value::Char(_), Value::Str(_)))
        && matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
    // "total: " + 6 joins the number as text, as string(6) gives it
    let number = |v: &Value| matches!(v, Value::Num(_) | Value::Bool(_));
    let joins_number = op == BinOp::Add && ((matches!(a, Value::Str(_)) && number(b)) || (number(a) && matches!(b, Value::Str(_))));
    // s == missing: NaN stands for a missing string
    let nan = |v: &Value| matches!(v, Value::Num(m) if m.data.len() == 1 && m.data[0].is_nan());
    let both_text = both_text || (matches!(op, BinOp::Eq | BinOp::Ne) && ((matches!(a, Value::Str(_)) && nan(b)) || (nan(a) && matches!(b, Value::Str(_)))));
    if !matches!(a, Value::Strs(_)) && !matches!(b, Value::Strs(_)) && !both_text && !joins_number {
        return None;
    }
    // a logical joins as "true" or "false"
    let texts = |v: &Value| match v {
        Value::Bool(m) => Ok((m.rows, m.cols, m.data.iter().map(|&x| if x != 0.0 { "true" } else { "false" }.to_string()).collect())),
        other => strings_of(other),
    };
    Some((|| {
        let (ar, ac, ad) = texts(a)?;
        let (br, bc, bd) = texts(b)?;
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
            // a missing string equals nothing, not even another missing string
            BinOp::Eq | BinOp::Ne => {
                let eq = op == BinOp::Eq;
                let same = |k| {
                    let (x, y) = (pick(&ad, k), pick(&bd, k));
                    !is_missing(&x) && x == y
                };
                Ok(Value::Bool(Matrix::new(rows, cols, (0..n).map(|k| (same(k) == eq) as u8 as f64).collect())))
            }
            BinOp::Add => Ok(value(
                rows,
                cols,
                (0..n)
                    .map(|k| {
                        let (x, y) = (pick(&ad, k), pick(&bd, k));
                        if is_missing(&x) || is_missing(&y) { MISSING.to_string() } else { x + &y }
                    })
                    .collect(),
            )),
            // order by character code; a missing string is in no order
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let data = (0..n).map(|k| crate::string_order::ordered(op, &pick(&ad, k), &pick(&bd, k)) as u8 as f64).collect();
                Ok(Value::Bool(Matrix::new(rows, cols, data)))
            }
            _ => Err(Error::msg("This operator does not work on string arrays").hint("strings support ==, ~=, <, <=, >, >= and + (joining)")),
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
    pub(crate) fn assign_strings(&mut self, cur: Option<&StrArray>, args: &[Expr], rhs: &Value) -> Result<Value> {
        let (rr, rc, rd) = strings_of(rhs)?;
        let old: Vec<String> = cur.map(|a| a.data.clone()).unwrap_or_default();
        let (r, c) = cur.map_or((0, 0), |a| (a.rows, a.cols));
        // positions: k + 1 = old element k, -(j + 1) = new element j, 0 = grown and empty
        let old_pos = Value::Num(Matrix::new(r, c, (1..=old.len()).map(|k| k as f64).collect()));
        let rhs_pos = Value::Num(Matrix::new(rr, rc, (1..=rd.len()).map(|j| -(j as f64)).collect()));
        let pos = self.assign_index(Some(old_pos), args, rhs_pos)?.to_matrix()?;
        let data = pos
            .data
            .iter()
            .map(|&p| if p > 0.0 { old[p as usize - 1].clone() } else if p < 0.0 { rd[(-p) as usize - 1].clone() } else { MISSING.to_string() })
            .collect();
        Ok(value(pos.rows, pos.cols, data))
    }
}

// ---------------------------------------------------------------- char vs string at builtin calls

/// Builtins that see character rows as they are (they report types and shapes, or keep
/// values unchanged). All other builtins get character rows as strings, so each one
/// handles text once; see [`text_args`].
pub(crate) const RAW_CHAR: &[&str] = &[
    "class", "ischar", "isstring", "iscellstr", "iscell", "isstruct", "isnumeric", "islogical", "isa", "isreal", "isfloat",
    "size", "numel", "length", "isempty", "ndims", "isrow", "iscolumn", "isvector", "isscalar", "double", "char",
    "cellfun", "arrayfun", "cell", "num2cell", "cell2mat", "struct", "setfield", "getfield", "deal", "isequal", "struct2cell",
    "disp", "display", "whos",
    "containers.Map", "isKey", "keys", "values", "remove", "addRequired", "addOptional", "addParameter", "addParamValue", "parse",
    "assignin", "evalin", "eval", "feval", "inputParser", "cellstr", "global", "persistent", "transpose", "ctranspose",
    // printf conversions tell characters (codes for %d) from strings themselves
    "sprintf", "fprintf", "printf",
    // both outputs follow the input: characters or strings
    "strtok",
    // sets and regular expressions tell characters from strings themselves
    "ismember", "union", "intersect", "setdiff", "setxor", "regexp", "regexpi", "regexprep",
    // the name-space matrix holds one name per column
    "decsg",
];

/// Builtins that keep their first argument raw (so `fliplr('abc')` stays characters) but
/// get text options as strings (`sort(s, 'descend')`).
pub(crate) const RAW_FIRST: &[&str] = &["fliplr", "flipud", "flip", "circshift", "repmat", "reshape", "sort", "unique"];

/// Builtins that return a string whatever their input (MATLAB's `string`).
pub(crate) const STRING_OUT: &[&str] = &["string", "strings", "compose", "convertCharsToStrings"];

/// Builtins whose text result is a character row whatever their input, as in MATLAB.
pub(crate) const CHAR_OUT: &[&str] = &[
    "num2str", "mat2str", "int2str", "genpath", "class", "pwd", "lasterr", "which", "path", "blanks", "func2str", "datestr", "fileread", "tempdir",
];

/// Builtins that keep the characters of a character row in a new order (`fliplr('abc')`).
pub(crate) const CHAR_SHAPE: &[&str] = &["fliplr", "flipud", "flip", "circshift", "repmat", "sort", "unique"];

fn char_to_string(v: &Value) -> Option<Value> {
    match v {
        Value::Char(s) => Some(Value::Str(s.clone())),
        // a character matrix gives one string per row (string(['ab'; 'cd']) is ["ab"; "cd"])
        Value::CharMat(m) => Some(value(m.rows, 1, crate::value::char_rows(m))),
        Value::Cell(c) if c.data.iter().any(|x| matches!(x, Value::Char(_) | Value::Cell(_))) => {
            let data = c.data.iter().map(|x| char_to_string(x).unwrap_or_else(|| x.clone())).collect();
            Some(Value::Cell(Rc::new(crate::containers::CellArray::new(c.rows, c.cols, data))))
        }
        _ => None,
    }
}

/// Which arguments of a builtin call were character rows.
#[derive(Clone, Copy)]
pub(crate) struct CharArgs {
    any: bool,
    first: bool,
    /// a character matrix was given: string-array results come back as one
    mat: bool,
    /// a string or string array was given too: text results stay strings (`strrep("ab", 'a', 'x')`)
    string: bool,
}

/// Arguments for the builtin `name`: character rows become strings (inside cells too),
/// unless the builtin wants them raw. Also says which arguments were character rows.
pub(crate) fn text_args(name: &str, args: Vec<Value>) -> (Vec<Value>, CharArgs) {
    let is_char = |v: &Value| matches!(v, Value::Char(_) | Value::CharMat(_));
    let had_char = CharArgs {
        any: args.iter().any(is_char),
        first: args.first().is_some_and(is_char),
        mat: args.iter().any(|v| matches!(v, Value::CharMat(_))),
        string: args.iter().any(|v| matches!(v, Value::Str(_) | Value::Strs(_))),
    };
    if !args.iter().any(|v| matches!(v, Value::Char(_) | Value::CharMat(_) | Value::Cell(_))) || RAW_CHAR.contains(&name) || crate::everyday_text::RAW_TEXT.contains(&name) {
        return (args, had_char);
    }
    let keep = RAW_FIRST.contains(&name) as usize;
    (args.into_iter().enumerate().map(|(k, v)| if k < keep { v } else { char_to_string(&v).unwrap_or(v) }).collect(), had_char)
}

/// The result of the builtin `name` as MATLAB types it: text from character input comes
/// back as characters (`upper('ab')` is char), as do the always-char builtins.
pub(crate) fn char_result(name: &str, mut out: Vec<Value>, had_char: CharArgs) -> Vec<Value> {
    if let Some(first @ (Value::Str(_) | Value::Strs(_) | Value::Num(_))) = out.first_mut() {
        if matches!(first, Value::Num(_)) && !had_char.first {
            return out;
        }
        let as_char = CHAR_OUT.contains(&name) || (had_char.any && !had_char.string && !STRING_OUT.contains(&name));
        match first {
            Value::Str(s) if as_char => *first = Value::Char(std::mem::take(s)),
            Value::Strs(x) if as_char && had_char.mat && x.cols == 1 => *first = crate::value::char_padded(&x.data),
            Value::Num(m) if had_char.first && CHAR_SHAPE.contains(&name) => *first = crate::value::char_value(m),
            _ => {}
        }
    }
    out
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
    // a missing string stays missing
    Ok(vec![value(r, c, d.iter().map(|s| if is_missing(s) { s.clone() } else { f(s) }).collect())])
}

/// Apply a test to every string of argument 0, giving a logical array.
fn test_strings(a: &[Value], f: impl Fn(&str) -> bool) -> Result<Vec<Value>> {
    let (r, c, d) = to_strings(arg(a, 0)?)?;
    Ok(vec![Value::Bool(Matrix::new(r, c, d.iter().map(|s| (!is_missing(s) && f(s)) as u8 as f64).collect()))])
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
        let (r, c, d) = strings_of(arg(&a, 0)?)?;
        Ok(vec![value(r, c, d)])
    });
    it.register("strings", "strings(n) / strings(r, c) — a string array of empty strings", |_, a, _| {
        let (r, c) = crate::builtins::dims(&a)?;
        let n = crate::alloc::numel_of(&[r, c], std::mem::size_of::<String>())?;
        Ok(vec![value(r, c, crate::alloc::filled(n, String::new())?)])
    });
    it.register("ischar", "ischar(x) — true for characters such as 'abc' or ['ab'; 'cd'] (\"abc\" is a string)", |_, a, _| {
        Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Char(_) | Value::CharMat(_)))])
    });
    it.register(
        "char",
        "char(x) — characters: char(\"abc\") is 'abc', char([72 105]) is 'Hi'; char(a, b, ...), char({'a', 'bcd'}) or char of a string array\n  makes a character matrix with one row per text, padded with spaces",
        |_, a, _| {
            if a.is_empty() {
                return Ok(vec![Value::Char(String::new())]);
            }
            // every argument gives rows: text one row each, cells and string arrays one per element
            let mut rows: Vec<String> = Vec::new();
            for v in &a {
                match v {
                    Value::Str(s) | Value::Char(s) => rows.push(s.clone()),
                    Value::CharMat(m) => rows.extend(crate::value::char_rows(m)),
                    Value::Strs(x) => rows.extend(x.data.iter().cloned()),
                    Value::Cell(c) => {
                        for x in &c.data {
                            match x {
                                Value::CharMat(m) => rows.extend(crate::value::char_rows(m)),
                                x => rows.push(x.text().map(str::to_string).ok_or_else(|| Error::msg(format!("char of a cell needs text in every cell, got a {}", x.type_name())))?),
                            }
                        }
                    }
                    // numbers are character codes, keeping their shape: char([72 105; 72 111])
                    other if a.len() == 1 => return Ok(vec![crate::value::char_value(&other.to_matrix()?)]),
                    other => rows.push(crate::value::codes_text(&other.to_matrix()?.data)),
                }
            }
            Ok(vec![crate::value::char_padded(&rows)])
        },
    );
    it.register(
        "cellstr",
        "cellstr(x) — a cell array of character rows: one per row of a character matrix (trailing blanks removed), or one per string",
        |_, a, _| {
            let v = arg(&a, 0)?;
            let cell = |rows: usize, cols: usize, items: Vec<String>| {
                Value::Cell(Rc::new(crate::containers::CellArray::new(rows, cols, items.into_iter().map(Value::Char).collect())))
            };
            Ok(vec![match v {
                Value::Char(s) => cell(1, 1, vec![s.trim_end().to_string()]),
                Value::CharMat(m) => {
                    let rows: Vec<String> = crate::value::char_rows(m).into_iter().map(|r| r.trim_end().to_string()).collect();
                    cell(rows.len(), 1, rows)
                }
                Value::Str(s) => cell(1, 1, vec![s.clone()]),
                Value::Strs(x) => cell(x.rows, x.cols, x.data.clone()),
                Value::Cell(c) if c.data.iter().all(|x| matches!(x, Value::Char(_) | Value::Str(_))) => {
                    cell(c.rows, c.cols, c.data.iter().map(|x| x.text().unwrap_or_default().to_string()).collect())
                }
                v => return Err(Error::msg(format!("cellstr needs text, got a {}", v.type_name())).hint("e.g. cellstr(['ab'; 'cd']) or cellstr([\"a\" \"b\"])")),
            }])
        },
    );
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
            let out = acc.unwrap_or_else(|| Value::Str(String::new()));
            // with a cell array among the inputs, a cell array of char comes back, as in MATLAB
            if a.iter().any(|v| matches!(v, Value::Cell(_))) {
                let (r, c, d) = to_strings(&out)?;
                let mut cell = crate::containers::CellArray::row(d.into_iter().map(Value::Char).collect());
                (cell.rows, cell.cols) = (r, c);
                return Ok(vec![crate::containers::cell_val(cell)]);
            }
            Ok(vec![out])
        },
    );
    it.register("upper", "upper(s) — uppercase (strings and string arrays)", |_, a, _| map_strings(&a, str::to_uppercase));
    it.register("lower", "lower(s) — lowercase (strings and string arrays)", |_, a, _| map_strings(&a, str::to_lowercase));
    it.register("strtrim", "strtrim(s) — remove leading and trailing white space", |_, a, _| map_strings(&a, |s| s.trim().to_string()));
    it.register("strlength", "strlength(s) — number of characters of each string", |_, a, _| {
        let (r, c, d) = to_strings(arg(&a, 0)?)?;
        Ok(vec![Value::Num(Matrix::new(r, c, d.iter().map(|s| if is_missing(s) { f64::NAN } else { s.chars().count() as f64 }).collect()))])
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
    crate::arity::at_most("join of strings", 2, a.len())?;
    let (_, _, d) = to_strings(arg(a, 0)?)?;
    let sep = match a.get(1) {
        Some(_) => text(a, 1, "the delimiter")?,
        None => " ".into(),
    };
    Ok(vec![Value::Str(d.join(&sep))])
}
