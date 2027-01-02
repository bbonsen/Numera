//! Files by identifier, as in MATLAB: `fopen`, `fclose`, `fgetl`, `fgets`, `feof`,
//! `frewind`, `ftell`, `fseek`, `fprintf(fid, …)`, `textscan(fid, …)`, `fscanf`, and binary
//! `fread`/`fwrite` (whose byte encoding `typecast` shares); and the path
//! helpers `fullfile` and `fileparts`.
//!
//! Open files live in a table per thread (the interpreter's thread), numbered from 3: 1 is
//! the output and 2 the error output, which both print to the console. Each file is a
//! buffered reader over the open file; a write first drops what the reader buffered, so
//! reading and writing a file opened with "r+" or "w+" see one position, as in C.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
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
    it.register("fread", FREAD_HELP, fread);
    it.register("fwrite", FWRITE_HELP, fwrite);
    it.register("fscanf", FSCANF_HELP, fscanf);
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

// ---------------------------------------------------------------- binary files: fread, fwrite

const FREAD_HELP: &str = "A = fread(fid) — the rest of a file as bytes (uint8 values, returned as doubles in a column)\n  fread(fid, size, precision, skip, machinefmt): size is n, Inf or [m n] (n may be Inf); precision is \"uint8\" (default),\n  \"int8\", \"int16\", \"uint16\", \"int32\", \"uint32\", \"int64\", \"uint64\", \"single\"/\"float32\", \"double\"/\"float64\" or \"char\";\n  \"int16=>int16\" or \"*int16\" keeps the class instead of giving doubles. skip: bytes to skip after each value.\n  machinefmt: \"n\" native (default), \"l\"/\"ieee-le\" little-endian, \"b\"/\"ieee-be\" big-endian. [A, count] = fread(…) gives how many were read";
const FWRITE_HELP: &str = "fwrite(fid, A) — write the values of A as bytes (uint8, column by column); fwrite(fid, A, precision, skip, machinefmt)\n  with the precisions and byte orders of fread. Values are rounded and saturated to an integer precision. count = fwrite(…) gives how many were written";
const FSCANF_HELP: &str = "A = fscanf(fid, fmt) — read the rest of a file with a format, as sscanf does; fscanf(fid, fmt, size) reads at most that many\n  values (n, Inf or [m n]); [A, count] = fscanf(…). The file position moves past what was read";

/// How numbers are stored in bytes: a numeric class (None: double) or characters.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Precision {
    Num(Option<crate::numtype::NumClass>),
    /// One byte per character (MATLAB's "char", "uchar", "schar").
    Char,
}

impl Precision {
    pub(crate) fn parse(s: &str) -> Result<Precision> {
        use crate::numtype::NumClass::*;
        Ok(match s.trim() {
            "uint8" | "uchar" | "unsigned char" => Precision::Num(Some(UInt8)),
            "int8" | "schar" | "signed char" | "integer*1" => Precision::Num(Some(Int8)),
            "int16" | "short" | "integer*2" => Precision::Num(Some(Int16)),
            "uint16" | "ushort" => Precision::Num(Some(UInt16)),
            "int32" | "int" | "long" | "integer*4" => Precision::Num(Some(Int32)),
            "uint32" | "uint" | "ulong" => Precision::Num(Some(UInt32)),
            "int64" | "integer*8" => Precision::Num(Some(Int64)),
            "uint64" => Precision::Num(Some(UInt64)),
            "single" | "float32" | "float" | "real*4" => Precision::Num(Some(Single)),
            "double" | "float64" | "real*8" => Precision::Num(None),
            "char" | "char*1" => Precision::Char,
            other => {
                return Err(Error::msg(format!("unknown precision \"{other}\"")).hint("use \"uint8\", \"int16\", \"int32\", \"single\", \"double\", \"char\" and the like"))
            }
        })
    }
    pub(crate) fn bytes(self) -> usize {
        match self {
            Precision::Char => 1,
            Precision::Num(None) => 8,
            Precision::Num(Some(c)) => c.bits() as usize / 8,
        }
    }
}

/// `value` stored as `p` (rounded and saturated for integers), in the byte order `big`.
pub(crate) fn encode(p: Precision, exact: Option<i128>, value: f64, big: bool, out: &mut Vec<u8>) {
    use crate::numtype::NumClass::*;
    macro_rules! put {
        ($x:expr) => {{
            let x = $x;
            out.extend_from_slice(&if big { x.to_be_bytes() } else { x.to_le_bytes() })
        }};
    }
    let int = |c: crate::numtype::NumClass| exact.unwrap_or_else(|| c.convert_exact(value)).clamp(c.int_range().0, c.int_range().1);
    match p {
        Precision::Char => out.push(value.clamp(0.0, 255.0) as u8),
        Precision::Num(None) => put!(value),
        Precision::Num(Some(Single)) => put!(value as f32),
        Precision::Num(Some(c @ Int8)) => put!(int(c) as i8),
        Precision::Num(Some(c @ UInt8)) => put!(int(c) as u8),
        Precision::Num(Some(c @ Int16)) => put!(int(c) as i16),
        Precision::Num(Some(c @ UInt16)) => put!(int(c) as u16),
        Precision::Num(Some(c @ Int32)) => put!(int(c) as i32),
        Precision::Num(Some(c @ UInt32)) => put!(int(c) as u32),
        Precision::Num(Some(c @ Int64)) => put!(int(c) as i64),
        Precision::Num(Some(c @ UInt64)) => put!(int(c) as u64),
    }
}

