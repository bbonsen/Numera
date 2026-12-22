//! Regular expressions (`regexp`, `regexpi`, `regexprep`) and text padding (`pad`, `strip`).
//!
//! Patterns use MATLAB's syntax, which is close to Perl's: lookaround, backreferences,
//! named tokens `(?<name>…)` and the word anchors `\<` and `\>`. As in MATLAB, `.` matches
//! a newline and `^`/`$` anchor the whole text unless "dotexceptnewline" or "lineanchors"
//! is given. Positions count characters from 1.

use super::arg;
use crate::containers::{CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use fancy_regex::{Captures, Regex, RegexBuilder};
use std::rc::Rc;

/// How texts come and go: character rows, or strings.
#[derive(Clone, Copy, PartialEq)]
enum Txt {
    Char,
    Str,
}

impl Txt {
    fn one(self, s: String) -> Value {
        match self {
            Txt::Char => Value::Char(s),
            Txt::Str => Value::Str(s),
        }
    }
    /// A 1×n list of texts: a cell array of character rows, or a string array.
    fn list(self, v: Vec<String>) -> Value {
        match self {
            Txt::Char => Value::Cell(Rc::new(CellArray::row(v.into_iter().map(Value::Char).collect()))),
            Txt::Str if v.is_empty() => Value::Strs(Rc::new(crate::strings::StrArray { rows: 1, cols: 0, data: vec![] })),
            Txt::Str => crate::strings::value(1, v.len(), v),
        }
    }
}

/// The texts of a regexp input: one text, or several (a cell array or string array) whose
/// results come back in a cell array of the same shape.
struct Texts {
    many: Option<(usize, usize)>,
    data: Vec<String>,
    kind: Txt,
    /// several texts came in a cell array (so `regexprep` gives a cell array back)
    cell: bool,
}

fn texts(v: &Value, what: &str) -> Result<Texts> {
    Ok(match v {
        Value::Char(s) => Texts { many: None, data: vec![s.clone()], kind: Txt::Char, cell: false },
        Value::Str(s) => Texts { many: None, data: vec![s.clone()], kind: Txt::Str, cell: false },
        Value::Strs(a) => Texts { many: Some((a.rows, a.cols)), data: a.data.clone(), kind: Txt::Str, cell: false },
        Value::Cell(c) => {
            let data = c
                .data
                .iter()
                .map(|x| match x {
                    Value::Char(s) | Value::Str(s) => Ok(s.clone()),
                    Value::Num(m) if m.is_empty() => Ok(String::new()),
                    other => Err(Error::msg(format!("{what} must be text, found a {} in the cell array", other.type_name()))),
                })
                .collect::<Result<Vec<_>>>()?;
            Texts { many: Some((c.rows, c.cols)), data, kind: Txt::Char, cell: true }
        }
        Value::Num(m) if m.is_empty() => Texts { many: None, data: vec![String::new()], kind: Txt::Char, cell: false },
        other => return Err(Error::msg(format!("{what} must be text, got a {}", other.type_name()))),
    })
}

/// MATLAB pattern syntax to the regex crate's: `\<` and `\>` are word starts and ends.
fn translate(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    let mut it = p.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('<') => out.push_str(r"\b(?=\w)"),
                Some('>') => out.push_str(r"\b(?<=\w)"),
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push_str(r"\\"),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Flags {
    ignore_case: bool,
    once: bool,
    empty: bool,
    dot_all: bool,
    line_anchors: bool,
    free_spacing: bool,
}

fn compile(p: &str, f: &Flags) -> Result<Regex> {
    let mut b = RegexBuilder::new(&translate(p));
    b.case_insensitive(f.ignore_case).dot_matches_new_line(f.dot_all).multi_line(f.line_anchors).verbose_mode(f.free_spacing);
    b.build().map_err(|e| Error::msg(format!("invalid regular expression \"{p}\": {e}")))
}

/// The matches of `re` in `s`, MATLAB-style: empty matches are skipped unless asked for.
fn find_all<'t>(re: &Regex, s: &'t str, f: &Flags) -> Result<Vec<Captures<'t>>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos <= s.len() {
        let Some(c) = re.captures_from_pos(s, pos).map_err(|e| Error::msg(format!("regular expression failed: {e}")))? else { break };
        let m = c.get(0).expect("whole match");
        let (st, en) = (m.start(), m.end());
        let empty = st == en;
        if !empty || f.empty {
            out.push(c);
            if f.once {
                break;
            }
        }
        pos = if empty { st + s[st..].chars().next().map_or(1, char::len_utf8) } else { en };
    }
    Ok(out)
}

