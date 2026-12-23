//! More everyday builtins for text and folders: cutting text at a pattern or a position
//! (`extractBefore`, `extractAfter`, `extractBetween`, `insertBefore`, `insertAfter`,
//! `splitlines`), telling strings from characters (`isStringScalar`,
//! `convertStringsToChars`, `convertCharsToStrings`), separators (`newline`, `filesep`,
//! `pathsep`) and folders (`mkdir`, `rmdir`, `isfolder`, `isfile`, `mustBeFile`,
//! `mustBeFolder`).
//!
//! The text functions see character rows as they are (they are in `strings::RAW_CHAR`), so
//! a result comes back as the kind of text that went in: characters for characters, a
//! string for a string, a cell array for a cell array. Positions count characters from 1.

use crate::containers::CellArray;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::path::Path;
use std::rc::Rc;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

/// One builtin: name, the most arguments it takes (None: it checks them itself), help
/// and function.
struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    // ---- text
    spec("extractBefore", Some(2), "extractBefore(str, pat) — the text before the first pat; extractBefore(str, pos) — the characters before position pos\n  Empty when pat is not found. str may be a string array or cell array: each element is cut.", extract_before),
    spec("extractAfter", Some(2), "extractAfter(str, pat) — the text after the first pat; extractAfter(str, pos) — the characters after position pos\n  Empty when pat is not found. str may be a string array or cell array: each element is cut.", extract_after),
    spec("extractBetween", Some(5), "extractBetween(str, startPat, endPat) — the text between startPat and the next endPat (every such piece, as a column)\n  extractBetween(str, startPos, endPos) — characters startPos to endPos, both included\n  Option \"Boundaries\": \"exclusive\" (the default for patterns) or \"inclusive\" (the default for positions)", extract_between),
    spec("insertBefore", Some(3), "insertBefore(str, pat, new) — put new before every pat; insertBefore(str, pos, new) — before the character at pos", insert_before),
    spec("insertAfter", Some(3), "insertAfter(str, pat, new) — put new after every pat; insertAfter(str, pos, new) — after the character at pos", insert_after),
    spec("splitlines", Some(1), "splitlines(str) — split a text at its line ends (\\n, \\r\\n or \\r) into a column\n  A string gives a string array; characters give a cell array.", splitlines),
    spec("newline", Some(0), "newline — the new-line character, char(10), e.g. [\"one\" newline \"two\"]", newline),
    spec("isStringScalar", Some(1), "isStringScalar(x) — true for one string (\"abc\"); false for characters ('abc') and string arrays", is_string_scalar),
    spec("convertStringsToChars", None, "convertStringsToChars(x) — a string as characters, a string array as a cell array of characters; other values unchanged\n  [a, b, …] = convertStringsToChars(a, b, …) converts each argument", strings_to_chars),
    spec("convertCharsToStrings", None, "convertCharsToStrings(x) — characters as a string, a cell array of characters as a string array; other values unchanged\n  [a, b, …] = convertCharsToStrings(a, b, …) converts each argument", chars_to_strings),
    // ---- files and folders
    spec("filesep", Some(0), "filesep — the character between folders in a path: / (\\ on Windows)", filesep),
    spec("pathsep", Some(0), "pathsep — the character between folders in a path list such as genpath gives: : (; on Windows)", pathsep),
    spec("isfolder", Some(1), "isfolder(name) — true if name is a folder; for a string array or cell array, one answer per element", isfolder),
    spec("isfile", Some(1), "isfile(name) — true if name is a file (not a folder); for a string array or cell array, one answer per element", isfile),
    spec("mkdir", Some(2), "mkdir(folder) — make a folder (with any missing parent folders); mkdir(parent, folder) makes it in parent\n  [status, msg, msgID] = mkdir(…) reports instead of giving an error; status is true when the folder is there", mkdir),
    spec("rmdir", Some(2), "rmdir(folder) — remove an empty folder; rmdir(folder, \"s\") removes it with everything in it\n  [status, msg, msgID] = rmdir(…) reports instead of giving an error", rmdir),
    spec("mustBeFile", Some(1), "mustBeFile(name) — error unless name is a file (or every element of a text array is)", must_be_file),
    spec("mustBeFolder", Some(1), "mustBeFolder(name) — error unless name is a folder (or every element of a text array is)", must_be_folder),
];

