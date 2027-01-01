//! Round 16 of the language work: `dictionary`, `onCleanup`, `typecast`,
//! `datenum(y, m, d)`, `fread`/`fwrite`/`fscanf`, the pattern functions, and caught errors
//! as `MException` objects.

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
        Some(Value::Str(s)) => vec![s.clone()],
        other => panic!("{n} is {other:?}"),
    }
}
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}
/// A file in a fresh temporary folder, as a path with forward slashes (it goes inside a
/// double-quoted Numera string on every system).
fn temp_file(name: &str) -> (std::path::PathBuf, String) {
    let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("numera-round16-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let s = p.display().to_string().replace('\\', "/");
    (dir, s)
}

#[test]
fn dictionaries() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"d = dictionary(["pump" "valve"], [3 5]); d("fan") = 2;
           v = d("valve"); vs = d(["fan" "pump"]);
           d2 = d; d2("pump") = 100; both = [d("pump") d2("pump")];
           k = keys(d); vals = values(d); tf = isKey(d, ["fan" "x"]);
           d = remove(d, "fan"); n1 = numEntries(d); d("valve") = []; n2 = numEntries(d);
           e = dictionary; e(1) = "one"; e(2) = "two"; [kt, vt] = types(e); ev = e(2);
           c = configureDictionary("string", "cell"); c("a") = {1}; c("b") = {"text"}; cb = c("b"); cbt = cb{1};
           l = lookup(d, ["pump" "nope"], "FallbackValue", -1);
           d3 = insert(d, "new", 7); n3 = numEntries(d3); n4 = numEntries(d);
           cls = class(d); ic = isConfigured(dictionary);
           m = containers.Map(); m("a") = 1; mk = keys(m);
           big = dictionary; for j = 1:3000, big(j) = j^2; end; nb = numEntries(big); b77 = big(77);
           s.d = big; s.d(1) = -1; c2 = {big}; big(2) = -2; firsts = [big(1) s.d(1) c2{1}(2) big(2)];"#,
    );
    assert_eq!(num(&it, "v"), [5.0]);
    assert_eq!(num(&it, "vs"), [2.0, 3.0]);
    assert_eq!(num(&it, "both"), [3.0, 100.0]);
    assert_eq!(strs(&it, "k"), ["pump", "valve", "fan"]);
    assert_eq!(num(&it, "vals"), [3.0, 5.0, 2.0]);
    assert_eq!(num(&it, "tf"), [1.0, 0.0]);
    assert_eq!((num(&it, "n1"), num(&it, "n2")), (vec![2.0], vec![1.0]));
    assert_eq!((text(&it, "kt"), text(&it, "vt"), text(&it, "ev")), ("double".into(), "string".into(), "two".into()));
    assert_eq!(text(&it, "cbt"), "text");
    assert_eq!(num(&it, "l"), [3.0, -1.0]);
    assert_eq!((num(&it, "n3"), num(&it, "n4")), (vec![2.0], vec![1.0]));
    assert_eq!(text(&it, "cls"), "dictionary");
    assert_eq!(num(&it, "ic"), [0.0]);
    assert_eq!((num(&it, "nb"), num(&it, "b77")), (vec![3000.0], vec![5929.0]));
    // a dictionary is a value: copies in a struct field and in a cell keep their entries
    assert_eq!(num(&it, "firsts"), [1.0, -1.0, 4.0, -2.0]);
    assert!(err_in(&mut it, "d(\"zzz\")").contains("not in the dictionary"));
    assert!(err_in(&mut it, "d(\"x\") = \"text\"").contains("double values, not string"));
    // a failed change to several keys changes nothing
    run_in(&mut it, "q = dictionary(\"a\", 1); try, q([\"b\" \"c\"]) = [\"s\" \"t\"]; catch, end; nq = numEntries(q);");
    assert_eq!(num(&it, "nq"), [1.0]);
}