/// The 1-based character position of byte offset `b` in `s`.
fn char_pos(s: &str, b: usize) -> f64 {
    s[..b].chars().count() as f64
}

const KEYS: &[&str] = &["start", "end", "tokenextents", "match", "tokens", "names", "split"];

/// All seven regexp results for one text; `selected` picks and orders them.
fn regexp_one(re: &Regex, s: &str, f: &Flags, kind: Txt) -> Result<Vec<Value>> {
    let caps = find_all(re, s, f)?;
    let ngroups = re.captures_len() - 1;
    let names: Vec<(usize, String)> = re.capture_names().enumerate().filter_map(|(i, n)| n.map(|n| (i, n.to_string()))).collect();
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    let mut extents = Vec::new();
    let mut matches = Vec::new();
    let mut tokens = Vec::new();
    let mut name_vals: Vec<Vec<Value>> = Vec::new();
    let mut split = Vec::new();
    let mut last = 0;
    for c in &caps {
        let m = c.get(0).expect("whole match");
        starts.push(char_pos(s, m.start()) + 1.0);
        ends.push(char_pos(s, m.end()));
        matches.push(m.as_str().to_string());
        split.push(s[last..m.start()].to_string());
        last = m.end();
        // without groups, the token is the whole match (MATLAB)
        let groups: Vec<Option<fancy_regex::Match>> = if ngroups == 0 { vec![Some(m)] } else { (1..=ngroups).map(|g| c.get(g)).collect() };
        let ext: Vec<[f64; 2]> = groups
            .iter()
            .map(|g| match g {
                Some(g) => [char_pos(s, g.start()) + 1.0, char_pos(s, g.end())],
                None => [char_pos(s, m.start()) + 1.0, char_pos(s, m.start())],
            })
            .collect();
        let mut em = Matrix::zeros(ext.len(), 2);
        for (k, e) in ext.iter().enumerate() {
            em.set(k, 0, e[0]);
            em.set(k, 1, e[1]);
        }
        extents.push(Value::Num(em));
        tokens.push(kind.list(groups.iter().map(|g| g.map_or(String::new(), |g| g.as_str().to_string())).collect()));
        name_vals.push(names.iter().map(|(i, _)| kind.one(c.get(*i).map_or(String::new(), |g| g.as_str().to_string()))).collect());
    }
    split.push(s[last..].to_string());
    let fields: Vec<String> = names.iter().map(|(_, n)| n.clone()).collect();
    let row = |v: Vec<f64>| Value::Num(if v.is_empty() { Matrix::zeros(1, 0) } else { Matrix::row_vec(v) });
    let cells = |v: Vec<Value>| Value::Cell(Rc::new(CellArray::row(v)));
    if f.once {
        let found = !caps.is_empty();
        let names_v = if fields.is_empty() || found {
            StructArray { nd: Vec::new(), class: None, rows: 1, cols: 1, fields: fields.clone(), elems: vec![name_vals.pop().unwrap_or_else(|| fields.iter().map(|_| kind.one(String::new())).collect())] }
        } else {
            StructArray { nd: Vec::new(), class: None, rows: 0, cols: 0, fields: fields.clone(), elems: vec![] }
        };
        return Ok(vec![
            if found { Value::scalar(starts[0]) } else { Value::Num(Matrix::empty()) },
            if found { Value::scalar(ends[0]) } else { Value::Num(Matrix::empty()) },
            extents.pop().unwrap_or(Value::Num(Matrix::zeros(0, 2))),
            if found { kind.one(matches.remove(0)) } else { kind.one(String::new()) },
            tokens.pop().unwrap_or_else(|| Value::Cell(Rc::new(CellArray::new(1, 0, vec![])))),
            Value::Struct(Rc::new(names_v)),
            kind.list(split),
        ]);
    }
    let n = caps.len();
    let names_v = if fields.is_empty() {
        StructArray { nd: Vec::new(), class: None, rows: 1, cols: 1, fields: vec![], elems: vec![vec![]] }
    } else if n == 0 {
        StructArray { nd: Vec::new(), class: None, rows: 0, cols: 0, fields, elems: vec![] }
    } else {
        StructArray { nd: Vec::new(), class: None, rows: 1, cols: n, fields, elems: name_vals }
    };
    Ok(vec![row(starts), row(ends), cells(extents), kind.list(matches), cells(tokens), Value::Struct(Rc::new(names_v)), kind.list(split)])
}

