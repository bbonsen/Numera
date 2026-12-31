//! Round 11 of the language work: `inputname`, `mfilename`, `evalc`, `validatestring`,
//! `count`, `reverse`, missing strings, more `findobj` options, and the file functions
//! (`dir`, `ls`, `copyfile`, `movefile`, `delete`, `type`, `tempname`, `what`,
//! `fileattrib`).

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
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}

/// A new empty folder for one test, with `files` (name, text) in it.
fn scratch(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("numera-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, src).unwrap();
    }
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn inputname_mfilename_evalc() {
    let dir = scratch(
        "round11a",
        &[
            ("names11.m", "function r = names11(a, b)\n  r = {inputname(1), inputname(2), mfilename, mfilename('fullpath')};\nend\n"),
            ("script11.m", "here = mfilename;\n"),
        ],
    );
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}'); x = 1; y = 2; c = names11(x, y + 1); d = names11(y, x); script11; top = mfilename;", dir.display()));
    run_in(&mut it, "c1 = c{1}; c2 = c{2}; c3 = c{3}; c4 = c{4}; d1 = d{1}; d2 = d{2};");
    assert_eq!((text(&it, "c1"), text(&it, "c2"), text(&it, "c3")), ("x".into(), "".into(), "names11".into()));
    assert_eq!(text(&it, "c4"), dir.join("names11").display().to_string());
    assert_eq!((text(&it, "d1"), text(&it, "d2")), ("y".into(), "x".into()));
    // `script11` runs the file: mfilename there names it; at the top it is ''
    assert_eq!(text(&it, "here"), "script11");
    assert_eq!(text(&it, "top"), "");
    assert!(err_in(&mut it, "inputname(1)").contains("only be used inside a function"));
    // run("file") names the file too
    std::fs::write(dir.join("ran11.m"), "ran = mfilename;\n").unwrap();
    run_in(&mut it, &format!("run('{}');", dir.join("ran11.m").display()));
    assert_eq!(text(&it, "ran"), "ran11");

    run_in(&mut it, "t = evalc('z = 3'); u = evalc('disp(1:3);'); w = evalc('q = 5;');");
    assert_eq!(text(&it, "t"), "z = 3\n");
    assert_eq!(text(&it, "u"), "   1   2   3\n");
    assert_eq!(text(&it, "w"), "");
    assert_eq!(num(&it, "q"), [5.0]);
    assert!(err_in(&mut it, "evalc('error(\"boom\")')").contains("boom"));
    // what evalc caught is not printed again
    assert_eq!(run_in(&mut it, "v = evalc('disp(7)');"), "");
}

#[test]
fn validatestring_count_reverse() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        "a = validatestring('lin', {'linear', 'cubic'}); b = validatestring(\"CUBIC\", [\"linear\" \"cubic\"]); c = validatestring('app', {'apple', 'applesauce'});\n\
         n1 = count(\"banana\", \"an\"); n2 = count([\"aXa\" \"xx\"; \"\" \"x\"], \"x\", \"IgnoreCase\", true); n3 = count('aaaa', 'aa'); n4 = count(\"a-b_c\", [\"-\" \"_\"]);\n\
         r1 = reverse(\"abc\"); r2 = reverse({'ab', 'héllo'});",
    );
    assert_eq!(text(&it, "a"), "linear");
    assert_eq!(text(&it, "b"), "cubic");
    assert_eq!(text(&it, "c"), "apple");
    assert_eq!(num(&it, "n1"), [2.0]);
    assert_eq!(num(&it, "n2"), [1.0, 0.0, 2.0, 1.0]);
    assert_eq!(num(&it, "n3"), [2.0]);
    assert_eq!(num(&it, "n4"), [2.0]);
    assert_eq!(text(&it, "r1"), "cba");
    assert_eq!(run_in(&mut it, "disp(r2{2})"), "olléh\n");
    assert!(err_in(&mut it, "validatestring('q', {'linear', 'cubic'})").contains("does not match any of the valid values: 'linear', 'cubic'"));
    assert!(err_in(&mut it, "validatestring('c', {'cubic', 'cos'}, 'interp', 'method')").contains("interp: method: 'c' matches more than one"));
}

