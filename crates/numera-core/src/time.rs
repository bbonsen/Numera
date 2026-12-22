//! Dates and durations: `datetime` and `duration` arrays.
//!
//! Both are a [`Matrix`] of seconds in a [`TimeArray`]: a datetime counts from
//! 1970-01-01 00:00:00, a duration is a length of time. NaN is "not a time" (NaT).
//! A datetime without a time zone is a clock time as written (text with `Z` or an offset
//! such as `+02:00` is converted to UTC). With a zone (`datetime(…, "TimeZone",
//! "Europe/Amsterdam")`, `t.TimeZone = …`, see [`crate::tz`]) the seconds are the UTC
//! instant and the zone gives the clock time shown, the parts and `dateshift`; arithmetic
//! and comparisons then work on instants, and zoned and unzoned datetimes do not mix. Arithmetic follows MATLAB:
//! datetime − datetime is a duration, datetime ± duration a datetime, and a plain
//! number added to either counts as days.

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use crate::tz::Zone;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeKind {
    Datetime,
    Duration,
}

impl TimeKind {
    pub fn name(self) -> &'static str {
        match self {
            TimeKind::Datetime => "datetime",
            TimeKind::Duration => "duration",
        }
    }
}

/// Datetimes or durations, in seconds, with the shape of a matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeArray {
    pub kind: TimeKind,
    pub secs: Matrix,
    /// The time zone of datetimes that have one; `secs` are then UTC instants.
    pub zone: Option<Rc<Zone>>,
}

impl TimeArray {
    pub fn new(kind: TimeKind, secs: Matrix) -> TimeArray {
        TimeArray { kind, secs, zone: None }
    }

    /// The same kind and zone with other seconds.
    pub fn with_secs(&self, secs: Matrix) -> Value {
        Value::Time(Rc::new(TimeArray { kind: self.kind, secs, zone: self.zone.clone() }))
    }

    /// Clock times: the seconds shifted by the zone's offset (unchanged without a zone).
    pub fn local(&self) -> Matrix {
        match &self.zone {
            Some(z) => self.secs.map(|t| z.to_local(t)),
            None => self.secs.clone(),
        }
    }

    /// Seconds for a clock time in this array's zone.
    fn utc_of_local(&self, local: f64) -> f64 {
        match &self.zone {
            Some(z) => z.to_utc(local),
            None => local,
        }
    }
}

pub const DAY: f64 = 86_400.0;
/// MATLAB's `years(1)`: 365.2425 days.
pub const YEAR: f64 = 365.2425 * DAY;

pub fn value(kind: TimeKind, secs: Matrix) -> Value {
    Value::Time(Rc::new(TimeArray::new(kind, secs)))
}

/// Datetimes, with a zone or without.
pub fn zoned(secs: Matrix, zone: Option<Rc<Zone>>) -> Value {
    Value::Time(Rc::new(TimeArray { kind: TimeKind::Datetime, secs, zone }))
}

pub fn datetime(secs: Matrix) -> Value {
    value(TimeKind::Datetime, secs)
}

pub fn duration(secs: Matrix) -> Value {
    value(TimeKind::Duration, secs)
}

pub(crate) fn not_a_number(kind: TimeKind) -> Error {
    match kind {
        TimeKind::Datetime => Error::msg("Cannot use a datetime as a number")
            .hint("take parts with year(t), month(t), day(t), or a number with posixtime(t) or datenum(t); t2 - t1 is a duration"),
        TimeKind::Duration => {
            Error::msg("Cannot use a duration as a number").hint("convert it with seconds(d), minutes(d), hours(d) or days(d)")
        }
    }
}

// ---------------------------------------------------------------- calendar

/// Days since 1970-01-01 of a proleptic Gregorian date (month 1–12; out-of-range days and
/// months roll over).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // normalise the month first so that month 13 is January of the next year
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month, day) of a day count since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

/// Seconds since the epoch of a date and time of day.
pub fn from_parts(y: f64, mo: f64, d: f64, h: f64, mi: f64, s: f64) -> f64 {
    if ![y, mo, d, h, mi, s].iter().all(|v| v.is_finite()) {
        return f64::NAN;
    }
    // fractional days, hours… are allowed and simply add up
    let days = days_from_civil(y as i64, mo as i64, 1) as f64 + (d - 1.0);
    days * DAY + h * 3600.0 + mi * 60.0 + s
}

/// The calendar parts of a datetime: (year, month, day, hour, minute, second).
pub struct Parts {
    pub y: i64,
    pub mo: i64,
    pub d: i64,
    pub h: i64,
    pub mi: i64,
    pub s: f64,
}

pub fn parts(t: f64) -> Parts {
    let days = (t / DAY).floor();
    let (y, mo, d) = civil_from_days(days as i64);
    let rest = t - days * DAY;
    let h = (rest / 3600.0).floor();
    let mi = ((rest - h * 3600.0) / 60.0).floor();
    Parts { y, mo, d, h: h as i64, mi: mi as i64, s: rest - h * 3600.0 - mi * 60.0 }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

// ---------------------------------------------------------------- parsing

/// A datetime from text: ISO 8601 (`2024-03-01`, `2024-03-01 14:30`, `2024-03-01T14:30:05.25Z`,
/// with `/` or `.` between date parts too), or MATLAB's `01-Mar-2024 14:30:00`.
pub fn parse_datetime(s: &str) -> Option<f64> {
    parse_datetime_full(s).map(|p| p.0)
}

/// A datetime from text in a zone: text without an offset is a clock time there.
pub fn parse_datetime_in(s: &str, zone: Option<&Zone>) -> Option<f64> {
    let (t, had_offset) = parse_datetime_full(s)?;
    Some(match zone {
        Some(z) if !had_offset => z.to_utc(t),
        _ => t,
    })
}

/// The seconds of a datetime in text, and whether the text gave a UTC offset or `Z`.
fn parse_datetime_full(s: &str) -> Option<(f64, bool)> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("NaT") {
        return if s.is_empty() { None } else { Some((f64::NAN, false)) };
    }
    let (date, time) = match s.find(['T', ' ']) {
        Some(i) if i >= 8 => (&s[..i], s[i + 1..].trim()),
        _ => (s, ""),
    };
    let (y, mo, d) = parse_date(date)?;
    let (h, mi, sec, off) = if time.is_empty() { (0.0, 0.0, 0.0, None) } else { parse_clock(time)? };
    if !(1..=12).contains(&mo) || d < 1 || d > days_in_month(y, mo) {
        return None;
    }
    Some((from_parts(y as f64, mo as f64, d as f64, h, mi, sec) - off.unwrap_or(0.0), off.is_some()))
}

fn days_in_month(y: i64, m: i64) -> i64 {
    days_from_civil(y, m + 1, 1) - days_from_civil(y, m, 1)
}

fn parse_date(s: &str) -> Option<(i64, i64, i64)> {
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
    if parts.len() != 3 {
        return None;
    }
    let num = |p: &str| -> Option<i64> { if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) { p.parse().ok() } else { None } };
    if parts[0].len() == 4 {
        // yyyy-MM-dd
        return Some((num(parts[0])?, num(parts[1])?, num(parts[2])?));
    }
    // dd-MMM-yyyy
    let mo = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(parts[1]))? as i64 + 1;
    if parts[2].len() != 4 {
        return None;
    }
    Some((num(parts[2])?, mo, num(parts[0])?))
}

