//! Tables over time: `retime` and `synchronize`, for a table with a datetime or duration
//! column (the first one, or the `"TimeVariable"` option) standing for MATLAB's row times.
//!
//! This follows MATLAB's `timetable.retime` and `timetable.synchronize`:
//! - New times are a vector of times, a regular step (`"hourly"`, `"daily"`, …), or
//!   `"regular"` with `"TimeStep"` or `"SampleRate"`.
//!   - A step starts at the beginning of the unit that holds the earliest time.
//!   - For an aggregation it ends with the step that holds the latest time.
//!   - For any other method it ends with the first step at or after the latest time.
//! - Each other column is filled at the new times by a method:
//!   - `default` or `fillwithmissing`: the first row at exactly that time.
//!   - `fillwithconstant`: the same, with `"Constant"` (0 by default) in the gaps.
//!   - The nearest-neighbour methods `previous` (the last of duplicates), `next` (the first
//!     of duplicates) and `nearest` (on a tie, the later row).
//!   - The interpolations `linear`, `spline`, `pchip` and `makima`. These need unique row
//!     times and extrapolate by default. `"EndValues", c` fills times outside the data's
//!     time range with `c` instead.
//!   - Aggregation over bins: `mean`, `sum`, `prod`, `min`, `max`, `median`, `mode`,
//!     `count`, `firstvalue`, `lastvalue`, or a function handle.
//! - Bins: each new time is a bin's left edge (`"IncludedEdge", "left"`, the default), and
//!   the last bin, as wide as a step, holds both its edges. With `"right"`, each new time
//!   is a right edge and the first bin holds both edges.
//! - The named methods skip missing values (NaN, NaT, ""); a function handle sees them.
//! - Units stay with their columns. `sum` follows `summary_unit` (no unit for °C).
//!   `count` and `prod` have none. A function handle gives its result's unit.
//! - Times are compared as instants. Zoned datetime columns (`Table::zones`) are
//!   converted to UTC first, and zoned and unzoned datetimes do not mix. `synchronize`
//!   gives its result the first table's zone.

use super::{stats, summary_unit, Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::numeric::interp1d::{interp_column, Extrap, Method};
use crate::time::{TimeKind, DAY};
use crate::tz::Zone;
use crate::value::{Function, Value};
use std::rc::Rc;

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    match name {
        "retime" | "synchronize" => Some(None),
        _ => None,
    }
}

/// Regular steps by name, with the calendar unit they start at.
const STEPS: &[(&str, &str)] = &[
    ("yearly", "year"),
    ("quarterly", "quarter"),
    ("monthly", "month"),
    ("weekly", "week"),
    ("daily", "day"),
    ("hourly", "hour"),
    ("minutely", "minute"),
    ("secondly", "second"),
];

const FILL: &[&str] = &["default", "fillwithmissing", "fillwithconstant"];
const NEIGHBOUR: &[&str] = &["previous", "next", "nearest"];
const INTERP: &[&str] = &["linear", "spline", "pchip", "makima"];
const AGGREGATE: &[&str] = &["mean", "sum", "prod", "min", "max", "median", "mode", "count", "firstvalue", "lastvalue"];

fn is_method(s: &str) -> bool {
    [FILL, NEIGHBOUR, INTERP, AGGREGATE].iter().any(|l| l.contains(&s))
}

