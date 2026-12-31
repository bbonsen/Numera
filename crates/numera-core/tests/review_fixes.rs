//! Regression tests for the findings of the review of 0.5.0 (IDs as in that review:
//! LA = language, CR = crashes, GL = everyday language gaps, GP = performance).

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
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
fn err(src: &str) -> String {
    Interpreter::new().eval(src).unwrap_err().message
}

#[test]
fn la1_end_inside_brackets_and_parentheses_of_an_index() {
    let it = run(
        "x = 10:10:50; a = x([1 end]); b = x((end + 1) / 2); A = magic(4); c = A(end, [1 end]);\n\
         y = x; y([1 end]) = 0; d = x(min(end, 10)); e = x([end; 1]); f = x(end - [0 1]);\n\
         g = @(v) v(end); h = g([4 5 6]); k = x(numel(x(1:end)));",
    );
    assert_eq!(num(&it, "a"), [10.0, 50.0]);
    assert_eq!(num(&it, "b"), [30.0]);
    assert_eq!(num(&it, "c"), [4.0, 1.0]);
    assert_eq!(num(&it, "y"), [0.0, 20.0, 30.0, 40.0, 0.0]);
    assert_eq!(num(&it, "d"), [50.0]);
    assert_eq!(num(&it, "e"), [50.0, 10.0]);
    assert_eq!(num(&it, "f"), [50.0, 40.0]);
    assert_eq!(num(&it, "h"), [6.0]);
    assert_eq!(num(&it, "k"), [50.0]);
    // outside an index `end` is still a keyword
    assert!(err("x = [1 end];").contains("end"));
}

#[test]
fn la2_block_comments() {
    let it = run("x = 1;\n%{\nx = 2;\n%}\ny = 3;\n  #{\n  %{\n  x = 4;\n  %}\n  x = 5;\n  #}\nz = x + y; % not %{ a block\n");
    assert_eq!(num(&it, "x"), [1.0]);
    assert_eq!(num(&it, "z"), [4.0]);
    // `%{` with more on the line is an ordinary comment
    let it = run("x = 1;\n%{ not a block\nx = 2;\n");
    assert_eq!(num(&it, "x"), [2.0]);
    // line numbers after a block comment are right
    let e = Interpreter::new().eval("%{\na\nb\n%}\nerror('here');").unwrap_err();
    assert_eq!(e.line, Some(5));
}

