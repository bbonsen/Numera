//! Calendar durations, as MATLAB's `calendarDuration`: lengths in months, days and time
//! whose length in seconds depends on where they start. `datetime(2024, 1, 31) +
//! calmonths(1)` is 2024-02-29 (the end of the month, not March 2), and `caldays(1)` keeps
//! the clock time across a change to daylight saving time, where `days(1)` is 24 hours.
//!
//! An array of them is an [`Object`] holding three matrices of one shape: months, days and
//! seconds (`calendarDuration(1, 2, 3)` is 14 months and 3 days). Added to a datetime, the
//! months come first, then the days, then the time, as in MATLAB.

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
            parts.push(time_text(s));
        }
        if parts.is_empty() {
            "0d".into()
        } else {
            parts.join(" ")
        }
    }
}

/// `[a, b; c, d]` with a calendar duration among the values; durations join as their time.
pub(crate) fn concat(vals: &[Vec<Value>]) -> Option<Result<Value>> {
    if !vals.iter().flatten().any(|v| of(v).is_some()) {
        return None;
    }
    Some((|| {
        let mut rows: [Vec<Matrix>; 3] = Default::default();
        for row in vals {
            let mut parts: [Vec<Matrix>; 3] = Default::default();
            for v in row {
                let c = match v {
                    Value::Num(m) if m.is_empty() => continue,
                    Value::Time(t) if t.kind == TimeKind::Duration => CalDur { months: t.secs.map(|_| 0.0), days: t.secs.map(|_| 0.0), secs: t.secs.clone() },
                    v => of(v).ok_or_else(|| Error::msg(format!("a calendarDuration is joined with calendar durations or durations, not a {}", v.type_name())).hint("turn numbers into calendar durations with caldays(x), calmonths(x), …"))?,
                };
                parts[0].push(c.months);
                parts[1].push(c.days);
                parts[2].push(c.secs);
            }
            for k in 0..3 {
                if !parts[k].is_empty() {
                    rows[k].push(crate::interp::hcat(&parts[k])?);
                }
            }
        }
        let join = |mut r: Vec<Matrix>| if r.len() == 1 { Ok(r.pop().expect("one row")) } else { crate::interp::vcat(&r) };
        let [m, d, s] = rows;
        Ok(object_val(CalDur { months: join(m)?, days: join(d)?, secs: join(s)? }))
    })())
}

/// A time part as `hh:mm:ss`, with as many decimals as it needs (up to 9), so the text reads
/// back exactly (a table column holds this text).
fn time_text(s: f64) -> String {
    if s.fract() == 0.0 || !s.is_finite() {
        return time::format_duration(s, false);
    }
    let sign = if s < 0.0 { "-" } else { "" };
    let mut whole = s.abs().trunc();
    let mut frac = format!("{:.9}", s.abs() - whole);
    if frac.starts_with('1') {
        whole += 1.0;
        frac = "0.0".into();
    }
    let frac = frac[1..].trim_end_matches('0').trim_end_matches('.').to_string();
    format!("{sign}{}{frac}", time::format_duration(whole, false))
}

/// Whether a column of text reads as calendar durations, as Numera writes them to a file
/// (`1mo`, `10d`, `1y 2mo 3d 06:00:00`): every cell reads as one or is empty or NaN, and at
/// least one has a calendar unit. Their canonical text if so.
pub fn column_from_text(cells: &[String]) -> Option<Vec<String>> {
    let unit = |s: &str| s.split_whitespace().any(|p| p.ends_with(['y', 'q', 'w', 'd']) || p.ends_with("mo"));
    if !cells.iter().any(|c| unit(c.trim()) && parse(c).is_some()) || !cells.iter().all(|c| parse(c).is_some()) {
        return None;
    }
    let v = from_texts(cells).ok()?;
    texts(&v)
}