/// The new times: an explicit vector, or what to generate from the data.
enum Times {
    /// Instants (UTC seconds for zoned datetimes) and their zone.
    At(Vec<f64>, Option<Rc<Zone>>),
    Step(&'static str),
    Every(f64),
    /// A calendar step from the first time: months, days, seconds.
    Calendar(i64, i64, f64),
    /// `synchronize` only: from the times of the tables.
    Union,
    Intersection,
    CommonRange,
    First,
    Last,
}

enum Agg {
    Named(String),
    Func(Rc<Function>),
}

struct Opts {
    method: Agg,
    constant: Value,
    /// `"EndValues"`: None for `"extrap"`.
    end_values: Option<Value>,
    right_edge: bool,
    time_var: Option<String>,
    step: Option<f64>,
    /// A calendar `"TimeStep"` (calmonths(1)): months, days, seconds.
    cal_step: Option<(i64, i64, f64)>,
}

impl Opts {
    fn name(&self) -> &str {
        match &self.method {
            Agg::Named(m) => m,
            Agg::Func(_) => "func",
        }
    }
    fn aggregates(&self) -> bool {
        matches!(&self.method, Agg::Func(_)) || AGGREGATE.contains(&self.name())
    }
}

/// The index of the time column: the `"TimeVariable"` one, or the first datetime or duration.
fn time_col(t: &Table, name: Option<&str>, f: &str) -> Result<usize> {
    // a timetable's row times
    if t.row_times && name.is_none_or(|n| n == t.names[0]) {
        return Ok(0);
    }
    if let Some(n) = name {
        let c = t.col_index(n)?;
        return match t.cols[c] {
            Column::Time(..) => Ok(c),
            _ => Err(Error::msg(format!("{f}: column `{n}` holds no times"))),
        };
    }
    t.cols.iter().position(|c| matches!(c, Column::Time(..))).ok_or_else(|| {
        Error::msg(format!("{f} needs a table with a datetime or duration column")).hint("add one: T.time = datetime(2024, 1, 1) + hours(0:height(T)-1)'")
    })
}

/// The row times of `t` as instants (UTC for a zoned column), their kind and zone.
fn instants(t: &Table, c: usize) -> (TimeKind, Vec<f64>, Option<Rc<Zone>>) {
    let Column::Time(k, v) = &t.cols[c] else { unreachable!("a time column") };
    let zone = t.zones.get(&t.names[c]).cloned();
    let v = match &zone {
        Some(z) => v.iter().map(|&x| if x.is_finite() { z.to_utc(x) } else { x }).collect(),
        None => v.clone(),
    };
    (*k, v, zone)
}

fn zone_mismatch(f: &str) -> Error {
    Error::msg(format!("{f}: cannot combine datetimes with and without a time zone")).hint("give both a zone, e.g. t.TimeZone = \"UTC\", or remove it with t.TimeZone = \"\"")
}

/// A number from `v` for a numeric column with unit `unit` (a quantity is converted).
fn number_for(name: &str, what: &str, unit: Option<&crate::units::Unit>, v: &Value) -> Result<Option<f64>> {
    match (v, unit) {
        (Value::Quantity(q), Some(u)) if q.value.data.len() == 1 => {
            Ok(Some(q.in_unit(u).map_err(|e| Error::msg(format!("the \"{what}\" for column `{name}`: {}", e.message)))?.data[0]))
        }
        (Value::Quantity(q), None) => Err(Error::msg(format!("the \"{what}\" is in {} but column `{name}` has no unit", q.unit.text()))),
        (v, _) => Ok(v.as_scalar().ok()),
    }
}

/// Parse `newTimes, method, options…` from `a[from..]`.
fn parse(a: &[Value], from: usize, f: &str, sync: bool) -> Result<(Times, Opts)> {
    let mut opts = Opts { method: Agg::Named("default".into()), constant: Value::Num(crate::Matrix::scalar(0.0)), end_values: None, right_edge: false, time_var: None, step: None, cal_step: None };
    let mut i = from;
    let times = match a.get(i) {
        None if sync => Times::Union,
        None => return Err(Error::msg(format!("{f} needs the new times")).hint("e.g. retime(T, \"hourly\", \"mean\") or retime(T, newTimes, \"linear\")")),
        Some(Value::Time(tm)) => {
            i += 1;
            let mut v = tm.secs.data.clone();
            if v.windows(2).any(|w| w[0].partial_cmp(&w[1]) != Some(std::cmp::Ordering::Less)) {
                return Err(Error::msg(format!("{f}: the new times must be sorted and unique")).hint("use unique(t), which sorts too"));
            }
            v.retain(|x| x.is_finite());
            Times::At(v.to_vec(), tm.zone.clone())
        }
        Some(v) => {
            let s = v.as_str().map_err(|_| Error::msg(format!("{f}: the new times are a datetime or duration vector or a step name, got a {}", v.type_name())))?.trim().to_lowercase();
            i += 1;
            if let Some((_, unit)) = STEPS.iter().find(|(n, _)| *n == s) {
                Times::Step(unit)
            } else {
                match s.as_str() {
                    "regular" => Times::Every(f64::NAN),
                    "union" if sync => Times::Union,
                    "intersection" if sync => Times::Intersection,
                    "commonrange" if sync => Times::CommonRange,
                    "first" if sync => Times::First,
                    "last" if sync => Times::Last,
                    m if sync && is_method(m) => {
                        // synchronize(A, B, "linear"): the union with that method
                        i -= 1;
                        Times::Union
                    }
                    _ => {
                        let names: Vec<&str> = STEPS.iter().map(|s| s.0).collect();
                        let more = if sync { ", union, intersection, commonrange, first, last" } else { "" };
                        return Err(Error::msg(format!("{f}: unknown new times \"{s}\"")).hint(format!("use a time vector, regular with \"TimeStep\", {}{more}", names.join(", "))));
                    }
                }
            }
        }
    };
    match a.get(i) {
        Some(Value::Func(h)) => {
            opts.method = Agg::Func(h.clone());
            i += 1;
        }
        Some(v) => {
            if let Some(m) = v.as_str().ok().map(|s| s.trim().to_lowercase()).filter(|s| is_method(s)) {
                opts.method = Agg::Named(m);
                i += 1;
            }
        }
        None => {}
    }
    while i < a.len() {
        let name = a[i].as_str().map(|s| s.trim().to_lowercase()).map_err(|_| Error::msg(format!("{f}: expected a method or an option name, got a {}", a[i].type_name())))?;
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("{f}: \"{name}\" needs a value")))?;
        match name.as_str() {
            "constant" => opts.constant = v.clone(),
            "endvalues" => {
                opts.end_values = match v.as_str() {
                    Ok(s) if s.trim().eq_ignore_ascii_case("extrap") => None,
                    Ok(s) if v.as_scalar().is_err() => {
                        // a text fills text columns
                        Some(Value::Str(s.to_string()))
                    }
                    _ => Some(v.clone()),
                }
            }
            "includededge" => {
                opts.right_edge = match v.as_str().map(|s| s.trim().to_lowercase()).as_deref() {
                    Ok("left") => false,
                    Ok("right") => true,
                    _ => return Err(Error::msg(format!("{f}: \"IncludedEdge\" is \"left\" or \"right\""))),
                }
            }
            "timevariable" => opts.time_var = Some(v.as_str()?.to_string()),
            "timestep" => match v {
                v if crate::calendar::of(v).is_some() => match crate::calendar::step(v) {
                    Some((m, d, s)) if m >= 0 && d >= 0 && s >= 0.0 && (m, d, s) != (0, 0, 0.0) => opts.cal_step = Some((m, d, s)),
                    _ => return Err(Error::msg(format!("{f}: \"TimeStep\" takes one positive calendar duration")).hint("e.g. calmonths(1)")),
                },
                Value::Time(tm) if tm.kind == TimeKind::Duration && tm.secs.data.len() == 1 && tm.secs.data[0] > 0.0 => opts.step = Some(tm.secs.data[0]),
                _ => return Err(Error::msg(format!("{f}: \"TimeStep\" takes a positive duration or calendar duration")).hint("e.g. minutes(15) or calmonths(1)")),
            },
            "samplerate" | "samplingrate" => match v.as_scalar() {
                Ok(fs) if fs > 0.0 && fs.is_finite() => opts.step = Some(1.0 / fs),
                _ => return Err(Error::msg(format!("{f}: \"SampleRate\" takes a positive number (in Hz)"))),
            },
            m if is_method(m) => return Err(Error::msg(format!("{f}: the method \"{m}\" comes right after the new times"))),
            other => {
                let methods: Vec<&str> = [FILL, NEIGHBOUR, INTERP, AGGREGATE].concat();
                return Err(Error::msg(format!("{f}: unknown option \"{other}\""))
                    .hint(format!("the methods are {} or a function handle; the options Constant, EndValues, IncludedEdge, TimeStep, SampleRate, TimeVariable", methods.join(", "))));
            }
        }
        i += 2;
    }
    let times = match times {
        Times::Every(_) if opts.cal_step.is_some() => {
            let (m, d, s) = opts.cal_step.expect("calendar step");
            Times::Calendar(m, d, s)
        }
        Times::Every(_) => Times::Every(opts.step.ok_or_else(|| Error::msg(format!("{f}: \"regular\" needs a \"TimeStep\" or a \"SampleRate\"")).hint("e.g. retime(T, \"regular\", \"mean\", \"TimeStep\", minutes(15))"))?),
        t => t,
    };
    Ok((times, opts))
}

