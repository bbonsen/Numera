//! Parquet and Arrow IPC (Feather v2) files for Numera tables.
//!
//! `register` plugs a reader and writer per format into numera-core's `readtable` and
//! `writetable`, chosen by file extension. Numeric, boolean and decimal columns become
//! numeric table columns (nulls are NaN); text columns stay text (nulls are empty); any
//! other type (dates, timestamps, durations) is read as its text form. Tables are written
//! as Float64 and Utf8 columns.
//!
//! This uses the `arrow` and `parquet` crates rather than Polars: Polars builds, but it
//! roughly triples the dependency tree for a feature that only needs file I/O (Numera's
//! own `Table` does the sorting, grouping and joins). See ARCHITECTURE.md §7.

use arrow::array::{Array, ArrayRef, Float64Array, RecordBatch, RecordBatchReader, StringArray};
use arrow::compute::cast;
use arrow::datatypes::{DataType, Field, Schema};
use numera_core::data::{register_format, Column, FileFormat, Table};
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

/// Add Parquet and Arrow IPC support to `readtable` and `writetable`. The formats are
/// registered process-wide; the interpreter argument keeps the `register` convention of
/// the other Numera crates.
pub fn register(_it: &mut Interpreter) {
    register_format(FileFormat { extensions: &["parquet", "pq"], read: read_parquet, write: write_parquet });
    register_format(FileFormat { extensions: &["arrow", "feather", "ipc", "arrows"], read: read_ipc, write: write_ipc });
}

fn io_err(what: &str, e: impl std::fmt::Display) -> Error {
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
    let reader = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(open(path)?)
        .map_err(|e| io_err("not a readable Parquet file", e))?
        .build()
        .map_err(|e| io_err("cannot read the Parquet file", e))?;
    let schema = reader.schema();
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
    // text, and the text form of everything else (dates, times, durations…)
    let _ = is_text(ty);
    let mut out = Vec::new();
    for a in parts {
        let s = cast(a, &DataType::Utf8).map_err(unsupported)?;
        let s = s.as_any().downcast_ref::<StringArray>().expect("cast to Utf8");
        out.extend((0..s.len()).map(|i| if s.is_null(i) { String::new() } else { s.value(i).to_string() }));
    }
    Ok(Column::Str(out))
}

fn from_batches(schema: &Schema, batches: &[RecordBatch]) -> Result<Table> {
    let mut names = Vec::new();
    let mut cols = Vec::new();
    for (k, f) in schema.fields().iter().enumerate() {
        let parts: Vec<&ArrayRef> = batches.iter().map(|b| b.column(k)).collect();
        names.push(f.name().clone());
        cols.push(column(f.name(), f.data_type(), &parts)?);
    }
    Table::new(names, cols)
}

fn to_batch(t: &Table) -> Result<RecordBatch> {
    let mut fields = Vec::new();
    let mut arrays: Vec<ArrayRef> = Vec::new();
    for (name, c) in t.names.iter().zip(&t.cols) {
        match c {
            Column::Num(v) => {
                fields.push(Field::new(name, DataType::Float64, false));
                arrays.push(Arc::new(Float64Array::from(v.clone())));
            }
            Column::Str(v) => {
                fields.push(Field::new(name, DataType::Utf8, false));
                arrays.push(Arc::new(StringArray::from(v.clone())));
            }
        }
    }
    let schema = Arc::new(Schema::new(fields));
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
        let Column::Str(d) = &t.cols[2] else { panic!() };
        assert!(d[1].starts_with("1970-01-02"), "{d:?}");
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
}