/// The number stored in `b` (exactly `p.bytes()` long) as `p`: its value as a double, and
/// the exact value of a 64-bit integer.
pub(crate) fn decode(p: Precision, b: &[u8], big: bool) -> (f64, Option<i128>) {
    use crate::numtype::NumClass::*;
    macro_rules! get {
        ($t:ty) => {{
            let a: [u8; std::mem::size_of::<$t>()] = b.try_into().unwrap_or_default();
            if big { <$t>::from_be_bytes(a) } else { <$t>::from_le_bytes(a) }
        }};
    }
    match p {
        Precision::Char | Precision::Num(Some(UInt8)) => (b[0] as f64, None),
        Precision::Num(None) => (get!(f64), None),
        Precision::Num(Some(Single)) => (get!(f32) as f64, None),
        Precision::Num(Some(Int8)) => (get!(i8) as f64, None),
        Precision::Num(Some(Int16)) => (get!(i16) as f64, None),
        Precision::Num(Some(UInt16)) => (get!(u16) as f64, None),
        Precision::Num(Some(Int32)) => (get!(i32) as f64, None),
        Precision::Num(Some(UInt32)) => (get!(u32) as f64, None),
        Precision::Num(Some(Int64)) => {
            let v = get!(i64);
            (v as f64, Some(v as i128))
        }
        Precision::Num(Some(UInt64)) => {
            let v = get!(u64);
            (v as f64, Some(v as i128))
        }
    }
}

/// True for big-endian, from a machine format ("n", "l", "b", "ieee-le", "ieee-be", …).
fn big_endian(v: Option<&Value>) -> Result<bool> {
    let Some(v) = v else { return Ok(cfg!(target_endian = "big")) };
    let t = v.text().ok_or_else(|| Error::msg("the machine format must be text"))?.to_ascii_lowercase();
    match t.as_str() {
        "n" | "native" => Ok(cfg!(target_endian = "big")),
        "l" | "ieee-le" | "ieee-le.l64" | "a" => Ok(false),
        "b" | "ieee-be" | "ieee-be.l64" | "s" => Ok(true),
        other => Err(Error::msg(format!("unknown machine format \"{other}\"")).hint("use \"n\" (native), \"l\" (little-endian) or \"b\" (big-endian)")),
    }
}

/// A precision argument of fread: what is read and the class it is returned as (None:
/// double). "int16=>int16", "*int16" keep the class; "int16=>char" gives characters.
fn read_precision(s: &str) -> Result<(Precision, Option<Precision>)> {
    if let Some(p) = s.strip_prefix('*') {
        let p = Precision::parse(p)?;
        return Ok((p, Some(p)));
    }
    match s.split_once("=>") {
        Some((from, to)) => Ok((Precision::parse(from)?, Some(Precision::parse(to)?))),
        None => Ok((Precision::parse(s)?, None)),
    }
}

/// The values `vals` (with exact 64-bit values) in `out` form, shaped `rows`×`cols`.
fn as_output(out: Option<Precision>, rows: usize, cols: usize, vals: Vec<f64>, exact: Vec<Option<i128>>) -> Value {
    let m = Matrix::new(rows, cols, vals);
    match out {
        None | Some(Precision::Num(None)) => Value::Num(m),
        Some(Precision::Char) => crate::value::char_value(&m),
        Some(Precision::Num(Some(c))) => {
            if c.is_wide() && exact.iter().any(Option::is_some) {
                let ex: Vec<i128> = exact.iter().zip(&m.data[..]).map(|(e, &x)| e.unwrap_or(x as i128)).collect();
                Value::Typed(std::rc::Rc::new(crate::numtype::TypedArray::from_exact(c, &[rows, cols], ex)))
            } else {
                crate::numtype::typed(c, &m)
            }
        }
    }
}