/// The length of the calendar `unit` from `s` (clock seconds) on.
fn width(s: f64, unit: &str, kind: TimeKind) -> f64 {
    if kind == TimeKind::Duration {
        return match unit {
            "year" => crate::time::YEAR,
            "quarter" => crate::time::YEAR / 4.0,
            "month" => crate::time::YEAR / 12.0,
            "week" => 7.0 * DAY,
            "day" => DAY,
            "hour" => 3600.0,
            "minute" => 60.0,
            _ => 1.0,
        };
    }
    let longest = match unit {
        "year" => 366.0 * DAY,
        "quarter" => 92.0 * DAY,
        "month" => 31.0 * DAY,
        "week" => 7.0 * DAY,
        "day" => DAY,
        "hour" => 3600.0,
        "minute" => 60.0,
        _ => 1.0,
    };
    match unit {
        "year" | "quarter" | "month" => crate::time::bin_start(s + longest, unit, kind) - s,
        _ => longest,
    }
}

/// The new times (instants) over the times `data` for a step, and the width of the last step.
fn generate(times: &Times, kind: TimeKind, zone: Option<&Zone>, data: &[f64], aggregate: bool) -> Result<(Vec<f64>, f64)> {
    let (lo, hi) = data.iter().copied().filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    if lo > hi {
        return Ok((Vec::new(), 0.0));
    }
    let mut out = Vec::new();
    let mut push = |x: f64| -> Result<()> {
        if out.len() >= 10_000_000 {
            return Err(Error::msg("the new times would be more than 10 million rows").hint("choose a longer step"));
        }
        out.push(x);
        Ok(())
    };
    let (to_local, to_utc) = (|x: f64| zone.map_or(x, |z| z.to_local(x)), |x: f64| zone.map_or(x, |z| z.to_utc(x)));
    // the last new time: the step holding `hi` for an aggregation, else the first at or after it
    let more = |s: f64, prev: Option<f64>| if aggregate { s <= hi } else { prev.is_none_or(|p| p < hi) };
    let last_width = match times {
        Times::Step(unit) => {
            // days and longer follow the clock; hours and shorter are fixed lengths
            let calendar = matches!(*unit, "year" | "quarter" | "month" | "week" | "day");
            let mut local = crate::time::bin_start(to_local(lo), unit, kind);
            let mut s = to_utc(local);
            let mut prev = None;
            while more(s, prev) {
                push(s)?;
                prev = Some(s);
                let w = width(local, unit, kind);
                if calendar {
                    local += w;
                    s = to_utc(local);
                } else {
                    s += w;
                    local = to_local(s);
                }
            }
            match prev {
                Some(p) => s - p,
                None => 0.0,
            }
        }
        Times::Every(dt) => {
            let mut k = 0.0;
            let mut prev = None;
            loop {
                let s = lo + k * dt;
                // (a little slack for rounding in lo + k·dt)
                if !more(s - 1e-9 * dt, prev) {
                    break;
                }
                push(s)?;
                prev = Some(s);
                k += 1.0;
            }
            *dt
        }
        Times::Calendar(m, d, step) => {
            if kind != TimeKind::Datetime {
                return Err(Error::msg("a calendar \"TimeStep\" needs datetime row times").hint("use a duration step such as hours(1) for duration row times"));
            }
            // each new time from the first, so month ends do not drift (Jan 31, Feb 29, Mar 31)
            let start = to_local(lo);
            let mut prev = None;
            let mut k = 0.0;
            loop {
                let s = to_utc(crate::calendar::shift(start, k * *m as f64, k * *d as f64, k * step));
                if !more(s, prev) {
                    break;
                }
                push(s)?;
                prev = Some(s);
                k += 1.0;
            }
            let next = to_utc(crate::calendar::shift(start, k * *m as f64, k * *d as f64, k * step));
            prev.map_or(0.0, |p| next - p)
        }
        _ => unreachable!("explicit or from several tables"),
    };
    Ok((out, last_width))
}

