//! MATLAB MAT files, version 5 (the default up to v7; v7 adds compression), for `save`,
//! `load`, `readtable` and `writetable`.
//!
//! Read: numeric arrays of every class (integer classes and single keep their class), N-D
//! numeric and logical arrays, complex arrays, and logicals, char arrays (one row is a string, more rows a string array), cell arrays
//! of text (string arrays), and 1×1 structs whose fields are columns of one length
//! (tables). Sparse matrices, objects (MATLAB `string`, `datetime`, `table`), function
//! handles and other structs and cells are skipped with a note. v7.3 files are HDF5 and
//! are read by [`crate::hdf5`].
//!
//! Write: compressed v5 elements. Numbers are double (integer and single arrays keep
//! their class; N-D arrays their shape), logicals logical, text char, string
//! arrays cell arrays of char, complex arrays complex, datetimes MATLAB datenums (`datetime(x, "ConvertFrom",
//! "datenum")` turns them back), durations seconds, tables a struct of columns.
//! `save(file, "-v7.3")` writes HDF5 instead (see [`crate::hdf5`]).
//!
//! Units: a table `T` whose columns have units is saved with a struct `T_units` beside it,
//! one text field per column with a unit (`T_units.v = 'km/h'`); `load` puts them back
//! into `T`. `writetable` (one variable per column) writes them as the struct
//! `VariableUnits`, which `readtable` reads. In MATLAB, `T.Properties.VariableUnits`
//! can be filled from that struct.

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use numera_core::containers::{CellArray, StructArray};
use numera_core::data::{Column, Table};
use numera_core::error::{Error, Result};
use numera_core::time::{TimeKind, DAY};
use numera_core::numtype::{self, NumClass};
use numera_core::value::Value;
use numera_core::Matrix;
use std::io::{Read, Write};
use std::path::Path;
use std::rc::Rc;

const MI_INT8: u32 = 1;
const MI_UINT8: u32 = 2;
const MI_INT16: u32 = 3;
const MI_UINT16: u32 = 4;
const MI_INT32: u32 = 5;
const MI_UINT32: u32 = 6;
const MI_SINGLE: u32 = 7;
const MI_DOUBLE: u32 = 9;
const MI_INT64: u32 = 12;
const MI_UINT64: u32 = 13;
const MI_MATRIX: u32 = 14;
const MI_COMPRESSED: u32 = 15;
const MI_UTF8: u32 = 16;
const MI_UTF16: u32 = 17;
const MI_UTF32: u32 = 18;

const MX_CELL: u8 = 1;
const MX_STRUCT: u8 = 2;
const MX_OBJECT: u8 = 3;
const MX_CHAR: u8 = 4;
const MX_SPARSE: u8 = 5;
const MX_DOUBLE: u8 = 6;
const MX_UINT8: u8 = 9;
const MX_UINT64: u8 = 15;

const FLAG_COMPLEX: u32 = 0x0800;
const FLAG_LOGICAL: u32 = 0x0200;

fn bad(what: impl std::fmt::Display) -> Error {
    Error::msg(format!("not a readable MAT file: {what}"))
}

// ---------------------------------------------------------------- reading

struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
    le: bool,
}

