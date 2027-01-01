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
    spec("extractBefore", Some(2), "extractBefore(str, pat) — the text before the first pat; extractBefore(str, pos) — the characters before position pos\n  <missing> when pat is not found ('' for characters). str may be a string array or cell array: each element is cut.", extract_before),
    spec("extractAfter", Some(2), "extractAfter(str, pat) — the text after the first pat; extractAfter(str, pos) — the characters after position pos\n  <missing> when pat is not found ('' for characters). str may be a string array or cell array: each element is cut.", extract_after),
    spec("extractBetween", Some(5), "extractBetween(str, startPat, endPat) — the text between startPat and the next endPat (every such piece, as a column)\n  extractBetween(str, startPos, endPos) — characters startPos to endPos, both included\n  Option \"Boundaries\": \"exclusive\" (the default for patterns) or \"inclusive\" (the default for positions)", extract_between),
    spec("eraseBetween", Some(5), "eraseBetween(str, startPat, endPat) — remove the text between startPat and the next endPat (every such piece)\n  eraseBetween(str, startPos, endPos) — remove characters startPos to endPos, both included\n  Option \"Boundaries\": \"exclusive\" (the default for patterns: the patterns stay) or \"inclusive\" (the default for positions)", erase_between),
    spec("replaceBetween", Some(6), "replaceBetween(str, startPat, endPat, new) — put new in place of the text between startPat and the next endPat (every such piece)\n  replaceBetween(str, startPos, endPos, new) — in place of characters startPos to endPos, both included\n  Option \"Boundaries\": \"exclusive\" (the default for patterns) or \"inclusive\" (the default for positions)", replace_between),
    spec("insertBefore", Some(3), "insertBefore(str, pat, new) — put new before every pat; insertBefore(str, pos, new) — before the character at pos", insert_before),
    spec("insertAfter", Some(3), "insertAfter(str, pat, new) — put new after every pat; insertAfter(str, pos, new) — after the character at pos", insert_after),
    spec("erase", Some(2), "erase(str, pat) — str with every pat removed; pat may be several texts (a string array or cell array)\n  Example: erase(\"a-b-c\", \"-\") gives \"abc\"", erase),
    spec("deblank", Some(1), "deblank(str) — str without trailing white space and null characters (each element of a string or cell array)", deblank),
    spec("strjust", Some(2), "strjust(str, \"right\") — move the text to the right of its own width, the spaces to the left; \"left\" and \"center\" too (\"right\" is the default)", strjust),
    spec("isstrprop", Some(4), "isstrprop(str, category) — true for each character of that category: \"alpha\", \"alphanum\", \"digit\", \"lower\", \"upper\",\n  \"wspace\", \"punct\", \"cntrl\", \"graphic\", \"print\", \"xdigit\", \"ascii\". A string array or cell array gives a cell array of logical rows\n  (also for one text with \"ForceCellOutput\", true)", isstrprop),
    spec("regexptranslate", Some(2), "regexptranslate(\"escape\", str) — str with the characters special to regexp escaped, so it matches itself;\n  regexptranslate(\"wildcard\", str) — a wildcard pattern (*, ?, .) as a regular expression", regexptranslate),
    spec("isvarname", Some(1), "isvarname(s) — true if s can be a variable name: a letter, then letters, digits or _, at most 63 characters, not a keyword", isvarname),
    spec("matlab.lang.makeValidName", Some(1), "matlab.lang.makeValidName(s) — s made into a valid variable name: spaces removed (the next letter in capitals),\n  other characters that cannot be in a name become _, an x in front when it does not start with a letter or is a keyword", make_valid_name),
    spec("matlab.lang.makeUniqueStrings", Some(2), "matlab.lang.makeUniqueStrings(s) — s with _1, _2, … added to repeated texts so that all differ;\n  makeUniqueStrings(s, exclude) also keeps them different from the texts in exclude", make_unique_strings),
    spec("dec2base", Some(3), "dec2base(d, base) — whole numbers d ≥ 0 written in base 2 to 36 (characters, one row per number); dec2base(d, base, n) pads to n digits", dec2base),
    spec("base2dec", Some(2), "base2dec(s, base) — text of digits in base 2 to 36 read as numbers (one per row or element)", base2dec),
    spec("readlines", Some(3), "readlines(name) — the lines of a text file as a string array (a column), without their line ends;\n  readlines(name, \"EmptyLineRule\", \"skip\") leaves out empty lines (\"read\", the default, keeps them)", readlines),
    spec("writelines", Some(4), "writelines(lines, name) — write each text of lines as one line of a text file (replacing it);\n  writelines(lines, name, \"WriteMode\", \"append\") adds them at its end", writelines),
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
    spec("dir", Some(1), "dir — list the current folder; dir(name) a folder, a file, or names matching * and ? (\"*.csv\"; \"**/*.m\" searches subfolders)\n  s = dir(…) gives a struct array with name, folder, date, bytes, isdir and datenum", dir),
    spec("ls", Some(1), "ls — the names in the current folder; ls(name) in a folder or matching * and ?; t = ls gives them as text, one per line", ls),
    spec("copyfile", Some(3), "copyfile(source, destination) — copy a file or folder (with everything in it); source may use * and ?\n  copyfile(…, \"f\") also replaces read-only files. [status, msg, msgID] = copyfile(…) reports instead of giving an error", copyfile),
    spec("movefile", Some(3), "movefile(source, destination) — move or rename a file or folder; source may use * and ?\n  [status, msg, msgID] = movefile(…) reports instead of giving an error", movefile),
    spec("delete", None, "delete(name, …) — delete files; names may use * and ? (delete(\"*.tmp\")). A name that matches nothing gives a warning.\n  delete(obj) ends a handle object (see help classdef)", delete_files),
    spec("type", Some(1), "type name — print the text of a file, or of the function file name.m on the path", type_file),
    spec("tempname", Some(1), "tempname — a unique name for a temporary file in tempdir (nothing is made); tempname(folder) in that folder", tempname),
    spec("what", Some(1), "what — the code and data files in the current folder; what(folder) in another\n  w = what(…) gives a struct with path, m, mat, classes and packages", what),
    spec("fileattrib", Some(3), "fileattrib(name) — a file's attributes: directory, UserRead, UserWrite, UserExecute, …\n  [status, values] = fileattrib(name); fileattrib(name, \"-w\") makes it read-only, \"+w\" writable, \"+x\" runnable (optionally for \"u\", \"g\", \"o\" or \"a\")", fileattrib),
    // ---- language
    spec("missing", Some(0), "missing — a missing value: NaN among numbers, <missing> among strings (s(2) = missing; string(missing))", missing),
    spec("inputname", Some(1), "inputname(k) — in a function, the name of the variable its caller gave as argument k ('' for an expression)", inputname),
    spec("mfilename", Some(1), "mfilename — the name of the running file (a function file or a script run from a file), '' at the console\n  mfilename(\"fullpath\") — with its folder, without the extension", mfilename),
    spec("evalc", Some(1), "t = evalc(code) — run code as eval does and give back what it printed, as text", evalc),
    spec("validatestring", Some(5), "s = validatestring(str, valid) — the text in valid that str names: the same ignoring case, or the only one it starts\n  (\"lin\" names \"linear\"). An error lists the valid texts when str matches none or several", validatestring),
    spec("count", Some(4), "count(str, pat) — how many times pat occurs in str (not overlapping); for a string array, one count per element\n  pat may be a list of patterns; option \"IgnoreCase\", true", count),
    spec("reverse", Some(1), "reverse(str) — the characters in reverse order; for a string array or cell array, each element", reverse),
];