/// `HH:mm[:ss[.fff]]` with an optional `Z` or `±hh[:mm]` offset: (h, m, s, offset seconds if given).
fn parse_clock(s: &str) -> Option<(f64, f64, f64, Option<f64>)> {
    let (clock, off) = if let Some(c) = s.strip_suffix(['Z', 'z']) {
        (c, Some(0.0))
    } else if let Some(i) = s.rfind(['+', '-']).filter(|&i| i >= 4) {
        let (c, o) = (&s[..i], &s[i..]);
        let sign = if o.starts_with('-') { -1.0 } else { 1.0 };
        let o = o[1..].replace(':', "");
        if o.len() != 4 && o.len() != 2 {
            return None;
        }
        let hh: f64 = o[..2].parse().ok()?;
        let mm: f64 = if o.len() == 4 { o[2..].parse().ok()? } else { 0.0 };
        (c, Some(sign * (hh * 3600.0 + mm * 60.0)))
    } else {
        (s, None)
    };
    let f: Vec<&str> = clock.trim().split(':').collect();
    if f.len() < 2 || f.len() > 3 || f.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit() || b == b'.')) {
        return None;
    }
    let h: f64 = f[0].parse().ok()?;
    let mi: f64 = f[1].parse().ok()?;
    let sec: f64 = if f.len() == 3 { f[2].parse().ok()? } else { 0.0 };
    if h > 24.0 || mi >= 60.0 || sec >= 61.0 {
        return None;
    }
    Some((h, mi, sec, off))
}

/// A datetime from text in a given format (`yyyy`, `yy`, `MM`, `MMM`, `M`, `dd`, `d`, `HH`,
/// `H`, `mm`, `ss`, `SSS`; other characters must match as written).
pub fn parse_with_format(s: &str, fmt: &str) -> Option<f64> {
    let s: Vec<char> = s.trim().chars().collect();
    let f: Vec<char> = fmt.chars().collect();
    let (mut y, mut mo, mut d, mut h, mut mi, mut sec) = (1970.0, 1.0, 1.0, 0.0, 0.0, 0.0);
    let (mut i, mut j) = (0, 0);
    let digits = |s: &[char], i: &mut usize, max: usize| -> Option<f64> {
        let start = *i;
        while *i < s.len() && *i - start < max && s[*i].is_ascii_digit() {
            *i += 1;
        }
        if *i == start { None } else { s[start..*i].iter().collect::<String>().parse().ok() }
    };
    while j < f.len() {
        let c = f[j];
        let mut run = 1;
        while j + run < f.len() && f[j + run] == c {
            run += 1;
        }
        match (c, run) {
            ('y', 4) | ('y', 1) => y = digits(&s, &mut i, 4)?,
            ('y', 2) => y = 2000.0 + digits(&s, &mut i, 2)?,
            ('M', 3) => {
                let word: String = s.get(i..i + 3)?.iter().collect();
                mo = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(&word))? as f64 + 1.0;
                i += 3;
            }
            ('M', 1 | 2) => mo = digits(&s, &mut i, 2)?,
            ('d', 1 | 2) => d = digits(&s, &mut i, 2)?,
            ('H', 1 | 2) => h = digits(&s, &mut i, 2)?,
            ('m', 1 | 2) => mi = digits(&s, &mut i, 2)?,
            ('s', 1 | 2) => sec += digits(&s, &mut i, 2)?,
            ('S', n) => {
                let v = digits(&s, &mut i, n)?;
                sec += v / 10f64.powi(n as i32);
            }
            (c, n) => {
                for _ in 0..n {
                    if s.get(i) != Some(&c) {
                        return None;
                    }
                    i += 1;
                }
            }
        }
        j += run;
    }
    if i != s.len() || !(1.0..=12.0).contains(&mo) {
        return None;
    }
    Some(from_parts(y, mo, d, h, mi, sec))
}

/// A duration from `hh:mm:ss[.fff]`, `mm:ss`, `dd:hh:mm:ss`, with an optional sign.
pub fn parse_duration(s: &str) -> Option<f64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };
    let f: Vec<f64> = s.split(':').map(|p| p.parse::<f64>().ok()).collect::<Option<Vec<_>>>()?;
    let secs = match f.as_slice() {
        [m, s] => m * 60.0 + s,
        [h, m, s] => h * 3600.0 + m * 60.0 + s,
        [d, h, m, s] => d * DAY + h * 3600.0 + m * 60.0 + s,
        _ => return None,
    };
    Some(sign * secs)
}

// ---------------------------------------------------------------- formatting

/// Text of a datetime in a MATLAB-style format: `yyyy`, `yy`, `MMMM`, `MMM`, `MM`, `dd`,
/// `eee` (weekday), `HH`, `mm`, `ss`, `S…` (fraction of a second), and for zoned
/// datetimes `z` (abbreviation such as CET) and `Z` or `xxx` (offset such as +01:00);
/// other characters appear as written.
pub fn format_datetime(t: f64, fmt: &str) -> String {
    format_in(t, fmt, None)
}

/// Text of the instant `t` as a clock time in `zone` (or of a clock time without one).
pub fn format_zoned(t: f64, fmt: &str, zone: Option<&Zone>) -> String {
    match zone {
        Some(z) => format_in(z.to_local(t), fmt, Some((z.abbr(t), z.offset(t)))),
        None => format_in(t, fmt, None),
    }
}

fn format_in(t: f64, fmt: &str, zinfo: Option<(String, f64)>) -> String {
    if t.is_nan() {
        return "NaT".into();
    }
    // round to the shown precision first, so 59.9996 s does not print as 60
    let frac_digits = fmt.chars().filter(|&c| c == 'S').count().min(9) as i32;
    let q = 10f64.powi(frac_digits);
    let t = (t * q).round() / q;
    let p = parts(t);
    let f: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut j = 0;
    while j < f.len() {
        let c = f[j];
        let mut run = 1;
        while j + run < f.len() && f[j + run] == c {
            run += 1;
        }
        match (c, run) {
            ('y', 2) => out.push_str(&format!("{:02}", p.y.rem_euclid(100))),
            ('y', _) => out.push_str(&format!("{:04}", p.y)),
            ('M', 4) => out.push_str(MONTH_NAMES[p.mo as usize - 1]),
            ('M', 3) => out.push_str(MONTHS[p.mo as usize - 1]),
            ('M', 2) => out.push_str(&format!("{:02}", p.mo)),
            ('M', 1) => out.push_str(&p.mo.to_string()),
            ('d', 2) => out.push_str(&format!("{:02}", p.d)),
            ('d', 1) => out.push_str(&p.d.to_string()),
            ('e', _) => out.push_str(WEEKDAYS[weekday(t) as usize - 1]),
            ('H', 2) => out.push_str(&format!("{:02}", p.h)),
            ('H', 1) => out.push_str(&p.h.to_string()),
            ('m', _) => out.push_str(&format!("{:02}", p.mi)),
            ('s', _) => out.push_str(&format!("{:02}", p.s.floor() as i64)),
            ('S', n) => {
                let frac = ((p.s - p.s.floor()) * 10f64.powi(n as i32)).round() as i64;
                out.push_str(&format!("{frac:0n$}"));
            }
            ('z', _) => out.push_str(zinfo.as_ref().map_or("", |z| z.0.as_str())),
            ('Z' | 'x', _) => out.push_str(&zinfo.as_ref().map_or(String::new(), |z| Zone::offset_text(z.1))),
            (c, n) => (0..n).for_each(|_| out.push(c)),
        }
        j += run;
    }
    out
}