/// The argument limit of a builtin of this module, for `arity.rs`.
pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

/// The text builtins of this module, which see character rows as they are.
pub(crate) const RAW_TEXT: &[&str] = &[
    "extractBefore", "extractAfter", "extractBetween", "insertBefore", "insertAfter", "splitlines", "isStringScalar",
    "convertStringsToChars", "convertCharsToStrings",
];

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
}

// ---------------------------------------------------------------- texts in, texts out

/// How the texts came: one character row, one string, a string array or a cell array.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Char,
    Str,
    Strs,
    Cell,
}

/// The texts of an argument with their shape and kind.
struct Texts {
    kind: Kind,
    rows: usize,
    cols: usize,
    data: Vec<String>,
}

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn char_row(m: &Matrix) -> String {
    m.data.iter().map(|&c| char::from_u32(c as u32).unwrap_or('?')).collect()
}

fn texts(v: &Value, what: &str) -> Result<Texts> {
    let one = |kind, s: String| Texts { kind, rows: 1, cols: 1, data: vec![s] };
    Ok(match v {
        Value::Char(s) => one(Kind::Char, s.clone()),
        Value::CharMat(m) if m.rows <= 1 => one(Kind::Char, char_row(m)),
        Value::Num(m) if m.is_empty() => one(Kind::Char, String::new()),
        Value::Str(s) => one(Kind::Str, s.clone()),
        Value::Strs(a) => Texts { kind: Kind::Strs, rows: a.rows, cols: a.cols, data: a.data.clone() },
        Value::Cell(c) => {
            let data = c
                .data
                .iter()
                .map(|x| match x {
                    Value::Char(s) | Value::Str(s) => Ok(s.clone()),
                    Value::CharMat(m) if m.rows <= 1 => Ok(char_row(m)),
                    Value::Num(m) if m.is_empty() => Ok(String::new()),
                    other => Err(Error::msg(format!("{what} must be text, found a {} in the cell array", other.type_name()))),
                })
                .collect::<Result<_>>()?;
            Texts { kind: Kind::Cell, rows: c.rows, cols: c.cols, data }
        }
        other => return Err(Error::msg(format!("{what} must be text, got a {}", other.type_name()))),
    })
}

impl Texts {
    /// Results in the shape and kind the texts came in.
    fn back(&self, out: Vec<String>) -> Value {
        match self.kind {
            Kind::Char => Value::Char(out.into_iter().next().unwrap_or_default()),
            Kind::Str => Value::Str(out.into_iter().next().unwrap_or_default()),
            Kind::Strs => crate::strings::value(self.rows, self.cols, out),
            Kind::Cell => Value::Cell(Rc::new(CellArray::new(self.rows, self.cols, out.into_iter().map(Value::Char).collect()))),
        }
    }

    /// A column of pieces cut from one text: one piece keeps the kind, several make a
    /// string array (from a string) or a cell array (from characters).
    fn column(&self, out: Vec<String>) -> Value {
        if out.len() == 1 && matches!(self.kind, Kind::Char | Kind::Str) {
            return self.back(out);
        }
        let n = out.len();
        match self.kind {
            Kind::Str | Kind::Strs => {
                if n == 0 {
                    Value::Strs(Rc::new(crate::strings::StrArray { rows: 0, cols: 1, data: vec![] }))
                } else {
                    crate::strings::value(n, 1, out)
                }
            }
            Kind::Char | Kind::Cell => Value::Cell(Rc::new(CellArray::new(n, 1, out.into_iter().map(Value::Char).collect()))),
        }
    }
}

/// A pattern argument: the texts to look for, or positions.
enum Where {
    Pats(Vec<String>),
    Pos(Vec<f64>),
}

fn where_arg(v: &Value, what: &str) -> Result<Where> {
    match v {
        Value::Num(m) if !m.is_empty() => Ok(Where::Pos(m.data.clone())),
        _ => {
            let pats = texts(v, what)?.data;
            if pats.iter().any(String::is_empty) {
                return Err(Error::msg(format!("{what} cannot be empty")));
            }
            Ok(Where::Pats(pats))
        }
    }
}

/// The position for element `k` of `n` texts: one for all, or one each.
fn pos_for(p: &[f64], k: usize, n: usize) -> Result<f64> {
    match p.len() {
        1 => Ok(p[0]),
        m if m == n => Ok(p[k]),
        m => Err(Error::msg(format!("give one position or one per text ({n}), not {m}"))),
    }
}