/// The argument limit of a builtin of this module, for `arity.rs`.
pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

/// The text builtins of this module, which see character rows as they are.
pub(crate) const RAW_TEXT: &[&str] = &[
    "extractBefore", "extractAfter", "extractBetween", "insertBefore", "insertAfter", "splitlines", "isStringScalar",
    "convertStringsToChars", "convertCharsToStrings", "count", "reverse", "validatestring", "eraseBetween", "replaceBetween",
    "erase", "deblank", "strjust", "isstrprop", "regexptranslate", "isvarname", "matlab.lang.makeValidName", "matlab.lang.makeUniqueStrings", "base2dec", "readlines", "writelines", "extract",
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
        Value::Num(m) if !m.is_empty() => Ok(Where::Pos(m.data.to_vec())),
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
            // a pattern not found gives a missing string for strings, '' for characters
            Where::Pats(_) if crate::strings::is_missing(s) => Ok(s.clone()),
            Where::Pats(p) => Ok(match find_first(s, p, 0) {
                Some((i, j)) => if before { s[..i].to_string() } else { s[j..].to_string() },
                None if matches!(t.kind, Kind::Str | Kind::Strs) => crate::strings::MISSING.to_string(),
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

/// Byte ranges in one text.
type Ranges = Vec<(usize, usize)>;

/// The pieces of text that `extractBetween`, `eraseBetween` and `replaceBetween` work on:
/// for each text, the byte ranges between the start and the end (patterns: every such
/// piece; positions: one). The "Boundaries" option is read from argument `opts`.
fn between(a: &[Value], opts: usize) -> Result<(Texts, Vec<Ranges>)> {
    let t = texts(arg(a, 0)?, "the text")?;
    let start = where_arg(arg(a, 1)?, "the start")?;
    let end = where_arg(arg(a, 2)?, "the end")?;
    let mut inclusive = matches!(start, Where::Pos(_));
    match a.get(opts..).unwrap_or(&[]) {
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
    let mut ranges = Vec::with_capacity(n);
    for (k, s) in t.data.iter().enumerate() {
        if crate::strings::is_missing(s) {
            ranges.push(Vec::new());
            continue;
        }
        ranges.push(match (&start, &end) {
            (Where::Pos(p), Where::Pos(q)) => {
                let len = nchars(s);
                let (i, j) = (checked_pos(pos_for(p, k, n)?, 1, len)?, checked_pos(pos_for(q, k, n)?, 1, len)?);
                if j < i {
                    return Err(Error::msg(format!("the end position {j} is before the start position {i}")));
                }
                let (i, j) = if inclusive { (i - 1, j) } else { (i, j - 1) };
                vec![(byte_at(s, i), byte_at(s, j.max(i)))]
            }
            (Where::Pats(sp), Where::Pats(ep)) => {
                let mut out = Vec::new();
                let mut from = 0;
                while let Some((i, j)) = find_first(s, sp, from) {
                    let Some((ei, ej)) = find_first(s, ep, j) else { break };
                    out.push(if inclusive { (i, ej) } else { (j, ei) });
                    from = ej;
                }
                out
            }
            _ => return Err(Error::msg("give two patterns or two positions, not one of each")),
        });
    }
    Ok((t, ranges))
}

fn extract_between(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (t, ranges) = between(&a, 3)?;
    let mut pieces: Vec<Vec<String>> = t.data.iter().zip(&ranges).map(|(s, r)| r.iter().map(|&(i, j)| s[i..j].to_string()).collect()).collect();
    if pieces.len() == 1 && matches!(t.kind, Kind::Char | Kind::Str) {
        return Ok(vec![t.column(pieces.pop().unwrap_or_default())]);
    }
    // several texts: the first piece of each, in their shape
    let out = pieces.into_iter().map(|p| p.into_iter().next().unwrap_or_default()).collect();
    Ok(vec![t.back(out)])
}

/// Each text with every piece between the boundaries replaced by `new(k)` (k: the text).
fn replace_ranges(t: &Texts, ranges: &[Ranges], new: impl Fn(usize) -> Result<String>) -> Result<Vec<String>> {
    t.data
        .iter()
        .zip(ranges)
        .enumerate()
        .map(|(k, (s, r))| {
            let mut out = String::new();
            let mut last = 0;
            for &(i, j) in r {
                out.push_str(&s[last..i]);
                out.push_str(&new(k)?);
                last = j;
            }
            out.push_str(&s[last..]);
            Ok(out)
        })
        .collect()
}

fn erase_between(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (t, ranges) = between(&a, 3)?;
    let out = replace_ranges(&t, &ranges, |_| Ok(String::new()))?;
    Ok(vec![t.back(out)])
}

fn replace_between(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (t, ranges) = between(&a, 4)?;
    let new = texts(arg(&a, 3)?, "the new text")?.data;
    let n = t.data.len();
    let out = replace_ranges(&t, &ranges, |k| match new.len() {
        1 => Ok(new[0].clone()),
        m if m == n => Ok(new[k].clone()),
        m => Err(Error::msg(format!("give one new text or one per text ({n}), not {m}"))),
    })?;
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

// ---------------------------------------------------------------- language

fn missing(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::scalar(f64::NAN)])
}

fn inputname(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let k = arg(&a, 0)?.as_scalar()?;
    if k < 1.0 || k.fract() != 0.0 {
        return Err(Error::msg("inputname: the argument number must be a whole number from 1"));
    }
    match it.caller_arg_name(k as usize) {
        Some(n) => Ok(vec![Value::Char(n.unwrap_or_default())]),
        None => Err(Error::msg("inputname can only be used inside a function")),
    }
}

fn mfilename(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let opt = match a.first() {
        None => String::new(),
        Some(v) => v.text().ok_or_else(|| Error::msg("mfilename: the option must be \"fullpath\" or \"class\""))?.to_ascii_lowercase(),
    };
    let file = it.running_file();
    let out = match (opt.as_str(), &file) {
        (_, None) => String::new(),
        ("", Some(p)) => p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        ("fullpath", Some(p)) => p.with_extension("").to_string_lossy().into_owned(),
        // the class of a method in an @Name folder or a classdef file
        ("class", Some(p)) => p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()).and_then(|n| n.strip_prefix('@')).unwrap_or("").to_string(),
        (o, _) => return Err(Error::msg(format!("mfilename: unknown option \"{o}\"")).hint("use \"fullpath\" or \"class\"")),
    };
    Ok(vec![Value::Char(out)])
}

fn evalc(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let code = arg(&a, 0)?.clone();
    if code.text().is_none() {
        return Err(Error::msg("evalc needs code as text"));
    }
    let (r, out) = it.capture_output(|it| it.call_named("eval", vec![code], 0));
    r?;
    Ok(vec![Value::Char(out)])
}

fn validatestring(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text to check")?;
    if t.data.len() != 1 {
        return Err(Error::msg("validatestring checks one text"));
    }
    let s = &t.data[0];
    let valid = texts(arg(&a, 1)?, "the valid texts")?.data;
    // the optional function name, variable name and argument number, for the message
    let mut who = String::new();
    for v in a.iter().skip(2) {
        if let Some(x) = v.text() {
            who = if who.is_empty() { x.to_string() } else { format!("{who}: {x}") };
        }
    }
    let lower = s.to_lowercase();
    let pick = |v: &str| t.back(vec![v.to_string()]);
    if let Some(v) = valid.iter().find(|v| v.to_lowercase() == lower) {
        return Ok(vec![pick(v)]);
    }
    let starts: Vec<&String> = if s.is_empty() { vec![] } else { valid.iter().filter(|v| v.to_lowercase().starts_with(&lower)).collect() };
    let listed = valid.iter().map(|v| format!("'{v}'")).collect::<Vec<_>>().join(", ");
    let head = if who.is_empty() { String::new() } else { format!("{who}: ") };
    match starts.as_slice() {
        [v] => Ok(vec![pick(v)]),
        [] => Err(Error::msg(format!("{head}'{s}' does not match any of the valid values: {listed}"))),
        many => {
            // several that all start with the shortest one: the shortest
            let short = many.iter().min_by_key(|v| v.len()).copied().unwrap_or(many[0]);
            if many.iter().all(|v| v.to_lowercase().starts_with(&short.to_lowercase())) {
                Ok(vec![pick(short)])
            } else {
                let these = many.iter().map(|v| format!("'{v}'")).collect::<Vec<_>>().join(", ");
                Err(Error::msg(format!("{head}'{s}' matches more than one of the valid values: {these}")))
            }
        }
    }
}

fn count(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let mut pats = texts(arg(&a, 1)?, "the pattern")?.data;
    if pats.iter().any(String::is_empty) {
        return Err(Error::msg("the pattern cannot be empty"));
    }
    let ignore = match (a.get(2), a.get(3)) {
        (None, _) => false,
        (Some(k), Some(v)) if k.text().is_some_and(|k| k.eq_ignore_ascii_case("ignorecase")) => v.is_true(),
        _ => return Err(Error::msg("the only option is \"IgnoreCase\", true")),
    };
    if ignore {
        pats = pats.iter().map(|p| p.to_lowercase()).collect();
    }
    let data = t
        .data
        .iter()
        .map(|s| {
            if crate::strings::is_missing(s) {
                return f64::NAN;
            }
            let s = if ignore { s.to_lowercase() } else { s.clone() };
            let mut n = 0.0;
            let mut from = 0;
            while let Some((_, j)) = find_first(&s, &pats, from) {
                n += 1.0;
                from = j;
            }
            n
        })
        .collect();
    Ok(vec![Value::Num(Matrix::new(t.rows, t.cols, data))])
}

fn reverse(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let out = t.data.iter().map(|s| if crate::strings::is_missing(s) { s.clone() } else { s.chars().rev().collect() }).collect();
    Ok(vec![t.back(out)])
}

// ---------------------------------------------------------------- listing, copying, moving

/// Whether `name` matches the pattern `pat` with `*` (any characters) and `?` (one).
fn wild_match(pat: &[char], name: &[char]) -> bool {
    match (pat.first(), name.first()) {
        (None, None) => true,
        (Some('*'), _) => wild_match(&pat[1..], name) || (!name.is_empty() && wild_match(pat, &name[1..])),
        (Some('?'), Some(_)) => wild_match(&pat[1..], &name[1..]),
        (Some(p), Some(n)) if p == n => wild_match(&pat[1..], &name[1..]),
        _ => false,
    }
}

fn has_wild(s: &str) -> bool {
    s.contains(['*', '?'])
}

fn sorted_entries(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The paths a name stands for: a file or folder as it is, or the names matching `*` and
/// `?` in the last part (`**` searches every folder below). Folders given as they are do
/// not list their contents here.
fn expand(name: &str) -> Vec<std::path::PathBuf> {
    let p = Path::new(name);
    if !has_wild(name) {
        return if p.exists() { vec![p.to_path_buf()] } else { vec![] };
    }
    // a/**/b*.m: every folder below a, then the last part
    if let Some((base, rest)) = name.split_once("**") {
        let base = if base.is_empty() { Path::new(".") } else { Path::new(base.trim_end_matches(['/', '\\'])) };
        let rest = rest.trim_start_matches(['/', '\\']);
        let pat: Vec<char> = if rest.is_empty() { vec!['*'] } else { rest.chars().collect() };
        let mut out = Vec::new();
        let mut todo = vec![if base.as_os_str().is_empty() { Path::new(".").to_path_buf() } else { base.to_path_buf() }];
        while let Some(d) = todo.pop() {
            for e in sorted_entries(&d) {
                let n: Vec<char> = e.file_name().map(|n| n.to_string_lossy().chars().collect()).unwrap_or_default();
                if wild_match(&pat, &n) {
                    out.push(e.clone());
                }
                if e.is_dir() {
                    todo.push(e);
                }
            }
        }
        out.sort();
        return out;
    }
    let (dir, last) = match p.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(d) => (d.to_path_buf(), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        None => (Path::new(".").to_path_buf(), name.to_string()),
    };
    let pat: Vec<char> = last.chars().collect();
    let parents = if has_wild(&dir.to_string_lossy()) { expand(&dir.to_string_lossy()) } else { vec![dir] };
    let mut out = Vec::new();
    for d in parents.iter().filter(|d| d.is_dir()) {
        for e in sorted_entries(d) {
            let n: Vec<char> = e.file_name().map(|n| n.to_string_lossy().chars().collect()).unwrap_or_default();
            // hidden files only for a pattern that starts with a dot
            if wild_match(&pat, &n) && (n.first() != Some(&'.') || pat.first() == Some(&'.')) {
                out.push(e);
            }
        }
    }
    out
}

/// The entries `dir` and `ls` show for `name`: a folder's contents, a file, or matches.
fn listing(name: &str) -> Vec<(String, std::path::PathBuf)> {
    let p = Path::new(name);
    let label = |e: &Path| e.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| e.display().to_string());
    if !has_wild(name) && p.is_dir() {
        return sorted_entries(p).into_iter().map(|e| (label(&e), e)).collect();
    }
    expand(name).into_iter().map(|e| (label(&e), e)).collect()
}

/// The local time zone's offset from UTC now, in seconds (0 when it cannot be found).
pub(crate) fn local_offset(it: &mut Interpreter) -> f64 {
    let now = it.call_named("datetime", vec![Value::Char("now".into()), Value::Char("TimeZone".into()), Value::Char("local".into())], 1);
    now.and_then(|t| it.call_named("tzoffset", t, 1))
        .and_then(|d| it.call_named("seconds", d, 1))
        .ok()
        .and_then(|v| v.first().and_then(|v| v.as_scalar().ok()))
        .unwrap_or(0.0)
}

/// Print names in columns, as a terminal listing does.
fn columns(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let w = names.iter().map(|n| n.chars().count()).max().unwrap_or(0) + 2;
    let per = (80 / w).max(1);
    let mut s = String::new();
    for row in names.chunks(per) {
        let line: String = row.iter().map(|n| format!("{n:<w$}")).collect();
        s.push_str(line.trim_end());
        s.push('\n');
    }
    s
}

fn dir(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = if a.is_empty() { ".".to_string() } else { name_arg(&a, 0)? };
    let mut entries = listing(&name);
    // a folder's listing starts with . and .., as in MATLAB
    let p = Path::new(&name);
    if !has_wild(&name) && p.is_dir() {
        entries.insert(0, ("..".into(), p.join("..")));
        entries.insert(0, (".".into(), p.to_path_buf()));
    }
    if nargout == 0 {
        if entries.is_empty() {
            it.print(&format!("Warning: `{name}` not found.\n"));
            return Ok(vec![]);
        }
        let names: Vec<String> = entries.into_iter().map(|e| e.0).collect();
        it.print(&format!("\n{}\n", columns(&names)));
        return Ok(vec![]);
    }
    let off = local_offset(it);
    let fields = ["name", "folder", "date", "bytes", "isdir", "datenum"].map(String::from).to_vec();
    let mut elems = Vec::new();
    for (label, path) in entries {
        let meta = std::fs::metadata(&path).ok();
        let folder = std::fs::canonicalize(&path)
            .ok()
            .and_then(|c| if label == "." || label == ".." { std::fs::canonicalize(p).ok() } else { c.parent().map(Path::to_path_buf) })
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(f64::NAN, |d| d.as_secs() as f64);
        let local = secs + off;
        let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
        let bytes = if is_dir { 0.0 } else { meta.as_ref().map_or(0.0, |m| m.len() as f64) };
        elems.push(vec![
            Value::Char(label),
            Value::Char(folder),
            Value::Char(if secs.is_nan() { String::new() } else { crate::time::format_datetime(local, "dd-MMM-yyyy HH:mm:ss") }),
            Value::scalar(bytes),
            Value::boolean(is_dir),
            Value::scalar(local / 86400.0 + 719529.0),
        ]);
    }
    let n = elems.len();
    let st = crate::containers::StructArray { nd: Vec::new(), class: None, rows: n, cols: 1, fields, elems };
    Ok(vec![crate::containers::struct_val(st)])
}

fn ls(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = if a.is_empty() { ".".to_string() } else { name_arg(&a, 0)? };
    let names: Vec<String> = listing(&name).into_iter().map(|e| e.0).filter(|n| !n.starts_with('.')).collect();
    if names.is_empty() && !Path::new(&name).is_dir() {
        return Err(Error::msg(format!("ls: `{name}` not found")));
    }
    if nargout == 0 {
        let s = columns(&names);
        it.print(&s);
        return Ok(vec![]);
    }
    Ok(vec![Value::Char(names.iter().map(|n| format!("{n}\n")).collect())])
}

/// Copy a file, or a folder with everything in it.
fn copy_path(from: &Path, to: &Path, force: bool) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in sorted_entries(from) {
            copy_path(&e, &to.join(e.file_name().unwrap_or_default()), force)?;
        }
        return Ok(());
    }
    if force && to.exists() {
        if let Ok(m) = std::fs::metadata(to) {
            let mut perm = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(to, perm);
        }
    }
    std::fs::copy(from, to).map(|_| ())
}

