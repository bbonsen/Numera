//! Reshaping tables: `renamevars`, `addvars`, `movevars`, `stack` and `unstack`, and
//! `T.Properties` (`VariableNames`, `VariableUnits`, `VariableDescriptions`, `Description`).
//! Units and descriptions go with their columns: renamed, moved or stacked (stacked columns
//! are converted to the first one's unit, as `[A; B]` does), and `unstack` gives every new
//! column the unit of the data column.

use super::{combine, Column, Table};
use crate::containers::StructArray;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;
use std::rc::Rc;

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    match name {
        "renamevars" => Some(Some(3)),
        "movevars" => Some(Some(4)),
        "addvars" | "stack" | "unstack" => Some(None),
        _ => super::timetable::max_args(name),
    }
}

fn table_arg(a: &[Value], f: &str) -> Result<Table> {
    match a.first() {
        Some(Value::Table(t)) => Ok((**t).clone()),
        Some(v) => Err(Error::msg(format!("{f} needs a table, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("{f} needs a table"))),
    }
}

fn out(t: Table) -> Result<Vec<Value>> {
    Ok(vec![Value::Table(Rc::new(t))])
}

/// Texts from a string, a string array or a cell array of text.
pub(super) fn texts(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(vec![s.clone()]),
        Value::Strs(a) => Some(a.data.clone()),
        Value::Cell(c) => c.data.iter().map(|x| x.as_str().ok().map(str::to_string)).collect(),
        Value::Num(m) if m.is_empty() => Some(vec![]),
        _ => None,
    }
}

/// Column names: one name, `"a, b"`, a string array or a cell array of text.
fn names_of(v: &Value) -> Result<Vec<String>> {
    let list = texts(v).ok_or_else(|| Error::msg(format!("column names must be text, got a {}", v.type_name())).hint("e.g. \"a, b\" or [\"a\" \"b\"]"))?;
    Ok(match (v, list.as_slice()) {
        (Value::Str(_) | Value::Char(_), [one]) => one.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect(),
        _ => list,
    })
}

/// Column indices from names or 1-based numbers.
fn columns(t: &Table, v: &Value) -> Result<Vec<usize>> {
    if let Value::Num(m) = v {
        if !m.is_empty() {
            return m
                .data
                .iter()
                .map(|&k| {
                    // a timetable's variables are counted after its row times
                    if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= t.width() {
                        Ok(k as usize - 1 + t.first_var())
                    } else {
                        Err(Error::msg(format!("column {k} is not in a {} with {} variables", t.kind(), t.width())))
                    }
                })
                .collect();
        }
    }
    names_of(v)?.iter().map(|n| t.col_index(n)).collect()
}

/// Name-value options after `from`, with names out of `known` (any case).
fn options<'a>(a: &'a [Value], from: usize, f: &str, known: &[&'static str]) -> Result<Vec<(&'static str, &'a Value)>> {
    let mut out = Vec::new();
    let mut i = from;
    while i < a.len() {
        let name = a[i].as_str().ok().and_then(|s| known.iter().copied().find(|k| k.eq_ignore_ascii_case(s.trim())));
        let Some(name) = name else {
            return Err(Error::msg(format!("{f}: expected an option name, got {}", describe(&a[i]))).hint(format!("the options are {}", known.join(", "))));
        };
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("{f}: option \"{name}\" needs a value")))?;
        out.push((name, v));
        i += 2;
    }
    Ok(out)
}

fn describe(v: &Value) -> String {
    match v.as_str() {
        Ok(s) => format!("\"{s}\""),
        Err(_) => format!("a {}", v.type_name()),
    }
}

/// Where `Before`/`After` puts columns: an index into the other columns.
fn position(t: &Table, moved: &[usize], opts: &[(&str, &Value)], f: &str) -> Result<usize> {
    let rest: Vec<usize> = (0..t.ncols()).filter(|c| !moved.contains(c)).collect();
    let mut at = rest.len();
    let mut seen = 0;
    for (name, v) in opts {
        let after = match *name {
            "Before" => false,
            "After" => true,
            _ => continue,
        };
        seen += 1;
        let c = match columns(t, v)?.as_slice() {
            [c] => *c,
            _ => return Err(Error::msg(format!("{f}: \"{name}\" takes one column"))),
        };
        let k = rest.iter().position(|&r| r == c).ok_or_else(|| Error::msg(format!("{f}: cannot place columns next to `{}`, which is one of them", t.names[c])))?;
        at = if after { k + 1 } else { k };
    }
    if seen > 1 {
        return Err(Error::msg(format!("{f}: give \"Before\" or \"After\", not both")));
    }
    Ok(at)
}

