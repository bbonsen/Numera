//! Time zones for datetimes, read from the system's time zone database.
//!
//! A [`Zone`] is a fixed offset (`"UTC"`, `"+05:30"`) or an IANA zone (`"Europe/Amsterdam"`)
//! loaded from a TZif file in `/usr/share/zoneinfo` (or `$TZDIR`): its list of transitions,
//! and the POSIX rule in the file's footer (`CET-1CEST,M3.5.0,M10.5.0/3`) for times after the
//! last listed transition. No crate and no bundled database: macOS, Linux and the BSDs ship
//! the files. Windows has no such files; there the zones come from the ICU library Windows
//! ships (`icu.dll`, see [`icu`]). Where neither is found, named zones give an error with a
//! hint to use a fixed offset. `"local"` is the zone of `$TZ` or `/etc/localtime` (or ICU's).
//! `NUMERA_TZ_SOURCE=icu` uses ICU even where there are files, and `none` neither (to test
//! those paths).

mod icu;

use crate::error::{Error, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// One kind of local time: UTC offset in seconds, daylight saving, abbreviation.
#[derive(Clone, Debug, PartialEq)]
struct LocalType {
    off: i64,
    dst: bool,
    abbr: String,
}

/// `std offset [dst [offset] [,start[/time],end[/time]]]`
#[derive(Clone, Debug, PartialEq)]
struct Posix {
    std: LocalType,
    dst: Option<(LocalType, Rule, i64, Rule, i64)>,
}

/// The day of a POSIX transition rule.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    /// Mm.w.d: day d (0 = Sunday) of week w (5 = last) of month m.
    Month(i64, i64, i64),
    /// Jn: day n of the year, 1–365, never counting February 29.
    Julian(i64),
    /// n: day n of the year, 0–365, counting February 29.
    Day(i64),
}

#[derive(Debug, PartialEq)]
enum Kind {
    Fixed(i64),
    Tzif { times: Vec<i64>, idx: Vec<usize>, types: Vec<LocalType>, footer: Option<Box<Posix>> },
}

