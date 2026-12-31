//! Set operations: `unique`, `ismember`, `union`, `intersect`, `setdiff`, `setxor`.
//!
//! They work on numbers, character rows (one element per character), strings, string
//! arrays and cell arrays of text (one element per string), on matrix rows with "rows",
//! and on table rows. As in MATLAB, NaN is never equal to anything, so each NaN is unique.

use super::opts_and_rest;
use crate::containers::CellArray;
use crate::data::{Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::cmp::Ordering;
use std::rc::Rc;

/// One element of a set item: a number or a string.
#[derive(Clone, Debug)]
enum K {
    N(f64),
    S(String),
}

fn cmp_k(a: &K, b: &K) -> Ordering {
    match (a, b) {
        // NaN sorts last, after +Inf
        (K::N(x), K::N(y)) => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        },
        (K::S(x), K::S(y)) => x.cmp(y),
        (K::N(_), K::S(_)) => Ordering::Less,
        (K::S(_), K::N(_)) => Ordering::Greater,
    }
}
fn eq_k(a: &K, b: &K) -> bool {
    match (a, b) {
        (K::N(x), K::N(y)) => x == y,
        // a missing string, like NaN, equals nothing (so unique keeps each one)
        (K::S(x), K::S(y)) => x == y && !crate::strings::is_missing(x),
        _ => false,
    }
}
fn cmp_item(a: &[K], b: &[K]) -> Ordering {
    a.iter().zip(b).map(|(x, y)| cmp_k(x, y)).find(|o| *o != Ordering::Equal).unwrap_or(a.len().cmp(&b.len()))
}
fn eq_item(a: &[K], b: &[K]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| eq_k(x, y))
}

/// What kind of value a set argument is, which decides the kind of the result.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Num,
    Bool,
    /// characters, one element each
    Chars,
    Strs,
    Cell,
    Table,
}

/// A set argument split into items (elements, or rows).
struct Input {
    kind: Kind,
    rows: usize,
    cols: usize,
    items: Vec<Vec<K>>,
    table: Option<Rc<Table>>,
    /// the source value (for building results of numeric rows)
    width: usize,
}

impl Input {
    fn is_row(&self) -> bool {
        self.rows == 1 || (self.rows == 0 && self.cols == 0)
    }
}

/// The text of a set element in a cell array.
fn cell_texts(c: &CellArray) -> Result<Vec<String>> {
    c.data
        .iter()
        .map(|v| match v {
            Value::Str(s) | Value::Char(s) => Ok(s.clone()),
            Value::Num(m) if m.is_empty() => Ok(String::new()),
            other => Err(Error::msg(format!("a cell array in a set operation must hold only text, found a {}", other.type_name()))
                .hint("use a cell array of character rows such as {'a', 'b'}, or a string array")),
        })
        .collect()
}

fn table_items(t: &Table) -> Result<Vec<Vec<K>>> {
    let mut items = vec![Vec::new(); t.nrows()];
    for c in &t.cols {
        for (r, item) in items.iter_mut().enumerate() {
            match c {
                Column::Num(v) | Column::Time(_, v) => item.push(K::N(v[r])),
                Column::Str(v) => item.push(K::S(v[r].clone())),
                Column::Complex(re, im) => {
                    item.push(K::N(re[r]));
                    item.push(K::N(im[r]));
                }
            }
        }
    }
    Ok(items)
}

/// Split a value into set items. `text` says a character row is one string (another
/// argument is a string or cell array); `rows` takes matrix rows as items.
fn input(v: &Value, text: bool, rows: bool) -> Result<Input> {
    let elems = |kind, r, c, items: Vec<Vec<K>>| Ok(Input { kind, rows: r, cols: c, items, table: None, width: 1 });
    match v {
        Value::Table(t) => Ok(Input { kind: Kind::Table, rows: t.nrows(), cols: t.ncols(), items: table_items(t)?, table: Some(t.clone()), width: t.ncols() }),
        Value::Char(s) if !text => {
            let items: Vec<Vec<K>> = s.chars().map(|c| vec![K::N(c as u32 as f64)]).collect();
            let n = items.len();
            elems(Kind::Chars, (n > 0) as usize, n, items)
        }
        Value::Str(s) | Value::Char(s) => elems(Kind::Strs, 1, 1, vec![vec![K::S(s.clone())]]),
        Value::Strs(a) if rows => {
            let items = (0..a.rows).map(|r| (0..a.cols).map(|c| K::S(a.get(r, c).to_string())).collect()).collect();
            Ok(Input { kind: Kind::Strs, rows: a.rows, cols: a.cols, items, table: None, width: a.cols })
        }
        Value::Strs(a) => elems(Kind::Strs, a.rows, a.cols, a.data.iter().map(|s| vec![K::S(s.clone())]).collect()),
        Value::Cell(c) => elems(Kind::Cell, c.rows, c.cols, cell_texts(c)?.into_iter().map(|s| vec![K::S(s)]).collect()),
        Value::Num(_) | Value::Bool(_) => {
            let m = v.to_matrix()?;
            let kind = if matches!(v, Value::Bool(_)) { Kind::Bool } else { Kind::Num };
            if rows {
                let items = (0..m.rows).map(|r| (0..m.cols).map(|c| K::N(m.get(r, c))).collect()).collect();
                Ok(Input { kind, rows: m.rows, cols: m.cols, items, table: None, width: m.cols })
            } else {
                elems(kind, m.rows, m.cols, m.data.iter().map(|&x| vec![K::N(x)]).collect())
            }
        }
        other => Err(Error::msg(format!("set operations work on numbers, text and tables, not a {}", other.type_name()))),
    }
}