/// The table with `moved` columns put at `at` among the others.
fn place(t: &Table, moved: &[usize], at: usize) -> Table {
    let mut order: Vec<usize> = (0..t.ncols()).filter(|c| !moved.contains(c)).collect();
    order.splice(at..at, moved.iter().copied());
    t.select_cols(&order)
}

/// `renamevars(T, old, new)`.
fn renamevars(a: &[Value]) -> Result<Table> {
    let mut t = table_arg(a, "renamevars")?;
    let (Some(old), Some(new)) = (a.get(1), a.get(2)) else {
        return Err(Error::msg("renamevars needs the old and the new names").hint("renamevars(T, \"v\", \"speed\")"));
    };
    let old = columns(&t, old)?;
    let new = names_of(new)?;
    if old.len() != new.len() {
        return Err(Error::msg(format!("{} columns to rename but {} new names", old.len(), new.len())));
    }
    // all at once, so that a and b can swap names
    let mut names = t.names.clone();
    for (&c, n) in old.iter().zip(&new) {
        names[c] = n.clone();
    }
    set_names(&mut t, names)?;
    Ok(t)
}

/// New names for all columns; units and descriptions follow.
fn set_names(t: &mut Table, names: Vec<String>) -> Result<()> {
    if names.len() != t.ncols() {
        return Err(Error::msg(format!("{} names for {} columns", names.len(), t.ncols())));
    }
    for (i, n) in names.iter().enumerate() {
        if n.trim().is_empty() {
            return Err(Error::msg("a column name cannot be empty"));
        }
        if names[..i].contains(n) {
            return Err(Error::msg(format!("column name `{n}` is used twice")).hint("column names must be unique"));
        }
    }
    fn renamed<V>(m: std::collections::BTreeMap<String, V>, old: &[String], new: &[String]) -> std::collections::BTreeMap<String, V> {
        m.into_iter().filter_map(|(k, v)| old.iter().position(|n| *n == k).map(|i| (new[i].clone(), v))).collect()
    }
    t.units = renamed(std::mem::take(&mut t.units), &t.names, &names);
    t.descriptions = renamed(std::mem::take(&mut t.descriptions), &t.names, &names);
    t.names = names;
    Ok(())
}

/// `addvars(T, v1, …, "NewVariableNames", names, "Before"/"After", col)`.
fn addvars(a: &[Value]) -> Result<Table> {
    const KNOWN: &[&str] = &["NewVariableNames", "Before", "After"];
    let mut t = table_arg(a, "addvars")?;
    let is_opt = |v: &Value| v.as_str().is_ok_and(|s| KNOWN.iter().any(|k| k.eq_ignore_ascii_case(s.trim())));
    let end = (1..a.len()).find(|&i| is_opt(&a[i])).unwrap_or(a.len());
    let values = &a[1..end];
    if values.is_empty() {
        return Err(Error::msg("addvars needs the columns to add").hint("addvars(T, x, \"NewVariableNames\", \"x\")"));
    }
    let opts = options(a, end, "addvars", KNOWN)?;
    let names = match opts.iter().find(|(n, _)| *n == "NewVariableNames") {
        Some((_, v)) => names_of(v)?,
        None => (0..values.len()).map(|k| format!("Var{}", t.ncols() + k + 1)).collect(),
    };
    if names.len() != values.len() {
        return Err(Error::msg(format!("{} columns to add but {} names", values.len(), names.len())));
    }
    let first = t.ncols();
    for (n, v) in names.iter().zip(values) {
        if t.names.contains(n) {
            return Err(Error::msg(format!("the table already has a column `{n}`")).hint("give another name with \"NewVariableNames\""));
        }
        t = super::builtins::with_column(t, n, v.clone())?;
    }
    let added: Vec<usize> = (first..t.ncols()).collect();
    let at = position(&t, &added, &opts, "addvars")?;
    Ok(place(&t, &added, at))
}

