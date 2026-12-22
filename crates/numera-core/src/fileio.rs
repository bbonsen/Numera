//! Files by identifier, as in MATLAB: `fopen`, `fclose`, `fgetl`, `fgets`, `feof`,
//! `frewind`, `ftell`, `fseek`, `fprintf(fid, …)` and `textscan(fid, …)`; and the path
//! helpers `fullfile` and `fileparts`.
//!
//! Open files live in a table per thread (the interpreter's thread), numbered from 3: 1 is
//! the output and 2 the error output, which both print to the console. Each file is a
//! buffered reader over the open file; a write first drops what the reader buffered, so
//! reading and writing a file opened with "r+" or "w+" see one position, as in C.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};

struct OpenFile {
    name: String,
    mode: String,
    f: BufReader<File>,
    read: bool,
    write: bool,
    /// Set when a read reached the end, as C's end-of-file flag (cleared by a seek).
    eof: bool,
}

#[derive(Default)]
struct Files {
    open: BTreeMap<i32, OpenFile>,
}

thread_local! {
    static FILES: RefCell<Files> = RefCell::new(Files::default());
}

fn bad_fid(fid: f64) -> Error {
    Error::msg(format!("invalid file identifier {}", crate::value::fmt_num(fid))).hint("use the number fopen returned, after checking it is not -1")
}

/// The file identifier in `v`, if it is a number.
fn fid_of(v: &Value) -> Result<i32> {
    let x = v.as_scalar()?;
    if x.fract() != 0.0 || !(0.0..=i32::MAX as f64).contains(&x) {
        return Err(bad_fid(x));
    }
    Ok(x as i32)
}

/// Run `f` on the open file `fid`.
fn with<T>(fid: i32, f: impl FnOnce(&mut OpenFile) -> Result<T>) -> Result<T> {
    FILES.with(|t| match t.borrow_mut().open.get_mut(&fid) {
        Some(file) => f(file),
        None => Err(bad_fid(fid as f64)),
    })
}

fn io(what: &str, e: std::io::Error) -> Error {
    Error::msg(format!("{what}: {e}"))
}

/// True for a value that is a file identifier as the first argument of `fprintf` or
/// `textscan`: a whole number, followed by more arguments.
pub(crate) fn is_fid(a: &[Value]) -> bool {
    matches!(a.first(), Some(Value::Num(m)) if m.is_scalar() && m.data[0] >= 1.0 && m.data[0].fract() == 0.0) && a.len() >= 2
}

/// Write text to the file `fid` (1 and 2 print to the console). Returns the bytes written.
pub(crate) fn write_to(it: &mut Interpreter, fid: i32, s: &str) -> Result<usize> {
    if fid == 1 || fid == 2 {
        it.print(s);
        return Ok(s.len());
    }
    with(fid, |file| {
        if !file.write {
            return Err(Error::msg(format!("{} was opened for reading only (\"{}\")", file.name, file.mode)).hint("open it with \"w\", \"a\" or \"r+\" to write"));
        }
        // drop what the reader buffered, so the write lands at the position the program sees
        // (stream_position alone keeps the buffer; a seek to an absolute position drops it)
        let pos = file.f.stream_position().map_err(|e| io("cannot write", e))?;
        file.f.seek(SeekFrom::Start(pos)).map_err(|e| io("cannot write", e))?;
        file.f.get_mut().write_all(s.as_bytes()).map_err(|e| io(&format!("cannot write to {}", file.name), e))?;
        Ok(s.len())
    })
}