/// Options of a set call.
#[derive(Default)]
struct Opts {
    stable: bool,
    rows: bool,
    last: bool,
}

fn parse_opts(name: &str, opts: &[String]) -> Result<Opts> {
    let mut o = Opts::default();
    for s in opts {
        match s.to_lowercase().as_str() {
            "stable" => o.stable = true,
            "sorted" => o.stable = false,
            "rows" => o.rows = true,
            "first" => o.last = false,
            "last" => o.last = true,
            "legacy" => {}
            other => {
                return Err(Error::msg(format!("unknown option \"{other}\"")).hint(format!("{name} takes \"stable\", \"sorted\", \"rows\", \"first\" or \"last\"")))
            }
        }
    }
    Ok(o)
}

/// Read the set arguments: `n` values, then options. Text arguments make character rows
/// whole strings when any argument is a string or a cell array.
fn read(name: &str, a: &[Value], n: usize) -> Result<(Vec<Input>, Opts)> {
    let (vals, opts) = opts_and_rest(a, n);
    if vals.len() < n {
        return Err(Error::msg(format!("{name} needs {n} set argument{}", if n > 1 { "s" } else { "" })));
    }
    let o = parse_opts(name, &opts)?;
    let text = vals.iter().any(|v| matches!(v, Value::Str(_) | Value::Strs(_) | Value::Cell(_)));
    let ins = vals.iter().map(|v| input(v, text, o.rows)).collect::<Result<Vec<_>>>()?;
    if ins.len() == 2 {
        let tables = ins.iter().filter(|i| i.kind == Kind::Table).count();
        if tables == 1 {
            return Err(Error::msg("both arguments must be tables"));
        }
        if let (Some(t1), Some(t2)) = (&ins[0].table, &ins[1].table) {
            if t1.names != t2.names {
                return Err(Error::msg("the tables must have the same variables in the same order"));
            }
            if t1.cols.iter().zip(&t2.cols).any(|(x, y)| std::mem::discriminant(x) != std::mem::discriminant(y)) {
                return Err(Error::msg("the tables' variables must have the same types"));
            }
        }
        let num = |k: Kind| matches!(k, Kind::Num | Kind::Bool | Kind::Chars);
        let mixed = |p: &Input, q: &Input| num(p.kind) && !num(q.kind) && !p.items.is_empty();
        if tables == 0 && (mixed(&ins[0], &ins[1]) || mixed(&ins[1], &ins[0])) {
            return Err(Error::msg("cannot mix numbers and text in a set operation").hint("convert with string(x) or str2double(s)"));
        }
        if o.rows && ins[0].width != ins[1].width && !ins[0].items.is_empty() && !ins[1].items.is_empty() {
            return Err(Error::msg(format!("with \"rows\" both arguments need the same number of columns ({} and {})", ins[0].width, ins[1].width)));
        }
    }
    Ok((ins, o))
}

/// The kind of a result made from items of these inputs.
fn out_kind(ins: &[&Input]) -> Kind {
    let kinds: Vec<Kind> = ins.iter().map(|i| i.kind).collect();
    if kinds.contains(&Kind::Table) {
        Kind::Table
    } else if kinds.contains(&Kind::Strs) {
        Kind::Strs
    } else if kinds.contains(&Kind::Cell) {
        Kind::Cell
    } else if kinds.iter().all(|k| *k == Kind::Chars) {
        Kind::Chars
    } else if kinds.iter().all(|k| *k == Kind::Bool) {
        Kind::Bool
    } else {
        Kind::Num
    }
}