#[test]
fn on_cleanup_runs_when_the_object_goes() {
    let mut it = Interpreter::new();
    let out = run_in(
        &mut it,
        r#"function work(n)
             c = onCleanup(@() fprintf("cleanup %d\n", n));
             fprintf("working %d\n", n);
             if n == 2, error("boom"); end
           end
           work(1);
           try, work(2); catch e, disp("caught " + e.message); end
           c = onCleanup(@() disp("cleared")); disp("before"); clear c; disp("after");
           d = onCleanup(@() disp("replaced")); d = 5;
           k = onCleanup(@() disp("never")); cancel(k); clear k
           t = onCleanup(@() error("inside")); clear t
           disp("end")"#,
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "working 1",
            "cleanup 1",
            "working 2",
            "cleanup 2",
            "caught boom",
            "before",
            "cleared",
            "after",
            "replaced",
            "Warning: the onCleanup function gave an error: inside",
            "end"
        ]
    );
    run_in(&mut it, "c = onCleanup(@() 1); cls = class(c); f = func2str(c.task); cancel(c);");
    assert_eq!(text(&it, "cls"), "onCleanup");
    assert_eq!(text(&it, "f"), "@()1");
}

#[test]
fn typecast_and_datenum() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"t1 = typecast(single(1), "uint32"); t2 = typecast(uint32(1065353216), "single");
           t3 = typecast(int8([-1 -1]), "uint16"); t4 = typecast(1, "uint8"); c4 = class(t4); s4 = size(t4);
           t5 = typecast(typecast(pi, "uint64"), "double"); t6 = typecast(uint8([1 2 3 4])', "uint16"); s6 = size(t6);
           d1 = datenum(2024, 1, 1); d2 = datenum(2024, 1, 1, 12, 0, 0); d3 = datenum([2024 1 1; 2000 1 1]);
           d4 = datenum(2024, 1:3, 1); d5 = datenum(datetime(2024, 1, 1)); d6 = datenum(2024, 1, 32) - datenum(2024, 2, 1);"#,
    );
    assert_eq!(num(&it, "t1"), [1_065_353_216.0]);
    assert_eq!(num(&it, "t2"), [1.0]);
    assert_eq!(num(&it, "t3"), [65535.0]);
    assert_eq!(text(&it, "c4"), "uint8");
    assert_eq!(num(&it, "s4"), [1.0, 8.0]);
    if cfg!(target_endian = "little") {
        assert_eq!(num(&it, "t4"), [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 240.0, 63.0]);
        assert_eq!(num(&it, "t6"), [513.0, 1027.0]);
    }
    assert_eq!(num(&it, "t5"), [std::f64::consts::PI]);
    assert_eq!(num(&it, "s6"), [2.0, 1.0]);
    assert_eq!(num(&it, "d1"), [739_252.0]);
    assert_eq!(num(&it, "d2"), [739_252.5]);
    assert_eq!(num(&it, "d3"), [739_252.0, 730_486.0]);
    assert_eq!(num(&it, "d4"), [739_252.0, 739_283.0, 739_312.0]);
    assert_eq!(num(&it, "d5"), [739_252.0]);
    assert_eq!(num(&it, "d6"), [0.0]);
    assert!(err_in(&mut it, "typecast(uint8([1 2 3]), \"uint16\")").contains("whole number"));
}

