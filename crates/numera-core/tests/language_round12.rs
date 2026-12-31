//! Round 12 of the language work: `eraseBetween`, `replaceBetween`, `set`/`get` for
//! classes derived from `matlab.mixin.SetGet`, `inputname` in method calls, and missing
//! strings in concatenation.

use numera_core::{Interpreter, Value};

fn run_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
}
fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}
fn strs(it: &Interpreter, n: &str) -> Vec<String> {
    match it.get_var(n) {
        Some(Value::Strs(a)) => a.data.clone(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}

/// A new empty folder for one test, with `files` (name, text) in it.
fn scratch(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("numera-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in files {
        std::fs::write(dir.join(name), src).unwrap();
    }
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn erase_and_replace_between() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"a = eraseBetween("The (quick) fox (red)", "(", ")");
           b = eraseBetween("The (quick) fox", " (", ")", "Boundaries", "inclusive");
           c = eraseBetween('abcdef', 2, 4);
           d = eraseBetween('abcdef', 2, 4, 'Boundaries', 'exclusive');
           e = replaceBetween("x=[1] y=[2]", "[", "]", "0");
           f = replaceBetween(["ab" "cd"], 1, 1, ["X" "Y"]);
           g = eraseBetween({'a(1)', 'b'}, "(", ")");
           g1 = g{1}; g2 = g{2};
           h = replaceBetween("no match", "[", "]", "x");"#,
    );
    assert_eq!(text(&it, "a"), "The () fox ()");
    assert_eq!(text(&it, "b"), "The fox");
    assert_eq!(text(&it, "c"), "aef");
    assert!(matches!(it.get_var("c"), Some(Value::Char(_))), "a char stays a char");
    assert_eq!(text(&it, "d"), "abdef");
    assert_eq!(text(&it, "e"), "x=[0] y=[0]");
    assert_eq!(strs(&it, "f"), ["Xb", "Yd"]);
    assert_eq!((text(&it, "g1"), text(&it, "g2")), ("a()".into(), "b".into()));
    assert_eq!(text(&it, "h"), "no match");
    assert!(err_in(&mut it, "eraseBetween('abc', 3, 1)").contains("before the start"));
    assert!(err_in(&mut it, "replaceBetween([\"a\" \"b\" \"c\"], 1, 1, [\"x\" \"y\"])").contains("one per text"));
}

#[test]
fn set_get_for_setget_classes() {
    let dir = scratch(
        "round12a",
        &[(
            "Motor12.m",
            "classdef Motor12 < matlab.mixin.SetGet\n  properties\n    Speed (1,1) double {mustBeNonnegative} = 0\n    Name = \"m\"\n    Load = 1\n  end\n  properties (SetAccess = private)\n    Hours = 0\n  end\n  properties (Hidden)\n    Secret = 9\n  end\n  methods\n    function set.Load(obj, v)\n      obj.Load = 2 * v;\n    end\n  end\nend\n",
        )],
    );
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}'); m = Motor12;", dir.display()));
    // names in any case, and partial when they name one property
    run_in(&mut it, r#"set(m, 'Speed', 30, 'name', "pump"); sp = get(m, 'speed'); nm = get(m, 'Na');"#);
    assert_eq!(num(&it, "sp"), [30.0]);
    assert_eq!(text(&it, "nm"), "pump");
    // set methods run
    run_in(&mut it, "set(m, 'Load', 4); ld = m.Load;");
    assert_eq!(num(&it, "ld"), [8.0]);
    // get(m): a struct of the visible properties
    run_in(&mut it, "s = get(m); f = string(fieldnames(s))'; c = get(m, {'Speed', 'Hours'}); c1 = c{1};");
    assert_eq!(strs(&it, "f"), ["Speed", "Name", "Load", "Hours"]);
    assert_eq!(num(&it, "c1"), [30.0]);
    // set(m): the properties that can be set
    run_in(&mut it, "t = string(fieldnames(set(m)))';");
    assert_eq!(strs(&it, "t"), ["Speed", "Name", "Load"]);
    // arrays: set every element, get one row each
    run_in(&mut it, "ms = [Motor12, Motor12]; set(ms, 'Speed', 5); v = get(ms, 'Speed'); v1 = v{1}; v2 = v{2};");
    assert_eq!((num(&it, "v1"), num(&it, "v2")), (vec![5.0], vec![5.0]));
    // a struct of values
    run_in(&mut it, "set(m, struct('Speed', 7)); s7 = m.Speed;");
    assert_eq!(num(&it, "s7"), [7.0]);
    // validation, access and unknown names
    assert!(err_in(&mut it, "set(m, 'Speed', -1)").contains("nonnegative"));
    assert!(err_in(&mut it, "set(m, 'Hours', 3)").contains("private"));
    assert!(err_in(&mut it, "get(m, 'Nope')").contains("Unrecognized property"));
    // hidden properties are left out, so "S" names only Speed
    run_in(&mut it, "sh = get(m, 'S');");
    assert_eq!(num(&it, "sh"), [7.0]);
    assert!(err_in(&mut it, "set(m, 'Speed', 1, 'Speed2', 2)").contains("Unrecognized property"));
    assert!(err_in(&mut it, "set(m, 'Speed')").contains("pairs"));
}

#[test]
fn inputname_in_method_calls() {
    let dir = scratch(
        "round12b",
        &[
            ("Acc12.m", "classdef Acc12 < handle\n  methods\n    function r = show(obj, x)\n      r = {inputname(1), inputname(2)};\n    end\n  end\nend\n"),
            ("Pt12.m", "classdef Pt12\n  methods\n    function r = names(obj, x, y)\n      r = {inputname(1), inputname(2), inputname(3)};\n    end\n  end\nend\n"),
        ],
    );
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}'); acct = Acc12; amount = 5; p = Pt12; q = 2;", dir.display()));
    run_in(&mut it, "a = acct.show(amount); b = show(acct, amount); c = acct.show(3); d = p.names(amount, q); e = names(p, q, 1 + 1);");
    let cell = |it: &mut Interpreter, v: &str| -> Vec<String> {
        run_in(it, &format!("k_ = numel({v});"));
        let n = num(it, "k_")[0] as usize;
        (1..=n).map(|k| { run_in(it, &format!("t_ = {v}{{{k}}};")); text(it, "t_") }).collect()
    };
    assert_eq!(cell(&mut it, "a"), ["acct", "amount"]);
    assert_eq!(cell(&mut it, "b"), ["acct", "amount"]);
    assert_eq!(cell(&mut it, "c"), ["acct", ""]);
    assert_eq!(cell(&mut it, "d"), ["p", "amount", "q"]);
    assert_eq!(cell(&mut it, "e"), ["p", "q", ""]);
}