/// Build a result from `(input, item)` pairs, as a row or a column.
fn build(ins: &[&Input], picks: &[(usize, usize)], as_row: bool, rows: bool) -> Result<Value> {
    let kind = out_kind(ins);
    let n = picks.len();
    let item = |&(s, i): &(usize, usize)| &ins[s].items[i];
    let (r, c) = if as_row { (1, n) } else { (n, 1) };
    Ok(match kind {
        Kind::Table => {
            let first = ins.iter().find_map(|i| i.table.clone()).expect("a table");
            let mut cols = Vec::with_capacity(first.ncols());
            for (j, col) in first.cols.iter().enumerate() {
                let get = |&(s, i): &(usize, usize)| (ins[s].table.as_ref().expect("a table"), i);
                cols.push(match col {
                    Column::Num(_) => Column::Num(picks.iter().map(|p| { let (t, i) = get(p); match &t.cols[j] { Column::Num(v) => v[i], _ => f64::NAN } }).collect()),
                    Column::Str(_) => Column::Str(picks.iter().map(|p| { let (t, i) = get(p); match &t.cols[j] { Column::Str(v) => v[i].clone(), _ => String::new() } }).collect()),
                    Column::Time(k, _) => Column::Time(*k, picks.iter().map(|p| { let (t, i) = get(p); match &t.cols[j] { Column::Time(_, v) => v[i], _ => f64::NAN } }).collect()),
                    Column::Complex(..) => {
                        let part = |re: bool| picks.iter().map(|p| { let (t, i) = get(p); match &t.cols[j] { Column::Complex(a, b) => if re { a[i] } else { b[i] }, _ => f64::NAN } }).collect();
                        Column::Complex(part(true), part(false))
                    }
                });
            }
            let mut t = Table::new(first.names.clone(), cols)?;
            // units, descriptions and zones stay when every table has the same ones
            let tables: Vec<&Rc<Table>> = ins.iter().filter_map(|i| i.table.as_ref()).collect();
            if tables.iter().all(|x| x.units == first.units && x.zones == first.zones) {
                t.units = first.units.clone();
                t.zones = first.zones.clone();
                t.row_times = first.row_times && tables.iter().all(|x| x.row_times);
                t.descriptions = first.descriptions.clone();
                t.description = first.description.clone();
            }
            Value::Table(Rc::new(t))
        }
        _ if rows => {
            let width = ins.iter().map(|i| i.width).max().unwrap_or(0);
            if kind == Kind::Strs {
                let mut data = vec![String::new(); n * width];
                for (k, p) in picks.iter().enumerate() {
                    for (j, x) in item(p).iter().enumerate() {
                        if let K::S(s) = x {
                            data[j * n + k] = s.clone();
                        }
                    }
                }
                return Ok(crate::strings::value(n, width, data));
            }
            let mut m = Matrix::zeros(n, width);
            for (k, p) in picks.iter().enumerate() {
                for (j, x) in item(p).iter().enumerate() {
                    if let K::N(v) = x {
                        m.set(k, j, *v);
                    }
                }
            }
            if kind == Kind::Bool { Value::Bool(m) } else { Value::Num(m) }
        }
        Kind::Num | Kind::Bool => {
            let d = picks.iter().map(|p| if let K::N(v) = item(p)[0] { v } else { f64::NAN }).collect();
            let m = Matrix::new(r, c, d);
            if kind == Kind::Bool { Value::Bool(m) } else { Value::Num(m) }
        }
        Kind::Chars => Value::Char(picks.iter().map(|p| if let K::N(v) = item(p)[0] { char::from_u32(v as u32).unwrap_or('?') } else { '?' }).collect()),
        Kind::Strs | Kind::Cell => {
            let d: Vec<String> = picks.iter().map(|p| if let K::S(s) = &item(p)[0] { s.clone() } else { String::new() }).collect();
            if kind == Kind::Strs {
                if n == 0 {
                    return Ok(Value::Strs(Rc::new(crate::strings::StrArray { rows: r, cols: c, data: vec![] })));
                }
                crate::strings::value(r, c, d)
            } else {
                Value::Cell(Rc::new(CellArray::new(r, c, d.into_iter().map(Value::Char).collect())))
            }
        }
    })
}

/// 1-based indices as a column.
fn idx_col(v: &[usize]) -> Value {
    Value::Num(Matrix::col_vec(v.iter().map(|&i| (i + 1) as f64).collect()))
}