/// `movevars(T, vars, "Before"/"After", col)`; without a place, to the end.
fn movevars(a: &[Value]) -> Result<Table> {
    let t = table_arg(a, "movevars")?;
    let moved = columns(&t, a.get(1).ok_or_else(|| Error::msg("movevars needs the columns to move").hint("movevars(T, \"v\", \"Before\", \"t\")"))?)?;
    let opts = options(a, 2, "movevars", &["Before", "After"])?;
    let at = position(&t, &moved, &opts, "movevars")?;
    Ok(place(&t, &moved, at))
}

/// `stack(T, vars)`: one row per row and stacked column, with an indicator column naming the
/// column the value came from. Options `NewDataVariableName`, `IndexVariableName`.
fn stack(a: &[Value]) -> Result<Table> {
    let t = table_arg(a, "stack")?;
    let vars = columns(&t, a.get(1).ok_or_else(|| Error::msg("stack needs the columns to stack").hint("stack(T, [\"a\" \"b\"])"))?)?;
    if vars.is_empty() {
        return Err(Error::msg("stack needs at least one column to stack"));
    }
    let opts = options(a, 2, "stack", &["NewDataVariableName", "IndexVariableName"])?;
    let pick = |key: &str| -> Result<Option<String>> {
        match opts.iter().find(|(n, _)| *n == key) {
            Some((_, v)) => Ok(Some(v.as_str().map_err(|_| Error::msg(format!("stack: \"{key}\" takes a name")))?.to_string())),
            None => Ok(None),
        }
    };
    let data_name = pick("NewDataVariableName")?.unwrap_or_else(|| vars.iter().map(|&c| t.names[c].as_str()).collect::<Vec<_>>().join("_"));
    let index_name = pick("IndexVariableName")?.unwrap_or_else(|| format!("{data_name}_Indicator"));
    // the stacked values: one kind, numbers in the first column's unit
    let first = &t.names[vars[0]];
    let to = t.unit(first).cloned();
    let k = vars.len();
    let n = t.nrows();
    let mut parts: Vec<Column> = Vec::new();
    for &c in &vars {
        let name = &t.names[c];
        let col = match &t.cols[c] {
            Column::Num(v) => {
                combine::agree(name, to.as_ref(), t.unit(name))?;
                match (t.unit(name), &to) {
                    (Some(from), Some(to)) if from != to => Column::Num(combine::convert(v, from, to, name)?),
                    _ => Column::Num(v.clone()),
                }
            }
            other => other.clone(),
        };
        if let Some(p) = parts.first() {
            if std::mem::discriminant(p) != std::mem::discriminant(&col) || matches!((p, &col), (Column::Time(a, _), Column::Time(b, _)) if a != b) {
                return Err(Error::msg(format!("cannot stack `{first}` ({}) with `{name}` ({})", p.type_name(), col.type_name())).hint("stack columns of one kind"));
            }
        }
        parts.push(col);
    }
    // the stacked columns one after another; output row r*k + j is row r of column j
    let mut all = parts[0].clone();
    for p in &parts[1..] {
        all = combine::append(&all, p, &data_name)?;
    }
    let data = all.take(&(0..n).flat_map(|r| (0..k).map(move |j| j * n + r)).collect::<Vec<_>>());
    let index = Column::Str((0..n).flat_map(|_| vars.iter().map(|&c| t.names[c].clone())).collect());
    let keep: Vec<usize> = (0..t.ncols()).filter(|c| !vars.contains(c)).collect();
    let rows: Vec<usize> = (0..n).flat_map(|r| std::iter::repeat_n(r, k)).collect();
    let mut out = t.select_cols(&keep).take_rows(&rows);
    for name in [&index_name, &data_name] {
        if out.names.contains(name) {
            return Err(Error::msg(format!("stack: the table already has a column `{name}`")).hint("name the new columns with \"NewDataVariableName\" and \"IndexVariableName\""));
        }
    }
    out.set_column(&index_name, index)?;
    out.set_column(&data_name, data)?;
    if let Some(u) = to.filter(|_| matches!(parts[0], Column::Num(_))) {
        out.units.insert(data_name.clone(), u);
    }
    // where the first stacked column was
    let at = keep.iter().filter(|&&c| c < vars[0]).count();
    let new = [out.ncols() - 2, out.ncols() - 1];
    Ok(place(&out, &new, at))
}

