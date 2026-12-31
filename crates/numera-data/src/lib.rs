//! Parquet and Arrow IPC (Feather v2) files for Numera tables.
//!
//! `register` plugs a reader and writer per format into numera-core's `readtable` and
//! `writetable`, chosen by file extension. Numeric, boolean and decimal columns become
//! numeric table columns (nulls are NaN); text columns stay text (nulls are empty);
//! dates and timestamps become datetime columns (time zones are converted to UTC), durations
//! and times of day duration columns (nulls are NaT/NaN); any other type is read as its
//! text form. Tables are written as Float64, Utf8, Timestamp(µs) and Duration(µs) columns.
//!
//! This uses the `arrow` and `parquet` crates rather than Polars: Polars builds, but it
//! roughly triples the dependency tree for a feature that only needs file I/O (Numera's
//! own `Table` does the sorting, grouping and joins). See ARCHITECTURE.md §7.

use arrow::array::{Array, ArrayRef, DurationMicrosecondArray, Float64Array, Int64Array, RecordBatch, StringArray, TimestampMicrosecondArray};
use arrow::datatypes::TimeUnit;
use numera_core::time::TimeKind;
use arrow::compute::cast;
use arrow::datatypes::{DataType, Field, Schema};
use numera_core::data::{no_options, register_format, register_var_format, Column, FileFormat, Table, VarFormat};

pub mod geojson;
pub mod georaster;
pub mod lazy;
pub mod lazytable;
pub mod hdf5;
pub mod images;
mod gif_anim;
pub mod json;
pub mod mat;
pub mod xlsx;
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

/// Add Parquet and Arrow IPC support to `readtable` and `writetable`. The formats are
/// registered process-wide; the interpreter argument keeps the `register` convention of
/// the other Numera crates.
pub fn register(it: &mut Interpreter) {
    images::register(it);
    numera_core::plot::export::set_gif_encoder(gif_anim::encode);
    geojson::register(it);
    georaster::register(it);
    lazy::register(it);
    lazytable::register(it);
    json::register(it);
    // map tiles (addCustomBasemap) are decoded here, where the image formats are
    numera_core::plot::geo::tiles::set_decoder(|p| {
        let img = image::open(p).ok()?.to_rgba8();
        Some((img.width(), img.height(), img.into_raw()))
    });
    register_format(FileFormat { extensions: &["parquet", "pq"], read: |p, o| no_options(o).and_then(|_| read_parquet(p)), write: write_parquet });
    register_format(FileFormat { extensions: &["arrow", "feather", "ipc", "arrows"], read: |p, o| no_options(o).and_then(|_| read_ipc(p)), write: write_ipc });
    register_format(FileFormat { extensions: &["xlsx"], read: xlsx::read, write: xlsx::write });
    register_format(FileFormat { extensions: &["mat"], read: |p, o| no_options(o).and_then(|_| mat::read_table(p)), write: mat::write_table });
    register_var_format(VarFormat { extensions: &["mat"], read: mat::read_vars, write: mat::write_vars });
    register_var_format(VarFormat { extensions: &["h5", "hdf5", "he5"], read: mat::read_vars, write: |p, v, _| mat::write_hdf5(p, v, false) });
}

pub(crate) fn io_err(what: &str, e: impl std::fmt::Display) -> Error {
    Error::msg(format!("{what}: {e}"))
}

fn open(path: &Path) -> Result<File> {
    File::open(path).map_err(|e| {
        Error::msg(format!("cannot read \"{}\": {e}", path.display())).hint(format!(
            "paths are relative to the working directory ({})",
            std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default()
        ))
    })
}

fn create(path: &Path) -> Result<File> {
    File::create(path).map_err(|e| Error::msg(format!("cannot write \"{}\": {e}", path.display())))
}

pub fn read_parquet(path: &Path) -> Result<Table> {
    let builder = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(open(path)?).map_err(|e| io_err("not a readable Parquet file", e))?;
    // the builder's schema has the schema metadata; the reader's does not
    let schema = builder.schema().clone();
    let reader = builder.build().map_err(|e| io_err("cannot read the Parquet file", e))?;
    let batches = reader.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| io_err("cannot read the Parquet file", e))?;
    from_batches(&schema, &batches)
}

