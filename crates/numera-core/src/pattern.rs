//! Text patterns, as MATLAB's `pattern` objects (R2020b): `digitsPattern`,
//! `lettersPattern`, `wildcardPattern`, … put together with `+` (one after the other) and
//! `|` (either), and used by `extract`, `contains`, `replace`, `split` and the other text
//! functions.
//!
//! A pattern is kept as a regular expression (for `fancy_regex`) and a description that
//! shows how it was built. Text joined to a pattern with `+` matches itself literally.

use crate::ast::BinOp;
use crate::containers::CellArray;
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct Pattern {
    /// The regular expression, always safe to put in a group or after another one.
    re: String,
    /// How the pattern was written, for display.
    desc: String,
}

impl Object for Pattern {
    fn class(&self) -> &'static str {
        "pattern"
    }
    fn display(&self, name: &str) -> String {
        format!("{name} = \n  pattern\n\n  Matching:\n\n    {}\n\n", self.desc)
    }
    fn describe(&self) -> String {
        "1×1 pattern".into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The pattern in `v`, if it holds one.
pub fn of(v: &Value) -> Option<Pattern> {
    object_ref::<Pattern>(v)
}

fn pat(re: String, desc: String) -> Value {
    object_val(Pattern { re, desc })
}

fn escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\^$.|?*+()[]{}#-&~".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// A pattern or a text (which matches itself) as (regular expression, description).
fn part(v: &Value) -> Result<(String, String)> {
    if let Some(p) = of(v) {
        return Ok((p.re, p.desc));
    }
    match v {
        Value::Str(s) | Value::Char(s) => Ok((escape(s), format!("\"{s}\""))),
        // several texts: any of them
        Value::Strs(a) => Ok((
            format!("(?:{})", a.data.iter().map(|s| escape(s)).collect::<Vec<_>>().join("|")),
            a.data.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(" | "),
        )),
        other => Err(Error::msg(format!("a pattern is built from patterns and text, not a {}", other.type_name()))),
    }
}

/// `p1 + p2` (one after the other) and `p1 | p2` (either), when one side is a pattern.
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    if !matches!(op, BinOp::Add | BinOp::Or) || (of(a).is_none() && of(b).is_none()) {
        return None;
    }
    Some((|| {
        let (x, dx) = part(a)?;
        let (y, dy) = part(b)?;
        Ok(match op {
            BinOp::Add => pat(format!("(?:{x})(?:{y})"), format!("{dx} + {dy}")),
            _ => pat(format!("(?:{x}|{y})"), format!("{dx} | {dy}")),
        })
    })())
}

// ---------------------------------------------------------------- building patterns

/// The optional counts of a pattern function: none (one or more), n (exactly n) or
/// min, max (Inf for no upper limit).
fn counts(a: &[Value], name: &str) -> Result<(String, String)> {
    let n = |v: &Value| -> Result<f64> {
        let x = v.as_scalar()?;
        if x < 0.0 || (x.fract() != 0.0 && x.is_finite()) {
            return Err(Error::msg(format!("{name}: the counts are whole numbers ≥ 0")));
        }
        Ok(x)
    };
    Ok(match a {
        [] => ("+".into(), name.to_string()),
        [k] => {
            let k = n(k)?;
            (format!("{{{}}}", k as u64), format!("{name}({})", k as u64))
        }
        [lo, hi] => {
            let (lo, hi) = (n(lo)?, n(hi)?);
            if hi.is_infinite() {
                (format!("{{{},}}", lo as u64), format!("{name}({}, Inf)", lo as u64))
            } else {
                (format!("{{{},{}}}", lo as u64, hi as u64), format!("{name}({}, {})", lo as u64, hi as u64))
            }
        }
        _ => return Err(Error::msg(format!("{name} takes at most two counts (min and max)"))),
    })
}

fn class_pattern(a: &[Value], name: &str, class: &str) -> Result<Vec<Value>> {
    let (q, desc) = counts(a, name)?;
    Ok(vec![pat(format!("{class}{q}"), desc)])
}

