//! Timetables: tables whose first column holds the row times ([`Table::row_times`]), as in
//! MATLAB. `timetable`, `table2timetable`, `timetable2table`, `readtimetable`, `istimetable`,
//! `isregular` and `timerange`, and the row selection by time that `TT(...)` uses.

use super::{Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::time::{TimeArray, TimeKind, DAY};
use crate::value::Value;
use std::rc::Rc;

/// The options of `timetable(...)`.
const OPTIONS: [&str; 5] = ["RowTimes", "TimeStep", "SampleRate", "StartTime", "VariableNames"];

/// `t` as a timetable whose row times are column `c` (moved to the front).
pub fn with_row_times(mut t: Table, c: usize, f: &str) -> Result<Table> {
    if !matches!(t.cols[c], Column::Time(..)) {
        return Err(Error::msg(format!("{f}: the row times must be datetimes or durations; column `{}` holds {}", t.names[c], t.cols[c].type_name())));
    }
    if c != 0 {
        let col = t.cols.remove(c);
        let name = t.names.remove(c);
        t.cols.insert(0, col);
        t.names.insert(0, name);
    }
    t.row_times = true;
    // a timetable has row times instead of row names
    t.row_names.clear();
    Ok(t)
}

/// A time value as a column of clock times, its zone, and its length.
fn time_column(v: &Value, what: &str) -> Result<(Column, Option<Rc<crate::tz::Zone>>)> {
    match v {
        Value::Time(t) if t.secs.is_vector() || t.secs.is_empty() => Ok((Column::Time(t.kind, t.local().data.to_vec()), t.zone.clone())),
        Value::Time(t) => Err(Error::msg(format!("{what} must be a vector, got a {}×{} {} array", t.secs.rows, t.secs.cols, t.kind.name()))),
        v => Err(Error::msg(format!("{what} must be datetimes or durations, got a {}", v.type_name())).hint("e.g. datetime(2024, 1, 1) + hours(0:9)' or seconds(0:9)'")),
    }
}

/// Seconds of a duration scalar.
fn duration_secs(v: &Value, what: &str) -> Result<f64> {
    match v {
        Value::Time(t) if t.kind == TimeKind::Duration && t.secs.is_scalar() => Ok(t.secs.data[0]),
        v => Err(Error::msg(format!("{what} must be one duration, got a {}", v.type_name())).hint("e.g. seconds(0.1) or minutes(15)")),
    }
}

/// `timetable(rowTimes, x, y)`, `timetable(x, y, "RowTimes", t)`,
/// `timetable(x, "TimeStep", dt, "StartTime", t0)`, `timetable(x, "SampleRate", fs)`.
fn timetable(it: &Interpreter, a: &[Value]) -> Result<Table> {
    let is_option = |v: &Value| v.text().is_some_and(|t| OPTIONS.iter().any(|o| o.eq_ignore_ascii_case(t)));
    let k = a.iter().position(is_option).unwrap_or(a.len());
    let (values, opts) = a.split_at(k);
    if opts.len() % 2 != 0 {
        return Err(Error::msg("timetable: options come in name/value pairs").hint("e.g. timetable(x, \"TimeStep\", seconds(1))"));
    }
    let get = |name: &str| opts.chunks(2).find(|p| p[0].text().is_some_and(|t| t.eq_ignore_ascii_case(name))).map(|p| p[1].clone());
    let (row_times, step, rate, start, var_names) = (get("RowTimes"), get("TimeStep"), get("SampleRate"), get("StartTime"), get("VariableNames"));
    if let Some(p) = opts.chunks(2).find(|p| !is_option(&p[0])) {
        return Err(Error::msg(format!("timetable has no option {}", p[0].text().map_or_else(|| p[0].type_name().to_string(), |t| format!("\"{t}\"")))).hint(format!("the options are {}", OPTIONS.join(", "))));
    }
    // the row times: an option, or the first argument
    let given = row_times.is_some() || step.is_some() || rate.is_some();
    let (times, vars, offset, time_name) = if given {
        (row_times, values, 0, "Time".to_string())
    } else {
        let Some(first) = values.first() else {
            return Err(Error::msg("timetable needs row times").hint("timetable(t, x), timetable(x, \"RowTimes\", t) or timetable(x, \"TimeStep\", seconds(1))"));
        };
        (Some(first.clone()), &values[1..], 1, it.input_name(0).unwrap_or("Time").to_string())
    };
    let names: Vec<String> = match &var_names {
        Some(v) => {
            let n = super::reshape::texts(v).ok_or_else(|| Error::msg("VariableNames must be text, e.g. [\"a\" \"b\"]"))?;
            if n.len() != vars.len() {
                return Err(Error::msg(format!("{} VariableNames for {} variables", n.len(), vars.len())));
            }
            n
        }
        None => (0..vars.len()).map(|k| it.input_name(k + offset).map(String::from).unwrap_or_else(|| format!("Var{}", k + 1))).collect(),
    };
    let mut t = super::builtins::columns_table(vars, names)?;
    let rows = if t.ncols() > 0 { t.nrows() } else { 0 };
    let (col, zone) = match times {
        Some(v) => time_column(&v, "the row times")?,
        None => {
            // regular times: StartTime + k * step
            let dt = match (&step, &rate) {
                (Some(_), Some(_)) => return Err(Error::msg("give TimeStep or SampleRate, not both")),
                (Some(s), None) => duration_secs(s, "TimeStep")?,
                (None, Some(r)) => {
                    let fs = r.as_scalar().ok().filter(|f| *f > 0.0).ok_or_else(|| Error::msg("SampleRate must be a positive number (samples per second)"))?;
                    1.0 / fs
                }
                (None, None) => unreachable!("row times are given"),
            };
            let start = match &start {
                None => Rc::new(TimeArray::new(TimeKind::Duration, Matrix::scalar(0.0))),
                Some(Value::Time(s)) if s.secs.is_scalar() => s.clone(),
                Some(v) => return Err(Error::msg(format!("StartTime must be one datetime or duration, got a {}", v.type_name()))),
            };
            let secs = Matrix::col_vec((0..rows).map(|k| start.secs.data[0] + k as f64 * dt).collect());
            time_column(&start.with_secs(secs), "the row times")?
        }
    };
    if t.ncols() > 0 && col.len() != rows {
        return Err(Error::msg(format!("{} row times for {rows} rows", col.len())).hint("give one time per row"));
    }
    if t.names.contains(&time_name) {
        return Err(Error::msg(format!("the row times and a variable are both called `{time_name}`")).hint("name them apart with \"VariableNames\""));
    }
    t.names.insert(0, time_name.clone());
    t.cols.insert(0, col);
    if let Some(z) = zone {
        t.zones.insert(time_name, z);
    }
    t.row_times = true;
    Ok(t)
}

/// `table2timetable(T)`, `table2timetable(T, "RowTimes", "t")` or `(…, "RowTimes", times)`.
fn table2timetable(a: &[Value]) -> Result<Table> {
    let t = match a.first() {
        Some(Value::Table(t)) => (**t).clone(),
        Some(v) => return Err(Error::msg(format!("table2timetable needs a table, got a {}", v.type_name()))),
        None => return Err(Error::msg("table2timetable needs a table")),
    };
    if t.row_times {
        return Ok(t);
    }
    match a.get(1..) {
        Some([]) | None => {
            let c = t.cols.iter().position(|c| matches!(c, Column::Time(..))).ok_or_else(|| {
                Error::msg("table2timetable: the table has no datetime or duration column").hint("give the row times: table2timetable(T, \"RowTimes\", times)")
            })?;
            with_row_times(t, c, "table2timetable")
        }
        Some([o, v]) if o.text().is_some_and(|o| o.eq_ignore_ascii_case("RowTimes")) => match v.text() {
            Some(name) => {
                let c = t.col_index(name)?;
                with_row_times(t, c, "table2timetable")
            }
            None => {
                let (col, zone) = time_column(v, "the row times")?;
                if col.len() != t.nrows() {
                    return Err(Error::msg(format!("{} row times for {} rows", col.len(), t.nrows())));
                }
                let mut t = t;
                let name = if t.names.iter().any(|n| n == "Time") { "Time_".to_string() } else { "Time".to_string() };
                t.names.insert(0, name.clone());
                t.cols.insert(0, col);
                if let Some(z) = zone {
                    t.zones.insert(name, z);
                }
                with_row_times(t, 0, "table2timetable")
            }
        },
        _ => Err(Error::msg("table2timetable takes a table and optionally \"RowTimes\" with a column name or times")),
    }
}

/// The step of a timetable's equally spaced row times; None if they are not.
pub(super) fn regular_step(t: &Table) -> Option<f64> {
    match isregular(t).ok()?.get(1)? {
        Value::Time(d) if d.secs.data[0].is_finite() => Some(d.secs.data[0]),
        _ => None,
    }
}

/// The step of row times that are regular in calendar months (`months` true) or calendar
/// days, on the clock: 2024-01-31, 2024-02-29, 2024-03-31 is a step of 1 month.
pub(super) fn calendar_step(t: &Table, months: bool) -> Option<i64> {
    let Column::Time(TimeKind::Datetime, v) = &t.cols[0] else { return None };
    if !t.row_times || v.len() < 2 || v.iter().any(|x| !x.is_finite()) {
        return None;
    }
    // (table columns hold clock times; the zone is kept beside them)
    let local = v;
    let (a, b) = (crate::time::parts(local[0]), crate::time::parts(local[1]));
    let step = if months { (b.y - a.y) * 12 + b.mo - a.mo } else { ((local[1] / DAY).floor() - (local[0] / DAY).floor()) as i64 };
    if step <= 0 {
        return None;
    }
    let ok = local.iter().enumerate().all(|(k, &x)| {
        let n = (k as i64 * step) as f64;
        let want = if months { crate::calendar::shift(local[0], n, 0.0, 0.0) } else { crate::calendar::shift(local[0], 0.0, n, 0.0) };
        (x - want).abs() < 1e-6
    });
    ok.then_some(step)
}

/// `[tf, dt] = isregular(TT, unit)`: in "years", "quarters", "months", "weeks" or "days",
/// on the calendar, with the step as a calendar duration.
fn isregular_in(t: &Table, unit: &str) -> Result<Vec<Value>> {
    let (months, per) = match unit {
        "years" => (true, 12),
        "quarters" => (true, 3),
        "months" => (true, 1),
        "weeks" => (false, 7),
        "days" => (false, 1),
        _ => return Err(Error::msg(format!("isregular: unknown unit \"{unit}\"")).hint("the units are time (the default), years, quarters, months, weeks, days")),
    };
    let step = calendar_step(t, months).filter(|s| s % per == 0).map(|s| s / per);
    let (m, d) = match step {
        Some(n) if months => (n * per, 0),
        Some(n) => (0, n * per),
        None => (0, 0),
    };
    let cal = crate::calendar::value(if step.is_some() { m as f64 } else { f64::NAN }, if step.is_some() { d as f64 } else { f64::NAN }, if step.is_some() { 0.0 } else { f64::NAN });
    Ok(vec![Value::Bool(Matrix::scalar(f64::from(u8::from(step.is_some())))), cal])
}

/// `[tf, dt] = isregular(TT)`: whether the row times are equally spaced, and the step.
fn isregular(t: &Table) -> Result<Vec<Value>> {
    if !t.row_times {
        return Err(Error::msg("isregular needs a timetable").hint("make one with table2timetable(T)"));
    }
    let Column::Time(_, v) = &t.cols[0] else { unreachable!("row times") };
    let d: Vec<f64> = v.windows(2).map(|w| w[1] - w[0]).collect();
    let step = d.first().copied().unwrap_or(f64::NAN);
    let tol = 1e-9 * step.abs().max(1e-6);
    let regular = !d.is_empty() && step > 0.0 && d.iter().all(|x| (x - step).abs() <= tol);
    let dt = if regular { step } else { f64::NAN };
    Ok(vec![Value::Bool(Matrix::scalar(f64::from(u8::from(regular)))), crate::time::duration(Matrix::scalar(dt))])
}

/// A time interval for selecting timetable rows: `TT(timerange(t1, t2), :)`.
#[derive(Clone, Debug)]
pub struct TimeRange {
    start: Rc<TimeArray>,
    end: Rc<TimeArray>,
    /// Whether the start and the end are in the range.
    closed: (bool, bool),
}

const RANGE_TYPES: [(&str, (bool, bool)); 6] =
    [("openright", (true, false)), ("closedleft", (true, false)), ("open", (false, false)), ("closed", (true, true)), ("openleft", (false, true)), ("closedright", (false, true))];

impl TimeRange {
    fn type_name(&self) -> &'static str {
        match self.closed {
            (true, false) => "openright",
            (false, false) => "open",
            (true, true) => "closed",
            (false, true) => "openleft",
        }
    }
    /// The rows of `t` whose row times are in the range.
    pub fn rows(&self, t: &Table) -> Result<Vec<usize>> {
        let (kind, v) = match &t.cols[0] {
            Column::Time(k, v) if t.row_times => (*k, v),
            _ => return Err(Error::msg("a timerange selects rows of a timetable").hint("make one with table2timetable(T)")),
        };
        let zone = t.zones.get(&t.names[0]);
        // the ends as clock times of the row times
        let clock = |a: &TimeArray| -> Result<f64> {
            if a.kind != kind {
                return Err(Error::msg(format!("the timerange holds {}s but the row times are {}s", a.kind.name(), kind.name())));
            }
            let x = a.secs.data[0];
            Ok(match (zone, &a.zone) {
                (Some(z), Some(_)) => z.to_local(x),
                (Some(_), None) | (None, None) => x,
                (None, Some(_)) => a.local().data[0],
            })
        };
        let (lo, hi) = (clock(&self.start)?, clock(&self.end)?);
        Ok((0..v.len())
            .filter(|&r| {
                let x = v[r];
                (if self.closed.0 { x >= lo } else { x > lo }) && (if self.closed.1 { x <= hi } else { x < hi })
            })
            .collect())
    }
}

