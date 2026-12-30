//! Calendar durations, as MATLAB's `calendarDuration`: lengths in months, days and time
//! whose length in seconds depends on where they start. `datetime(2024, 1, 31) +
//! calmonths(1)` is 2024-02-29 (the end of the month, not March 2), and `caldays(1)` keeps
//! the clock time across a change to daylight saving time, where `days(1)` is 24 hours.
//!
//! An array of them is an [`Object`] holding three matrices of one shape: months, days and
//! seconds (`calendarDuration(1, 2, 3)` is 14 months and 3 days). Added to a datetime, the
//! months come first, then the days, then the time, as in MATLAB. Limit: it cannot be a
//! table column or be concatenated.

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::time::{self, TimeKind, DAY};
use crate::value::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct CalDur {
    pub months: Matrix,
    pub days: Matrix,
    pub secs: Matrix,
}

impl CalDur {
    /// The parts of three matrices of one shape (a scalar is spread to the others' shape).
    fn new(months: Matrix, days: Matrix, secs: Matrix) -> Result<CalDur> {
        let zero = |m: &Matrix| m.map(|_| 0.0);
        let shape = [&months, &days, &secs].into_iter().find(|m| !m.is_scalar()).map(zero).unwrap_or_else(|| Matrix::scalar(0.0));
        let spread = |m: Matrix| shape.zip(&m, "calendarDuration", |_, x| x);
        Ok(CalDur { months: spread(months)?, days: spread(days)?, secs: spread(secs)? })
    }

    fn len(&self) -> usize {
        self.months.data.len()
    }

    fn get(&self, k: usize) -> (f64, f64, f64) {
        (self.months.data[k], self.days.data[k], self.secs.data[k])
    }

    fn map(&self, f: impl Fn(f64) -> f64) -> CalDur {
        CalDur { months: self.months.map(&f), days: self.days.map(&f), secs: self.secs.map(&f) }
    }

    fn zip(&self, o: &CalDur, f: fn(f64, f64) -> f64) -> Result<CalDur> {
        Ok(CalDur { months: self.months.zip(&o.months, "calendarDuration", f)?, days: self.days.zip(&o.days, "calendarDuration", f)?, secs: self.secs.zip(&o.secs, "calendarDuration", f)? })
    }

    /// One element as MATLAB shows it: `1y 2mo 3d 04:05:06`, `0d` for none.
    fn text(&self, k: usize) -> String {
        let (mo, d, s) = self.get(k);
        if mo.is_nan() || d.is_nan() || s.is_nan() {
            return "NaN".into();
        }
        let mut parts = Vec::new();
        let (y, m) = ((mo / 12.0).trunc(), mo % 12.0);
        if y != 0.0 {
            parts.push(format!("{y}y"));
        }
        if m != 0.0 {
            parts.push(format!("{m}mo"));
        }
        if d != 0.0 {
            parts.push(format!("{d}d"));
        }
        if s != 0.0 {
            parts.push(time::format_duration(s, s.fract() != 0.0));
        }
        if parts.is_empty() {
            "0d".into()
        } else {
            parts.join(" ")
        }
    }
}