/// One calendar duration from its text (`1y 2mo 3d 04:05:06.5`, `0d`, `NaN`).
fn parse(text: &str) -> Option<(f64, f64, f64)> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("nan") || text.is_empty() {
        return Some((f64::NAN, f64::NAN, f64::NAN));
    }
    let (mut mo, mut d, mut secs) = (0.0, 0.0, 0.0);
    for part in text.split_whitespace() {
        if let Some(n) = part.strip_suffix("mo") {
            mo += n.parse::<f64>().ok()?;
        } else if let Some(n) = part.strip_suffix('y') {
            mo += 12.0 * n.parse::<f64>().ok()?;
        } else if let Some(n) = part.strip_suffix('q') {
            mo += 3.0 * n.parse::<f64>().ok()?;
        } else if let Some(n) = part.strip_suffix('w') {
            d += 7.0 * n.parse::<f64>().ok()?;
        } else if let Some(n) = part.strip_suffix('d') {
            d += n.parse::<f64>().ok()?;
        } else if part.contains(':') {
            let (sign, body) = part.strip_prefix('-').map_or((1.0, part), |b| (-1.0, b));
            let f: Vec<f64> = body.split(':').map(|x| x.parse::<f64>().ok()).collect::<Option<_>>()?;
            let [h, m, sec] = f.as_slice() else { return None };
            secs += sign * (h * 3600.0 + m * 60.0 + sec);
        } else {
            return None;
        }
    }
    Some((mo, d, secs))
}

/// The text of each calendar duration, as a table column holds them.
pub fn texts(v: &Value) -> Option<Vec<String>> {
    let c = of(v)?;
    Some((0..c.len()).map(|k| c.text(k)).collect())
}

/// A column of calendar durations from a table column's text.
pub fn from_texts(texts: &[String]) -> Result<Value> {
    let mut parts = (Vec::new(), Vec::new(), Vec::new());
    for t in texts {
        let (m, d, s) = parse(t).ok_or_else(|| Error::msg(format!("\"{t}\" is not a calendar duration")).hint("write them as 1y 2mo 3d 04:05:06"))?;
        parts.0.push(m);
        parts.1.push(d);
        parts.2.push(s);
    }
    Ok(object_val(CalDur { months: Matrix::col_vec(parts.0), days: Matrix::col_vec(parts.1), secs: Matrix::col_vec(parts.2) }))
}