const MONTH_NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Day of the week, 1 = Sunday … 7 = Saturday (MATLAB's `weekday`).
/// The time units `groupsummary` can bin a time column by.
pub const BIN_UNITS: &[&str] = &["year", "quarter", "month", "week", "day", "hour", "minute", "second"];

/// The start of the `unit` (one of [`BIN_UNITS`]) a time falls in: for datetimes the
/// calendar's (weeks start on Sunday, as in `dateshift`), for durations whole multiples.
pub fn bin_start(s: f64, unit: &str, kind: TimeKind) -> f64 {
    if !s.is_finite() {
        return f64::NAN;
    }
    let width = |w: f64| (s / w).floor() * w;
    if kind == TimeKind::Duration {
        return match unit {
            "year" => width(YEAR),
            "quarter" => width(YEAR / 4.0),
            "month" => width(YEAR / 12.0),
            "week" => width(7.0 * DAY),
            "day" => width(DAY),
            "hour" => width(3600.0),
            "minute" => width(60.0),
            _ => s.floor(),
        };
    }
    let p = parts(s);
    match unit {
        "year" => from_parts(p.y as f64, 1.0, 1.0, 0.0, 0.0, 0.0),
        "quarter" => from_parts(p.y as f64, ((p.mo - 1) / 3 * 3 + 1) as f64, 1.0, 0.0, 0.0, 0.0),
        "month" => from_parts(p.y as f64, p.mo as f64, 1.0, 0.0, 0.0, 0.0),
        "week" => width(DAY) - (weekday(s) - 1) as f64 * DAY,
        "day" => width(DAY),
        "hour" => width(3600.0),
        "minute" => width(60.0),
        _ => s.floor(),
    }
}

pub fn weekday(t: f64) -> i64 {
    // 1970-01-01 was a Thursday (5)
    ((t / DAY).floor() as i64 + 4).rem_euclid(7) + 1
}

/// The format that shows every value of an array without hiding detail: the date alone
/// when all times are midnight, seconds and fractions only when some value has them.
pub fn default_format(secs: &[f64]) -> &'static str {
    let finite = || secs.iter().filter(|t| t.is_finite());
    let has = |unit: f64| finite().any(|t| (t / unit - (t / unit).round()).abs() > 1e-6);
    if has(1.0) {
        "yyyy-MM-dd HH:mm:ss.SSS"
    } else if has(60.0) {
        "yyyy-MM-dd HH:mm:ss"
    } else if has(DAY) {
        "yyyy-MM-dd HH:mm"
    } else {
        "yyyy-MM-dd"
    }
}

/// A duration as `hh:mm:ss` (more hours than 24 stay hours; fractions when present).
pub fn format_duration(d: f64, frac: bool) -> String {
    if d.is_nan() {
        return "NaN".into();
    }
    if d.is_infinite() {
        return if d > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    let sign = if d < 0.0 { "-" } else { "" };
    let ms = (d.abs() * 1000.0).round() as i64;
    let (h, rest) = (ms / 3_600_000, ms % 3_600_000);
    let (m, rest) = (rest / 60_000, rest % 60_000);
    let (s, ms) = (rest / 1000, rest % 1000);
    if frac {
        format!("{sign}{h:02}:{m:02}:{s:02}.{ms:03}")
    } else {
        format!("{sign}{h:02}:{m:02}:{s:02}")
    }
}

/// Text of each element, in the array's default format.
pub fn texts(a: &TimeArray) -> Vec<String> {
    match a.kind {
        TimeKind::Datetime => {
            let local = a.local();
            let fmt = default_format(&local.data);
            match &a.zone {
                Some(z) => a.secs.data.iter().map(|&t| if t.is_nan() { "NaT".into() } else { format_zoned(t, &format!("{fmt} z"), Some(z)) }).collect(),
                None => local.data.iter().map(|&t| format_datetime(t, fmt)).collect(),
            }
        }
        TimeKind::Duration => {
            let frac = a.secs.data.iter().any(|d| d.is_finite() && (d * 1000.0).round() % 1000.0 != 0.0);
            a.secs.data.iter().map(|&d| format_duration(d, frac)).collect()
        }
    }
}

pub fn display(a: &TimeArray, name: &str) -> String {
    let t = texts(a);
    if a.secs.is_scalar() {
        return format!("{name} = {}\n", t[0]);
    }
    if a.secs.is_empty() {
        return format!("{name} = {}×{} empty {}\n", a.secs.rows, a.secs.cols, a.kind.name());
    }
    let zone = a.zone.as_ref().map_or(String::new(), |z| format!(" ({})", z.name));
    format!("{name} = {}×{} {} array{zone}\n\n{}\n", a.secs.rows, a.secs.cols, a.kind.name(), grid(a, &t, "    "))
}

/// The values one row per line, columns aligned.
pub fn grid(a: &TimeArray, t: &[String], indent: &str) -> String {
    let w = t.iter().map(|s| s.chars().count()).max().unwrap_or(0);
    let mut s = String::new();
    for r in 0..a.secs.rows {
        let row: Vec<String> = (0..a.secs.cols).map(|c| format!("{:>w$}", t[c * a.secs.rows + r])).collect();
        s.push_str(&format!("{indent}{}\n", row.join("    ")));
    }
    s
}

// ---------------------------------------------------------------- operators

fn kind_of(v: &Value) -> Option<TimeKind> {
    if let Value::Time(t) = v { Some(t.kind) } else { None }
}

/// The zone of a datetime value: `Some(None)` for an unzoned datetime, None for anything else.
fn zone_of(v: &Value) -> Option<Option<Rc<Zone>>> {
    match v {
        Value::Time(t) if t.kind == TimeKind::Datetime => Some(t.zone.clone()),
        _ => None,
    }
}

fn zone_mismatch() -> Error {
    Error::msg("Cannot combine datetimes with and without a time zone")
        .hint("give both a zone, e.g. t.TimeZone = \"UTC\", or remove it with t.TimeZone = \"\"")
}

/// The zone shared by the datetimes among `vals` (first one wins; zoned values in another
/// zone are the same instants). An error if zoned and unzoned datetimes meet.
fn common_zone<'a>(vals: impl Iterator<Item = &'a Value>) -> Result<Option<Rc<Zone>>> {
    let zones: Vec<Option<Rc<Zone>>> = vals.filter_map(zone_of).collect();
    if zones.iter().any(Option::is_some) && zones.iter().any(Option::is_none) {
        return Err(zone_mismatch());
    }
    Ok(zones.into_iter().flatten().next())
}

/// Seconds of a value that takes part in time arithmetic: a time array as it is, a
/// number as days, text as a datetime (`t > "2024-01-01"`, a clock time in `zone`) or a
/// duration.
fn operand(v: &Value, want: TimeKind, zone: Option<&Zone>) -> Result<Matrix> {
    match v {
        Value::Time(t) => Ok(t.secs.clone()),
        Value::Str(_) | Value::Strs(_) => {
            let (r, c, d) = crate::strings::elems(v).expect("text");
            let parse = |s: &String| match want {
                TimeKind::Datetime => parse_datetime_in(s, zone),
                TimeKind::Duration => parse_duration(s),
            };
            let secs = d.iter().map(|s| parse(s).ok_or_else(|| Error::msg(format!("\"{s}\" is not a {}", want.name())).hint("write dates as 2024-03-01 or 2024-03-01 14:30, durations as 01:30:00"))).collect::<Result<Vec<_>>>()?;
            Ok(Matrix::new(r, c, secs))
        }
        other => Ok(other.to_matrix()?.map(|x| x * DAY)),
    }
}

