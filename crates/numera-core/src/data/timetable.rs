//! Tables over time: `retime` and `synchronize`, for a table with a datetime or duration
//! column (the first one, or the `"TimeVariable"` option) standing for MATLAB's row times.
//!
//! New times are a vector of times, a regular step (`"hourly"`, `"daily"`, … from the start
//! of the hour, day, … of the first time), or `"regular"` with a `"TimeStep"` duration. Each
//! other column is filled at the new times by a method: `fillwithmissing` (rows at exactly
//! that time), `fillwithconstant` (with `"Constant"`), `previous`, `next`, `nearest` and
//! `linear` (numbers and times only; missing outside the data), or aggregated over the bin
//! from each new time to the next (the last bin as wide as the one before): `mean`, `sum`,
//! `min`, `max`, `median`, `count`, `firstvalue`, `lastvalue`. Units stay with their columns:
//! interpolation and `mean`, `min`, `max`, `median` keep them, `sum` too (not for °C),
//! `count` has none.

use super::{stats, summary_unit, Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::time::{TimeKind, DAY};
use crate::value::Value;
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

const METHODS: &[&str] = &[
    "fillwithmissing", "fillwithconstant", "previous", "next", "nearest", "linear", "mean", "sum", "min", "max", "median", "count", "firstvalue", "lastvalue",
];

/// The new times: an explicit vector, or what to generate from the data.
enum Times {
    At(Vec<f64>),
    Step(&'static str),
    Every(f64),
    /// `synchronize` only: from the times of both tables.
    Union,
    Intersection,
    First,
    Last,
}

struct Opts {
    method: String,
    constant: Option<Value>,
    time_var: Option<String>,
    step: Option<f64>,
}

/// The index of the time column: the `"TimeVariable"` one, or the first datetime or duration.
fn time_col(t: &Table, name: Option<&str>, f: &str) -> Result<usize> {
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

fn times_of(t: &Table, c: usize) -> (TimeKind, &[f64]) {
    match &t.cols[c] {
        Column::Time(k, v) => (*k, v),
        _ => unreachable!("a time column"),
    }
}

/// Parse `newTimes, method, options…` from `a[from..]`.
fn parse(a: &[Value], from: usize, f: &str, sync: bool) -> Result<(Times, Opts)> {
    let mut opts = Opts { method: "fillwithmissing".into(), constant: None, time_var: None, step: None };
    let mut i = from;
    let times = match a.get(i) {
        None if sync => Times::Union,
        None => return Err(Error::msg(format!("{f} needs the new times")).hint("e.g. retime(T, \"hourly\", \"mean\") or retime(T, newTimes, \"linear\")")),
        Some(Value::Time(tm)) => {
            i += 1;
            Times::At(tm.local().data.clone())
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
                    "first" if sync => Times::First,
                    "last" if sync => Times::Last,
                    _ => {
                        let names: Vec<&str> = STEPS.iter().map(|s| s.0).collect();
                        let more = if sync { ", union, intersection, first, last" } else { "" };
                        return Err(Error::msg(format!("{f}: unknown new times \"{s}\"")).hint(format!("use a time vector, regular with \"TimeStep\", {}{more}", names.join(", "))));
                    }
                }
            }
        }
    };
    if let Some(m) = a.get(i).and_then(|v| v.as_str().ok()).map(|s| s.trim().to_lowercase()).filter(|s| METHODS.contains(&s.as_str())) {
        opts.method = m;
        i += 1;
    }
    while i < a.len() {
        let name = a[i].as_str().map(|s| s.trim().to_lowercase()).map_err(|_| Error::msg(format!("{f}: expected a method or an option name, got a {}", a[i].type_name())))?;
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("{f}: \"{name}\" needs a value")))?;
        match name.as_str() {
            "constant" => opts.constant = Some(v.clone()),
            "timevariable" => opts.time_var = Some(v.as_str()?.to_string()),
            "timestep" => match v {
                Value::Time(tm) if tm.kind == TimeKind::Duration && tm.secs.data.len() == 1 && tm.secs.data[0] > 0.0 => opts.step = Some(tm.secs.data[0]),
                _ => return Err(Error::msg(format!("{f}: \"TimeStep\" takes a positive duration")).hint("e.g. minutes(15)")),
            },
            m if METHODS.contains(&m) => return Err(Error::msg(format!("{f}: the method \"{m}\" comes right after the new times"))),
            other => {
                return Err(Error::msg(format!("{f}: unknown option \"{other}\"")).hint(format!("the methods are {}; the options Constant, TimeStep, TimeVariable", METHODS.join(", "))));
            }
        }
        i += 2;
    }
    let times = match times {
        Times::Every(_) => Times::Every(opts.step.ok_or_else(|| Error::msg(format!("{f}: \"regular\" needs a \"TimeStep\"")).hint("e.g. retime(T, \"regular\", \"mean\", \"TimeStep\", minutes(15))"))?),
        t => t,
    };
    if opts.method == "fillwithconstant" && opts.constant.is_none() {
        return Err(Error::msg(format!("{f}: \"fillwithconstant\" needs a \"Constant\"")));
    }
    Ok((times, opts))
}