impl crate::handles::Object for TimeRange {
    fn class(&self) -> &'static str {
        "timerange"
    }
    fn display(&self, name: &str) -> String {
        format!("{name} = {}\n", self.describe())
    }
    fn describe(&self) -> String {
        let text = |a: &TimeArray| crate::time::texts(a).into_iter().next().unwrap_or_default();
        let (l, r) = (if self.closed.0 { "[" } else { "(" }, if self.closed.1 { "]" } else { ")" });
        format!("timerange {l}{}, {}{r}", text(&self.start), text(&self.end))
    }
    fn property(&self, name: &str) -> Option<Value> {
        match name {
            "StartTime" => Some(Value::Time(self.start.clone())),
            "EndTime" => Some(Value::Time(self.end.clone())),
            "IntervalType" => Some(Value::Str(self.type_name().into())),
            _ => None,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// One end of a timerange: a datetime, a duration, or text read as either.
fn range_end(v: &Value, other: Option<&Value>, what: &str) -> Result<Rc<TimeArray>> {
    match v {
        Value::Time(t) if t.secs.is_scalar() => Ok(t.clone()),
        v if v.text().is_some() => {
            let s = v.text().unwrap_or_default();
            let want_duration = matches!(other, Some(Value::Time(o)) if o.kind == TimeKind::Duration);
            let parsed = if want_duration { None } else { crate::time::parse_datetime(s).map(|x| (TimeKind::Datetime, x)) };
            let (kind, x) = parsed
                .or_else(|| crate::time::parse_duration(s).map(|x| (TimeKind::Duration, x)))
                .ok_or_else(|| Error::msg(format!("timerange: cannot read \"{s}\" as a date or a duration")).hint("e.g. \"2024-03-01 12:00\" or \"01:30:00\""))?;
            Ok(Rc::new(TimeArray::new(kind, Matrix::scalar(x))))
        }
        v => Err(Error::msg(format!("the {what} of a timerange must be one datetime or duration, got a {}", v.type_name()))),
    }
}

/// `timerange(start, end)` or `timerange(start, end, type)`.
fn timerange(a: &[Value]) -> Result<Value> {
    if a.len() < 2 || a.len() > 3 {
        return Err(Error::msg("timerange takes a start, an end and optionally a type").hint("timerange(t1, t2), timerange(t1, t2, \"closed\")"));
    }
    let start = range_end(&a[0], a.get(1), "start")?;
    let end = range_end(&a[1], a.first(), "end")?;
    if start.kind != end.kind {
        return Err(Error::msg("the start and end of a timerange must both be datetimes or both durations"));
    }
    let closed = match a.get(2) {
        None => (true, false),
        Some(v) => {
            let t = v.text().ok_or_else(|| Error::msg("the type of a timerange is text"))?;
            RANGE_TYPES
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(t))
                .map(|(_, c)| *c)
                .ok_or_else(|| Error::msg(format!("unknown timerange type \"{t}\"")).hint("use openright (the default), closed, open, openleft, closedleft or closedright"))?
        }
    };
    Ok(crate::handles::object_val(TimeRange { start, end, closed }))
}

/// The rows of timetable `t` that a row index selects by time: a timerange, or datetimes or
/// durations (the rows at exactly those times). None when the index is not a time.
pub fn rows_by_time(t: &Table, v: &Value) -> Option<Result<Vec<usize>>> {
    if let Some(r) = crate::handles::object_ref::<TimeRange>(v) {
        return Some(r.rows(t));
    }
    let Value::Time(times) = v else { return None };
    if !t.row_times {
        return Some(Err(Error::msg("rows are selected by time only in a timetable").hint("make one with table2timetable(T)")));
    }
    let Column::Time(kind, col) = &t.cols[0] else { unreachable!("row times") };
    if times.kind != *kind {
        return Some(Err(Error::msg(format!("the row times are {}s, not {}s", kind.name(), times.kind.name()))));
    }
    let want = match t.zones.get(&t.names[0]) {
        Some(z) if times.zone.is_some() => times.secs.data.iter().map(|&x| z.to_local(x)).collect::<Vec<_>>(),
        _ => times.local().data.to_vec(),
    };
    Some(Ok(want.iter().flat_map(|&w| (0..col.len()).filter(move |&r| (col[r] - w).abs() < 1e-6)).collect()))
}

/// The properties only a timetable has.
const TIME_PROPERTIES: [&str; 4] = ["RowTimes", "StartTime", "TimeStep", "SampleRate"];

/// The row times of `t` as a value (zoned datetimes as instants).
fn row_times_value(t: &Table) -> Value {
    let Column::Time(k, v) = &t.cols[0] else { unreachable!("row times") };
    match t.zones.get(&t.names[0]) {
        Some(z) => Value::Time(Rc::new(TimeArray { kind: *k, secs: Matrix::col_vec(v.iter().map(|&x| z.to_utc(x)).collect()), zone: Some(z.clone()) })),
        None => crate::time::value(*k, Matrix::col_vec(v.clone())),
    }
}

/// `TT.Properties`: a table's properties for the variables, without RowNames, and the row
/// times: RowTimes, StartTime, TimeStep and SampleRate (NaN when the times are not regular).
pub fn properties(t: &Table) -> Value {
    let vars = t.select_cols(&(1..t.ncols()).collect::<Vec<_>>());
    let Value::Struct(s) = super::reshape::properties(&vars) else { unreachable!("a struct") };
    let mut fields: Vec<(String, Value)> = s.fields.iter().cloned().zip(s.elems[0].iter().cloned()).filter(|(n, _)| n != "RowNames").collect();
    let dims = vec![t.names[0].clone(), t.dim_names.get(1).cloned().unwrap_or_else(|| "Variables".into())];
    for f in &mut fields {
        if f.0 == "DimensionNames" {
            f.1 = crate::strings::value(1, 2, dims.clone());
        }
    }
    let times = row_times_value(t);
    let Value::Time(ta) = &times else { unreachable!("times") };
    let start = if ta.secs.is_empty() { Value::Num(Matrix::new(0, 0, vec![])) } else { ta.with_secs(Matrix::scalar(ta.secs.data[0])) };
    let step = match isregular(t) {
        Ok(v) => v[1].clone(),
        Err(_) => crate::time::duration(Matrix::scalar(f64::NAN)),
    };
    let rate = match &step {
        Value::Time(s) => 1.0 / s.secs.data[0],
        _ => f64::NAN,
    };
    fields.extend([("RowTimes".into(), times), ("StartTime".into(), start), ("TimeStep".into(), step), ("SampleRate".into(), Value::scalar(rate))]);
    crate::containers::struct_val(crate::containers::StructArray::scalar(fields))
}

/// `TT.Properties = s`: the table's properties go to the variables; RowTimes replaces the
/// row times, TimeStep or SampleRate makes them regular from the start, StartTime shifts them,
/// and the first DimensionName renames them.
pub fn set_properties(t: Table, s: &crate::containers::StructArray) -> Result<Table> {
    let cur = properties(&t);
    let Value::Struct(cur) = &cur else { unreachable!("a struct") };
    let get = |f: &str| s.get(0, f);
    let changed = |f: &str| get(f).filter(|v| Some(*v) != cur.get(0, f));
    if let Some(f) = s.fields.iter().find(|f| !super::reshape::PROPERTIES.contains(&f.as_str()) && !TIME_PROPERTIES.contains(&f.as_str())) {
        return Err(Error::msg(format!("a timetable has no property `{f}`")));
    }
    if get("RowNames").is_some_and(|v| !matches!(v, Value::Num(m) if m.is_empty())) {
        return Err(Error::msg("a timetable has row times, not row names").hint("timetable2table(TT) gives a table that can have row names"));
    }
    let plain: Vec<(String, Value)> = s
        .fields
        .iter()
        .zip(&s.elems[0])
        .filter(|(f, _)| super::reshape::PROPERTIES.contains(&f.as_str()) && !matches!(f.as_str(), "RowNames" | "DimensionNames"))
        .map(|(f, v)| (f.clone(), v.clone()))
        .collect();
    let vars = t.select_cols(&(1..t.ncols()).collect::<Vec<_>>());
    let mut out = super::reshape::set_properties(vars, &crate::containers::struct_val(crate::containers::StructArray::scalar(plain)))?;
    // the row times
    let mut name = t.names[0].clone();
    let mut dim1 = t.dim_names.get(1).cloned().unwrap_or_else(|| "Variables".into());
    if let Some(v) = get("DimensionNames") {
        let d = super::reshape::texts(v).filter(|d| d.len() == 2).ok_or_else(|| Error::msg("DimensionNames takes two names").hint("e.g. [\"Time\" \"Variables\"]"))?;
        if d[0] == d[1] || d.iter().any(|x| x.trim().is_empty()) {
            return Err(Error::msg("the two DimensionNames must be different and not empty"));
        }
        (name, dim1) = (d[0].clone(), d[1].clone());
    }
    let times = row_times_value(&t);
    let Value::Time(ta) = &times else { unreachable!("times") };
    let new_times: Value = if let Some(v) = changed("RowTimes") {
        v.clone()
    } else if let Some(v) = changed("TimeStep").or(changed("SampleRate")) {
        let dt = match v {
            Value::Time(_) => duration_secs(v, "TimeStep")?,
            v => 1.0 / v.as_scalar().ok().filter(|f| *f > 0.0).ok_or_else(|| Error::msg("SampleRate must be a positive number"))?,
        };
        let s0 = ta.secs.data.first().copied().unwrap_or(0.0);
        ta.with_secs(Matrix::col_vec((0..t.nrows()).map(|k| s0 + k as f64 * dt).collect()))
    } else if let Some(v) = changed("StartTime") {
        let Value::Time(st) = v else { return Err(Error::msg("StartTime must be one datetime or duration")) };
        if st.kind != ta.kind || !st.secs.is_scalar() {
            return Err(Error::msg(format!("StartTime must be one {} like the row times", ta.kind.name())));
        }
        let shift = st.secs.data[0] - ta.secs.data.first().copied().unwrap_or(0.0);
        Value::Time(Rc::new(TimeArray { kind: ta.kind, secs: ta.secs.map(|x| x + shift), zone: st.zone.clone().or(ta.zone.clone()) }))
    } else {
        times.clone()
    };
    let (col, zone) = time_column(&new_times, "the row times")?;
    if col.len() != t.nrows() {
        return Err(Error::msg(format!("{} row times for {} rows", col.len(), t.nrows())).hint("give one time per row"));
    }
    if out.names.contains(&name) {
        return Err(Error::msg(format!("the row times and a variable are both called `{name}`")));
    }
    out.names.insert(0, name.clone());
    out.cols.insert(0, col);
    if let Some(z) = zone {
        out.zones.insert(name.clone(), z);
    }
    out.row_times = true;
    out.row_names.clear();
    out.dim_names = if dim1 == "Variables" { Vec::new() } else { vec![name, dim1] };
    Ok(out)
}

pub(crate) fn register(it: &mut Interpreter) {
    let table = |v: Table| Ok(vec![Value::Table(Rc::new(v))]);
    it.register(
        "timetable",
        "timetable(t, x, y) — a timetable: a table whose rows have times (datetimes or durations), MATLAB's timetable.\n  timetable(x, y, \"RowTimes\", t); regular times with timetable(x, \"TimeStep\", seconds(0.1)) (and \"StartTime\", t0)\n  or timetable(x, \"SampleRate\", 100). The row times are named after their variable (else Time), the columns after theirs;\n  \"VariableNames\" names the columns. TT.Time (or the row times' name) reads them, TT(timerange(t1, t2), :) selects rows by time.",
        move |it, a, _| table(timetable(it, &a)?),
    );
    it.register(
        "table2timetable",
        "table2timetable(T) — the table as a timetable whose row times are its first datetime or duration column;\n  table2timetable(T, \"RowTimes\", \"t\") picks the column, table2timetable(T, \"RowTimes\", times) gives the times",
        move |_, a, _| table(table2timetable(&a)?),
    );
    it.register("timetable2table", "timetable2table(TT) — the timetable as a table: the row times become its first column", |_, a, _| match a.first() {
        Some(Value::Table(t)) => {
            let mut t = (**t).clone();
            t.row_times = false;
            // the row times' name is a column now; a second dimension name stays
            t.dim_names = match t.dim_names.get(1) {
                Some(d) if d != "Variables" => vec!["Row".into(), d.clone()],
                _ => Vec::new(),
            };
            Ok(vec![Value::Table(Rc::new(t))])
        }
        _ => Err(Error::msg("timetable2table needs a timetable")),
    });
    it.register("readtimetable", "readtimetable(file, …) — readtable, then table2timetable: the first datetime or duration column gives the row times", move |it, a, _| {
        let t = it.call_named("readtable", a.to_vec(), 1)?.into_iter().next().ok_or_else(|| Error::msg("readtable gave nothing"))?;
        table(table2timetable(&[t])?)
    });
    for (name, test, help) in [
        ("istable", (|t: &Table| !t.row_times) as fn(&Table) -> bool, "istable(x) — true for a table (a timetable is not one; istabular takes both)"),
        ("istimetable", |t: &Table| t.row_times, "istimetable(x) — true for a timetable"),
        ("istabular", |_: &Table| true, "istabular(x) — true for a table or a timetable"),
    ] {
        it.register(name, help, move |_, a, _| {
            let yes = matches!(a.first(), Some(Value::Table(t)) if test(t));
            Ok(vec![Value::Bool(Matrix::scalar(f64::from(u8::from(yes))))])
        });
    }
    it.register("isregular", "[tf, dt] = isregular(TT) — whether the row times are equally spaced, and the step (a duration; NaN if not regular);\n  isregular(TT, \"months\") — regular on the calendar (also years, quarters, weeks, days), with the step as a calendar duration", |_, a, _| match a.first() {
        Some(Value::Table(t)) if t.row_times && a.len() > 1 && !a[1].as_str().is_ok_and(|u| u.eq_ignore_ascii_case("time")) => {
            let unit = a[1].as_str().map_err(|_| Error::msg("isregular: the unit is text, e.g. \"months\""))?.to_lowercase();
            isregular_in(t, &unit)
        }
        Some(Value::Table(t)) => isregular(t),
        _ => Err(Error::msg("isregular needs a timetable")),
    });
    it.register(
        "timerange",
        "timerange(t1, t2) — the times from t1 up to t2 (not included), for TT(timerange(t1, t2), :); the ends are datetimes,\n  durations or text such as \"2024-03-01\". timerange(t1, t2, type): openright (the default), closed, open, openleft",
        |_, a, _| Ok(vec![timerange(&a)?]),
    );
}