/// Arithmetic and comparisons with datetimes and durations. `None` when neither side
/// is a time array.
pub(crate) fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let (ka, kb) = (kind_of(a), kind_of(b));
    if ka.is_none() && kb.is_none() {
        return None;
    }
    use TimeKind::*;
    Some((|| {
        let zone = common_zone([a, b].into_iter())?;
        let z = zone.as_deref();
        let zip = |x: &Matrix, y: &Matrix, name: &str, f: fn(f64, f64) -> f64| x.zip(y, name, f);
        match op {
            BinOp::Add => {
                let kind = if ka == Some(Datetime) || kb == Some(Datetime) { Datetime } else { Duration };
                if ka == Some(Datetime) && kb == Some(Datetime) {
                    return Err(Error::msg("Cannot add two datetimes").hint("subtract them for the time between (a duration), or add a duration such as hours(2)"));
                }
                let (x, y) = (operand(a, Duration, z)?, operand(b, Duration, z)?);
                let m = zip(&x, &y, "+", |p, q| p + q)?;
                Ok(if kind == Datetime { zoned(m, zone) } else { value(kind, m) })
            }
            BinOp::Sub => {
                let kind = match (ka, kb) {
                    (Some(Datetime), Some(Datetime)) => Duration,
                    (Some(Datetime), _) => Datetime,
                    (_, Some(Datetime)) if ka.is_none() && matches!(a, Value::Str(_) | Value::Strs(_)) => Duration,
                    (_, Some(Datetime)) => return Err(Error::msg("Cannot subtract a datetime from a duration or number")),
                    _ => Duration,
                };
                let want = |k: Option<TimeKind>, other: Option<TimeKind>| if k.is_none() && other == Some(Datetime) && kind == Duration { Datetime } else { Duration };
                let (x, y) = (operand(a, want(ka, kb), z)?, operand(b, want(kb, ka), z)?);
                let m = zip(&x, &y, "-", |p, q| p - q)?;
                Ok(if kind == Datetime { zoned(m, zone) } else { value(kind, m) })
            }
            BinOp::MatMul | BinOp::ElMul => {
                if ka == Some(Datetime) || kb == Some(Datetime) || (ka.is_some() && kb.is_some()) {
                    return Err(Error::msg("Only a duration times a number is defined").hint("e.g. 3 * hours(1)"));
                }
                let (x, y) = (time_or_num(a)?, time_or_num(b)?);
                let m = if op == BinOp::MatMul && !x.is_scalar() && !y.is_scalar() { x.matmul(&y)? } else { zip(&x, &y, "*", |p, q| p * q)? };
                Ok(duration(m))
            }
            BinOp::MatDiv | BinOp::ElDiv => match (ka, kb) {
                (Some(Duration), Some(Duration)) => Ok(Value::Num(zip(&time_or_num(a)?, &time_or_num(b)?, "/", |p, q| p / q)?)),
                (Some(Duration), None) => Ok(duration(zip(&time_or_num(a)?, &b.to_matrix()?, "/", |p, q| p / q)?)),
                _ => Err(Error::msg("Only a duration divided by a number or a duration is defined")),
            },
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let kind = ka.or(kb).expect("a time side");
                if ka.is_some() && kb.is_some() && ka != kb {
                    return Err(Error::msg("Cannot compare a datetime with a duration"));
                }
                let (x, y) = (cmp_operand(a, kind, z)?, cmp_operand(b, kind, z)?);
                let f: fn(f64, f64) -> f64 = match op {
                    BinOp::Eq => |p, q| (p == q) as u8 as f64,
                    BinOp::Ne => |p, q| (p != q) as u8 as f64,
                    BinOp::Lt => |p, q| (p < q) as u8 as f64,
                    BinOp::Le => |p, q| (p <= q) as u8 as f64,
                    BinOp::Gt => |p, q| (p > q) as u8 as f64,
                    _ => |p, q| (p >= q) as u8 as f64,
                };
                Ok(Value::Bool(zip(&x, &y, "comparison", f)?))
            }
            _ => Err(Error::msg(format!("This operator does not work on a {}", ka.or(kb).expect("a time side").name()))),
        }
    })())
}

fn time_or_num(v: &Value) -> Result<Matrix> {
    match v {
        Value::Time(t) => Ok(t.secs.clone()),
        v => v.to_matrix(),
    }
}

/// For comparisons, text is parsed as the other side's kind; a number is compared with a
/// duration as days, and not at all with a datetime.
fn cmp_operand(v: &Value, kind: TimeKind, zone: Option<&Zone>) -> Result<Matrix> {
    match (v, kind) {
        (Value::Time(t), _) => Ok(t.secs.clone()),
        (Value::Str(_) | Value::Strs(_), k) => operand(v, k, zone),
        (_, TimeKind::Datetime) => Err(Error::msg("Cannot compare a datetime with a number").hint("compare with a datetime or a date in text, e.g. t > \"2024-01-01\"")),
        (v, TimeKind::Duration) => operand(v, TimeKind::Duration, None),
    }
}

// ---------------------------------------------------------------- language support

/// `[t1 t2; t3 t4]` with time arrays: all must be of one kind.
pub(crate) fn concat(vals: &[Vec<Value>]) -> Option<Result<Value>> {
    let kind = vals.iter().flatten().find_map(kind_of)?;
    Some((|| {
        let zone = common_zone(vals.iter().flatten())?;
        let mut rows = Vec::new();
        for row in vals {
            let mut mats = Vec::new();
            for v in row {
                match v {
                    Value::Time(t) if t.kind == kind => mats.push(t.secs.clone()),
                    Value::Time(t) => return Err(Error::msg(format!("Cannot put a {} and a {} in one array", kind.name(), t.kind.name()))),
                    Value::Num(m) if m.is_empty() => {}
                    Value::Str(_) | Value::Strs(_) => mats.push(operand(v, kind, zone.as_deref())?),
                    other => {
                        return Err(Error::msg(format!("Cannot put a {} and a {} in one array", kind.name(), other.type_name()))
                            .hint(if kind == TimeKind::Duration { "turn numbers into durations with hours(x), minutes(x), …" } else { "turn numbers into datetimes with datetime(y, m, d)" }))
                    }
                }
            }
            if !mats.is_empty() {
                rows.push(crate::interp::hcat(&mats)?);
            }
        }
        let m = if rows.len() == 1 { rows.pop().expect("one") } else { crate::interp::vcat(&rows)? };
        Ok(if kind == TimeKind::Datetime { zoned(m, zone) } else { value(kind, m) })
    })())
}

impl Interpreter {
    /// `t(idx)`: index the seconds like a matrix.
    pub(crate) fn index_time(&mut self, a: &TimeArray, args: &[crate::ast::Expr]) -> Result<Value> {
        let picked = self.index_value(&Value::Num(a.secs.clone()), args)?.to_matrix()?;
        Ok(a.with_secs(picked))
    }

    /// `t(idx) = v` on a time array (or a new variable from a time value).
    pub(crate) fn assign_time(&mut self, cur: Option<&TimeArray>, args: &[crate::ast::Expr], rhs: &Value) -> Result<Value> {
        let kind = cur.map(|c| c.kind).or(kind_of(rhs)).expect("a time side");
        let zone = match cur {
            Some(c) if c.kind == TimeKind::Datetime => {
                if let Some(rz) = zone_of(rhs) {
                    if rz.is_some() != c.zone.is_some() {
                        return Err(zone_mismatch());
                    }
                }
                c.zone.clone()
            }
            Some(_) => None,
            None => zone_of(rhs).flatten(),
        };
        let rhs_secs = match rhs {
            Value::Time(t) if t.kind == kind => t.secs.clone(),
            Value::Time(t) => return Err(Error::msg(format!("Cannot store a {} in a {} array", t.kind.name(), kind.name()))),
            Value::Num(m) if m.is_empty() => m.clone(),
            v => operand(v, kind, zone.as_deref())?,
        };
        let old = cur.map_or_else(|| Matrix::new(0, 0, vec![]), |c| c.secs.clone());
        let n = rhs_secs.numel();
        let (rr, rc) = (rhs_secs.rows, rhs_secs.cols);
        let mut m = self.assign_index(Some(Value::Num(old.clone())), args, Value::Num(rhs_secs))?.to_matrix()?;
        // which elements exist now: old ones and the assigned ones; the rest grew as 0 and
        // become NaT
        let mask_rhs = if n == 0 { Matrix::new(rr, rc, vec![]) } else { Matrix::new(rr, rc, vec![1.0; n]) };
        let mask = self.assign_index(Some(Value::Num(old.map(|_| 1.0))), args, Value::Num(mask_rhs))?.to_matrix()?;
        if mask.data.len() == m.data.len() {
            for (x, k) in m.data.iter_mut().zip(&mask.data) {
                if *k == 0.0 {
                    *x = f64::NAN;
                }
            }
        }
        Ok(if kind == TimeKind::Datetime { zoned(m, zone) } else { value(kind, m) })
    }
}