/// The bins of the new times `nt` as ranges of the sorted times `st`.
fn bins(st: &[f64], nt: &[f64], last_width: f64, right: bool) -> Vec<std::ops::Range<usize>> {
    let lower = |x: f64| st.partition_point(|&s| s < x);
    let upper = |x: f64| st.partition_point(|&s| s <= x);
    let n = nt.len();
    (0..n)
        .map(|k| {
            if !right {
                // [nt[k], nt[k+1]); the last bin [nt[n-1], nt[n-1] + w], both edges
                let a = lower(nt[k]);
                let b = if k + 1 < n { lower(nt[k + 1]) } else { upper(nt[k] + last_width) };
                a..b.max(a)
            } else {
                // (nt[k-1], nt[k]]; the first bin [nt[0] - w, nt[0]], both edges
                let a = if k > 0 { upper(nt[k - 1]) } else { lower(nt[0] - last_width) };
                let b = upper(nt[k]);
                a..b.max(a)
            }
        })
        .collect()
}

fn missing(col: &Column, i: usize) -> bool {
    match col {
        Column::Num(v) | Column::Time(_, v) => v[i].is_nan(),
        Column::Str(s) => s[i].is_empty(),
        Column::Complex(re, im) => re[i].is_nan() || im[i].is_nan(),
    }
}