/// The calendar duration from clock time `a` to `b` in the units `parts` (months: 1 per month
/// counted, days, time), so that `a` moved by it is `b` where the calendar allows.
fn between_one(a: f64, b: f64, units: &Units) -> (f64, f64, f64) {
    if !(a.is_finite() && b.is_finite()) {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let sign = if b < a { -1.0 } else { 1.0 };
    let past = |t: f64| if sign > 0.0 { t > b } else { t < b };
    let mut months = 0.0;
    if units.month_step > 0.0 {
        let step = sign * units.month_step;
        // about right, then step by step
        let mut m = ((b - a).abs() / (31.0 * DAY) / units.month_step).trunc() * step;
        if past(shift(a, m, 0.0, 0.0)) {
            m = 0.0;
        }
        while !past(shift(a, m + step, 0.0, 0.0)) {
            m += step;
        }
        months = m;
    }
    let mut days = 0.0;
    if units.day_step > 0.0 {
        let step = sign * units.day_step;
        let mut d = ((b - shift(a, months, 0.0, 0.0)) / DAY / units.day_step).trunc() * units.day_step;
        while past(shift(a, months, d, 0.0)) {
            d -= step;
        }
        while !past(shift(a, months, d + step, 0.0)) {
            d += step;
        }
        days = d;
    }
    let secs = if units.time { b - shift(a, months, days, 0.0) } else { 0.0 };
    (months, days, secs)
}

/// The units `between` and `caldiff` count in: the largest month and day steps and whether
/// the time is kept.
struct Units {
    month_step: f64,
    day_step: f64,
    time: bool,
}

fn units(v: Option<&Value>, f: &str) -> Result<Units> {
    let names: Vec<String> = match v {
        None => vec!["years".into(), "months".into(), "days".into(), "time".into()],
        Some(Value::Str(s)) | Some(Value::Char(s)) => vec![s.clone()],
        Some(Value::Strs(a)) => a.data.clone(),
        Some(Value::Cell(c)) => c.data.iter().map(|x| x.text().map(String::from)).collect::<Option<_>>().ok_or_else(|| Error::msg(format!("{f}: the units are text")))?,
        Some(other) => return Err(Error::msg(format!("{f}: the units are text, not a {}", other.type_name()))),
    };
    let mut u = Units { month_step: 0.0, day_step: 0.0, time: false };
    for n in names {
        match n.to_lowercase().as_str() {
            // the smallest month unit counts; years and quarters only add when alone
            "years" | "year" => u.month_step = if u.month_step == 0.0 { 12.0 } else { u.month_step.min(12.0) },
            "quarters" | "quarter" => u.month_step = if u.month_step == 0.0 { 3.0 } else { u.month_step.min(3.0) },
            "months" | "month" => u.month_step = 1.0,
            "weeks" | "week" => u.day_step = if u.day_step == 0.0 { 7.0 } else { u.day_step.min(7.0) },
            "days" | "day" => u.day_step = 1.0,
            "time" => u.time = true,
            other => return Err(Error::msg(format!("{f}: unknown unit \"{other}\"")).hint("the units are years, quarters, months, weeks, days and time")),
        }
    }
    Ok(u)
}

fn datetimes(v: &Value, f: &str) -> Result<std::rc::Rc<time::TimeArray>> {
    match v {
        Value::Time(t) if t.kind == TimeKind::Datetime => Ok(t.clone()),
        other => Err(Error::msg(format!("{f} needs datetimes, not a {}", other.type_name()))),
    }
}

/// `between(t1, t2)` / `between(t1, t2, units)`.
fn between(a: &[Value]) -> Result<Value> {
    let (Some(x), Some(y)) = (a.first(), a.get(1)) else { return Err(Error::msg("between needs two datetimes, between(t1, t2)")) };
    let (x, y) = (datetimes(x, "between")?, datetimes(y, "between")?);
    if x.zone.is_some() != y.zone.is_some() {
        return Err(Error::msg("between: both datetimes need a time zone, or neither"));
    }
    let u = units(a.get(2), "between")?;
    // the clock times in the first one's zone
    let (lx, ly) = (x.local(), match (&x.zone, &y.zone) {
        (Some(z), Some(_)) => y.secs.map(|s| if s.is_finite() { z.to_local(s) } else { s }),
        _ => y.local(),
    });
    let shape = lx.zip(&ly, "between", |_, _| 0.0)?;
    let at = |m: &Matrix, k: usize| if m.is_scalar() { m.data[0] } else { m.data[k] };
    let parts: Vec<(f64, f64, f64)> = (0..shape.data.len()).map(|k| between_one(at(&lx, k), at(&ly, k), &u)).collect();
    let mk = |f: fn(&(f64, f64, f64)) -> f64| Matrix::new(shape.rows, shape.cols, parts.iter().map(f).collect());
    Ok(object_val(CalDur { months: mk(|p| p.0), days: mk(|p| p.1), secs: mk(|p| p.2) }))
}

/// `caldiff(t)` / `caldiff(t, units)`: between successive datetimes (down a column; along a
/// row vector).
fn caldiff(a: &[Value]) -> Result<Value> {
    let t = datetimes(a.first().ok_or_else(|| Error::msg("caldiff needs datetimes"))?, "caldiff")?;
    let (r, c) = (t.secs.rows, t.secs.cols);
    let pairs: Vec<(usize, usize)> = if r == 1 {
        (1..c).map(|k| (k - 1, k)).collect()
    } else {
        (0..c).flat_map(|j| (1..r).map(move |i| (j * r + i - 1, j * r + i))).collect()
    };
    let (rows, cols) = if r == 1 { (1, c.saturating_sub(1)) } else { (r - 1, c) };
    let pick = |idx: &dyn Fn(&(usize, usize)) -> usize| time::zoned(Matrix::new(rows, cols, pairs.iter().map(|p| t.secs.data[idx(p)]).collect()), t.zone.clone());
    let (from, to) = (pick(&|p| p.0), pick(&|p| p.1));
    let mut args = vec![from, to];
    args.extend(a.get(1).cloned());
    between(&args)
}

/// `c(k) = v`: a calendar duration (or a duration, as its time) into places of `c`; a vector
/// grows (new places are 0d).
pub(crate) fn assign(c: &CalDur, keys: &[Value], rhs: &Value) -> Result<Value> {
    let [k] = keys else { return Err(Error::msg("assign into a calendar duration array with one index: c(k) = caldays(1)")) };
    let n = c.len();
    let idx: Vec<usize> = match k {
        Value::Str(s) if s == ":" => (0..n).collect(),
        Value::Bool(m) => m.data.iter().enumerate().filter(|(_, &b)| b != 0.0).map(|(i, _)| i).collect(),
        v => v.to_matrix()?.data.iter().map(|&x| if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize - 1) } else { Err(Error::msg(format!("index {x} is not a positive whole number"))) }).collect::<Result<_>>()?,
    };
    let r = match rhs {
        Value::Time(t) if t.kind == TimeKind::Duration => CalDur { months: t.secs.map(|_| 0.0), days: t.secs.map(|_| 0.0), secs: t.secs.clone() },
        v => of(v).ok_or_else(|| Error::msg(format!("assign a calendar duration or a duration, not a {}", v.type_name())).hint("e.g. c(2) = calmonths(1)"))?,
    };
    if r.len() != 1 && r.len() != idx.len() {
        return Err(Error::msg(format!("{} values for {} places", r.len(), idx.len())));
    }
    let top = idx.iter().max().map_or(0, |m| m + 1);
    let (rows, cols) = (c.months.rows, c.months.cols);
    if top > n && !(rows <= 1 || cols <= 1) {
        return Err(Error::msg("a calendar duration matrix cannot grow by a linear index"));
    }
    let put = |m: &Matrix, from: &Matrix| -> Matrix {
        let mut data = m.data.to_vec();
        data.resize(top.max(n), 0.0);
        for (j, &i) in idx.iter().enumerate() {
            data[i] = from.data[if from.data.len() == 1 { 0 } else { j }];
        }
        let len = data.len();
        if len == n { Matrix::new(rows, cols, data) } else if rows == 1 || n == 0 { Matrix::new(1, len, data) } else { Matrix::col_vec(data) }
    };
    Ok(object_val(CalDur { months: put(&c.months, &r.months), days: put(&c.days, &r.days), secs: put(&c.secs, &r.secs) }))
}