// ---------------------------------------------------------------- builtins

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn time_arg(a: &[Value], i: usize, kind: TimeKind, f: &str) -> Result<Rc<TimeArray>> {
    match arg(a, i)? {
        Value::Time(t) if t.kind == kind => Ok(t.clone()),
        other => Err(Error::msg(format!("{f} needs a {}, got a {}", kind.name(), other.type_name()))),
    }
}

/// Builtins that work on the seconds and give back the same kind (`sort`, `min`, `mean`…),
/// or a duration (`diff`). Called before the numeric builtin when an argument is a time
/// array.
/// Builtins that keep a datetime or duration as it is.
pub(crate) const SAME: &[&str] = &["sort", "min", "max", "mean", "median", "mode", "unique", "flip", "fliplr", "flipud", "reshape", "repmat", "circshift", "linspace", "cummin", "cummax", "horzcat", "vertcat", "transpose"];
/// Builtins that take durations but not datetimes.
pub(crate) const DURATION_ONLY: &[&str] = &["sum", "cumsum", "abs", "std", "round", "floor", "ceil"];

pub(crate) fn overload(it: &mut Interpreter, name: &str, a: &[Value], nargout: usize) -> Option<Result<Vec<Value>>> {
    let kind = a.iter().find_map(kind_of)?;

    let numeric = |a: &[Value]| -> Vec<Value> {
        a.iter().map(|v| if let Value::Time(t) = v { Value::Num(t.secs.clone()) } else { v.clone() }).collect()
    };
    let wrap_first = |out: Result<Vec<Value>>, k: TimeKind, zone: Option<Rc<Zone>>| -> Result<Vec<Value>> {
        let mut out = out?;
        if let Some(first) = out.first_mut() {
            let m = first.to_matrix()?;
            *first = if k == TimeKind::Datetime { zoned(m, zone) } else { value(k, m) };
        }
        Ok(out)
    };
    if SAME.contains(&name) {
        if a.iter().any(|v| matches!(v, Value::Time(t) if t.kind != kind)) {
            return Some(Err(Error::msg(format!("{name}: cannot mix datetimes and durations"))));
        }
        let zone = match common_zone(a.iter()) {
            Ok(z) => z,
            Err(e) => return Some(Err(e)),
        };
        return Some(wrap_first(it.call_named(name, numeric(a), nargout), kind, zone));
    }
    if name == "diff" {
        return Some(wrap_first(it.call_named(name, numeric(a), nargout), TimeKind::Duration, None));
    }
    if DURATION_ONLY.contains(&name) {
        if kind == TimeKind::Datetime {
            return Some(Err(Error::msg(format!("{name} is not defined for datetimes")).hint("subtract a start time first: t - t(1) is a duration")));
        }
        return Some(wrap_first(it.call_named(name, numeric(a), nargout), TimeKind::Duration, None));
    }
    if matches!(name, "isnan" | "isnat" | "isfinite") {
        let Value::Time(t) = &a[0] else { return None };
        let f: fn(f64) -> bool = if name == "isfinite" { f64::is_finite } else { f64::is_nan };
        return Some(Ok(vec![Value::Bool(t.secs.map(|x| f(x) as u8 as f64))]));
    }
    None
}

/// Values of a datetime constructor argument: numbers broadcast against each other.
fn broadcast(ms: &[Matrix]) -> Result<(usize, usize)> {
    let mut shape = (1, 1);
    for m in ms {
        if !m.is_scalar() {
            if shape != (1, 1) && shape != (m.rows, m.cols) {
                return Err(Error::msg("the date parts must be scalars or arrays of one size"));
            }
            shape = (m.rows, m.cols);
        }
    }
    Ok(shape)
}

fn at(m: &Matrix, k: usize) -> f64 {
    if m.is_scalar() { m.data[0] } else { m.data[k] }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(f64::NAN)
}

/// `"name", value` option pairs after position `from`.
fn options(a: &[Value], from: usize) -> Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    let mut i = from;
    while i < a.len() {
        let k = a[i].as_str().map_err(|_| Error::msg("expected an option name such as \"InputFormat\""))?.to_lowercase();
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{k}\" needs a value")))?.clone();
        out.push((k, v));
        i += 2;
    }
    Ok(out)
}