impl<'a> Cursor<'a> {
    fn u32_at(&self, at: usize) -> Result<u32> {
        let s: [u8; 4] = self.b.get(at..at + 4).ok_or_else(|| bad("it ends early"))?.try_into().expect("4 bytes");
        Ok(if self.le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
    }

    /// The next data element: (type, its bytes). Moves past it and its padding.
    fn element(&mut self) -> Result<Option<(u32, &'a [u8])>> {
        if self.pos + 8 > self.b.len() {
            return Ok(None);
        }
        let first = self.u32_at(self.pos)?;
        if first >> 16 != 0 {
            // small element: type and size in one word, up to 4 bytes of data after it
            let (ty, n) = (first & 0xffff, (first >> 16) as usize);
            let data = self.b.get(self.pos + 4..self.pos + 4 + n.min(4)).ok_or_else(|| bad("it ends early"))?;
            self.pos += 8;
            return Ok(Some((ty, data)));
        }
        let n = self.u32_at(self.pos + 4)? as usize;
        let start = self.pos + 8;
        let data = self.b.get(start..start + n).ok_or_else(|| bad("an element runs past the end"))?;
        // compressed elements are not padded
        self.pos = if first == MI_COMPRESSED { start + n } else { start + n.div_ceil(8) * 8 };
        Ok(Some((first, data)))
    }
}

/// Numbers of an element's data as f64.
fn numbers(ty: u32, d: &[u8], le: bool) -> Result<Vec<f64>> {
    macro_rules! conv {
        ($t:ty, $n:expr) => {
            d.chunks_exact($n).map(|c| { let a = c.try_into().expect("size"); (if le { <$t>::from_le_bytes(a) } else { <$t>::from_be_bytes(a) }) as f64 }).collect()
        };
    }
    Ok(match ty {
        MI_INT8 => d.iter().map(|&x| x as i8 as f64).collect(),
        MI_UINT8 | MI_UTF8 => d.iter().map(|&x| x as f64).collect(),
        MI_INT16 => conv!(i16, 2),
        MI_UINT16 | MI_UTF16 => conv!(u16, 2),
        MI_INT32 => conv!(i32, 4),
        MI_UINT32 | MI_UTF32 => conv!(u32, 4),
        MI_SINGLE => conv!(f32, 4),
        MI_DOUBLE => conv!(f64, 8),
        MI_INT64 => conv!(i64, 8),
        MI_UINT64 => conv!(u64, 8),
        other => return Err(bad(format!("unexpected data type {other}"))),
    })
}

/// Text of a char array's data element.
fn chars(ty: u32, d: &[u8], le: bool) -> Result<Vec<char>> {
    Ok(match ty {
        MI_UTF8 => String::from_utf8_lossy(d).chars().collect(),
        MI_UTF16 | MI_UINT16 => {
            let units: Vec<u16> = numbers(MI_UINT16, d, le)?.into_iter().map(|x| x as u16).collect();
            char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
        }
        ty => numbers(ty, d, le)?.into_iter().map(|x| char::from_u32(x as u32).unwrap_or('\u{fffd}')).collect(),
    })
}

/// The numeric class of an mx class code (None: double).
fn class_of_mx(class: u8) -> Option<NumClass> {
    Some(match class {
        7 => NumClass::Single,
        8 => NumClass::Int8,
        9 => NumClass::UInt8,
        10 => NumClass::Int16,
        11 => NumClass::UInt16,
        12 => NumClass::Int32,
        13 => NumClass::UInt32,
        14 => NumClass::Int64,
        15 => NumClass::UInt64,
        _ => return None,
    })
}

/// The mx class code and the data element type of a numeric class.
fn mx_of_class(c: NumClass) -> (u8, u32) {
    match c {
        NumClass::Single => (7, MI_SINGLE),
        NumClass::Int8 => (8, MI_INT8),
        NumClass::UInt8 => (9, MI_UINT8),
        NumClass::Int16 => (10, MI_INT16),
        NumClass::UInt16 => (11, MI_UINT16),
        NumClass::Int32 => (12, MI_INT32),
        NumClass::UInt32 => (13, MI_UINT32),
        NumClass::Int64 => (14, MI_INT64),
        NumClass::UInt64 => (15, MI_UINT64),
    }
}

/// The bytes of numbers as an element type (little-endian); int64/uint64 exactly.
fn typed_bytes(t: &numtype::TypedArray) -> Vec<u8> {
    let (c, m) = (t.class, &t.m);
    if c.is_wide() {
        return (0..m.data.len())
            .flat_map(|k| if c.is_signed() { (t.exact_at(k) as i64).to_le_bytes() } else { (t.exact_at(k) as u64).to_le_bytes() })
            .collect();
    }
    m.data
        .iter()
        .flat_map(|&x| match c {
            NumClass::Single => (x as f32).to_le_bytes().to_vec(),
            NumClass::Int8 => (x as i8).to_le_bytes().to_vec(),
            NumClass::UInt8 => (x as u8).to_le_bytes().to_vec(),
            NumClass::Int16 => (x as i16).to_le_bytes().to_vec(),
            NumClass::UInt16 => (x as u16).to_le_bytes().to_vec(),
            NumClass::Int32 => (x as i32).to_le_bytes().to_vec(),
            NumClass::UInt32 => (x as u32).to_le_bytes().to_vec(),
            NumClass::Int64 => (x as i64).to_le_bytes().to_vec(),
            NumClass::UInt64 => (x as u64).to_le_bytes().to_vec(),
        })
        .collect()
}

/// A variable as read: a value, or why it was skipped.
enum Read_ {
    Val(Value),
    Skip(String),
}

fn matrix(d: &[u8], le: bool) -> Result<(String, Read_)> {
    let mut c = Cursor { b: d, pos: 0, le };
    if d.is_empty() {
        return Ok((String::new(), Read_::Val(Value::Num(Matrix::new(0, 0, vec![])))));
    }
    let (_, flags) = c.element()?.ok_or_else(|| bad("a matrix has no flags"))?;
    let f0 = Cursor { b: flags, pos: 0, le }.u32_at(0)?;
    let class = (f0 & 0xff) as u8;
    let (dty, dims) = c.element()?.ok_or_else(|| bad("a matrix has no size"))?;
    let dims: Vec<usize> = numbers(dty, dims, le)?.into_iter().map(|x| x as usize).collect();
    let (_, name) = c.element()?.ok_or_else(|| bad("a matrix has no name"))?;
    let name = String::from_utf8_lossy(name).trim_end_matches('\0').to_string();
    let nd = dims.len() > 2 && dims[2..].iter().any(|&n| n != 1);
    if nd && !(MX_DOUBLE..=MX_UINT64).contains(&class) && class != MX_CELL && class != MX_STRUCT && class != MX_OBJECT {
        return Ok((name, Read_::Skip(format!("a {}-D array of class {class}", dims.len()))));
    }
    let (rows, cols) = (dims.first().copied().unwrap_or(0), dims.get(1).copied().unwrap_or(1));
    let n = if nd { dims.iter().product() } else { rows * cols };
    let shape = if nd { dims.clone() } else { vec![rows, cols] };
    let out = match class {
        MX_DOUBLE..=MX_UINT64 => {
            let (ty, re_bytes) = c.element()?.ok_or_else(|| bad("a matrix has no data"))?;
            let mut re = numbers(ty, re_bytes, le)?;
            re.resize(n, 0.0);
            let m = Matrix::nd(&shape, re);
            if f0 & FLAG_COMPLEX != 0 {
                // the imaginary parts follow the real parts
                let (ty, im) = c.element()?.ok_or_else(|| bad("a complex matrix has no imaginary part"))?;
                let mut im = numbers(ty, im, le)?;
                im.resize(n, 0.0);
                return Ok((name, Read_::Val(numera_core::complex::complex_val(m, Matrix::nd(&shape, im)))));
            }
            let v = match class_of_mx(class) {
                _ if f0 & FLAG_LOGICAL != 0 => Value::Bool(m),
                // int64/uint64 data read exactly (beyond 2^53 a double is not)
                Some(c) if c.is_wide() && matches!(ty, MI_INT64 | MI_UINT64) => {
                    let mut vals: Vec<i128> = re_bytes
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|&a| {
                            match (ty == MI_INT64, le) {
                                (true, true) => i64::from_le_bytes(a) as i128,
                                (true, false) => i64::from_be_bytes(a) as i128,
                                (false, true) => u64::from_le_bytes(a) as i128,
                                (false, false) => u64::from_be_bytes(a) as i128,
                            }
                        })
                        .collect();
                    vals.resize(n, 0);
                    Value::Typed(Rc::new(numtype::TypedArray::from_exact(c, &shape, vals)))
                }
                Some(c) => numtype::typed(c, &m),
                None => Value::Num(m),
            };
            Read_::Val(v)
        }
        MX_CHAR => {
            let text = match c.element()? {
                Some((ty, d)) => chars(ty, d, le)?,
                None => Vec::new(),
            };
            let row = |r: usize| -> String { (0..cols).filter_map(|k| text.get(k * rows + r)).collect::<String>() };
            if rows <= 1 {
                Read_::Val(Value::Str(row(0)))
            } else {
                Read_::Val(numera_core::strings::value(rows, 1, (0..rows).map(|r| row(r).trim_end().to_string()).collect()))
            }
        }
        MX_CELL => {
            let mut vals = Vec::with_capacity(n);
            for _ in 0..n {
                let (ty, d) = c.element()?.ok_or_else(|| bad("a cell array ends early"))?;
                if ty != MI_MATRIX {
                    return Err(bad("a cell holds something other than an array"));
                }
                match matrix(d, le)?.1 {
                    Read_::Val(v) => vals.push(v),
                    Read_::Skip(why) => return Ok((name, Read_::Skip(format!("a cell array that holds {why}")))),
                }
            }
            // text only: a string array
            if !nd && vals.iter().all(|v| matches!(v, Value::Str(_)) || matches!(v, Value::Num(m) if m.is_empty())) {
                let texts = vals.into_iter().map(|v| if let Value::Str(s) = v { s } else { String::new() }).collect();
                Read_::Val(numera_core::strings::value(rows, cols, texts))
            } else {
                Read_::Val(Value::Cell(Rc::new(CellArray::nd(&shape, vals))))
            }
        }
        MX_STRUCT | MX_OBJECT => {
            // an object (mxOBJECT_CLASS): a struct with its class name first
            let class_name = if class == MX_OBJECT {
                let (_, n) = c.element()?.ok_or_else(|| bad("an object has no class name"))?;
                Some(String::from_utf8_lossy(n).trim_end_matches('\0').to_string())
            } else {
                None
            };
            let (_, len) = c.element()?.ok_or_else(|| bad("a struct has no field name length"))?;
            let len = Cursor { b: len, pos: 0, le }.u32_at(0)? as usize;
            let (_, names) = c.element()?.ok_or_else(|| bad("a struct has no field names"))?;
            let fields: Vec<String> = names.chunks(len.max(1)).map(|f| String::from_utf8_lossy(f).trim_end_matches('\0').to_string()).collect();
            // the elements in order, each with every field
            let mut elems = Vec::with_capacity(n);
            for _ in 0..n {
                let mut e = Vec::with_capacity(fields.len());
                for f in &fields {
                    let (ty, d) = c.element()?.ok_or_else(|| bad("a struct ends early"))?;
                    if ty != MI_MATRIX {
                        return Err(bad("a struct field is not an array"));
                    }
                    match matrix(d, le)?.1 {
                        Read_::Val(v) => e.push(v),
                        Read_::Skip(why) => return Ok((name, Read_::Skip(format!("a struct whose field `{f}` is {why}")))),
                    }
                }
                elems.push(e);
            }
            // a 1×1 struct of columns of one length is a table (how tables are saved)
            let cols_: Option<Vec<Column>> = if n == 1 && !fields.is_empty() && class_name.is_none() { elems[0].iter().map(column_of).collect() } else { None };
            match cols_ {
                Some(cols_) if cols_.iter().all(|c| c.len() == cols_[0].len()) => Read_::Val(Value::Table(Rc::new(Table::new(fields, cols_)?))),
                _ => {
                    let st = StructArray { nd: Vec::new(), class: class_name.map(|c| Rc::from(c.as_str())), rows, cols: n / rows.max(1), fields, elems };
                    Read_::Val(numera_core::containers::struct_val(st.with_dims(&shape)))
                }
            }
        }
        MX_SPARSE => Read_::Skip("a sparse matrix".into()),
        16.. => Read_::Skip("a MATLAB object (string, datetime, table, …); save it as plain arrays or cellstr".into()),
        other => Read_::Skip(format!("an array of class {other}")),
    };
    Ok((name, out))
}