/// The start of the next calendar `unit` after `s`.
fn next_start(s: f64, unit: &str, kind: TimeKind) -> f64 {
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
    let fixed = matches!(unit, "week" | "day" | "hour" | "minute" | "second") || kind == TimeKind::Duration;
    if fixed {
        // durations: the width bin_start uses
        let w = if kind == TimeKind::Duration {
            match unit {
                "year" => crate::time::YEAR,
                "quarter" => crate::time::YEAR / 4.0,
                "month" => crate::time::YEAR / 12.0,
                _ => longest,
            }
        } else {
            longest
        };
        s + w
    } else {
        crate::time::bin_start(s + longest, unit, kind)
    }
}

/// The new times for one table's times.
fn generate(times: &Times, kind: TimeKind, data: &[f64]) -> Result<Vec<f64>> {
    let finite = data.iter().copied().filter(|x| x.is_finite());
    let (lo, hi) = finite.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    if lo > hi {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut push = |x: f64| -> Result<()> {
        if out.len() >= 10_000_000 {
            return Err(Error::msg("the new times would be more than 10 million rows").hint("choose a longer step"));
        }
        out.push(x);
        Ok(())
    };
    match times {
        Times::Step(unit) => {
            let mut s = crate::time::bin_start(lo, unit, kind);
            while s <= hi {
                push(s)?;
                s = next_start(s, unit, kind);
            }
        }
        Times::Every(dt) => {
            let mut k = 0.0;
            while lo + k * dt <= hi + 1e-9 * dt {
                push(lo + k * dt)?;
                k += 1.0;
            }
        }
        _ => unreachable!("explicit or from both tables"),
    }
    Ok(out)
}

/// Fill or aggregate column `col` (times `ts`) at the new times `nt` by `o.method`.
fn resample(name: &str, col: &Column, unit: Option<&crate::units::Unit>, ts: &[f64], nt: &[f64], o: &Opts) -> Result<Column> {
    // the data rows in time order
    let mut order: Vec<usize> = (0..ts.len()).filter(|&i| ts[i].is_finite()).collect();
    order.sort_by(|&a, &b| ts[a].total_cmp(&ts[b]));
    let st: Vec<f64> = order.iter().map(|&i| ts[i]).collect();
    // the first sorted position with time >= x
    let lower = |x: f64| st.partition_point(|&s| s < x);
    let m = o.method.as_str();
    let picks: Option<Vec<Option<usize>>> = match m {
        "fillwithmissing" | "fillwithconstant" => Some(nt.iter().map(|&x| { let k = lower(x); (k < st.len() && st[k] == x).then(|| order[k]) }).collect()),
        "previous" => Some(nt.iter().map(|&x| { let k = st.partition_point(|&s| s <= x); (k > 0).then(|| order[k - 1]) }).collect()),
        "next" => Some(nt.iter().map(|&x| { let k = lower(x); (k < st.len()).then(|| order[k]) }).collect()),
        "nearest" => Some(
            nt.iter()
                .map(|&x| {
                    let k = lower(x);
                    match (k.checked_sub(1), (k < st.len()).then_some(k)) {
                        (Some(a), Some(b)) => Some(order[if x - st[a] <= st[b] - x { a } else { b }]),
                        (Some(a), None) => Some(order[a]),
                        (None, Some(b)) => Some(order[b]),
                        (None, None) => None,
                    }
                })
                .collect(),
        ),
        _ => None,
    };
    if let Some(p) = picks {
        let mut c = col.take_opt(&p);
        if m == "fillwithconstant" {
            let k = o.constant.as_ref().expect("checked");
            c = fill(name, c, unit, &p, k)?;
        }
        return Ok(c);
    }
    if m == "linear" {
        let lin = |v: &[f64]| -> Vec<f64> {
            nt.iter()
                .map(|&x| {
                    let k = lower(x);
                    if k < st.len() && st[k] == x {
                        return v[order[k]];
                    }
                    if k == 0 || k >= st.len() {
                        return f64::NAN;
                    }
                    let (a, b) = (order[k - 1], order[k]);
                    v[a] + (v[b] - v[a]) * (x - ts[a]) / (ts[b] - ts[a])
                })
                .collect()
        };
        return match col {
            Column::Num(v) => Ok(Column::Num(lin(v))),
            Column::Time(k, v) => Ok(Column::Time(*k, lin(v))),
            Column::Complex(re, im) => Ok(Column::Complex(lin(re), lin(im))),
            Column::Str(_) => Err(Error::msg(format!("column `{name}` holds text, which cannot be interpolated")).hint("use \"previous\", \"next\" or \"nearest\", or remove the column first")),
        };
    }
    // aggregation over bins [nt[k], nt[k+1]); the last bin as wide as the one before
    let bins: Vec<Vec<usize>> = (0..nt.len())
        .map(|k| {
            let end = match nt.get(k + 1) {
                Some(&e) => e,
                None if k > 0 => nt[k] + (nt[k] - nt[k - 1]),
                None => f64::INFINITY,
            };
            let (a, b) = (lower(nt[k]), lower(end));
            order[a..b.max(a)].to_vec()
        })
        .collect();
    match m {
        "firstvalue" => return Ok(col.take_opt(&bins.iter().map(|b| b.first().copied()).collect::<Vec<_>>())),
        "lastvalue" => return Ok(col.take_opt(&bins.iter().map(|b| b.last().copied()).collect::<Vec<_>>())),
        _ => {}
    }
    let Column::Num(v) = col else {
        if m == "count" {
            let missing = |i: usize| match col {
                Column::Str(s) => s[i].is_empty(),
                Column::Time(_, x) => x[i].is_nan(),
                Column::Complex(re, _) => re[i].is_nan(),
                Column::Num(_) => unreachable!(),
            };
            return Ok(Column::Num(bins.iter().map(|b| b.iter().filter(|&&i| !missing(i)).count() as f64).collect()));
        }
        return Err(Error::msg(format!("column `{name}` holds {} values, which \"{m}\" cannot combine", col.type_name())).hint("use \"firstvalue\", \"lastvalue\" or \"count\", or remove the column first"));
    };
    let f: fn(&[f64]) -> f64 = match m {
        "mean" => stats::mean,
        "sum" => |v| v.iter().sum(),
        "min" => |v| v.iter().copied().fold(f64::NAN, f64::min),
        "max" => |v| v.iter().copied().fold(f64::NAN, f64::max),
        "median" => stats::median,
        "count" => |v| v.len() as f64,
        _ => unreachable!("a listed method"),
    };
    Ok(Column::Num(
        bins.iter()
            .map(|b| {
                let vals: Vec<f64> = b.iter().map(|&i| v[i]).filter(|x| !x.is_nan()).collect();
                if vals.is_empty() && m != "count" && m != "sum" { f64::NAN } else { f(&vals) }
            })
            .collect(),
    ))
}

/// The missing cells (no pick) of `c` filled with `k`: a number fills numeric columns (a
/// quantity converted to the column's unit), a text text columns; other columns stay missing.
fn fill(name: &str, c: Column, unit: Option<&crate::units::Unit>, picks: &[Option<usize>], k: &Value) -> Result<Column> {
    Ok(match c {
        Column::Num(mut v) => {
            let x = match (k, unit) {
                (Value::Quantity(q), Some(u)) if q.value.data.len() == 1 => q.in_unit(u).map_err(|e| Error::msg(format!("the \"Constant\" for column `{name}`: {}", e.message)))?.data[0],
                (Value::Quantity(q), None) => return Err(Error::msg(format!("the \"Constant\" is in {} but column `{name}` has no unit", q.unit.text()))),
                (k, _) => match k.as_scalar() {
                    Ok(x) => x,
                    Err(_) => return Ok(Column::Num(v)),
                },
            };
            for (i, p) in picks.iter().enumerate() {
                if p.is_none() {
                    v[i] = x;
                }
            }
            Column::Num(v)
        }
        Column::Str(mut v) => {
            let Ok(x) = k.as_str().map(str::to_string) else { return Ok(Column::Str(v)) };
            for (i, p) in picks.iter().enumerate() {
                if p.is_none() {
                    v[i] = x.clone();
                }
            }
            Column::Str(v)
        }
        other => other,
    })
}

/// The unit of a resampled column.
fn unit_after(t: &Table, name: &str, method: &str) -> Option<crate::units::Unit> {
    let u = t.unit(name)?;
    match method {
        "count" => None,
        "sum" | "mean" | "min" | "max" | "median" => summary_unit(u, method),
        _ => Some(u.clone()),
    }
}

/// `t` at the new times `nt`: the time column holds them, the others are resampled.
fn retime_at(t: &Table, tc: usize, nt: &[f64], o: &Opts) -> Result<Table> {
    let (kind, ts) = times_of(t, tc);
    let mut out = Table { names: Vec::new(), cols: Vec::new(), description: t.description.clone(), user_data: t.user_data.clone(), ..Default::default() };
    for (c, name) in t.names.iter().enumerate() {
        let col = if c == tc { Column::Time(kind, nt.to_vec()) } else { resample(name, &t.cols[c], t.unit(name), ts, nt, o)? };
        out.names.push(name.clone());
        out.cols.push(col);
        if c != tc {
            if let Some(u) = unit_after(t, name, &o.method) {
                out.units.insert(name.clone(), u);
            }
        }
        if let Some(d) = t.descriptions.get(name) {
            out.descriptions.insert(name.clone(), d.clone());
        }
    }
    Ok(out)
}

fn table_arg(a: &[Value], i: usize, f: &str) -> Result<Rc<Table>> {
    match a.get(i) {
        Some(Value::Table(t)) => Ok(t.clone()),
        Some(v) => Err(Error::msg(format!("{f} needs a table, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("{f} needs a table"))),
    }
}

fn retime(a: &[Value]) -> Result<Table> {
    let t = table_arg(a, 0, "retime")?;
    let (times, o) = parse(a, 1, "retime", false)?;
    let tc = time_col(&t, o.time_var.as_deref(), "retime")?;
    let (kind, ts) = times_of(&t, tc);
    let nt = match &times {
        Times::At(v) => v.clone(),
        other => generate(other, kind, ts)?,
    };
    retime_at(&t, tc, &nt, &o)
}

fn synchronize(a: &[Value]) -> Result<Table> {
    let (ta, tb) = (table_arg(a, 0, "synchronize")?, table_arg(a, 1, "synchronize")?);
    let (times, o) = parse(a, 2, "synchronize", true)?;
    let (ca, cb) = (time_col(&ta, o.time_var.as_deref(), "synchronize")?, time_col(&tb, o.time_var.as_deref(), "synchronize")?);
    let ((ka, xa), (kb, xb)) = (times_of(&ta, ca), times_of(&tb, cb));
    if ka != kb {
        return Err(Error::msg(format!("synchronize: one table's times are {}s and the other's {}s", ka.name(), kb.name())));
    }
    let sorted = |v: &[f64]| {
        let mut v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let nt = match &times {
        Times::At(v) => v.clone(),
        Times::Union => sorted(&[xa, xb].concat()),
        Times::Intersection => {
            let b = sorted(xb);
            sorted(xa).into_iter().filter(|x| b.binary_search_by(|y| y.total_cmp(x)).is_ok()).collect()
        }
        Times::First => sorted(xa),
        Times::Last => sorted(xb),
        other => generate(other, ka, &[xa, xb].concat())?,
    };
    let (ra, rb) = (retime_at(&ta, ca, &nt, &o)?, retime_at(&tb, cb, &nt, &o)?);
    // one time column (the first table's), then the other columns of each; a name in both
    // gets _1 and _2
    let others_b: Vec<usize> = (0..rb.ncols()).filter(|&c| c != cb).collect();
    let mut out = ra.clone();
    for &c in &others_b {
        let name = rb.names[c].clone();
        let mut new = name.clone();
        if out.names.contains(&name) {
            if let Some(i) = out.names.iter().position(|n| *n == name).filter(|&i| i != ca) {
                out.rename_col(i, &format!("{name}_1"))?;
            }
            new = format!("{name}_2");
        }
        out.set_column(&new, rb.cols[c].clone())?;
        if let Some(u) = rb.units.get(&name) {
            out.units.insert(new.clone(), u.clone());
        }
        if let Some(d) = rb.descriptions.get(&name) {
            out.descriptions.insert(new, d.clone());
        }
    }
    Ok(out)
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "retime",
        "retime(T, newTimes, method) — a table with a datetime or duration column (its row times) at new times.\n  newTimes: a time vector; \"yearly\", \"quarterly\", \"monthly\", \"weekly\", \"daily\", \"hourly\", \"minutely\", \"secondly\";\n  or \"regular\" with \"TimeStep\", minutes(15). Methods: fillwithmissing (the default), fillwithconstant (with \"Constant\", c),\n  previous, next, nearest, linear (missing outside the data), or over each step: mean, sum, min, max, median, count,\n  firstvalue, lastvalue. \"TimeVariable\", \"t\" picks the time column (else the first one). Units stay with their columns.",
        |_, a, _| Ok(vec![Value::Table(Rc::new(retime(&a)?))]),
    );
    it.register(
        "synchronize",
        "synchronize(A, B, newTimes, method) — two tables with time columns on common times, side by side: newTimes \"union\"\n  (the default), \"intersection\", \"first\", \"last\", a step name or a time vector; the methods as in retime.\n  One time column (A's); a column name in both gets _1 and _2. Units stay with their columns.",
        |_, a, _| Ok(vec![Value::Table(Rc::new(synchronize(&a)?))]),
    );
}