/// A time zone: its name as given (or as found for `"local"`) and its rules.
#[derive(Debug, PartialEq)]
pub struct Zone {
    pub name: String,
    kind: Kind,
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Rc<Zone>>> = RefCell::new(HashMap::new());
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    crate::time::days_from_civil(y, m, d)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

impl Rule {
    /// Days since 1970 of this rule's day in year `y`.
    fn day(self, y: i64) -> i64 {
        let jan1 = days_from_civil(y, 1, 1);
        match self {
            Rule::Julian(n) => jan1 + n - 1 + if is_leap(y) && n >= 60 { 1 } else { 0 },
            Rule::Day(n) => jan1 + n,
            Rule::Month(m, w, d) => {
                let first = days_from_civil(y, m, 1);
                // 1970-01-01 was a Thursday (4)
                let wd_first = (first + 4).rem_euclid(7);
                let mut day = first + (d - wd_first).rem_euclid(7) + (w - 1) * 7;
                let next = days_from_civil(y, m + 1, 1);
                while day >= next {
                    day -= 7;
                }
                day
            }
        }
    }
}

impl Posix {
    fn local_type(&self, t: i64) -> &LocalType {
        let Some((dst, start, start_time, end, end_time)) = &self.dst else { return &self.std };
        let year = crate::time::civil_from_days((t + self.std.off).div_euclid(86_400)).0;
        // transition instants in UTC: start is written in standard time, end in DST
        let on = |y: i64| start.day(y) * 86_400 + start_time - self.std.off;
        let off = |y: i64| end.day(y) * 86_400 + end_time - dst.off;
        let (a, b) = (on(year), off(year));
        let in_dst = if a < b { t >= a && t < b } else { !(t >= b && t < a) };
        if in_dst { dst } else { &self.std }
    }
}

fn parse_posix(s: &str) -> Option<Posix> {
    let b = s.as_bytes();
    let mut i = 0;
    let name = |i: &mut usize| -> Option<String> {
        if b.get(*i) == Some(&b'<') {
            let end = s[*i..].find('>')? + *i;
            let n = s[*i + 1..end].to_string();
            *i = end + 1;
            Some(n)
        } else {
            let start = *i;
            while *i < b.len() && b[*i].is_ascii_alphabetic() {
                *i += 1;
            }
            (*i - start >= 3).then(|| s[start..*i].to_string())
        }
    };
    // [+-]hh[:mm[:ss]], in seconds
    let hms = |i: &mut usize| -> Option<i64> {
        let sign = match b.get(*i) {
            Some(b'-') => {
                *i += 1;
                -1
            }
            Some(b'+') => {
                *i += 1;
                1
            }
            _ => 1,
        };
        let mut parts = [0i64; 3];
        for (k, p) in parts.iter_mut().enumerate() {
            if k > 0 {
                if b.get(*i) != Some(&b':') {
                    break;
                }
                *i += 1;
            }
            let start = *i;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
            *p = s[start..*i].parse().ok()?;
        }
        Some(sign * (parts[0] * 3600 + parts[1] * 60 + parts[2]))
    };
    let std_name = name(&mut i)?;
    // POSIX offsets are west-positive: local + offset = UTC
    let std_off = -hms(&mut i)?;
    let std = LocalType { off: std_off, dst: false, abbr: std_name };
    if i >= b.len() {
        return Some(Posix { std, dst: None });
    }
    let dst_name = name(&mut i)?;
    let dst_off = if i < b.len() && b[i] != b',' { -hms(&mut i)? } else { std_off + 3600 };
    let rule = |i: &mut usize| -> Option<(Rule, i64)> {
        if b.get(*i) != Some(&b',') {
            return None;
        }
        *i += 1;
        let num = |i: &mut usize| -> Option<i64> {
            let start = *i;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
            s[start..*i].parse().ok()
        };
        let r = match b.get(*i) {
            Some(b'M') => {
                *i += 1;
                let m = num(i)?;
                (b.get(*i) == Some(&b'.')).then_some(())?;
                *i += 1;
                let w = num(i)?;
                (b.get(*i) == Some(&b'.')).then_some(())?;
                *i += 1;
                Rule::Month(m, w, num(i)?)
            }
            Some(b'J') => {
                *i += 1;
                Rule::Julian(num(i)?)
            }
            _ => Rule::Day(num(i)?),
        };
        let time = if b.get(*i) == Some(&b'/') {
            *i += 1;
            hms(i)?
        } else {
            7200
        };
        Some((r, time))
    };
    // without rules, the US rules of 2007 are the POSIX default
    let (start, st, end, et) = match (rule(&mut i), rule(&mut i)) {
        (Some((a, at)), Some((b2, bt))) => (a, at, b2, bt),
        _ => (Rule::Month(3, 2, 0), 7200, Rule::Month(11, 1, 0), 7200),
    };
    Some(Posix { std, dst: Some((LocalType { off: dst_off, dst: true, abbr: dst_name }, start, st, end, et)) })
}

/// The transitions and types of a TZif file (version 1, or the 64-bit part of 2 and later).
fn parse_tzif(data: &[u8]) -> Option<Kind> {
    if data.len() < 44 || &data[..4] != b"TZif" {
        return None;
    }
    let be32 = |d: &[u8], at: usize| -> Option<u32> { Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?)) };
    let counts = |d: &[u8]| -> Option<[usize; 6]> {
        let mut c = [0usize; 6];
        for (k, x) in c.iter_mut().enumerate() {
            *x = be32(d, 20 + 4 * k)? as usize;
        }
        Some(c)
    };
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = counts(data)?;
    let v1_len = timecnt * 5 + typecnt * 6 + charcnt + leap * 8 + isstd + isut;
    let (block, wide) = if data[4] >= b'2' {
        let second = &data[44 + v1_len..];
        (second, true)
    } else {
        (data, false)
    };
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = counts(block)?;
    let tsize = if wide { 8 } else { 4 };
    let mut p = 44;
    let mut times = Vec::with_capacity(timecnt);
    for k in 0..timecnt {
        let at = p + k * tsize;
        let t = if wide { i64::from_be_bytes(block.get(at..at + 8)?.try_into().ok()?) } else { be32(block, at)? as i32 as i64 };
        times.push(t);
    }
    p += timecnt * tsize;
    let idx: Vec<usize> = block.get(p..p + timecnt)?.iter().map(|&x| x as usize).collect();
    p += timecnt;
    let raw_types: Vec<(i64, bool, usize)> = (0..typecnt)
        .map(|k| {
            let at = p + k * 6;
            Some((be32(block, at)? as i32 as i64, *block.get(at + 4)? != 0, *block.get(at + 5)? as usize))
        })
        .collect::<Option<_>>()?;
    p += typecnt * 6;
    let chars = block.get(p..p + charcnt)?;
    p += charcnt + leap * (tsize + 4) + isstd + isut;
    let types = raw_types
        .into_iter()
        .map(|(off, dst, ai)| {
            let abbr = chars.get(ai..).map(|c| c.split(|&x| x == 0).next().unwrap_or(&[])).unwrap_or(&[]);
            LocalType { off, dst, abbr: String::from_utf8_lossy(abbr).into_owned() }
        })
        .collect::<Vec<_>>();
    if types.is_empty() || idx.iter().any(|&i| i >= types.len()) {
        return None;
    }
    let footer = if wide {
        let rest = block.get(p..).unwrap_or(&[]);
        let text = String::from_utf8_lossy(rest);
        let line = text.trim_start_matches('\n').split('\n').next().unwrap_or("");
        if line.is_empty() { None } else { parse_posix(line).map(Box::new) }
    } else {
        None
    };
    Some(Kind::Tzif { times, idx, types, footer })
}