/// The sources and destinations of copyfile and movefile: one source to a name, or
/// several (a pattern) into a folder.
fn file_pairs(a: &[Value], what: &str) -> Result<(Vec<(std::path::PathBuf, std::path::PathBuf)>, bool)> {
    let src = name_arg(a, 0)?;
    let dst = std::path::PathBuf::from(name_arg(a, 1)?);
    let force = match a.get(2) {
        None => false,
        Some(v) if v.text().is_some_and(|s| s.eq_ignore_ascii_case("f")) => true,
        Some(_) => return Err(Error::msg(format!("{what}: the only option is \"f\""))),
    };
    let froms = expand(&src);
    if froms.is_empty() {
        return Err(Error::msg(format!("No matching files were found for `{src}`")));
    }
    let into = dst.is_dir() || froms.len() > 1 || has_wild(&src);
    if into && !dst.is_dir() {
        std::fs::create_dir_all(&dst).map_err(|e| Error::msg(format!("cannot make the folder `{}`: {e}", dst.display())))?;
    }
    let pairs = froms
        .into_iter()
        .map(|f| {
            let to = if into { dst.join(f.file_name().unwrap_or_default()) } else { dst.clone() };
            (f, to)
        })
        .collect();
    Ok((pairs, force))
}

fn copyfile(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (pairs, force) = match file_pairs(&a, "copyfile") {
        Ok(p) => p,
        Err(e) => return report(it, nargout, false, &e.message, "MATLAB:COPYFILE:FileDoesNotExist", false),
    };
    for (from, to) in pairs {
        if let Err(e) = copy_path(&from, &to, force) {
            return report(it, nargout, false, &format!("cannot copy `{}` to `{}`: {e}", from.display(), to.display()), "MATLAB:COPYFILE:OSError", false);
        }
    }
    report(it, nargout, true, "", "", false)
}