#[test]
fn binary_and_formatted_files() {
    let (dir, f) = temp_file("data.bin");
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        &format!(
            r#"fid = fopen("{f}", "w"); n = fwrite(fid, [1 -2 300], "int16"); fwrite(fid, pi, "double"); fwrite(fid, "AB", "char"); fclose(fid);
               fid = fopen("{f}"); [a, cnt] = fread(fid, 3, "int16"); p = fread(fid, 1, "double"); s = fread(fid, [1 Inf], "*char"); e = feof(fid); fclose(fid);
               fid = fopen("{f}"); b = fread(fid, [2 Inf], "uint8=>uint8"); cb = class(b); sb = size(b); fclose(fid);
               fid = fopen("{f}", "w"); fwrite(fid, 258, "uint16", 0, "b"); fwrite(fid, 258, "uint16", 0, "l"); fclose(fid);
               fid = fopen("{f}"); be = fread(fid)'; fclose(fid);
               fid = fopen("{f}", "w"); fwrite(fid, [300 -5], "uint8"); fclose(fid);
               fid = fopen("{f}"); sat = fread(fid)'; fclose(fid);"#
        ),
    );
    assert_eq!(num(&it, "n"), [3.0]);
    assert_eq!((num(&it, "a"), num(&it, "cnt")), (vec![1.0, -2.0, 300.0], vec![3.0]));
    assert_eq!(num(&it, "p"), [std::f64::consts::PI]);
    assert_eq!(text(&it, "s"), "AB");
    assert_eq!(num(&it, "e"), [1.0]);
    assert_eq!((text(&it, "cb"), num(&it, "sb")), ("uint8".into(), vec![2.0, 8.0]));
    assert_eq!(num(&it, "be"), [1.0, 2.0, 2.0, 1.0]);
    // integer precisions round and saturate
    assert_eq!(num(&it, "sat"), [255.0, 0.0]);

    let scan = dir.join("scan.txt");
    std::fs::write(&scan, "1 2 3\n4 5 6\nend\n").unwrap();
    let g = scan.display().to_string().replace('\\', "/");
    run_in(&mut it, &format!(r#"fid = fopen("{g}"); [m, k] = fscanf(fid, "%d", [3 Inf]); rest = fgetl(fid); fclose(fid);"#));
    assert_eq!((num(&it, "m"), num(&it, "k")), (vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0], vec![6.0]));
    assert_eq!(text(&it, "rest"), "end");
    run_in(&mut it, r#"[v, c, msg, nx] = sscanf("3 4 x", "%d"); w = sscanf("1 2 3 4", "%d", [2 Inf]); sw = size(w);"#);
    assert_eq!((num(&it, "v"), num(&it, "c"), num(&it, "nx")), (vec![3.0, 4.0], vec![2.0], vec![5.0]));
    assert!(!text(&it, "msg").is_empty());
    assert_eq!(num(&it, "sw"), [2.0, 2.0]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn patterns() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"p = "id" + digitsPattern(3); cls = class(p);
           e1 = extract("id123 and id4567 and id89", p); e2 = extract("abc12def345", digitsPattern);
           e3 = extract(["a1" "b22"], digitsPattern); e4 = extract('x12y3', digitsPattern); c4 = class(e4);
           c1 = contains(["abc1" "abc"], digitsPattern); s1 = startsWith("2026-01-01", digitsPattern(4) + "-");
           m1 = matches(["ab12" "ab"], lettersPattern + digitsPattern); n1 = count("a1b22c333", digitsPattern);
           r1 = replace("call 555-1234 now", digitsPattern(3) + "-" + digitsPattern(4), "XXX");
           er = erase("a1b2c3", digitsPattern); sp = split("a1b22c", digitsPattern);
           eb = extractBefore("key=value", pattern("=") | ":"); ea = extractAfter("key: value", ":" + whitespacePattern);
           bt = extractBetween("<a><bb>", "<" + wildcardPattern, ">"); bi = extractBetween("x[1]y[22]", "[", digitsPattern + "]", "Boundaries", "inclusive");
           w = extract("file1.txt file2.csv", lettersPattern + digitsPattern + "." + wildcardPattern(3));
           ci = contains("HELLO", caseInsensitivePattern("hello")); cl = extract("a-b_c", characterListPattern("-_"));
           rg = extract("x=1, y=22", regexpPattern("[a-z]=\d+")); am = extract("aaab", asManyOfPattern("a", 2));
           la = extract("30 EUR, 4 USD", digitsPattern + lookAheadBoundary(" EUR")); tb = extract("start end", textBoundary("start") + lettersPattern);
           op = extract("color colr", "col" + optionalPattern("o") + "r"); ex = extract("hello", 2);
           plain = contains("abc", "b");"#,
    );
    assert_eq!(text(&it, "cls"), "pattern");
    assert_eq!(strs(&it, "e1"), ["id123", "id456"]);
    assert_eq!(strs(&it, "e2"), ["12", "345"]);
    assert_eq!(strs(&it, "e3"), ["1", "22"]);
    assert_eq!(text(&it, "c4"), "cell");
    assert_eq!(num(&it, "c1"), [1.0, 0.0]);
    assert_eq!(num(&it, "s1"), [1.0]);
    assert_eq!(num(&it, "m1"), [1.0, 0.0]);
    assert_eq!(num(&it, "n1"), [3.0]);
    assert_eq!(text(&it, "r1"), "call XXX now");
    assert_eq!(text(&it, "er"), "abc");
    assert_eq!(strs(&it, "sp"), ["a", "b", "c"]);
    assert_eq!((text(&it, "eb"), text(&it, "ea")), ("key".into(), "value".into()));
    assert_eq!(strs(&it, "bt"), ["a", "bb"]);
    assert_eq!(strs(&it, "bi"), ["[1]", "[22]"]);
    assert_eq!(strs(&it, "w"), ["file1.txt", "file2.csv"]);
    assert_eq!(num(&it, "ci"), [1.0]);
    assert_eq!(strs(&it, "cl"), ["-", "_"]);
    assert_eq!(strs(&it, "rg"), ["x=1", "y=22"]);
    assert_eq!(text(&it, "am"), "aaa");
    assert_eq!(text(&it, "la"), "30");
    assert_eq!(text(&it, "tb"), "start");
    assert_eq!(strs(&it, "op"), ["color", "colr"]);
    assert_eq!(text(&it, "ex"), "e");
    assert_eq!(num(&it, "plain"), [1.0]);
    assert!(err_in(&mut it, "regexpPattern(\"(\")").contains("regexpPattern"));
}

#[test]
fn caught_errors_are_mexception_objects() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"try, error("a:b", "boom %d", 3), catch ME, end
           cls = class(ME); id = ME.identifier; msg = ME.message; ia = isa(ME, "MException"); is = isstruct(ME);
           try, ME.rethrow(), catch e2, m2 = e2.message; end
           try, error(ME), catch e3, m3 = e3.identifier + " " + e3.message; end
           M = MException("x:y", "outer"); M = M.addCause(ME); nc = numel(M.cause); rep = M.getReport();
           try, throw(M), catch e4, c4 = class(e4); end
           old = struct("message", 'plain', "identifier", "p:q");
           try, rethrow(old), catch e5, m5 = e5.message; end
           hasf = isfield(ME, "message");"#,
    );
    assert_eq!(text(&it, "cls"), "MException");
    assert_eq!((text(&it, "id"), text(&it, "msg")), ("a:b".into(), "boom 3".into()));
    assert_eq!((num(&it, "ia"), num(&it, "is")), (vec![1.0], vec![0.0]));
    assert_eq!(text(&it, "m2"), "boom 3");
    assert_eq!(text(&it, "m3"), "a:b boom 3");
    assert_eq!(num(&it, "nc"), [1.0]);
    assert_eq!(text(&it, "rep"), "outer\n\nCaused by:\n    boom 3");
    assert_eq!(text(&it, "c4"), "MException");
    assert_eq!(text(&it, "m5"), "plain");
    assert_eq!(num(&it, "hasf"), [1.0]);
}