fn datetime_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let first = a.first();
    match first {
        None => return Ok(vec![datetime(Matrix::scalar(now()))]),
        Some(Value::Str(_) | Value::Strs(_)) => {
            let (r, c, texts) = crate::strings::elems(first.expect("arg")).expect("text");
            let opts = options(a, 1)?;
            let fmt = opts.iter().find(|(k, _)| k == "inputformat").map(|(_, v)| v.as_str().map(str::to_string)).transpose()?;
            if let Some((k, _)) = opts.iter().find(|(k, _)| k != "inputformat" && k != "timezone") {
                return Err(Error::msg(format!("unknown option \"{k}\"")).hint("the options for text are \"InputFormat\", e.g. \"dd/MM/yyyy HH:mm\", and \"TimeZone\""));
            }
            let zone = zone_option(&opts)?;
            let z = zone.as_deref();
            // "today" and friends are clock times in the zone (UTC without one)
            let today_local = |n: f64| match z {
                Some(z) => z.to_utc(((z.to_local(now()) / DAY).floor() + n) * DAY),
                None => ((now() / DAY).floor() + n) * DAY,
            };
            let secs = texts
                .iter()
                .map(|s| {
                    let parsed = match (s.trim().to_lowercase().as_str(), &fmt) {
                        ("now", None) => Some(now()),
                        ("today", None) => Some(today_local(0.0)),
                        ("tomorrow", None) => Some(today_local(1.0)),
                        ("yesterday", None) => Some(today_local(-1.0)),
                        ("", _) => Some(f64::NAN),
                        (_, Some(f)) => parse_with_format(s, f).map(|t| z.map_or(t, |z| z.to_utc(t))),
                        (_, None) => parse_datetime_in(s, z),
                    };
                    parsed.ok_or_else(|| match &fmt {
                        Some(f) => Error::msg(format!("\"{s}\" does not match the format \"{f}\"")),
                        None => Error::msg(format!("cannot read \"{s}\" as a date")).hint("write 2024-03-01, 2024-03-01 14:30:00 or 01-Mar-2024, or give the format: datetime(s, \"InputFormat\", \"dd/MM/yyyy\")"),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            return Ok(vec![zoned(Matrix::new(r, c, secs), zone)]);
        }
        Some(Value::Time(t)) if t.kind == TimeKind::Datetime => {
            // datetime(t, "TimeZone", z): the same instants shown in another zone
            let opts = options(a, 1)?;
            if let Some((k, _)) = opts.iter().find(|(k, _)| k != "timezone") {
                return Err(Error::msg(format!("unknown option \"{k}\"")).hint("for a datetime, the option is \"TimeZone\""));
            }
            if opts.is_empty() {
                return Ok(vec![Value::Time(t.clone())]);
            }
            return set_field(t, "TimeZone", &opts[0].1).map(|v| vec![v]);
        }
        _ => {}
    }
    // numbers: datetime(x, "ConvertFrom", "posixtime") or datetime(y, m, d[, h, mi, s])
    let nums: Vec<&Value> = a.iter().take_while(|v| !matches!(v, Value::Str(_))).collect();
    let mut opts = options(a, nums.len())?;
    let zone = zone_option(&opts)?;
    opts.retain(|(k, _)| k != "timezone");
    if let Some((_, from)) = opts.iter().find(|(k, _)| k == "convertfrom") {
        crate::arity::at_most("datetime with \"ConvertFrom\"", 3, a.len())?;
        let x = nums.first().ok_or_else(|| Error::msg("missing the numbers to convert"))?.to_matrix()?;
        let secs = match from.as_str()?.to_lowercase().as_str() {
            "posixtime" => x,
            "datenum" => x.map(|d| (d - 719_529.0) * DAY),
            "excel" => x.map(|d| (d - 25_569.0) * DAY),
            "yyyymmdd" => x.map(|v| from_parts((v / 10_000.0).floor(), ((v / 100.0).floor()) % 100.0, v % 100.0, 0.0, 0.0, 0.0)),
            other => return Err(Error::msg(format!("cannot convert from \"{other}\"")).hint("use \"posixtime\", \"datenum\", \"excel\" or \"yyyymmdd\"")),
        };
        // posixtime counts UTC seconds; the others are clock times
        let posix = from.as_str()?.eq_ignore_ascii_case("posixtime");
        let secs = match &zone {
            Some(z) if !posix => secs.map(|t| z.to_utc(t)),
            _ => secs,
        };
        return Ok(vec![zoned(secs, zone)]);
    }
    if let Some((k, _)) = opts.first() {
        return Err(Error::msg(format!("unknown option \"{k}\"")).hint("with numbers, the options are \"ConvertFrom\" and \"TimeZone\""));
    }
    let ms: Vec<Matrix> = nums.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
    let ms: Vec<Matrix> = match ms.len() {
        // datetime([y m d]) or datetime([y m d h mi s]) rows
        1 if matches!(ms[0].cols, 3 | 6) => (0..ms[0].cols).map(|c| Matrix::col_vec((0..ms[0].rows).map(|r| ms[0].get(r, c)).collect())).collect(),
        3 | 6 => ms,
        _ => return Err(Error::msg("give datetime(y, m, d) or datetime(y, m, d, h, mi, s)").hint("or a date in text: datetime(\"2024-03-01\"), or datetime(\"now\")")),
    };
    let (r, c) = broadcast(&ms)?;
    let g = |i: usize, k: usize| ms.get(i).map_or(0.0, |m| at(m, k));
    let secs = (0..r * c).map(|k| from_parts(g(0, k), g(1, k), g(2, k), g(3, k), g(4, k), g(5, k))).map(|t| zone.as_ref().map_or(t, |z| z.to_utc(t))).collect();
    Ok(vec![zoned(Matrix::new(r, c, secs), zone)])
}

/// The zone of a `"TimeZone"` option: none for `""`.
fn zone_option(opts: &[(String, Value)]) -> Result<Option<Rc<Zone>>> {
    match opts.iter().find(|(k, _)| k == "timezone") {
        Some((_, v)) => zone_value(v),
        None => Ok(None),
    }
}

fn zone_value(v: &Value) -> Result<Option<Rc<Zone>>> {
    let name = v.as_str().map_err(|_| Error::msg("a time zone is text, such as \"Europe/Amsterdam\", \"UTC\" or \"+05:30\""))?;
    if name.trim().is_empty() { Ok(None) } else { crate::tz::zone(name).map(Some) }
}

/// `t.TimeZone`, `t.Format`-free fields of a time array.
pub(crate) fn get_field(t: &TimeArray, name: &str) -> Result<Value> {
    match (t.kind, name.to_lowercase().as_str()) {
        (TimeKind::Datetime, "timezone") => Ok(Value::Str(t.zone.as_ref().map_or(String::new(), |z| z.name.clone()))),
        (TimeKind::Datetime, _) => Err(Error::msg(format!("a datetime has no field `{name}`")).hint("datetimes have .TimeZone; for parts use year(t), month(t), hour(t), …")),
        (TimeKind::Duration, _) => Err(Error::msg(format!("a duration has no field `{name}`")).hint("convert with hours(d), minutes(d), seconds(d), …")),
    }
}

/// `t.TimeZone = z`. From a zone to another the instants stay and the clock times change;
/// giving an unzoned datetime a zone keeps its clock times (they become times in that zone);
/// `""` removes the zone and keeps the clock times.
pub(crate) fn set_field(t: &TimeArray, name: &str, v: &Value) -> Result<Value> {
    if t.kind != TimeKind::Datetime || !name.eq_ignore_ascii_case("timezone") {
        return Err(Error::msg(format!("cannot set `.{name}` on a {}", t.kind.name())).hint("only datetimes have a field to set: t.TimeZone = \"Europe/Amsterdam\""));
    }
    let new = zone_value(v)?;
    let secs = match (&t.zone, &new) {
        (Some(_), Some(_)) => t.secs.clone(),
        (None, Some(z)) => t.secs.map(|s| z.to_utc(s)),
        (Some(_), None) => t.local(),
        (None, None) => t.secs.clone(),
    };
    Ok(zoned(secs, new))
}

fn duration_builtin(a: &[Value]) -> Result<Vec<Value>> {
    if matches!(a.first(), Some(Value::Str(_) | Value::Strs(_) | Value::Time(_))) {
        crate::arity::at_most("duration of text or a duration", 1, a.len())?;
    }
    match a.first() {
        Some(Value::Str(_) | Value::Strs(_)) => {
            let (r, c, texts) = crate::strings::elems(&a[0]).expect("text");
            let secs = texts
                .iter()
                .map(|s| parse_duration(s).ok_or_else(|| Error::msg(format!("cannot read \"{s}\" as a duration")).hint("write hh:mm:ss, e.g. \"01:30:00\"")))
                .collect::<Result<Vec<_>>>()?;
            Ok(vec![duration(Matrix::new(r, c, secs))])
        }
        Some(Value::Time(t)) if t.kind == TimeKind::Duration => Ok(vec![Value::Time(t.clone())]),
        _ => {
            let ms: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
            let ms: Vec<Matrix> = match ms.len() {
                1 if matches!(ms[0].cols, 3) => (0..3).map(|c| Matrix::col_vec((0..ms[0].rows).map(|r| ms[0].get(r, c)).collect())).collect(),
                3 | 4 => ms,
                _ => return Err(Error::msg("give duration(h, mi, s) or duration(h, mi, s, ms)").hint("or hours(x), minutes(x), seconds(x), days(x)")),
            };
            let (r, c) = broadcast(&ms)?;
            let g = |i: usize, k: usize| ms.get(i).map_or(0.0, |m| at(m, k));
            let secs = (0..r * c).map(|k| g(0, k) * 3600.0 + g(1, k) * 60.0 + g(2, k) + g(3, k) / 1000.0).collect();
            Ok(vec![duration(Matrix::new(r, c, secs))])
        }
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "datetime",
        "datetime(\"2024-03-01 14:30\") — a date and time; datetime(\"now\"), datetime(y, m, d[, h, mi, s]),\n  datetime(s, \"InputFormat\", \"dd/MM/yyyy\"), datetime(x, \"ConvertFrom\", \"posixtime\"|\"datenum\"|\"excel\").\n  Any of them with \"TimeZone\", \"Europe/Amsterdam\" (or \"UTC\", \"+05:30\", \"local\"); t.TimeZone = z converts.\n  t2 - t1 is a duration; t + hours(2), t + 1 (days); compare with t > \"2024-01-01\"",
        |_, a, _| datetime_builtin(&a),
    );
    it.register("duration", "duration(h, mi, s) — a length of time; duration(\"01:30:00\"); also hours(x), minutes(x), …", |_, a, _| duration_builtin(&a));
    for (name, unit, help) in [
        ("milliseconds", 0.001, "milliseconds(x) — a duration of x ms; milliseconds(d) — a duration in ms"),
        ("seconds", 1.0, "seconds(x) — a duration of x seconds; seconds(d) — a duration in seconds"),
        ("minutes", 60.0, "minutes(x) — a duration of x minutes; minutes(d) — a duration in minutes"),
        ("hours", 3600.0, "hours(x) — a duration of x hours; hours(d) — a duration in hours"),
        ("days", DAY, "days(x) — a duration of x days (24 h); days(d) — a duration in days"),
        ("years", YEAR, "years(x) — a duration of x years (365.2425 days); years(d) — a duration in years"),
    ] {
        it.register(name, help, move |_, a, _| match arg(&a, 0)? {
            Value::Time(t) if t.kind == TimeKind::Duration => Ok(vec![Value::Num(t.secs.map(|s| s / unit))]),
            Value::Time(_) => Err(Error::msg(format!("{name}(t) needs a duration; for a datetime, subtract a start time first"))),
            v => Ok(vec![duration(v.to_matrix()?.map(|x| x * unit))]),
        });
    }
    type PartFn = fn(&Parts, f64) -> f64;
    let part_fns: [(&str, &str, PartFn); 7] = [
        ("year", "year(t) — the year of each datetime", |p, _| p.y as f64),
        ("month", "month(t) — the month (1–12) of each datetime", |p, _| p.mo as f64),
        ("day", "day(t) — the day of the month (1–31) of each datetime", |p, _| p.d as f64),
        ("hour", "hour(t) — the hour (0–23) of each datetime", |p, _| p.h as f64),
        ("minute", "minute(t) — the minute (0–59) of each datetime", |p, _| p.mi as f64),
        ("second", "second(t) — the second, with its fraction, of each datetime", |p, _| p.s),
        ("weekday", "weekday(t) — the day of the week, 1 = Sunday … 7 = Saturday", |_, t| weekday(t) as f64),
    ];
    for (name, help, f) in part_fns {
        it.register(name, help, move |_, a, _| {
            let t = time_arg(&a, 0, TimeKind::Datetime, name)?;
            Ok(vec![Value::Num(t.local().map(|s| if s.is_nan() { f64::NAN } else { f(&parts(s), s) }))])
        });
    }
    it.register("posixtime", "posixtime(t) — seconds since 1970-01-01 00:00:00 UTC (clock time for datetimes without a zone)", |_, a, _| {
        Ok(vec![Value::Num(time_arg(&a, 0, TimeKind::Datetime, "posixtime")?.secs.clone())])
    });
    it.register(
        "tzoffset",
        "[off, dst] = tzoffset(t) — the UTC offset of each zoned datetime as a duration, and the daylight saving part\n  (one hour, or zero); NaN for datetimes without a zone",
        |_, a, nargout| {
            let t = time_arg(&a, 0, TimeKind::Datetime, "tzoffset")?;
            let (off, dst) = match &t.zone {
                Some(z) => (t.secs.map(|s| if s.is_nan() { f64::NAN } else { z.offset(s) }), t.secs.map(|s| if s.is_nan() { f64::NAN } else if z.is_dst(s) { z.dst_part(s) } else { 0.0 })),
                None => (t.secs.map(|_| f64::NAN), t.secs.map(|_| f64::NAN)),
            };
            let mut out = vec![duration(off)];
            if nargout > 1 {
                out.push(duration(dst));
            }
            Ok(out)
        },
    );
    it.register("timezones", "timezones() — the IANA time zone names on this computer, as a string array;\n  timezones(\"Europe\") — those that start with a region", |_, a, _| {
        let prefix = match a.first() {
            Some(v) => v.as_str()?.to_string(),
            None => String::new(),
        };
        let names: Vec<String> = crate::tz::names().into_iter().filter(|n| n.to_lowercase().starts_with(&prefix.to_lowercase())).collect();
        Ok(vec![crate::strings::value(names.len(), 1, names)])
    });
    it.register("datenum", "datenum(t) — MATLAB serial day number (days since year 0)", |_, a, _| {
        Ok(vec![Value::Num(time_arg(&a, 0, TimeKind::Datetime, "datenum")?.secs.map(|s| s / DAY + 719_529.0))])
    });
    it.register("exceltime", "exceltime(t) — Excel serial day number (1900 date system)", |_, a, _| {
        Ok(vec![Value::Num(time_arg(&a, 0, TimeKind::Datetime, "exceltime")?.secs.map(|s| s / DAY + 25_569.0))])
    });
    it.register("isdatetime", "isdatetime(x) — true for datetime arrays", |_, a, _| {
        Ok(vec![Value::boolean(kind_of(arg(&a, 0)?) == Some(TimeKind::Datetime))])
    });
    it.register("isduration", "isduration(x) — true for duration arrays", |_, a, _| {
        Ok(vec![Value::boolean(kind_of(arg(&a, 0)?) == Some(TimeKind::Duration))])
    });
    it.register("isnat", "isnat(t) — true where a datetime is NaT (not a time)", |_, a, _| {
        let t = time_arg(&a, 0, TimeKind::Datetime, "isnat")?;
        Ok(vec![Value::Bool(t.secs.map(|x| x.is_nan() as u8 as f64))])
    });
    it.register("NaT", "NaT — not a time (a missing datetime); NaT(r, c) for an array", |_, a, _| {
        let (r, c) = crate::builtins::dims(&a)?;
        Ok(vec![datetime(Matrix::new(r, c, vec![f64::NAN; r * c]))])
    });
    it.register(
        "datestr",
        "datestr(t) / datestr(t, \"dd MMM yyyy HH:mm\") — datetimes as text (yyyy MM MMM dd eee HH mm ss SSS)",
        |_, a, _| {
            let t = time_arg(&a, 0, TimeKind::Datetime, "datestr")?;
            let fmt = match a.get(1) {
                Some(f) => f.as_str()?.to_string(),
                None => default_format(&t.local().data).to_string(),
            };
            let texts: Vec<String> = t.secs.data.iter().map(|&s| format_zoned(s, &fmt, t.zone.as_deref())).collect();
            Ok(vec![crate::strings::value(t.secs.rows, t.secs.cols, texts)])
        },
    );
    it.register(
        "dateshift",
        "dateshift(t, \"start\", unit) — the start of the year, month, day, hour or minute of each datetime;\n  dateshift(t, \"end\", unit) — its end; dateshift(t, \"start\", \"week\") starts on Sunday",
        |_, a, _| {
            let t = time_arg(&a, 0, TimeKind::Datetime, "dateshift")?;
            let which = arg(&a, 1)?.as_str()?.to_lowercase();
            let unit = arg(&a, 2)?.as_str()?.to_lowercase();
            let start = |s: f64| -> Result<f64> {
                let p = parts(s);
                Ok(match unit.trim_end_matches('s') {
                    "year" => from_parts(p.y as f64, 1.0, 1.0, 0.0, 0.0, 0.0),
                    "quarter" => from_parts(p.y as f64, ((p.mo - 1) / 3 * 3 + 1) as f64, 1.0, 0.0, 0.0, 0.0),
                    "month" => from_parts(p.y as f64, p.mo as f64, 1.0, 0.0, 0.0, 0.0),
                    "week" => (s / DAY).floor() * DAY - (weekday(s) - 1) as f64 * DAY,
                    "day" => (s / DAY).floor() * DAY,
                    "hour" => (s / 3600.0).floor() * 3600.0,
                    "minute" => (s / 60.0).floor() * 60.0,
                    "second" => s.floor(),
                    other => return Err(Error::msg(format!("unknown unit \"{other}\"")).hint("use year, quarter, month, week, day, hour, minute or second")),
                })
            };
            let next = |s: f64| -> Result<f64> {
                let p = parts(s);
                Ok(match unit.trim_end_matches('s') {
                    "year" => from_parts(p.y as f64 + 1.0, p.mo as f64, p.d as f64, 0.0, 0.0, 0.0),
                    "quarter" => from_parts(p.y as f64, p.mo as f64 + 3.0, p.d as f64, 0.0, 0.0, 0.0),
                    "month" => from_parts(p.y as f64, p.mo as f64 + 1.0, p.d as f64, 0.0, 0.0, 0.0),
                    "week" => s + 7.0 * DAY,
                    "day" => s + DAY,
                    "hour" => s + 3600.0,
                    "minute" => s + 60.0,
                    _ => s + 1.0,
                })
            };
            // on clock times, so the start of a day in a zone is its local midnight
            let secs = t
                .local()
                .data
                .iter()
                .map(|&s| {
                    if s.is_nan() {
                        return Ok(s);
                    }
                    let local = match which.as_str() {
                        "start" => start(s)?,
                        "end" => next(start(s)?)? - 1e-3,
                        other => return Err(Error::msg(format!("dateshift: \"{other}\" should be \"start\" or \"end\""))),
                    };
                    Ok(t.utc_of_local(local))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(vec![t.with_secs(Matrix::new(t.secs.rows, t.secs.cols, secs))])
        },
    );
}

// ---------------------------------------------------------------- axis ticks

/// Ticks for a datetime axis from `lo` to `hi` seconds: positions and labels, about
/// `target` of them, at calendar steps (seconds … years).
pub fn date_ticks(lo: f64, hi: f64, target: usize) -> (Vec<f64>, Vec<String>) {
    let span = (hi - lo).max(1e-3);
    let ideal = span / target.max(2) as f64;
    // (step in seconds, months per step)
    const STEPS: &[(f64, i64)] = &[
        (1.0, 0), (2.0, 0), (5.0, 0), (10.0, 0), (15.0, 0), (30.0, 0),
        (60.0, 0), (120.0, 0), (300.0, 0), (600.0, 0), (900.0, 0), (1800.0, 0),
        (3600.0, 0), (7200.0, 0), (10_800.0, 0), (21_600.0, 0), (43_200.0, 0),
        (DAY, 0), (2.0 * DAY, 0), (7.0 * DAY, 0), (14.0 * DAY, 0),
        (0.0, 1), (0.0, 2), (0.0, 3), (0.0, 6), (0.0, 12), (0.0, 24), (0.0, 60), (0.0, 120), (0.0, 240), (0.0, 600),
    ];
    let len = |&(s, m): &(f64, i64)| if m > 0 { m as f64 * 30.44 * DAY } else { s };
    let step = *STEPS.iter().find(|st| len(st) >= ideal).unwrap_or(&STEPS[STEPS.len() - 1]);
    let mut pos = Vec::new();
    if step.1 > 0 {
        let months = step.1;
        let p = parts(lo);
        let mut m = (p.y * 12 + p.mo - 1).div_euclid(months) * months;
        loop {
            let t = from_parts((m / 12) as f64, (m % 12 + 1) as f64, 1.0, 0.0, 0.0, 0.0);
            if t > hi + 1e-6 {
                break;
            }
            if t >= lo - 1e-6 {
                pos.push(t);
            }
            m += months;
        }
    } else {
        let s = step.0;
        // weeks start on Monday (1970-01-05 was one)
        let origin = if s == 7.0 * DAY || s == 14.0 * DAY { 4.0 * DAY } else { 0.0 };
        let mut t = ((lo - origin) / s).ceil() * s + origin;
        while t <= hi + 1e-6 && pos.len() < 1000 {
            pos.push(t);
            t += s;
        }
    }
    let span_days = span / DAY;
    let fmt = if step.1 >= 12 {
        "yyyy"
    } else if step.1 > 0 {
        "MMM yyyy"
    } else if step.0 >= DAY {
        if span_days > 300.0 { "yyyy-MM-dd" } else { "MMM dd" }
    } else if step.0 >= 60.0 {
        if span_days > 1.0 { "MMM dd HH:mm" } else { "HH:mm" }
    } else {
        "HH:mm:ss"
    };
    let labels = pos.iter().map(|&t| format_datetime(t, fmt)).collect();
    (pos, labels)
}

/// Ticks for a duration axis: nice numbers in the largest unit that fits, labelled with
/// the unit (`30 min`, `2 h`).
pub fn duration_ticks(lo: f64, hi: f64, target: usize) -> (Vec<f64>, Vec<String>) {
    let span = (hi - lo).abs().max(lo.abs().max(hi.abs())).max(1e-9);
    let (unit, name) = if span >= 2.0 * DAY {
        (DAY, "d")
    } else if span >= 2.0 * 3600.0 {
        (3600.0, "h")
    } else if span >= 120.0 {
        (60.0, "min")
    } else {
        (1.0, "s")
    };
    let t = crate::plot::ticks(lo / unit, hi / unit, target);
    let labels = t.iter().map(|&v| format!("{} {name}", crate::plot::fmt_tick(v))).collect();
    (t.into_iter().map(|v| v * unit).collect(), labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        for z in [-800_000, -1, 0, 59, 10_000, 20_000, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(days_from_civil(2023, 13, 1), days_from_civil(2024, 1, 1), "month 13 rolls over");
        assert_eq!(weekday(0.0), 5, "1970-01-01 was a Thursday");
    }

    #[test]
    fn parse_and_format() {
        let t = parse_datetime("2024-03-01 14:30:05.25").unwrap();
        assert_eq!(format_datetime(t, "yyyy-MM-dd HH:mm:ss.SSS"), "2024-03-01 14:30:05.250");
        assert_eq!(parse_datetime("2024-03-01T12:30:00Z"), parse_datetime("2024-03-01 12:30"));
        assert_eq!(parse_datetime("2024-03-01T14:30:00+02:00"), parse_datetime("2024-03-01 12:30"));
        assert_eq!(parse_datetime("01-Mar-2024"), parse_datetime("2024/03/01"));
        assert_eq!(parse_datetime("2023-02-29"), None, "not a leap year");
        assert_eq!(parse_datetime("3.5"), None);
        assert_eq!(parse_with_format("05/03/24 7:05", "dd/MM/yy H:mm"), parse_datetime("2024-03-05 07:05"));
        assert_eq!(format_datetime(t, "eee dd MMM yyyy"), "Fri 01 Mar 2024");
        assert_eq!(parse_duration("01:30:00"), Some(5400.0));
        assert_eq!(parse_duration("-00:00:01.5"), Some(-1.5));
        assert_eq!(format_duration(93_600.0, false), "26:00:00");
        assert_eq!(format_duration(-1.5, true), "-00:00:01.500");
        assert_eq!(default_format(&[0.0, DAY]), "yyyy-MM-dd");
        assert_eq!(default_format(&[0.0, 90.0]), "yyyy-MM-dd HH:mm:ss");
    }

    #[test]
    fn ticks_fall_on_calendar_steps() {
        let lo = parse_datetime("2024-01-15").unwrap();
        let hi = parse_datetime("2024-12-20").unwrap();
        let (p, l) = date_ticks(lo, hi, 8);
        assert_eq!(l.first().map(String::as_str), Some("Mar 2024"));
        assert!(p.iter().all(|&t| parts(t).d == 1 && parts(t).h == 0));
        let (_, l) = date_ticks(lo, lo + 6.0 * 3600.0, 6);
        assert_eq!(l[0], "00:00");
        assert_eq!(l[1], "01:00");
        let (p, l) = duration_ticks(0.0, 5400.0, 6);
        assert_eq!(p[1], 1200.0);
        assert_eq!(l[1], "20 min");
    }
}
