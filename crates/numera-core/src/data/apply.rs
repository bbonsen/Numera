//! Functions over tables, as in MATLAB: `varfun` (a function of each variable), `rowfun`
//! (a function of each row), `lag` (a timetable's data shifted in time) and `outerjoin`.

use super::builtins::{get_column, with_column};
use super::{combine, Column, Key, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::{Function, Value};
use std::collections::HashMap;
use std::rc::Rc;

fn table_at(a: &[Value], i: usize, f: &str) -> Result<Rc<Table>> {
    match a.get(i) {
        Some(Value::Table(t)) => Ok(t.clone()),
        Some(v) => Err(Error::msg(format!("{f} needs a table, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("{f} needs a table"))),
    }
}

fn func_at(a: &[Value], i: usize, f: &str) -> Result<Rc<Function>> {
    match a.get(i) {
        Some(Value::Func(h)) => Ok(h.clone()),
        _ => Err(Error::msg(format!("{f} needs a function handle")).hint(format!("e.g. {f}(@mean, T)"))),
    }
}

/// Name-value options from `from` on, names out of `known` (any case).
fn options<'a>(a: &'a [Value], from: usize, f: &str, known: &[&'static str]) -> Result<Vec<(&'static str, &'a Value)>> {
    let rest = a.get(from..).unwrap_or_default();
    if rest.len() % 2 != 0 {
        return Err(Error::msg(format!("{f}: options come in name/value pairs")));
    }
    rest.chunks(2)
        .map(|p| {
            let name = p[0].text().ok_or_else(|| Error::msg(format!("{f}: an option name is text, got a {}", p[0].type_name())))?;
            let k = known.iter().find(|k| k.eq_ignore_ascii_case(name)).ok_or_else(|| Error::msg(format!("{f} has no option \"{name}\"")).hint(format!("the options are {}", known.join(", "))))?;
            Ok((*k, &p[1]))
        })
        .collect()
}

fn opt<'a>(o: &[(&'static str, &'a Value)], name: &str) -> Option<&'a Value> {
    o.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// Column indices of the names (or variable numbers) in `v`.
fn columns(t: &Table, v: &Value, what: &str) -> Result<Vec<usize>> {
    if let Value::Num(m) = v {
        return m
            .data
            .iter()
            .map(|&k| {
                if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= t.width() {
                    Ok(k as usize - 1 + t.first_var())
                } else {
                    Err(Error::msg(format!("{what}: {k} is not a variable of the {}", t.kind())))
                }
            })
            .collect();
    }
    let names = super::reshape::texts(v).ok_or_else(|| Error::msg(format!("{what} are names, e.g. [\"a\" \"b\"]")))?;
    names.iter().flat_map(|n| n.split([',', ' ']).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>()).map(|n| t.col_index(&n)).collect()
}

/// A function's name for the columns it makes: `mean` for @mean, `Fun` for an anonymous one.
fn func_name(f: &Function) -> String {
    match f {
        Function::Named(n) => n.rsplit('.').next().unwrap_or(n).to_string(),
        Function::Anon { .. } => "Fun".into(),
    }
}

/// Values one under the other, as a table column named `name` (with its unit and zone).
fn stack(values: Vec<Value>, name: &str) -> Result<Table> {
    let parts = values.into_iter().map(|v| with_column(Table::default(), name, v)).collect::<Result<Vec<_>>>()?;
    combine::vcat(&parts.iter().collect::<Vec<_>>())
}

/// `t` plus the columns of `part` (same rows).
fn add_columns(mut t: Table, part: &Table) -> Result<Table> {
    for (k, n) in part.names.iter().enumerate() {
        if t.names.contains(n) {
            return Err(Error::msg(format!("two output columns would be named `{n}`")).hint("name them with \"OutputVariableNames\""));
        }
        t.set_column(n, part.cols[k].clone())?;
        if let Some(u) = part.units.get(n) {
            t.units.insert(n.clone(), u.clone());
        }
        if let Some(z) = part.zones.get(n) {
            t.zones.insert(n.clone(), z.clone());
        }
    }
    Ok(t)
}

/// The groups of `t` by these columns, and a table of their keys and GroupCount.
fn grouped(t: &Table, by: &[usize]) -> Result<(Vec<Vec<usize>>, Table)> {
    let groups = t.groups(by).into_iter().map(|g| g.1).collect();
    Ok((groups, t.group_summary(by, &[], &[])?))
}

/// `"OutputFormat"`: true for "uniform" (an array), false for "table".
fn uniform(o: &[(&'static str, &Value)], f: &str) -> Result<bool> {
    match opt(o, "OutputFormat").map(|v| v.text().map(str::to_lowercase)) {
        None => Ok(false),
        Some(Some(s)) if s == "table" || s == "timetable" => Ok(false),
        Some(Some(s)) if s == "uniform" => Ok(true),
        _ => Err(Error::msg(format!("{f}: OutputFormat is \"table\" or \"uniform\""))),
    }
}

/// Scalars side by side (OutputFormat "uniform").
fn uniform_row(vals: Vec<Value>, f: &str) -> Result<Value> {
    let mut data = Vec::with_capacity(vals.len());
    for v in &vals {
        let x = match v {
            Value::Quantity(q) if q.value.is_scalar() => q.value.data[0],
            v => v.as_scalar().map_err(|_| Error::msg(format!("{f}: with OutputFormat \"uniform\" the function must give one number, got a {}", v.type_name())).hint("use OutputFormat \"table\" for other results"))?,
        };
        data.push(x);
    }
    Ok(Value::Num(crate::Matrix::new(1, data.len(), data)))
}

/// `varfun(f, T)`: `f` of each variable (as `T.x` gives it); with `"GroupingVariables"`, of
/// each variable within each group.
fn varfun(it: &mut Interpreter, a: &[Value]) -> Result<Value> {
    let f = func_at(a, 0, "varfun")?;
    let t = table_at(a, 1, "varfun")?;
    let o = options(a, 2, "varfun", &["InputVariables", "GroupingVariables", "OutputFormat"])?;
    let by = match opt(&o, "GroupingVariables") {
        Some(v) => columns(&t, v, "GroupingVariables")?,
        None => Vec::new(),
    };
    let vars: Vec<usize> = match opt(&o, "InputVariables") {
        Some(v) => columns(&t, v, "InputVariables")?,
        None => (t.first_var()..t.ncols()).filter(|c| !by.contains(c)).collect(),
    };
    let uniform = uniform(&o, "varfun")?;
    let prefix = func_name(&f);
    let call = |it: &mut Interpreter, x: Value| -> Result<Value> {
        it.call_function(&f, vec![x], 1)?.into_iter().next().ok_or_else(|| Error::msg("varfun: the function gave no value"))
    };
    if by.is_empty() {
        let whole = Value::Table(t.clone());
        let mut results = Vec::new();
        for &c in &vars {
            results.push(call(it, get_column(&whole, &t.names[c])?)?);
        }
        if uniform {
            return uniform_row(results, "varfun");
        }
        let mut out = Table::default();
        for (&c, r) in vars.iter().zip(results) {
            out = with_column(out, &format!("{prefix}_{}", t.names[c]), r).map_err(|e| Error { message: format!("varfun, {}: {}", t.names[c], e.message), ..e })?;
        }
        // a timetable stays one when every result has a value per row
        if t.row_times && out.nrows() == t.nrows() {
            out = add_columns(t.select_cols(&[0]), &out)?;
            out.row_times = true;
        }
        return Ok(Value::Table(Rc::new(out)));
    }
    let (groups, mut out) = grouped(&t, &by)?;
    let mut columns_out = Vec::new();
    for &c in &vars {
        let mut per_group = Vec::new();
        for rows in &groups {
            let part = Value::Table(Rc::new(t.take_rows(rows)));
            per_group.push(call(it, get_column(&part, &t.names[c])?)?);
        }
        columns_out.push(per_group);
    }
    if uniform {
        // one row per group, one column per variable
        let rows = columns_out.into_iter().map(|g| uniform_row(g, "varfun")).collect::<Result<Vec<_>>>()?;
        let n = groups.len();
        let k = rows.len();
        let mut data = vec![0.0; n * k];
        for (j, r) in rows.iter().enumerate() {
            let m = r.to_matrix()?;
            data[j * n..(j + 1) * n].copy_from_slice(&m.data);
        }
        return Ok(Value::Num(crate::Matrix::new(n, k, data)));
    }
    for (&c, vals) in vars.iter().zip(columns_out) {
        let name = format!("{prefix}_{}", t.names[c]);
        let col = stack(vals, &name).map_err(|e| Error { message: format!("varfun, {}: {} (give one value per group)", t.names[c], e.message), ..e })?;
        if col.nrows() != groups.len() {
            return Err(Error::msg(format!("varfun, {}: the function must give one value per group", t.names[c])));
        }
        out = add_columns(out, &col)?;
    }
    Ok(Value::Table(Rc::new(out)))
}

/// One row's value of a column: a scalar (a quantity, a string, a datetime).
fn cell_value(t: &Table, r: usize, name: &str) -> Result<Value> {
    let one = Value::Table(Rc::new(t.take_rows(&[r])));
    Ok(match get_column(&one, name)? {
        Value::Strs(s) if s.data.len() == 1 => Value::Str(s.data[0].clone()),
        v => v,
    })
}

/// `rowfun(f, T)`: `f` of each row, with the row's variables as its arguments; with
/// `"GroupingVariables"`, of each group's columns.
fn rowfun(it: &mut Interpreter, a: &[Value]) -> Result<Value> {
    let f = func_at(a, 0, "rowfun")?;
    let t = table_at(a, 1, "rowfun")?;
    let o = options(a, 2, "rowfun", &["InputVariables", "GroupingVariables", "OutputVariableNames", "NumOutputs", "SeparateInputs", "OutputFormat"])?;
    let by = match opt(&o, "GroupingVariables") {
        Some(v) => columns(&t, v, "GroupingVariables")?,
        None => Vec::new(),
    };
    let vars: Vec<usize> = match opt(&o, "InputVariables") {
        Some(v) => columns(&t, v, "InputVariables")?,
        None => (t.first_var()..t.ncols()).filter(|c| !by.contains(c)).collect(),
    };
    let names: Option<Vec<String>> = match opt(&o, "OutputVariableNames") {
        Some(v) => Some(super::reshape::texts(v).ok_or_else(|| Error::msg("OutputVariableNames are names, e.g. [\"lo\" \"hi\"]"))?),
        None => None,
    };
    let nout = match opt(&o, "NumOutputs") {
        Some(v) => {
            let n = v.as_scalar()?;
            if !(n >= 0.0 && n.fract() == 0.0) {
                return Err(Error::msg("NumOutputs is a whole number"));
            }
            n as usize
        }
        None => names.as_ref().map_or(1, Vec::len),
    };
    let names = names.unwrap_or_else(|| (1..=nout).map(|k| format!("Var{k}")).collect());
    if names.len() != nout {
        return Err(Error::msg(format!("{} OutputVariableNames for {nout} outputs", names.len())));
    }
    let separate = match opt(&o, "SeparateInputs") {
        None => true,
        Some(v) => v.as_scalar()? != 0.0,
    };
    let uniform = uniform(&o, "rowfun")?;
    // the arguments of one call: each variable's values in these rows
    let args = |rows: &[usize]| -> Result<Vec<Value>> {
        let vals: Vec<Value> = if rows.len() == 1 && by.is_empty() {
            vars.iter().map(|&c| cell_value(&t, rows[0], &t.names[c])).collect::<Result<_>>()?
        } else {
            let part = Value::Table(Rc::new(t.take_rows(rows)));
            vars.iter().map(|&c| get_column(&part, &t.names[c])).collect::<Result<_>>()?
        };
        if separate {
            return Ok(vals);
        }
        // one argument: the values side by side (numbers)
        let ms = vals.iter().map(|v| match v {
            Value::Quantity(q) => Ok(q.value.clone()),
            v => v.to_matrix(),
        });
        let ms = ms.collect::<Result<Vec<_>>>().map_err(|_| Error::msg("rowfun: SeparateInputs false needs numeric variables"))?;
        let r = ms.first().map_or(0, |m| m.rows);
        let mut data = Vec::new();
        for m in &ms {
            data.extend_from_slice(&m.data);
        }
        Ok(vec![Value::Num(crate::Matrix::new(r, ms.len(), data))])
    };
    let calls: Vec<Vec<usize>> = if by.is_empty() { (0..t.nrows()).map(|r| vec![r]).collect() } else { t.groups(&by).into_iter().map(|g| g.1).collect() };
    let mut outs: Vec<Vec<Value>> = vec![Vec::new(); nout];
    for rows in &calls {
        let r = it.call_function(&f, args(rows)?, nout)?;
        if r.len() < nout {
            return Err(Error::msg(format!("rowfun: the function gave {} outputs, not {nout}", r.len())).hint("set \"NumOutputs\""));
        }
        for (k, v) in r.into_iter().take(nout).enumerate() {
            outs[k].push(v);
        }
    }
    if uniform {
        let cols = outs.into_iter().map(|o| uniform_row(o, "rowfun")).collect::<Result<Vec<_>>>()?;
        let n = calls.len();
        let mut data = Vec::with_capacity(n * cols.len());
        for c in &cols {
            data.extend_from_slice(&c.to_matrix()?.data);
        }
        return Ok(Value::Num(crate::Matrix::new(n, cols.len(), data)));
    }
    // grouped, a call may give several rows (column vectors of one height); each group's
    // keys and GroupCount are repeated on its rows
    let mut heights = vec![1usize; calls.len()];
    if !by.is_empty() {
        for (i, h) in heights.iter_mut().enumerate() {
            let rows: Vec<usize> = outs.iter().zip(&names).map(|(o, n)| stack(vec![o[i].clone()], n).map(|t| t.nrows())).collect::<Result<_>>()?;
            *h = rows[0];
            if rows.iter().any(|&r| r != *h) {
                return Err(Error::msg(format!("rowfun: the outputs for group {} have {} rows", i + 1, rows.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(", "))).hint("give each output as many rows"));
            }
        }
    }
    let total: usize = heights.iter().sum();
    let mut out = if by.is_empty() {
        // a timetable keeps its row times
        if t.row_times { t.select_cols(&[0]) } else { Table::default() }
    } else {
        let keys = grouped(&t, &by)?.1;
        let rep: Vec<usize> = heights.iter().enumerate().flat_map(|(g, &h)| std::iter::repeat_n(g, h)).collect();
        keys.take_rows(&rep)
    };
    for (vals, name) in outs.into_iter().zip(&names) {
        let col = stack(vals, name).map_err(|e| Error { message: format!("rowfun, {name}: {} (give one value per call)", e.message), ..e })?;
        if col.nrows() != total {
            return Err(Error::msg(format!("rowfun, {name}: the function must give one value per {}", if by.is_empty() { "row" } else { "group, or a column per group" })));
        }
        out = add_columns(out, &col)?;
    }
    Ok(Value::Table(Rc::new(out)))
}

/// `lag(TT, n)` or `lag(TT, dt)`: a regular timetable's data shifted n steps later in time
/// (earlier for n < 0); rows without data get missing values.
fn lag(a: &[Value]) -> Result<Table> {
    let t = table_at(a, 0, "lag")?;
    if !t.row_times {
        return Err(Error::msg("lag needs a timetable").hint("make one with table2timetable(T)"));
    }
    // equally spaced in seconds, or on the calendar (monthly, daily across DST changes)
    enum Grid {
        Secs(f64),
        Months(i64),
        Days(i64),
    }
    let grid = match super::rowtimes::regular_step(&t) {
        Some(s) => Grid::Secs(s),
        None => match (super::rowtimes::calendar_step(&t, true), super::rowtimes::calendar_step(&t, false)) {
            (Some(m), _) => Grid::Months(m),
            (_, Some(d)) => Grid::Days(d),
            _ => return Err(Error::msg("lag needs a regular timetable (equally spaced row times, or monthly or daily on the calendar)").hint("make it regular first: retime(TT, \"regular\", \"linear\", \"TimeStep\", dt)")),
        },
    };
    let steps = |k: f64, what: &str| -> Result<i64> {
        if (k - k.round()).abs() > 1e-9 * k.abs().max(1.0) {
            return Err(Error::msg(format!("lag: {what} is not a whole number of time steps")));
        }
        Ok(k.round() as i64)
    };
    let n: i64 = match a.get(1) {
        None => 1,
        Some(Value::Time(d)) if d.kind == crate::time::TimeKind::Duration && d.secs.is_scalar() => match grid {
            Grid::Secs(step) => steps(d.secs.data[0] / step, &format!("{} ({} each)", crate::time::format_duration(d.secs.data[0], true), crate::time::format_duration(step, true)))?,
            _ => return Err(Error::msg("lag: the row times are regular on the calendar; give the lag as a number of steps or a calendar duration").hint("e.g. lag(TT, calmonths(1))")),
        },
        Some(v) if crate::calendar::of(v).is_some() => {
            let (m, d, s) = crate::calendar::step(v).ok_or_else(|| Error::msg("lag takes one calendar duration"))?;
            let what = "the calendar duration";
            match grid {
                _ if s != 0.0 => return Err(Error::msg("lag: a calendar lag counts whole months or days").hint("e.g. calmonths(1) or caldays(1)")),
                Grid::Months(g) if d == 0 => steps(m as f64 / g as f64, what)?,
                Grid::Days(g) if m == 0 => steps(d as f64 / g as f64, what)?,
                Grid::Secs(g) if m == 0 => steps(d as f64 * crate::time::DAY / g, what)?,
                _ => return Err(Error::msg("lag: the calendar duration does not match the row times").hint("monthly row times take calmonths, daily ones caldays")),
            }
        }
        Some(v) => {
            let k = v.as_scalar()?;
            if k.fract() != 0.0 {
                return Err(Error::msg("lag: the number of steps is a whole number"));
            }
            k as i64
        }
    };
    let rows = t.nrows() as i64;
    let idx: Vec<Option<usize>> = (0..rows).map(|r| r - n).map(|s| (0..rows).contains(&s).then_some(s as usize)).collect();
    let mut out = (*t).clone();
    for c in 1..out.ncols() {
        out.cols[c] = t.cols[c].take_opt(&idx);
    }
    Ok(out)
}

/// Values of `a` at `ia` where given, else of `b` at `ib` (MergeKeys).
fn merge_column(a: &Column, b: &Column, ia: &[Option<usize>], ib: &[Option<usize>], name: &str) -> Result<Column> {
    let pa = a.take_opt(ia);
    let pb = b.take_opt(ib);
    let from_a = |k: usize| ia[k].is_some();
    Ok(match (pa, pb) {
        (Column::Num(x), Column::Num(y)) => Column::Num((0..x.len()).map(|k| if from_a(k) { x[k] } else { y[k] }).collect()),
        (Column::Str(x), Column::Str(y)) => Column::Str((0..x.len()).map(|k| if from_a(k) { x[k].clone() } else { y[k].clone() }).collect()),
        (Column::Time(p, x), Column::Time(q, y)) if p == q => Column::Time(p, (0..x.len()).map(|k| if from_a(k) { x[k] } else { y[k] }).collect()),
        (Column::Complex(xr, xi), Column::Complex(yr, yi)) => Column::Complex(
            (0..xr.len()).map(|k| if from_a(k) { xr[k] } else { yr[k] }).collect(),
            (0..xi.len()).map(|k| if from_a(k) { xi[k] } else { yi[k] }).collect(),
        ),
        (x, y) => return Err(Error::msg(format!("outerjoin: key `{name}` holds {} in one table and {} in the other", x.type_name(), y.type_name()))),
    })
}

/// Where an output column of a join comes from.
enum Side {
    Left(String),
    Right(String),
    Merged,
}

/// The keys and variables of a join: `"Keys"` or `"LeftKeys"`/`"RightKeys"` (names or
/// variable numbers), `"LeftVariables"`/`"RightVariables"`.
struct JoinOpts {
    left_keys: Vec<String>,
    right_keys: Vec<String>,
    left_vars: Option<Vec<String>>,
    right_vars: Option<Vec<String>>,
}

const JOIN_OPTIONS: [&str; 5] = ["Keys", "LeftKeys", "RightKeys", "LeftVariables", "RightVariables"];

fn join_opts(ta: &Table, tb: &Table, o: &[(&'static str, &Value)], f: &str) -> Result<JoinOpts> {
    let names = |t: &Table, v: &Value, what: &str| -> Result<Vec<String>> { Ok(columns(t, v, what)?.into_iter().map(|c| t.names[c].clone()).collect()) };
    let (left_keys, right_keys) = match (opt(o, "Keys"), opt(o, "LeftKeys"), opt(o, "RightKeys")) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => return Err(Error::msg(format!("{f}: give \"Keys\" or \"LeftKeys\" and \"RightKeys\", not both"))),
        (Some(k), None, None) => (names(ta, k, "Keys")?, names(tb, k, "Keys")?),
        (None, Some(l), Some(r)) => (names(ta, l, "LeftKeys")?, names(tb, r, "RightKeys")?),
        (None, Some(_), None) | (None, None, Some(_)) => return Err(Error::msg(format!("{f}: \"LeftKeys\" and \"RightKeys\" go together")).hint("e.g. \"LeftKeys\", \"id\", \"RightKeys\", \"ID\"")),
        (None, None, None) => {
            let shared: Vec<String> = ta.names.iter().filter(|n| tb.names.contains(n)).cloned().collect();
            (shared.clone(), shared)
        }
    };
    if left_keys.is_empty() {
        return Err(Error::msg("the tables share no column to join on").hint(format!("name the key: {f}(A, B, \"Keys\", \"id\"), or \"LeftKeys\" and \"RightKeys\" for keys with other names")));
    }
    if left_keys.len() != right_keys.len() {
        return Err(Error::msg(format!("{f}: {} left keys and {} right keys", left_keys.len(), right_keys.len())).hint("give as many of each, in matching order"));
    }
    let vars = |t: &Table, key: &str| opt(o, key).map(|v| names(t, v, key)).transpose();
    Ok(JoinOpts { left_vars: vars(ta, "LeftVariables")?, right_vars: vars(tb, "RightVariables")?, left_keys, right_keys })
}

impl JoinOpts {
    /// B with its keys under A's key names, so that the tables share them.
    fn rekeyed(&self, tb: &Table) -> Result<Table> {
        let mut b = tb.clone();
        for (l, r) in self.left_keys.iter().zip(&self.right_keys) {
            if l != r {
                if b.names.contains(l) {
                    return Err(Error::msg(format!("B has a column `{l}` besides its key `{r}`")).hint("rename one of them first with renamevars"));
                }
                let c = b.col_index(r)?;
                b.rename_col(c, l)?;
            }
        }
        Ok(b)
    }

    /// The output columns kept by LeftVariables and RightVariables (merged keys stay).
    fn pick(&self, out: Table, sides: &[Side]) -> Result<Table> {
        if self.left_vars.is_none() && self.right_vars.is_none() {
            return Ok(out);
        }
        let keep = |list: &Option<Vec<String>>, n: &String| list.as_ref().is_none_or(|l| l.contains(n));
        let idx: Vec<usize> = sides
            .iter()
            .enumerate()
            .filter(|(_, s)| match s {
                Side::Left(n) => keep(&self.left_vars, n),
                Side::Right(n) => keep(&self.right_vars, n),
                Side::Merged => true,
            })
            .map(|(k, _)| k)
            .collect();
        Ok(out.select_cols(&idx))
    }
}

/// `innerjoin(A, B)` and `join(A, B)` (`left`: every row of A), with a key as the third
/// argument or the join options.
pub(crate) fn join_tables(a: &[Value], name: &str, left: bool) -> Result<Table> {
    let (ta, tb) = (table_at(a, 0, name)?, table_at(a, 1, name)?);
    let o = if a.len() == 3 {
        vec![("Keys", &a[2])]
    } else {
        options(a, 2, name, &JOIN_OPTIONS)?
    };
    let jo = join_opts(&ta, &tb, &o, name)?;
    for k in jo.right_vars.iter().flatten() {
        if jo.right_keys.contains(k) {
            return Err(Error::msg(format!("{name}: the key `{k}` is in the output once, from A")).hint("leave it out of RightVariables"));
        }
    }
    let b = jo.rekeyed(&tb)?;
    let out = ta.join(&b, &jo.left_keys, left)?;
    let mut sides: Vec<Side> = ta.names.iter().map(|n| Side::Left(n.clone())).collect();
    sides.extend(b.names.iter().filter(|n| !jo.left_keys.contains(n)).map(|n| Side::Right(n.clone())));
    jo.pick(out, &sides)
}

/// `outerjoin(A, B)`: the rows of A and B with equal keys side by side, and (by `"Type"`:
/// full, left or right) the rows of either without a match, with missing values. Sorted by
/// the keys. `"MergeKeys", true` gives one column per key.
fn outerjoin(it: &Interpreter, a: &[Value]) -> Result<Table> {
    let ta = table_at(a, 0, "outerjoin")?;
    let tb = table_at(a, 1, "outerjoin")?;
    let o = options(a, 2, "outerjoin", &[&JOIN_OPTIONS[..], &["MergeKeys", "Type"]].concat())?;
    let jo = join_opts(&ta, &tb, &o, "outerjoin")?;
    let keys = jo.left_keys.clone();
    let tb = Rc::new(jo.rekeyed(&tb)?);
    let merge = opt(&o, "MergeKeys").map(|v| v.as_scalar().map(|x| x != 0.0)).transpose()?.unwrap_or(false);
    let (left, right) = match opt(&o, "Type").map(|v| v.text().map(str::to_lowercase)) {
        None => (true, true),
        Some(Some(s)) if s == "full" => (true, true),
        Some(Some(s)) if s == "left" => (true, false),
        Some(Some(s)) if s == "right" => (false, true),
        _ => return Err(Error::msg("outerjoin: Type is \"full\", \"left\" or \"right\"")),
    };
    let ka: Vec<usize> = keys.iter().map(|k| ta.col_index(k)).collect::<Result<_>>()?;
    let kb: Vec<usize> = keys.iter().map(|k| tb.col_index(k)).collect::<Result<_>>()?;
    // keys with units are matched in A's unit
    let mut b = (*tb).clone();
    for (k, &c) in keys.iter().zip(&kb) {
        combine::agree(k, ta.unit(k), tb.unit(k))?;
        if let (Some(to), Some(from), Column::Num(v)) = (ta.unit(k), tb.unit(k), &tb.cols[c]) {
            if to != from {
                b.cols[c] = Column::Num(combine::convert(v, from, to, k)?);
                b.units.insert(k.clone(), to.clone());
            }
        }
    }
    let mut index: HashMap<Vec<Key>, Vec<usize>> = HashMap::new();
    for r in 0..b.nrows() {
        index.entry(kb.iter().map(|&c| b.cols[c].key(r)).collect()).or_default().push(r);
    }
    let mut pairs: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let mut matched = vec![false; b.nrows()];
    for r in 0..ta.nrows() {
        let key: Vec<Key> = ka.iter().map(|&c| ta.cols[c].key(r)).collect();
        match index.get(&key) {
            Some(rows) => {
                for &s in rows {
                    matched[s] = true;
                    pairs.push((Some(r), Some(s)));
                }
            }
            None if left => pairs.push((Some(r), None)),
            None => {}
        }
    }
    if right {
        pairs.extend((0..b.nrows()).filter(|&s| !matched[s]).map(|s| (None, Some(s))));
    }
    // sorted by the keys, as in MATLAB
    let key_of = |p: &(Option<usize>, Option<usize>)| -> Vec<Key> {
        match p {
            (Some(r), _) => ka.iter().map(|&c| ta.cols[c].key(*r)).collect(),
            (None, Some(s)) => kb.iter().map(|&c| b.cols[c].key(*s)).collect(),
            (None, None) => Vec::new(),
        }
    };
    pairs.sort_by_key(|p| key_of(p));
    let ia: Vec<Option<usize>> = pairs.iter().map(|p| p.0).collect();
    let ib: Vec<Option<usize>> = pairs.iter().map(|p| p.1).collect();
    let tag = |k: usize, other: &str| it.input_name(k).map(String::from).unwrap_or_else(|| other.to_string());
    let (tag_a, tag_b) = (tag(0, "left"), tag(1, "right"));
    // the output columns: A's, then B's; names both tables use get the table's name
    let mut out = Table { description: ta.description.clone(), user_data: ta.user_data.clone(), ..Default::default() };
    let mut sides = Vec::new();
    // B's own name for a column (its keys were renamed to A's)
    let original = |n: &String| keys.iter().position(|k| k == n).map_or(n.clone(), |k| jo.right_keys[k].clone());
    // names both tables use get the table's name (not a key that B names otherwise)
    let shared = |n: &String| !(merge && keys.contains(n)) && ta.names.contains(n) && b.names.contains(n) && original(n) == *n;
    let push = |out: &mut Table, name: String, col: Column, from: &Table, src: &str| {
        out.names.push(name.clone());
        out.cols.push(col);
        if let Some(u) = from.unit(src) {
            out.units.insert(name.clone(), u.clone());
        }
        if let Some(d) = from.descriptions.get(src) {
            out.descriptions.insert(name.clone(), d.clone());
        }
        if let Some(z) = from.zones.get(src) {
            out.zones.insert(name.clone(), z.clone());
        }
        if let Some(c) = from.categories.get(src) {
            out.categories.insert(name.clone(), c.clone());
        }
        if from.caldurs.contains(src) {
            out.caldurs.insert(name);
        }
    };
    for (c, n) in ta.names.iter().enumerate() {
        let col = match ka.iter().position(|&k| k == c) {
            Some(k) if merge => merge_column(&ta.cols[c], &b.cols[kb[k]], &ia, &ib, n)?,
            _ => ta.cols[c].take_opt(&ia),
        };
        let name = if shared(n) { format!("{n}_{tag_a}") } else { n.clone() };
        sides.push(if merge && ka.contains(&c) { Side::Merged } else { Side::Left(n.clone()) });
        push(&mut out, name, col, &ta, n);
    }
    for (c, n) in b.names.iter().enumerate() {
        if merge && kb.contains(&c) {
            continue;
        }
        let own = original(n);
        // a key with another name in B keeps it
        let name = if own != *n && !ta.names.contains(&own) {
            own.clone()
        } else if shared(n) {
            format!("{n}_{tag_b}")
        } else {
            n.clone()
        };
        sides.push(Side::Right(own));
        if out.names.contains(&name) {
            return Err(Error::msg(format!("outerjoin: two columns would be named `{name}`")).hint("rename a column first with renamevars"));
        }
        push(&mut out, name, b.cols[c].take_opt(&ib), &b, n);
    }
    jo.pick(out, &sides)
}

/// `convertvars(T, vars, type)`: the variables turned into `type` ("categorical", "string",
/// "double", "cellstr", "datetime", "duration", …: any function of one argument, or a
/// function handle), each as `T.x` gives it.
fn convertvars(it: &mut Interpreter, a: &[Value]) -> Result<Table> {
    let t = table_at(a, 0, "convertvars")?;
    let (Some(vars), Some(to)) = (a.get(1), a.get(2)) else {
        return Err(Error::msg("convertvars needs a table, the variables and a type, e.g. convertvars(T, \"size\", \"categorical\")"));
    };
    let cols: Vec<usize> = match vars {
        Value::Bool(m) => m.data.iter().enumerate().filter(|(_, &b)| b != 0.0).map(|(k, _)| k + t.first_var()).collect(),
        v => columns(&t, v, "convertvars: the variables")?,
    };
    let mut out = (*t).clone();
    for k in cols {
        let name = t.names[k].clone();
        let col = super::builtins::get_column(&Value::Table(t.clone()), &name)?;
        let new = match to {
            Value::Func(f) => it.call_function(f, vec![col], 1)?,
            v => {
                let f = v.text().ok_or_else(|| Error::msg("convertvars: the type is a name such as \"categorical\", or a function handle"))?.to_string();
                it.call_named(&f, vec![col], 1)?
            }
        }
        .into_iter()
        .next()
        .ok_or_else(|| Error::msg(format!("convertvars: the conversion of `{name}` gave no value")))?;
        // a converted column loses the old column's unit, zone and categories
        out.units.remove(&name);
        out.zones.remove(&name);
        out.categories.remove(&name);
        out.caldurs.remove(&name);
        out = super::builtins::with_column(out, &name, new)?;
    }
    Ok(out)
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "varfun",
        "varfun(f, T) — f of each variable of a table, as T.x gives it: varfun(@mean, T) gives a table of mean_x, mean_y, ….\n  Options: \"InputVariables\", [\"x\" \"y\"]; \"GroupingVariables\", \"g\" (f of each variable within each group, with GroupCount);\n  \"OutputFormat\", \"uniform\" (an array of the results). A timetable stays one when f gives a value per row.",
        |it, a, _| Ok(vec![varfun(it, &a)?]),
    );
    it.register(
        "rowfun",
        "rowfun(f, T) — f of each row of a table, with the row's variables as its arguments: rowfun(@(a, b) a + b, T).\n  Options: \"InputVariables\"; \"GroupingVariables\" (f of each group's columns, with GroupCount; f may give a column, several rows per group); \"OutputVariableNames\", [\"lo\" \"hi\"]\n  and \"NumOutputs\" (several outputs; Var1, Var2, … by default); \"SeparateInputs\", false (one row vector instead);\n  \"OutputFormat\", \"uniform\" (an array). A timetable keeps its row times.",
        |it, a, _| Ok(vec![rowfun(it, &a)?]),
    );
    it.register(
        "convertvars",
        "convertvars(T, vars, type) — the variables vars of T (names, numbers or a logical mask) converted to type: \"categorical\",\n  \"string\", \"double\", \"datetime\", … (any function of one argument, or a function handle).\n  convertvars(T, \"size\", \"categorical\") makes a text column read from a CSV file categorical again.",
        |it, a, _| Ok(vec![Value::Table(Rc::new(convertvars(it, &a)?))]),
    );
    it.register(
        "lag",
        "lag(TT) / lag(TT, n) / lag(TT, dt) — a regular timetable's data n time steps later (dt: a duration, a whole number of steps;\n  for monthly or daily row times a calendar duration such as calmonths(3));\n  n < 0 moves it earlier. Rows without data get missing values (NaN, NaT, \"\").",
        |_, a, _| Ok(vec![Value::Table(Rc::new(lag(&a)?))]),
    );
    it.register(
        "outerjoin",
        "outerjoin(A, B) — the rows of A and B with equal keys side by side, and the rows of either without a match (missing values\n  for the other's columns), sorted by the keys. Options: \"Keys\", \"id\" (default: the columns both have); \"MergeKeys\", true\n  (one column per key instead of id_A and id_B); \"Type\", \"left\" or \"right\" (only that table's unmatched rows); \"LeftKeys\"/\"RightKeys\" for keys with other names;\n  \"LeftVariables\"/\"RightVariables\" (the columns to keep). Units are matched as in join.",
        |it, a, _| Ok(vec![Value::Table(Rc::new(outerjoin(it, &a)?))]),
    );
}