/// Fill, interpolate or aggregate column `c` of `t` (row instants `ts`) at the new times `nt`.
#[allow(clippy::too_many_arguments)]
fn resample(it: &mut Interpreter, t: &Table, c: usize, ts: &[f64], nt: &[f64], last_width: f64, o: &Opts) -> Result<(Column, Option<crate::units::Unit>)> {
    let (name, col) = (&t.names[c], &t.cols[c]);
    let unit = t.unit(name);
    // the rows in time order (stable, so duplicates keep their order)
    let mut order: Vec<usize> = (0..ts.len()).filter(|&i| ts[i].is_finite()).collect();
    order.sort_by(|&a, &b| ts[a].total_cmp(&ts[b]));
    let range = order.first().map(|&a| (ts[a], ts[*order.last().unwrap()]));
    let m = o.name().to_string();
    let same = unit.cloned();
    if o.aggregates() {
        let st: Vec<f64> = order.iter().map(|&i| ts[i]).collect();
        let cells: Vec<Vec<usize>> = bins(&st, nt, last_width, o.right_edge).into_iter().map(|r| order[r].to_vec()).collect();
        if let Agg::Func(f) = &o.method {
            return super::reshape::aggregate(it, t, c, &cells, f, "retime");
        }
        return aggregate(name, col, unit, &cells, &m);
    }
    // fill methods look at every row; the others skip missing values
    let rows: Vec<usize> = if FILL.contains(&m.as_str()) { order.clone() } else { order.iter().copied().filter(|&i| !missing(col, i)).collect() };
    let st: Vec<f64> = rows.iter().map(|&i| ts[i]).collect();
    let lower = |x: f64| st.partition_point(|&s| s < x);
    let upper = |x: f64| st.partition_point(|&s| s <= x);
    let mut out = if INTERP.contains(&m.as_str()) {
        if st.windows(2).any(|w| w[0] == w[1]) {
            return Err(Error::msg(format!("\"{m}\" needs unique row times, and column `{name}` has several rows at one time")).hint("combine them first, e.g. retime(T, unique(T.t), \"mean\")"));
        }
        let method = Method::parse(&m, false)?;
        let ex = Extrap::Extend;
        let run = |v: &[f64]| -> Vec<f64> {
            let y: Vec<f64> = rows.iter().map(|&i| v[i]).collect();
            match st.len() {
                0 => vec![f64::NAN; nt.len()],
                1 => nt.iter().map(|&x| if x == st[0] { y[0] } else { f64::NAN }).collect(),
                _ => interp_column(&st, &y, nt, method, ex),
            }
        };
        match col {
            Column::Num(v) => Column::Num(run(v)),
            Column::Time(k, v) => Column::Time(*k, run(v)),
            Column::Complex(re, im) => Column::Complex(run(re), run(im)),
            Column::Str(_) => return Err(Error::msg(format!("column `{name}` holds text, which cannot be interpolated")).hint("use \"previous\", \"next\" or \"nearest\", or remove the column first")),
        }
    } else {
        let picks: Vec<Option<usize>> = nt
            .iter()
            .map(|&x| match m.as_str() {
                "previous" => upper(x).checked_sub(1).map(|k| rows[k]),
                "next" => Some(lower(x)).filter(|&k| k < st.len()).map(|k| rows[k]),
                "nearest" => {
                    let (a, b) = (upper(x), lower(x));
                    // an exact match (the first of duplicates), else the closer side; a tie goes up
                    if b < st.len() && st[b] == x {
                        return Some(rows[b]);
                    }
                    match (a.checked_sub(1), (b < st.len()).then_some(b)) {
                        (Some(p), Some(q)) => Some(rows[if x - st[p] < st[q] - x { p } else { q }]),
                        (Some(p), None) => Some(rows[p]),
                        (None, Some(q)) => Some(rows[q]),
                        (None, None) => None,
                    }
                }
                _ => Some(lower(x)).filter(|&k| k < st.len() && st[k] == x).map(|k| rows[k]),
            })
            .collect();
        let c = col.take_opt(&picks);
        if m == "fillwithconstant" {
            let gaps: Vec<bool> = picks.iter().map(Option::is_none).collect();
            fill(name, "Constant", c, unit, &gaps, &o.constant)?
        } else {
            c
        }
    };
    // EndValues: a value for the new times outside the data's time range
    if let (Some(k), Some((lo, hi)), false) = (&o.end_values, range, FILL.contains(&m.as_str())) {
        let gaps: Vec<bool> = nt.iter().map(|&x| x < lo || x > hi).collect();
        out = fill(name, "EndValues", out, unit, &gaps, k)?;
    }
    Ok((out, same))
}

