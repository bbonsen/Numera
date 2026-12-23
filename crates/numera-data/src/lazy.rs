//! Reading large files a piece at a time: `parquetinfo`, `parquetread` with a column
//! selection and a row filter, and `scantable`, which hands a function one chunk of rows
//! after another and stacks what it returns.
//!
//! Only one chunk is in memory at a time (by default 100 000 rows), plus what is kept:
//! the rows a filter lets through, or a function's results, such as per-chunk sums.
//! Parquet files are read column by column, so a selection reads only those columns from
//! disk. CSV files are read line by line; a quoted field may span lines.

use crate::{from_batches, io_err};
use numera_core::data::{Column, Table};
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::value::{Function, Value};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::arrow::ProjectionMask;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Rows per chunk unless `"ReadSize"` says otherwise.
pub const READ_SIZE: usize = 100_000;

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.clone()),
        _ => None,
    }
}

/// Column names from a string, a string array or a cell of strings.
fn names_of(v: &Value) -> Result<Vec<String>> {
    let bad = || Error::msg("give the column names as a string array, e.g. [\"price\" \"region\"], or a cell {'price', 'region'}");
    match v {
        Value::Str(s) | Value::Char(s) => Ok(vec![s.clone()]),
        Value::Strs(a) => Ok(a.data.clone()),
        Value::Cell(c) => c.data.iter().map(|v| text(v).ok_or_else(bad)).collect(),
        _ => Err(bad()),
    }
}

/// A file read in chunks.
enum Source {
    /// The reader and the file's schema metadata (row names, descriptions, …), which the
    /// batches do not carry.
    Parquet(parquet::arrow::arrow_reader::ParquetRecordBatchReader, std::collections::HashMap<String, String>),
    /// `keep`: when only some columns are selected, the fields to keep (by position) and
    /// the header written for them; the other fields of each line are never parsed.
    Csv { lines: std::io::Lines<BufReader<File>>, header: String, delim: char, done: bool, keep: Option<(Vec<usize>, usize)> },
}

/// Chunks of a CSV or Parquet file, with only the `select`ed columns (all when None).
pub struct Chunks {
    src: Source,
    size: usize,
    select: Option<Vec<String>>,
    path: PathBuf,
}

pub(crate) fn is_parquet(path: &Path) -> bool {
    path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "parquet" | "pq"))
}

impl Chunks {
    /// `read_cols`: the columns to read from disk (Parquet); `select`: the columns of
    /// each chunk handed on.
    pub fn open(path: &Path, size: usize, read_cols: Option<&[String]>, select: Option<Vec<String>>) -> Result<Chunks> {
        Self::open_groups(path, size, read_cols, select, None)
    }