fn movefile(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (pairs, force) = match file_pairs(&a, "movefile") {
        Ok(p) => p,
        Err(e) => return report(it, nargout, false, &e.message, "MATLAB:MOVEFILE:FileDoesNotExist", false),
    };
    for (from, to) in pairs {
        // a rename, or a copy and a delete across disks
        let r = std::fs::rename(&from, &to).or_else(|_| {
            copy_path(&from, &to, force)?;
            if from.is_dir() { std::fs::remove_dir_all(&from) } else { std::fs::remove_file(&from) }
        });
        if let Err(e) = r {
            return report(it, nargout, false, &format!("cannot move `{}` to `{}`: {e}", from.display(), to.display()), "MATLAB:MOVEFILE:OSError", false);
        }
    }
    report(it, nargout, true, "", "", false)
}

fn delete_files(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.is_empty() {
        return Err(Error::msg("delete needs a file name"));
    }
    for v in &a {
        let t = texts(v, "the file name").map_err(|_| Error::msg("delete needs file names, or a handle object or listener"))?;
        for name in &t.data {
            let found: Vec<_> = expand(name).into_iter().filter(|p| !p.is_dir()).collect();
            if found.is_empty() {
                it.print(&format!("Warning: File '{name}' not found.\n"));
            }
            for f in found {
                std::fs::remove_file(&f).map_err(|e| Error::msg(format!("cannot delete `{}`: {e}", f.display())))?;
            }
        }
    }
    Ok(vec![])
}

