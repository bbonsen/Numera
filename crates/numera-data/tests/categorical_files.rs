//! Categorical and calendar-duration columns through files: Parquet and Arrow (dictionary
//! columns, ordered when ordinal), MAT (writetable, save in v5 and v7.3), Excel (text, with the
//! types on a hidden sheet) and CSV (text, made categorical again with convertvars; calendar
//! durations are read back as such).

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
    for ext in ["parquet", "arrow", "mat", "xlsx"] {
        let mut it = interp();
        let p = path(&d, &format!("t.{ext}"));
        run(&mut it, &format!("{T}\nwritetable(T, \"{p}\"); B = readtable(\"{p}\");"));
        assert_eq!(run(&mut it, CHECK), EXPECTED, "{ext}");
    }
    std::fs::remove_dir_all(&d).ok();
}

/// In Excel the values are plain text on the first sheet, a list check offers the categories,
/// and the hidden NumeraTypes sheet holds the kinds and categories; text that looks like a
/// number stays a category.
#[test]
fn excel_keeps_text_readable_and_the_types_on_a_hidden_sheet() {
    use std::io::Read;
    let d = temp_dir("xlsx");
    let mut it = interp();
    let p = path(&d, "t.xlsx");
    run(&mut it, &format!("{T}\nT.grade = categorical([\"3\"; \"1\"; \"3\"; \"1\"], [\"3\" \"1\"]);\nwritetable(T, \"{p}\"); B = readtable(\"{p}\");"));
    assert_eq!(run(&mut it, CHECK), EXPECTED);
    let out = run(&mut it, "disp(class(B.grade)); disp(strjoin(string(categories(B.grade))', \",\")); disp(isequal(B.grade, T.grade))");
    assert_eq!(out, "categorical\n3,1\n1\n");
    let mut z = zip::ZipArchive::new(std::fs::File::open(d.join("t.xlsx")).unwrap()).unwrap();
    let mut read = |name: &str| {
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    };
    let sheet = read("xl/worksheets/sheet1.xml");
    assert!(sheet.contains(r#"t="inlineStr"><is><t xml:space="preserve">M</t>"#), "{sheet}");
    assert!(sheet.contains(r#"<dataValidation type="list""#) && sheet.contains("NumeraTypes!"), "{sheet}");
    let book = read("xl/workbook.xml");
    assert!(book.contains(r#"name="NumeraTypes""#) && book.contains(r#"state="hidden""#), "{book}");
    let types = read("xl/worksheets/sheet2.xml");
    for word in ["ordinal", "categorical", "calendarDuration"] {
        assert!(types.contains(word), "{word}: {types}");
    }
    // a table with no such columns writes no types sheet
    run(&mut it, &format!("writetable(table([1; 2]), \"{p}\");"));
    let mut z = zip::ZipArchive::new(std::fs::File::open(d.join("t.xlsx")).unwrap()).unwrap();
    assert!(z.by_name("xl/worksheets/sheet2.xml").is_err());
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
    // calendar durations read back as such (1mo, 2d); categories need convertvars
    assert_eq!(run(&mut it, "disp(class(B.size)); disp(class(B.len))"), "string\ncalendarDuration\n");
    run(&mut it, "B = convertvars(B, \"size\", @(x) categorical(x, [\"S\" \"M\" \"L\"], \"Ordinal\", true)); B = convertvars(B, \"c\", \"categorical\");");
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

/// A lazy table over a file with categorical columns: gathering, filtering (equality, and
/// order for an ordinal column), grouping (the groups in category order, undefined last),
/// joining and writing keep the categories, and sorting goes by category order.
#[test]
fn lazy_tables_keep_categoricals() {
    let d = temp_dir("lazy");
    let mut it = interp();
    let p = path(&d, "t.parquet");
    let q = path(&d, "out.parquet");
    run(&mut it, &format!("{T}\nT.price = [12; 8; 15; 9]; writetable(T, \"{p}\"); L = lazytable(\"{p}\");"));
    run(&mut it, "B = gather(L);");
    assert_eq!(run(&mut it, CHECK), EXPECTED);
    let out = run(&mut it, "W = gather(where(L, @(T) T.size == \"M\")); disp(W.price'); V = gather(where(L, @(T) T.size > \"S\")); disp(V.price'); disp(isordinal(V.size))");
    assert_eq!(out, "   12   15\n   12   15\n1\n");
    let out = run(&mut it, "G = gather(groupsummary(L, \"size\", \"mean\", \"price\")); disp(class(G.size)); disp(isequal(string(G.size(1:2)), [\"S\"; \"M\"])); disp(isundefined(G.size)'); disp(G.mean_price' * 2)");
    assert_eq!(out, "categorical\n1\n   0   0   1\n   16   27   18\n");
    let out = run(&mut it, "K = table(\"c\", categorical([\"b\"; \"a\"]), \"w\", [20; 10]); J = gather(innerjoin(L, K)); disp(class(J.c)); disp(sortrows(J, \"price\").w')");
    assert_eq!(out, "categorical\n   20   20   10   10\n");
    run(&mut it, &format!("writetable(L, \"{q}\"); B = readtable(\"{q}\");"));
    assert_eq!(run(&mut it, CHECK), EXPECTED);
    let out = run(&mut it, "S = gather(head(sortrows(L, \"size\", \"descend\"), 2)); disp(S.price')");
    assert_eq!(out, "    9   12\n");
    std::fs::remove_dir_all(&d).ok();
}
