//! Categorical and calendar-duration columns through files: Parquet and Arrow (dictionary
//! columns, ordered when ordinal), MAT (writetable, save in v5 and v7.3) and CSV (text, made
//! categorical again with convertvars).

use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn run(it: &mut Interpreter, src: &str) -> String {
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}\n{err:?}\n{out}");
    out
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera-cats-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn path(d: &std::path::Path, file: &str) -> String {
    d.join(file).display().to_string().replace('\\', "/")
}

/// An ordinal column with an unused category and an undefined value, a plain categorical
/// column and a calendar-duration column.
const T: &str = r#"T = table("size", categorical(["M"; "S"; "M"; ""], ["S" "M" "L"], "Ordinal", true), "c", categorical(["a"; "b"; "a"; "b"]), "len", [calmonths(1); caldays(2); calendarDuration(1, 0, 0, 2, 0, 0.5); -calweeks(1)]);"#;

const CHECK: &str = r#"disp(class(B.size)); disp(strjoin(string(categories(B.size))', ",")); disp(isordinal(B.size)); disp(isundefined(B.size)');
disp(isordinal(B.c)); disp(strjoin(string(categories(B.c))', ",")); disp(class(B.len)); disp(isequal(B.len, T.len))"#;

const EXPECTED: &str = "categorical\nS,M,L\n1\n   0   0   0   1\n0\na,b\ncalendarDuration\n1\n";

#[test]
fn table_files_keep_categories_and_calendar_durations() {
    let d = temp_dir("tables");
    for ext in ["parquet", "arrow", "mat"] {
        let mut it = interp();
        let p = path(&d, &format!("t.{ext}"));
        run(&mut it, &format!("{T}\nwritetable(T, \"{p}\"); B = readtable(\"{p}\");"));
        assert_eq!(run(&mut it, CHECK), EXPECTED, "{ext}");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn save_and_load_keep_categoricals() {
    let d = temp_dir("save");
    for flag in ["", ", \"-v7.3\""] {
        let mut it = interp();
        let p = path(&d, "v.mat");
        run(&mut it, &format!("{T}\nk = categorical([\"x\" \"y\"; \"\" \"x\"], [\"y\" \"x\"], \"Ordinal\", true); one = categorical(\"p\");\nsave(\"{p}\", \"T\", \"k\", \"one\"{flag}); S = T; clear T k one; load(\"{p}\"); B = T; T = S;"));
        assert_eq!(run(&mut it, CHECK), EXPECTED, "save{flag}");
        assert_eq!(run(&mut it, "disp(class(k)); disp(size(k)); disp(isordinal(k)); disp(isundefined(k)); disp(strjoin(string(categories(k))', \",\")); disp(string(one))"), "categorical\n   2   2\n1\n   0   0\n   1   0\ny,x\n\"p\"\n", "save{flag}");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn csv_gives_text_and_convertvars_makes_it_categorical() {
    let d = temp_dir("csv");
    let mut it = interp();
    let p = path(&d, "t.csv");
    run(&mut it, &format!("{T}\nwritetable(T, \"{p}\"); B = readtable(\"{p}\");"));
    assert_eq!(run(&mut it, "disp(class(B.size)); disp(class(B.len))"), "string\nstring\n");
    run(&mut it, "B = convertvars(B, \"size\", @(x) categorical(x, [\"S\" \"M\" \"L\"], \"Ordinal\", true)); B = convertvars(B, \"c\", \"categorical\"); B = convertvars(B, \"len\", \"calendarDuration\");");
    assert_eq!(run(&mut it, CHECK), EXPECTED);
    std::fs::remove_dir_all(&d).ok();
}

/// A Parquet file of dictionary-encoded text without Numera's metadata, as pandas and
/// Polars write categoricals: the values are categorical, an ordered dictionary is ordinal.
#[test]
fn foreign_dictionary_columns_read_as_categorical() {
    use arrow::array::{DictionaryArray, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Int32Type, Schema};
    use std::sync::Arc;
    let d = temp_dir("foreign");
    let file = d.join("dict.parquet");
    let keys = Int32Array::from(vec![Some(1), Some(0), None, Some(1)]);
    let dict = DictionaryArray::<Int32Type>::try_new(keys, Arc::new(StringArray::from(vec!["low", "high", "unused"]))).unwrap();
    let schema = Arc::new(Schema::new(vec![Field::new_dictionary("level", DataType::Int32, DataType::Utf8, true).with_dict_is_ordered(true)]));
    let batch = arrow::array::RecordBatch::try_new(schema.clone(), vec![Arc::new(dict)]).unwrap();
    let mut w = parquet::arrow::ArrowWriter::try_new(std::fs::File::create(&file).unwrap(), schema, None).unwrap();
    w.write(&batch).unwrap();
    w.close().unwrap();
    let mut it = interp();
    let p = file.display().to_string().replace('\\', "/");
    let out = run(&mut it, &format!("B = readtable(\"{p}\"); disp(class(B.level)); disp(isundefined(B.level)'); disp(string(B.level(1)))"));
    assert_eq!(out, "categorical\n   0   0   1   0\n\"high\"\n");
    // the Parquet reader rebuilds the dictionary in the order values appear, so a file
    // written elsewhere gives the categories that occur, in that order; the ordered flag stays
    let cats = run(&mut it, "disp(strjoin(string(categories(B.level))', \",\")); disp(isordinal(B.level))");
    assert_eq!(cats, "high,low\n1\n");
    std::fs::remove_dir_all(&d).ok();
}