fn one_pattern(a: &[Value], name: &str) -> Result<(String, String)> {
    part(a.first().ok_or_else(|| Error::msg(format!("{name} needs a pattern")))?)
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register("pattern", "p = pattern(text) — a pattern that matches text itself; patterns join with + (one after the other) and | (either):\n  pattern(\"id\") + digitsPattern(3) matches \"id\" and three digits. Patterns work in extract, contains, startsWith, endsWith,\n  matches, count, replace, erase, split, extractBefore, extractAfter and extractBetween", |_, a, _| {
        let (re, desc) = one_pattern(&a, "pattern")?;
        Ok(vec![pat(re, desc)])
    });
    it.register("digitsPattern", "digitsPattern — one or more digits 0-9; digitsPattern(n) exactly n; digitsPattern(min, max) (max may be Inf)", |_, a, _| class_pattern(&a, "digitsPattern", "[0-9]"));
    it.register("lettersPattern", "lettersPattern — one or more letters (of any alphabet); lettersPattern(n); lettersPattern(min, max)", |_, a, _| class_pattern(&a, "lettersPattern", "\\p{L}"));
    it.register("alphanumericsPattern", "alphanumericsPattern — one or more letters or digits; alphanumericsPattern(n); alphanumericsPattern(min, max)", |_, a, _| class_pattern(&a, "alphanumericsPattern", "[\\p{L}\\p{N}]"));
    it.register("whitespacePattern", "whitespacePattern — one or more spaces, tabs or line ends; whitespacePattern(n); whitespacePattern(min, max)", |_, a, _| class_pattern(&a, "whitespacePattern", "\\s"));
    it.register("wildcardPattern", "wildcardPattern — any characters, as few as needed for the rest to match; wildcardPattern(n) exactly n characters;\n  wildcardPattern(min, max)", |_, a, _| {
        if a.is_empty() {
            return Ok(vec![pat("(?s:.*?)".into(), "wildcardPattern".into())]);
        }
        let (q, desc) = counts(&a, "wildcardPattern")?;
        Ok(vec![pat(format!("(?s:.{q}?)"), desc)])
    });
    it.register("characterListPattern", "characterListPattern(chars) — one of the characters in chars; characterListPattern(\"a\", \"f\") — one character from a to f", |_, a, _| {
        let text = |i: usize| a.get(i).and_then(Value::text).map(str::to_string).ok_or_else(|| Error::msg("characterListPattern takes text"));
        let esc = |s: &str| s.chars().map(|c| if "\\]^-[".contains(c) { format!("\\{c}") } else { c.to_string() }).collect::<String>();
        Ok(vec![match a.len() {
            1 => {
                let t = text(0)?;
                pat(format!("[{}]", esc(&t)), format!("characterListPattern(\"{t}\")"))
            }
            2 => {
                let (x, y) = (text(0)?, text(1)?);
                pat(format!("[{}-{}]", esc(&x), esc(&y)), format!("characterListPattern(\"{x}\", \"{y}\")"))
            }
            _ => return Err(Error::msg("characterListPattern takes a list of characters, or a first and a last")),
        }])
    });
    it.register("optionalPattern", "optionalPattern(p) — p or nothing", |_, a, _| {
        let (re, d) = one_pattern(&a, "optionalPattern")?;
        Ok(vec![pat(format!("(?:{re})?"), format!("optionalPattern({d})"))])
    });
    it.register("asManyOfPattern", "asManyOfPattern(p) — p repeated as many times as possible (also none); asManyOfPattern(p, min) at least min times;\n  asManyOfPattern(p, min, max)", |_, a, _| repeat(&a, "asManyOfPattern", ""));
    it.register("asFewOfPattern", "asFewOfPattern(p) — p repeated as few times as needed for the rest to match (also none); asFewOfPattern(p, min, max)", |_, a, _| repeat(&a, "asFewOfPattern", "?"));
    it.register("textBoundary", "textBoundary — the start or end of the text; textBoundary(\"start\"), textBoundary(\"end\")", |_, a, _| boundary(&a, "textBoundary", "(?:\\A|\\z)", "\\A", "\\z"));
    it.register("lineBoundary", "lineBoundary — the start or end of a line; lineBoundary(\"start\"), lineBoundary(\"end\")", |_, a, _| boundary(&a, "lineBoundary", "(?m:^|$)", "(?m:^)", "(?m:$)"));
    it.register("letterBoundary", "letterBoundary — where letters start or end; letterBoundary(\"start\"), letterBoundary(\"end\")", |_, a, _| {
        boundary(&a, "letterBoundary", "(?:(?<!\\p{L})(?=\\p{L})|(?<=\\p{L})(?!\\p{L}))", "(?<!\\p{L})(?=\\p{L})", "(?<=\\p{L})(?!\\p{L})")
    });
    it.register("lookAheadBoundary", "lookAheadBoundary(p) — a place followed by p (p itself is not part of the match)", |_, a, _| {
        let (re, d) = one_pattern(&a, "lookAheadBoundary")?;
        Ok(vec![pat(format!("(?={re})"), format!("lookAheadBoundary({d})"))])
    });
    it.register("lookBehindBoundary", "lookBehindBoundary(p) — a place that comes after p (p itself is not part of the match)", |_, a, _| {
        let (re, d) = one_pattern(&a, "lookBehindBoundary")?;
        Ok(vec![pat(format!("(?<={re})"), format!("lookBehindBoundary({d})"))])
    });
    it.register("regexpPattern", "regexpPattern(expr) — a pattern from a regular expression, as regexp reads it", |_, a, _| {
        let e = a.first().and_then(Value::text).ok_or_else(|| Error::msg("regexpPattern needs a regular expression as text"))?.to_string();
        fancy_regex::Regex::new(&e).map_err(|err| Error::msg(format!("regexpPattern: {err}")))?;
        Ok(vec![pat(format!("(?:{e})"), format!("regexpPattern(\"{e}\")"))])
    });
    it.register("caseInsensitivePattern", "caseInsensitivePattern(p) — p, matching capitals and small letters alike", |_, a, _| {
        let (re, d) = one_pattern(&a, "caseInsensitivePattern")?;
        Ok(vec![pat(format!("(?i:{re})"), format!("caseInsensitivePattern({d})"))])
    });
    it.register("caseSensitivePattern", "caseSensitivePattern(p) — p, telling capitals from small letters", |_, a, _| {
        let (re, d) = one_pattern(&a, "caseSensitivePattern")?;
        Ok(vec![pat(format!("(?-i:{re})"), format!("caseSensitivePattern({d})"))])
    });
    it.register("extract", "extract(str, pat) — the pieces of str that pat (a pattern or text) matches: a column for one text;\n  for a string array, one piece per element when each has exactly one, else a cell array of columns.\n  extract(str, pos) — the character at position pos", extract);

    // the text functions take patterns too
    for name in ["contains", "startsWith", "endsWith", "matches", "count", "replace", "erase", "split", "extractBefore", "extractAfter", "extractBetween"] {
        let old = it.builtin_fn(name);
        let help = it.builtin_help(name).unwrap_or("");
        it.register(name, help, move |it, a, nargout| {
            if a.iter().skip(1).any(|v| of(v).is_some()) {
                return with_pattern(name, &a);
            }
            match &old {
                Some(f) => f(it, a, nargout),
                None => Err(Error::msg(format!("{name} is not available"))),
            }
        });
    }
}