impl Object for CalDur {
    fn class(&self) -> &'static str {
        "calendarDuration"
    }
    fn display(&self, name: &str) -> String {
        let (r, c) = (self.months.rows, self.months.cols);
        if r * c == 1 {
            return format!("{name} = {}\n", self.text(0));
        }
        let texts: Vec<String> = (0..self.len()).map(|k| self.text(k)).collect();
        let w = texts.iter().map(|t| t.chars().count()).max().unwrap_or(0);
        let mut out = format!("{name} = {r}×{c} calendarDuration\n\n");
        for i in 0..r {
            out.push_str("  ");
            for j in 0..c {
                out.push_str(&format!("  {:>w$}", texts[j * r + i]));
            }
            out.push('\n');
        }
        out
    }
    fn describe(&self) -> String {
        format!("{}×{} calendarDuration", self.months.rows, self.months.cols)
    }
    fn size(&self) -> (usize, usize) {
        (self.months.rows, self.months.cols)
    }
    fn index(&self, _it: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some((|| {
            let [k] = args.as_slice() else { return Err(Error::msg("index a calendarDuration array with one index, c(k)")) };
            let idx: Vec<usize> = match k {
                Value::Str(s) if s == ":" => (0..self.len()).collect(),
                v => v.to_matrix()?.data.iter().map(|&x| if x >= 1.0 && x.fract() == 0.0 && (x as usize) <= self.len() { Ok(x as usize - 1) } else { Err(Error::msg(format!("index {x} is outside the {} calendar durations", self.len()))) }).collect::<Result<_>>()?,
            };
            let pick = |m: &Matrix| Matrix::new(1, idx.len(), idx.iter().map(|&i| m.data[i]).collect());
            Ok(object_val(CalDur { months: pick(&self.months), days: pick(&self.days), secs: pick(&self.secs) }))
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// One calendar duration as a value.
pub fn value(months: f64, days: f64, secs: f64) -> Value {
    object_val(CalDur { months: Matrix::scalar(months), days: Matrix::scalar(days), secs: Matrix::scalar(secs) })
}

/// The calendar duration in `v`, if it holds one.
pub fn of(v: &Value) -> Option<CalDur> {
    object_ref::<CalDur>(v)
}

/// One calendar step `(months, days, seconds)` from a scalar calendar duration.
pub fn step(v: &Value) -> Option<(i64, i64, f64)> {
    let c = of(v)?;
    (c.len() == 1).then(|| (c.months.data[0] as i64, c.days.data[0] as i64, c.secs.data[0]))
}

/// A clock time (seconds since 1970) moved by months, then days, then seconds; a day past
/// the end of the new month is its last day (Jan 31 + 1 month = Feb 28 or 29).
pub fn shift(t: f64, months: f64, days: f64, secs: f64) -> f64 {
    if !(t.is_finite() && months.is_finite() && days.is_finite() && secs.is_finite()) {
        return f64::NAN;
    }
    let day = (t / DAY).floor();
    let tod = t - day * DAY;
    let (y, m, d) = time::civil_from_days(day as i64);
    let m0 = m - 1 + months as i64;
    let (ny, nm) = (y + m0.div_euclid(12), m0.rem_euclid(12) + 1);
    let last = time::days_from_civil(ny, nm + 1, 1) - time::days_from_civil(ny, nm, 1);
    let nd = time::days_from_civil(ny, nm, d.min(last)) + days as i64;
    nd as f64 * DAY + tod + secs
}

/// Datetimes moved by a calendar duration, through their clock times.
fn add_to(t: &time::TimeArray, c: &CalDur, sign: f64) -> Result<Value> {
    let local = t.local();
    let shape = local.zip(&c.months, "+", |_, _| 0.0)?;
    let at = |m: &Matrix, k: usize| if m.is_scalar() { m.data[0] } else { m.data[k] };
    let data = (0..shape.data.len())
        .map(|k| {
            let l = shift(at(&local, k), sign * at(&c.months, k), sign * at(&c.days, k), sign * at(&c.secs, k));
            match &t.zone {
                Some(z) if l.is_finite() => z.to_utc(l),
                _ => l,
            }
        })
        .collect();
    Ok(time::zoned(Matrix::new(shape.rows, shape.cols, data), t.zone.clone()))
}

fn whole(m: &Matrix, f: &str) -> Result<()> {
    if m.data.iter().any(|x| x.is_finite() && x.fract() != 0.0) {
        return Err(Error::msg(format!("{f} takes whole numbers")).hint("a calendar duration counts whole months and days; add hours(…) for parts of a day"));
    }
    Ok(())
}

/// Operators on calendar durations: with each other, with durations, with datetimes and
/// with numbers.
pub(crate) fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let (ca, cb) = (of(a), of(b));
    if ca.is_none() && cb.is_none() {
        return None;
    }
    Some((|| {
        let dur = |v: &Value| match v {
            Value::Time(t) if t.kind == TimeKind::Duration => Some(CalDur { months: t.secs.map(|_| 0.0), days: t.secs.map(|_| 0.0), secs: t.secs.clone() }),
            _ => None,
        };
        let neg = |c: &CalDur| c.map(|x| -x);
        match (op, &ca, &cb) {
            (BinOp::Add, Some(x), _) | (BinOp::Add, _, Some(x)) if matches!((a, b), (Value::Time(t), _) | (_, Value::Time(t)) if t.kind == TimeKind::Datetime) => {
                let t = match (a, b) {
                    (Value::Time(t), _) | (_, Value::Time(t)) => t,
                    _ => unreachable!(),
                };
                add_to(t, x, 1.0)
            }
            (BinOp::Sub, None, Some(y)) if matches!(a, Value::Time(t) if t.kind == TimeKind::Datetime) => match a {
                Value::Time(t) => add_to(t, y, -1.0),
                _ => unreachable!(),
            },
            (BinOp::Add | BinOp::Sub, _, _) => {
                let x = ca.clone().or_else(|| dur(a)).ok_or_else(|| Error::msg(format!("cannot add a {} and a calendarDuration", a.type_name())))?;
                let y = cb.clone().or_else(|| dur(b)).ok_or_else(|| Error::msg(format!("cannot add a calendarDuration and a {}", b.type_name())))?;
                let y = if op == BinOp::Sub { neg(&y) } else { y };
                Ok(object_val(x.zip(&y, |p, q| p + q)?))
            }
            (BinOp::ElMul | BinOp::MatMul, Some(x), None) | (BinOp::ElMul | BinOp::MatMul, None, Some(x)) => {
                let n = if ca.is_some() { b } else { a }.to_matrix().map_err(|_| Error::msg("a calendarDuration is multiplied by a number"))?;
                whole(&n, "a calendarDuration times a number")?;
                let ones = n.map(|_| 1.0);
                let spread = CalDur::new(x.months.zip(&ones, "*", |p, _| p)?, x.days.zip(&ones, "*", |p, _| p)?, x.secs.zip(&ones, "*", |p, _| p)?)?;
                Ok(object_val(CalDur { months: spread.months.zip(&n, "*", |p, q| p * q)?, days: spread.days.zip(&n, "*", |p, q| p * q)?, secs: spread.secs.zip(&n, "*", |p, q| p * q)? }))
            }
            (BinOp::Eq | BinOp::Ne, Some(x), Some(y)) => {
                let eq = |p: f64, q: f64| (p == q) as u8 as f64;
                let m = x.months.zip(&y.months, "==", eq)?.zip(&x.days.zip(&y.days, "==", eq)?, "==", |p, q| p * q)?.zip(&x.secs.zip(&y.secs, "==", eq)?, "==", |p, q| p * q)?;
                Ok(Value::Bool(if op == BinOp::Eq { m } else { m.map(|v| 1.0 - v) }))
            }
            _ => Err(Error::msg("this operator is not defined for calendar durations")
                .hint("add them to datetimes, add or subtract them, or multiply them by a whole number; they have no fixed length to compare")),
        }
    })())
}

/// `c'`
pub(crate) fn transpose(v: &Value) -> Option<Value> {
    of(v).map(|c| object_val(CalDur { months: c.months.transpose(), days: c.days.transpose(), secs: c.secs.transpose() }))
}

/// `-c`
pub(crate) fn negate(v: &Value) -> Option<Value> {
    of(v).map(|c| object_val(c.map(|x| -x)))
}

pub fn register(it: &mut Interpreter) {
    // (name, months per unit, days per unit)
    for (name, mo, d, doc) in [
        ("calyears", 12.0, 0.0, "calyears(n) — n calendar years: datetime(2024, 2, 29) + calyears(1) is 2025-02-28; calyears(c) — the whole years of a calendar duration"),
        ("calquarters", 3.0, 0.0, "calquarters(n) — n calendar quarters (3 months each); calquarters(c) — the whole quarters of a calendar duration"),
        ("calmonths", 1.0, 0.0, "calmonths(n) — n calendar months: datetime(2024, 1, 31) + calmonths(1) is 2024-02-29 (the end of the month);\n  t0 + calmonths(0:11) — the same day each month; calmonths(c) — the months of a calendar duration"),
        ("calweeks", 0.0, 7.0, "calweeks(n) — n calendar weeks (7 calendar days each); calweeks(c) — the whole weeks of a calendar duration"),
        ("caldays", 0.0, 1.0, "caldays(n) — n calendar days: the same clock time n days later, also across a change to daylight saving time\n  (days(n) is n × 24 hours); caldays(c) — the days of a calendar duration"),
    ] {
        it.register(name, doc, move |_, a, _| {
            let [x] = a.as_slice() else { return Err(Error::msg(format!("{name} takes one argument"))) };
            if let Some(c) = of(x) {
                // the count of this unit in the calendar duration
                let per = if mo > 0.0 { mo } else { d };
                let m = if mo > 0.0 { &c.months } else { &c.days };
                return Ok(vec![Value::Num(m.map(|v| (v / per).trunc()))]);
            }
            let n = x.to_matrix().map_err(|_| Error::msg(format!("{name} needs a number of {}", &name[3..])))?;
            whole(&n, name)?;
            Ok(vec![object_val(CalDur { months: n.map(|v| v * mo), days: n.map(|v| v * d), secs: n.map(|_| 0.0) })])
        });
    }
    it.register(
        "calendarDuration",
        "calendarDuration(y, mo, d) / calendarDuration(y, mo, d, h, mi, s) / calendarDuration(y, mo, d, t) — calendar durations from\n  years, months, days and a time of day (numbers or a duration t); calendarDuration(1, 2, 3) is 1y 2mo 3d",
        |_, a, _| {
            let num = |k: usize| -> Result<Matrix> { a[k].to_matrix().map_err(|_| Error::msg("calendarDuration takes numbers")) };
            if !matches!(a.len(), 3 | 4 | 6) {
                return Err(Error::msg("calendarDuration takes (y, mo, d), (y, mo, d, t) or (y, mo, d, h, mi, s)"));
            }
            let (y, mo, d) = (num(0)?, num(1)?, num(2)?);
            for m in [&y, &mo, &d] {
                whole(m, "calendarDuration")?;
            }
            let secs = match a.len() {
                3 => Matrix::scalar(0.0),
                4 => match &a[3] {
                    Value::Time(t) if t.kind == TimeKind::Duration => t.secs.clone(),
                    _ => return Err(Error::msg("the fourth argument of calendarDuration is a duration, e.g. hours(6)")),
                },
                _ => {
                    let (h, mi, s) = (num(3)?, num(4)?, num(5)?);
                    h.zip(&mi, "calendarDuration", |p, q| p * 3600.0 + q * 60.0)?.zip(&s, "calendarDuration", |p, q| p + q)?
                }
            };
            let months = y.zip(&mo, "calendarDuration", |p, q| p * 12.0 + q)?;
            Ok(vec![object_val(CalDur::new(months, d, secs)?)])
        },
    );
    it.register("iscalendarduration", "iscalendarduration(x) — true for a calendar duration (calmonths(1), calendarDuration(0, 1, 0))", |_, a, _| {
        Ok(vec![Value::boolean(a.first().is_some_and(|v| of(v).is_some()))])
    });
}