/// A named aggregation over the rows `cells` of a column; missing values are skipped.
fn aggregate(name: &str, col: &Column, unit: Option<&crate::units::Unit>, cells: &[Vec<usize>], m: &str) -> Result<(Column, Option<crate::units::Unit>)> {
    let present = |b: &Vec<usize>| -> Vec<usize> { b.iter().copied().filter(|&i| !missing(col, i)).collect() };
    match m {
        "count" => return Ok((Column::Num(cells.iter().map(|b| present(b).len() as f64).collect()), None)),
        "firstvalue" | "lastvalue" => {
            let p: Vec<Option<usize>> = cells.iter().map(|b| { let p = present(b); if m == "firstvalue" { p.first().copied() } else { p.last().copied() } }).collect();
            return Ok((col.take_opt(&p), unit.cloned()));
        }
        _ => {}
    }
    let (v, kind) = match col {
        Column::Num(v) => (v, None),
        Column::Time(k, v) if matches!(m, "min" | "max" | "mean" | "median" | "mode") || (m == "sum" && *k == TimeKind::Duration) => (v, Some(*k)),
        _ => {
            return Err(Error::msg(format!("column `{name}` holds {} values, which \"{m}\" cannot combine", col.type_name())).hint("use \"firstvalue\", \"lastvalue\" or \"count\", a function handle, or remove the column first"));
        }
    };
    let f: fn(&[f64]) -> f64 = match m {
        "mean" => |v| if v.is_empty() { f64::NAN } else { stats::mean(v) },
        "sum" => |v| v.iter().sum(),
        "prod" => |v| v.iter().product(),
        "min" => |v| v.iter().copied().fold(f64::NAN, f64::min),
        "max" => |v| v.iter().copied().fold(f64::NAN, f64::max),
        "median" => |v| if v.is_empty() { f64::NAN } else { stats::median(v) },
        // the most frequent value, the smallest of a tie
        "mode" => |v| {
            let mut s = v.to_vec();
            s.sort_by(f64::total_cmp);
            let (mut best, mut n, mut k) = (f64::NAN, 0, 0);
            for i in 0..s.len() {
                k = if i > 0 && s[i] == s[i - 1] { k + 1 } else { 1 };
                if k > n {
                    (best, n) = (s[i], k);
                }
            }
            best
        },
        _ => unreachable!("a listed method"),
    };
    let vals: Vec<f64> = cells.iter().map(|b| f(&present(b).iter().map(|&i| v[i]).collect::<Vec<_>>())).collect();
    let u = match m {
        "prod" => None,
        "mode" => unit.cloned(),
        _ => unit.and_then(|u| summary_unit(u, m)),
    };
    Ok(match kind {
        Some(k) => (Column::Time(k, vals), None),
        None => (Column::Num(vals), u),
    })
}

/// The cells of `c` where `gaps` holds, filled with `k`: a number fills numeric columns (a
/// quantity converted to the column's unit), a text text columns; others stay as they are.
fn fill(name: &str, what: &str, c: Column, unit: Option<&crate::units::Unit>, gaps: &[bool], k: &Value) -> Result<Column> {
    let set = |v: &mut Vec<f64>, x: f64| gaps.iter().enumerate().filter(|(_, g)| **g).for_each(|(i, _)| v[i] = x);
    Ok(match c {
        Column::Num(mut v) => {
            if let Some(x) = number_for(name, what, unit, k)? {
                set(&mut v, x);
            }
            Column::Num(v)
        }
        Column::Str(mut v) => {
            if let (Ok(x), Err(_)) = (k.as_str(), k.as_scalar()) {
                gaps.iter().enumerate().filter(|(_, g)| **g).for_each(|(i, _)| v[i] = x.to_string());
            }
            Column::Str(v)
        }
        other => other,
    })
}