/// `NUMERA_TZ_SOURCE`: "icu" skips the files, "none" also ICU (a computer with neither).
fn source_is(s: &str) -> bool {
    std::env::var("NUMERA_TZ_SOURCE").is_ok_and(|v| v.eq_ignore_ascii_case(s))
}

fn icu_first() -> bool {
    source_is("icu") || source_is("none")
}

fn zoneinfo_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if icu_first() {
        return v;
    }
    if let Ok(d) = std::env::var("TZDIR") {
        v.push(d.into());
    }
    for d in ["/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo", "/etc/zoneinfo"] {
        v.push(d.into());
    }
    v
}

/// The IANA name of the computer's zone, if it can be found.
fn local_name() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':').to_string();
        if !tz.is_empty() {
            return Some(tz);
        }
    }
    let from_link = || {
        let target = std::fs::read_link("/etc/localtime").ok()?;
        let s = target.to_string_lossy();
        s.find("zoneinfo/").map(|i| s[i + 9..].to_string())
    };
    if icu_first() { icu::local_name() } else { from_link().or_else(icu::local_name) }
}

/// A fixed offset from text such as `+02:00`, `-0530`, `UTC+2`, `GMT-3`, `Z`.
fn fixed_offset(s: &str) -> Option<i64> {
    let u = s.trim().to_uppercase();
    if matches!(u.as_str(), "UTC" | "GMT" | "Z" | "ZULU" | "ETC/UTC" | "ETC/GMT" | "UCT" | "UNIVERSAL") {
        return Some(0);
    }
    let rest = u.strip_prefix("UTC").or_else(|| u.strip_prefix("GMT")).unwrap_or(&u);
    let (sign, digits) = match rest.as_bytes().first()? {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    let digits = digits.replace(':', "");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (i64, i64) = match digits.len() {
        1 | 2 => (digits.parse().ok()?, 0),
        3 | 4 => (digits[..digits.len() - 2].parse().ok()?, digits[digits.len() - 2..].parse().ok()?),
        _ => return None,
    };
    (h <= 18 && m < 60).then_some(sign * (h * 3600 + m * 60))
}

fn fmt_offset(off: i64) -> String {
    let sign = if off < 0 { '-' } else { '+' };
    let a = off.abs();
    format!("{sign}{:02}:{:02}", a / 3600, a % 3600 / 60)
}

/// The IANA zone names in the system database, sorted.
pub fn names() -> Vec<String> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || ["posix", "right", "posixrules", "localtime", "Factory"].contains(&name.as_str()) {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out);
            } else if std::fs::File::open(&p).and_then(|mut f| {
                let mut b = [0u8; 4];
                std::io::Read::read_exact(&mut f, &mut b).map(|_| b == *b"TZif")
            }).unwrap_or(false)
            {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    let mut out = Vec::new();
    match zoneinfo_dirs().into_iter().find(|d| d.is_dir()) {
        Some(root) => walk(&root, &root, &mut out),
        None => out = icu::names(),
    }
    out.sort();
    out.dedup();
    out
}

