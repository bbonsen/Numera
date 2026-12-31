//! Round 10 of the language work: folders (`mkdir`, `rmdir`, `isfolder`, `isfile`,
//! `filesep`, `pathsep`, `mustBeFile`, `mustBeFolder`), cutting text (`extractBefore`,
//! `extractAfter`, `extractBetween`, `insertBefore`, `insertAfter`, `splitlines`,
//! `newline`), strings and characters (`isStringScalar`, `convertStringsToChars`,
//! `convertCharsToStrings`), the text validators, `display(x)`, `genpath`; and for classes
//! `?Name`, `Sealed`, `findobj`, `findprop` and listeners on several objects or properties.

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
fn class(it: &mut Interpreter, n: &str) -> String {
    run_in(it, &format!("cls__ = class({n});"));
    text(it, "cls__")
}
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}

/// A new empty folder for one test.
fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("numera-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn folders_and_files() {
    let dir = scratch("round10a");
    let d = dir.display();
    let mut it = Interpreter::new();
    let out = run_in(
        &mut it,
        &format!(
            "base = '{d}'; mkdir(base, 'out/inner'); mkdir(fullfile(base, 'out'));\n\
             [s1, m1, id1] = mkdir(fullfile(base, 'out'));\n\
             fid = fopen(fullfile(base, 'out', 'f.txt'), 'w'); fclose(fid);\n\
             r1 = [isfolder(fullfile(base, 'out/inner')) isfile(fullfile(base, 'out')) isfile(fullfile(base, 'out/f.txt'))];\n\
             r2 = isfolder({{fullfile(base, 'out'), 'nowhere'; '', base}});\n\
             mustBeFile(fullfile(base, 'out/f.txt')); mustBeFolder(base);\n\
             [s2, m2] = rmdir(fullfile(base, 'out'));\n\
             rmdir(fullfile(base, 'out'), 's'); r3 = isfolder(fullfile(base, 'out'));\n\
             fs = filesep; ps = pathsep;"
        ),
    );
    assert_eq!(out, "Warning: Directory already exists.\n");
    assert_eq!(num(&it, "s1"), [1.0]);
    assert_eq!(text(&it, "m1"), "Directory already exists.");
    assert_eq!(text(&it, "id1"), "MATLAB:MKDIR:DirectoryExists");
    assert_eq!(num(&it, "r1"), [1.0, 0.0, 1.0]);
    assert_eq!(num(&it, "r2"), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(num(&it, "s2"), [0.0]);
    assert!(text(&it, "m2").contains("not empty"));
    assert_eq!(num(&it, "r3"), [0.0]);
    assert_eq!(text(&it, "fs"), std::path::MAIN_SEPARATOR.to_string());
    assert_eq!(text(&it, "ps"), if cfg!(windows) { ";" } else { ":" });
    assert!(err_in(&mut it, "mustBeFolder('no/such/folder')").contains("do not exist: no/such/folder"));
    assert!(err_in(&mut it, "rmdir('no/such/folder')").contains("is not a folder"));

    // genpath: character text ending in pathsep, which addpath and rmpath take
    std::fs::create_dir_all(dir.join("lib/sub")).unwrap();
    run_in(&mut it, &format!("g = genpath('{d}/lib/'); addpath(g); p = path; rmpath(g); q = path;"));
    assert_eq!(class(&mut it, "g"), "char");
    let g = text(&it, "g");
    assert!(g.ends_with(if cfg!(windows) { ';' } else { ':' }), "{g}");
    assert_eq!(g.matches("lib").count(), 2, "{g}");
    assert!(text(&it, "p").contains("sub") && !text(&it, "q").contains("sub"));
}

#[test]
fn cutting_text() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        "a = extractBefore(\"data_2024.csv\", \"_\"); b = extractBefore('data_2024.csv', 5); c = extractAfter(\"key=value\", \"=\");\n\
         d = extractAfter('abc', 1); e = extractBefore(\"abc\", \"z\"); f = extractAfter([\"a=1\" \"bb=22\"], \"=\");\n\
         g = extractAfter({'x:1', 'y:2'}, ':'); h = extractBetween(\"<a><bb><c>\", \"<\", \">\"); k = extractBetween('hello', 2, 4);\n\
         m = extractBetween(\"x[1]\", \"[\", \"]\", \"Boundaries\", \"inclusive\"); n = extractBetween(\"hello\", 2, 4, \"Boundaries\", \"exclusive\");\n\
         p = insertAfter(\"a,b,c\", \",\", \" \"); q = insertBefore('abc', 2, \"-\"); r = insertAfter(\"ab\", 0, \">\");\n\
         s = splitlines(\"one\" + newline + \"two\"); t = splitlines(['a' char(13) char(10) 'b']); u = double(newline);\n\
         v = extractBefore(\"héllo\", 3); w = extractBetween(\"a(1) b(2)\", \"(\", \")\");",
    );
    assert_eq!(text(&it, "a"), "data");
    assert_eq!((text(&it, "b"), class(&mut it, "b")), ("data".into(), "char".into()));
    assert_eq!(text(&it, "c"), "value");
    assert_eq!(text(&it, "d"), "bc");
    assert_eq!(run_in(&mut it, "e"), "e = <missing>\n");
    assert_eq!(run_in(&mut it, "f"), "f = 1×2 string array\n\n    \"1\"    \"22\"\n\n");
    assert_eq!(class(&mut it, "g"), "cell");
    assert_eq!(run_in(&mut it, "disp(g{2})"), "2\n");
    assert_eq!(run_in(&mut it, "disp(numel(h)), disp(h(2))"), "3\nbb\n");
    assert_eq!(text(&it, "k"), "ell");
    assert_eq!(text(&it, "m"), "[1]");
    assert_eq!(text(&it, "n"), "l");
    assert_eq!(text(&it, "p"), "a, b, c");
    assert_eq!(text(&it, "q"), "a-bc");
    assert_eq!(text(&it, "r"), ">ab");
    assert_eq!(run_in(&mut it, "disp(size(s)), disp(s(2))"), "   2   1\ntwo\n");
    assert_eq!(class(&mut it, "t"), "cell");
    assert_eq!(num(&it, "u"), [10.0]);
    assert_eq!(text(&it, "v"), "hé");
    assert_eq!(run_in(&mut it, "disp(w')"), "\"1\"    \"2\"\n");
    assert!(err_in(&mut it, "extractBefore('abc', 9)").contains("outside the text"));
    assert!(err_in(&mut it, "extractBetween('abc', 1, \"c\")").contains("two patterns or two positions"));
}