/// A table column from a vector value.
fn column_of(v: &Value) -> Option<Column> {
    let vector = |r: usize, c: usize| r <= 1 || c <= 1;
    match v {
        Value::Num(m) | Value::Bool(m) if vector(m.rows, m.cols) => Some(Column::Num(m.data.to_vec())),
        Value::Strs(s) if vector(s.rows, s.cols) => Some(Column::Str(s.data.clone())),
        Value::Str(s) => Some(Column::Str(vec![s.clone()])),
        Value::Time(t) if vector(t.secs.rows, t.secs.cols) => Some(Column::Time(t.kind, t.secs.data.to_vec())),
        Value::Complex(z) if vector(z.re.rows, z.re.cols) => Some(Column::Complex(z.re.data.to_vec(), z.im.data.to_vec())),
        _ => None,
    }
}

/// `load`: the variables of a MAT (v5 or v7.3) or HDF5 file. A table's units, saved
/// beside it as the struct `<name>_units`, go back into the table.
pub fn read_vars(path: &Path) -> Result<numera_core::data::Loaded> {
    let (vars, skipped) = read_vars_raw(path)?;
    Ok((merge_units(vars), skipped))
}

fn read_vars_raw(path: &Path) -> Result<numera_core::data::Loaded> {
    let bytes = std::fs::read(path).map_err(|e| {
        Error::msg(format!("cannot read \"{}\": {e}", path.display())).hint(format!(
            "paths are relative to the working directory ({})",
            std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()
        ))
    })?;
    // v7.3 files (and plain HDF5 files) have the HDF5 signature at 0 or after a user block
    if [0usize, 512, 1024, 2048, 4096].iter().any(|&at| bytes.get(at..at + 4) == Some(b"\x89HDF")) {
        return crate::hdf5::read(&bytes);
    }
    if path.extension().is_some_and(|e| !e.eq_ignore_ascii_case("mat")) {
        return Err(Error::msg("not an HDF5 file: it has no HDF5 signature"));
    }
    if bytes.len() < 128 {
        return Err(bad("it is shorter than the 128-byte header"));
    }
    let le = match &bytes[126..128] {
        b"IM" => true,
        b"MI" => false,
        _ => return Err(bad("no MAT 5 header").hint("version 4 MAT files are not supported; save it in MATLAB with save(file, \"-v7\")")),
    };
    let mut c = Cursor { b: &bytes, pos: 128, le };
    let (mut vars, mut skipped) = (Vec::new(), Vec::new());
    let take = |ty: u32, d: &[u8], vars: &mut Vec<(String, Value)>, skipped: &mut Vec<String>| -> Result<()> {
        if ty != MI_MATRIX {
            return Ok(());
        }
        match matrix(d, le)? {
            (n, Read_::Val(v)) => vars.push((n, v)),
            (n, Read_::Skip(why)) => skipped.push(format!("{n}: {why}")),
        }
        Ok(())
    };
    while let Some((ty, d)) = c.element()? {
        if ty == MI_COMPRESSED {
            let mut plain = Vec::new();
            ZlibDecoder::new(d).read_to_end(&mut plain).map_err(|e| bad(format!("a compressed variable is damaged ({e})")))?;
            let mut inner = Cursor { b: &plain, pos: 0, le };
            while let Some((ty, d)) = inner.element()? {
                take(ty, d, &mut vars, &mut skipped)?;
            }
        } else {
            take(ty, d, &mut vars, &mut skipped)?;
        }
    }
    Ok((vars, skipped))
}

/// A table from a MAT file: a table (struct) variable if there is exactly one, else every
/// vector variable of the most common length, in file order.
pub fn read_table(path: &Path) -> Result<Table> {
    let (mut vars, _) = read_vars(path)?;
    // the units and other properties `writetable` wrote beside the columns
    let units = vars.iter().position(|(n, v)| n == UNITS_VAR && unit_fields(v).is_some()).map(|i| vars.remove(i).1);
    let props = vars.iter().position(|(n, v)| n == PROPS_VAR && props_fields(v).is_some()).map(|i| vars.remove(i).1);
    let tables: Vec<&Value> = vars.iter().map(|(_, v)| v).filter(|v| matches!(v, Value::Table(_))).collect();
    if let [Value::Table(t)] = tables.as_slice() {
        return Ok((**t).clone());
    }
    let cols: Vec<(String, Column)> = vars.iter().filter(|(_, v)| !matches!(v, Value::Str(_))).filter_map(|(n, v)| column_of(v).map(|c| (n.clone(), c))).collect();
    let mut lens: Vec<usize> = cols.iter().map(|c| c.1.len()).filter(|&l| l > 1).collect();
    lens.sort_unstable();
    let best = lens.chunk_by(|a, b| a == b).max_by_key(|g| (g.len(), g[0])).map(|g| g[0]);
    let Some(len) = best else {
        return Err(Error::msg("the MAT file has no vectors to use as table columns").hint("load(file) puts its variables in the workspace"));
    };
    let (names, cols): (Vec<String>, Vec<Column>) = cols.into_iter().filter(|c| c.1.len() == len).unzip();
    let mut t = Table::new(names, cols)?;
    if let Some(fields) = units.as_ref().and_then(unit_fields) {
        // units for columns that were not read are left out
        let fields: Vec<(String, String)> = fields.into_iter().filter(|(f, _)| t.names.contains(f)).collect();
        apply_units(&mut t, &fields);
    }
    if let Some(p) = &props {
        apply_props(&mut t, p);
    }
    Ok(t)
}