fn type_file(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = name_arg(&a, 0)?;
    let path = if Path::new(&name).is_file() { Some(std::path::PathBuf::from(&name)) } else { it.find_file(&name) };
    let Some(path) = path else { return Err(Error::msg(format!("type: `{name}` not found")).hint("give a file name, or the name of a function file on the path")) };
    let text = std::fs::read_to_string(&path).map_err(|e| Error::msg(format!("type: cannot read `{}`: {e}", path.display())))?;
    let end = if text.ends_with('\n') { "" } else { "\n" };
    it.print(&format!("\n{text}{end}\n"));
    Ok(vec![])
}

fn tempname(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = match a.first() {
        Some(_) => std::path::PathBuf::from(name_arg(&a, 0)?),
        None => std::env::temp_dir(),
    };
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut h = t ^ (u64::from(std::process::id()) << 32) ^ N.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    loop {
        let p = dir.join(format!("tp{h:016x}"));
        if !p.exists() {
            return Ok(vec![Value::Char(p.display().to_string())]);
        }
        h = h.wrapping_add(1);
    }
}

fn what(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = if a.is_empty() { ".".to_string() } else { name_arg(&a, 0)? };
    let dir = Path::new(&name);
    if !dir.is_dir() {
        return Err(Error::msg(format!("what: `{name}` is not a folder")));
    }
    let full = std::fs::canonicalize(dir).map(|d| d.display().to_string()).unwrap_or_else(|_| name.clone());
    let (mut code, mut mat, mut classes, mut packages) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for e in sorted_entries(dir) {
        let n = e.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if e.is_dir() {
            if let Some(c) = n.strip_prefix('@') {
                classes.push(c.to_string());
            } else if let Some(p) = n.strip_prefix('+') {
                packages.push(p.to_string());
            }
        } else if n.ends_with(".m") || n.ends_with(".nm") {
            code.push(n);
        } else if n.ends_with(".mat") {
            mat.push(n);
        }
    }
    if nargout == 0 {
        let mut s = String::new();
        for (title, list) in [("Code files", &code), ("MAT-files", &mat), ("Classes", &classes), ("Packages", &packages)] {
            if !list.is_empty() {
                s.push_str(&format!("\n{title} in folder {full}\n\n{}", columns(list)));
            }
        }
        if s.is_empty() {
            s = format!("\nNo code or data files in folder {full}\n");
        }
        it.print(&format!("{s}\n"));
        return Ok(vec![]);
    }
    let cell = |v: Vec<String>| {
        let n = v.len();
        Value::Cell(Rc::new(CellArray::new(n, if n == 0 { 0 } else { 1 }, v.into_iter().map(Value::Char).collect())))
    };
    let st = crate::containers::StructArray::scalar(vec![
        ("path".into(), Value::Char(full)),
        ("m".into(), cell(code)),
        ("mat".into(), cell(mat)),
        ("classes".into(), cell(classes)),
        ("packages".into(), cell(packages)),
    ]);
    Ok(vec![crate::containers::struct_val(st)])
}