/// A column name made from an indicator value: letters, digits and `_`, starting with a letter.
fn valid_name(s: &str) -> String {
    let mut n: String = s.trim().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !n.starts_with(|c: char| c.is_alphabetic()) {
        n.insert(0, 'x');
    }
    n
}

/// `unstack(T, datavar, indicatorvar)`: one row per combination of the other columns, one
/// column per indicator value (sorted), holding the data (numbers summed where a cell has
/// several rows; NaN or "" where it has none). The new columns take the data column's unit.
fn unstack(it: &mut Interpreter, a: &[Value]) -> Result<Table> {
    let t = table_arg(a, "unstack")?;
    let one = |i: usize, what: &str| -> Result<usize> {
        match columns(&t, a.get(i).ok_or_else(|| Error::msg(format!("unstack needs the {what} column")).hint("unstack(T, \"value\", \"name\")"))?)?.as_slice() {
            [c] => Ok(*c),
            _ => Err(Error::msg(format!("unstack: give one {what} column"))),
        }
    };
    let (data, ind) = (one(1, "data")?, one(2, "indicator")?);
    let opts = options(a, 3, "unstack", &["AggregationFunction"])?;
    // a function handle (@mean, @(x) max(x) - min(x)) or a function name
    let agg: Option<Rc<crate::value::Function>> = match opts.first() {
        Some((_, Value::Func(f))) => Some(f.clone()),
        Some((_, v)) => match v.as_str() {
            Ok(n) => Some(Rc::new(crate::value::Function::Named(n.trim().trim_start_matches('@').to_string()))),
            Err(_) => return Err(Error::msg(format!("unstack: \"AggregationFunction\" takes a function, got a {}", v.type_name())).hint("e.g. @mean, or @(x) max(x) - min(x)")),
        },
        None => None,
    };
    if data == ind {
        return Err(Error::msg("unstack: the data and indicator columns must differ"));
    }
    let keys: Vec<usize> = (0..t.ncols()).filter(|&c| c != data && c != ind).collect();
    let label = |r: usize| -> String {
        match &t.cols[ind] {
            Column::Str(v) => v[r].clone(),
            Column::Num(v) => crate::value::fmt_num(v[r]),
            _ => unreachable!("checked below"),
        }
    };
    if !matches!(t.cols[ind], Column::Str(_) | Column::Num(_)) {
        return Err(Error::msg(format!("unstack: the indicator column `{}` must hold text or numbers", t.names[ind])));
    }
    let mut values: Vec<String> = (0..t.nrows()).map(label).collect();
    values.sort();
    values.dedup();
    let groups = t.groups(&keys);
    let firsts: Vec<usize> = groups.iter().map(|g| g.1[0]).collect();
    let mut out = t.select_cols(&keys).take_rows(&firsts);
    let dname = &t.names[data];
    for v in &values {
        let name = valid_name(v);
        if out.names.contains(&name) {
            return Err(Error::msg(format!("unstack: the indicator value \"{v}\" names the column `{name}`, which the table already has")));
        }
        let rows = |g: &(Vec<super::Key>, Vec<usize>)| -> Vec<usize> { g.1.iter().copied().filter(|&r| label(r) == *v).collect() };
        if let Some(f) = &agg {
            let (col, unit) = aggregate(it, &t, data, &groups.iter().map(rows).collect::<Vec<_>>(), f, "unstack")?;
            out.set_column(&name, col)?;
            if let Some(u) = unit {
                out.units.insert(name.clone(), u);
            }
            if let Some(d) = t.descriptions.get(dname) {
                out.descriptions.insert(name, d.clone());
            }
            continue;
        }
        let col = match &t.cols[data] {
            Column::Num(x) => Column::Num(groups.iter().map(|g| {
                let r = rows(g);
                if r.is_empty() { f64::NAN } else { r.iter().map(|&i| x[i]).sum() }
            }).collect()),
            c => {
                let mut picked = Vec::new();
                for g in &groups {
                    match rows(g).as_slice() {
                        [] => picked.push(None),
                        [i] => picked.push(Some(*i)),
                        _ => return Err(Error::msg(format!("unstack: several `{dname}` values for \"{v}\" in one row")).hint("only numbers are added up; make the other columns tell the rows apart")),
                    }
                }
                match c {
                    Column::Str(x) => Column::Str(picked.iter().map(|p| p.map(|i| x[i].clone()).unwrap_or_default()).collect()),
                    Column::Time(kind, x) => Column::Time(*kind, picked.iter().map(|p| p.map_or(f64::NAN, |i| x[i])).collect()),
                    Column::Complex(re, im) => Column::Complex(picked.iter().map(|p| p.map_or(f64::NAN, |i| re[i])).collect(), picked.iter().map(|p| p.map_or(0.0, |i| im[i])).collect()),
                    Column::Num(_) => unreachable!("numbers are summed"),
                }
            }
        };
        out.set_column(&name, col)?;
        if let Some(u) = t.unit(dname) {
            out.units.insert(name.clone(), u.clone());
        }
        if let Some(d) = t.descriptions.get(dname) {
            out.descriptions.insert(name, d.clone());
        }
    }
    Ok(out)
}

