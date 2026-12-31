//! Ordering text: `sort`, `issorted` and `sortrows` on string arrays and cell arrays of
//! text, as MATLAB orders them. Texts compare by character code (so "Z" < "a"), and a
//! missing string goes last in ascending order and first in descending order unless
//! "MissingPlacement" says otherwise. The numeric versions handle everything else.

use crate::error::{Error, Result};
use crate::interp::{BuiltinFn, Interpreter};
use crate::strings::{is_missing, value as strs_value};
use crate::value::Value;
use crate::Matrix;
use std::cmp::Ordering;

pub(crate) fn register(it: &mut Interpreter) {
    wrap(it, "sort", sort);
    wrap(it, "issorted", issorted);
    wrap(it, "sortrows", sortrows);
}

type Handler = fn(&Texts, &[Value], usize) -> Result<Vec<Value>>;

/// Put `f` in front of the builtin `name` for text first arguments.
fn wrap(it: &mut Interpreter, name: &str, f: Handler) {
    let Some(old): Option<BuiltinFn> = it.builtin_fn(name) else { return };
    let help = it.builtin_help(name).unwrap_or("");
    it.register(name, help, move |it, a, nargout| match a.first().and_then(texts) {
        Some(t) => f(&t, &a[1..], nargout),
        None => old(it, a, nargout),
    });
}

/// Text in a string array or a cell array of text.
struct Texts {
    rows: usize,
    cols: usize,
    data: Vec<String>,
    cell: bool,
}

impl Texts {
    /// The same kind of array as the input, with these texts.
    fn back(&self, rows: usize, cols: usize, data: Vec<String>) -> Value {
        if self.cell {
            let cells = data.into_iter().map(Value::Char).collect();
            crate::containers::cell_val(crate::containers::CellArray::new(rows, cols, cells))
        } else {
            strs_value(rows, cols, data)
        }
    }
}