/// `t` at the new times `nt` (instants), with its time column in `zone`.
#[allow(clippy::too_many_arguments)]
fn retime_at(it: &mut Interpreter, t: &Table, tc: usize, ts: &[f64], nt: &[f64], last_width: f64, zone: Option<&Rc<Zone>>, o: &Opts) -> Result<Table> {
    let Column::Time(kind, _) = t.cols[tc] else { unreachable!("a time column") };
    let mut out = Table { description: t.description.clone(), user_data: t.user_data.clone(), dim_names: t.dim_names.clone(), row_times: t.row_times && tc == 0, ..Default::default() };
    for (c, name) in t.names.iter().enumerate() {
        let (col, unit) = if c == tc {
            let local = nt.iter().map(|&x| zone.map_or(x, |z| z.to_local(x))).collect();
            (Column::Time(kind, local), None)
        } else {
            resample(it, t, c, ts, nt, last_width, o)?
        };
        out.names.push(name.clone());
        out.cols.push(col);
        if let Some(u) = unit {
            out.units.insert(name.clone(), u);
        }
        if let Some(d) = t.descriptions.get(name) {
            out.descriptions.insert(name.clone(), d.clone());
        }
        // zoned datetime values in other columns keep their zone
        if let Some(z) = if c == tc { zone.cloned() } else { t.zones.get(name).cloned() } {
            out.zones.insert(name.clone(), z);
        }
    }
    Ok(out)
}