/// A whole-number position in `lo..=hi`.
fn checked_pos(p: f64, lo: usize, hi: usize) -> Result<usize> {
    if p.fract() != 0.0 || p < lo as f64 || p > hi as f64 {
        return Err(Error::msg(format!("position {p} is outside the text (it may be {lo} to {hi})")));
    }
    Ok(p as usize)
}

/// The byte range of the first match of any pattern at or after byte `from` (the
/// earliest; at the same place, the longest).
fn find_first(s: &str, pats: &[String], from: usize) -> Option<(usize, usize)> {
    pats.iter()
        .filter_map(|p| s[from..].find(p.as_str()).map(|i| (from + i, from + i + p.len())))
        .min_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
}

/// The byte offset of character `k` (from 0) of `s`.
fn byte_at(s: &str, k: usize) -> usize {
    s.char_indices().nth(k).map_or(s.len(), |(i, _)| i)
}

fn nchars(s: &str) -> usize {
    s.chars().count()
}

// ---------------------------------------------------------------- extract and insert

fn extract_side(a: &[Value], before: bool) -> Result<Vec<Value>> {
    let t = texts(arg(a, 0)?, "the text")?;
    let w = where_arg(arg(a, 1)?, if before { "the text to cut before" } else { "the text to cut after" })?;
    let n = t.data.len();
    let out = t
        .data
        .iter()
        .enumerate()
        .map(|(k, s)| match &w {
            Where::Pats(p) => Ok(match find_first(s, p, 0) {
                Some((i, j)) => if before { s[..i].to_string() } else { s[j..].to_string() },
                None => String::new(),
            }),
            Where::Pos(p) => {
                let len = nchars(s);
                let pos = pos_for(p, k, n)?;
                Ok(if before {
                    let q = checked_pos(pos, 1, len + 1)?;
                    s[..byte_at(s, q - 1)].to_string()
                } else {
                    let q = checked_pos(pos, 0, len)?;
                    s[byte_at(s, q)..].to_string()
                })
            }
        })
        .collect::<Result<_>>()?;
    Ok(vec![t.back(out)])
}

fn extract_before(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    extract_side(&a, true)
}

fn extract_after(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    extract_side(&a, false)
}

fn extract_between(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let start = where_arg(arg(&a, 1)?, "the start")?;
    let end = where_arg(arg(&a, 2)?, "the end")?;
    let mut inclusive = matches!(start, Where::Pos(_));
    match a.get(3..).unwrap_or(&[]) {
        [] => {}
        [k, v] if k.text().is_some_and(|k| k.eq_ignore_ascii_case("boundaries")) => {
            inclusive = match v.text().map(str::to_ascii_lowercase).as_deref() {
                Some("inclusive") => true,
                Some("exclusive") => false,
                _ => return Err(Error::msg("\"Boundaries\" must be \"inclusive\" or \"exclusive\"")),
            }
        }
        _ => return Err(Error::msg("the only option is \"Boundaries\", \"inclusive\" or \"exclusive\"")),
    }
    let n = t.data.len();
    let mut pieces: Vec<Vec<String>> = Vec::with_capacity(n);
    for (k, s) in t.data.iter().enumerate() {
        pieces.push(match (&start, &end) {
            (Where::Pos(p), Where::Pos(q)) => {
                let len = nchars(s);
                let (i, j) = (checked_pos(pos_for(p, k, n)?, 1, len)?, checked_pos(pos_for(q, k, n)?, 1, len)?);
                if j < i {
                    return Err(Error::msg(format!("the end position {j} is before the start position {i}")));
                }
                let (i, j) = if inclusive { (i - 1, j) } else { (i, j - 1) };
                let (bi, bj) = (byte_at(s, i), byte_at(s, j.max(i)));
                vec![s[bi..bj].to_string()]
            }
            (Where::Pats(sp), Where::Pats(ep)) => {
                let mut out = Vec::new();
                let mut from = 0;
                while let Some((i, j)) = find_first(s, sp, from) {
                    let Some((ei, ej)) = find_first(s, ep, j) else { break };
                    out.push(if inclusive { s[i..ej].to_string() } else { s[j..ei].to_string() });
                    from = ej;
                }
                out
            }
            _ => return Err(Error::msg("give two patterns or two positions, not one of each")),
        });
    }
    if n == 1 && matches!(t.kind, Kind::Char | Kind::Str) {
        return Ok(vec![t.column(pieces.pop().unwrap_or_default())]);
    }
    // several texts: the first piece of each, in their shape
    let out = pieces.into_iter().map(|p| p.into_iter().next().unwrap_or_default()).collect();
    Ok(vec![t.back(out)])
}