fn repeat(a: &[Value], name: &str, lazy: &str) -> Result<Vec<Value>> {
    let (re, d) = one_pattern(a, name)?;
    let (q, qd) = match &a[1..] {
        [] => ("*".to_string(), String::new()),
        rest => {
            let (q, _) = counts(rest, name)?;
            let shown: Vec<String> = rest.iter().map(|v| v.as_scalar().map(crate::strings::short_num).unwrap_or_default()).collect();
            // one count is a minimum here (asManyOfPattern(p, 2): two or more)
            let q = if rest.len() == 1 { format!("{{{},}}", rest[0].as_scalar()? as u64) } else { q };
            (q, format!(", {}", shown.join(", ")))
        }
    };
    Ok(vec![pat(format!("(?:{re}){q}{lazy}"), format!("{name}({d}{qd})"))])
}

fn boundary(a: &[Value], name: &str, both: &str, start: &str, end: &str) -> Result<Vec<Value>> {
    let which = a.first().and_then(Value::text).map(str::to_ascii_lowercase);
    Ok(vec![match which.as_deref() {
        None => pat(both.into(), name.into()),
        Some("start") => pat(start.into(), format!("{name}(\"start\")")),
        Some("end") => pat(end.into(), format!("{name}(\"end\")")),
        Some(o) => return Err(Error::msg(format!("{name}: \"start\" or \"end\", not \"{o}\""))),
    }])
}

// ---------------------------------------------------------------- using patterns

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Char,
    Str,
    Strs,
    Cell,
}

struct Texts {
    kind: Kind,
    rows: usize,
    cols: usize,
    data: Vec<String>,
}

fn texts(v: &Value) -> Result<Texts> {
    let one = |kind, s: &str| Texts { kind, rows: 1, cols: 1, data: vec![s.to_string()] };
    Ok(match v {
        Value::Char(s) => one(Kind::Char, s),
        Value::Str(s) => one(Kind::Str, s),
        Value::Strs(a) => Texts { kind: Kind::Strs, rows: a.rows, cols: a.cols, data: a.data.clone() },
        Value::Cell(c) => Texts {
            kind: Kind::Cell,
            rows: c.rows,
            cols: c.cols,
            data: c.data.iter().map(|x| x.text().map(str::to_string).ok_or_else(|| Error::msg("the cell array must hold text"))).collect::<Result<_>>()?,
        },
        other => return Err(Error::msg(format!("the text must be a string, characters or a cell array of text, not a {}", other.type_name()))),
    })
}