#[test]
fn strings_chars_validators_and_display() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        "r1 = [isStringScalar(\"a\") isStringScalar('a') isStringScalar([\"a\" \"b\"])];\n\
         [a, b, c] = convertStringsToChars(\"x\", [\"p\" \"q\"], 5); d = convertCharsToStrings({'p', 'q'}); e = convertCharsToStrings('z');\n\
         mustBeText({'a', \"b\"}); mustBeText({}); mustBeTextScalar('abc'); mustBeTextScalar(\"\"); mustBeNonzeroLengthText([\"a\" \"b\"]);",
    );
    assert_eq!(num(&it, "r1"), [1.0, 0.0, 0.0]);
    assert_eq!(class(&mut it, "a"), "char");
    assert_eq!(class(&mut it, "b"), "cell");
    assert_eq!(num(&it, "c"), [5.0]);
    assert_eq!(class(&mut it, "d"), "string");
    assert_eq!(class(&mut it, "e"), "string");
    assert_eq!(err_in(&mut it, "mustBeText({1})"), "Value must be text.");
    assert_eq!(err_in(&mut it, "mustBeTextScalar([\"a\" \"b\"])"), "Value must be a character vector or string scalar.");
    assert_eq!(err_in(&mut it, "mustBeNonzeroLengthText({'a', ''})"), "Value must be text with one or more characters.");
    // display(x) shows the variable's name; an expression shows as ans
    assert_eq!(run_in(&mut it, "x = 5; display(x)"), "x = 5\n");
    assert_eq!(run_in(&mut it, "display(3 + 4)"), "ans = 7\n");
    assert_eq!(run_in(&mut it, "display(x, 'speed')"), "speed = 5\n");
}

