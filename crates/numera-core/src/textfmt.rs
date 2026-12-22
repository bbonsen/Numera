//! Formatted text in and out: `compose` (format the values of arrays into a string array)
//! and `textscan` (read formatted data from text into a cell array), as MATLAB defines
//! them. `textscan(fid, …)` on a file opened with `fopen` is in fileio.rs.

use crate::builtins::sprintf;
use crate::containers::{cell_val, CellArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::numtype::{typed, NumClass};
use crate::value::Value;

pub fn register(it: &mut Interpreter) {
    it.register(
        "compose",
        "str = compose(formatSpec, A1, ..., An) — format the values of arrays into a string array, one string per row of the arrays.\n  The arrays are put side by side ([A1 A2 ...], text arrays count one string per element); each row uses formatSpec as often as its operators fit the row's values, so\n  compose(\"%.2f\", [pi exp(1)]) gives [\"3.14\" \"2.72\"] and compose(\"%d: %s\", [1; 2], [\"a\"; \"b\"]) gives [\"1: a\"; \"2: b\"]. Escapes such as \\n and \\t are turned into characters.\n  compose(formatSpec) only turns the escapes into characters.",
        compose,
    );
    it.register(
        "textscan",
        "C = textscan(text, formatSpec) / textscan(fid, formatSpec) — read formatted data from text, or from a file opened with fopen (from where it is; it moves past what it read), into a cell array, one cell per field of formatSpec; formatSpec is used again and again until the text ends.\n  Fields: %f %f32 %f64 %n (numbers: double or single), %d %d8 %d16 %d32 %d64 %u %u8 ... (integers), %s (text up to white space or a delimiter), %q (text in double quotes), %c or %5c (characters),\n  %[abc] / %[^abc] (the characters in / not in a set), %*... (read and skip); a width such as %5s reads at most that many characters; other text in formatSpec must match the text.\n  textscan(text, formatSpec, N) uses formatSpec N times. Options: \"Delimiter\" (e.g. \",\" or {\",\", \";\"}; default white space), \"HeaderLines\", \"Whitespace\" (\" \\b\\t\"), \"MultipleDelimsAsOne\",\n  \"CommentStyle\" (\"%\" or {\"/*\", \"*/\"}), \"EmptyValue\" (NaN), \"TreatAsEmpty\", \"CollectOutput\", \"ReturnOnError\" (true). [C, pos] = textscan(...) also gives the number of characters read.\n  Example: C = textscan(\"a,1\\nb,2\", \"%s %f\", \"Delimiter\", \",\") gives C{1} = {'a'; 'b'} and C{2} = [1; 2].",
        textscan,
    );
}

// ---------------------------------------------------------------- compose

/// The elements of an argument as values for sprintf, and its rows and columns.
fn elements(v: &Value) -> Result<(usize, usize, Vec<Value>)> {
    Ok(match v {
        Value::Char(s) | Value::Str(s) => (1, 1, vec![Value::Str(s.clone())]),
        Value::Strs(a) => (a.rows, a.cols, a.data.iter().map(|s| Value::Str(s.clone())).collect()),
        Value::Cell(c) => (c.rows, c.cols, c.data.iter().map(|e| e.as_str().map(|s| Value::Str(s.to_string()))).collect::<Result<_>>()?),
        Value::CharMat(m) => (m.rows, 1, crate::value::char_rows(m).into_iter().map(Value::Str).collect()),
        v => {
            let m = v.to_matrix()?;
            if m.ndims() > 2 {
                return Err(Error::msg("compose takes vectors and matrices"));
            }
            (m.rows, m.cols, m.data.into_iter().map(Value::scalar).collect())
        }
    })
}

/// The number of values a format uses each time.
fn operators(fmt: &str) -> usize {
    let c: Vec<char> = fmt.chars().collect();
    let mut n = 0;
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' {
            i += 2;
            continue;
        }
        if c[i] == '%' {
            if c.get(i + 1) == Some(&'%') {
                i += 2;
                continue;
            }
            n += 1;
            let mut j = i + 1;
            while j < c.len() && !c[j].is_ascii_alphabetic() {
                if c[j] == '*' {
                    n += 1;
                }
                j += 1;
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    n
}

fn compose(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let fmt = a.first().ok_or_else(|| Error::msg("compose needs a format"))?;
    let (fr, fc, fmts) = elements(fmt)?;
    let fmts: Vec<String> = fmts.iter().map(|v| v.as_str().map(str::to_string)).collect::<Result<_>>()?;
    if fmts.is_empty() {
        return Err(Error::msg("compose needs a format"));
    }
    if a.len() == 1 {
        let out = fmts.iter().map(|f| sprintf(&[Value::Str(f.clone())])).collect::<Result<Vec<_>>>()?;
        return Ok(vec![crate::strings::value(fr, fc, out)]);
    }
    if fmts.len() != 1 {
        return Err(Error::msg("compose: with data, the format must be one piece of text"));
    }
    let f = &fmts[0];
    let args: Vec<(usize, usize, Vec<Value>)> = a[1..].iter().map(elements).collect::<Result<_>>()?;
    let rows = args.iter().map(|x| x.0).max().unwrap_or(1);
    if let Some(bad) = args.iter().find(|x| x.0 != rows && !(x.0 == 1 && x.1 == 1)) {
        return Err(Error::msg(format!("compose: the arrays must have the same number of rows ({rows} and {})", bad.0)));
    }
    // the values of each row, the arrays side by side (a scalar repeats on every row)
    let row_vals: Vec<Vec<Value>> = (0..rows)
        .map(|r| {
            args.iter()
                .flat_map(|(ar, ac, d)| {
                    let r = if *ar == 1 { 0 } else { r };
                    (0..*ac).map(move |c| d[c * ar + r].clone())
                })
                .collect()
        })
        .collect();
    let per = row_vals.first().map_or(0, |v| v.len());
    let k = operators(f).max(1);
    let cols = per.div_ceil(k).max(1);
    let mut out = vec![String::new(); rows * cols];
    for (r, vals) in row_vals.iter().enumerate() {
        for c in 0..cols {
            let chunk = &vals[(c * k).min(vals.len())..((c + 1) * k).min(vals.len())];
            let mut call = vec![Value::Str(f.clone())];
            call.extend(chunk.iter().cloned());
            out[c * rows + r] = sprintf(&call)?;
        }
    }
    Ok(vec![crate::strings::value(rows, cols, out)])
}

// ---------------------------------------------------------------- textscan

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Float(NumClass),
    Double,
    Int(NumClass, bool),
    Str,
    Quoted,
    Chars(usize),
    Set(Vec<char>, bool),
}

#[derive(Clone, Debug)]
enum Item {
    Field { kind: Kind, skip: bool, width: Option<usize> },
    Literal(String),
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('b') => out.push('\u{8}'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_format(f: &str) -> Result<Vec<Item>> {
    let c: Vec<char> = f.chars().collect();
    let mut items = Vec::new();
    let mut lit = String::new();
    let flush = |lit: &mut String, items: &mut Vec<Item>| {
        if !lit.is_empty() {
            items.push(Item::Literal(std::mem::take(lit)));
        }
    };
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            flush(&mut lit, &mut items);
            i += 1;
            continue;
        }
        if ch == '\\' && i + 1 < c.len() {
            let e = unescape(&c[i..i + 2].iter().collect::<String>());
            if e.chars().all(char::is_whitespace) {
                flush(&mut lit, &mut items);
            } else {
                lit.push_str(&e);
            }
            i += 2;
            continue;
        }
        if ch != '%' || c.get(i + 1) == Some(&'%') {
            lit.push(ch);
            i += if ch == '%' { 2 } else { 1 };
            continue;
        }
        flush(&mut lit, &mut items);
        i += 1;
        let skip = c.get(i) == Some(&'*');
        if skip {
            i += 1;
        }
        let st = i;
        while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
            i += 1;
        }
        let num: String = c[st..i].iter().collect();
        let width = num.split('.').next().and_then(|w| w.parse::<usize>().ok());
        let conv = *c.get(i).ok_or_else(|| Error::msg("textscan: the format ends inside a field"))?;
        i += 1;
        let bits = |i: &mut usize| {
            let st = *i;
            while *i < c.len() && c[*i].is_ascii_digit() {
                *i += 1;
            }
            c[st..*i].iter().collect::<String>()
        };
        let kind = match conv {
            'f' => match bits(&mut i).as_str() {
                "" | "64" => Kind::Double,
                "32" => Kind::Float(NumClass::Single),
                b => return Err(Error::msg(format!("textscan: %f{b} is not a field type"))),
            },
            'n' => Kind::Double,
            'd' | 'u' => {
                let b = bits(&mut i);
                let name = format!("{}int{}", if conv == 'u' { "u" } else { "" }, if b.is_empty() { "32" } else { &b });
                let class = NumClass::parse(&name).ok_or_else(|| Error::msg(format!("textscan: %{conv}{b} is not a field type")))?;
                Kind::Int(class, conv == 'd')
            }
            's' => Kind::Str,
            'q' => Kind::Quoted,
            'c' => Kind::Chars(width.unwrap_or(1)),
            '[' => {
                let neg = c.get(i) == Some(&'^');
                if neg {
                    i += 1;
                }
                let st = i;
                // a ] right after [ or [^ belongs to the set
                if c.get(i) == Some(&']') {
                    i += 1;
                }
                while i < c.len() && c[i] != ']' {
                    i += 1;
                }
                if i >= c.len() {
                    return Err(Error::msg("textscan: a %[ has no closing ]"));
                }
                // a-z is a range; a - at either end is itself
                let raw = &c[st..i];
                let mut set = Vec::new();
                let mut k = 0;
                while k < raw.len() {
                    if k + 2 < raw.len() && raw[k + 1] == '-' && raw[k] <= raw[k + 2] {
                        set.extend(raw[k]..=raw[k + 2]);
                        k += 3;
                    } else {
                        set.push(raw[k]);
                        k += 1;
                    }
                }
                i += 1;
                Kind::Set(set, neg)
            }
            o => return Err(Error::msg(format!("textscan: %{o} is not a field type")).hint("use %f, %d, %u, %n, %s, %q, %c or %[...]")),
        };
        items.push(Item::Field { kind, skip, width });
    }
    flush(&mut lit, &mut items);
    Ok(items)
}