/// The zone of a name: `"UTC"`, an offset (`"+05:30"`), `"local"` or an IANA name. Zones are
/// cached per thread.
pub fn zone(name: &str) -> Result<Rc<Zone>> {
    let key = name.trim().to_string();
    if let Some(z) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(z);
    }
    let z = Rc::new(load(&key)?);
    CACHE.with(|c| c.borrow_mut().insert(key, z.clone()));
    Ok(z)
}

fn load(name: &str) -> Result<Zone> {
    if let Some(off) = fixed_offset(name) {
        let shown = if off == 0 && !name.starts_with(['+', '-']) { name.to_string() } else { fmt_offset(off) };
        return Ok(Zone { name: shown, kind: Kind::Fixed(off) });
    }
    let (lookup, shown) = if name.eq_ignore_ascii_case("local") || name.eq_ignore_ascii_case("system") {
        match local_name() {
            Some(n) => (n.clone(), n),
            None => return Ok(Zone { name: "UTC".into(), kind: Kind::Fixed(0) }),
        }
    } else {
        (name.to_string(), name.to_string())
    };
    let hint = "write a zone such as \"Europe/Amsterdam\", \"America/New_York\" or \"UTC\", or a fixed offset such as \"+05:30\"";
    if lookup.is_empty() || lookup.contains("..") || !lookup.chars().all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c)) {
        return Err(Error::msg(format!("\"{name}\" is not a time zone")).hint(hint));
    }
    // a POSIX rule given directly, e.g. TZ=CET-1CEST,M3.5.0,M10.5.0/3
    let dirs = zoneinfo_dirs();
    for d in &dirs {
        let p = d.join(&lookup);
        if let Ok(bytes) = std::fs::read(&p) {
            if let Some(kind) = parse_tzif(&bytes) {
                return Ok(Zone { name: shown, kind });
            }
        }
    }
    if let Some(p) = parse_posix(&lookup).filter(|p| p.dst.is_some() || lookup.bytes().any(|b| b.is_ascii_digit())) {
        return Ok(Zone { name: shown, kind: Kind::Tzif { times: vec![], idx: vec![], types: vec![p.std.clone()], footer: Some(Box::new(p)) } });
    }
    if let Some(kind) = icu::zone(&lookup) {
        return Ok(Zone { name: shown, kind });
    }
    if !dirs.iter().any(|d| d.is_dir()) && !icu::available() {
        return Err(Error::msg(format!("cannot look up the time zone \"{name}\": this computer has no time zone database")).hint(if cfg!(windows) {
            "Windows 10 version 1903 or later has one (icu.dll); here, use a fixed offset such as \"+01:00\" or \"UTC\""
        } else {
            "use a fixed offset such as \"+01:00\" or \"UTC\""
        }));
    }
    Err(Error::msg(format!("unknown time zone \"{name}\"")).hint(hint))
}

impl Zone {
    fn local_type(&self, t: i64) -> LocalType {
        match &self.kind {
            Kind::Fixed(off) => LocalType { off: *off, dst: false, abbr: if *off == 0 { "UTC".into() } else { fmt_offset(*off) } },
            Kind::Tzif { times, idx, types, footer } => {
                match times.partition_point(|&x| x <= t) {
                    0 => {
                        // before the first transition: the first standard type
                        if times.is_empty() {
                            if let Some(f) = footer {
                                return f.local_type(t).clone();
                            }
                        }
                        types.iter().find(|ty| !ty.dst).unwrap_or(&types[0]).clone()
                    }
                    k if k == times.len() && footer.is_some() => footer.as_ref().expect("footer").local_type(t).clone(),
                    k => types[idx[k - 1]].clone(),
                }
            }
        }
    }