/// Built-ins that also take calendar durations: string, cellstr, char (of one) and isequal.
pub(crate) fn overload(name: &str, a: &[Value]) -> Option<Result<Vec<Value>>> {
    let c = of(a.first()?)?;
    let texts = || (0..c.len()).map(|k| c.text(k)).collect::<Vec<String>>();
    let (rows, cols) = (c.months.rows, c.months.cols);
    Some(Ok(vec![match name {
        "string" => crate::strings::value(rows, cols, texts()),
        "cellstr" => Value::Cell(std::rc::Rc::new(crate::containers::CellArray { rows, cols, data: texts().into_iter().map(Value::Char).collect(), nd: Vec::new() })),
        "char" if c.len() == 1 => Value::Char(c.text(0)),
        "isequal" if a.len() >= 2 => Value::boolean(all_equal(a)),
        "time" if a.len() == 1 => time::value(TimeKind::Duration, c.secs.clone()),
        "split" => return Some(split(&c, a.get(1))),
        _ => return None,
    }]))
}

/// `[y, mo, d, t] = split(c, ["years" "months" "days" "time"])`: one array per unit, in the
/// order given. A larger unit takes its whole part first (years then the months left), as in
/// MATLAB; `time` is a duration.
fn split(c: &CalDur, units: Option<&Value>) -> Result<Vec<Value>> {
    let names: Vec<String> = match units {
        Some(Value::Str(s)) | Some(Value::Char(s)) => vec![s.clone()],
        Some(Value::Strs(a)) => a.data.clone(),
        Some(Value::Cell(x)) => x.data.iter().map(|v| v.text().map(String::from)).collect::<Option<_>>().ok_or_else(|| Error::msg("split: the units are text"))?,
        _ => return Err(Error::msg("split needs the units, e.g. split(c, [\"months\" \"days\"])")),
    };
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase().trim_end_matches('s').to_string()).collect();
    let has = |u: &str| lower.iter().any(|n| n == u);
    for (n, typed) in lower.iter().zip(&names) {
        if !matches!(n.as_str(), "year" | "quarter" | "month" | "week" | "day" | "time") {
            return Err(Error::msg(format!("split: unknown unit \"{typed}\"")).hint("the units are years, quarters, months, weeks, days and time"));
        }
    }
    // months: years, then quarters, then months take what is left
    let months_per = |u: &str| match u {
        "year" => 12.0,
        "quarter" => 3.0,
        _ => 1.0,
    };
    let part = |u: &str| -> Matrix {
        match u {
            "year" | "quarter" | "month" => {
                let larger: Vec<f64> = ["year", "quarter"].iter().filter(|&&b| months_per(b) > months_per(u) && has(b)).map(|&b| months_per(b)).collect();
                let per = months_per(u);
                c.months.map(|m| {
                    let rest = larger.iter().fold(m, |r, &b| r - (r / b).trunc() * b);
                    (rest / per).trunc()
                })
            }
            "week" => c.days.map(|d| (d / 7.0).trunc()),
            _ => c.days.map(|d| if has("week") { d - (d / 7.0).trunc() * 7.0 } else { d }),
        }
    };
    Ok(lower.iter().map(|u| if u == "time" { time::value(TimeKind::Duration, c.secs.clone()) } else { Value::Num(part(u)) }).collect())
}

