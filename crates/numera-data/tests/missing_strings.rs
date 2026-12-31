//! Missing strings through Excel, Parquet, Arrow and JSON: written as empty cells or
//! null, and read back as missing with `readtable(..., "TextType", "string")`.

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

fn nums(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
}

/// A new empty folder for one test, with forward slashes so it can go inside a
/// double-quoted Numera string on every system.
fn scratch(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("numera-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap().display().to_string().replace('\\', "/")
}

#[test]
fn missing_strings_round_trip_through_table_files() {
    let dir = scratch("missing-files");
    let mut it = interp();
    run(&mut it, r#"T = table(["a"; missing; "c"; ""], [1; 2; 3; 4], "VariableNames", {"Name", "X"});"#);
    for ext in ["xlsx", "parquet", "arrow"] {
        let f = format!("{dir}/t.{ext}");
        run(&mut it, &format!(r#"writetable(T, "{f}"); R = readtable("{f}", "TextType", "string"); m = double(ismissing(R.Name)'); D = readtable("{f}"); d = double(ismissing(D.Name)');"#));
        // "" and missing both come back as missing with "TextType", "string": the file
        // keeps no difference between them
        assert_eq!(nums(&it, "m"), [0.0, 1.0, 0.0, 1.0], "{ext}");
        assert_eq!(nums(&it, "d"), [0.0, 0.0, 0.0, 0.0], "{ext}");
    }
    let e = it.run(&format!(r#"readtable("{dir}/t.xlsx", "TextType", "cell")"#)).1.expect("an error");
    assert!(e.message.contains("TextType"), "{}", e.message);
}

#[test]
fn missing_strings_in_json() {
    let mut it = interp();
    run(&mut it, r#"j = jsonencode(["a" missing]); T = table(["a"; missing], "VariableNames", {"N"}); k = jsonencode(T);"#);
    let text = |n: &str| match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    };
    assert_eq!(text("j"), r#"["a",null]"#);
    assert_eq!(text("k"), r#"[{"N":"a"},{"N":null}]"#);
}