    /// UTC offset in seconds at the instant `t` (seconds since 1970 UTC).
    pub fn offset(&self, t: f64) -> f64 {
        if !t.is_finite() {
            return 0.0;
        }
        self.local_type(t.floor() as i64).off as f64
    }

    /// Abbreviation (`CET`, `CEST`, `EST`) at the instant `t`.
    pub fn abbr(&self, t: f64) -> String {
        if !t.is_finite() {
            return String::new();
        }
        self.local_type(t.floor() as i64).abbr
    }

    /// Whether daylight saving time is in effect at the instant `t`.
    pub fn is_dst(&self, t: f64) -> bool {
        t.is_finite() && self.local_type(t.floor() as i64).dst
    }

    /// The instant of a local clock time. A time skipped by a change to daylight saving
    /// time moves forward by the gap; a time that happens twice is the first (DST) one.
    pub fn to_utc(&self, local: f64) -> f64 {
        if !local.is_finite() {
            return local;
        }
        // around a change the two candidate offsets are those of a day before and after
        let before = self.offset(local - 86_400.0);
        let after = self.offset(local + 86_400.0);
        let fits = |off: f64| self.offset(local - off) == off;
        match (fits(before), fits(after)) {
            (true, true) => (local - before).min(local - after),
            (true, false) => local - before,
            (false, true) => local - after,
            // skipped by the change: keep the offset from before it, which moves forward
            (false, false) => local - before,
        }
    }

    /// The local clock time of the instant `t`.
    pub fn to_local(&self, t: f64) -> f64 {
        t + self.offset(t)
    }

    /// How much daylight saving time adds at the instant `t`: the offset then minus the
    /// standard offset nearest before it (0 outside DST).
    pub fn dst_part(&self, t: f64) -> f64 {
        if !self.is_dst(t) {
            return 0.0;
        }
        (1..=400).map(|d| t - d as f64 * 86_400.0).find(|&s| !self.is_dst(s)).map_or(3600.0, |s| self.offset(t) - self.offset(s))
    }