/// The new times as instants and the width of the last step.
fn new_times(times: &Times, kind: TimeKind, zone: Option<&Rc<Zone>>, all: &[&[f64]], o: &Opts, f: &str) -> Result<(Vec<f64>, f64)> {
    let sorted = |v: &[f64]| {
        let mut v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let gap = |v: &[f64]| if v.len() > 1 { v[v.len() - 1] - v[v.len() - 2] } else { 0.0 };
    let given = |v: Vec<f64>| {
        let w = gap(&v);
        (v, w)
    };
    Ok(match times {
        Times::At(v, z) => {
            if kind == TimeKind::Datetime && z.is_some() != zone.is_some() {
                return Err(zone_mismatch(f));
            }
            given(v.clone())
        }
        Times::Union => given(sorted(&all.concat())),
        Times::Intersection => {
            let sets: Vec<Vec<f64>> = all.iter().map(|v| sorted(v)).collect();
            given(sets[0].iter().copied().filter(|x| sets[1..].iter().all(|s| s.binary_search_by(|y| y.total_cmp(x)).is_ok())).collect())
        }
        Times::CommonRange => {
            let sets: Vec<Vec<f64>> = all.iter().map(|v| sorted(v)).collect();
            let lo = sets.iter().map(|s| s.first().copied().unwrap_or(f64::INFINITY)).fold(f64::NEG_INFINITY, f64::max);
            let hi = sets.iter().map(|s| s.last().copied().unwrap_or(f64::NEG_INFINITY)).fold(f64::INFINITY, f64::min);
            given(sorted(&all.concat()).into_iter().filter(|&x| x >= lo && x <= hi).collect())
        }
        Times::First => given(sorted(all[0])),
        Times::Last => given(sorted(all[all.len() - 1])),
        other => generate(other, kind, zone.map(|z| &**z), &all.concat(), o.aggregates())?,
    })
}

fn retime(it: &mut Interpreter, a: &[Value]) -> Result<Table> {
    let t = match a.first() {
        Some(Value::Table(t)) => t.clone(),
        Some(v) => return Err(Error::msg(format!("retime needs a table, got a {}", v.type_name()))),
        None => return Err(Error::msg("retime needs a table")),
    };
    let (times, o) = parse(a, 1, "retime", false)?;
    let tc = time_col(&t, o.time_var.as_deref(), "retime")?;
    let (kind, ts, zone) = instants(&t, tc);
    if let Times::At(_, Some(_)) = &times {
        if kind != TimeKind::Datetime {
            return Err(Error::msg("retime: the new times are datetimes but the row times are durations"));
        }
    }
    let (nt, w) = new_times(&times, kind, zone.as_ref(), &[&ts], &o, "retime")?;
    retime_at(it, &t, tc, &ts, &nt, w, zone.as_ref(), &o)
}

fn synchronize(it: &mut Interpreter, a: &[Value]) -> Result<Table> {
    let tables: Vec<Rc<Table>> = a.iter().map_while(|v| if let Value::Table(t) = v { Some(t.clone()) } else { None }).collect();
    if tables.len() < 2 {
        return Err(Error::msg("synchronize needs two or more tables with time columns").hint("synchronize(A, B) or synchronize(A, B, \"hourly\", \"mean\")"));
    }
    let (times, o) = parse(a, tables.len(), "synchronize", true)?;
    let mut cols = Vec::new();
    let mut inst = Vec::new();
    for t in &tables {
        let c = time_col(t, o.time_var.as_deref(), "synchronize")?;
        let (k, ts, z) = instants(t, c);
        cols.push(c);
        inst.push((k, ts, z));
    }
    let (kind, zone) = (inst[0].0, inst[0].2.clone());
    for (k, _, z) in &inst[1..] {
        if *k != kind {
            return Err(Error::msg(format!("synchronize: one table's times are {}s and another's {}s", kind.name(), k.name())));
        }
        if z.is_some() != zone.is_some() {
            return Err(zone_mismatch("synchronize"));
        }
    }
    let all: Vec<&[f64]> = inst.iter().map(|(_, ts, _)| ts.as_slice()).collect();
    let (nt, w) = new_times(&times, kind, zone.as_ref(), &all, &o, "synchronize")?;
    let mut parts = Vec::new();
    for (k, t) in tables.iter().enumerate() {
        parts.push(retime_at(it, t, cols[k], &inst[k].1, &nt, w, zone.as_ref(), &o)?);
    }
    // one time column (the first table's); a column name in several tables gets the name of
    // its table (the variable passed in), or its position, as a suffix: T_indoor, T_outdoor
    let tag = |k: usize| it.input_name(k).map(String::from).unwrap_or_else(|| (k + 1).to_string());
    let mut tags: Vec<String> = (0..tables.len()).map(tag).collect();
    // one table passed twice, synchronize(A, A): its columns are told apart by position
    let names = tags.clone();
    for (k, t) in tags.iter_mut().enumerate() {
        if names.iter().filter(|n| *n == t).count() > 1 {
            *t = (k + 1).to_string();
        }
    }
    let time_name = parts[0].names[cols[0]].clone();
    let count = |n: &str| parts.iter().enumerate().filter(|(k, p)| p.names.iter().enumerate().any(|(c, m)| c != cols[*k] && m == n)).count() + usize::from(n == time_name);
    let mut out = Table { names: vec![time_name.clone()], cols: vec![parts[0].cols[cols[0]].clone()], description: parts[0].description.clone(), user_data: parts[0].user_data.clone(), row_times: parts[0].row_times && cols[0] == 0, ..Default::default() };
    if let Some(z) = &zone {
        out.zones.insert(time_name.clone(), z.clone());
    }
    for (k, p) in parts.iter().enumerate() {
        for (c, name) in p.names.iter().enumerate() {
            if c == cols[k] {
                continue;
            }
            let new = if count(name) > 1 { format!("{name}_{}", tags[k]) } else { name.clone() };
            if out.names.contains(&new) {
                return Err(Error::msg(format!("synchronize: two columns would be named `{new}`")).hint("rename a column first with renamevars"));
            }
            out.names.push(new.clone());
            out.cols.push(p.cols[c].clone());
            if let Some(u) = p.units.get(name) {
                out.units.insert(new.clone(), u.clone());
            }
            if let Some(d) = p.descriptions.get(name) {
                out.descriptions.insert(new.clone(), d.clone());
            }
            if let Some(z) = p.zones.get(name) {
                out.zones.insert(new, z.clone());
            }
        }
    }
    Ok(out)
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "retime",
        "retime(T, newTimes, method) — a table with a datetime or duration column (its row times) at new times, as MATLAB's retime.
  newTimes: a sorted time vector; \"yearly\", \"quarterly\", \"monthly\", \"weekly\", \"daily\", \"hourly\", \"minutely\", \"secondly\";
  or \"regular\" with \"TimeStep\", minutes(15) or \"SampleRate\", 10 (Hz).
  Methods: default or fillwithmissing (rows at exactly those times), fillwithconstant (\"Constant\", c; 0 by default),
  previous, next, nearest; linear, spline, pchip, makima (extrapolating; \"EndValues\", c fills outside the data instead);
  or over each step: mean, sum, prod, min, max, median, mode, count, firstvalue, lastvalue, or a function handle such as @(x) max(x) - min(x).
  The named methods skip missing values. \"IncludedEdge\", \"right\" makes each new time a bin's right edge.
  \"TimeVariable\", \"t\" picks the time column (else the first one). Units stay with their columns; zoned datetimes are compared as instants.",
        |it, a, _| Ok(vec![Value::Table(Rc::new(retime(it, &a)?))]),
    );
    it.register(
        "synchronize",
        "synchronize(A, B, …, newTimes, method) — tables with time columns on common times, side by side, as MATLAB's synchronize.
  newTimes: \"union\" (the default), \"intersection\", \"commonrange\" (the union within the times all tables cover),
  \"first\", \"last\", a step name such as \"hourly\", \"regular\" with \"TimeStep\", or a time vector. Methods and options as in retime;
  the default fills with missing values. One time column (the first table's, in its time zone); a column name in several
  tables gets its table's variable name as a suffix: T_indoor, T_outdoor. Units stay with their columns.",
        |it, a, _| Ok(vec![Value::Table(Rc::new(synchronize(it, &a)?))]),
    );
}