#[test]
fn la4_function_files_without_end() {
    let dir = std::env::temp_dir().join(format!("numera_la4_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("noend.m"), "function r=noend(x)\nr=x*2;\n").unwrap();
    std::fs::write(dir.join("twofns.m"), "function r = twofns(x)\n  if x > 0\n    r = helper(x);\n  else\n    r = 0;\n  end\nfunction y = helper(x)\n  y = x + 100;\n").unwrap();
    let mut it = Interpreter::new();
    it.set_search_path(vec![dir.clone()]);
    it.eval("a = noend(3); b = twofns(1); c = twofns(-1);").unwrap();
    assert_eq!(num(&it, "a"), [6.0]);
    assert_eq!(num(&it, "b"), [101.0]);
    assert_eq!(num(&it, "c"), [0.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run `src` on a thread with a 2 MB stack in a release build (debug builds have frames
/// several times larger: 32 MB there; the CLI's main thread has 8 MB) and give `x`, or
/// the error message.
fn on_small_stack(src: String) -> Result<f64, String> {
    let mb = if cfg!(debug_assertions) { 32 } else { 2 };
    std::thread::Builder::new()
        .stack_size(mb << 20)
        .spawn(move || {
            let mut it = Interpreter::new();
            it.eval(&src).map_err(|e| e.message)?;
            Ok(it.get_var("x").unwrap().to_matrix().unwrap().data[0])
        })
        .unwrap()
        .join()
        .expect("no stack overflow")
}

#[test]
fn cr3_deep_input_is_an_error_not_a_crash() {
    let rep = |s: &str, n: usize| s.repeat(n);
    // long left-associative chains work
    assert_eq!(on_small_stack(format!("x = {};", vec!["1"; 5000].join(" + "))), Ok(5000.0));
    assert_eq!(on_small_stack(format!("x = 2{};", rep(" * 1", 5000))), Ok(2.0));
    // nesting up to the limit works
    assert_eq!(on_small_stack(format!("x = {}1{};", rep("(", 190), rep(")", 190))), Ok(1.0));
    assert_eq!(on_small_stack(format!("v = 1; x = {}1{};", rep("v(", 190), rep(")", 190))), Ok(1.0));
    assert_eq!(on_small_stack(format!("x = {}1{};", rep("abs(", 190), rep(")", 190))), Ok(1.0));
    // beyond it: an error
    for src in [
        format!("x = {};", vec!["1"; 20_000].join(" + ")),
        format!("x = {}1{};", rep("(", 3000), rep(")", 3000)),
        format!("x = {}1;", rep("-", 5000)),
        format!("x = {}1{};", rep("[", 3000), rep("]", 3000)),
        format!("x = {}1{};", rep("{", 3000), rep("}", 3000)),
    ] {
        let e = on_small_stack(src).unwrap_err();
        assert!(e.contains("too deeply") || e.contains("too long"), "{e}");
    }
}

#[test]
fn la6_smaller_differences() {
    let it = run(
        "s = 0; for i = 1:1e12, s = s + 1; if i == 3, break; end, end\n\
         q = 0:0.1:0.3; t1 = q(end) == 0.3; t2 = q(2) == 0.1; r = 1:-0.1:0.5; t3 = r(end) == 0.5; n = numel(0:0.1:1);\n\
         m = 0:0.25:1;\n\
         A = magic(3); sr = size(A([1 0 1] == 1)); sc = size(A([1; 0; 1] == 1)); sm = size(A(A > 4)); v = 1:3; sv = size(v([1 0 1] == 1));\n\
         d = sprintf('%d', 'a'); d3 = sprintf('%d,', 'abc'); ds = sprintf('%s', 'abc');\n\
         z = sum([1 2 3], 1e308); z2 = max([4 5], [], 1e300);\n\
         t0 = tic; el = toc(t0);",
    );
    assert_eq!(num(&it, "s"), [3.0]);
    assert_eq!(num(&it, "t1"), [1.0], "0:0.1:0.3 ends at 0.3");
    assert_eq!(num(&it, "t2"), [1.0]);
    assert_eq!(num(&it, "t3"), [1.0]);
    assert_eq!(num(&it, "n"), [11.0]);
    assert_eq!(num(&it, "m"), [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!(num(&it, "sr"), [1.0, 2.0], "a row mask gives a row");
    assert_eq!(num(&it, "sc"), [2.0, 1.0]);
    assert_eq!(num(&it, "sm"), [5.0, 1.0]);
    assert_eq!(num(&it, "sv"), [1.0, 2.0]);
    assert_eq!(text(&it, "d"), "97");
    assert_eq!(text(&it, "d3"), "97,98,99,");
    assert_eq!(text(&it, "ds"), "abc");
    assert_eq!(num(&it, "z"), [1.0, 2.0, 3.0]);
    assert_eq!(num(&it, "z2"), [4.0, 5.0]);
    assert!(num(&it, "el")[0] >= 0.0);
    // a range that is materialised still has a limit
    assert!(err("x = 1:1e12;").contains("too large"));
}

#[test]
fn gl3_printf_conversions() {
    let it = run(
        "a = sprintf('%x %X %o', 255, 255, 8); b = sprintf('%*d|', 5, 42); c = sprintf('%-*d|', 4, 7);\n\
         d = sprintf('%.*f', 2, pi); e = sprintf('%+d %+.1f', 5, 2); f = sprintf('%5s|%-5s|', 'ab', 'cd');\n\
         g = sprintf('%d', 1.5); h = sprintf('%s', 65); k = sprintf('%08.3f', -pi); l = sprintf('%.2s', 'abc');\n\
         m = sprintf('%x', -1); n = sprintf('%ld', 12);",
    );
    assert_eq!(text(&it, "a"), "ff FF 10");
    assert_eq!(text(&it, "b"), "   42|");
    assert_eq!(text(&it, "c"), "7   |");
    assert_eq!(text(&it, "d"), "3.14");
    assert_eq!(text(&it, "e"), "+5 +2.0");
    assert_eq!(text(&it, "f"), "   ab|cd   |");
    assert_eq!(text(&it, "g"), "1.500000e+00");
    assert_eq!(text(&it, "h"), "A");
    assert_eq!(text(&it, "k"), "-003.142");
    assert_eq!(text(&it, "l"), "ab");
    assert_eq!(text(&it, "m"), "-1.000000e+00");
    assert_eq!(text(&it, "n"), "12");
}

#[test]
fn la4_typed_code_still_needs_end() {
    // the console waits for `end` while a function is being typed
    let e = numera_core::parser::parse("function y = f(x)\n  y = x;\n").unwrap_err();
    assert!(e.message.starts_with("Missing `end`"), "{}", e.message);
}

#[test]
fn gl1_arrays() {
    let it = run(
        "a = fliplr([1 2 3]); b = flipud([1; 2]); c = fliplr('abc'); d = flip({1, 'x', 3}); d1 = d{1};\n\
         e = rot90([1 2; 3 4]); e2 = rot90([1 2 3]); e3 = rot90([1 2; 3 4], 2); e4 = rot90([1 2; 3 4], -1);\n\
         f = sub2ind([3 4], [2 3], [3 4]); [r, cc] = ind2sub([3 4], [8 12]); [lin] = ind2sub([3 4], 8);\n\
         g = mat2cell(magic(4), [2 2], [3 1]); g21 = g{2, 1}; h = logical([2 0 -1]); k = flip(int64([1 2 3]));\n\
         m = flip([1 2; 3 4], 2); n = flip(reshape(1:8, 2, 2, 2), 3);",
    );
    assert_eq!(num(&it, "a"), [3.0, 2.0, 1.0]);
    assert_eq!(num(&it, "b"), [2.0, 1.0]);
    assert_eq!(text(&it, "c"), "cba");
    assert_eq!(num(&it, "d1"), [3.0]);
    assert_eq!(num(&it, "e"), [2.0, 1.0, 4.0, 3.0]);
    assert_eq!(it.get_var("e2").unwrap().size(), (3, 1));
    assert_eq!(num(&it, "e2"), [3.0, 2.0, 1.0]);
    assert_eq!(num(&it, "e3"), [4.0, 2.0, 3.0, 1.0]);
    assert_eq!(num(&it, "e4"), [3.0, 4.0, 1.0, 2.0]);
    assert_eq!(num(&it, "f"), [8.0, 12.0]);
    assert_eq!(num(&it, "r"), [2.0, 3.0]);
    assert_eq!(num(&it, "cc"), [3.0, 4.0]);
    assert_eq!(num(&it, "lin"), [8.0]);
    assert_eq!(num(&it, "g21"), [9.0, 4.0, 7.0, 14.0, 6.0, 15.0]);
    assert!(matches!(it.get_var("h"), Some(Value::Bool(_))));
    assert_eq!(num(&it, "h"), [1.0, 0.0, 1.0]);
    assert!(matches!(it.get_var("k"), Some(Value::Typed(_))));
    assert_eq!(num(&it, "m"), [2.0, 4.0, 1.0, 3.0]);
    assert_eq!(num(&it, "n"), [5.0, 6.0, 7.0, 8.0, 1.0, 2.0, 3.0, 4.0]);
    assert!(err("x = logical(NaN);").contains("NaN"));
}

#[test]
fn gl1_text() {
    let it = run(
        "a = strfind('abcabc', 'bc'); b = strfind('aaa', 'aa'); n0 = numel(strfind('abc', 'z'));\n\
         c = strcmpi('ABC', 'abc'); d = strncmp('abcdef', 'abcxyz', 3); d2 = strncmp({'ab1', 'cd'}, 'ab', 2); d3 = strncmpi('ABx', 'aby', 2);\n\
         [t, rest] = strtok('  hello world'); [t2, r2] = strtok('a,b,c', ',');\n\
         x = sscanf('3 4 5', '%d'); y = sscanf('x=1.5,y=2', 'x=%f,y=%f'); z = sscanf('ff 10', '%x'); w = sscanf('abc', '%s');\n\
         v = sscanf('1,2,3', '%d,'); u = sscanf('7 skip 8', '%d %*s %d'); lim = sscanf('1 2 3 4', '%d', 2);\n\
         i2 = int2str(2.7); s = isspace('a b'); l = isletter('a1b');\n\
         db = dec2bin(5); db2 = dec2bin([1 5], 4); bd = bin2dec('101'); dh = dec2hex(255); hd = hex2dec('FF'); bl = ['[' blanks(3) ']'];",
    );
    assert_eq!(num(&it, "a"), [2.0, 5.0]);
    assert_eq!(num(&it, "b"), [1.0, 2.0]);
    assert_eq!(num(&it, "n0"), [0.0]);
    assert_eq!(num(&it, "c"), [1.0]);
    assert_eq!(num(&it, "d"), [1.0]);
    assert_eq!(num(&it, "d2"), [1.0, 0.0]);
    assert_eq!(num(&it, "d3"), [1.0]);
    assert_eq!(text(&it, "t"), "hello");
    assert_eq!(text(&it, "rest"), " world");
    assert!(matches!(it.get_var("rest"), Some(Value::Char(_))), "characters in, characters out");
    assert_eq!(text(&it, "t2"), "a");
    assert_eq!(text(&it, "r2"), ",b,c");
    assert_eq!(num(&it, "x"), [3.0, 4.0, 5.0]);
    assert_eq!(num(&it, "y"), [1.5, 2.0]);
    assert_eq!(num(&it, "z"), [255.0, 16.0]);
    assert_eq!(text(&it, "w"), "abc");
    assert_eq!(num(&it, "v"), [1.0, 2.0, 3.0]);
    assert_eq!(num(&it, "u"), [7.0, 8.0]);
    assert_eq!(num(&it, "lim"), [1.0, 2.0]);
    assert_eq!(text(&it, "i2"), "3");
    assert_eq!(num(&it, "s"), [0.0, 1.0, 0.0]);
    assert_eq!(num(&it, "l"), [1.0, 0.0, 1.0]);
    assert_eq!(text(&it, "db"), "101");
    assert_eq!(it.get_var("db2").unwrap().size(), (2, 4));
    assert_eq!(num(&it, "bd"), [5.0]);
    assert_eq!(text(&it, "dh"), "FF");
    assert_eq!(num(&it, "hd"), [255.0]);
    assert_eq!(text(&it, "bl"), "[   ]");
}

#[test]
fn gl3_g_conversion_follows_c() {
    let it = run("a = sprintf('%g|%g|%g|%.15g|%.3g|%g|%g|%G|%g|%g', 0.5, 1e-11, 123456789, 1e-10, 2, 100000, 1e6, 1e-20, 9.9999995, 0.0001);");
    assert_eq!(text(&it, "a"), "0.5|1e-11|1.23457e+08|1e-10|2|100000|1e+06|1E-20|10|0.0001");
}

#[test]
fn gl1_maths_and_functions() {
    let it = run(
        "a = gcd(12, 18); b = lcm([4 6], 6); c = primes(20); d = isprime([1 2 9 11]); e = nthroot(-27, 3); e2 = nthroot(16, 4);\n\
         f = log1p(1e-10); g = expm1(1e-10); h = [sind(180) cosd(90) sind(30) tand(45) cosd(0)];\n\
         f1 = func2str(@(x) x.^2 + 1); f2 = func2str(@sin); f3 = func2str(@(a, b) -(a + b) * 2); f4 = func2str(@(v) v(end) + [1 2]);\n\
         q = str2func('@(t) t * 3'); q4 = q(4); qs = str2func('abs'); q5 = qs(-5);\n\
         s.a = 1; s.b = 2; sf = structfun(@(v) v * 10, s); sf2 = structfun(@(v) [v v], s, 'UniformOutput', false); sfb = sf2.b;\n\
         p = plus(1, 2); mi = minus(5, 3); ti = times([1 2], [3 4]); rd = rdivide(6, 4); pw = power(2, [1 2 3]);\n\
         n = not([1 0]); mt = mtimes([1 2], [3; 4]); um = uminus(3); cmp = [eq(1, 1) ne(1, 1) lt(1, 2) ge(1, 2)]; ct = ctranspose([1 2]);\n\
         r = cellfun(@plus, {1, 2}, {10, 20});",
    );
    assert_eq!(num(&it, "a"), [6.0]);
    assert_eq!(num(&it, "b"), [12.0, 6.0]);
    assert_eq!(num(&it, "c"), [2.0, 3.0, 5.0, 7.0, 11.0, 13.0, 17.0, 19.0]);
    assert_eq!(num(&it, "d"), [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(num(&it, "e"), [-3.0]);
    assert_eq!(num(&it, "e2"), [2.0]);
    assert!((num(&it, "f")[0] - (1e-10 - 5e-21)).abs() < 1e-25, "log1p keeps the small term");
    assert!((num(&it, "g")[0] - (1e-10 + 5e-21)).abs() < 1e-25);
    assert_eq!(num(&it, "h"), [0.0, 0.0, 0.5, 1.0, 1.0]);
    assert_eq!(text(&it, "f1"), "@(x)x.^2+1");
    assert_eq!(text(&it, "f2"), "sin");
    assert_eq!(text(&it, "f3"), "@(a,b)-(a+b)*2");
    assert_eq!(text(&it, "f4"), "@(v)v(end)+[1,2]");
    assert_eq!(num(&it, "q4"), [12.0]);
    assert_eq!(num(&it, "q5"), [5.0]);
    assert_eq!(num(&it, "sf"), [10.0, 20.0]);
    assert_eq!(num(&it, "sfb"), [2.0, 2.0]);
    assert_eq!(num(&it, "p"), [3.0]);
    assert_eq!(num(&it, "mi"), [2.0]);
    assert_eq!(num(&it, "ti"), [3.0, 8.0]);
    assert_eq!(num(&it, "rd"), [1.5]);
    assert_eq!(num(&it, "pw"), [2.0, 4.0, 8.0]);
    assert_eq!(num(&it, "n"), [0.0, 1.0]);
    assert_eq!(num(&it, "mt"), [11.0]);
    assert_eq!(num(&it, "um"), [-3.0]);
    assert_eq!(num(&it, "cmp"), [1.0, 0.0, 1.0, 0.0]);
    assert_eq!(it.get_var("ct").unwrap().size(), (2, 1));
    assert_eq!(num(&it, "r"), [11.0, 22.0]);
}

#[test]
fn gl1_program_control() {
    let mut it = Interpreter::new();
    let (out, e) = it.run("assert(1 == 1); assert(all([1 2] > 0)); warning('careful %d', 3); warning('off', 'all');");
    assert!(e.is_none(), "{e:?}");
    assert_eq!(out, "Warning: careful 3\n");
    assert_eq!(err("assert(1 == 2)"), "Assertion failed.");
    assert_eq!(err("assert(false, 'bad value %d', 7)"), "bad value 7");
    let e = Interpreter::new().eval("assert([1 0], 'my:id', 'no %s', 'way')").unwrap_err();
    assert_eq!(e.message, "no way");
    assert_eq!(e.info.identifier.as_deref(), Some("my:id"));
    let t = std::time::Instant::now();
    run("pause(0.1); pause; pause('on');");
    assert!(t.elapsed().as_secs_f64() >= 0.09);
}

#[test]
fn gp3_output_reaches_the_sink_as_it_is_printed() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut it = Interpreter::new();
    let s = seen.clone();
    it.set_output_sink(move |t| s.borrow_mut().push(t.to_string()));
    // the second disp happens after the first has reached the sink
    it.eval("function check(n)\n  global count\n  count = n;\nend\ndisp('start'); x = 1:3; disp('done')").unwrap();
    assert_eq!(seen.borrow().concat(), "start\ndone\n");
    let (out, _) = it.run("disp(5)");
    assert_eq!(out, "", "nothing is kept back for run() to return");
    assert_eq!(seen.borrow().last().map(String::as_str), Some("5\n"));
    it.clear_output_sink();
    let (out, _) = it.run("disp(6)");
    assert_eq!(out, "6\n");
}

#[test]
fn gl2_format() {
    let shown = |src: &str| {
        let mut it = Interpreter::new();
        let (out, e) = it.run(src);
        assert!(e.is_none(), "{src}: {e:?}");
        out
    };
    assert_eq!(shown("x = pi"), "x = 3.1416\n");
    assert_eq!(shown("format long\nx = pi"), "x = 3.141592653589793\n");
    assert_eq!(shown("format('long'); disp(pi)"), "3.141592653589793\n");
    assert_eq!(shown("format shortG\nx = pi, y = 123456.789"), "x = 3.1416\ny = 1.2346e+05\n");
    assert_eq!(shown("format longG\nx = pi"), "x = 3.14159265358979\n");
    assert_eq!(shown("format shortE\nx = pi"), "x = 3.1416e+00\n");
    assert_eq!(shown("format longE\nx = pi"), "x = 3.141592653589793e+00\n");
    assert_eq!(shown("format long\nx = 3"), "x = 3\n", "whole numbers stay whole");
    assert_eq!(shown("format long\nformat\nx = pi"), "x = 3.1416\n");
    assert_eq!(shown("format long\nformat short\nx = pi"), "x = 3.1416\n");
    assert_eq!(shown("format compact\nx = pi"), "x = 3.1416\n");
    assert!(shown("format long\nz = 1/3 + 2i/3").contains("0.3333333333333333 + 0.6666666666666666i"));
    assert!(err("format bogus").contains("unknown style"));
    // a new interpreter starts in the default format
    shown("format long");
    assert_eq!(shown("x = pi"), "x = 3.1416\n");
}

#[test]
fn gp1_element_assignment_keeps_value_semantics() {
    let it = run(
        "c = {1, 2, 3}; d = c; c{2} = 20; c(3) = {30}; c{4} = 40; c{1}(2) = 5; e = c; c{end + 1} = 50;\n\
         s = struct('a', {1, 2}); t = s; s(2).a = 22; s(1).a(3) = 9; q.p = s; q.p(2).a = 7;\n\
         x = int8([1 2 3]); y = x; x(2) = 300; x(3) = -2.5; z = x(2);\n\
         m = {1, 2; 3, 4}; m{2, 1} = 'x'; m2 = m{2, 1};\n\
         g = {1, 2}; try, g{1}(0) = 5; catch, end; g1 = g{1};",
    );
    let cs = |name: &str| match it.get_var(name).unwrap() {
        Value::Cell(c) => c.data.iter().map(|v| v.to_matrix().unwrap().data).collect::<Vec<_>>(),
        v => panic!("{name} is {v:?}"),
    };
    assert_eq!(cs("d"), [vec![1.0], vec![2.0], vec![3.0]]);
    assert_eq!(cs("c"), [vec![1.0, 5.0], vec![20.0], vec![30.0], vec![40.0], vec![50.0]]);
    assert_eq!(cs("e").len(), 4);
    assert_eq!(it.get_var("c").unwrap().size(), (1, 5));
    assert_eq!(num(&run("s = struct('a', {1, 2}); t = s; s(2).a = 22; v = t(2).a;"), "v"), [2.0]);
    let it2 = run("s = struct('a', {1, 2}); s(1).a(3) = 9; s(2).a = 22; a1 = s(1).a; a2 = s(2).a; q.p = s; q.p(2).a = 7; b = q.p(2).a; c = s(2).a;");
    assert_eq!(num(&it2, "a1"), [1.0, 0.0, 9.0]);
    assert_eq!(num(&it2, "a2"), [22.0]);
    assert_eq!(num(&it2, "b"), [7.0]);
    assert_eq!(num(&it2, "c"), [22.0]);
    assert_eq!(num(&it, "y"), [1.0, 2.0, 3.0]);
    assert_eq!(num(&it, "x"), [1.0, 127.0, -3.0], "int8 saturates and rounds half away from zero");
    assert!(matches!(it.get_var("z"), Some(Value::Typed(_))));
    assert_eq!(text(&it, "m2"), "x");
    assert_eq!(num(&it, "g1"), [1.0], "a failed assignment leaves the element as it was");
    // a new field still reaches every element
    let it3 = run("s = struct('a', {1, 2}); s(2).b = 5; n = numel(fieldnames(s)); e = isempty(s(1).b);");
    assert_eq!(num(&it3, "n"), [2.0]);
    assert_eq!(num(&it3, "e"), [1.0]);
}

#[test]
fn gp1_filling_large_arrays_in_a_loop_takes_linear_time() {
    let t = std::time::Instant::now();
    let it = run(
        "n = 100000; c = cell(1, n); s = struct('a', cell(1, n)); x = zeros(1, n, 'int32'); d = {};\n\
         for k = 1:n\n  c{k} = k; s(k).a = k; x(k) = k; d{end + 1} = k;\nend\n\
         y = 1:n; y(mod(y, 2) == 0) = []; c(mod(1:n, 2) == 0) = [];\n\
         r = [c{end}, s(end).a, double(x(end)), d{end}, numel(y), numel(c)];",
    );
    assert_eq!(num(&it, "r"), [99999.0, 100000.0, 100000.0, 100000.0, 50000.0, 50000.0]);
    // copying the array on every assignment took minutes here
    assert!(t.elapsed().as_secs() < 20, "took {:?}", t.elapsed());
}