struct Opts {
    delims: Vec<String>,
    whitespace: Vec<char>,
    header: usize,
    multi: bool,
    comment: Option<(String, Option<String>)>,
    empty: f64,
    treat_empty: Vec<String>,
    collect: bool,
}

struct Scanner<'a> {
    c: &'a [char],
    pos: usize,
    o: &'a Opts,
}

enum Got {
    Num(f64),
    Text(String),
}

impl Scanner<'_> {
    fn at(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(i, ch)| self.c.get(self.pos + i) == Some(&ch))
    }
    fn delim(&self) -> Option<usize> {
        self.o.delims.iter().filter(|d| self.at(d)).map(|d| d.chars().count()).max()
    }
    fn eol(&self) -> Option<usize> {
        match self.c.get(self.pos) {
            Some('\r') if self.c.get(self.pos + 1) == Some(&'\n') => Some(2),
            Some('\n') | Some('\r') => Some(1),
            _ => None,
        }
    }
    fn is_ws(&self, ch: char) -> bool {
        self.o.whitespace.contains(&ch) && !self.o.delims.iter().any(|d| d.starts_with(ch))
    }
    /// Skip white space and comments; with `lines`, also line ends.
    fn skip(&mut self, lines: bool) {
        loop {
            if let Some((start, end)) = &self.o.comment {
                if self.at(start) {
                    match end {
                        Some(end) => {
                            while self.pos < self.c.len() && !self.at(end) {
                                self.pos += 1;
                            }
                            self.pos = (self.pos + end.chars().count()).min(self.c.len());
                        }
                        None => {
                            while self.pos < self.c.len() && self.eol().is_none() {
                                self.pos += 1;
                            }
                        }
                    }
                    continue;
                }
            }
            match self.c.get(self.pos) {
                Some(&ch) if self.is_ws(ch) => self.pos += 1,
                Some(_) if lines && self.eol().is_some() => self.pos += self.eol().unwrap_or(1),
                _ => break,
            }
        }
    }
    /// After a field: white space, then one delimiter (or several) or one line end.
    fn after_field(&mut self) {
        self.skip(false);
        if let Some(n) = self.delim() {
            self.pos += n;
            if self.o.multi {
                loop {
                    self.skip(false);
                    match self.delim() {
                        Some(n) => self.pos += n,
                        None => break,
                    }
                }
            }
        } else if let Some(n) = self.eol() {
            self.pos += n;
        }
    }
    fn at_field_end(&self, k: usize) -> bool {
        match self.c.get(k) {
            None => true,
            Some(&ch) => {
                self.is_ws(ch) || ch == '\n' || ch == '\r' || self.o.delims.iter().any(|d| d.chars().zip(&self.c[k..]).all(|(a, b)| a == *b) && k + d.chars().count() <= self.c.len())
            }
        }
    }
    fn end_of_field(&self, k: usize) -> bool {
        let s = Scanner { c: self.c, pos: k, o: self.o };
        s.at_field_end(k) || s.delim().is_some()
    }
    /// A treat-as-empty word or nothing at the field: an empty field.
    fn empty_field(&mut self) -> bool {
        if self.pos >= self.c.len() || self.delim().is_some() || self.eol().is_some() {
            return true;
        }
        for w in &self.o.treat_empty {
            let n = w.chars().count();
            if self.at(w) && self.end_of_field(self.pos + n) {
                self.pos += n;
                return true;
            }
        }
        false
    }
    fn number(&mut self, int: bool, width: Option<usize>) -> Option<f64> {
        let lim = width.map_or(self.c.len(), |w| (self.pos + w).min(self.c.len()));
        let s: String = self.c[self.pos..lim].iter().collect();
        let lower = s.to_ascii_lowercase();
        let (sign, body) = match lower.chars().next() {
            Some('-') => (-1.0, &lower[1..]),
            Some('+') => (1.0, &lower[1..]),
            _ => (1.0, &lower[..]),
        };
        let signlen = lower.len() - body.len();
        for (word, v) in [("inf", f64::INFINITY), ("nan", f64::NAN)] {
            if body.starts_with(word) {
                self.pos += signlen + word.len();
                return Some(sign * v);
            }
        }
        let b: Vec<char> = body.chars().collect();
        let mut k = 0;
        let digits = |k: &mut usize| {
            let st = *k;
            while *k < b.len() && b[*k].is_ascii_digit() {
                *k += 1;
            }
            *k - st
        };
        let mut n = digits(&mut k);
        if !int && k < b.len() && b[k] == '.' {
            k += 1;
            n += digits(&mut k);
        }
        if n == 0 {
            return None;
        }
        if !int && k < b.len() && (b[k] == 'e' || b[k] == 'd') {
            let mut e = k + 1;
            if e < b.len() && (b[e] == '+' || b[e] == '-') {
                e += 1;
            }
            if digits(&mut e) > 0 {
                k = e;
            }
        }
        let text: String = b[..k].iter().collect::<String>().replace('d', "e");
        let v: f64 = text.parse().ok()?;
        self.pos += signlen + k;
        Some(sign * v)
    }
    fn word(&mut self, width: Option<usize>) -> String {
        let st = self.pos;
        while !self.end_of_field(self.pos) && width.is_none_or(|w| self.pos - st < w) {
            self.pos += 1;
        }
        self.c[st..self.pos].iter().collect()
    }
    /// Read one field; None stops the reading (no match, or the end of the text).
    fn field(&mut self, kind: &Kind, width: Option<usize>) -> Option<Got> {
        match kind {
            Kind::Chars(n) => {
                if self.pos >= self.c.len() {
                    return None;
                }
                let end = (self.pos + n).min(self.c.len());
                let s: String = self.c[self.pos..end].iter().collect();
                self.pos = end;
                return Some(Got::Text(format!("{s:<n$}")));
            }
            Kind::Set(set, neg) => {
                let st = self.pos;
                while self.pos < self.c.len() && set.contains(&self.c[self.pos]) != *neg && width.is_none_or(|w| self.pos - st < w) {
                    self.pos += 1;
                }
                return Some(Got::Text(self.c[st..self.pos].iter().collect()));
            }
            _ => {}
        }
        self.skip(false);
        match kind {
            Kind::Double | Kind::Float(_) | Kind::Int(..) => {
                if self.pos >= self.c.len() {
                    return None;
                }
                if self.empty_field() {
                    return Some(Got::Num(self.o.empty));
                }
                let int = matches!(kind, Kind::Int(..));
                self.number(int, width).map(Got::Num)
            }
            Kind::Str => {
                if self.pos >= self.c.len() {
                    return None;
                }
                Some(Got::Text(self.word(width)))
            }
            Kind::Quoted => {
                if self.pos >= self.c.len() {
                    return None;
                }
                if self.c[self.pos] == '"' {
                    let mut s = String::new();
                    self.pos += 1;
                    while self.pos < self.c.len() {
                        if self.c[self.pos] == '"' {
                            if self.c.get(self.pos + 1) == Some(&'"') {
                                s.push('"');
                                self.pos += 2;
                                continue;
                            }
                            self.pos += 1;
                            break;
                        }
                        s.push(self.c[self.pos]);
                        self.pos += 1;
                    }
                    Some(Got::Text(s))
                } else {
                    Some(Got::Text(self.word(width)))
                }
            }
            _ => unreachable!("handled above"),
        }
    }
}