pub fn read_ipc(path: &Path) -> Result<Table> {
    let file = open(path)?;
    // the file format (Feather v2) first, then the streaming format
    match arrow::ipc::reader::FileReader::try_new(file, None) {
        Ok(r) => {
            let schema = r.schema();
            let batches = r.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| io_err("cannot read the Arrow file", e))?;
            from_batches(&schema, &batches)
        }
        Err(file_err) => {
            let r = arrow::ipc::reader::StreamReader::try_new(open(path)?, None)
                .map_err(|_| io_err("not an Arrow IPC file", file_err))?;
            let schema = r.schema();
            let batches = r.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| io_err("cannot read the Arrow stream", e))?;
            from_batches(&schema, &batches)
        }
    }
}

pub fn write_parquet(t: &Table, path: &Path) -> Result<()> {
    let batch = to_batch(t)?;
    let props = parquet::file::properties::WriterProperties::builder()
        .set_compression(parquet::basic::Compression::ZSTD(Default::default()))
        .build();
    let mut w = parquet::arrow::ArrowWriter::try_new(create(path)?, batch.schema(), Some(props)).map_err(|e| io_err("cannot write Parquet", e))?;
    w.write(&batch).map_err(|e| io_err("cannot write Parquet", e))?;
    w.close().map_err(|e| io_err("cannot write Parquet", e))?;
    Ok(())
}

/// A table file written a chunk at a time (`writetable` of a lazy table): CSV (or TSV),
/// Parquet or Arrow IPC. The first chunk sets the columns; later chunks add rows.
pub enum ChunkWriter {
    Csv { out: std::io::BufWriter<File>, delim: char, started: bool },
    Parquet(Option<Box<parquet::arrow::ArrowWriter<File>>>, std::path::PathBuf),
    Ipc(Option<Box<arrow::ipc::writer::FileWriter<File>>>, std::path::PathBuf),
}

