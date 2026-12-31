//! Round 15 of the language work: ordering string arrays (`sort`, `issorted`,
//! `sortrows`, `<` and friends, `unique` and `ismember` with missing strings), growing a
//! copy of an array, and functions found missing in a gap check (text, language, system,
//! clock, `readlines`/`writelines`).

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
/// The elements of a string array (a missing one as "<missing>").
fn strs(it: &Interpreter, n: &str) -> Vec<String> {
    let shown = |s: &String| if numera_core::strings::is_missing(s) { "<missing>".to_string() } else { s.clone() };
    match it.get_var(n) {
        Some(Value::Strs(a)) => a.data.iter().map(shown).collect(),
        Some(Value::Str(s)) => vec![shown(s)],
        other => panic!("{n} is {other:?}"),
    }
}
fn cells(it: &Interpreter, n: &str) -> Vec<String> {
    match it.get_var(n) {
        Some(Value::Cell(c)) => c.data.iter().map(|v| v.text().unwrap_or("?").to_string()).collect(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}

#[test]
fn ordering_string_arrays() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"s = ["pear" "apple" missing "Banana" "apple"];
           [a, i] = sort(s); d = sort(s, "descend"); f = sort(s, "MissingPlacement", "first");
           c = sort({'b', 'a', 'c'}); col = sort(["b"; "a"]); r = sort(["b" "a"; "d" "c"], 2);
           t1 = issorted(s); t2 = issorted(a); t3 = issorted(d, "descend"); t4 = issorted(d, "monotonic");
           lt = s < "b"; ge = s >= "apple"; sc = "abc" < "abd";
           [b, k] = sortrows(["b" "x"; "a" "y"; "b" "a"]); bd = sortrows(["b" "x"; "a" "y"; "b" "a"], -1);
           u = unique(["b" missing "a" missing "b"]); [tf, loc] = ismember([missing "a"], ["a" missing]);
           ch = sort('cab');"#,
    );
    assert_eq!(strs(&it, "a"), ["Banana", "apple", "apple", "pear", "<missing>"]);
    assert_eq!(num(&it, "i"), [4.0, 2.0, 5.0, 1.0, 3.0]);
    assert_eq!(strs(&it, "d"), ["<missing>", "pear", "apple", "apple", "Banana"]);
    assert_eq!(strs(&it, "f"), ["<missing>", "Banana", "apple", "apple", "pear"]);
    assert_eq!(cells(&it, "c"), ["a", "b", "c"]);
    assert_eq!(strs(&it, "col"), ["a", "b"]);
    assert_eq!(strs(&it, "r"), ["a", "c", "b", "d"]);
    for (n, want) in [("t1", 0.0), ("t2", 1.0), ("t3", 1.0), ("t4", 1.0), ("sc", 1.0)] {
        assert_eq!(num(&it, n), [want], "{n}");
    }
    // a missing string is in no order
    assert_eq!(num(&it, "lt"), [0.0, 1.0, 0.0, 1.0, 1.0]);
    assert_eq!(num(&it, "ge"), [1.0, 1.0, 0.0, 0.0, 1.0]);
    assert_eq!(strs(&it, "b"), ["a", "b", "b", "y", "a", "x"]);
    assert_eq!(num(&it, "k"), [2.0, 3.0, 1.0]);
    assert_eq!(strs(&it, "bd"), ["b", "b", "a", "x", "a", "y"]);
    // each missing string is distinct, and never a member
    assert_eq!(strs(&it, "u"), ["a", "b", "<missing>", "<missing>"]);
    assert_eq!((num(&it, "tf"), num(&it, "loc")), (vec![0.0, 1.0], vec![0.0, 1.0]));
    assert_eq!(text(&it, "ch"), "abc");
    assert!(err_in(&mut it, "sort([\"a\" \"b\"], \"sideways\")").contains("unknown option"));
}