/// The rest of the file `fid` as text, without moving its position.
fn rest(fid: i32) -> Result<String> {
    with(fid, |file| {
        if !file.read {
            return Err(Error::msg(format!("{} was opened for writing only (\"{}\")", file.name, file.mode)));
        }
        let pos = file.f.stream_position().map_err(|e| io("cannot read", e))?;
        let mut bytes = Vec::new();
        file.f.read_to_end(&mut bytes).map_err(|e| io(&format!("cannot read {}", file.name), e))?;
        file.f.seek(SeekFrom::Start(pos)).map_err(|e| io("cannot read", e))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

/// Move the position of `fid` forward by `bytes`.
fn advance(fid: i32, bytes: usize) -> Result<()> {
    with(fid, |file| {
        file.f.seek_relative(bytes as i64).map_err(|e| io("cannot read", e))?;
        file.eof = file.f.fill_buf().map(|b| b.is_empty()).unwrap_or(true);
        Ok(())
    })
}

/// One line of `fid` with its line ending (at most `limit` characters), or None at the end.
fn line(fid: i32, limit: Option<usize>) -> Result<Option<String>> {
    with(fid, |file| {
        if !file.read {
            return Err(Error::msg(format!("{} was opened for writing only (\"{}\")", file.name, file.mode)));
        }
        let mut bytes = Vec::new();
        match limit {
            None => {
                file.f.read_until(b'\n', &mut bytes).map_err(|e| io(&format!("cannot read {}", file.name), e))?;
            }
            Some(n) => {
                // up to n characters, stopping after a newline
                let mut chars = 0;
                while chars < n {
                    let buf = file.f.fill_buf().map_err(|e| io(&format!("cannot read {}", file.name), e))?;
                    let Some(&b) = buf.first() else { break };
                    // the length of the UTF-8 character starting here
                    let len = match b {
                        0..=0x7f => 1,
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        _ => 4,
                    };
                    let mut ch = [0u8; 4];
                    let got = file.f.read(&mut ch[..len]).map_err(|e| io("cannot read", e))?;
                    bytes.extend_from_slice(&ch[..got]);
                    chars += 1;
                    if b == b'\n' {
                        break;
                    }
                }
            }
        }
        file.eof = file.f.fill_buf().map(|b| b.is_empty()).unwrap_or(true);
        Ok(if bytes.is_empty() { None } else { Some(String::from_utf8_lossy(&bytes).into_owned()) })
    })
}

fn text_arg<'a>(a: &'a [Value], i: usize, what: &str) -> Result<&'a str> {
    a.get(i).and_then(|v| v.text()).ok_or_else(|| Error::msg(format!("{what} must be text")))
}

fn fopen(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let first = a.first().ok_or_else(|| Error::msg("fopen needs a file name"))?;
    if first.text() == Some("all") {
        let ids: Vec<f64> = FILES.with(|t| t.borrow().open.keys().map(|&k| k as f64).collect());
        return Ok(vec![Value::Num(crate::Matrix::row_vec(ids))]);
    }
    if first.text().is_none() {
        // [name, permission] = fopen(fid)
        let fid = fid_of(first)?;
        let (name, mode) = match fid {
            1 => ("\"stdout\"".to_string(), "a".to_string()),
            2 => ("\"stderr\"".to_string(), "a".to_string()),
            _ => FILES.with(|t| t.borrow().open.get(&fid).map(|f| (f.name.clone(), f.mode.clone()))).unwrap_or_default(),
        };
        return Ok(vec![Value::Char(name), Value::Char(mode)]);
    }
    let name = text_arg(&a, 0, "the file name")?.to_string();
    let mode = if a.len() > 1 { text_arg(&a, 1, "the permission")?.to_string() } else { "r".to_string() };
    // "t" (text) and "b" (binary) make no difference here; "W" and "A" are "w" and "a"
    let m: String = mode.chars().filter(|c| !matches!(c, 't' | 'b')).collect::<String>().to_lowercase();
    let mut o = OpenOptions::new();
    let (read, write) = match m.as_str() {
        "r" => (true, false),
        "w" => (false, true),
        "a" => (false, true),
        "r+" => (true, true),
        "w+" => (true, true),
        "a+" => (true, true),
        _ => return Err(Error::msg(format!("unknown permission \"{mode}\"")).hint("use \"r\", \"w\", \"a\", \"r+\", \"w+\" or \"a+\"")),
    };
    match m.as_str() {
        "r" => o.read(true),
        "w" => o.write(true).create(true).truncate(true),
        "a" => o.append(true).create(true),
        "r+" => o.read(true).write(true),
        "w+" => o.read(true).write(true).create(true).truncate(true),
        _ => o.read(true).append(true).create(true),
    };
    // a fourth argument (the encoding) is accepted: files are read and written as UTF-8
    let failed = |msg: String| -> Result<Vec<Value>> {
        let mut out = vec![Value::scalar(-1.0)];
        if nargout > 1 {
            out.push(Value::Char(msg));
        }
        Ok(out)
    };
    if std::path::Path::new(&name).is_dir() {
        return failed(format!("{name} is a folder"));
    }
    let f = match o.open(&name) {
        Ok(f) => f,
        Err(e) => return failed(e.to_string()),
    };
    let fid = FILES.with(|t| {
        let mut t = t.borrow_mut();
        let fid = (3..).find(|k| !t.open.contains_key(k)).unwrap_or(3);
        t.open.insert(fid, OpenFile { name, mode, f: BufReader::new(f), read, write, eof: false });
        fid
    });
    let mut out = vec![Value::scalar(fid as f64)];
    if nargout > 1 {
        out.push(Value::Char(String::new()));
    }
    Ok(out)
}

fn fclose(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = a.first().ok_or_else(|| Error::msg("fclose needs a file identifier or \"all\""))?;
    if v.text() == Some("all") {
        FILES.with(|t| t.borrow_mut().open.clear());
        return Ok(vec![Value::scalar(0.0)]);
    }
    let fid = fid_of(v)?;
    if fid == 1 || fid == 2 {
        return Ok(vec![Value::scalar(0.0)]);
    }
    match FILES.with(|t| t.borrow_mut().open.remove(&fid)) {
        Some(mut file) => {
            file.f.get_mut().flush().map_err(|e| io(&format!("cannot close {}", file.name), e))?;
            Ok(vec![Value::scalar(0.0)])
        }
        None => Err(bad_fid(fid as f64)),
    }
}

fn fid_arg(a: &[Value], name: &str) -> Result<i32> {
    fid_of(a.first().ok_or_else(|| Error::msg(format!("{name} needs a file identifier")))?)
}

/// Strip the line ending ("\n" or "\r\n").
fn chomp(mut s: String) -> String {
    if s.ends_with('\n') {
        s.pop();
        if s.ends_with('\r') {
            s.pop();
        }
    }
    s
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "fopen",
        "fid = fopen(name) / fopen(name, permission) — open a file: \"r\" read (default), \"w\" write (emptied first), \"a\" append, \"r+\", \"w+\", \"a+\" read and write.\n  fid is -1 when the file cannot be opened: [fid, msg] = fopen(…) gives the reason. fopen(\"all\") lists the open files; [name, permission] = fopen(fid).\n  Example: fid = fopen(\"out.txt\", \"w\"); fprintf(fid, \"%d\\n\", 1:3); fclose(fid);",
        fopen,
    );
    it.register("fclose", "fclose(fid) — close a file opened with fopen; fclose(\"all\") closes them all", fclose);
    it.register(
        "fgetl",
        "line = fgetl(fid) — the next line of a file, without its line ending; -1 at the end of the file.\n  Example: fid = fopen(\"data.txt\"); while true, s = fgetl(fid); if ~ischar(s), break; end; disp(s); end; fclose(fid);",
        |_, a, _| Ok(vec![match line(fid_arg(&a, "fgetl")?, None)? {
            Some(s) => Value::Char(chomp(s)),
            None => Value::scalar(-1.0),
        }]),
    );
    it.register(
        "fgets",
        "line = fgets(fid) — the next line of a file with its line ending; -1 at the end. fgets(fid, n) reads at most n characters",
        |_, a, _| {
            let limit = match a.get(1) {
                Some(v) => {
                    let n = v.as_scalar()?;
                    if n < 1.0 || n.fract() != 0.0 {
                        return Err(Error::msg("the number of characters must be a whole number ≥ 1"));
                    }
                    Some(n.min(1e9) as usize)
                }
                None => None,
            };
            Ok(vec![match line(fid_arg(&a, "fgets")?, limit)? {
                Some(s) => Value::Char(s),
                None => Value::scalar(-1.0),
            }])
        },
    );
    it.register("feof", "feof(fid) — true once a read has reached the end of the file", |_, a, _| {
        let fid = fid_arg(&a, "feof")?;
        with(fid, |file| {
            if !file.eof {
                // a file read to its last byte is at its end, as MATLAB reports
                file.eof = file.read && file.f.fill_buf().map(|b| b.is_empty()).unwrap_or(true);
            }
            Ok(vec![Value::boolean(file.eof)])
        })
    });
    it.register("frewind", "frewind(fid) — back to the start of the file", |_, a, _| {
        with(fid_arg(&a, "frewind")?, |file| {
            file.f.seek(SeekFrom::Start(0)).map_err(|e| io("cannot rewind", e))?;
            file.eof = false;
            Ok(vec![])
        })
    });
    it.register("ftell", "ftell(fid) — the position in the file, in bytes from the start", |_, a, _| {
        with(fid_arg(&a, "ftell")?, |file| Ok(vec![Value::scalar(file.f.stream_position().map_err(|e| io("ftell", e))? as f64)]))
    });
    it.register(
        "fseek",
        "fseek(fid, offset, origin) — move to offset bytes from origin: \"bof\" (or -1) the start, \"cof\" (0) here, \"eof\" (1) the end; gives 0, or -1 if it cannot",
        |_, a, _| {
            let fid = fid_arg(&a, "fseek")?;
            let off = a.get(1).ok_or_else(|| Error::msg("fseek needs an offset"))?.as_scalar()?;
            let origin = match a.get(2) {
                None => "bof".to_string(),
                Some(v) => match v.text() {
                    Some(t) => t.to_lowercase(),
                    None => match v.as_scalar()? {
                        -1.0 => "bof".into(),
                        0.0 => "cof".into(),
                        1.0 => "eof".into(),
                        x => return Err(Error::msg(format!("unknown origin {x}")).hint("use \"bof\", \"cof\" or \"eof\"")),
                    },
                },
            };
            if off.fract() != 0.0 || !off.is_finite() {
                return Err(Error::msg("the offset must be a whole number of bytes"));
            }
            let to = match origin.as_str() {
                "bof" if off >= 0.0 => SeekFrom::Start(off as u64),
                "bof" => return Ok(vec![Value::scalar(-1.0)]),
                "cof" => SeekFrom::Current(off as i64),
                "eof" => SeekFrom::End(off as i64),
                o => return Err(Error::msg(format!("unknown origin \"{o}\"")).hint("use \"bof\", \"cof\" or \"eof\"")),
            };
            with(fid, |file| {
                Ok(vec![Value::scalar(match file.f.seek(to) {
                    Ok(_) => {
                        file.eof = false;
                        0.0
                    }
                    Err(_) => -1.0,
                })])
            })
        },
    );
    it.register(
        "fullfile",
        "fullfile(folder, …, name) — join parts of a path with the file separator (/ or \\ on Windows), without doubling it.\n  Example: fullfile(\"data\", \"2024\", \"run.csv\") gives data/2024/run.csv",
        |_, a, _| {
            let parts: Vec<&str> = a.iter().enumerate().map(|(i, v)| v.text().ok_or_else(|| Error::msg(format!("argument {} must be text", i + 1)))).collect::<Result<_>>()?;
            let out = fullfile(&parts);
            Ok(vec![if a.iter().any(|v| matches!(v, Value::Str(_))) { Value::Str(out) } else { Value::Char(out) }])
        },
    );
    it.register(
        "fileparts",
        "[folder, name, ext] = fileparts(path) — split a path: fileparts(\"data/run.csv\") gives \"data\", \"run\" and \".csv\"",
        |_, a, _| {
            let v = a.first().ok_or_else(|| Error::msg("fileparts needs a path"))?;
            let p = v.text().ok_or_else(|| Error::msg("the path must be text"))?;
            let (d, n, e) = fileparts(p);
            let wrap = |s: String| if matches!(v, Value::Str(_)) { Value::Str(s) } else { Value::Char(s) };
            Ok(vec![wrap(d), wrap(n), wrap(e)])
        },
    );

    // fprintf(fid, …) and textscan(fid, …): the existing builtins take a file identifier first
    if let Some(print) = it.builtin_fn("fprintf") {
        it.register(
            "fprintf",
            "fprintf(fmt, args...) — formatted print, e.g. fprintf(\"x = %.3f\\n\", x); %tex prints a value as LaTeX.\n  fprintf(fid, fmt, args...) writes to a file opened with fopen (1: the output, 2: errors); n = fprintf(…) gives the number of bytes",
            move |it, a, nargout| {
                if is_fid(&a) && a[1].text().is_some() {
                    let fid = fid_of(&a[0])?;
                    let s = crate::builtins::sprintf(&a[1..])?;
                    let n = write_to(it, fid, &s)?;
                    return Ok(if nargout > 0 { vec![Value::scalar(n as f64)] } else { vec![] });
                }
                print(it, a, nargout)
            },
        );
    }
    if let Some(scan) = it.builtin_fn("textscan") {
        let help = it.builtin_help("textscan").unwrap_or_default();
        it.register("textscan", help, move |it, mut a, nargout| {
            if !is_fid(&a) {
                return scan(it, a, nargout);
            }
            let fid = fid_of(&a[0])?;
            let text = rest(fid)?;
            a[0] = Value::Char(text.clone());
            let out = scan(it, a, nargout.max(2))?;
            // move past what was read (pos counts characters)
            let chars = out.get(1).and_then(|v| v.as_scalar().ok()).unwrap_or(0.0) as usize;
            let bytes = text.char_indices().nth(chars).map_or(text.len(), |(b, _)| b);
            advance(fid, bytes)?;
            Ok(out)
        });
    }
}

