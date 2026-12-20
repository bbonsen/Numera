//! String arrays and the string builtins.

use numera_core::interp::Interpreter;

fn run(src: &str) -> String {
    let mut it = Interpreter::new();
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}: {err:?}\n{out}");
    out
}

fn err(src: &str) -> numera_core::error::Error {
    let mut it = Interpreter::new();
    it.run(src).1.expect("an error")
}

#[test]
fn literals_index_and_assign() {
    let out = run("s = [\"apple\" \"banana\"]; disp(size(s)); disp(s(2)); s(4) = \"date\"; disp(numel(s)); disp(s(3) == \"\")");
    assert_eq!(out, "   1   2\nbanana\n4\n1\n");
    // a 2×2 string array, and its transpose
    let out = run("m = [\"a\" \"b\"; \"c\" \"d\"]; t = m'; disp(t(1, 2))");
    assert_eq!(out, "c\n");
    // single-quoted pieces still concatenate as characters
    assert_eq!(run("w = ['ab' 'cd']; disp(w); disp(class(w))"), "abcd\nstring\n");
    // a double-quoted literal next to a number makes a string array, like MATLAB
    assert_eq!(run("x = [\"n = \" 3]; disp(size(x)); disp(x(2))"), "   1   2\n3\n");
    assert!(run("s = [\"x\" \"yy\"]").contains("1×2 string array"));
}

#[test]
fn builtins() {
    assert_eq!(run("disp(string([1 2.5 pi]))"), "\"1\"    \"2.5\"    \"3.1416\"\n");
    assert_eq!(run("s = upper([\"ab\" \"cd\"]); disp(s(2))"), "CD\n");
    assert_eq!(run("disp(contains([\"Oslo\" \"Rome\" \"oslo\"], \"Os\"))"), "   1   0   0\n");
    assert_eq!(run("disp(contains([\"Oslo\" \"Rome\" \"oslo\"], \"os\", \"IgnoreCase\", true))"), "   1   0   1\n");
    assert_eq!(run("disp(contains(\"abc\", [\"x\" \"b\"]))"), "1\n");
    assert_eq!(run("p = split(\"a b  c\"); disp(size(p)); disp(p(3))"), "   3   1\nc\n");
    assert_eq!(run("p = split(\"a,b\", \",\"); disp(join(p, \"+\"))"), "a+b\n");
    assert_eq!(run("disp(strjoin(strsplit(\"x-y\", \"-\"), \", \"))"), "x, y\n");
    assert_eq!(run("s = strcat([\"a\" \"b\"], \"_\", 1); disp(s(2))"), "b_1\n");
    assert_eq!(run("disp(strcat(\"x\", \"y\"))"), "xy\n");
    assert_eq!(run("s = [\"a\" \"b\"] + \"!\"; disp(s(1))"), "a!\n");
    assert_eq!(run("disp(strlength([\"ab\" \"\"]))"), "   2   0\n");
    assert_eq!(run("disp(str2double([\"1.5\" \"x\"]))"), "   1.5000      NaN\n");
    assert_eq!(run("disp(size(strings(2, 3)))"), "   2   3\n");
    assert_eq!(run("disp(replace([\"aa\" \"ba\"], \"a\", \"o\"))"), "\"oo\"    \"bo\"\n");
    assert_eq!(run("disp(startsWith([\"ab\" \"ba\"], \"a\")); disp(endsWith(\"ab\", \"b\"))"), "   1   0\n1\n");
    assert_eq!(run("for k = [\"x\" \"y\"]\n  disp(k)\nend"), "x\ny\n");
}

#[test]
fn tables_use_string_columns() {
    let out = run(
        "T = table(\"city\", [\"Oslo\" \"Rome\" \"Oslo\"], \"t\", [3 18 5]);\n\
         disp(height(T(T.city == \"Oslo\", :)))\n\
         T.tag = upper(T.city);\n\
         disp(T.tag(2))\n\
         disp(sum(T.t(contains(T.city, \"sl\"))))",
    );
    assert_eq!(out, "2\nROME\n8\n");
}

#[test]
fn friendly_errors() {
    let e = err("s = [\"a\" \"b\"]; x = s * 2");
    assert!(e.message.contains("string array") || e.message.contains("operator"), "{}", e.message);
    let e = err("s = [\"a\" \"b\"]; fprintf(s)");
    assert!(e.message.contains("1×2 string array") && e.hint.unwrap().contains("join"), "{}", e.message);
    let e = err("x = [\"a\" \"b\"; \"c\"]");
    assert!(e.message.contains("column counts differ"));
}