impl Texts {
    fn back(&self, out: Vec<String>) -> Value {
        match self.kind {
            Kind::Char => Value::Char(out.into_iter().next().unwrap_or_default()),
            Kind::Str => Value::Str(out.into_iter().next().unwrap_or_default()),
            Kind::Strs => crate::strings::value(self.rows, self.cols, out),
            Kind::Cell => Value::Cell(Rc::new(CellArray::new(self.rows, self.cols, out.into_iter().map(Value::Char).collect()))),
        }
    }
    fn bools(&self, out: Vec<bool>) -> Value {
        Value::Bool(Matrix::new(self.rows, self.cols, out.into_iter().map(|b| b as u8 as f64).collect()))
    }
    /// Pieces of one text: a column (a string array, or a cell for characters).
    fn column(&self, out: Vec<String>) -> Value {
        let n = out.len();
        match self.kind {
            Kind::Char | Kind::Cell => Value::Cell(Rc::new(CellArray::new(n, 1, out.into_iter().map(Value::Char).collect()))),
            _ if n == 1 => Value::Str(out.into_iter().next().unwrap_or_default()),
            _ if n == 0 => Value::Strs(Rc::new(crate::strings::StrArray { rows: 0, cols: 1, data: vec![] })),
            _ => crate::strings::value(n, 1, out),
        }
    }
    /// Nothing found: <missing> for strings, '' for characters.
    fn none(&self) -> String {
        if matches!(self.kind, Kind::Char | Kind::Cell) {
            String::new()
        } else {
            crate::strings::MISSING.to_string()
        }
    }
}

fn regex(re: &str) -> Result<fancy_regex::Regex> {
    fancy_regex::Regex::new(re).map_err(|e| Error::msg(format!("the pattern cannot be used: {e}")))
}

/// Every match of `re` in `s` as (start, end) byte positions.
fn all(re: &fancy_regex::Regex, s: &str) -> Result<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    for m in re.find_iter(s) {
        let m = m.map_err(|e| Error::msg(format!("pattern: {e}")))?;
        out.push((m.start(), m.end()));
    }
    Ok(out)
}

fn first(re: &fancy_regex::Regex, s: &str) -> Result<Option<(usize, usize)>> {
    Ok(re.find(s).map_err(|e| Error::msg(format!("pattern: {e}")))?.map(|m| (m.start(), m.end())))
}

/// True when "IgnoreCase", true is among the options.
fn ignore_case(opts: &[Value]) -> Result<bool> {
    let mut i = 0;
    let mut ic = false;
    while i + 1 < opts.len() {
        match opts[i].text() {
            Some(k) if k.eq_ignore_ascii_case("ignorecase") => ic = opts[i + 1].as_scalar()? != 0.0,
            Some(k) if k.eq_ignore_ascii_case("boundaries") => {}
            _ => return Err(Error::msg("the options are \"IgnoreCase\" and (for extractBetween) \"Boundaries\"")),
        }
        i += 2;
    }
    Ok(ic)
}