    /// As [`Chunks::open`], reading only these Parquet row groups (all when None).
    pub fn open_groups(path: &Path, size: usize, read_cols: Option<&[String]>, select: Option<Vec<String>>, row_groups: Option<Vec<usize>>) -> Result<Chunks> {
        let file = File::open(path).map_err(|e| {
            Error::msg(format!("cannot open \"{}\": {e}", path.display()))
                .hint(format!("paths are relative to the working directory ({})", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()))
        })?;
        let src = if is_parquet(path) {
            let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| io_err("not a readable Parquet file", e))?;
            let b = match read_cols {
                Some(cols) => {
                    let fields: Vec<String> = b.schema().fields().iter().map(|f| f.name().clone()).collect();
                    let idx = cols.iter().map(|c| fields.iter().position(|f| f == c).ok_or_else(|| missing(c, &fields))).collect::<Result<Vec<_>>>()?;
                    let mask = ProjectionMask::roots(b.parquet_schema(), idx);
                    b.with_projection(mask)
                }
                None => b,
            };
            let b = match row_groups {
                Some(g) => b.with_row_groups(g),
                None => b,
            };
            let meta = b.schema().metadata().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            Source::Parquet(b.with_batch_size(size).build().map_err(|e| io_err("cannot read the Parquet file", e))?, meta)
        } else {
            let mut lines = BufReader::new(file).lines();
            let header = match lines.next() {
                Some(l) => l.map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?,
                None => return Err(Error::msg(format!("\"{}\" is empty", path.display()))),
            };
            let header = header.strip_prefix('\u{feff}').unwrap_or(&header).to_string();
            let delim = numera_core::data::csv::detect_delimiter(&header);
            // with a selection, cut each line down to the selected fields before parsing
            let mut header = header;
            let mut keep = None;
            if let Some(sel) = &select {
                let names = numera_core::data::csv::parse(&format!("{header}\n"), Some(delim))?.names;
                let idx = sel.iter().map(|c| names.iter().position(|n| n == c).ok_or_else(|| missing(c, &names))).collect::<Result<Vec<_>>>()?;
                let mut fields = idx.clone();
                fields.sort_unstable();
                fields.dedup();
                header = fields.iter().map(|&k| names[k].as_str()).collect::<Vec<_>>().join(&delim.to_string());
                keep = Some((fields, names.len()));
            }
            Source::Csv { lines, header, delim, done: false, keep }
        };
        Ok(Chunks { src, size, select, path: path.to_path_buf() })
    }

    /// The next chunk, or None at the end of the file.
    pub fn next_chunk(&mut self) -> Result<Option<Table>> {
        let t = match &mut self.src {
            Source::Parquet(r, meta) => match r.next() {
                None => return Ok(None),
                Some(b) => {
                    let b = b.map_err(|e| io_err("cannot read the Parquet file", e))?;
                    let schema = b.schema().as_ref().clone().with_metadata(meta.clone());
                    from_batches(&schema, &[b])?
                }
            },
            Source::Csv { lines, header, delim, done, keep } => {
                if *done {
                    return Ok(None);
                }
                let mut block = String::with_capacity(self.size * 64);
                block.push_str(header);
                block.push('\n');
                let (mut rows, mut open_quote) = (0, false);
                let mut record = String::new();
                while rows < self.size || open_quote {
                    match lines.next() {
                        None => {
                            *done = true;
                            break;
                        }
                        Some(l) => {
                            let l = l.map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", self.path.display())))?;
                            if l.trim().is_empty() && !open_quote {
                                continue;
                            }
                            // a record ends where its quotes are balanced
                            if l.matches('"').count() % 2 == 1 {
                                open_quote = !open_quote;
                            }
                            match keep {
                                None => {
                                    block.push_str(&l);
                                    block.push('\n');
                                }
                                Some((fields, n)) => {
                                    if !record.is_empty() {
                                        record.push('\n');
                                    }
                                    record.push_str(&l);
                                    if !open_quote {
                                        cut_fields(&record, *delim, fields, *n, &mut block)?;
                                        block.push('\n');
                                        record.clear();
                                    }
                                }
                            }
                            if !open_quote {
                                rows += 1;
                            }
                        }
                    }
                }
                if !record.is_empty() {
                    // a quote left open at the end of the file: let the parser report it
                    block.push_str(&record);
                    block.push('\n');
                }
                if rows == 0 {
                    return Ok(None);
                }
                numera_core::data::csv::parse(&block, Some(*delim))?
            }
        };
        match &self.select {
            None => Ok(Some(t)),
            Some(names) => {
                let idx = names.iter().map(|n| t.col_index(n)).collect::<Result<Vec<_>>>()?;
                Ok(Some(t.select_cols(&idx)))
            }
        }
    }
}

/// Append the fields at positions `keep` (sorted) of a CSV record to `out`, as they are,
/// quotes and all. The record must have `n` fields.
fn cut_fields(record: &str, delim: char, keep: &[usize], n: usize, out: &mut String) -> Result<()> {
    let (b, d) = (record.as_bytes(), delim as u8);
    let (mut field, mut start, mut quoted, mut next) = (0, 0, false, 0);
    let mut first = true;
    for k in 0..=b.len() {
        let end = k == b.len();
        if !end && b[k] == b'"' {
            quoted = !quoted;
        }
        if end || (b[k] == d && !quoted) {
            if keep.get(next) == Some(&field) {
                if !first {
                    out.push(delim);
                }
                first = false;
                out.push_str(&record[start..k]);
                next += 1;
            }
            field += 1;
            start = k + 1;
        }
    }
    if field != n {
        return Err(Error::msg(format!("a row has {field} fields but the header has {n} columns"))
            .hint(format!("check for a stray delimiter or missing quotes; the delimiter used was {delim:?}")));
    }
    Ok(())
}

fn missing(name: &str, fields: &[String]) -> Error {
    Error::msg(format!("the file has no column `{name}`")).hint(format!("the columns are: {}", fields.join(", ")))
}