#[test]
fn growing_a_copy_leaves_the_original() {
    let mut it = Interpreter::new();
    run_in(&mut it, "x = 1:3; y = x; y(end + 1) = 4; z = x; z(2) = 9; c = {x}; x(1) = 0; w = c{1};");
    assert_eq!(num(&it, "x"), [0.0, 2.0, 3.0]);
    assert_eq!(num(&it, "y"), [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(num(&it, "z"), [1.0, 9.0, 3.0]);
    assert_eq!(num(&it, "w"), [1.0, 2.0, 3.0]);
    // growing in a loop: the elements are appended in place
    run_in(&mut it, "g = []; for k = 1:5000, g(end + 1) = k; end; s = sum(g); n = numel(g);");
    assert_eq!((num(&it, "s"), num(&it, "n")), (vec![12_502_500.0], vec![5000.0]));
}

#[test]
fn text_functions_from_the_gap_check() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"a = erase("a-b--c", "-"); b = erase({'x1y', 'x2'}, ["x" "1"]); b1 = b{1}; b2 = b{2};
           c = deblank("ab  "); d = strjust('a  ', 'right'); e = isstrprop('a1 B', 'digit');
           g = regexptranslate('escape', 'a.b*c'); h = regexptranslate('wildcard', '*.m');
           i1 = isvarname("x_1"); i2 = isvarname("1x"); i3 = isvarname("for");
           v = matlab.lang.makeValidName(["first name" "1abc" "for" "a-b"]);
           u = matlab.lang.makeUniqueStrings(["a" "b" "a" "a"]);
           db = dec2base(255, 16); bd = base2dec(["FF"; "0A"], 16); dp = dec2base(5, 2, 6);"#,
    );
    assert_eq!(text(&it, "a"), "abc");
    assert_eq!((text(&it, "b1"), text(&it, "b2")), ("y".into(), "2".into()));
    assert_eq!(text(&it, "c"), "ab");
    assert_eq!(text(&it, "d"), "  a");
    assert_eq!(num(&it, "e"), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(text(&it, "g"), "a\\.b\\*c");
    assert_eq!(text(&it, "h"), ".*\\.m");
    assert_eq!((num(&it, "i1"), num(&it, "i2"), num(&it, "i3")), (vec![1.0], vec![0.0], vec![0.0]));
    assert_eq!(strs(&it, "v"), ["firstName", "x1abc", "xFor", "a_b"]);
    assert_eq!(strs(&it, "u"), ["a", "b", "a_1", "a_2"]);
    assert_eq!(text(&it, "db"), "FF");
    assert_eq!(num(&it, "bd"), [255.0, 10.0]);
    assert_eq!(text(&it, "dp"), "000101");
}

#[test]
fn language_functions_from_the_gap_check() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"n1 = isequaln([1 NaN], [1 NaN]); n2 = isequaln(struct("a", NaN), struct("a", NaN)); n3 = isequaln(1, 2);
           bi = builtin("abs", -3); co = colon(1, 2, 7); na = nthargout(2, @max, [3 9 4]);
           [o, p] = orderfields(struct("b", 1, "a", 2)); of = string(fieldnames(o))';
           o2 = orderfields(struct("b", 1, "a", 2, "c", 3), [3 1 2]); of2 = string(fieldnames(o2))';
           validateattributes(5, {'numeric'}, {'positive', 'integer', '<', 10, 'scalar'});
           ME = MException("tool:bad", "value %d is bad", 7); rep = getReport(ME);
           warning("my:id", "careful"); [w, wid] = lastwarn;
           t = clock; secs = etime([2026 1 1 0 1 10], [2026 1 1 0 0 0]); today = date; d = now;"#,
    );
    assert_eq!((num(&it, "n1"), num(&it, "n2"), num(&it, "n3")), (vec![1.0], vec![1.0], vec![0.0]));
    assert_eq!(num(&it, "bi"), [3.0]);
    assert_eq!(num(&it, "co"), [1.0, 3.0, 5.0, 7.0]);
    assert_eq!(num(&it, "na"), [2.0]);
    assert_eq!(strs(&it, "of"), ["a", "b"]);
    assert_eq!(num(&it, "p"), [2.0, 1.0]);
    assert_eq!(strs(&it, "of2"), ["c", "b", "a"]);
    assert_eq!(text(&it, "rep"), "value 7 is bad");
    assert_eq!((text(&it, "w"), text(&it, "wid")), ("careful".into(), "my:id".into()));
    assert_eq!(num(&it, "t").len(), 6);
    assert_eq!(num(&it, "secs"), [70.0]);
    assert_eq!(text(&it, "today").len(), 11);
    assert!(num(&it, "d")[0] > 739_000.0);

    // errors keep their own words
    let e = it.eval("validateattributes(-1, {'numeric'}, {'positive'}, 'myfun', 'x')").unwrap_err();
    assert_eq!(e.message, "Error using myfun\nExpected x to be positive.");
    assert_eq!(e.info.identifier.as_deref(), Some("MATLAB:expectedPositive"));
    assert!(err_in(&mut it, "validateattributes(\"s\", {'numeric'}, {})").contains("Instead its type was string"));
    assert!(err_in(&mut it, "validateattributes([1 2], {}, {'size', [1 3]})").contains("of size 1x3"));
    run_in(&mut it, "try, throw(ME), catch err, id = err.identifier; msg = err.message; end");
    assert_eq!((text(&it, "id"), text(&it, "msg")), ("tool:bad".into(), "value 7 is bad".into()));
    assert!(err_in(&mut it, "MException(\"nocolon\", \"x\")").contains("colon"));

    // the system
    run_in(&mut it, r#"setenv("NUMERA_ROUND15", "yes"); ev = getenv("NUMERA_ROUND15"); none = getenv("NUMERA_ROUND15_UNSET"); pc = ispc; ux = isunix; c = computer;"#);
    assert_eq!(text(&it, "ev"), "yes");
    assert_eq!(text(&it, "none"), "");
    assert_eq!(num(&it, "pc"), [if cfg!(windows) { 1.0 } else { 0.0 }]);
    assert_eq!(num(&it, "ux"), [if cfg!(unix) { 1.0 } else { 0.0 }]);
    assert!(!text(&it, "c").is_empty());

    // celldisp names the elements after the variable
    let out = run_in(&mut it, "q = {1, 'two'}; celldisp(q)");
    assert!(out.contains("q{1}") && out.contains("q{2}"), "{out}");
}

#[test]
fn readlines_and_writelines() {
    let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("numera-round15-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // forward slashes, so the path can go inside a double-quoted string on every system
    let f = dir.join("lines.txt").display().to_string().replace('\\', "/");
    let mut it = Interpreter::new();
    run_in(&mut it, &format!(r#"writelines(["one" "" "three"], "{f}"); writelines("four", "{f}", "WriteMode", "append"); r = readlines("{f}"); s = readlines("{f}", "EmptyLineRule", "skip");"#));
    assert_eq!(std::fs::read_to_string(dir.join("lines.txt")).unwrap(), "one\n\nthree\nfour\n");
    assert_eq!(strs(&it, "r"), ["one", "", "three", "four"]);
    assert_eq!(strs(&it, "s"), ["one", "three", "four"]);
    // Windows line ends are read too
    std::fs::write(dir.join("crlf.txt"), "a\r\nb\r\n").unwrap();
    let g = dir.join("crlf.txt").display().to_string().replace('\\', "/");
    run_in(&mut it, &format!(r#"w = readlines("{g}");"#));
    assert_eq!(strs(&it, "w"), ["a", "b"]);
    let _ = std::fs::remove_dir_all(&dir);
}