fn insert(a: &[Value], before: bool) -> Result<Vec<Value>> {
    let t = texts(arg(a, 0)?, "the text")?;
    let w = where_arg(arg(a, 1)?, "the place to insert at")?;
    let new = texts(arg(a, 2)?, "the text to insert")?.data;
    let n = t.data.len();
    let new_for = |k: usize| -> Result<&str> {
        match new.len() {
            1 => Ok(new[0].as_str()),
            m if m == n => Ok(new[k].as_str()),
            m => Err(Error::msg(format!("give one text to insert or one per text ({n}), not {m}"))),
        }
    };
    let out = t
        .data
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let ins = new_for(k)?;
            match &w {
                Where::Pats(p) => {
                    let mut out = String::new();
                    let mut last = 0;
                    while let Some((i, j)) = find_first(s, p, last) {
                        out.push_str(&s[last..i]);
                        if before {
                            out.push_str(ins);
                            out.push_str(&s[i..j]);
                        } else {
                            out.push_str(&s[i..j]);
                            out.push_str(ins);
                        }
                        last = j;
                    }
                    out.push_str(&s[last..]);
                    Ok(out)
                }
                Where::Pos(p) => {
                    let len = nchars(s);
                    let pos = pos_for(p, k, n)?;
                    let at = if before { checked_pos(pos, 1, len + 1)? - 1 } else { checked_pos(pos, 0, len)? };
                    let b = byte_at(s, at);
                    Ok(format!("{}{ins}{}", &s[..b], &s[b..]))
                }
            }
        })
        .collect::<Result<_>>()?;
    Ok(vec![t.back(out)])
}

fn insert_before(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    insert(&a, true)
}

fn insert_after(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    insert(&a, false)
}

fn splitlines(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    if t.data.len() != 1 {
        return Err(Error::msg("splitlines takes one text (a string or a character row)"));
    }
    let s = t.data[0].replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = s.split('\n').map(String::from).collect();
    // one text in a cell array still gives a cell array
    if t.kind == Kind::Cell {
        let n = lines.len();
        return Ok(vec![Value::Cell(Rc::new(CellArray::new(n, 1, lines.into_iter().map(Value::Char).collect())))]);
    }
    Ok(vec![t.column(lines)])
}

// ---------------------------------------------------------------- strings and characters

fn newline(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Char("\n".into())])
}

fn is_string_scalar(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Bool(Matrix::scalar(matches!(arg(&a, 0)?, Value::Str(_)) as u8 as f64))])
}

fn each_arg(a: Vec<Value>, nargout: usize, f: fn(Value) -> Value) -> Result<Vec<Value>> {
    if a.is_empty() {
        return Err(Error::msg("missing argument 1"));
    }
    if nargout > a.len() {
        return Err(Error::msg(format!("{} outputs asked for, but only {} arguments given", nargout, a.len())));
    }
    Ok(a.into_iter().map(f).collect())
}

fn strings_to_chars(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    each_arg(a, nargout, |v| match v {
        Value::Str(s) => Value::Char(s),
        Value::Strs(x) => Value::Cell(Rc::new(CellArray::new(x.rows, x.cols, x.data.iter().cloned().map(Value::Char).collect()))),
        other => other,
    })
}

fn chars_to_strings(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    each_arg(a, nargout, |v| match v {
        Value::Char(s) => Value::Str(s),
        Value::CharMat(m) if m.rows <= 1 => Value::Str(char_row(&m)),
        Value::Cell(c) if c.data.iter().all(|x| matches!(x, Value::Char(_) | Value::CharMat(_))) && !c.data.is_empty() => {
            let data = c.data.iter().map(|x| texts(x, "").map(|t| t.data[0].clone()).unwrap_or_default()).collect();
            crate::strings::value(c.rows, c.cols, data)
        }
        other => other,
    })
}