/// Append the rows of `b` to `a` (same columns). A column read as numbers in one chunk
/// and as text in another (a CSV column that only later holds text) becomes text; a
/// chunk's column that is all missing takes the other's kind.
pub fn append(a: &mut Table, b: Table) -> Result<()> {
    if a.names != b.names {
        return Err(Error::msg("the chunks have different columns").hint(format!("{} and {}", a.names.join(", "), b.names.join(", "))));
    }
    let all_nan = |c: &Column| matches!(c, Column::Num(v) if v.iter().all(|x| x.is_nan()));
    let as_text = |c: Column| -> Column {
        match c {
            Column::Num(v) => Column::Str(v.iter().map(|x| if x.is_nan() { String::new() } else { format!("{x}") }).collect()),
            c => c,
        }
    };
    for (k, col) in b.cols.into_iter().enumerate() {
        let name = a.names[k].clone();
        let mine = std::mem::replace(&mut a.cols[k], Column::Num(vec![]));
        a.cols[k] = match (mine, col) {
            (Column::Num(mut x), Column::Num(y)) => {
                x.extend(y);
                Column::Num(x)
            }
            (Column::Str(mut x), Column::Str(y)) => {
                x.extend(y);
                Column::Str(x)
            }
            (Column::Time(k1, mut x), Column::Time(k2, y)) if k1 == k2 => {
                x.extend(y);
                Column::Time(k1, x)
            }
            (Column::Complex(mut r, mut i), Column::Complex(r2, i2)) => {
                r.extend(r2);
                i.extend(i2);
                Column::Complex(r, i)
            }
            (x, y) if all_nan(&x) => match y {
                Column::Time(kind, v) => Column::Time(kind, std::iter::repeat_n(f64::NAN, x.len()).chain(v).collect()),
                Column::Str(v) => Column::Str(std::iter::repeat_n(String::new(), x.len()).chain(v).collect()),
                Column::Complex(r, i) => Column::Complex(std::iter::repeat_n(f64::NAN, x.len()).chain(r).collect(), std::iter::repeat_n(0.0, x.len()).chain(i).collect()),
                Column::Num(_) => unreachable!("handled above"),
            },
            (x, y) if all_nan(&y) => match x {
                Column::Time(kind, mut v) => {
                    v.extend(std::iter::repeat_n(f64::NAN, y.len()));
                    Column::Time(kind, v)
                }
                Column::Str(mut v) => {
                    v.extend(std::iter::repeat_n(String::new(), y.len()));
                    Column::Str(v)
                }
                Column::Complex(mut r, mut i) => {
                    r.extend(std::iter::repeat_n(f64::NAN, y.len()));
                    i.extend(std::iter::repeat_n(0.0, y.len()));
                    Column::Complex(r, i)
                }
                Column::Num(_) => unreachable!("handled above"),
            },
            (x @ (Column::Num(_) | Column::Str(_)), y @ (Column::Num(_) | Column::Str(_))) => {
                let (Column::Str(mut x), Column::Str(y)) = (as_text(x), as_text(y)) else { unreachable!("both text") };
                x.extend(y);
                Column::Str(x)
            }
            _ => return Err(Error::msg(format!("column `{name}` holds different kinds of values in different parts of the file"))),
        };
    }
    Ok(())
}

/// The rows of `t` where `mask` (one logical per row) is true.
fn keep(t: &Table, mask: &Value) -> Result<Table> {
    let m = mask.to_matrix().map_err(|_| Error::msg("the RowFilter must return true or false for each row"))?;
    if m.numel() != t.nrows() {
        return Err(Error::msg(format!("the RowFilter returned {} values for {} rows", m.numel(), t.nrows())).hint("e.g. @(T) T.price > 100 & T.year == 2024"));
    }
    let idx: Vec<usize> = m.data.iter().enumerate().filter(|(_, v)| **v != 0.0 && !v.is_nan()).map(|(k, _)| k).collect();
    Ok(t.take_rows(&idx))
}

fn func(v: &Value, what: &str) -> Result<Rc<Function>> {
    match v {
        Value::Func(f) => Ok(f.clone()),
        _ => Err(Error::msg(format!("the {what} must be a function, e.g. @(T) T.price > 100"))),
    }
}