fn with_pattern(name: &str, a: &[Value]) -> Result<Vec<Value>> {
    let t = texts(a.first().ok_or_else(|| Error::msg(format!("{name} needs a text")))?)?;
    let arg = |i: usize| a.get(i).ok_or_else(|| Error::msg(format!("{name} needs more arguments")));
    let (p, _) = part(arg(1)?)?;
    let missing = |s: &str| crate::strings::is_missing(s);
    let out = match name {
        "contains" | "startsWith" | "endsWith" | "matches" | "count" => {
            let ic = if ignore_case(&a[2..])? { "(?i)" } else { "" };
            let re = regex(&match name {
                "startsWith" => format!("{ic}\\A(?:{p})"),
                "endsWith" => format!("{ic}(?:{p})\\z"),
                "matches" => format!("{ic}\\A(?:{p})\\z"),
                _ => format!("{ic}(?:{p})"),
            })?;
            if name == "count" {
                let n = t.data.iter().map(|s| if missing(s) { Ok(f64::NAN) } else { all(&re, s).map(|m| m.len() as f64) }).collect::<Result<Vec<_>>>()?;
                return Ok(vec![Value::Num(Matrix::new(t.rows, t.cols, n))]);
            }
            let found = t.data.iter().map(|s| if missing(s) { Ok(false) } else { first(&re, s).map(|m| m.is_some()) }).collect::<Result<Vec<_>>>()?;
            t.bools(found)
        }
        "replace" | "erase" => {
            let re = regex(&p)?;
            let new = if name == "replace" { arg(2)?.text().ok_or_else(|| Error::msg("replace: the new text must be text"))?.to_string() } else { String::new() };
            let out = t.data.iter().map(|s| if missing(s) { Ok(s.clone()) } else { Ok(re.replace_all(s, fancy_regex::NoExpand(&new)).into_owned()) }).collect::<Result<Vec<_>>>()?;
            t.back(out)
        }
        "split" => {
            if t.data.len() != 1 {
                return Err(Error::msg("split with a pattern takes one text"));
            }
            let s = &t.data[0];
            let re = regex(&p)?;
            let mut pieces = Vec::new();
            let mut at = 0;
            for (b, e) in all(&re, s)? {
                if e == b {
                    continue;
                }
                pieces.push(s[at..b].to_string());
                at = e;
            }
            pieces.push(s[at..].to_string());
            t.column(pieces)
        }
        "extractBefore" | "extractAfter" => {
            let re = regex(&p)?;
            let out = t
                .data
                .iter()
                .map(|s| {
                    if missing(s) {
                        return Ok(s.clone());
                    }
                    Ok(match first(&re, s)? {
                        Some((b, e)) => if name == "extractBefore" { s[..b].to_string() } else { s[e..].to_string() },
                        None => t.none(),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            t.back(out)
        }
        "extractBetween" => {
            let (q, _) = part(arg(2)?)?;
            let inclusive = a[3..].chunks(2).any(|kv| kv[0].text().is_some_and(|k| k.eq_ignore_ascii_case("boundaries")) && kv.get(1).and_then(Value::text).is_some_and(|v| v.eq_ignore_ascii_case("inclusive")));
            ignore_case(&a[3..])?;
            let (start, end) = (regex(&p)?, regex(&q)?);
            let mut per: Vec<Vec<String>> = Vec::new();
            for s in &t.data {
                let mut got = Vec::new();
                let mut at = 0;
                while at <= s.len() {
                    let Some((b, e)) = first_from(&start, s, at)? else { break };
                    let Some((b2, e2)) = first_from(&end, s, e)? else { break };
                    got.push(if inclusive { s[b..e2].to_string() } else { s[e..b2].to_string() });
                    at = if e2 > b { e2 } else { b + 1 };
                }
                per.push(got);
            }
            return Ok(vec![pieces(&t, per)]);
        }
        _ => return Err(Error::msg(format!("{name} does not take a pattern"))),
    };
    Ok(vec![out])
}

fn first_from(re: &fancy_regex::Regex, s: &str, from: usize) -> Result<Option<(usize, usize)>> {
    if from > s.len() {
        return Ok(None);
    }
    Ok(re.find_from_pos(s, from).map_err(|e| Error::msg(format!("pattern: {e}")))?.map(|m| (m.start(), m.end())))
}

/// The pieces found in each text: a column for one text; for several, the texts' shape
/// when each has exactly one piece, else a cell array of columns.
fn pieces(t: &Texts, per: Vec<Vec<String>>) -> Value {
    if t.data.len() == 1 && matches!(t.kind, Kind::Char | Kind::Str) {
        return t.column(per.into_iter().next().unwrap_or_default());
    }
    if per.iter().all(|p| p.len() == 1) {
        return t.back(per.into_iter().map(|mut p| p.remove(0)).collect());
    }
    let cols = per.into_iter().map(|p| t.column(p)).collect();
    Value::Cell(Rc::new(CellArray::new(t.rows, t.cols, cols)))
}

fn extract(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(a.first().ok_or_else(|| Error::msg("extract needs a text"))?)?;
    let what = a.get(1).ok_or_else(|| Error::msg("extract needs a pattern or a position"))?;
    if let Value::Num(m) = what {
        // extract(str, pos): the character at pos
        let k = m.data.first().copied().unwrap_or(0.0);
        let out = t
            .data
            .iter()
            .map(|s| {
                let n = s.chars().count();
                if k < 1.0 || k.fract() != 0.0 || k as usize > n {
                    return Err(Error::msg(format!("extract: position {k} is outside a text of {n} characters")));
                }
                Ok(s.chars().nth(k as usize - 1).map(String::from).unwrap_or_default())
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(vec![t.back(out)]);
    }
    let (p, _) = part(what)?;
    let re = regex(&p)?;
    let per = t.data.iter().map(|s| Ok(all(&re, s)?.into_iter().map(|(b, e)| s[b..e].to_string()).collect())).collect::<Result<Vec<Vec<String>>>>()?;
    Ok(vec![pieces(&t, per)])
}