/// `f` applied to the rows of column `data` in each cell (as `T.data` reads them, so a
/// quantity keeps its unit), one scalar each; an empty cell is missing (NaN, NaT or "").
/// Gives the column and its unit.
pub(super) fn aggregate(it: &mut Interpreter, t: &Table, data: usize, cells: &[Vec<usize>], f: &crate::value::Function, caller: &str) -> Result<(Column, Option<crate::units::Unit>)> {
    let name = &t.names[data];
    let mut results: Vec<Option<Value>> = Vec::new();
    for rows in cells {
        if rows.is_empty() {
            results.push(None);
            continue;
        }
        let part = Value::Table(Rc::new(t.select_cols(&[data]).take_rows(rows)));
        let x = super::builtins::get_column(&part, name)?;
        let mut r = it.call_function(f, vec![x], 1)?;
        let v = if r.is_empty() { return Err(Error::msg(format!("{caller}: the aggregation function returned nothing"))) } else { r.remove(0) };
        results.push(Some(v));
    }
    let not_scalar = |v: &Value| Error::msg(format!("{caller}: the aggregation function must return one value per cell, got a {}", v.type_name())).hint("e.g. @mean, @numel or @(x) x(end)");
    let first = results.iter().flatten().next().cloned();
    Ok(match first {
        // no cell has rows (only when there are no rows at all)
        None => (Column::Num(vec![f64::NAN; cells.len()]), None),
        Some(Value::Quantity(q)) => {
            let unit = q.unit.clone();
            let mut v = Vec::new();
            for r in &results {
                v.push(match r {
                    None => f64::NAN,
                    Some(Value::Quantity(q)) if q.value.data.len() == 1 => q.in_unit(&unit)?.data[0],
                    Some(other) => return Err(not_scalar(other)),
                });
            }
            (Column::Num(v), (!unit.is_none()).then_some(unit))
        }
        Some(Value::Str(_) | Value::Char(_) | Value::Strs(_)) => {
            let mut v = Vec::new();
            for r in &results {
                v.push(match r {
                    None => String::new(),
                    Some(x) => match x.as_str() {
                        Ok(s) => s.to_string(),
                        Err(_) => return Err(not_scalar(x)),
                    },
                });
            }
            (Column::Str(v), None)
        }
        Some(Value::Time(t0)) => {
            let kind = t0.kind;
            let mut v = Vec::new();
            for r in &results {
                v.push(match r {
                    None => f64::NAN,
                    Some(Value::Time(x)) if x.kind == kind && x.secs.data.len() == 1 => x.local().data[0],
                    Some(other) => return Err(not_scalar(other)),
                });
            }
            (Column::Time(kind, v), None)
        }
        Some(_) => {
            let mut v = Vec::new();
            for r in &results {
                v.push(match r {
                    None => f64::NAN,
                    Some(x) => match x.as_scalar() {
                        Ok(n) => n,
                        Err(_) => return Err(not_scalar(x)),
                    },
                });
            }
            (Column::Num(v), None)
        }
    })
}

// ---------------------------------------------------------------- Properties

/// Property names of a table, as `T.Properties` lists them.
pub(super) const PROPERTIES: &[&str] = &["VariableNames", "VariableUnits", "VariableDescriptions", "Description", "RowNames", "DimensionNames", "UserData"];

/// The default `DimensionNames`.
const DIM_NAMES: [&str; 2] = ["Row", "Variables"];