#[test]
fn strcmp_compares_each_element_of_a_string_array() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        r#"c = strsplit("a,o_x,b", ","); s1 = strcmp(c, "o_x"); s2 = strcmp("o_x", c); k = find(strcmp(c, "b"));
           s3 = strcmp(["a" "b"], ["a" "c"]); s4 = strcmp({'a', 'b'}, ["a" "x"]); s5 = strcmp("a", "a"); s6 = strcmp('a', 1);
           s7 = strcmp([missing "a"], [missing "a"]); s8 = strcmp({'a', 1}, 'a'); cls = class(s1);"#,
    );
    assert_eq!(num(&it, "s1"), [0.0, 1.0, 0.0]);
    assert_eq!(num(&it, "s2"), [0.0, 1.0, 0.0]);
    assert_eq!(num(&it, "k"), [3.0]);
    assert_eq!(num(&it, "s3"), [1.0, 0.0]);
    assert_eq!(num(&it, "s4"), [1.0, 0.0]);
    assert_eq!((num(&it, "s5"), num(&it, "s6")), (vec![1.0], vec![0.0]));
    assert_eq!(num(&it, "s7"), [0.0, 1.0]);
    assert_eq!(num(&it, "s8"), [1.0, 0.0]);
    assert_eq!(text(&it, "cls"), "logical");
    assert!(err_in(&mut it, "strcmp([\"a\" \"b\"], [\"a\" \"b\" \"c\"])").contains("elements"));
}