/// `isequal(a, b, …)` of calendar durations: the same shape and parts (NaN is never equal).
pub(crate) fn all_equal(a: &[Value]) -> bool {
    let Some(first) = of(&a[0]) else { return false };
    a[1..].iter().all(|v| of(v).is_some_and(|c| c == first && c.months.data.iter().chain(&c.days.data).chain(&c.secs.data).all(|x| !x.is_nan())))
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
        "calendarDuration(y, mo, d) / calendarDuration(y, mo, d, h, mi, s) / calendarDuration(y, mo, d, t) — calendar durations from\n  years, months, days and a time of day (numbers or a duration t); calendarDuration(1, 2, 3) is 1y 2mo 3d.\n  calendarDuration(text) reads the text they display as (\"1y 2mo 3d 04:05:06\"), e.g. a column of a CSV file: convertvars(T, \"len\", \"calendarDuration\").\n  [y, mo, d, t] = split(c, [\"years\" \"months\" \"days\" \"time\"]) — the parts, one array per unit (also quarters, weeks); time(c) — the time part.",
        |_, a, _| {
            // its own text back (a CSV column): calendarDuration(["1mo" "2d 06:00:00"])
            if let [t @ (Value::Str(_) | Value::Char(_) | Value::Strs(_))] = a.as_slice() {
                let (texts, rows, cols) = match t {
                    Value::Strs(s) => (s.data.clone(), s.rows, s.cols),
                    v => (vec![v.text().unwrap_or_default().to_string()], 1, 1),
                };
                let c = of(&from_texts(&texts)?).expect("calendar durations");
                let shape = |m: Matrix| Matrix::new(rows, cols, m.data.to_vec());
                return Ok(vec![object_val(CalDur { months: shape(c.months), days: shape(c.days), secs: shape(c.secs) })]);
            }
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
    it.register(
        "between",
        "between(t1, t2) — the calendar duration from datetime t1 to t2 in years, months, days and time, so that t1 + between(t1, t2) is t2:\n  between(datetime(2024, 1, 31), datetime(2024, 3, 1)) is 1mo 1d. between(t1, t2, units) counts only those units\n  (\"years\", \"quarters\", \"months\", \"weeks\", \"days\", \"time\"; e.g. \"days\" for whole calendar days).",
        |_, a, _| Ok(vec![between(&a)?]),
    );
    it.register(
        "caldiff",
        "caldiff(t) — the calendar durations between successive datetimes (down a column, or along a row vector): caldiff(t)\n  of month ends is 1mo each. caldiff(t, units) counts only those units, as between.",
        |_, a, _| Ok(vec![caldiff(&a)?]),
    );
    it.register("time", "time(c) — the time part of calendar durations, as durations: time(calendarDuration(0, 1, 2, hours(6))) is 06:00:00.\n  The other parts: split(c, [\"years\" \"months\" \"days\"]) gives one array per unit, a larger unit taking its whole part first.", |_, a, _| {
        let c = a.first().and_then(of).ok_or_else(|| Error::msg("time needs calendar durations").hint("e.g. time(caldays(1) + hours(6))"))?;
        Ok(vec![time::value(TimeKind::Duration, c.secs.clone())])
    });
    it.register("iscalendarduration", "iscalendarduration(x) — true for a calendar duration (calmonths(1), calendarDuration(0, 1, 0))", |_, a, _| {
        Ok(vec![Value::boolean(a.first().is_some_and(|v| of(v).is_some()))])
    });
}

/// `horzcat`, `vertcat` and `cat(1 | 2, …)` of categorical arrays or calendar durations.
pub(crate) fn cat_call(name: &str, a: &[Value]) -> Result<Value> {
    let (dim, vals) = match name {
        "horzcat" => (2.0, a),
        "vertcat" => (1.0, a),
        _ => (a.first().map(|d| d.as_scalar()).transpose()?.unwrap_or(0.0), a.get(1..).unwrap_or_default()),
    };
    let grid: Vec<Vec<Value>> = match dim {
        1.0 => vals.iter().map(|v| vec![v.clone()]).collect(),
        2.0 => vec![vals.to_vec()],
        _ => return Err(Error::msg(format!("{name}: categorical arrays and calendar durations join along dimension 1 or 2"))),
    };
    crate::data::categorical::concat(&grid).or_else(|| concat(&grid)).unwrap_or_else(|| Err(Error::msg(format!("{name}: nothing to join"))))
}