/// `T.Properties`: a struct of the column names, units ("" for none) and descriptions, the
/// table's description, row names (a column of text, or `[]`), the names of the two
/// dimensions and the user data (`[]` when there is none).
pub fn properties(t: &Table) -> Value {
    if t.row_times {
        return super::rowtimes::properties(t);
    }
    let row = |v: Vec<String>| crate::strings::value(1, v.len(), v);
    let units = t.names.iter().map(|n| t.unit(n).map(|u| u.text()).unwrap_or_default()).collect();
    let descriptions = t.names.iter().map(|n| t.descriptions.get(n).cloned().unwrap_or_default()).collect();
    let empty = || Value::Num(crate::Matrix::new(0, 0, vec![]));
    let rows = if t.row_names.is_empty() { empty() } else { crate::strings::value(t.row_names.len(), 1, t.row_names.clone()) };
    let dims = if t.dim_names.len() == 2 { t.dim_names.clone() } else { DIM_NAMES.map(String::from).to_vec() };
    crate::containers::struct_val(StructArray::scalar(vec![
        ("VariableNames".into(), row(t.names.clone())),
        ("VariableUnits".into(), row(units)),
        ("VariableDescriptions".into(), row(descriptions)),
        ("Description".into(), Value::Str(t.description.clone())),
        ("RowNames".into(), rows),
        ("DimensionNames".into(), row(dims)),
        ("UserData".into(), t.user_data.as_deref().cloned().unwrap_or_else(empty)),
    ]))
}

/// One text per column for property `what`.
fn per_column(v: &Value, n: usize, what: &str) -> Result<Vec<String>> {
    let list = texts(v).ok_or_else(|| Error::msg(format!("{what} must be text, got a {}", v.type_name())))?;
    if list.len() != n {
        return Err(Error::msg(format!("{what} needs one text per column ({n}), got {}", list.len())).hint("give \"\" for a column without one"));
    }
    Ok(list)
}

/// The name of the first dimension (`Row` unless `DimensionNames` says otherwise), made
/// unique among the column names: the heading of a column of row names in a file.
pub fn row_dim_name(t: &Table) -> String {
    let mut n = t.dim_names.first().cloned().unwrap_or_else(|| DIM_NAMES[0].to_string());
    while t.names.contains(&n) {
        n.push('_');
    }
    n
}

/// `t` with its row names as a first text column (`WriteRowNames`), and without row names.
pub fn row_names_as_column(t: &Table) -> Table {
    if t.row_names.is_empty() {
        return t.clone();
    }
    let mut out = t.clone();
    out.names.insert(0, row_dim_name(t));
    out.cols.insert(0, Column::Str(t.row_names.clone()));
    out.row_names.clear();
    out
}

/// The first column of `t` as its row names (`ReadRowNames`); its heading names the first
/// dimension. Errors on empty or repeated names.
pub fn first_column_as_row_names(mut t: Table) -> Result<Table> {
    if t.ncols() == 0 {
        return Ok(t);
    }
    let col = t.cols.remove(0);
    let head = t.names.remove(0);
    let names: Vec<String> = (0..col.len()).map(|r| col.cell(r)).collect();
    t.units.remove(&head);
    t.descriptions.remove(&head);
    t.zones.remove(&head);
    let v = crate::strings::value(names.len(), 1, names);
    let mut s = vec![("RowNames".to_string(), v)];
    if head != DIM_NAMES[0] && !head.is_empty() {
        let second = t.dim_names.get(1).cloned().unwrap_or_else(|| DIM_NAMES[1].to_string());
        s.push(("DimensionNames".into(), crate::strings::value(1, 2, vec![head, second])));
    }
    set_properties(t, &crate::containers::struct_val(StructArray::scalar(s)))
}