// ---------------------------------------------------------------- files and folders

fn filesep(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Char(std::path::MAIN_SEPARATOR.to_string())])
}

fn pathsep(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Char(if cfg!(windows) { ";" } else { ":" }.into())])
}

/// A test on each name of argument 0, as a logical array of its shape.
fn test_paths(a: &[Value], f: fn(&Path) -> bool) -> Result<Vec<Value>> {
    let t = texts(arg(a, 0)?, "the name")?;
    let data = t.data.iter().map(|s| (!s.is_empty() && f(Path::new(s))) as u8 as f64).collect();
    Ok(vec![Value::Bool(Matrix::new(t.rows, t.cols, data))])
}

fn isfolder(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    test_paths(&a, Path::is_dir)
}

fn isfile(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    test_paths(&a, Path::is_file)
}

fn must_be(a: &[Value], f: fn(&Path) -> bool, what: &str) -> Result<Vec<Value>> {
    let t = texts(arg(a, 0)?, "the name")?;
    let bad: Vec<&str> = t.data.iter().filter(|s| s.is_empty() || !f(Path::new(s))).map(String::as_str).collect();
    if bad.is_empty() {
        return Ok(vec![]);
    }
    Err(Error::msg(format!("The following {what} do not exist: {}", bad.join(", "))))
}

fn must_be_file(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    must_be(&a, Path::is_file, "files")
}

fn must_be_folder(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    must_be(&a, Path::is_dir, "folders")
}

/// The name of argument `i` as text.
fn name_arg(a: &[Value], i: usize) -> Result<String> {
    let t = texts(arg(a, i)?, "the folder")?;
    match t.data.len() {
        1 => Ok(t.data[0].clone()),
        _ => Err(Error::msg("the folder must be one text")),
    }
}

/// The answer of mkdir and rmdir: nothing (or an error) with no outputs asked for, else
/// [status, msg, msgID].
fn report(it: &mut Interpreter, nargout: usize, ok: bool, msg: &str, id: &str, warn: bool) -> Result<Vec<Value>> {
    if nargout == 0 {
        if !ok {
            return Err(Error::msg(msg.to_string()));
        }
        if warn {
            it.print(&format!("Warning: {msg}\n"));
        }
        return Ok(vec![]);
    }
    Ok(vec![Value::Bool(Matrix::scalar(ok as u8 as f64)), Value::Char(msg.into()), Value::Char(id.into())])
}

fn mkdir(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let mut p = std::path::PathBuf::from(name_arg(&a, 0)?);
    if a.len() > 1 {
        p = p.join(name_arg(&a, 1)?);
    }
    if p.is_dir() {
        return report(it, nargout, true, "Directory already exists.", "MATLAB:MKDIR:DirectoryExists", true);
    }
    match std::fs::create_dir_all(&p) {
        Ok(()) => report(it, nargout, true, "", "", false),
        Err(e) => report(it, nargout, false, &format!("cannot make the folder `{}`: {e}", p.display()), "MATLAB:MKDIR:OSError", false),
    }
}

fn rmdir(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let p = std::path::PathBuf::from(name_arg(&a, 0)?);
    let all = match a.get(1) {
        None => false,
        Some(v) if v.text().is_some_and(|s| s.eq_ignore_ascii_case("s")) => true,
        Some(_) => return Err(Error::msg("the only option is \"s\" (remove the folder with everything in it)")),
    };
    if !p.is_dir() {
        return report(it, nargout, false, &format!("`{}` is not a folder", p.display()), "MATLAB:RMDIR:NotADirectory", false);
    }
    let r = if all { std::fs::remove_dir_all(&p) } else { std::fs::remove_dir(&p) };
    match r {
        Ok(()) => report(it, nargout, true, "", "", false),
        Err(_) if !all && std::fs::read_dir(&p).is_ok_and(|mut d| d.next().is_some()) => report(
            it,
            nargout,
            false,
            &format!("the folder `{}` is not empty (rmdir(folder, \"s\") removes it with everything in it)", p.display()),
            "MATLAB:RMDIR:DirectoryNotEmpty",
            false,
        ),
        Err(e) => report(it, nargout, false, &format!("cannot remove the folder `{}`: {e}", p.display()), "MATLAB:RMDIR:OSError", false),
    }
}