/// Options of `parquetread` and `scantable`.
struct Opts {
    select: Option<Vec<String>>,
    filter: Option<Rc<Function>>,
    size: usize,
}

fn options(a: &[Value], allowed: &[&str]) -> Result<Opts> {
    let mut o = Opts { select: None, filter: None, size: READ_SIZE };
    for kv in a.chunks(2) {
        let key = text(&kv[0]).map(|s| s.to_lowercase()).unwrap_or_default();
        let val = kv.get(1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        if !allowed.contains(&key.as_str()) {
            return Err(Error::msg(format!("unknown option \"{key}\"")).hint(format!("the options are {}", allowed.join(", "))));
        }
        match key.as_str() {
            "selectedvariablenames" => o.select = Some(names_of(val)?),
            "rowfilter" => o.filter = Some(func(val, "RowFilter")?),
            _ => {
                let n = val.as_scalar()?;
                if !(n >= 1.0 && n.is_finite()) {
                    return Err(Error::msg("ReadSize is a number of rows, at least 1"));
                }
                o.size = n as usize;
            }
        }
    }
    Ok(o)
}

/// What `"OutputType"` asks for, and the row times `"RowTimes"` names.
#[derive(Clone)]
enum Output {
    Table,
    Timetable(Option<String>),
    Auto,
}

/// `"OutputType"` and `"RowTimes"` taken out of the options; the other options.
fn output_type(a: &[Value]) -> Result<(Output, Vec<Value>)> {
    let mut rest = Vec::new();
    let (mut kind, mut row_times) = (None, None);
    for kv in a.chunks(2) {
        let key = text(&kv[0]).map(|s| s.to_lowercase()).unwrap_or_default();
        match (key.as_str(), kv.get(1)) {
            ("outputtype", Some(v)) => kind = Some(text(v).map(|s| s.to_lowercase()).ok_or_else(|| Error::msg("OutputType is \"table\", \"timetable\" or \"auto\""))?),
            ("rowtimes", Some(v)) => row_times = Some(text(v).ok_or_else(|| Error::msg("RowTimes names the column of row times"))?.to_string()),
            _ => rest.extend(kv.iter().cloned()),
        }
    }
    let out = match kind.as_deref() {
        None if row_times.is_some() => Output::Timetable(row_times),
        None | Some("table") => Output::Table,
        Some("timetable") => Output::Timetable(row_times),
        Some("auto") => Output::Auto,
        Some(k) => return Err(Error::msg(format!("unknown OutputType \"{k}\"")).hint("use table, timetable or auto")),
    };
    Ok((out, rest))
}

/// A table read from `path` as `out` asks: a table, or a timetable whose row times are the
/// named column, the one the file was written with, or the first time column.
fn as_output(t: Table, path: &Path, out: Output) -> Result<Table> {
    let stored = || crate::stored_row_times(path).filter(|n| t.names.contains(n));
    let name = match out {
        Output::Table => return Ok(t),
        Output::Auto => match stored() {
            Some(n) => Some(n),
            None => return Ok(t),
        },
        Output::Timetable(n) => n.or_else(stored),
    };
    let c = match name {
        Some(n) => t.col_index(&n)?,
        None => t.cols.iter().position(|c| matches!(c, numera_core::data::Column::Time(..))).ok_or_else(|| Error::msg("the file has no datetime or duration column for the row times"))?,
    };
    numera_core::data::rowtimes::with_row_times(t, c, "OutputType \"timetable\"")
}

/// Stack the results of `scantable`'s function: tables by rows, numbers by rows.
fn stack(parts: Vec<Value>) -> Result<Value> {
    if parts.iter().all(|v| matches!(v, Value::Table(_))) {
        let mut it = parts.into_iter();
        let Some(Value::Table(first)) = it.next() else { return Ok(Value::Num(Matrix::empty())) };
        let mut t = Rc::unwrap_or_clone(first);
        for v in it {
            if let Value::Table(b) = v {
                append(&mut t, Rc::unwrap_or_clone(b))?;
            }
        }
        return Ok(Value::Table(Rc::new(t)));
    }
    let ms = parts.iter().map(|v| v.to_matrix()).collect::<Result<Vec<_>>>().map_err(|_| Error::msg("scantable stacks tables or numbers; the function returned something else"))?;
    let ms: Vec<Matrix> = ms.into_iter().filter(|m| !m.is_empty()).collect();
    if let Some(m) = ms.iter().find(|m| m.cols != ms[0].cols) {
        return Err(Error::msg(format!("the function returned rows of {} and of {} values", ms[0].cols, m.cols)).hint("return the same number of columns for every chunk"));
    }
    Ok(Value::Num(numera_core::interp::vcat(&ms)?))
}

/// `parquetread`: the selected columns of the rows the filter keeps.
fn read_filtered(it: &mut Interpreter, path: &Path, o: Opts) -> Result<Table> {
    // with a filter every column is read (it may use any), one chunk at a time
    let read_cols = if o.filter.is_none() { o.select.clone() } else { None };
    let mut chunks = Chunks::open(path, o.size, read_cols.as_deref(), None)?;
    let mut out: Option<Table> = None;
    while let Some(t) = chunks.next_chunk()? {
        let t = match &o.filter {
            Some(f) => {
                let mask = it.call_function(f, vec![Value::Table(Rc::new(t.clone()))], 1)?.into_iter().next().ok_or_else(|| Error::msg("the RowFilter returned nothing"))?;
                keep(&t, &mask)?
            }
            None => t,
        };
        let t = match &o.select {
            Some(names) => {
                let idx = names.iter().map(|n| t.col_index(n)).collect::<Result<Vec<_>>>()?;
                t.select_cols(&idx)
            }
            None => t,
        };
        match &mut out {
            None => out = Some(t),
            Some(a) => append(a, t)?,
        }
    }
    match out {
        Some(t) => Ok(t),
        // an empty file: the columns without rows
        None => Ok(Table::default()),
    }
}

fn info(path: &Path) -> Result<Value> {
    use numera_core::containers::{struct_val, StructArray};
    let file = File::open(path).map_err(|e| Error::msg(format!("cannot open \"{}\": {e}", path.display())))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let b = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| io_err("not a readable Parquet file", e))?;
    let meta = b.metadata();
    let heights: Vec<f64> = meta.row_groups().iter().map(|g| g.num_rows() as f64).collect();
    let strs = |v: Vec<String>| Value::Strs(Rc::new(numera_core::strings::StrArray { rows: 1, cols: v.len(), data: v }));
    let fields = b.schema().fields().clone();
    let kind = |t: &arrow::datatypes::DataType| -> String {
        use arrow::datatypes::DataType as D;
        match t {
            D::Float64 => "double",
            D::Float32 => "single",
            D::Int8 => "int8",
            D::Int16 => "int16",
            D::Int32 => "int32",
            D::Int64 => "int64",
            D::UInt8 => "uint8",
            D::UInt16 => "uint16",
            D::UInt32 => "uint32",
            D::UInt64 => "uint64",
            D::Boolean => "logical",
            D::Utf8 | D::LargeUtf8 | D::Utf8View => "string",
            D::Timestamp(..) | D::Date32 | D::Date64 => "datetime",
            D::Duration(_) | D::Time32(_) | D::Time64(_) => "duration",
            D::Dictionary(..) => "categorical",
            other => return format!("{other}"),
        }
        .to_string()
    };
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string();
    let full = full.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(full);
    let num = |v: f64| Value::Num(Matrix::scalar(v));
    let rows: f64 = heights.iter().sum();
    let fields = vec![
        ("Filename".to_string(), Value::Str(full)),
        ("FileSize".to_string(), num(size as f64)),
        ("NumRows".to_string(), num(rows)),
        ("NumRowGroups".to_string(), num(heights.len() as f64)),
        ("RowGroupHeights".to_string(), Value::Num(Matrix::row_vec(heights))),
        ("VariableNames".to_string(), strs(fields.iter().map(|f| f.name().clone()).collect())),
        ("VariableTypes".to_string(), strs(fields.iter().map(|f| kind(f.data_type())).collect())),
    ];
    Ok(struct_val(StructArray::scalar(fields)))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "parquetinfo",
        "parquetinfo(\"file.parquet\") — what a Parquet file holds, without reading its data: NumRows, NumRowGroups,\n  RowGroupHeights, VariableNames and VariableTypes",
        |_, a, _| {
            let file = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: parquetinfo(\"sales.parquet\")"))?;
            Ok(vec![info(Path::new(&file))?])
        },
    );
    it.register(
        "parquetread",
        "T = parquetread(\"file.parquet\") — read a Parquet file as a table. Options: \"SelectedVariableNames\", [\"a\" \"b\"]\n  (only these columns are read from disk) and \"RowFilter\", @(T) T.price > 100 (keep the rows where it is true; the file is\n  read a chunk at a time, so only the kept rows need to fit in memory); \"ReadSize\", rows per chunk (100000);\n  \"OutputType\", \"timetable\" (row times: the column a timetable was written with, the first time column, or \"RowTimes\", \"t\"),\n  or \"auto\" (a timetable only if one was written)",
        |it, a, _| {
            let file = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: parquetread(\"sales.parquet\")"))?;
            let path = Path::new(&file);
            if !is_parquet(path) {
                return Err(Error::msg("parquetread reads .parquet files").hint("for CSV use readtable, or scantable for files too large for memory"));
            }
            let (out, rest) = output_type(&a[1..])?;
            let o = options(&rest, &["selectedvariablenames", "rowfilter", "readsize"])?;
            let t = read_filtered(it, path, o)?;
            Ok(vec![Value::Table(Rc::new(as_output(t, path, out)?))])
        },
    );
    it.register(
        "featherread",
        "T = featherread(\"file.feather\") — read a Feather (Arrow IPC) file as a table; \"OutputType\" and \"RowTimes\" as in parquetread",
        |_, a, _| {
            let file = a.first().and_then(text).ok_or_else(|| Error::msg("give the file name: featherread(\"data.feather\")"))?;
            let path = Path::new(&file);
            let (out, rest) = output_type(&a[1..])?;
            if let Some(k) = rest.first() {
                return Err(Error::msg(format!("featherread has no option {}", text(k).map_or_else(|| k.type_name().to_string(), |t| format!("\"{t}\"")))).hint("the options are OutputType and RowTimes"));
            }
            Ok(vec![Value::Table(Rc::new(as_output(crate::read_ipc(path)?, path, out)?))])
        },
    );
    for (name, exts, write) in [
        ("parquetwrite", "parquet", crate::write_parquet as fn(&Table, &Path) -> Result<()>),
        ("featherwrite", "feather", crate::write_ipc),
    ] {
        it.register(
            name,
            if name == "parquetwrite" {
                "parquetwrite(\"file.parquet\", T) — write a table or timetable to a Parquet file (as writetable does): units, descriptions and\n  a timetable's row times (its first column) go in the file's metadata"
            } else {
                "featherwrite(\"file.feather\", T) — write a table or timetable to a Feather (Arrow IPC) file (as writetable does)"
            },
            move |_, a, _| {
                let (Some(file), Some(Value::Table(t))) = (a.first().and_then(text), a.get(1)) else {
                    return Err(Error::msg(format!("give {name}(\"file.{exts}\", T)")));
                };
                write(t, Path::new(&file))?;
                Ok(vec![])
            },
        );
    }
    it.register(
        "scantable",
        "R = scantable(\"file\", fn) — read a CSV or Parquet file a chunk of rows at a time (for files larger than memory):\n  fn gets each chunk as a table and returns a table or numbers; R stacks the results by rows.\n  e.g. scantable(\"big.csv\", @(T) T(T.price > 100, :)) keeps some rows; scantable(\"big.csv\", @(T) [height(T) sum(T.price)])\n  gives per-chunk counts and sums to add up. Options \"ReadSize\", rows per chunk (100000), \"SelectedVariableNames\", [\"a\" \"b\"]",
        |it, a, _| {
            let (Some(file), Some(f)) = (a.first().and_then(text), a.get(1)) else {
                return Err(Error::msg("give scantable(\"file\", fn)").hint("e.g. scantable(\"big.csv\", @(T) T(T.price > 100, :))"));
            };
            let f = func(f, "second argument")?;
            let o = options(&a[2..], &["selectedvariablenames", "readsize"])?;
            let path = Path::new(&file);
            let mut chunks = Chunks::open(path, o.size, o.select.as_deref(), o.select.clone())?;
            let mut parts = Vec::new();
            while let Some(t) = chunks.next_chunk()? {
                if let Some(v) = it.call_function(&f, vec![Value::Table(Rc::new(t))], 1)?.into_iter().next() {
                    parts.push(v);
                }
            }
            Ok(vec![stack(parts)?])
        },
    );
}