/// Group the items: `groups[g]` lists the item indices of group g (equal items), groups
/// in sorted order of their item.
fn groups(items: &[&[K]]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| cmp_item(items[a], items[b]).then(a.cmp(&b)));
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in order {
        match out.last_mut() {
            Some(g) if eq_item(items[g[0]], items[i]) => g.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// Order groups for output: sorted, or by first appearance.
fn order_groups(mut g: Vec<Vec<usize>>, stable: bool) -> Vec<Vec<usize>> {
    if stable {
        g.sort_by_key(|g| g[0]);
    }
    g
}

/// Position of the first item equal to `x` among `s` (sorted by item, then index).
struct Lookup<'a> {
    sorted: Vec<usize>,
    items: &'a [Vec<K>],
}
impl<'a> Lookup<'a> {
    fn new(items: &'a [Vec<K>]) -> Self {
        let mut sorted: Vec<usize> = (0..items.len()).collect();
        sorted.sort_by(|&a, &b| cmp_item(&items[a], &items[b]).then(a.cmp(&b)));
        Lookup { sorted, items }
    }
    fn find(&self, x: &[K]) -> Option<usize> {
        let p = self.sorted.partition_point(|&i| cmp_item(&self.items[i], x) == Ordering::Less);
        self.sorted.get(p).copied().filter(|&i| eq_item(&self.items[i], x))
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "unique",
        "unique(A) — the distinct elements of A, sorted; [C, ia, ic] = unique(A) also gives C = A(ia) and A = C(ic).\n  Options: \"stable\" (keep the order of first appearance), \"rows\" (distinct rows), \"last\" (ia picks last occurrences).\n  Works on numbers, text (strings, string arrays, cell arrays of text) and table rows; each NaN is distinct",
        |_, a, _| {
            let (ins, o) = read("unique", &a, 1)?;
            let x = &ins[0];
            let refs: Vec<&[K]> = x.items.iter().map(|v| v.as_slice()).collect();
            let g = order_groups(groups(&refs), o.stable);
            let ia: Vec<usize> = g.iter().map(|g| if o.last { *g.last().expect("group") } else { g[0] }).collect();
            let mut ic = vec![0usize; x.items.len()];
            for (k, grp) in g.iter().enumerate() {
                for &i in grp {
                    ic[i] = k;
                }
            }
            let picks: Vec<(usize, usize)> = ia.iter().map(|&i| (0, i)).collect();
            let as_row = !o.rows && x.kind != Kind::Table && x.rows == 1;
            let mut c = build(&[x], &picks, as_row, o.rows)?;
            if x.items.is_empty() && !o.rows && x.kind != Kind::Table {
                // MATLAB keeps the empty shape of the input
                c = match c {
                    Value::Num(_) => Value::Num(Matrix::zeros(x.rows, x.cols)),
                    Value::Bool(_) => Value::Bool(Matrix::zeros(x.rows, x.cols)),
                    other => other,
                };
            }
            Ok(vec![c, idx_col(&ia), idx_col(&ic)])
        },
    );
    it.register(
        "ismember",
        "ismember(A, S) — true where an element of A is in S; [tf, loc] = ismember(A, S) also gives the (lowest) index in S, 0 if absent.\n  ismember(A, S, \"rows\") compares rows; works on numbers, text and table rows",
        |_, a, _| {
            let (ins, o) = read("ismember", &a, 2)?;
            let (x, s) = (&ins[0], &ins[1]);
            let look = Lookup::new(&s.items);
            let found: Vec<Option<usize>> = x.items.iter().map(|i| look.find(i)).collect();
            let tf: Vec<f64> = found.iter().map(|f| f.is_some() as u8 as f64).collect();
            let loc: Vec<f64> = found.iter().map(|f| f.map_or(0.0, |i| (i + 1) as f64)).collect();
            let (r, c) = match x.kind {
                _ if o.rows => (tf.len(), 1),
                Kind::Table => (tf.len(), 1),
                Kind::Chars if tf.is_empty() => (0, 0),
                Kind::Chars => (1, tf.len()),
                _ => (x.rows, x.cols),
            };
            Ok(vec![Value::Bool(Matrix::new(r, c, tf)), Value::Num(Matrix::new(r, c, loc))])
        },
    );
    it.register(
        "union",
        "union(A, B) — the elements in A or B, sorted without repeats; [C, ia, ib] = union(A, B): C = [A(ia); B(ib)] in sorted order.\n  Options \"stable\" and \"rows\"; works on numbers, text and table rows",
        |_, a, _| {
            let (ins, o) = read("union", &a, 2)?;
            let (x, y) = (&ins[0], &ins[1]);
            let all: Vec<(usize, usize)> = (0..x.items.len()).map(|i| (0, i)).chain((0..y.items.len()).map(|i| (1, i))).collect();
            let refs: Vec<&[K]> = all.iter().map(|&(s, i)| ins[s].items[i].as_slice()).collect();
            let g = order_groups(groups(&refs), o.stable);
            let picks: Vec<(usize, usize)> = g.iter().map(|g| all[g[0]]).collect();
            let ia: Vec<usize> = picks.iter().filter(|p| p.0 == 0).map(|p| p.1).collect();
            let ib: Vec<usize> = picks.iter().filter(|p| p.0 == 1).map(|p| p.1).collect();
            let as_row = !o.rows && x.is_row() && y.is_row();
            Ok(vec![build(&[x, y], &picks, as_row, o.rows)?, idx_col(&ia), idx_col(&ib)])
        },
    );
    it.register(
        "intersect",
        "intersect(A, B) — the elements in both A and B, sorted without repeats; [C, ia, ib] = intersect(A, B): C = A(ia) = B(ib).\n  Options \"stable\" and \"rows\"; works on numbers, text and table rows",
        |_, a, _| {
            let (ins, o) = read("intersect", &a, 2)?;
            let (x, y) = (&ins[0], &ins[1]);
            let look = Lookup::new(&y.items);
            let refs: Vec<&[K]> = x.items.iter().map(|v| v.as_slice()).collect();
            let g = order_groups(groups(&refs), o.stable);
            let mut ia = Vec::new();
            let mut ib = Vec::new();
            for grp in &g {
                if let Some(j) = look.find(&x.items[grp[0]]) {
                    ia.push(grp[0]);
                    ib.push(j);
                }
            }
            let picks: Vec<(usize, usize)> = ia.iter().map(|&i| (0, i)).collect();
            let as_row = !o.rows && x.is_row() && y.is_row();
            Ok(vec![build(&[x, y], &picks, as_row, o.rows)?, idx_col(&ia), idx_col(&ib)])
        },
    );
    it.register(
        "setdiff",
        "setdiff(A, B) — the elements of A that are not in B, sorted without repeats; [C, ia] = setdiff(A, B): C = A(ia).\n  Options \"stable\" and \"rows\"; works on numbers, text and table rows",
        |_, a, _| {
            let (ins, o) = read("setdiff", &a, 2)?;
            let (x, y) = (&ins[0], &ins[1]);
            let look = Lookup::new(&y.items);
            let refs: Vec<&[K]> = x.items.iter().map(|v| v.as_slice()).collect();
            let g = order_groups(groups(&refs), o.stable);
            let ia: Vec<usize> = g.iter().filter(|grp| look.find(&x.items[grp[0]]).is_none()).map(|grp| grp[0]).collect();
            let picks: Vec<(usize, usize)> = ia.iter().map(|&i| (0, i)).collect();
            let as_row = !o.rows && x.is_row();
            Ok(vec![build(&[x, y], &picks, as_row, o.rows)?, idx_col(&ia)])
        },
    );
    it.register(
        "setxor",
        "setxor(A, B) — the elements in exactly one of A and B, sorted without repeats; [C, ia, ib] = setxor(A, B).\n  Options \"stable\" and \"rows\"; works on numbers, text and table rows",
        |_, a, _| {
            let (ins, o) = read("setxor", &a, 2)?;
            let (x, y) = (&ins[0], &ins[1]);
            let (lx, ly) = (Lookup::new(&x.items), Lookup::new(&y.items));
            let all: Vec<(usize, usize)> = (0..x.items.len()).map(|i| (0, i)).chain((0..y.items.len()).map(|i| (1, i))).collect();
            let refs: Vec<&[K]> = all.iter().map(|&(s, i)| ins[s].items[i].as_slice()).collect();
            let g = order_groups(groups(&refs), o.stable);
            let picks: Vec<(usize, usize)> = g
                .iter()
                .map(|g| all[g[0]])
                .filter(|&(s, i)| if s == 0 { ly.find(&x.items[i]).is_none() } else { lx.find(&y.items[i]).is_none() })
                .collect();
            let ia: Vec<usize> = picks.iter().filter(|p| p.0 == 0).map(|p| p.1).collect();
            let ib: Vec<usize> = picks.iter().filter(|p| p.0 == 1).map(|p| p.1).collect();
            let as_row = !o.rows && x.is_row() && y.is_row();
            Ok(vec![build(&[x, y], &picks, as_row, o.rows)?, idx_col(&ia), idx_col(&ib)])
        },
    );
}