impl ChunkWriter {
    /// A writer for `path`, by its extension; None for formats that are written whole.
    pub fn for_path(path: &Path, delim: Option<char>) -> Result<Option<ChunkWriter>> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        Ok(Some(match ext.as_str() {
            "parquet" => ChunkWriter::Parquet(None, path.to_path_buf()),
            "arrow" | "feather" | "ipc" => ChunkWriter::Ipc(None, path.to_path_buf()),
            "xlsx" | "mat" => return Ok(None),
            e => ChunkWriter::Csv { out: std::io::BufWriter::new(create(path)?), delim: delim.unwrap_or(if e == "tsv" { '\t' } else { ',' }), started: false },
        }))
    }

    pub fn write(&mut self, t: &Table) -> Result<()> {
        use std::io::Write;
        match self {
            ChunkWriter::Csv { out, delim, started } => {
                let text = numera_core::data::csv::write(t, *delim);
                // the header once, from the first chunk
                let body = if *started { text.split_once('\n').map_or("", |(_, b)| b) } else { &text };
                *started = true;
                out.write_all(body.as_bytes()).map_err(|e| io_err("cannot write the file", e))?;
                if !body.is_empty() && !body.ends_with('\n') {
                    out.write_all(b"\n").map_err(|e| io_err("cannot write the file", e))?;
                }
            }
            ChunkWriter::Parquet(w, path) => {
                let batch = to_batch(t)?;
                if w.is_none() {
                    let props = parquet::file::properties::WriterProperties::builder().set_compression(parquet::basic::Compression::ZSTD(Default::default())).build();
                    *w = Some(Box::new(parquet::arrow::ArrowWriter::try_new(create(path)?, batch.schema(), Some(props)).map_err(|e| io_err("cannot write Parquet", e))?));
                }
                w.as_mut().expect("just made").write(&batch).map_err(|e| io_err("cannot write Parquet (do all chunks have the same column types?)", e))?;
            }
            ChunkWriter::Ipc(w, path) => {
                let batch = to_batch(t)?;
                if w.is_none() {
                    *w = Some(Box::new(arrow::ipc::writer::FileWriter::try_new(create(path)?, &batch.schema()).map_err(|e| io_err("cannot write Arrow", e))?));
                }
                w.as_mut().expect("just made").write(&batch).map_err(|e| io_err("cannot write Arrow (do all chunks have the same column types?)", e))?;
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        use std::io::Write;
        match self {
            ChunkWriter::Csv { mut out, .. } => out.flush().map_err(|e| io_err("cannot write the file", e)),
            ChunkWriter::Parquet(Some(w), _) => w.close().map(|_| ()).map_err(|e| io_err("cannot write Parquet", e)),
            ChunkWriter::Ipc(Some(mut w), _) => w.finish().map_err(|e| io_err("cannot write Arrow", e)),
            _ => Ok(()),
        }
    }
}

pub fn write_ipc(t: &Table, path: &Path) -> Result<()> {
    let batch = to_batch(t)?;
    let mut w = arrow::ipc::writer::FileWriter::try_new(create(path)?, &batch.schema()).map_err(|e| io_err("cannot write Arrow", e))?;
    w.write(&batch).map_err(|e| io_err("cannot write Arrow", e))?;
    w.finish().map_err(|e| io_err("cannot write Arrow", e))?;
    Ok(())
}

fn is_numeric(t: &DataType) -> bool {
    t.is_numeric() || matches!(t, DataType::Boolean | DataType::Null)
}

fn is_text(t: &DataType) -> bool {
    match t {
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => true,
        DataType::Dictionary(_, v) => is_text(v),
        _ => false,
    }
}

/// One table column from the column's arrays across all record batches.
fn column(name: &str, ty: &DataType, parts: &[&ArrayRef]) -> Result<Column> {
    let unsupported = |e: arrow::error::ArrowError| {
        Error::msg(format!("column `{name}` has type {ty}, which Numera cannot read ({e})")).hint("Numera tables hold numbers and text")
    };
    if is_numeric(ty) || matches!(ty, DataType::Dictionary(_, v) if is_numeric(v)) {
        let mut out = Vec::new();
        for a in parts {
            let f = cast(a, &DataType::Float64).map_err(unsupported)?;
            let f = f.as_any().downcast_ref::<Float64Array>().expect("cast to Float64");
            out.extend((0..f.len()).map(|i| if f.is_null(i) { f64::NAN } else { f.value(i) }));
        }
        return Ok(Column::Num(out));
    }
    // dates and times: the raw integer in the type's unit, scaled to seconds
    let per_sec = |u: &TimeUnit| match u {
        TimeUnit::Second => 1.0,
        TimeUnit::Millisecond => 1e3,
        TimeUnit::Microsecond => 1e6,
        TimeUnit::Nanosecond => 1e9,
    };
    let time = match ty {
        DataType::Date32 => Some((TimeKind::Datetime, 1.0 / 86_400.0)),
        DataType::Date64 => Some((TimeKind::Datetime, 1e3)),
        DataType::Timestamp(u, _) => Some((TimeKind::Datetime, per_sec(u))),
        DataType::Duration(u) | DataType::Time32(u) | DataType::Time64(u) => Some((TimeKind::Duration, per_sec(u))),
        _ => None,
    };
    if let Some((kind, per)) = time {
        let mut out = Vec::new();
        for a in parts {
            let i = cast(a, &DataType::Int64).map_err(unsupported)?;
            let i = i.as_any().downcast_ref::<Int64Array>().expect("cast to Int64");
            out.extend((0..i.len()).map(|k| if i.is_null(k) { f64::NAN } else { i.value(k) as f64 / per }));
        }
        return Ok(Column::Time(kind, out));
    }
    // text, and the text form of everything else
    let _ = is_text(ty);
    let mut out = Vec::new();
    for a in parts {
        let s = cast(a, &DataType::Utf8).map_err(unsupported)?;
        let s = s.as_any().downcast_ref::<StringArray>().expect("cast to Utf8");
        out.extend((0..s.len()).map(|i| if s.is_null(i) { String::new() } else { s.value(i).to_string() }));
    }
    // complex values are written as text (3+4i)
    Ok(numera_core::data::csv::complex_text_column(out.iter().map(String::as_str)).unwrap_or(Column::Str(out)))
}

pub(crate) fn from_batches(schema: &Schema, batches: &[RecordBatch]) -> Result<Table> {
    let mut names = Vec::new();
    let mut cols = Vec::new();
    for (k, f) in schema.fields().iter().enumerate() {
        let parts: Vec<&ArrayRef> = batches.iter().map(|b| b.column(k)).collect();
        names.push(f.name().clone());
        cols.push(column(f.name(), f.data_type(), &parts)?);
    }
    let mut t = Table::new(names, cols)?;
    for (k, f) in schema.fields().iter().enumerate() {
        // a numeric column's unit and any column's description, from the field metadata
        if let (Some(u), Column::Num(_)) = (f.metadata().get(UNIT_KEY), &t.cols[k]) {
            match numera_core::units::Unit::parse(u.trim()) {
                Ok(u) if !u.is_none() => {
                    t.units.insert(f.name().clone(), u);
                }
                _ => {}
            }
        }
        if let Some(d) = f.metadata().get(DESCRIPTION_KEY).filter(|d| !d.is_empty()) {
            t.descriptions.insert(f.name().clone(), d.clone());
        }
        // a timestamp with a zone holds UTC instants: the table keeps clock times in the zone
        if let (DataType::Timestamp(_, Some(tz)), Column::Time(_, v)) = (f.data_type(), &mut t.cols[k]) {
            if let Ok(z) = numera_core::tz::zone(tz) {
                v.iter_mut().filter(|x| x.is_finite()).for_each(|x| *x = z.to_local(*x));
                t.zones.insert(f.name().clone(), z);
            }
        }
    }
    for (k, f) in schema.fields().iter().enumerate() {
        if f.metadata().get(CALENDAR_DURATION_KEY).is_some_and(|v| v == "true") && matches!(t.cols[k], Column::Str(_)) {
            t.caldurs.insert(f.name().clone());
        }
    }
    // categorical columns: dictionary-encoded text (pandas' and Polars' categoricals) or a
    // column Numera wrote with its categories; ordered dictionaries are ordinal
    for (k, f) in schema.fields().iter().enumerate() {
        let dict_text = matches!(f.data_type(), DataType::Dictionary(_, v) if is_text(v));
        let listed = f.metadata().get(CATEGORIES_KEY).and_then(|s| crate::json::parse(s).ok()).map(|j| crate::json::to_value(&j));
        let Column::Str(v) = &t.cols[k] else { continue };
        if !dict_text && listed.is_none() {
            continue;
        }
        let mut names: Vec<String> = match listed {
            Some(numera_core::value::Value::Strs(a)) => a.data.clone(),
            Some(numera_core::value::Value::Str(s)) => vec![s],
            Some(numera_core::value::Value::Cell(c)) => c.data.iter().filter_map(|x| x.text().map(String::from)).collect(),
            _ => Vec::new(),
        };
        if names.is_empty() {
            // the dictionaries' values, in order, across the batches
            for b in batches {
                if let Some(d) = arrow::array::AsArray::as_any_dictionary_opt(b.column(k)) {
                    if let Ok(vals) = cast(d.values(), &DataType::Utf8) {
                        let vals = vals.as_any().downcast_ref::<StringArray>().expect("cast to Utf8");
                        names.extend((0..vals.len()).filter(|&i| !vals.is_null(i)).map(|i| vals.value(i).to_string()).filter(|n| !n.is_empty()));
                    }
                }
            }
        }
        // values outside the list (a file written elsewhere) become categories too
        names.extend(v.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>());
        let mut unique: Vec<String> = Vec::new();
        for n in names {
            if !unique.contains(&n) {
                unique.push(n);
            }
        }
        let ordinal = f.dict_is_ordered() == Some(true);
        t.categories.insert(f.name().clone(), std::rc::Rc::new(numera_core::data::categorical::Cats { names: unique, ordinal }));
    }
    let meta = schema.metadata();
    if let Some(d) = meta.get(TABLE_DESCRIPTION_KEY) {
        t.description = d.clone();
    }
    if let Some(n) = meta.get(ROW_NAMES_KEY) {
        if let Some(k) = t.names.iter().position(|c| c == n) {
            t.cols.swap(0, k);
            t.names.swap(0, k);
            t = numera_core::data::reshape::first_column_as_row_names(t)?;
        }
    }
    let json = |key: &str| meta.get(key).and_then(|s| crate::json::parse(s).ok()).map(|j| crate::json::to_value(&j));
    // JSON text arrays read back as a cell of text (or a string array)
    let dims: Option<Vec<String>> = match json(DIM_NAMES_KEY) {
        Some(numera_core::value::Value::Strs(d)) => Some(d.data.clone()),
        Some(numera_core::value::Value::Cell(c)) => c.data.iter().map(|v| v.text().map(String::from)).collect(),
        _ => None,
    };
    if let Some(mut d) = dims.filter(|d| d.len() == 2) {
        // a timetable's: its first name is the row times' column, read as a variable
        if meta.contains_key(ROW_TIMES_KEY) {
            d[0] = "Row".into();
        }
        t.dim_names = if d == ["Row", "Variables"] { Vec::new() } else { d };
    }
    if let Some(v) = json(USER_DATA_KEY) {
        t.user_data = Some(Box::new(v));
    }
    Ok(t)
}

/// The field metadata key that holds a column's unit in Parquet and Arrow files.
pub const UNIT_KEY: &str = "unit";
/// The field metadata key of a column's description.
pub const DESCRIPTION_KEY: &str = "description";
/// Schema metadata: the name of the column of row names (`T.Properties.RowNames`).
pub const ROW_NAMES_KEY: &str = "numera.row_names";
/// The field metadata key of a categorical column's categories, as a JSON array of texts, in
/// order (the dictionary may leave out unused ones).
pub const CATEGORIES_KEY: &str = "numera.categories";
/// The field metadata key that marks a text column of calendar durations (`1y 2mo 3d`).
pub const CALENDAR_DURATION_KEY: &str = "numera.calendar_duration";
/// Schema metadata: the table's description.
pub const TABLE_DESCRIPTION_KEY: &str = "numera.description";
/// Schema metadata: `DimensionNames`, as a JSON array of two texts.
pub const DIM_NAMES_KEY: &str = "numera.dimension_names";
/// Schema metadata: `UserData`, as JSON (left out when it has no JSON form).
pub const USER_DATA_KEY: &str = "numera.user_data";
/// Schema metadata: the name of a timetable's row times, its first column. Reading gives a
/// table, as MATLAB's parquetread does; `parquetread(f, "OutputType", "auto")` and
/// `readtimetable` use it.
pub const ROW_TIMES_KEY: &str = "numera.row_times";

/// The row times a Parquet or Arrow file was written with (a timetable's), if any; only the
/// schema is read.
pub fn stored_row_times(path: &Path) -> Option<String> {
    let schema = if lazy::is_parquet(path) {
        parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(open(path).ok()?).ok()?.schema().clone()
    } else {
        match arrow::ipc::reader::FileReader::try_new(open(path).ok()?, None) {
            Ok(r) => r.schema(),
            Err(_) => arrow::ipc::reader::StreamReader::try_new(open(path).ok()?, None).ok()?.schema(),
        }
    };
    schema.metadata().get(ROW_TIMES_KEY).cloned()
}

fn to_batch(t: &Table) -> Result<RecordBatch> {
    use std::collections::HashMap;
    let mut meta = HashMap::new();
    // row names as a first text column, named in the schema metadata
    let with_rows;
    let t = if t.row_names.is_empty() {
        t
    } else {
        meta.insert(ROW_NAMES_KEY.to_string(), numera_core::data::reshape::row_dim_name(t));
        with_rows = numera_core::data::reshape::row_names_as_column(t);
        &with_rows
    };
    if !t.description.is_empty() {
        meta.insert(TABLE_DESCRIPTION_KEY.to_string(), t.description.clone());
    }
    if t.row_times {
        meta.insert(ROW_TIMES_KEY.to_string(), t.names[0].clone());
    }
    if t.dim_names.len() == 2 {
        meta.insert(DIM_NAMES_KEY.to_string(), crate::json::encode(&numera_core::strings::value(1, 2, t.dim_names.clone()), false, true)?);
    }
    if let Some(Ok(j)) = t.user_data.as_deref().map(|v| crate::json::encode(v, false, true)) {
        meta.insert(USER_DATA_KEY.to_string(), j);
    }
    let mut fields = Vec::new();
    let mut arrays: Vec<ArrayRef> = Vec::new();
    for (name, c) in t.names.iter().zip(&t.cols) {
        let mut fm = HashMap::new();
        if let Some(d) = t.descriptions.get(name) {
            fm.insert(DESCRIPTION_KEY.to_string(), d.clone());
        }
        match c {
            Column::Num(v) => {
                if let Some(u) = t.unit(name) {
                    fm.insert(UNIT_KEY.to_string(), u.text());
                }
                fields.push(Field::new(name, DataType::Float64, false));
                arrays.push(Arc::new(Float64Array::from(v.clone())));
            }
            Column::Str(v) if t.categories.contains_key(name) => {
                // a categorical column: a dictionary column of all its categories (undefined is
                // null), ordered when ordinal; the categories are also in the field metadata,
                // so a reader keeps unused ones and their order
                let cats = &t.categories[name];
                let keys: Vec<Option<i32>> = v.iter().map(|s| cats.names.iter().position(|n| n == s).map(|k| k as i32)).collect();
                let dict = arrow::array::DictionaryArray::<arrow::datatypes::Int32Type>::try_new(arrow::array::Int32Array::from(keys), Arc::new(StringArray::from(cats.names.clone())))
                    .map_err(|e| io_err("cannot build a categorical column", e))?;
                fm.insert(CATEGORIES_KEY.to_string(), crate::json::encode(&numera_core::strings::value(1, cats.names.len(), cats.names.clone()), false, true)?);
                fields.push(Field::new_dictionary(name, DataType::Int32, DataType::Utf8, true).with_dict_is_ordered(cats.ordinal));
                arrays.push(Arc::new(dict));
            }
            Column::Str(v) => {
                if t.caldurs.contains(name) {
                    fm.insert(CALENDAR_DURATION_KEY.to_string(), "true".to_string());
                }
                // a missing string is written as null
                let any_missing = v.iter().any(|s| numera_core::strings::is_missing(s));
                fields.push(Field::new(name, DataType::Utf8, any_missing));
                arrays.push(Arc::new(StringArray::from(v.iter().map(|s| (!numera_core::strings::is_missing(s)).then_some(s.as_str())).collect::<Vec<_>>())));
            }
            // Arrow has no complex type: complex cells are written as text, 3+4i
            Column::Complex(re, im) => {
                let text: Vec<String> = re.iter().zip(im).map(|(a, b)| numera_core::data::csv::complex_csv(*a, *b)).collect();
                fields.push(Field::new(name, DataType::Utf8, false));
                arrays.push(Arc::new(StringArray::from(text)));
            }
            Column::Time(k, v) => {
                // a zoned column: UTC instants with the zone, as Arrow defines it
                let zone = t.zones.get(name).filter(|_| *k == TimeKind::Datetime);
                let us: Vec<Option<i64>> = v.iter().map(|&s| s.is_finite().then(|| (zone.map_or(s, |z| z.to_utc(s)) * 1e6).round() as i64)).collect();
                match k {
                    TimeKind::Datetime => {
                        let tz: Option<Arc<str>> = zone.map(|z| z.name.as_str().into());
                        fields.push(Field::new(name, DataType::Timestamp(TimeUnit::Microsecond, tz.clone()), true));
                        arrays.push(Arc::new(TimestampMicrosecondArray::from(us).with_timezone_opt(tz)));
                    }
                    TimeKind::Duration => {
                        fields.push(Field::new(name, DataType::Duration(TimeUnit::Microsecond), true));
                        arrays.push(Arc::new(DurationMicrosecondArray::from(us)));
                    }
                }
            }
        }
        let f = fields.pop().expect("just pushed");
        fields.push(if fm.is_empty() { f } else { f.with_metadata(fm) });
    }
    let schema = Arc::new(Schema::new_with_metadata(fields, meta));
    if arrays.is_empty() {
        return Ok(RecordBatch::new_empty(schema));
    }
    RecordBatch::try_new(schema, arrays).map_err(|e| io_err("cannot build the Arrow data", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{BooleanArray, Int64Array, TimestampMillisecondArray};

    fn sample() -> Table {
        Table::new(
            vec!["city".into(), "temp".into()],
            vec![Column::Str(vec!["Oslo".into(), "Rome".into(), "".into()]), Column::Num(vec![3.5, 18.0, f64::NAN])],
        )
        .unwrap()
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("numera_data_{}_{name}", std::process::id()))
    }

    #[test]
    fn parquet_and_ipc_round_trip() {
        let t = sample();
        for (name, w, r) in [
            ("t.parquet", write_parquet as fn(&Table, &Path) -> Result<()>, read_parquet as fn(&Path) -> Result<Table>),
            ("t.arrow", write_ipc, read_ipc),
        ] {
            let p = tmp(name);
            w(&t, &p).unwrap();
            let back = r(&p).unwrap();
            std::fs::remove_file(&p).ok();
            assert_eq!(back.names, t.names);
            assert_eq!(back.cols[0], t.cols[0]);
            let (Column::Num(a), Column::Num(b)) = (&back.cols[1], &t.cols[1]) else { panic!("numeric") };
            assert_eq!(a[..2], b[..2]);
            assert!(a[2].is_nan());
        }
    }

    #[test]
    fn reads_other_arrow_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("n", DataType::Int64, true),
            Field::new("ok", DataType::Boolean, false),
            Field::new("t", DataType::Timestamp(arrow::datatypes::TimeUnit::Millisecond, None), false),
        ]));
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(Int64Array::from(vec![Some(1), None])),
                Arc::new(BooleanArray::from(vec![true, false])),
                Arc::new(TimestampMillisecondArray::from(vec![0, 86_400_000])),
            ],
        )
        .unwrap();
        let p = tmp("types.parquet");
        let mut w = parquet::arrow::ArrowWriter::try_new(File::create(&p).unwrap(), schema, None).unwrap();
        w.write(&batch).unwrap();
        w.close().unwrap();
        let t = read_parquet(&p).unwrap();
        std::fs::remove_file(&p).ok();
        let Column::Num(n) = &t.cols[0] else { panic!() };
        assert_eq!(n[0], 1.0);
        assert!(n[1].is_nan());
        assert_eq!(t.cols[1], Column::Num(vec![1.0, 0.0]));
        assert_eq!(t.cols[2], Column::Time(TimeKind::Datetime, vec![0.0, 86_400.0]));
    }

    #[test]
    fn dates_and_durations_round_trip() {
        let t = Table::new(
            vec!["when".into(), "took".into()],
            vec![Column::Time(TimeKind::Datetime, vec![1.7e9, f64::NAN]), Column::Time(TimeKind::Duration, vec![90.5, 3600.0])],
        )
        .unwrap();
        for ext in ["parquet", "arrow"] {
            let p = tmp(&format!("times.{ext}"));
            if ext == "parquet" { write_parquet(&t, &p).unwrap() } else { write_ipc(&t, &p).unwrap() }
            let back = if ext == "parquet" { read_parquet(&p).unwrap() } else { read_ipc(&p).unwrap() };
            std::fs::remove_file(&p).ok();
            let Column::Time(TimeKind::Datetime, w) = &back.cols[0] else { panic!("{:?}", back.cols[0]) };
            assert!(w[0] == 1.7e9 && w[1].is_nan());
            assert_eq!(back.cols[1], t.cols[1]);
        }
    }

    #[test]
    fn readtable_uses_the_registered_formats() {
        let mut it = Interpreter::new();
        register(&mut it);
        let p = tmp("lang.parquet");
        let ps = p.display().to_string().replace('\\', "/");
        let (out, err) = it.run(&format!(
            "T = table(\"name\", [\"a\" \"b\"], \"x\", [1 2]); writetable(T, \"{ps}\"); U = readtable(\"{ps}\"); disp(U.x'); disp(U.name')"
        ));
        std::fs::remove_file(&p).ok();
        assert!(err.is_none(), "{err:?}");
        assert!(out.contains("1   2") && out.contains("\"a\""), "{out}");
    }

    #[test]
    fn excel_mat_save_and_load_from_the_language() {
        let mut it = Interpreter::new();
        register(&mut it);
        let x = tmp("lang.xlsx").display().to_string().replace('\\', "/");
        let m = tmp("lang.mat").display().to_string().replace('\\', "/");
        let (out, err) = it.run(&format!(
            "T = table(\"name\", [\"a\" \"b\"], \"x\", [1 2], \"t\", datetime(2024, 3, 1:2)); writetable(T, \"{x}\");\n\
             U = readtable(\"{x}\", \"Sheet\", 1); disp(U.t(2)); disp(class(U.name))\n\
             A = [8 1 6; 3 5 7; 4 9 2]; s = \"hi\"; save(\"{m}\", \"A\", \"s\", \"T\"); clear; load(\"{m}\"); disp(A(2, 3)); disp(s); disp(width(T))\n\
             B = load(\"{m}\", \"A\"); disp(all(A(:) == B(:)))"
        ));
        assert!(err.is_none(), "{err:?}\n{out}");
        assert_eq!(out, "2024-03-02\nstring\n7\nhi\n3\n1\n");
        let (_, err) = it.run(&format!("f = @sin; save(\"{m}\", \"f\")"));
        assert!(err.unwrap().message.contains("cannot save f (function_handle)"));
        let (_, err) = it.run(&format!("load(\"{m}\", \"nope\")"));
        assert!(err.unwrap().message.contains("no variable `nope`"));
        let (_, err) = it.run("save(\"x.txt\")");
        assert!(err.unwrap().hint.unwrap().contains("data.mat"));
        std::fs::remove_file(tmp("lang.xlsx")).ok();
        std::fs::remove_file(tmp("lang.mat")).ok();
    }
}