    /// `+hh:mm` of an offset.
    pub fn offset_text(off: f64) -> String {
        fmt_offset(off as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> f64 {
        crate::time::parse_datetime(s).unwrap()
    }

    #[test]
    fn posix_rules() {
        let p = parse_posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let z = Zone { name: "x".into(), kind: Kind::Tzif { times: vec![], idx: vec![], types: vec![p.std.clone()], footer: Some(Box::new(p)) } };
        // 2024: DST from 31 March 01:00 UTC to 27 October 01:00 UTC
        assert_eq!(z.offset(t("2024-03-31 00:59")), 3600.0);
        assert_eq!(z.offset(t("2024-03-31 01:00")), 7200.0);
        assert_eq!(z.offset(t("2024-10-27 00:59")), 7200.0);
        assert_eq!(z.offset(t("2024-10-27 01:00")), 3600.0);
        assert_eq!(z.abbr(t("2024-07-01")), "CEST");
        // southern hemisphere: DST across the new year
        let p = parse_posix("<-03>3<-02>,M10.1.0/0,M3.4.0/0").unwrap();
        assert_eq!(p.std.abbr, "-03");
        let z = Zone { name: "s".into(), kind: Kind::Tzif { times: vec![], idx: vec![], types: vec![p.std.clone()], footer: Some(Box::new(p)) } };
        assert_eq!(z.offset(t("2024-01-15")), -7200.0);
        assert_eq!(z.offset(t("2024-06-15")), -10800.0);
        assert!(parse_posix("UTC0").unwrap().dst.is_none());
        assert_eq!(parse_posix("<+0530>-5:30").unwrap().std.off, 19_800);
    }

    #[test]
    fn local_to_utc_across_changes() {
        let p = parse_posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        let z = Zone { name: "ny".into(), kind: Kind::Tzif { times: vec![], idx: vec![], types: vec![p.std.clone()], footer: Some(Box::new(p)) } };
        assert_eq!(z.to_utc(t("2024-07-01 12:00")), t("2024-07-01 16:00"));
        assert_eq!(z.to_utc(t("2024-01-01 12:00")), t("2024-01-01 17:00"));
        // 02:30 on 10 March 2024 does not exist: it moves forward to 03:30 EDT (07:30 UTC)
        assert_eq!(z.to_utc(t("2024-03-10 02:30")), t("2024-03-10 07:30"));
        // 01:30 on 3 November happens twice: the first is EDT (05:30 UTC)
        assert_eq!(z.to_utc(t("2024-11-03 01:30")), t("2024-11-03 05:30"));
        for s in ["2024-03-10 01:59", "2024-03-10 03:00", "2024-11-03 02:00", "2024-06-30 23:00"] {
            assert_eq!(z.to_local(z.to_utc(t(s))), t(s), "{s}");
        }
    }

    #[test]
    fn fixed_and_names() {
        assert_eq!(fixed_offset("+05:30"), Some(19_800));
        assert_eq!(fixed_offset("UTC-3"), Some(-10_800));
        assert_eq!(fixed_offset("-0800"), Some(-28_800));
        assert_eq!(fixed_offset("Europe/Paris"), None);
        assert_eq!(zone("+05:30").unwrap().name, "+05:30");
        assert!(zone("../etc/passwd").is_err());
        // without a time zone database (Windows) the hint is to use a fixed offset
        let hint = zone("Mars/Olympus_Mons").unwrap_err().hint.unwrap();
        assert!(hint.contains("Europe/Amsterdam") || hint.contains("fixed offset"), "{hint}");
    }

    /// The ICU path (Windows) against the TZif files, where both are there (macOS).
    #[test]
    fn icu_matches_tzif() {
        if !icu::available() || !std::path::Path::new("/usr/share/zoneinfo/Europe/Amsterdam").exists() {
            return;
        }
        let names = icu::names();
        assert!(names.iter().any(|n| n == "Europe/Amsterdam"), "{} names", names.len());
        assert!(icu::zone("Mars/Olympus_Mons").is_none(), "an unknown name is not GMT");
        for name in ["Europe/Amsterdam", "America/New_York", "Asia/Kolkata", "Australia/Sydney", "Europe/London", "America/Sao_Paulo", "Pacific/Chatham", "Africa/Casablanca"] {
            let files = load(name).unwrap();
            let ours = Zone { name: name.into(), kind: icu::zone(name).unwrap() };
            // every 5 days and 7 hours from 1950 to 2080
            let mut t = t("1950-01-01");
            while t < 3_471_292_800.0 {
                assert_eq!(ours.offset(t), files.offset(t), "{name} at {t}");
                assert_eq!(ours.is_dst(t), files.is_dst(t), "{name} DST at {t}");
                t += 5.0 * 86_400.0 + 7.0 * 3600.0;
            }
        }
        let z = Zone { name: "Europe/Amsterdam".into(), kind: icu::zone("Europe/Amsterdam").unwrap() };
        assert_eq!((z.abbr(t("2024-01-15")), z.abbr(t("2024-07-15"))), ("CET".into(), "CEST".into()));
        let k = Zone { name: "Asia/Kolkata".into(), kind: icu::zone("Asia/Kolkata").unwrap() };
        assert_eq!(k.abbr(t("2024-01-15")), "+0530");
    }

    /// Uses the system database where there is one.
    #[test]
    fn system_zones() {
        let Ok(z) = zone("Europe/Amsterdam") else { return };
        assert_eq!(z.offset(t("2024-01-15 12:00")), 3600.0);
        assert_eq!(z.offset(t("2024-07-15 12:00")), 7200.0);
        assert_eq!(z.abbr(t("2024-07-15 12:00")), "CEST");
        // far past the last listed transition: the footer rule
        assert_eq!(z.offset(t("2100-07-15 12:00")), 7200.0);
        // 1937: Amsterdam Mean Time +00:19:32 (or +00:20); just check it is not CET
        assert_ne!(z.offset(t("1930-01-15 12:00")), 3600.0);
        let k = zone("Asia/Kolkata").unwrap();
        assert_eq!(k.offset(t("2024-07-15")), 19_800.0);
        let ny = zone("America/New_York").unwrap();
        assert_eq!(ny.to_utc(t("2024-03-10 02:30")), t("2024-03-10 07:30"));
    }
}