fn text_list(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::Cell(c) => c.data.iter().map(|e| e.as_str().map(unescape)).collect(),
        Value::Strs(s) => Ok(s.data.iter().map(|t| unescape(t)).collect()),
        v => Ok(vec![unescape(v.as_str()?)]),
    }
}

fn textscan(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let text = match a.first() {
        Some(Value::Char(s) | Value::Str(s)) => s.clone(),
        Some(Value::CharMat(m)) => crate::value::char_rows(m).join("\n"),
        Some(v) if v.to_matrix().is_ok() => {
            return Err(Error::msg("textscan reads text or a file identifier from fopen").hint("e.g. fid = fopen(\"data.txt\"); C = textscan(fid, \"%f %f\"); fclose(fid);"))
        }
        _ => return Err(Error::msg("textscan needs the text to read")),
    };
    let fmt = match a.get(1) {
        Some(v) if v.text().is_some() => v.as_str()?.to_string(),
        _ => return Err(Error::msg("textscan needs a format such as \"%f %s\"")),
    };
    let items = parse_format(&fmt)?;
    let mut i = 2;
    let mut repeat: Option<usize> = None;
    if let Some(v) = a.get(2).filter(|v| v.text().is_none()) {
        let n = v.as_scalar()?;
        if n.is_finite() && n >= 0.0 {
            repeat = Some(n as usize);
        }
        i = 3;
    }
    let mut o = Opts {
        delims: vec![],
        whitespace: vec![' ', '\u{8}', '\t'],
        header: 0,
        multi: false,
        comment: None,
        empty: f64::NAN,
        treat_empty: vec![],
        collect: false,
    };
    while i < a.len() {
        let name = a[i].text().ok_or_else(|| Error::msg("textscan: expected an option name"))?.to_ascii_lowercase();
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
        match name.as_str() {
            "delimiter" => o.delims = text_list(v)?.into_iter().filter(|d| !d.is_empty()).collect(),
            "whitespace" => o.whitespace = unescape(v.as_str()?).chars().collect(),
            "headerlines" => o.header = v.as_scalar()? as usize,
            "multipledelimsasone" => o.multi = v.is_true(),
            "commentstyle" => {
                let l = text_list(v)?;
                o.comment = match l.as_slice() {
                    [s] => Some((s.clone(), None)),
                    [s, e] => Some((s.clone(), Some(e.clone()))),
                    _ => return Err(Error::msg("CommentStyle is a start text, or a start and an end text")),
                }
            }
            "emptyvalue" => o.empty = v.as_scalar()?,
            "treatasempty" => o.treat_empty = text_list(v)?,
            "collectoutput" => o.collect = v.is_true(),
            "returnonerror" | "endofline" | "bufsize" | "expchars" => {}
            _ => return Err(Error::msg(format!("unknown option \"{name}\"")).hint("the options are Delimiter, HeaderLines, Whitespace, MultipleDelimsAsOne, CommentStyle, EmptyValue, TreatAsEmpty, CollectOutput and ReturnOnError")),
        }
        i += 2;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut s = Scanner { c: &chars, pos: 0, o: &o };
    for _ in 0..o.header {
        while s.pos < chars.len() && s.eol().is_none() {
            s.pos += 1;
        }
        s.pos += s.eol().unwrap_or(0);
    }
    let fields: Vec<(&Kind, Option<usize>)> = items
        .iter()
        .filter_map(|it| match it {
            Item::Field { kind, skip: false, width } => Some((kind, *width)),
            _ => None,
        })
        .collect();
    let mut cols: Vec<Vec<Got>> = (0..fields.len()).map(|_| Vec::new()).collect();
    let mut cycles = 0;
    'outer: while repeat.is_none_or(|n| cycles < n) {
        s.skip(true);
        if s.pos >= chars.len() {
            break;
        }
        let mut out_k = 0;
        for (n, it) in items.iter().enumerate() {
            match it {
                Item::Literal(l) => {
                    if n > 0 {
                        s.skip(false);
                    }
                    if !s.at(l) {
                        break 'outer;
                    }
                    s.pos += l.chars().count();
                    s.after_field_if_delim();
                }
                Item::Field { kind, skip, width } => {
                    let Some(g) = s.field(kind, *width) else { break 'outer };
                    if !matches!(kind, Kind::Chars(_)) {
                        s.after_field();
                    }
                    if !skip {
                        cols[out_k].push(g);
                        out_k += 1;
                    }
                }
            }
        }
        cycles += 1;
    }
    // the cells
    let mut out: Vec<Value> = Vec::new();
    let mut last_class: Option<String> = None;
    for ((kind, _), col) in fields.iter().zip(cols) {
        let v = match kind {
            Kind::Double | Kind::Float(_) | Kind::Int(..) => {
                let m = Matrix::col_vec(col.iter().map(|g| if let Got::Num(v) = g { *v } else { f64::NAN }).collect());
                match kind {
                    Kind::Float(c) | Kind::Int(c, _) => typed(*c, &m),
                    _ => Value::Num(m),
                }
            }
            Kind::Chars(n) => {
                let rows: Vec<String> = col.into_iter().map(|g| if let Got::Text(t) = g { t } else { String::new() }).collect();
                let mut m = Matrix::zeros(rows.len(), *n);
                for (r, t) in rows.iter().enumerate() {
                    for (c, ch) in t.chars().enumerate().take(*n) {
                        m.set(r, c, ch as u32 as f64);
                    }
                }
                Value::CharMat(m)
            }
            _ => cell_val(CellArray::column(col.into_iter().map(|g| if let Got::Text(t) = g { Value::Char(t) } else { Value::Char(String::new()) }).collect())),
        };
        let class = v.type_name().to_string() + if matches!(v, Value::Typed(_)) { kind_name(kind) } else { "" };
        if o.collect && last_class.as_deref() == Some(class.as_str()) {
            let prev = out.pop().expect("a previous cell");
            out.push(join_columns(prev, v)?);
        } else {
            out.push(v);
        }
        last_class = Some(class);
    }
    Ok(vec![cell_val(CellArray::row(out)), Value::scalar(s.pos as f64)])
}

fn kind_name(k: &Kind) -> &'static str {
    match k {
        Kind::Float(c) | Kind::Int(c, _) => c.name(),
        _ => "",
    }
}

