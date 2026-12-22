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
        _ => None,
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
fn texts(v: &Value) -> Option<Vec<String>> {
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
                    if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= t.ncols() {
                        Ok(k as usize - 1)
                    } else {
                        Err(Error::msg(format!("column {k} is not in a table with {} columns", t.ncols())))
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
fn unstack(a: &[Value]) -> Result<Table> {
    let t = table_arg(a, "unstack")?;
    let one = |i: usize, what: &str| -> Result<usize> {
        match columns(&t, a.get(i).ok_or_else(|| Error::msg(format!("unstack needs the {what} column")).hint("unstack(T, \"value\", \"name\")"))?)?.as_slice() {
            [c] => Ok(*c),
            _ => Err(Error::msg(format!("unstack: give one {what} column"))),
        }
    };
    let (data, ind) = (one(1, "data")?, one(2, "indicator")?);
    if a.len() > 3 {
        return Err(Error::msg("unstack takes a table, the data column and the indicator column"));
    }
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

// ---------------------------------------------------------------- Properties

/// Property names of a table, as `T.Properties` lists them.
const PROPERTIES: &[&str] = &["VariableNames", "VariableUnits", "VariableDescriptions", "Description"];

/// `T.Properties`: a struct of the column names, units ("" for none) and descriptions, and
/// the table's description.
pub(crate) fn properties(t: &Table) -> Value {
    let row = |v: Vec<String>| crate::strings::value(1, v.len(), v);
    let units = t.names.iter().map(|n| t.unit(n).map(|u| u.text()).unwrap_or_default()).collect();
    let descriptions = t.names.iter().map(|n| t.descriptions.get(n).cloned().unwrap_or_default()).collect();
    crate::containers::struct_val(StructArray::scalar(vec![
        ("VariableNames".into(), row(t.names.clone())),
        ("VariableUnits".into(), row(units)),
        ("VariableDescriptions".into(), row(descriptions)),
        ("Description".into(), Value::Str(t.description.clone())),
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

/// `T.Properties = s` (or `T.Properties.VariableUnits = …`): set what `s` holds.
pub(crate) fn set_properties(mut t: Table, v: &Value) -> Result<Table> {
    let Value::Struct(s) = v else {
        return Err(Error::msg(format!("T.Properties must be a struct, got a {}", v.type_name())).hint("set one property: T.Properties.VariableUnits = [\"s\" \"m\"]"));
    };
    if s.numel() != 1 {
        return Err(Error::msg("T.Properties must be one struct"));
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
        "unstack(T, \"value\", \"name\") — wide form: one column per value of the indicator column \"name\" (sorted), one row per\n  combination of the other columns. Numbers in one cell are added up; missing cells are NaN or \"\". The new columns take the unit of \"value\".",
        |_, a, _| out(unstack(&a)?),
    );
}
