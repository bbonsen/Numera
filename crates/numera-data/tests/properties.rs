//! Table properties through files: row names, descriptions, dimension names, user data and
//! zoned datetime columns, in Parquet, Arrow, MAT (writetable and save, v5 and v7.3),
//! and as a first column in CSV and Excel (MATLAB's WriteRowNames / ReadRowNames).

use numera_core::data::Table;
use numera_core::value::Value;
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

fn table(it: &Interpreter, name: &str) -> Table {
    match it.get_var(name) {
        Some(Value::Table(t)) => (**t).clone(),
        other => panic!("{name} is not a table: {other:?}"),
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera-props-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A table with every property set, and a zoned datetime column.
const T: &str = r#"T = table("t", datetime(2024, 7, 1, [8; 20], 0, 0, "TimeZone", "Europe/Amsterdam"), "v", [50; 90] * unit("km/h"), "note", ["a"; "b"]);
T.Properties.RowNames = ["Oslo" "Rome"];
T.Properties.Description = "Two cities";
T.Properties.VariableDescriptions = ["when" "speed" ""];
T.Properties.DimensionNames = ["City" "Variables"];
T.Properties.UserData = struct("source", "lab", "n", 3);"#;

/// The properties every format with metadata keeps.
fn check_all(back: &Table, what: &str) {
    assert_eq!(back.row_names, vec!["Oslo", "Rome"], "{what}: row names");
    assert_eq!(back.names, vec!["t", "v", "note"], "{what}: columns");
    assert_eq!(back.description, "Two cities", "{what}: description");
    assert_eq!(back.descriptions.get("v").map(String::as_str), Some("speed"), "{what}: column descriptions");
    assert_eq!(back.dim_names, vec!["City", "Variables"], "{what}: dimension names");
    assert_eq!(back.units.get("v").map(|u| u.text()), Some("km/h".into()), "{what}: units");
    assert_eq!(back.zones.get("t").map(|z| z.name.clone()), Some("Europe/Amsterdam".into()), "{what}: zone");
}

#[test]
fn parquet_and_arrow_keep_properties() {
    let d = temp_dir("arrow");
    for ext in ["parquet", "arrow"] {
        let mut it = interp();
        let p = d.join(format!("t.{ext}")).display().to_string().replace('\\', "/");
        run(&mut it, &format!("{T}\nwritetable(T, \"{p}\"); B = readtable(\"{p}\");"));
        let back = table(&it, "B");
        check_all(&back, ext);
        // the clock times are the same, in the same zone
        assert_eq!(run(&mut it, "disp(B.t(1)); disp(B.Properties.UserData.source); disp(B.Properties.UserData.n)"), "2024-07-01 08:00 CEST\nlab\n3\n", "{ext}");
        assert_eq!(run(&mut it, "R = B(\"Rome\", :); disp(R.v)"), "90 km/h\n");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn mat_files_keep_properties() {
    let d = temp_dir("mat");
    let mut it = interp();
    let w = d.join("w.mat").display().to_string().replace('\\', "/");
    run(&mut it, &format!("{T}\nwritetable(T, \"{w}\"); B = readtable(\"{w}\");"));
    check_all(&table(&it, "B"), "writetable .mat");
    assert_eq!(run(&mut it, "disp(B.t(2)); disp(B.Properties.UserData.source)"), "2024-07-01 20:00 CEST\nlab\n");
    for flag in ["", ", \"-v7.3\""] {
        let s = d.join(format!("s{}.mat", flag.len())).display().to_string().replace('\\', "/");
        let mut it = interp();
        run(&mut it, &format!("{T}\nsave(\"{s}\", \"T\"{flag}); clear T; load(\"{s}\");"));
        let back = table(&it, "T");
        check_all(&back, &format!("save {flag}"));
        assert_eq!(run(&mut it, "disp(T.Properties.UserData.n); disp(exist(\"T_props\"))"), "3\n0\n", "save {flag}: the companion struct goes back into the table");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn csv_and_excel_write_row_names_as_a_column() {
    let d = temp_dir("csv");
    for ext in ["csv", "xlsx"] {
        let mut it = interp();
        let p = d.join(format!("t.{ext}")).display().to_string().replace('\\', "/");
        // as in MATLAB, row names are left out unless asked for
        run(&mut it, &format!("{T}\nwritetable(T, \"{p}\"); A = readtable(\"{p}\");"));
        assert!(table(&it, "A").row_names.is_empty(), "{ext}");
        assert_eq!(table(&it, "A").names, vec!["t", "v", "note"], "{ext}");
        run(&mut it, &format!("writetable(T, \"{p}\", \"WriteRowNames\", true); B = readtable(\"{p}\", \"ReadRowNames\", true); C = readtable(\"{p}\");"));
        let back = table(&it, "B");
        assert_eq!(back.row_names, vec!["Oslo", "Rome"], "{ext}");
        assert_eq!(back.dim_names, vec!["City", "Variables"], "{ext}: the heading of the first column");
        assert_eq!(back.units.get("v").map(|u| u.text()), Some("km/h".into()), "{ext}");
        assert_eq!(table(&it, "C").names, vec!["City", "t", "v", "note"], "{ext}: without ReadRowNames, a column");
    }
    let mut it = interp();
    let p = d.join("dup.csv").display().to_string().replace('\\', "/");
    std::fs::write(d.join("dup.csv"), "Row,x\na,1\na,2\n").unwrap();
    let e = it.run(&format!("readtable(\"{p}\", \"ReadRowNames\", true)")).1.expect("an error");
    assert!(e.message.contains("used twice"), "{}", e.message);
    run(&mut it, &format!("B = readtable(\"{p}\", \"ReadRowNames\", false);"));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn stacking_tables_keeps_row_names_and_zones() {
    let mut it = interp();
    run(&mut it, r#"A = table("t", datetime(2024, 1, 1, 12, 0, 0, "TimeZone", "UTC"), "x", 1); A.Properties.RowNames = "a";
B = table("t", datetime(2024, 1, 1, 12, 0, 0, "TimeZone", "Asia/Tokyo"), "x", 2); B.Properties.RowNames = "b";
C = [A; B];"#);
    let c = table(&it, "C");
    assert_eq!(c.row_names, vec!["a", "b"]);
    // Tokyo noon is 03:00 UTC: shown in the first table's zone
    assert_eq!(run(&mut it, "disp(C.t(2))"), "2024-01-01 03:00 UTC\n");
    let e = it.run("[A; A]").1.expect("an error");
    assert!(e.message.contains("in more than one table"), "{}", e.message);
    let e = it.run(r#"D = table("t", datetime(2024, 1, 1), "x", 3); D.Properties.RowNames = "d"; [A; D]"#).1.expect("an error");
    assert!(e.message.contains("time zone in one table"), "{}", e.message);
}

#[test]
fn mat_files_keep_timetables_and_time_columns() {
    let d = temp_dir("timetable");
    let mut it = interp();
    let tt = r#"x = [1; 2; 3]; TT = timetable(x, "TimeStep", minutes(15), "StartTime", datetime(2024, 1, 1)); TT.d = seconds([1; 2; 3]); TT.Properties.DimensionNames = ["When" "Data"];"#;
    for flag in ["", ", \"-v7.3\""] {
        let p = d.join("tt.mat").display().to_string().replace('\\', "/");
        run(&mut it, &format!("{tt} save(\"{p}\", \"TT\"{flag}); clear TT; load(\"{p}\");"));
        let t = table(&it, "TT");
        assert!(t.row_times, "a timetable again ({flag})");
        assert_eq!(t.names, ["When", "x", "d"]);
        assert_eq!(t.dim_names, ["When", "Data"]);
        assert_eq!(run(&mut it, "disp(TT.When(2)); disp(class(TT.d)); disp(seconds(TT.d)')"), "2024-01-01 00:15\nduration\n   1   2   3\n");
    }
    // writetable to MAT: an unzoned datetime column comes back as datetimes
    let p = d.join("w.mat").display().to_string().replace('\\', "/");
    run(&mut it, &format!(r#"T = table("t", datetime(2024, 5, 1) + hours([0; 1]), "v", [1; 2]); writetable(T, "{p}"); B = readtable("{p}");"#));
    assert_eq!(run(&mut it, "disp(class(B.t)); disp(B.t(2))"), "datetime\n2024-05-01 01:00\n");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn parquet_and_feather_timetables() {
    let d = temp_dir("pqtt");
    let mut it = interp();
    let tt = r#"x = [1; 2; 3]; TT = timetable(x, "TimeStep", minutes(15), "StartTime", datetime(2024, 1, 1)); TT.Properties.DimensionNames = ["When" "Data"];"#;
    let p = d.join("a.parquet").display().to_string().replace('\\', "/");
    let f = d.join("a.feather").display().to_string().replace('\\', "/");
    run(&mut it, &format!("{tt} parquetwrite(\"{p}\", TT); featherwrite(\"{f}\", TT);"));
    // a table by default, as MATLAB's parquetread; the row times first
    assert_eq!(run(&mut it, &format!("A = parquetread(\"{p}\"); disp(class(A)); disp(colnames(A)); disp(A.Properties.DimensionNames)")), "table\nWhen, x\n\"Row\"    \"Data\"\n");
    // OutputType timetable or auto, RowTimes
    assert_eq!(run(&mut it, &format!("A = parquetread(\"{p}\", \"OutputType\", \"auto\"); disp(class(A)); disp(A.Properties.DimensionNames)")), "timetable\n\"When\"    \"Data\"\n");
    assert_eq!(run(&mut it, &format!("disp(class(parquetread(\"{p}\", \"OutputType\", \"timetable\", \"SelectedVariableNames\", [\"x\" \"When\"])))")), "timetable\n");
    assert_eq!(run(&mut it, &format!("disp(class(parquetread(\"{p}\", \"RowTimes\", \"When\")))")), "timetable\n");
    assert_eq!(run(&mut it, &format!("disp(class(featherread(\"{f}\"))); disp(class(featherread(\"{f}\", \"OutputType\", \"auto\"))); disp(class(readtimetable(\"{f}\")))")), "table\ntimetable\ntimetable\n");
    // a table written as a table stays one with auto
    let q = d.join("b.parquet").display().to_string().replace('\\', "/");
    assert_eq!(run(&mut it, &format!("parquetwrite(\"{q}\", timetable2table(TT)); disp(class(parquetread(\"{q}\", \"OutputType\", \"auto\")))")), "table\n");
    // dimension names of a table come back (they were lost before)
    let r = d.join("c.parquet").display().to_string().replace('\\', "/");
    assert_eq!(run(&mut it, &format!("T = table(\"x\", [1; 2]); T.Properties.DimensionNames = [\"R\" \"Data\"]; writetable(T, \"{r}\"); disp(readtable(\"{r}\").Properties.DimensionNames)")), "\"R\"    \"Data\"\n");
    std::fs::remove_dir_all(&d).ok();
}