// ---------------------------------------------------------------- units

/// The suffix of the struct that holds a saved table's units: `T` and `T_units`.
const UNITS_SUFFIX: &str = "_units";
/// The struct of units `writetable` writes beside the columns of a table.
const UNITS_VAR: &str = "VariableUnits";

/// A scalar struct with a text field per column that has a unit, named as the columns are
/// in the file; `None` when no column has a unit.
fn units_struct(t: &Table) -> Option<Value> {
    let fields: Vec<(String, Value)> = t.names.iter().filter_map(|n| t.unit(n).map(|u| (identifier(n), Value::Str(u.text())))).collect();
    (!fields.is_empty()).then(|| numera_core::containers::struct_val(numera_core::containers::StructArray::scalar(fields)))
}

/// After each table with units, its `<name>_units` struct, and with other properties its
/// `<name>_props` struct (unless a variable has that name).
fn with_units(vars: &[numera_core::data::Var]) -> Vec<numera_core::data::Var> {
    let mut out = Vec::new();
    for (n, v) in vars {
        // a categorical array: its text (a cell of char, '' for undefined) and a
        // `<name>_categorical` struct of its categories
        if let Some(c) = numera_core::data::categorical::of(v) {
            let texts = c.texts();
            out.push((n.clone(), numera_core::strings::value(c.codes.rows, c.codes.cols, texts)));
            let name = format!("{n}{CATEGORICAL_SUFFIX}");
            if !vars.iter().any(|(m, _)| *m == name) {
                let f = vec![
                    ("Version".to_string(), Value::scalar(1.0)),
                    ("Categories".to_string(), numera_core::strings::value(1, c.cats.names.len(), c.cats.names.clone())),
                    ("Ordinal".to_string(), Value::scalar(c.cats.ordinal as u8 as f64)),
                ];
                out.push((name, numera_core::containers::struct_val(StructArray::scalar(f))));
            }
            continue;
        }
        out.push((n.clone(), v.clone()));
        if let Value::Table(t) = v {
            for (suffix, companion) in [(UNITS_SUFFIX, units_struct(t)), (PROPS_SUFFIX, props_struct(t))] {
                let name = format!("{n}{suffix}");
                if let Some(c) = companion.filter(|_| !vars.iter().any(|(m, _)| *m == name)) {
                    out.push((name, c));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- other properties

/// The suffix of the struct that holds a saved categorical array's categories: `c` (its text)
/// and `c_categorical`.
const CATEGORICAL_SUFFIX: &str = "_categorical";
/// The suffix of the struct that holds a saved table's other properties: `T` and `T_props`.
const PROPS_SUFFIX: &str = "_props";
/// The struct of properties `writetable` writes beside the columns of a table.
const PROPS_VAR: &str = "Properties";

/// A table's properties other than names and units, as MATLAB's `T.Properties` names them:
/// `RowNames`, `Description`, `VariableDescriptions`, `DimensionNames`, `UserData`, and
/// `TimeZones` (a text per zoned datetime column, by its name in the file), `TimeKinds`
/// ("datetime" or "duration" per time column: the file holds datenums and seconds) and
/// `Timetable` (the second dimension name of a timetable, whose first column is its row
/// times). `Version` marks the struct. `None` when the table has none of them.
fn props_struct(t: &Table) -> Option<Value> {
    let mut f: Vec<(String, Value)> = vec![("Version".into(), Value::scalar(1.0))];
    if !t.row_names.is_empty() {
        f.push(("RowNames".into(), numera_core::strings::value(t.row_names.len(), 1, t.row_names.clone())));
    }
    if !t.description.is_empty() {
        f.push(("Description".into(), Value::Str(t.description.clone())));
    }
    if !t.descriptions.is_empty() {
        let d: Vec<String> = t.names.iter().map(|n| t.descriptions.get(n).cloned().unwrap_or_default()).collect();
        f.push(("VariableDescriptions".into(), numera_core::strings::value(1, d.len(), d)));
    }
    if t.row_times {
        f.push(("Timetable".into(), Value::Str(t.dim_names.get(1).cloned().unwrap_or_else(|| "Variables".into()))));
    } else if t.dim_names.len() == 2 {
        f.push(("DimensionNames".into(), numera_core::strings::value(1, 2, t.dim_names.clone())));
    }
    if let Some(u) = &t.user_data {
        f.push(("UserData".into(), (**u).clone()));
    }
    let zones: Vec<(String, Value)> = t.names.iter().filter_map(|n| t.zones.get(n).map(|z| (identifier(n), Value::Str(z.name.clone())))).collect();
    if !zones.is_empty() {
        f.push(("TimeZones".into(), numera_core::containers::struct_val(StructArray::scalar(zones))));
    }
    let kinds: Vec<(String, Value)> = t.names.iter().zip(&t.cols).filter_map(|(n, c)| match c {
        Column::Time(k, _) => Some((identifier(n), Value::Str(k.name().into()))),
        _ => None,
    }).collect();
    if !kinds.is_empty() {
        f.push(("TimeKinds".into(), numera_core::containers::struct_val(StructArray::scalar(kinds))));
    }
    let (cats, ordinal) = categories_fields(t);
    if !cats.is_empty() {
        f.push(("Categories".into(), numera_core::containers::struct_val(StructArray::scalar(cats))));
    }
    if !ordinal.is_empty() {
        f.push(("Ordinal".into(), numera_core::containers::struct_val(StructArray::scalar(ordinal))));
    }
    let cal: Vec<String> = t.names.iter().filter(|n| t.caldurs.contains(*n)).map(|n| identifier(n)).collect();
    if !cal.is_empty() {
        f.push(("CalendarDurations".into(), numera_core::strings::value(1, cal.len(), cal)));
    }
    (f.len() > 1).then(|| numera_core::containers::struct_val(StructArray::scalar(f)))
}

/// The fields of a scalar struct, in order.
type Fields = Vec<(String, Value)>;

/// A categorical column's categories (a string array per column, by its name in the file) and
/// the ordinal ones (a 1 per column).
fn categories_fields(t: &Table) -> (Fields, Fields) {
    let mut cats = Vec::new();
    let mut ordinal = Vec::new();
    for n in &t.names {
        if let Some(c) = t.categories.get(n) {
            cats.push((identifier(n), numera_core::strings::value(1, c.names.len(), c.names.clone())));
            if c.ordinal {
                ordinal.push((identifier(n), Value::scalar(1.0)));
            }
        }
    }
    (cats, ordinal)
}

/// The category lists of a `Categories` struct, by field: a struct of text arrays, or the
/// table it reads as when every list has the same length.
fn category_lists(v: &Value) -> Option<Vec<(String, Vec<String>)>> {
    let texts = |v: &Value| -> Option<Vec<String>> {
        match v {
            Value::Strs(a) => Some(a.data.clone()),
            Value::Str(s) | Value::Char(s) => Some(vec![s.clone()]),
            Value::Cell(c) => c.data.iter().map(|x| x.text().map(String::from)).collect(),
            _ => None,
        }
    };
    match v {
        Value::Struct(s) if s.rows * s.cols == 1 => s.fields.iter().zip(&s.elems[0]).map(|(f, v)| Some((f.clone(), texts(v)?))).collect(),
        Value::Table(t) => t
            .names
            .iter()
            .zip(&t.cols)
            .map(|(n, c)| match c {
                Column::Str(v) => Some((n.clone(), v.clone())),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The fields of a properties struct (one with `Version`): a scalar struct, or the one-row
/// table a v5 struct of single values reads as.
fn props_fields(v: &Value) -> Option<Vec<(String, Value)>> {
    let f: Vec<(String, Value)> = match v {
        Value::Struct(s) if s.rows * s.cols == 1 => s.fields.iter().cloned().zip(s.elems[0].iter().cloned()).collect(),
        Value::Table(t) if t.nrows() == 1 => t
            .names
            .iter()
            .zip(&t.cols)
            .map(|(n, c)| {
                let v = match c {
                    Column::Num(v) => Value::scalar(v[0]),
                    other => Value::Str(other.cell(0)),
                };
                (n.clone(), v)
            })
            .collect(),
        _ => return None,
    };
    f.iter().any(|(n, _)| n == "Version").then_some(f)
}

/// Give `t` the properties in `v` (see [`props_struct`]). `false`, and `t` unchanged, when
/// they do not fit it.
fn apply_props(t: &mut Table, v: &Value) -> bool {
    let Some(fields) = props_fields(v) else { return false };
    let mut keep = Vec::new();
    let mut zones = Vec::new();
    let mut kinds = Vec::new();
    let mut timetable = None;
    let mut cats: Vec<(usize, Vec<String>)> = Vec::new();
    let mut ordinal: Vec<String> = Vec::new();
    let mut caldurs: Vec<usize> = Vec::new();
    for (n, v) in fields {
        match n.as_str() {
            // a struct of single values reads as a one-row table: give the struct back
            "UserData" => keep.push((n, props_fields_plain(&v).filter(|_| matches!(v, Value::Table(_))).map_or(v, |f| numera_core::containers::struct_val(StructArray::scalar(f))))),
            "RowNames" | "Description" | "VariableDescriptions" | "DimensionNames" => keep.push((n, v)),
            "Timetable" => timetable = v.as_str().ok().map(String::from),
            "Categories" => {
                let Some(lists) = category_lists(&v) else { return false };
                for (f, names) in lists {
                    let Some(k) = t.names.iter().position(|c| identifier(c) == f) else { return false };
                    if !matches!(t.cols[k], Column::Str(_)) {
                        return false;
                    }
                    cats.push((k, names));
                }
            }
            "CalendarDurations" => {
                let names: Vec<String> = match &v {
                    Value::Strs(a) => a.data.clone(),
                    Value::Str(s) | Value::Char(s) => vec![s.clone()],
                    _ => return false,
                };
                for f in names {
                    let Some(k) = t.names.iter().position(|c| identifier(c) == f) else { return false };
                    if !matches!(t.cols[k], Column::Str(_)) {
                        return false;
                    }
                    caldurs.push(k);
                }
            }
            "Ordinal" => ordinal = props_fields_plain(&v).map(|f| f.into_iter().map(|(n, _)| n).collect()).unwrap_or_default(),
            "TimeKinds" => {
                let Some(z) = props_fields_plain(&v) else { return false };
                for (f, kind) in z {
                    let Some(k) = t.names.iter().position(|c| identifier(c) == f) else { return false };
                    kinds.push((k, if kind.as_str() == Ok("duration") { TimeKind::Duration } else { TimeKind::Datetime }));
                }
            }
            "TimeZones" => {
                let Some(z) = props_fields_plain(&v) else { return false };
                for (f, name) in z {
                    let (Some(k), Ok(name)) = (t.names.iter().position(|c| identifier(c) == f), name.as_str()) else { return false };
                    let Ok(zone) = numera_core::tz::zone(name) else { return false };
                    zones.push((k, zone));
                }
            }
            _ => {}
        }
    }
    let s = numera_core::containers::struct_val(StructArray::scalar(keep));
    match numera_core::data::reshape::set_properties(t.clone(), &s) {
        Ok(mut out) => {
            // time columns: datenums back to datetimes, seconds to durations
            for (k, kind) in kinds {
                if let Column::Num(d) = &out.cols[k] {
                    out.cols[k] = match kind {
                        // (a datenum resolves about 10 µs: round to that)
                        TimeKind::Datetime => Column::Time(kind, d.iter().map(|x| ((x - 719_529.0) * DAY * 1e5).round() / 1e5).collect()),
                        TimeKind::Duration => Column::Time(kind, d.clone()),
                    };
                }
            }
            for (k, zone) in zones {
                // a zoned column was a datetime: MAT files hold datenums (clock times)
                out.cols[k] = match &out.cols[k] {
                    // (a datenum resolves about 10 µs: round to that)
                    Column::Num(d) => Column::Time(TimeKind::Datetime, d.iter().map(|x| ((x - 719_529.0) * DAY * 1e5).round() / 1e5).collect()),
                    Column::Time(TimeKind::Datetime, v) => Column::Time(TimeKind::Datetime, v.clone()),
                    _ => continue,
                };
                out.zones.insert(out.names[k].clone(), zone);
            }
            for k in caldurs {
                out.caldurs.insert(out.names[k].clone());
            }
            for (k, names) in cats {
                let ordinal = ordinal.contains(&identifier(&out.names[k]));
                out.categories.insert(out.names[k].clone(), Rc::new(numera_core::data::categorical::Cats { names, ordinal }));
            }
            if let Some(dim) = timetable.filter(|_| matches!(out.cols.first(), Some(Column::Time(..)))) {
                out.row_times = true;
                if dim != "Variables" {
                    out.dim_names = vec![out.names[0].clone(), dim];
                }
            }
            *t = out;
            true
        }
        Err(_) => false,
    }
}

/// The fields of a scalar struct (or a one-row table of text).
fn props_fields_plain(v: &Value) -> Option<Vec<(String, Value)>> {
    match v {
        Value::Struct(s) if s.rows * s.cols == 1 => Some(s.fields.iter().cloned().zip(s.elems[0].iter().cloned()).collect()),
        Value::Table(t) if t.nrows() == 1 => Some(t.names.iter().zip(&t.cols).map(|(n, c)| (n.clone(), Value::Str(c.cell(0)))).collect()),
        _ => None,
    }
}

/// The field names and texts of a struct of units: a scalar struct of text, or the one-row
/// table of text a v5 struct reads as. `None` for anything else.
fn unit_fields(v: &Value) -> Option<Vec<(String, String)>> {
    match v {
        Value::Struct(s) if s.rows * s.cols == 1 => s.fields.iter().zip(&s.elems[0]).map(|(f, v)| Some((f.clone(), v.as_str().ok()?.to_string()))).collect(),
        Value::Table(t) if t.nrows() == 1 => t
            .names
            .iter()
            .zip(&t.cols)
            .map(|(n, c)| match c {
                Column::Str(v) => Some((n.clone(), v[0].clone())),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// Give `t` the units in `fields` (column names as written in the file). `false`, and `t`
/// unchanged, when a field names no numeric column or holds no unit.
fn apply_units(t: &mut Table, fields: &[(String, String)]) -> bool {
    let mut units = Vec::new();
    for (f, text) in fields {
        let Some(k) = t.names.iter().position(|n| identifier(n) == *f) else { return false };
        let Ok(u) = numera_core::units::Unit::parse(text.trim()) else { return false };
        if u.is_none() || !matches!(t.cols[k], Column::Num(_)) {
            return false;
        }
        units.push((t.names[k].clone(), u));
    }
    t.units.extend(units);
    true
}

/// Put each `<name>_units` and `<name>_props` struct back into table `<name>`.
fn merge_units(mut vars: Vec<numera_core::data::Var>) -> Vec<numera_core::data::Var> {
    let mut used = Vec::new();
    for i in 0..vars.len() {
        if let Some(base) = vars[i].0.strip_suffix(CATEGORICAL_SUFFIX) {
            let Some(f) = props_fields(&vars[i].1) else { continue };
            let Some(names) = f.iter().find(|(n, _)| n == "Categories").and_then(|(_, v)| category_lists(&numera_core::containers::struct_val(StructArray::scalar(vec![("c".into(), v.clone())])))) else { continue };
            let ordinal = f.iter().any(|(n, v)| n == "Ordinal" && (v.as_scalar().is_ok_and(|x| x != 0.0) || v.as_str() == Ok("1")));
            let Some(j) = vars.iter().position(|(n, _)| n == base) else { continue };
            let (rows, cols, texts) = match &vars[j].1 {
                Value::Strs(a) => (a.rows, a.cols, a.data.clone()),
                Value::Str(s) | Value::Char(s) => (1, 1, vec![s.clone()]),
                Value::Num(m) if m.is_empty() => (m.rows, m.cols, Vec::new()),
                _ => continue,
            };
            let cats = Rc::new(numera_core::data::categorical::Cats { names: names.into_iter().next().map(|(_, n)| n).unwrap_or_default(), ordinal });
            vars[j].1 = numera_core::data::categorical::from_texts(rows, cols, &texts, cats);
            used.push(i);
            continue;
        }
        if let Some(base) = vars[i].0.strip_suffix(PROPS_SUFFIX) {
            let Some(j) = vars.iter().position(|(n, v)| n == base && matches!(v, Value::Table(_))) else { continue };
            let Value::Table(t) = &vars[j].1 else { continue };
            let mut t = (**t).clone();
            if apply_props(&mut t, &vars[i].1) {
                vars[j].1 = Value::Table(Rc::new(t));
                used.push(i);
            }
            continue;
        }
        let Some(base) = vars[i].0.strip_suffix(UNITS_SUFFIX) else { continue };
        let Some(fields) = unit_fields(&vars[i].1) else { continue };
        let Some(j) = vars.iter().position(|(n, v)| n == base && matches!(v, Value::Table(_))) else { continue };
        let Value::Table(t) = &vars[j].1 else { continue };
        let mut t = (**t).clone();
        if apply_units(&mut t, &fields) {
            vars[j].1 = Value::Table(Rc::new(t));
            used.push(i);
        }
    }
    vars.into_iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, v)| v).collect()
}

// ---------------------------------------------------------------- writing

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// A data element with its tag and padding to 8 bytes.
fn element(out: &mut Vec<u8>, ty: u32, data: &[u8]) {
    put_u32(out, ty);
    put_u32(out, data.len() as u32);
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(8) * 8, 0);
}

/// The miMATRIX element of one array.
fn array(name: &str, v: &Value) -> Option<Vec<u8>> {
    let mut b = Vec::new();
    let head_nd = |b: &mut Vec<u8>, class: u8, flags: u32, dims: &[usize]| {
        let mut f = Vec::new();
        put_u32(&mut f, class as u32 | flags);
        put_u32(&mut f, 0);
        element(b, MI_UINT32, &f);
        let mut d = Vec::new();
        for &n in dims {
            d.extend_from_slice(&(n as i32).to_le_bytes());
        }
        element(b, MI_INT32, &d);
        element(b, MI_INT8, name.as_bytes());
    };
    let head = |b: &mut Vec<u8>, class: u8, flags: u32, rows: usize, cols: usize| head_nd(b, class, flags, &[rows, cols]);
    let doubles = |m: &Matrix| m.data.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    match v {
        Value::Num(m) => {
            head_nd(&mut b, MX_DOUBLE, 0, &m.dims());
            element(&mut b, MI_DOUBLE, &doubles(m));
        }
        Value::Typed(t) => {
            let (mx, mi) = mx_of_class(t.class);
            head_nd(&mut b, mx, 0, &t.m.dims());
            element(&mut b, mi, &typed_bytes(t));
        }
        Value::Complex(z) => {
            head_nd(&mut b, MX_DOUBLE, FLAG_COMPLEX, &z.re.dims());
            element(&mut b, MI_DOUBLE, &doubles(&z.re));
            element(&mut b, MI_DOUBLE, &doubles(&z.im));
        }
        Value::Bool(m) => {
            head_nd(&mut b, MX_UINT8, FLAG_LOGICAL, &m.dims());
            element(&mut b, MI_UINT8, &m.data.iter().map(|&x| (x != 0.0) as u8).collect::<Vec<_>>());
        }
        Value::Time(t) => {
            let m = match t.kind {
                TimeKind::Datetime => t.local().map(|s| s / DAY + 719_529.0),
                TimeKind::Duration => t.secs.clone(),
            };
            head(&mut b, MX_DOUBLE, 0, m.rows, m.cols);
            element(&mut b, MI_DOUBLE, &doubles(&m));
        }
        Value::Str(s) | Value::Char(s) => {
            let units: Vec<u16> = s.encode_utf16().collect();
            head(&mut b, MX_CHAR, 0, if units.is_empty() { 0 } else { 1 }, units.len());
            element(&mut b, MI_UINT16, &units.iter().flat_map(|u| u.to_le_bytes()).collect::<Vec<_>>());
        }
        Value::Strs(a) => {
            head(&mut b, MX_CELL, 0, a.rows, a.cols);
            for s in &a.data {
                element(&mut b, MI_MATRIX, &array("", &Value::Str(s.clone()))?);
            }
        }
        Value::Table(t) => {
            head(&mut b, MX_STRUCT, 0, 1, 1);
            let fields: Vec<String> = t.names.iter().map(|n| identifier(n)).collect();
            let len = fields.iter().map(|f| f.len() + 1).max().unwrap_or(1).min(64);
            element(&mut b, MI_INT32, &(len as i32).to_le_bytes());
            let mut names = Vec::new();
            for f in &fields {
                let mut x = f.as_bytes().to_vec();
                x.resize(len, 0);
                names.extend(x);
            }
            element(&mut b, MI_INT8, &names);
            for c in &t.cols {
                let v = match c {
                    Column::Num(v) => Value::Num(Matrix::col_vec(v.clone())),
                    Column::Str(v) => numera_core::strings::value(v.len(), 1, v.clone()),
                    Column::Time(k, v) => numera_core::time::value(*k, Matrix::col_vec(v.clone())),
                    Column::Complex(re, im) => Column::complex_value(re, im),
                };
                element(&mut b, MI_MATRIX, &array("", &v)?);
            }
        }
        // a scalar struct of text (a table's units)
        Value::Struct(st) if st.class.is_none() && st.rows * st.cols == 1 && st.elems[0].iter().all(|v| matches!(v, Value::Str(_))) => {
            let bodies: Vec<Vec<u8>> = st.elems[0].iter().map(|v| array("", v)).collect::<Option<_>>()?;
            head(&mut b, MX_STRUCT, 0, 1, 1);
            let fields: Vec<String> = st.fields.iter().map(|n| identifier(n)).collect();
            let len = fields.iter().map(|f| f.len() + 1).max().unwrap_or(1).min(64);
            element(&mut b, MI_INT32, &(len as i32).to_le_bytes());
            let mut names = Vec::new();
            for f in &fields {
                let mut x = f.as_bytes().to_vec();
                x.resize(len, 0);
                names.extend(x);
            }
            element(&mut b, MI_INT8, &names);
            for body in bodies {
                element(&mut b, MI_MATRIX, &body);
            }
        }
        Value::Cell(cv) => {
            head_nd(&mut b, MX_CELL, 0, &cv.dims());
            for x in &cv.data {
                element(&mut b, MI_MATRIX, &array("", x)?);
            }
        }
        // a struct array: the elements in order, each with every field; an object of a user
        // class is an mxOBJECT_CLASS array, which also has the class name
        Value::Struct(st) => {
            head_nd(&mut b, if st.class.is_some() { MX_OBJECT } else { MX_STRUCT }, 0, &st.dims());
            if let Some(c) = &st.class {
                element(&mut b, MI_INT8, c.as_bytes());
            }
            let fields: Vec<String> = st.fields.iter().map(|n| identifier(n)).collect();
            let len = fields.iter().map(|f| f.len() + 1).max().unwrap_or(1).min(64);
            element(&mut b, MI_INT32, &(len as i32).to_le_bytes());
            let mut names = Vec::new();
            for f in &fields {
                let mut x = f.as_bytes().to_vec();
                x.resize(len, 0);
                names.extend(x);
            }
            element(&mut b, MI_INT8, &names);
            for e in &st.elems {
                for x in e {
                    element(&mut b, MI_MATRIX, &array("", x)?);
                }
            }
        }
        _ => return None,
    }
    Some(b)
}

/// A MATLAB name: letters, digits and underscores, starting with a letter, at most 63.
fn identifier(n: &str) -> String {
    let mut s: String = n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        s.insert(0, 'x');
    }
    s.chars().take(63).collect()
}

/// `save`: v5 (compressed), or v7.3 (HDF5) with the `-v7.3` flag.
pub fn write_vars(path: &Path, vars: &[numera_core::data::Var], flags: &[String]) -> Result<Vec<String>> {
    if flags.iter().any(|f| f == "-v7.3" || f == "-v73") {
        return write_hdf5(path, vars, true);
    }
    write_v5(path, vars)
}

/// An HDF5 file, after the MAT v7.3 header with `mat`.
pub fn write_hdf5(path: &Path, vars: &[numera_core::data::Var], mat: bool) -> Result<Vec<String>> {
    let (bytes, skipped) = crate::hdf5::write(&with_units(vars), mat);
    std::fs::write(path, bytes).map_err(|e| Error::msg(format!("cannot write \"{}\": {e}", path.display())))?;
    Ok(skipped)
}

fn write_v5(path: &Path, vars: &[numera_core::data::Var]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let text = format!("MATLAB 5.0 MAT-file, written by Numera {}", env!("CARGO_PKG_VERSION"));
    let mut head = text.into_bytes();
    head.resize(116, b' ');
    out.extend(head);
    out.extend([0u8; 8]);
    out.extend(0x0100u16.to_le_bytes());
    out.extend(b"IM");
    let mut skipped = Vec::new();
    for (name, v) in &with_units(vars) {
        let Some(body) = array(name, v) else {
            skipped.push(format!("{name} ({})", v.type_name()));
            continue;
        };
        let mut plain = Vec::new();
        element(&mut plain, MI_MATRIX, &body);
        let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&plain).and_then(|_| z.finish().map(|c| {
            put_u32(&mut out, MI_COMPRESSED);
            put_u32(&mut out, c.len() as u32);
            out.extend(c);
        }))
        .map_err(|e| Error::msg(format!("cannot compress `{name}`: {e}")))?;
    }
    std::fs::write(path, out).map_err(|e| Error::msg(format!("cannot write \"{}\": {e}", path.display())))?;
    Ok(skipped)
}

/// One variable per column (datetimes as datenums, durations in seconds).
pub fn write_table(t: &Table, path: &Path) -> Result<()> {
    let vars: Vec<(String, Value)> = t
        .names
        .iter()
        .zip(&t.cols)
        .map(|(n, c)| {
            let v = match c {
                Column::Num(v) => Value::Num(Matrix::col_vec(v.clone())),
                Column::Str(v) => numera_core::strings::value(v.len(), 1, v.clone()),
                Column::Time(k, v) => numera_core::time::value(*k, Matrix::col_vec(v.clone())),
                Column::Complex(re, im) => Column::complex_value(re, im),
            };
            (identifier(n), v)
        })
        .collect();
    let mut vars = vars;
    if let Some(u) = units_struct(t) {
        vars.push((UNITS_VAR.to_string(), u));
    }
    if let Some(p) = props_struct(t) {
        vars.push((PROPS_VAR.to_string(), p));
    }
    write_v5(path, &vars).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("numera-mat-{}-{name}", std::process::id()))
    }

    #[test]
    fn variables_round_trip() {
        let p = tmp("vars.mat");
        let vars = vec![
            ("A".to_string(), Value::Num(Matrix::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, f64::NAN]))),
            ("ok".to_string(), Value::Bool(Matrix::new(1, 2, vec![1.0, 0.0]))),
            ("s".to_string(), Value::Str("héllo".into())),
            ("names".to_string(), numera_core::strings::value(1, 2, vec!["a".into(), "".into()])),
            ("f".to_string(), Value::Func(Rc::new(numera_core::value::Function::Named("sin".into())))),
        ];
        let skipped = write_vars(&p, &vars, &[]).unwrap();
        assert_eq!(skipped, vec!["f (function_handle)"]);
        let (back, skipped) = read_vars(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert!(skipped.is_empty());
        assert_eq!(back.len(), 4);
        let Value::Num(a) = &back[0].1 else { panic!() };
        assert_eq!((a.rows, a.cols, a.data[4]), (2, 3, 5.0));
        assert!(a.data[5].is_nan());
        assert!(matches!(&back[1].1, Value::Bool(m) if m.data == vec![1.0, 0.0]));
        assert!(matches!(&back[2].1, Value::Str(s) if s == "héllo"));
        assert!(matches!(&back[3].1, Value::Strs(s) if s.data == vec!["a", ""] && s.cols == 2));
    }

    #[test]
    fn nd_arrays_and_integer_classes_round_trip() {
        let p = tmp("nd.mat");
        let vars = vec![
            ("N".to_string(), Value::Num(Matrix::nd(&[2, 3, 4], (0..24).map(f64::from).collect()))),
            ("L".to_string(), Value::Bool(Matrix::nd(&[1, 2, 2], vec![1.0, 0.0, 0.0, 1.0]))),
            ("i8".to_string(), numtype::typed(NumClass::Int8, &Matrix::row_vec(vec![-128.0, 5.0, 127.0]))),
            ("u32".to_string(), numtype::typed(NumClass::UInt32, &Matrix::nd(&[1, 1, 2], vec![4e9, 7.0]))),
            ("u64".to_string(), numtype::typed(NumClass::UInt64, &Matrix::scalar(12.0))),
            ("sg".to_string(), numtype::typed(NumClass::Single, &Matrix::row_vec(vec![0.1, 2.5]))),
        ];
        assert!(write_vars(&p, &vars, &[]).unwrap().is_empty());
        let (back, skipped) = read_vars(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(back, vars);
    }

    #[test]
    fn tables_as_structs_and_columns() {
        let t = Table::new(
            vec!["city".into(), "temp C".into(), "when".into()],
            vec![
                Column::Str(vec!["Oslo".into(), "Rome".into()]),
                Column::Num(vec![3.5, 18.0]),
                Column::Time(TimeKind::Datetime, vec![0.0, DAY]),
            ],
        )
        .unwrap();
        let p = tmp("t.mat");
        write_vars(&p, &[("T".into(), Value::Table(Rc::new(t.clone())))], &[]).unwrap();
        let back = read_table(&p).unwrap();
        assert_eq!(back.names, vec!["city", "temp_C", "when"]);
        assert_eq!(back.cols[0], t.cols[0]);
        // the file holds datenums; the properties struct turns them back into datetimes
        assert_eq!(back.cols[2], t.cols[2], "datetimes come back");
        write_table(&t, &p).unwrap();
        let back = read_table(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(back.names, vec!["city", "temp_C", "when"]);
        assert_eq!(back.cols[1], t.cols[1]);
    }

    /// A small file as MATLAB writes it (uncompressed v5 with small elements): x = [1 2 3],
    /// c = 'ab', and a sparse matrix that is skipped.
    #[test]
    fn reads_uncompressed_matlab_layout() {
        let mut f = b"MATLAB 5.0 MAT-file".to_vec();
        f.resize(116, b' ');
        f.extend([0u8; 8]);
        f.extend(0x0100u16.to_le_bytes());
        f.extend(b"IM");
        let small = |ty: u32, data: &[u8]| -> Vec<u8> {
            let mut e = ((data.len() as u32) << 16 | ty).to_le_bytes().to_vec();
            let mut d = data.to_vec();
            d.resize(4, 0);
            e.extend(d);
            e
        };
        let mat = |class: u8, rows: i32, cols: i32, name: &str, data: Vec<u8>| -> Vec<u8> {
            let mut b = Vec::new();
            element(&mut b, MI_UINT32, &[class, 0, 0, 0, 0, 0, 0, 0]);
            let mut d = rows.to_le_bytes().to_vec();
            d.extend(cols.to_le_bytes());
            element(&mut b, MI_INT32, &d);
            b.extend(small(MI_INT8, name.as_bytes()));
            b.extend(data);
            let mut out = Vec::new();
            element(&mut out, MI_MATRIX, &b);
            out
        };
        let mut xd = Vec::new();
        element(&mut xd, MI_UINT8, &[1, 2, 3]);
        f.extend(mat(MX_DOUBLE, 1, 3, "x", xd));
        f.extend(mat(MX_CHAR, 1, 2, "c", small(MI_UTF8, b"ab")));
        f.extend(mat(MX_SPARSE, 2, 2, "sp", Vec::new()));
        let p = tmp("ml.mat");
        std::fs::write(&p, &f).unwrap();
        let (vars, skipped) = read_vars(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert!(matches!(&vars[0].1, Value::Num(m) if m.data == vec![1.0, 2.0, 3.0]));
        assert!(matches!(&vars[1].1, Value::Str(s) if s == "ab"));
        assert_eq!(skipped, vec!["sp: a sparse matrix"]);
    }

    #[test]
    fn v73_files() {
        // a damaged v7.3 file gives an error, not a panic
        let p = tmp("v73.mat");
        let mut f = vec![b' '; 512];
        f.extend(b"\x89HDF\r\n\x1a\n\x00");
        std::fs::write(&p, &f).unwrap();
        let e = read_vars(&p).unwrap_err();
        assert!(e.message.contains("HDF5"), "{}", e.message);
        // save -v7.3, then load and readtable
        let t = Table::new(vec!["city".into(), "temp".into()], vec![Column::Str(vec!["Oslo".into(), "Rome".into()]), Column::Num(vec![3.5, 18.0])]).unwrap();
        let vars = vec![("T".to_string(), Value::Table(Rc::new(t.clone()))), ("x".into(), Value::scalar(2.0))];
        assert!(write_vars(&p, &vars, &["-v7.3".into()]).unwrap().is_empty());
        let bytes = std::fs::read(&p).unwrap();
        assert!(bytes.starts_with(b"MATLAB 7.3 MAT-file") && &bytes[512..516] == b"\x89HDF");
        let back = read_table(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(back.names, vec!["city", "temp"]);
        assert_eq!(back.cols, t.cols);
        // a plain .h5 without the signature
        let q = tmp("plain.h5");
        std::fs::write(&q, b"hello").unwrap();
        assert!(read_vars(&q).is_err());
        std::fs::remove_file(&q).ok();
    }
}