#[test]
fn missing_in_concatenation() {
    let mut it = Interpreter::new();
    run_in(&mut it, r#"s = ["a" missing "c"]; m = ismissing(s); t = ["x"; NaN]; n = ismissing(t)';"#);
    assert_eq!(num(&it, "m"), [0.0, 1.0, 0.0]);
    assert_eq!(num(&it, "n"), [0.0, 1.0]);
    assert!(run_in(&mut it, "s").contains("<missing>"));
}

#[test]
fn missing_strings_in_csv_files() {
    let dir = scratch("round12c", &[]);
    let f = dir.join("m.csv");
    let mut it = Interpreter::new();
    run_in(&mut it, &format!(r#"T = table(["a"; missing; "c"], [1; 2; 3], "VariableNames", {{"Name", "X"}}); writetable(T, '{}');"#, f.display()));
    // an empty field, not the internal marker
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "Name,X\na,1\n,2\nc,3\n");
    // read back as missing with "TextType", "string", as "" without it
    run_in(&mut it, &format!(r#"R = readtable('{}', "TextType", "string"); m = double(ismissing(R.Name)'); D = readtable('{}'); d = double(ismissing(D.Name)');"#, f.display(), f.display()));
    assert_eq!(num(&it, "m"), [0.0, 1.0, 0.0]);
    assert_eq!(num(&it, "d"), [0.0, 0.0, 0.0]);
}

#[test]
fn string_of_a_mixed_cell() {
    let mut it = Interpreter::new();
    run_in(&mut it, r#"u = string({"a", NaN; 2, "b"}); m = double(ismissing(u)); w = string({"x", true});"#);
    assert_eq!(num(&it, "m"), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(strs(&it, "w"), ["x", "true"]);
    assert!(err_in(&mut it, "string({\"a\", [1 2]})").contains("in a cell array"));
}