/// CollectOutput: put two cells of the same class side by side.
fn join_columns(a: Value, b: Value) -> Result<Value> {
    match (&a, &b) {
        (Value::Cell(x), Value::Cell(y)) if x.rows == y.rows => {
            let mut d = x.data.clone();
            d.extend(y.data.iter().cloned());
            Ok(cell_val(CellArray::new(x.rows, x.cols + y.cols, d)))
        }
        (Value::Num(x), Value::Num(y)) if x.rows == y.rows => Ok(Value::Num(side_by_side(x, y))),
        (Value::Typed(x), Value::Typed(y)) if x.m.rows == y.m.rows => Ok(typed(x.class, &side_by_side(&x.m, &y.m))),
        // different lengths (an unfinished last row) stay apart, as in MATLAB
        _ => Err(Error::msg("textscan: CollectOutput needs fields with the same number of values")),
    }
}

fn side_by_side(x: &Matrix, y: &Matrix) -> Matrix {
    Matrix::new(x.rows, x.cols + y.cols, x.data.iter().chain(&y.data).copied().collect())
}

impl Scanner<'_> {
    /// After literal text: a delimiter that follows it is passed over.
    fn after_field_if_delim(&mut self) {
        self.skip(false);
        if let Some(n) = self.delim() {
            self.pos += n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_operators() {
        assert_eq!(operators("%d and %5.2f%%"), 2);
        assert_eq!(operators("none\\n"), 0);
    }

    #[test]
    fn parses_formats() {
        let f = parse_format("%f %*s %d8 x=%[abc] %5c").unwrap();
        assert_eq!(f.len(), 6);
        assert!(matches!(&f[3], Item::Literal(l) if l == "x="));
    }
}