/// Join path parts with the file separator, without doubling it; empty parts are left out.
pub fn fullfile(parts: &[&str]) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    let is_sep = |c: char| c == '/' || c == sep;
    let mut out = String::new();
    for p in parts.iter().filter(|p| !p.is_empty()) {
        if out.is_empty() {
            out.push_str(p);
        } else {
            if !out.ends_with(is_sep) {
                out.push(sep);
            }
            out.push_str(p.trim_start_matches(is_sep));
        }
    }
    if sep != '/' {
        out = out.replace('/', &sep.to_string());
    }
    out
}

/// Folder, name and extension of a path, as MATLAB's fileparts.
pub fn fileparts(p: &str) -> (String, String, String) {
    let is_sep = |c: char| c == '/' || c == std::path::MAIN_SEPARATOR;
    let (dir, file) = match p.rfind(is_sep) {
        // the root keeps its separator: fileparts("/x.m") gives "/"
        Some(0) => (p[..1].to_string(), &p[1..]),
        Some(i) => (p[..i].to_string(), &p[i + 1..]),
        None => (String::new(), p),
    };
    let (name, ext) = match file.rfind('.') {
        Some(i) => (file[..i].to_string(), file[i..].to_string()),
        None => (file.to_string(), String::new()),
    };
    (dir, name, ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let s = std::path::MAIN_SEPARATOR;
        assert_eq!(fullfile(&["a", "b", "c.m"]), format!("a{s}b{s}c.m"));
        assert_eq!(fullfile(&["a/", "/b", "", "c"]), format!("a{s}b{s}c"));
        assert_eq!(fileparts("/home/u/run.csv"), ("/home/u".into(), "run".into(), ".csv".into()));
        assert_eq!(fileparts("run.tar.gz"), ("".into(), "run.tar".into(), ".gz".into()));
        assert_eq!(fileparts("/x.m"), ("/".into(), "x".into(), ".m".into()));
        assert_eq!(fileparts(".bashrc"), ("".into(), "".into(), ".bashrc".into()));
        assert_eq!(fileparts("dir/"), ("dir".into(), "".into(), "".into()));
    }
}