fn fileattrib(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = if a.is_empty() { ".".to_string() } else { name_arg(&a, 0)? };
    let p = Path::new(&name);
    let meta = match std::fs::metadata(p) {
        Ok(m) => m,
        Err(_) => {
            if nargout == 0 {
                return Err(Error::msg(format!("fileattrib: `{name}` not found")));
            }
            return Ok(vec![Value::boolean(false), Value::Char("No such file or directory.".into()), Value::Char("MATLAB:FILEATTRIB:CannotFindFile".into())]);
        }
    };
    if let Some(mode) = a.get(1) {
        let mode = mode.text().ok_or_else(|| Error::msg("fileattrib: the mode must be text such as \"+w\" or \"-x\""))?.to_string();
        let users = a.get(2).and_then(Value::text).unwrap_or("u").to_string();
        set_mode(p, &meta, &mode, &users)?;
        return if nargout == 0 { Ok(vec![]) } else { Ok(vec![Value::boolean(true), Value::Char(String::new()), Value::Char(String::new())]) };
    }
    let full = std::fs::canonicalize(p).map(|d| d.display().to_string()).unwrap_or(name);
    let mut f: Vec<(String, Value)> = vec![("Name".into(), Value::Char(full)), ("archive".into(), Value::scalar(f64::NAN)), ("system".into(), Value::scalar(f64::NAN)), ("hidden".into(), Value::scalar(f64::NAN)), ("directory".into(), Value::boolean(meta.is_dir()))];
    let bits = mode_bits(&meta);
    for (k, who) in ["User", "Group", "Other"].iter().enumerate() {
        for (j, what) in ["Read", "Write", "Execute"].iter().enumerate() {
            f.push((format!("{who}{what}"), Value::boolean(bits & (0o400 >> (k * 3 + j)) != 0)));
        }
    }
    let st = crate::containers::struct_val(crate::containers::StructArray::scalar(f));
    if nargout == 0 {
        it.print(&st.display("ans"));
        return Ok(vec![]);
    }
    Ok(vec![Value::boolean(true), st, Value::Char(String::new())])
}

#[cfg(unix)]
fn mode_bits(m: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode()
}

#[cfg(not(unix))]
fn mode_bits(m: &std::fs::Metadata) -> u32 {
    if m.permissions().readonly() { 0o555 } else { 0o777 }
}

/// fileattrib(name, "+w") and the like: r, w or x on or off for u, g, o or a.
fn set_mode(p: &Path, meta: &std::fs::Metadata, mode: &str, users: &str) -> Result<()> {
    let mut chars = mode.chars();
    let on = match chars.next() {
        Some('+') => true,
        Some('-') => false,
        _ => return Err(Error::msg(format!("fileattrib: the mode `{mode}` must start with + or -"))),
    };
    let mut bits = 0u32;
    for c in chars {
        bits |= match c {
            'r' => 0o4,
            'w' => 0o2,
            'x' => 0o1,
            'a' | 's' | 'h' => continue,
            _ => return Err(Error::msg(format!("fileattrib: unknown attribute `{c}`")).hint("use r, w or x")),
        };
    }
    let mut mask = 0u32;
    for u in users.chars() {
        mask |= match u {
            'u' => bits << 6,
            'g' => bits << 3,
            'o' => bits,
            'a' => (bits << 6) | (bits << 3) | bits,
            ' ' => 0,
            _ => return Err(Error::msg(format!("fileattrib: unknown users `{u}`")).hint("use u, g, o or a")),
        };
    }
    let old = mode_bits(meta);
    let new = if on { old | mask } else { old & !mask };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(new)).map_err(|e| Error::msg(format!("fileattrib: {e}")))
    }
    #[cfg(not(unix))]
    {
        let mut perm = meta.permissions();
        perm.set_readonly(new & 0o222 == 0);
        std::fs::set_permissions(p, perm).map_err(|e| Error::msg(format!("fileattrib: {e}")))
    }
}

// ---------------------------------------------------------------- more text: erase, deblank, …

fn erase(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let pats: Vec<String> = texts(arg(&a, 1)?, "the pattern")?.data.into_iter().filter(|p| !p.is_empty()).collect();
    let out = t
        .data
        .iter()
        .map(|s| {
            if crate::strings::is_missing(s) {
                return s.clone();
            }
            // the longest pattern first where several match at one place, as MATLAB does
            let mut out = String::new();
            let mut i = 0;
            while i < s.len() {
                match pats.iter().filter(|p| s[i..].starts_with(p.as_str())).max_by_key(|p| p.len()) {
                    Some(p) => i += p.len(),
                    None => {
                        let c = s[i..].chars().next().unwrap_or(' ');
                        out.push(c);
                        i += c.len_utf8();
                    }
                }
            }
            out
        })
        .collect();
    Ok(vec![t.back(out)])
}