/// Read options of regexp/regexprep; returns the output keys asked for (regexp) and the
/// flags. A number among regexprep's options replaces only that match.
fn options(a: &[Value], from: usize, name: &str) -> Result<(Vec<usize>, Flags, Option<usize>)> {
    let mut f = Flags { ignore_case: name == "regexpi", once: false, empty: false, dot_all: true, line_anchors: false, free_spacing: false };
    let mut keys = Vec::new();
    let mut nth = None;
    for v in &a[from.min(a.len())..] {
        if let Value::Num(m) = v {
            if name == "regexprep" && m.is_scalar() && m.data[0] >= 1.0 && m.data[0].fract() == 0.0 {
                nth = Some(m.data[0] as usize);
                continue;
            }
        }
        let Some(o) = v.text() else { return Err(Error::msg(format!("{name}: options must be text, got a {}", v.type_name()))) };
        match o.to_lowercase().as_str() {
            "once" => f.once = true,
            "ignorecase" => f.ignore_case = true,
            "matchcase" => f.ignore_case = false,
            "emptymatch" => f.empty = true,
            "noemptymatch" => f.empty = false,
            "dotall" => f.dot_all = true,
            "dotexceptnewline" => f.dot_all = false,
            "lineanchors" => f.line_anchors = true,
            "stringanchors" => f.line_anchors = false,
            "freespacing" => f.free_spacing = true,
            "literalspacing" => f.free_spacing = false,
            "warnings" | "preservecase" => {}
            k if name != "regexprep" && KEYS.contains(&k) => keys.push(KEYS.iter().position(|x| *x == k).expect("key")),
            other => {
                return Err(Error::msg(format!("{name}: unknown option \"{other}\"")).hint(
                    "outputs: \"match\", \"tokens\", \"names\", \"start\", \"end\", \"split\", \"tokenExtents\"; options: \"once\", \"ignorecase\", \"emptymatch\", \"lineanchors\", \"dotexceptnewline\"",
                ))
            }
        }
    }
    Ok((keys, f, nth))
}

fn regexp(a: &[Value], nargout: usize, name: &str) -> Result<Vec<Value>> {
    if a.len() < 2 {
        return Err(Error::msg(format!("{name}(str, expression) needs the text and the pattern")));
    }
    let t = texts(arg(a, 0)?, "the text")?;
    let pat = arg(a, 1)?.text().ok_or_else(|| Error::msg("the pattern must be one text").hint("for several patterns call regexp once per pattern"))?.to_string();
    let (keys, f, _) = options(a, 2, name)?;
    let re = compile(&pat, &f)?;
    let order: Vec<usize> = if keys.is_empty() { (0..KEYS.len()).collect() } else { keys };
    let order = &order[..order.len().min(nargout.max(1))];
    let per: Vec<Vec<Value>> = t.data.iter().map(|s| regexp_one(&re, s, &f, t.kind)).collect::<Result<_>>()?;
    Ok(order
        .iter()
        .map(|&k| match t.many {
            None => per[0][k].clone(),
            Some((r, c)) => Value::Cell(Rc::new(CellArray::new(r, c, per.iter().map(|p| p[k].clone()).collect()))),
        })
        .collect())
}