fn fread(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let fid = fid_arg(&a, "fread")?;
    let size: Vec<f64> = match a.get(1) {
        Some(v) => v.to_matrix()?.data.to_vec(),
        None => vec![f64::INFINITY],
    };
    let (p, out) = match a.get(2) {
        Some(v) => read_precision(v.text().ok_or_else(|| Error::msg("fread: the precision must be text"))?)?,
        None => (Precision::Num(Some(crate::numtype::NumClass::UInt8)), None),
    };
    let skip = match a.get(3) {
        Some(v) => v.as_scalar()?.max(0.0) as i64,
        None => 0,
    };
    let big = big_endian(a.get(4))?;
    let want = size.iter().product::<f64>();
    if size.iter().any(|&x| x < 0.0 || x.is_nan()) || size.is_empty() || size.len() > 2 {
        return Err(Error::msg("fread: the size is n, Inf or [m n]"));
    }
    let width = p.bytes();
    let (vals, exact) = with(fid, |file| {
        if !file.read {
            return Err(Error::msg(format!("{} was opened for writing only (\"{}\")", file.name, file.mode)));
        }
        let mut vals = Vec::new();
        let mut exact = Vec::new();
        let mut buf = vec![0u8; width];
        while (vals.len() as f64) < want {
            // a value cut off by the end of the file is not read
            let mut got = 0;
            while got < width {
                match file.f.read(&mut buf[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) => return Err(io(&format!("cannot read {}", file.name), e)),
                }
            }
            if got < width {
                file.eof = true;
                break;
            }
            let (x, e) = decode(p, &buf, big);
            vals.push(x);
            exact.push(e);
            if skip > 0 {
                file.f.seek_relative(skip).map_err(|e| io("cannot read", e))?;
            }
        }
        Ok((vals, exact))
    })?;
    let n = vals.len();
    let (rows, cols) = match size.as_slice() {
        [m, _] if m.is_finite() && *m >= 1.0 => {
            let m = *m as usize;
            (m, n.div_ceil(m))
        }
        _ => (n, 1),
    };
    let mut vals = vals;
    let mut exact = exact;
    vals.resize(rows * cols, 0.0);
    exact.resize(rows * cols, None);
    // "char" as the input gives characters unless another output class is named
    let out = out.or(if p == Precision::Char { Some(Precision::Char) } else { None });
    Ok(vec![as_output(out, rows, cols, vals, exact), Value::scalar(n as f64)])
}

fn fwrite(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let fid = fid_arg(&a, "fwrite")?;
    let data = a.get(1).ok_or_else(|| Error::msg("fwrite needs the values to write"))?;
    let p = match a.get(2) {
        Some(v) => read_precision(v.text().ok_or_else(|| Error::msg("fwrite: the precision must be text"))?)?.0,
        None => Precision::Num(Some(crate::numtype::NumClass::UInt8)),
    };
    let skip = match a.get(3) {
        Some(v) => v.as_scalar()?.max(0.0) as usize,
        None => 0,
    };
    let big = big_endian(a.get(4))?;
    let (m, typed) = match data {
        Value::Typed(t) => (t.m.clone(), Some(t.clone())),
        Value::Str(s) => (Matrix::row_vec(s.chars().map(|c| c as u32 as f64).collect()), None),
        v => (v.to_matrix()?, None),
    };
    let mut bytes = Vec::with_capacity(m.data.len() * (p.bytes() + skip));
    for (k, &x) in m.data.iter().enumerate() {
        // skip bytes go before each value, as MATLAB writes them
        bytes.extend(std::iter::repeat_n(0u8, skip));
        let exact = typed.as_ref().filter(|t| t.exact.is_some()).map(|t| t.exact_at(k));
        encode(p, exact, x, big, &mut bytes);
    }
    with(fid, |file| {
        if !file.write {
            return Err(Error::msg(format!("{} was opened for reading only (\"{}\")", file.name, file.mode)).hint("open it with \"w\", \"a\" or \"r+\" to write"));
        }
        let pos = file.f.stream_position().map_err(|e| io("cannot write", e))?;
        file.f.seek(SeekFrom::Start(pos)).map_err(|e| io("cannot write", e))?;
        file.f.get_mut().write_all(&bytes).map_err(|e| io(&format!("cannot write to {}", file.name), e))
    })?;
    Ok(if nargout > 0 { vec![Value::scalar(m.data.len() as f64)] } else { vec![] })
}

fn fscanf(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let fid = fid_arg(&a, "fscanf")?;
    let fmt = a.get(1).ok_or_else(|| Error::msg("fscanf needs a format"))?.clone();
    let text = rest(fid)?;
    let mut args = vec![Value::Char(text.clone()), fmt];
    args.extend(a.get(2).cloned());
    let mut out = it.call_named("sscanf", args, 4)?;
    // move past what was read (nextindex counts characters from 1)
    let next = out.get(3).and_then(|v| v.as_scalar().ok()).unwrap_or(1.0) as usize;
    let bytes = text.char_indices().nth(next.saturating_sub(1)).map_or(text.len(), |(b, _)| b);
    advance(fid, bytes)?;
    out.truncate(3);
    Ok(out)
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