fn deblank(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if let Some(Value::CharMat(m)) = a.first() {
        // a character matrix: drop the columns of blanks at the end of every row
        let blank = |c: f64| c == 0.0 || char::from_u32(c as u32).is_some_and(char::is_whitespace);
        let keep = (0..m.cols).rev().find(|&c| (0..m.rows).any(|r| !blank(m.get(r, c)))).map_or(0, |c| c + 1);
        let data = (0..keep).flat_map(|c| (0..m.rows).map(move |r| (r, c))).map(|(r, c)| m.get(r, c)).collect();
        return Ok(vec![crate::value::char_value(&Matrix::new(m.rows, keep, data))]);
    }
    let t = texts(arg(&a, 0)?, "the text")?;
    let out = t.data.iter().map(|s| if crate::strings::is_missing(s) { s.clone() } else { s.trim_end_matches(|c: char| c.is_whitespace() || c == '\0').to_string() }).collect();
    Ok(vec![t.back(out)])
}

fn strjust(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let how = match a.get(1) {
        Some(v) => texts(v, "the justification")?.data.first().cloned().unwrap_or_default().to_ascii_lowercase(),
        None => "right".into(),
    };
    let just = |s: &str| -> Result<String> {
        let width = s.chars().count();
        let body = s.trim_matches(' ');
        let pad = width - body.chars().count();
        Ok(match how.as_str() {
            "right" => format!("{}{body}", " ".repeat(pad)),
            "left" => format!("{body}{}", " ".repeat(pad)),
            "center" => format!("{}{body}{}", " ".repeat(pad / 2), " ".repeat(pad - pad / 2)),
            other => return Err(Error::msg(format!("strjust: the justification is \"left\", \"right\" or \"center\", not \"{other}\""))),
        })
    };
    if let Some(Value::CharMat(m)) = a.first() {
        let rows: Vec<String> = crate::value::char_rows(m);
        let out = rows.iter().map(|r| just(r)).collect::<Result<Vec<_>>>()?;
        let data = (0..m.cols).flat_map(|c| out.iter().map(move |r| r.chars().nth(c).map_or(32.0, |ch| ch as u32 as f64))).collect();
        return Ok(vec![crate::value::char_value(&Matrix::new(m.rows, m.cols, data))]);
    }
    let t = texts(arg(&a, 0)?, "the text")?;
    let out = t.data.iter().map(|s| just(s)).collect::<Result<Vec<_>>>()?;
    Ok(vec![t.back(out)])
}

fn isstrprop(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let cat = texts(arg(&a, 1)?, "the category")?.data.first().cloned().unwrap_or_default().to_ascii_lowercase();
    let force = match (a.get(2), a.get(3)) {
        (Some(k), Some(v)) if k.text().is_some_and(|k| k.eq_ignore_ascii_case("forcecelloutput")) => v.as_scalar()? != 0.0,
        (None, None) => false,
        _ => return Err(Error::msg("isstrprop: the only option is \"ForceCellOutput\", true or false")),
    };
    let test: fn(char) -> bool = match cat.as_str() {
        "alpha" => char::is_alphabetic,
        "alphanum" => char::is_alphanumeric,
        "digit" => |c| c.is_ascii_digit(),
        "lower" => char::is_lowercase,
        "upper" => char::is_uppercase,
        "wspace" => char::is_whitespace,
        "punct" => |c| c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()),
        "cntrl" => char::is_control,
        "graphic" | "graph" => |c| !c.is_whitespace() && !c.is_control(),
        "print" => |c| !c.is_control(),
        "xdigit" => |c| c.is_ascii_hexdigit(),
        "ascii" => |c| c.is_ascii(),
        other => return Err(Error::msg(format!("isstrprop: unknown category \"{other}\"")).hint("alpha, alphanum, digit, lower, upper, wspace, punct, cntrl, graphic, print, xdigit, ascii")),
    };
    let row = |s: &str| Value::Bool(Matrix::row_vec(s.chars().map(|c| test(c) as u8 as f64).collect()));
    if matches!(t.kind, Kind::Char | Kind::Str) && !force {
        return Ok(vec![row(&t.data[0])]);
    }
    Ok(vec![Value::Cell(Rc::new(CellArray::new(t.rows, t.cols, t.data.iter().map(|s| row(s)).collect())))])
}

fn regexptranslate(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let op = texts(arg(&a, 0)?, "the operation")?.data.first().cloned().unwrap_or_default().to_ascii_lowercase();
    let t = texts(arg(&a, 1)?, "the text")?;
    let out = t
        .data
        .iter()
        .map(|s| match op.as_str() {
            "escape" => Ok(s.chars().fold(String::new(), |mut o, c| {
                if "\\^$.|?*+()[]{}".contains(c) {
                    o.push('\\');
                }
                o.push(c);
                o
            })),
            "wildcard" => Ok(s.chars().fold(String::new(), |mut o, c| {
                match c {
                    '*' => o.push_str(".*"),
                    '?' => o.push('.'),
                    '.' => o.push_str("\\."),
                    c => o.push(c),
                }
                o
            })),
            other => Err(Error::msg(format!("regexptranslate: the operation is \"escape\" or \"wildcard\", not \"{other}\""))),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(vec![t.back(out)])
}

/// MATLAB's keywords, which cannot be variable names.
const KEYWORDS: &[&str] = &[
    "break", "case", "catch", "classdef", "continue", "else", "elseif", "end", "for", "function", "global", "if", "otherwise", "parfor", "persistent", "return", "spmd", "switch", "try", "while",
];

fn valid_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic()) && cs.all(|c| c.is_ascii_alphanumeric() || c == '_') && s.len() <= 63 && !KEYWORDS.contains(&s)
}

fn isvarname(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let ok = match arg(&a, 0)? {
        v @ (Value::Char(_) | Value::Str(_)) => valid_name(v.text().unwrap_or_default()),
        _ => false,
    };
    Ok(vec![Value::boolean(ok)])
}