fn texts(v: &Value) -> Option<Texts> {
    match v {
        Value::Str(s) => Some(Texts { rows: 1, cols: 1, data: vec![s.clone()], cell: false }),
        Value::Strs(a) => Some(Texts { rows: a.rows, cols: a.cols, data: a.data.clone(), cell: false }),
        Value::Cell(c) if c.nd.is_empty() && !c.data.is_empty() => {
            let data = c.data.iter().map(|x| match x {
                Value::Char(s) | Value::Str(s) => Some(s.clone()),
                _ => None,
            });
            Some(Texts { rows: c.rows, cols: c.cols, data: data.collect::<Option<Vec<_>>>()?, cell: true })
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Missing {
    Auto,
    First,
    Last,
}

/// The options after the array: a dimension, "ascend"/"descend", "MissingPlacement".
struct Opts {
    descend: bool,
    missing: Missing,
    rest: Vec<Value>,
}

fn opts(a: &[Value], what: &str) -> Result<Opts> {
    let mut o = Opts { descend: false, missing: Missing::Auto, rest: Vec::new() };
    let mut i = 0;
    while i < a.len() {
        match a[i].text().map(str::to_ascii_lowercase).as_deref() {
            Some("ascend") => o.descend = false,
            Some("descend") => o.descend = true,
            Some("missingplacement") => {
                o.missing = match a.get(i + 1).and_then(Value::text).map(str::to_ascii_lowercase).as_deref() {
                    Some("auto") => Missing::Auto,
                    Some("first") => Missing::First,
                    Some("last") => Missing::Last,
                    _ => return Err(Error::msg(format!("{what}: \"MissingPlacement\" is \"auto\", \"first\" or \"last\""))),
                };
                i += 1;
            }
            Some(other) => return Err(Error::msg(format!("{what}: unknown option \"{other}\"")).hint("the options are \"ascend\", \"descend\" and \"MissingPlacement\"")),
            None => o.rest.push(a[i].clone()),
        }
        i += 1;
    }
    Ok(o)
}

/// Compare two texts for an ascending or descending order, with missing strings placed.
fn compare(x: &str, y: &str, descend: bool, missing: Missing) -> Ordering {
    let last = match missing {
        Missing::Auto => !descend,
        Missing::Last => true,
        Missing::First => false,
    };
    match (is_missing(x), is_missing(y)) {
        (true, true) => Ordering::Equal,
        (true, false) => if last { Ordering::Greater } else { Ordering::Less },
        (false, true) => if last { Ordering::Less } else { Ordering::Greater },
        _ if descend => y.cmp(x),
        _ => x.cmp(y),
    }
}

/// The dimension to work along: the one given, else the first that is not 1.
fn work_dim(t: &Texts, dim: Option<&Value>) -> Result<usize> {
    match dim {
        Some(d) => {
            let d = d.as_scalar()?;
            if d != 1.0 && d != 2.0 {
                return Err(Error::msg("the dimension must be 1 or 2 for text"));
            }
            Ok(d as usize)
        }
        None => Ok(if t.rows == 1 { 2 } else { 1 }),
    }
}

/// The element positions of each line along `dim` (each column for 1, each row for 2).
fn lines(t: &Texts, dim: usize) -> Vec<Vec<usize>> {
    if dim == 1 {
        (0..t.cols).map(|c| (0..t.rows).map(|r| c * t.rows + r).collect()).collect()
    } else {
        (0..t.rows).map(|r| (0..t.cols).map(|c| c * t.rows + r).collect()).collect()
    }
}

fn sort(t: &Texts, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let o = opts(a, "sort")?;
    if o.rest.len() > 1 {
        return Err(Error::msg("sort takes (A), (A, dim) and the options \"ascend\", \"descend\", \"MissingPlacement\""));
    }
    let dim = work_dim(t, o.rest.first())?;
    let mut data = t.data.clone();
    let mut idx = vec![0.0; t.data.len()];
    for line in lines(t, dim) {
        let mut order: Vec<usize> = (0..line.len()).collect();
        // a stable sort keeps equal texts in their order, as MATLAB does
        order.sort_by(|&i, &j| compare(&t.data[line[i]], &t.data[line[j]], o.descend, o.missing));
        for (k, &from) in order.iter().enumerate() {
            data[line[k]] = t.data[line[from]].clone();
            idx[line[k]] = (from + 1) as f64;
        }
    }
    let mut out = vec![t.back(t.rows, t.cols, data)];
    if nargout > 1 {
        out.push(Value::Num(Matrix::new(t.rows, t.cols, idx)));
    }
    Ok(out)
}

fn issorted(t: &Texts, a: &[Value], _: usize) -> Result<Vec<Value>> {
    let mut monotonic = false;
    let mut rest = Vec::new();
    for v in a {
        match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("monotonic") => monotonic = true,
            _ => rest.push(v.clone()),
        }
    }
    let o = opts(&rest, "issorted")?;
    if !o.rest.is_empty() {
        return Err(Error::msg("issorted on text takes (A) and the options \"ascend\", \"descend\", \"monotonic\", \"MissingPlacement\""));
    }
    let dim = work_dim(t, None)?;
    let in_order = |descend: bool| {
        lines(t, dim).iter().all(|line| line.windows(2).all(|w| compare(&t.data[w[0]], &t.data[w[1]], descend, o.missing) != Ordering::Greater))
    };
    let ok = if monotonic { in_order(false) || in_order(true) } else { in_order(o.descend) };
    Ok(vec![Value::boolean(ok)])
}

fn sortrows(t: &Texts, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let o = opts(a, "sortrows")?;
    // the columns to sort by, in order; a negative one sorts that column descending
    let by: Vec<(usize, bool)> = match o.rest.as_slice() {
        [] => (0..t.cols).map(|c| (c, o.descend)).collect(),
        [cols] => cols
            .to_matrix()?
            .data
            .iter()
            .map(|&c| {
                let k = c.abs() as usize;
                if c.fract() != 0.0 || k == 0 || k > t.cols {
                    return Err(Error::msg(format!("sortrows: column {c} is not a column of the {}×{} array", t.rows, t.cols)));
                }
                Ok((k - 1, (c < 0.0) != o.descend))
            })
            .collect::<Result<_>>()?,
        _ => return Err(Error::msg("sortrows takes (A), (A, columns) and the options \"ascend\", \"descend\", \"MissingPlacement\"")),
    };
    let at = |r: usize, c: usize| &t.data[c * t.rows + r];
    let mut order: Vec<usize> = (0..t.rows).collect();
    order.sort_by(|&i, &j| by.iter().map(|&(c, desc)| compare(at(i, c), at(j, c), desc, o.missing)).find(|x| *x != Ordering::Equal).unwrap_or(Ordering::Equal));
    let mut data = vec![String::new(); t.data.len()];
    for (k, &from) in order.iter().enumerate() {
        for c in 0..t.cols {
            data[c * t.rows + k] = at(from, c).clone();
        }
    }
    let mut out = vec![t.back(t.rows, t.cols, data)];
    if nargout > 1 {
        out.push(Value::Num(Matrix::col_vec(order.iter().map(|&k| (k + 1) as f64).collect())));
    }
    Ok(out)
}

/// `<`, `<=`, `>` and `>=` between two texts, by character code; false when either is
/// missing.
pub(crate) fn ordered(op: crate::ast::BinOp, x: &str, y: &str) -> bool {
    use crate::ast::BinOp;
    if is_missing(x) || is_missing(y) {
        return false;
    }
    match op {
        BinOp::Lt => x < y,
        BinOp::Le => x <= y,
        BinOp::Gt => x > y,
        BinOp::Ge => x >= y,
        _ => false,
    }
}