#[test]
fn missing_strings() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        "m = string(missing); s = [\"one\" \"two\"]; s(4) = \"four\"; k = ismissing(s); n = strlength(s); e1 = s == \"one\"; e2 = s(3) == missing;\n\
         j = \"x\" + missing; u = upper(s); c = contains(s, \"o\"); b = extractBefore(\"abc\", \"z\"); bc = extractBefore('abc', 'z');\n\
         a = extractAfter([\"k=v\" \"none\"], \"=\"); km = ismissing(a); s(2) = missing; k2 = ismissing(s); sn = string([1 NaN]); k3 = ismissing(sn);",
    );
    assert_eq!(run_in(&mut it, "m"), "m = <missing>\n");
    assert_eq!(run_in(&mut it, "disp(m)"), "<missing>\n");
    assert_eq!(run_in(&mut it, "s"), "s = 1×4 string array\n\n    \"one\"    <missing>    <missing>    \"four\"\n\n");
    assert_eq!(num(&it, "k"), [0.0, 0.0, 1.0, 0.0]);
    assert!(num(&it, "n")[2].is_nan());
    assert_eq!(num(&it, "e1"), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(num(&it, "e2"), [0.0]);
    assert_eq!(run_in(&mut it, "j"), "j = <missing>\n");
    assert_eq!(run_in(&mut it, "disp(u(3))"), "<missing>\n");
    assert_eq!(num(&it, "c"), [1.0, 1.0, 0.0, 1.0]);
    assert_eq!(run_in(&mut it, "b"), "b = <missing>\n");
    assert_eq!(text(&it, "bc"), "");
    assert_eq!(num(&it, "km"), [0.0, 1.0]);
    assert_eq!(num(&it, "k2"), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(num(&it, "k3"), [0.0, 1.0]);
}

#[test]
fn findobj_options() {
    let dir = scratch(
        "round11b",
        &[("Part11.m", "classdef Part11 < handle\n  properties\n    name = \"\"\n    level = 0\n  end\nend\n")],
    );
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        &format!(
            "addpath('{}'); b = [Part11, Part11, Part11]; b(1).name = \"pump1\"; b(2).name = \"valve\"; b(3).name = \"pump2\"; b(2).level = 5;\n\
             x = findobj(b, '-regexp', 'name', '^pump'); y = findobj(b, 'level', 5, '-or', 'name', \"pump2\"); z = findobj(b, '-not', 'level', 5);\n\
             w = findobj(b, '-regexp', 'name', 'pump', '-xor', 'name', \"pump1\");",
            dir.display()
        ),
    );
    assert_eq!(run_in(&mut it, "disp([x.name])"), "\"pump1\"    \"pump2\"\n");
    assert_eq!(run_in(&mut it, "disp([y.name])"), "\"valve\"    \"pump2\"\n");
    assert_eq!(run_in(&mut it, "disp([z.name])"), "\"pump1\"    \"pump2\"\n");
    assert_eq!(run_in(&mut it, "disp(w.name)"), "pump2\n");
}

#[test]
fn file_functions() {
    let dir = scratch("round11c", &[("d/one.csv", "a\n"), ("d/two.csv", "bb\n"), ("d/sub/three.m", "x = 1;\n"), ("@Pt/Pt.m", ""), ("+pk/f.m", "")]);
    let d = dir.display();
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("cd('{d}');"));
    run_in(
        &mut it,
        "s = dir('d/*.csv'); names = {s.name}; bytes = [s.bytes]; isd = [s.isdir]; n1 = names{1}; dd = dir('d'); nd = numel(dd); first = dd(1).name;\n\
         r = dir('d/**/*.m'); rn = r.name; t = ls('d/*.csv');\n\
         copyfile('d', 'e'); c1 = isfile('e/sub/three.m'); copyfile('d/*.csv', 'csvs'); movefile('csvs/one.csv', 'csvs/uno.csv');\n\
         c2 = [isfile('csvs/uno.csv') isfile('csvs/one.csv') isfile('csvs/two.csv')]; delete('csvs/*.csv'); c3 = numel(dir('csvs/*.csv'));\n\
         p = tempname; p2 = tempname; c4 = [startsWith(p, tempdir) isfile(p) ~strcmp(p, p2)];\n\
         w = what('.'); wm = numel(w.m); wc = w.classes{1}; wp = w.packages{1};\n\
         [ok, a] = fileattrib('d/one.csv'); c5 = [ok a.UserRead a.directory];\n\
         [st, msg] = movefile('nope', 'x');",
    );
    assert_eq!(text(&it, "n1"), "one.csv");
    assert_eq!(num(&it, "bytes"), [2.0, 3.0]);
    assert_eq!(num(&it, "isd"), [0.0, 0.0]);
    assert_eq!(num(&it, "nd"), [5.0]);
    assert_eq!(text(&it, "first"), ".");
    assert_eq!(text(&it, "rn"), "three.m");
    assert_eq!(text(&it, "t"), "one.csv\ntwo.csv\n");
    assert_eq!(num(&it, "c1"), [1.0]);
    assert_eq!(num(&it, "c2"), [1.0, 0.0, 1.0]);
    assert_eq!(num(&it, "c3"), [0.0]);
    assert_eq!(num(&it, "c4"), [1.0, 0.0, 1.0]);
    assert_eq!(num(&it, "wm"), [0.0]);
    assert_eq!((text(&it, "wc"), text(&it, "wp")), ("Pt".into(), "pk".into()));
    assert_eq!(num(&it, "c5"), [1.0, 1.0, 0.0]);
    assert_eq!(num(&it, "st"), [0.0]);
    assert!(text(&it, "msg").contains("No matching files"));
    // command syntax with paths and patterns
    assert_eq!(run_in(&mut it, "delete nothing.txt"), "Warning: File 'nothing.txt' not found.\n");
    assert_eq!(run_in(&mut it, "type d/sub/three.m"), "\nx = 1;\n\n");
    assert_eq!(run_in(&mut it, "ls d/*.csv"), "one.csv  two.csv\n");
    #[cfg(unix)]
    {
        run_in(&mut it, "fileattrib('d/two.csv', '-w'); [~, a] = fileattrib('d/two.csv'); ro = a.UserWrite; fileattrib('d/two.csv', '+w'); [~, a] = fileattrib('d/two.csv'); rw = a.UserWrite;");
        assert_eq!((num(&it, "ro"), num(&it, "rw")), (vec![0.0], vec![1.0]));
    }
    assert!(err_in(&mut it, "type no_such_thing").contains("not found"));
    run_in(&mut it, "cd(tempdir);");
}