/// `T.Properties = s` (or `T.Properties.VariableUnits = …`): set what `s` holds.
pub fn set_properties(mut t: Table, v: &Value) -> Result<Table> {
    let Value::Struct(s) = v else {
        return Err(Error::msg(format!("T.Properties must be a struct, got a {}", v.type_name())).hint("set one property: T.Properties.VariableUnits = [\"s\" \"m\"]"));
    };
    if s.numel() != 1 {
        return Err(Error::msg("T.Properties must be one struct"));
    }
    if t.row_times {
        return super::rowtimes::set_properties(t, s);
    }
    if let Some(f) = s.fields.iter().find(|f| !PROPERTIES.contains(&f.as_str())) {
        return Err(Error::msg(format!("a table has no property `{f}`")).hint(format!("the properties are {}", PROPERTIES.join(", "))));
    }
    let get = |f: &str| s.get(0, f);
    let n = t.ncols();
    if let Some(v) = get("VariableNames") {
        set_names(&mut t, per_column(v, n, "VariableNames")?)?;
    }
    if let Some(v) = get("VariableUnits") {
        super::builtins::set_units(&mut t, &per_column(v, n, "VariableUnits")?)?;
    }
    if let Some(v) = get("VariableDescriptions") {
        let d = per_column(v, n, "VariableDescriptions")?;
        t.descriptions = t.names.iter().cloned().zip(d).filter(|(_, d)| !d.is_empty()).collect();
    }
    if let Some(v) = get("RowNames") {
        let names = texts(v).ok_or_else(|| Error::msg(format!("RowNames must be text, got a {}", v.type_name())))?;
        if !names.is_empty() && names.len() != t.nrows() {
            return Err(Error::msg(format!("RowNames needs one name per row ({}), got {}", t.nrows(), names.len())).hint("or [] for none"));
        }
        for (i, n) in names.iter().enumerate() {
            if n.trim().is_empty() {
                return Err(Error::msg("a row name cannot be empty"));
            }
            if names[..i].contains(n) {
                return Err(Error::msg(format!("row name \"{n}\" is used twice")).hint("row names must be unique"));
            }
        }
        t.row_names = names;
    }
    if let Some(v) = get("DimensionNames") {
        let d = texts(v).filter(|d| d.len() == 2).ok_or_else(|| Error::msg("DimensionNames takes two names").hint("e.g. [\"Time\" \"Variables\"]"))?;
        if d[0] == d[1] || d.iter().any(|x| x.trim().is_empty()) {
            return Err(Error::msg("the two DimensionNames must be different and not empty"));
        }
        if let Some(c) = d.iter().find(|x| t.names.contains(x)) {
            return Err(Error::msg(format!("the dimension name `{c}` is also a column name")).hint("dimension names must differ from the column names"));
        }
        t.dim_names = if d == DIM_NAMES { Vec::new() } else { d };
    }
    if let Some(v) = get("UserData") {
        t.user_data = match v {
            Value::Num(m) if m.is_empty() => None,
            v => Some(Box::new(v.clone())),
        };
    }
    if let Some(v) = get("Description") {
        t.description = match v {
            Value::Num(m) if m.is_empty() => String::new(),
            v => v.as_str().map_err(|_| Error::msg("Description must be text"))?.to_string(),
        };
    }
    Ok(t)
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "renamevars",
        "renamevars(T, old, new) — rename columns: renamevars(T, \"v\", \"speed\"), or several with string arrays or \"a, b\".\n  Units and descriptions go with the columns.",
        |_, a, _| out(renamevars(&a)?),
    );
    it.register(
        "addvars",
        "addvars(T, x, y, \"NewVariableNames\", [\"x\" \"y\"]) — add columns (at the end, or \"Before\"/\"After\" a column).\n  A quantity keeps its unit: addvars(T, d * unit(\"m\"), \"NewVariableNames\", \"d\").",
        |_, a, _| out(addvars(&a)?),
    );
    it.register(
        "movevars",
        "movevars(T, vars, \"Before\", col) / movevars(T, vars, \"After\", col) — move columns (to the end without a place)",
        |_, a, _| out(movevars(&a)?),
    );
    it.register(
        "stack",
        "stack(T, [\"a\" \"b\"]) — long form: one row per row and stacked column, with a column naming where each value came from.\n  Options \"NewDataVariableName\" (default a_b) and \"IndexVariableName\" (default a_b_Indicator).\n  The stacked columns must be of one kind; numbers are converted to the first column's unit.",
        |_, a, _| out(stack(&a)?),
    );
    it.register(
        "unstack",
        "unstack(T, \"value\", \"name\") — wide form: one column per value of the indicator column \"name\" (sorted), one row per\n  combination of the other columns. Numbers in one cell are added up; missing cells are NaN or \"\". The new columns take the unit of \"value\".\n  \"AggregationFunction\", @mean (or any function giving one value, such as @numel or @(x) x(end)) combines the rows of one cell instead;\n  it gets the values as T.value reads them, so a quantity's unit carries through.",
        |it, a, _| out(unstack(it, &a)?),
    );
}