/// The class files of the class tests.
const FILES: &[(&str, &str)] = &[
    ("Final10.m", "classdef (Sealed) Final10\n  properties\n    A = 1\n  end\nend\n"),
    ("FromFinal10.m", "classdef FromFinal10 < Final10\nend\n"),
    (
        "Node10.m",
        r#"classdef Node10 < handle
  properties (SetObservable)
    level = 0
    name = ""
  end
  properties (GetAccess = private)
    secret = 1
  end
  events
    Ping
  end
  methods (Sealed)
    function r = id(obj)
      r = "node";
    end
  end
end
"#,
    ),
    ("Sub10.m", "classdef Sub10 < Node10\n  methods\n    function r = id(obj)\n      r = \"sub\";\n    end\n  end\nend\n"),
];

#[test]
fn class_queries_sealed_and_listeners_on_several_objects() {
    let dir = scratch("round10b");
    for (name, src) in FILES {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}');", dir.display()));
    run_in(
        &mut it,
        "m = ?Final10; r1 = m.Name; r2 = [m.Sealed m.Handle]; mn = ?Node10; r3 = [mn.MethodList(1).Sealed mn.Handle];\n\
         b = [Node10, Node10, Node10]; b(1).name = \"a\"; b(2).name = \"b\"; b(3).name = \"c\"; b(2).level = 5; b(3).level = 5;\n\
         f = findobj(b, 'level', 5); r4 = size(f); r5 = f(1).name; g = findobj(b, 'level', 5, '-and', 'name', \"c\"); r6 = g.name;\n\
         r7 = [isempty(findobj(b, '-property', 'nope')) numel(findobj(b)) isempty(findobj(b, 'secret', 1))];\n\
         p = findprop(b(1), 'level'); r8 = class(p); r9 = [p.SetObservable isempty(findprop(b(1), 'nope'))];",
    );
    assert_eq!(text(&it, "r1"), "Final10");
    assert_eq!(num(&it, "r2"), [1.0, 0.0]);
    assert_eq!(num(&it, "r3"), [1.0, 1.0]);
    assert_eq!(num(&it, "r4"), [2.0, 1.0]);
    assert_eq!(text(&it, "r5"), "b");
    assert_eq!(text(&it, "r6"), "c");
    assert_eq!(num(&it, "r7"), [1.0, 3.0, 1.0]);
    assert_eq!(text(&it, "r8"), "meta.property");
    assert_eq!(num(&it, "r9"), [1.0, 1.0]);
    assert!(err_in(&mut it, "FromFinal10()").contains("cannot derive from `Final10`: that class is Sealed"));
    assert!(err_in(&mut it, "Sub10()").contains("cannot redefine the method `id`: it is Sealed in `Node10`"));
    assert!(err_in(&mut it, "findobj(5)").contains("handle objects"));

    // one listener on three objects, one on two properties
    let out = run_in(
        &mut it,
        "lh = addlistener(b, 'Ping', @(s, e) fprintf('ping %s|', s.name)); notify(b(1), 'Ping'); notify(b(3), 'Ping');\n\
         lp = addlistener(b(1), {'level', 'name'}, 'PostSet', @(s, e) fprintf('set %s|', s.Name)); b(1).level = 2; b(1).name = \"z\";\n\
         delete(b(1)); notify(b(2), 'Ping'); r10 = [isvalid(lh) isvalid(lp)]; delete(lh); notify(b(2), 'Ping');",
    );
    assert_eq!(out, "ping a|ping c|set level|set name|ping b|");
    assert_eq!(num(&it, "r10"), [1.0, 0.0]);
    assert!(run_in(&mut it, "lh").contains("on 3 objects"));
}