fn make_valid(s: &str) -> String {
    if valid_name(s) {
        return s.to_string();
    }
    // spaces go, and the letter after them becomes a capital
    let mut out = String::new();
    let mut cap = false;
    for c in s.trim().chars() {
        if c.is_whitespace() {
            cap = !out.is_empty();
        } else if c.is_ascii_alphanumeric() || c == '_' {
            out.extend(if cap { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] });
            cap = false;
        } else {
            out.push('_');
            cap = false;
        }
    }
    if KEYWORDS.contains(&out.as_str()) {
        let mut cs = out.chars();
        out = format!("x{}{}", cs.next().map(|c| c.to_ascii_uppercase()).unwrap_or('_'), cs.as_str());
    } else if !out.starts_with(|c: char| c.is_ascii_alphabetic()) {
        out = format!("x{out}");
    }
    out.chars().take(63).collect()
}

fn make_valid_name(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the text")?;
    let out = t.data.iter().map(|s| make_valid(s)).collect();
    Ok(vec![t.back(out)])
}

fn make_unique_strings(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let t = texts(arg(&a, 0)?, "the texts")?;
    let mut taken: std::collections::HashSet<String> = match a.get(1) {
        Some(Value::Num(_)) => return Err(Error::msg("makeUniqueStrings: only texts to exclude are supported, not positions")),
        Some(v) => texts(v, "the texts to exclude")?.data.into_iter().collect(),
        None => Default::default(),
    };
    let mut out = Vec::with_capacity(t.data.len());
    for s in &t.data {
        let mut name = s.clone();
        let mut k = 1;
        while taken.contains(&name) {
            name = format!("{s}_{k}");
            k += 1;
        }
        taken.insert(name.clone());
        out.push(name);
    }
    Ok(vec![t.back(out)])
}

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn base_arg(a: &[Value], i: usize) -> Result<u32> {
    let b = arg(a, i)?.as_scalar()?;
    if b.fract() != 0.0 || !(2.0..=36.0).contains(&b) {
        return Err(Error::msg(format!("the base must be a whole number from 2 to 36, got {b}")));
    }
    Ok(b as u32)
}

fn dec2base(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let d = arg(&a, 0)?.to_matrix()?;
    let base = base_arg(&a, 1)? as u64;
    let width = match a.get(2) {
        Some(v) => v.as_scalar()? as usize,
        None => 0,
    };
    let rows = d
        .data
        .iter()
        .map(|&x| {
            if x < 0.0 || x.fract() != 0.0 || x > 2f64.powi(53) {
                return Err(Error::msg(format!("dec2base: {x} is not a whole number from 0 to 2^53")));
            }
            let (mut n, mut digits) = (x as u64, Vec::new());
            loop {
                digits.push(DIGITS[(n % base) as usize] as char);
                n /= base;
                if n == 0 {
                    break;
                }
            }
            Ok(digits.into_iter().rev().collect::<String>())
        })
        .collect::<Result<Vec<_>>>()?;
    // one row per number, padded with zeros on the left to the same width
    let w = rows.iter().map(String::len).max().unwrap_or(0).max(width);
    let rows: Vec<String> = rows.into_iter().map(|r| format!("{}{r}", "0".repeat(w - r.len()))).collect();
    if rows.len() == 1 {
        return Ok(vec![Value::Char(rows.into_iter().next().unwrap_or_default())]);
    }
    let data = (0..w).flat_map(|c| rows.iter().map(move |r| r.as_bytes()[c] as f64)).collect();
    Ok(vec![crate::value::char_value(&Matrix::new(rows.len(), w, data))])
}

fn base2dec(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let base = base_arg(&a, 1)?;
    let rows: Vec<String> = match arg(&a, 0)? {
        Value::CharMat(m) => crate::value::char_rows(m),
        v => texts(v, "the text")?.data,
    };
    let vals = rows
        .iter()
        .map(|r| {
            let r = r.trim();
            if r.is_empty() {
                return f64::NAN;
            }
            r.chars().try_fold(0.0f64, |acc, c| c.to_digit(base).map(|d| acc * base as f64 + d as f64)).unwrap_or(f64::NAN)
        })
        .collect();
    Ok(vec![Value::Num(Matrix::col_vec(vals))])
}

fn readlines(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = name_arg(&a, 0).map_err(|_| Error::msg("readlines: the file name must be one text"))?;
    let skip = match (a.get(1), a.get(2)) {
        (None, None) => false,
        (Some(k), Some(v)) if k.text().is_some_and(|k| k.eq_ignore_ascii_case("emptylinerule")) => match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("skip") => true,
            Some("read") => false,
            _ => return Err(Error::msg("readlines: \"EmptyLineRule\" is \"read\" or \"skip\"")),
        },
        _ => return Err(Error::msg("readlines: the only option is \"EmptyLineRule\"")),
    };
    let text = std::fs::read_to_string(&name).map_err(|e| Error::msg(format!("readlines: cannot read `{name}`: {e}")))?;
    let mut lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
    // a final line end does not start another line
    if text.ends_with('\n') {
        lines.pop();
    }
    if skip {
        lines.retain(|l| !l.is_empty());
    }
    let n = lines.len();
    Ok(vec![if n == 0 { Value::Strs(Rc::new(crate::strings::StrArray { rows: 0, cols: 1, data: vec![] })) } else { crate::strings::value(n, 1, lines) }])
}

fn writelines(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let lines = texts(arg(&a, 0)?, "the lines")?.data;
    let name = name_arg(&a, 1).map_err(|_| Error::msg("writelines: the file name must be one text"))?;
    let append = match (a.get(2), a.get(3)) {
        (None, None) => false,
        (Some(k), Some(v)) if k.text().is_some_and(|k| k.eq_ignore_ascii_case("writemode")) => match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("append") => true,
            Some("overwrite") => false,
            _ => return Err(Error::msg("writelines: \"WriteMode\" is \"overwrite\" or \"append\"")),
        },
        _ => return Err(Error::msg("writelines: the only option is \"WriteMode\"")),
    };
    let mut body = String::new();
    for l in &lines {
        if !crate::strings::is_missing(l) {
            body.push_str(l);
        }
        body.push('\n');
    }
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(&name).map_err(|e| Error::msg(format!("writelines: cannot write `{name}`: {e}")))?;
    f.write_all(body.as_bytes()).map_err(|e| Error::msg(format!("writelines: cannot write `{name}`: {e}")))?;
    Ok(vec![])
}