/// Expand a MATLAB replacement: `$0` the match, `$N` token N, `$<name>` a named token,
/// and the escapes `\n`, `\t`, `\\`, `\$`.
fn expand(rep: &str, c: &Captures, re: &Regex) -> String {
    let mut out = String::new();
    let ch: Vec<char> = rep.chars().collect();
    let mut i = 0;
    while i < ch.len() {
        match ch[i] {
            '$' if i + 1 < ch.len() && ch[i + 1].is_ascii_digit() => {
                let mut j = i + 1;
                while j < ch.len() && ch[j].is_ascii_digit() {
                    j += 1;
                }
                let n: usize = ch[i + 1..j].iter().collect::<String>().parse().unwrap_or(0);
                // MATLAB reads one digit unless the token exists
                let (n, j) = if n < re.captures_len() { (n, j) } else { (ch[i + 1].to_digit(10).unwrap_or(0) as usize, i + 2) };
                out.push_str(c.get(n).map_or("", |m| m.as_str()));
                i = j;
            }
            '$' if i + 1 < ch.len() && (ch[i + 1] == '<' || ch[i + 1] == '{') => {
                let close = if ch[i + 1] == '<' { '>' } else { '}' };
                match ch[i + 2..].iter().position(|&x| x == close) {
                    Some(p) => {
                        let nm: String = ch[i + 2..i + 2 + p].iter().collect();
                        out.push_str(c.name(&nm).map_or("", |m| m.as_str()));
                        i += p + 3;
                    }
                    None => {
                        out.push('$');
                        i += 1;
                    }
                }
            }
            '\\' if i + 1 < ch.len() => {
                out.push(match ch[i + 1] {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
                i += 2;
            }
            x => {
                out.push(x);
                i += 1;
            }
        }
    }
    out
}

fn replace_one(s: &str, re: &Regex, rep: &str, f: &Flags, nth: Option<usize>) -> Result<String> {
    let caps = find_all(re, s, &Flags { once: f.once && nth.is_none(), ..*f })?;
    let mut out = String::new();
    let mut last = 0;
    for (k, c) in caps.iter().enumerate() {
        if nth.is_some_and(|n| n != k + 1) {
            continue;
        }
        let m = c.get(0).expect("whole match");
        out.push_str(&s[last..m.start()]);
        out.push_str(&expand(rep, c, re));
        last = m.end();
    }
    out.push_str(&s[last..]);
    Ok(out)
}

/// A list of texts from a pattern or replacement argument (one text or several).
fn text_list(v: &Value, what: &str) -> Result<Vec<String>> {
    Ok(texts(v, what)?.data)
}

pub fn register(it: &mut Interpreter) {
    for name in ["regexp", "regexpi"] {
        let help = if name == "regexp" {
            "regexp(str, expr) — match a regular expression; outputs [start, end, tokenExtents, match, tokens, names, split] in that order,\n  or name them: regexp(str, expr, \"match\", \"tokens\", …). Options: \"once\" (first match, no cell array), \"ignorecase\",\n  \"emptymatch\", \"lineanchors\", \"dotexceptnewline\", \"freespacing\". str may be a cell array or string array: results in a cell array.\n  Syntax: lookaround, backreferences \\1, named tokens (?<name>…), word anchors \\< \\>"
        } else {
            "regexpi(str, expr, …) — regexp ignoring case; see help(\"regexp\")"
        };
        it.register(name, help, move |_, a, nargout| regexp(&a, nargout, name));
    }
    it.register(
        "regexprep",
        "regexprep(str, expr, rep) — replace every match of a regular expression; in rep, $0 is the match, $1… the tokens, $<name> a named token.\n  Options: \"once\", \"ignorecase\", a number N (replace only the N-th match). Several patterns and replacements (cell arrays) apply in turn",
        |_, a, _| {
            if a.len() < 3 {
                return Err(Error::msg("regexprep(str, expr, rep) needs the text, the pattern and the replacement"));
            }
            let t = texts(arg(&a, 0)?, "the text")?;
            let pats = text_list(arg(&a, 1)?, "the pattern")?;
            let reps = text_list(arg(&a, 2)?, "the replacement")?;
            if reps.len() != 1 && reps.len() != pats.len() {
                return Err(Error::msg(format!("{} patterns but {} replacements", pats.len(), reps.len())).hint("give one replacement, or one per pattern"));
            }
            let (_, f, nth) = options(&a, 3, "regexprep")?;
            let res: Vec<Regex> = pats.iter().map(|p| compile(p, &f)).collect::<Result<_>>()?;
            let out: Vec<String> = t
                .data
                .iter()
                .map(|s| {
                    let mut s = s.clone();
                    for (k, re) in res.iter().enumerate() {
                        s = replace_one(&s, re, &reps[if reps.len() == 1 { 0 } else { k }], &f, nth)?;
                    }
                    Ok(s)
                })
                .collect::<Result<_>>()?;
            Ok(vec![match t.many {
                None => t.kind.one(out.into_iter().next().unwrap_or_default()),
                Some((r, c)) if t.cell => Value::Cell(Rc::new(CellArray::new(r, c, out.into_iter().map(Value::Char).collect()))),
                Some((r, c)) => crate::strings::value(r, c, out),
            }])
        },
    );
    it.register(
        "pad",
        "pad(s) — pad strings with spaces to the length of the longest; pad(s, n) — to n characters;\n  pad(s, n, side) with side \"right\" (default), \"left\" or \"both\"; pad(s, n, side, c) pads with the character c",
        |_, a, _| {
            let t = texts(arg(&a, 0)?, "the text")?;
            let mut n: Option<usize> = None;
            let mut side = "right".to_string();
            let mut fill = ' ';
            let mut rest = a[1..].iter();
            if let Some(Value::Num(m)) = a.get(1) {
                let v = m.as_scalar().ok_or_else(|| Error::msg("the length must be a number"))?;
                if v < 0.0 || v.fract() != 0.0 {
                    return Err(Error::msg("the length must be a non-negative whole number"));
                }
                crate::alloc::numel_of(&[v.min(1e19) as usize], 4)?;
                n = Some(v as usize);
                rest.next();
            }
            if let Some(v) = rest.next() {
                side = v.text().ok_or_else(|| Error::msg("the side must be \"left\", \"right\" or \"both\""))?.to_lowercase();
            }
            if let Some(v) = rest.next() {
                let c = v.text().unwrap_or("");
                let mut cs = c.chars();
                fill = match (cs.next(), cs.next()) {
                    (Some(c), None) => c,
                    _ => return Err(Error::msg("the padding must be one character")),
                };
            }
            if rest.next().is_some() {
                return Err(Error::msg("pad takes at most 4 arguments"));
            }
            if !matches!(side.as_str(), "left" | "right" | "both") {
                return Err(Error::msg(format!("unknown side \"{side}\"")).hint("use \"left\", \"right\" or \"both\""));
            }
            let width = n.unwrap_or_else(|| t.data.iter().map(|s| s.chars().count()).max().unwrap_or(0));
            let out: Vec<String> = t
                .data
                .iter()
                .map(|s| {
                    let len = s.chars().count();
                    let k = width.saturating_sub(len);
                    let (l, r) = match side.as_str() {
                        "left" => (k, 0),
                        "both" => (k / 2, k - k / 2),
                        _ => (0, k),
                    };
                    let f = |n| std::iter::repeat_n(fill, n).collect::<String>();
                    format!("{}{s}{}", f(l), f(r))
                })
                .collect();
            Ok(vec![finish(&t, out)])
        },
    );
    it.register(
        "strip",
        "strip(s) — remove leading and trailing white space; strip(s, side) with side \"both\", \"left\" or \"right\"; strip(s, side, c) removes the character c",
        |_, a, _| {
            let t = texts(arg(&a, 0)?, "the text")?;
            let side = a.get(1).map(|v| v.text().unwrap_or("").to_lowercase()).unwrap_or_else(|| "both".into());
            let fill: Option<char> = match a.get(2) {
                None => None,
                Some(v) => {
                    let s = v.text().unwrap_or("");
                    let mut cs = s.chars();
                    match (cs.next(), cs.next()) {
                        (Some(c), None) => Some(c),
                        _ => return Err(Error::msg("the character to strip must be one character")),
                    }
                }
            };
            if a.len() > 3 {
                return Err(Error::msg("strip takes at most 3 arguments"));
            }
            let pat = |c: char| fill.map_or(c.is_whitespace(), |f| c == f);
            let out: Vec<String> = t
                .data
                .iter()
                .map(|s| match side.as_str() {
                    "left" | "leading" => Ok(s.trim_start_matches(pat).to_string()),
                    "right" | "trailing" => Ok(s.trim_end_matches(pat).to_string()),
                    "both" => Ok(s.trim_matches(pat).to_string()),
                    other => Err(Error::msg(format!("unknown side \"{other}\"")).hint("use \"both\", \"left\" or \"right\"")),
                })
                .collect::<Result<_>>()?;
            Ok(vec![finish(&t, out)])
        },
    );
}

/// Texts back in the shape and kind they came in.
fn finish(t: &Texts, out: Vec<String>) -> Value {
    match t.many {
        None => t.kind.one(out.into_iter().next().unwrap_or_default()),
        Some((r, c)) if t.cell => Value::Cell(Rc::new(CellArray::new(r, c, out.into_iter().map(Value::Char).collect()))),
        Some((r, c)) => crate::strings::value(r, c, out),
    }
}
