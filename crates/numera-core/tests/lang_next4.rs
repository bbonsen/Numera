//! Phase 1, part 4: do…until, unwind_protect, global and persistent variables, eval,
//! evalin/assignin, narginchk/nargoutchk, nargin(f), and multi-row character matrices.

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
fn do_until_and_unwind_protect() {
    let it = run(
        "k = 0; do\n k = k + 1;\n if k == 2, continue, end\nuntil k >= 4\n\
         n = 0; do n = n + 1; until n == 3\n\
         m = 0; do\n m = m + 1;\n if m == 5, break, end\nuntil false\n\
         log = '';\n\
         function r = f(x)\n  global trace\n  r = 0;\n  unwind_protect\n    for i = 1:10\n      if i == x, r = i; return; end\n    end\n  unwind_protect_cleanup\n    trace = [trace, 'c'];\n  end_unwind_protect\nend\n\
         global trace\n trace = '';\n a = f(3);\n\
         try\n  unwind_protect\n    error('boom');\n  unwind_protect_cleanup\n    trace = [trace, 'd'];\n  end_unwind_protect\ncatch e\n  msg = e.message;\nend\n\
         for j = 1:3\n  unwind_protect\n    if j == 2, break; end\n  unwind_protect_cleanup\n    trace = [trace, 'b'];\n  end_unwind_protect\nend\n\
         for q = 1:3\n  try\n    if q == 2, break; end\n  catch\n  end\nend",
    );
    assert_eq!(num(&it, "k"), [4.0], "continue in do…until goes to the test");
    assert_eq!(num(&it, "n"), [3.0]);
    assert_eq!(num(&it, "m"), [5.0]);
    assert_eq!(num(&it, "a"), [3.0], "return inside unwind_protect");
    assert_eq!(text(&it, "msg"), "boom", "the error passes through after cleanup");
    assert_eq!(text(&it, "trace"), "cdbb", "cleanup runs on return, error and break");
    assert_eq!((num(&it, "j"), num(&it, "q")), (vec![2.0], vec![2.0]));
    // an error in the cleanup wins; do is still usable as a field and variable name elsewhere
    assert!(err("unwind_protect\n  error('first');\nunwind_protect_cleanup\n  error('second');\nend_unwind_protect").contains("second"));
    let it = run("s.do = 1; x = s.do;");
    assert_eq!(num(&it, "x"), [1.0]);
}

#[test]
fn global_and_persistent_variables() {
    let it = run(
        "function c = counter()\n  persistent n\n  if isempty(n), n = 0; end\n  n = n + 1;\n  c = n;\nend\n\
         function bump()\n  global G\n  G = G + 10;\nend\n\
         function r = readg()\n  global G\n  r = G;\nend\n\
         function r = other()\n  persistent n\n  if isempty(n), n = 100; end\n  n = n + 1;\n  r = n;\nend\n\
         counter(); counter(); c = counter(); o = other();\n\
         global G\n G = 1; bump(); g = G; r = readg();\n\
         function r = local_g()\n  G = 5;\n  r = G;\nend\n\
         l = local_g(); g2 = G;\n\
         clear functions; c2 = counter();\n\
         clear G; ex = exist('G'); global G; g3 = G;\n\
         clear global; global G; g4 = isempty(G);",
    );
    assert_eq!(num(&it, "c"), [3.0], "persistent keeps its value between calls");
    assert_eq!(num(&it, "o"), [101.0], "each function has its own persistent n");
    assert_eq!((num(&it, "g"), num(&it, "r")), (vec![11.0], vec![11.0]));
    assert_eq!((num(&it, "l"), num(&it, "g2")), (vec![5.0], vec![11.0]), "an undeclared G is local");
    assert_eq!(num(&it, "c2"), [1.0], "clear functions resets persistent variables");
    assert_eq!((num(&it, "ex"), num(&it, "g3")), (vec![0.0], vec![11.0]), "clear x only removes the link");
    assert_eq!(num(&it, "g4"), [1.0], "clear global forgets the values");
    assert!(err("persistent p").contains("inside a function"));
}

#[test]
fn eval_evalin_assignin_and_argument_checks() {
    let it = run(
        "function setit()\n  assignin('caller', 'fromcallee', 7);\n  assignin('base', 'inbase', 8);\n  v = evalin('caller', 'secret');\n  assignin('caller', 'seen', v);\nend\n\
         function r = outer()\n  secret = 42;\n  setit();\n  r = fromcallee + seen;\nend\n\
         function r = needs(a, b, varargin)\n  narginchk(2, 3);\n  r = nargin;\nend\n\
         function [a, b] = two()\n  nargoutchk(1, 2);\n  a = 1; b = 2;\nend\n\
         o = outer(); x = eval('2 + 3'); eval('y = 6;'); eval('error(''bad'')', 'z = 1;');\n\
         w = evalin('base', 'x * 2'); n2 = needs(1, 2);\n\
         counts = [nargin('needs'), nargout('needs'), nargin(@(p, q) p), nargout('two'), nargin(@needs)];",
    );
    assert_eq!(num(&it, "o"), [49.0]);
    assert_eq!(num(&it, "inbase"), [8.0]);
    assert_eq!((num(&it, "x"), num(&it, "y"), num(&it, "z")), (vec![5.0], vec![6.0], vec![1.0]));
    assert_eq!(num(&it, "w"), [10.0]);
    assert_eq!(num(&it, "n2"), [2.0]);
    assert_eq!(num(&it, "counts"), [-3.0, 1.0, 2.0, 2.0, -3.0]);
    let f = "function r = needs(a, b, varargin)\n  narginchk(2, 3);\n  r = nargin;\nend\n";
    assert_eq!(err(&format!("{f}needs(1)")), "Not enough input arguments.");
    assert_eq!(err(&format!("{f}needs(1, 2, 3, 4)")), "Too many input arguments.");
    assert_eq!(err("function two()\n  nargoutchk(1, 2);\nend\ntwo()"), "Not enough output arguments.");
    assert!(err("narginchk(1, 2)").contains("inside a function"));
    assert!(err("assignin('there', 'x', 1)").contains("unknown workspace"));
    assert!(err("x = eval('a = 1; b = 2')").contains("single expression"));
}

#[test]
fn character_matrices() {
    let mut it = run(
        "s = ['ab'; 'cd']; sz = size(s); cls = class(s); r2 = s(2, :); c1 = s(:, 1); l3 = s(3); t = s'; tsz = size(t);\n\
         s(1, :) = 'xy'; r1 = s(1, :); u = [s, ['1'; '2']]; usz = size(u);\n\
         c = char('a', 'bcd'); csz = size(c); k = cellstr(c); k2 = k{1}; up = upper(c); ur = up(2, :);\n\
         m = char({'x', 'yz'}, \"w\"); msz = size(m); isc = ischar(c); eq = isequal(c, ['a  '; 'bcd']);\n\
         codes = double(char([72 105; 72 111])); cols = ''; for col = ['ab'; 'cd'], cols = [cols, col']; end\n\
         st = string(c); st2 = st(2); z = ['ab'; 'cd'] == 'c';",
    );
    assert_eq!((num(&it, "sz"), text(&it, "cls")), (vec![2.0, 2.0], "char".into()));
    assert_eq!((text(&it, "r2"), text(&it, "l3")), ("cd".into(), "b".into()));
    assert!(matches!(it.get_var("c1"), Some(Value::CharMat(m)) if (m.rows, m.cols) == (2, 1)));
    assert!(matches!(it.get_var("t"), Some(Value::CharMat(_))), "transpose keeps characters");
    assert_eq!(num(&it, "tsz"), [2.0, 2.0]);
    assert_eq!((text(&it, "r1"), num(&it, "usz")), ("xy".into(), vec![2.0, 3.0]));
    assert_eq!(num(&it, "csz"), [2.0, 3.0], "char pads rows with spaces");
    assert_eq!(text(&it, "k2"), "a", "cellstr removes the padding");
    assert_eq!(text(&it, "ur"), "BCD");
    assert_eq!((num(&it, "msz"), num(&it, "isc"), num(&it, "eq")), (vec![3.0, 2.0], vec![1.0], vec![1.0]));
    assert_eq!(num(&it, "codes"), [72.0, 72.0, 105.0, 111.0]);
    assert_eq!(text(&it, "cols"), "acbd", "a for loop visits columns");
    assert_eq!(text(&it, "st2"), "bcd");
    assert_eq!(num(&it, "z"), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(it.eval("x = ['ab'; 'cd']").unwrap(), "x =\n\nab\ncd\n\n");
    assert!(err("['a'; 'bcd']").contains("vertical dimensions mismatch"));
}

#[test]
fn in_place_indexing_keeps_matlab_semantics() {
    let it = run(
        "x = [5 6 7]; x(x(1) - 3) = 0; a = x;\n\
         r = []; for k = 1:3, r(end + 1) = k; end; rs = size(r);\n\
         c = zeros(2, 1); c(3) = 9; cs = size(c);\n\
         b = true(1, 2); b(2) = false; bc = class(b); b(1) = 2; bc2 = class(b);\n\
         d = [1 2]; d(2) = true; dc = class(d);\n\
         global calls\n calls = 0;\n\
         function k = idx()\n  global calls\n  calls = calls + 1;\n  k = 2;\nend\n\
         y = [1 2 3]; y(idx()) = 10; once = calls;\n\
         z = 1:3; z(5) = 1; zs = size(z);\n\
         M = zeros(2); M(2, 2) = 4; M(3, 1) = 1; ms = size(M); m22 = M(2, 2);\n\
         s = 0; v = 1:4; for k = 1:4, s = s + v(k) * v(end - k + 1); end\n\
         e = []; e(1) = 3; es = size(e);\n\
         w = 1:3; w(2) = 1i; wc = iscomplex(w);",
    );
    assert_eq!(num(&it, "a"), [5.0, 0.0, 7.0], "the index may read the variable itself");
    assert_eq!(num(&it, "rs"), [1.0, 3.0]);
    assert_eq!(num(&it, "cs"), [3.0, 1.0], "a column grows downwards");
    assert_eq!((text(&it, "bc"), text(&it, "bc2"), text(&it, "dc")), ("logical".into(), "double".into(), "double".into()));
    assert_eq!(num(&it, "once"), [1.0], "an index with a function call is evaluated once");
    assert_eq!(num(&it, "y"), [1.0, 10.0, 3.0]);
    assert_eq!(num(&it, "zs"), [1.0, 5.0]);
    assert_eq!((num(&it, "ms"), num(&it, "m22")), (vec![3.0, 2.0], vec![4.0]));
    assert_eq!(num(&it, "s"), [20.0]);
    assert_eq!(num(&it, "es"), [1.0, 1.0]);
    assert_eq!(num(&it, "wc"), [1.0]);
    assert!(err("x = [1 2]; y = x(3);").contains("out of bounds"));
    assert!(err("x = [1 2]; x(0) = 1;").contains("invalid"));
}

/// Reading or writing one element must not copy the array: a guard against the
/// interpreter going back to copying (the copying version took seconds here).
#[test]
fn indexing_in_a_loop_does_not_copy_the_array() {
    let mut it = Interpreter::new();
    it.eval("x = zeros(1, 1000000);").unwrap();
    let t = std::time::Instant::now();
    it.eval("s = 0; for k = 1:2000, x(k) = k; s = s + x(k); end").unwrap();
    let took = t.elapsed();
    assert_eq!(it.get_var("s").unwrap().to_matrix().unwrap().data, [2001000.0]);
    assert!(took.as_secs_f64() < 3.0, "2000 element reads and writes on a 10^6 array took {took:?}");
}

#[test]
fn compound_assignment() {
    let it = run(
        "x = 1; x += 4; x -= 1; x *= 3; x /= 2; x ^= 2;\n\
         k = 0; for i = 1:5, k++; end, k--;\n\
         v = zeros(1, 3); for i = 1:3, v(i) += i; v(end) += 1; end\n\
         s.count = 0; for i = 1:4, s.count += i; end\n\
         t.inner.list = [1 2]; t.inner.list(2) *= 10;\n\
         c = {1, 'a'}; c{1} -= 3;\n\
         m.(\"dyn\") = 2; m.(\"dyn\") ^= 3;\n\
         n = int16(30000); n += 10000;",
    );
    assert_eq!(num(&it, "x"), [36.0]);
    assert_eq!(num(&it, "k"), [4.0]);
    assert_eq!(num(&it, "v"), [1.0, 2.0, 6.0]);
    assert_eq!(num(&it, "n"), [32767.0], "an integer saturates");
    let it2 = run("function r = t_()\n r = 1; r += 1;\nend\ns.count = 0; for i = 1:4, s.count += i; end, a = s.count; b = t_();");
    assert_eq!(num(&it2, "a"), [10.0]);
    assert_eq!(num(&it2, "b"), [2.0]);
    // printing: without `;` the new value is shown
    let mut it3 = Interpreter::new();
    assert!(it3.eval("y = 1; y += 1").unwrap().contains("y = 2"));
    assert!(it3.eval("y++").unwrap().contains("y = 3"));
    // an undefined target is an error, as in Octave
    assert!(err("zz += 1").contains("zz"));
    // `++`/`--` with a space inside, or inside an expression, are not increments
    assert!(Interpreter::new().eval("q = 1; q + + 1").is_ok());
    assert!(Interpreter::new().eval("q = 1; w = q++;").is_err());
}

#[test]
fn scalar_fast_paths_keep_semantics() {
    // the scalar paths must give the same classes and errors as the general ones
    let it = run(
        "b = true; b2 = b; b2 = false; nb = -true; lt = 1 < 2; nn = ~5; pl = +true;\n\
         s = 0; for k = 1:10, s = s + k * k - 1; end\n\
         x = 1:5; r = 0; for k = 1:5, r = r + x(k) * x(end - k + 1); end\n\
         A = zeros(3); for k = 1:9, A(mod(k - 1, 3) + 1, ceil(k / 3)) = k; end\n\
         g = []; for k = 1:4, g(end + 1) = k; end\n\
         p.v = 1; q = p; q.v = 5;\n\
         L = [true false]; L(2) = true; e = L(2);",
    );
    let class = |n: &str| it.get_var(n).unwrap().type_name();
    assert_eq!(class("b2"), "logical");
    assert_eq!(class("nb"), "double");
    assert_eq!(class("lt"), "logical");
    assert_eq!(class("nn"), "logical");
    assert_eq!(class("pl"), "logical");
    assert_eq!(class("L"), "logical");
    assert_eq!(class("e"), "logical");
    assert_eq!(num(&it, "s"), [375.0]);
    assert_eq!(num(&it, "r"), [35.0]);
    assert_eq!(num(&it, "A"), (1..=9).map(f64::from).collect::<Vec<_>>());
    assert_eq!(num(&it, "g"), [1.0, 2.0, 3.0, 4.0]);
    let mut it = it;
    assert_eq!(it.eval("disp(p.v)").unwrap().trim(), "1", "a struct copy is changed on its own");
    assert!(err("x = [1 2]; y = x(3);").contains("out of bounds"));
    assert!(err("x = [1 2]; y = x(0);").contains("Index 0 is invalid"));
    assert!(err("x = [1 2]; y = x(1.5);").contains("is invalid"));
    assert!(err("x = [1 2; 3 4]; y = x(3, 1);").contains("out of bounds") || err("x = [1 2; 3 4]; y = x(3, 1);").contains("Index"));
    assert!(err("x = int8(1):0.5:int8(3);").contains("whole numbers"));
}

#[test]
fn compound_assignment_evaluates_subscripts_once() {
    let it = run(
        "function i = nxt()\n  global cnt\n  cnt = cnt + 1;\n  i = cnt;\nend\n\
         global cnt\n cnt = 0;\n\
         x = [10 20 30 40]; x(nxt()) += 1;\n\
         a = cnt;\n\
         x(end - nxt()) += 100;\n\
         b = cnt;\n\
         c = {1, 2, 3}; c{nxt()} *= 5;\n\
         s.v = [0 0 0 0]; s.v(nxt()) -= 1;\n\
         d = cnt; c3 = c{3}; sv = s.v;\n\
         y = [1 2 3]; y(nxt() - 4)++;\n",
    );
    assert_eq!(num(&it, "a"), [1.0], "x(nxt()) += 1 calls nxt once");
    assert_eq!(num(&it, "b"), [2.0]);
    assert_eq!(num(&it, "x"), [11.0, 120.0, 30.0, 40.0], "end - 2 is element 2");
    assert_eq!(num(&it, "d"), [4.0]);
    assert_eq!(num(&it, "c3"), [15.0]);
    assert_eq!(num(&it, "sv"), [0.0, 0.0, 0.0, -1.0]);
    assert_eq!(num(&it, "y"), [2.0, 2.0, 3.0]);
    assert!(it.variables().iter().all(|(n, _)| !n.starts_with('#')), "no hidden variables are left");
}

#[test]
fn scalar_builtins_match_the_matrix_builtins() {
    // the direct scalar path must give exactly what the builtin gives on a matrix
    let ones = ["abs", "sqrt", "exp", "log", "log10", "log2", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "floor", "ceil", "fix", "round", "sign", "deg2rad", "rad2deg", "max", "min"];
    let twos = ["max", "min", "mod", "rem", "atan2", "hypot"];
    let xs = "[-3.5, -1, -0.5, 0, 0.5, 1, 2.5, 7, -7, Inf, -Inf, NaN, 1e300, -2.5]";
    let mut src = format!("xs = {xs}; bad = {{}};\n");
    for f in ones {
        src += &format!("for x = xs, a = {f}(x); b = {f}([x, x]); if ~(isequal(a, b(1)) || (isnan(a) && isnan(b(1)))) || ~strcmp(class(a), class(b)), bad{{end+1}} = sprintf('{f}(%g)', x); end, end\n");
    }
    for f in twos {
        src += &format!("for x = xs, for y = xs, a = {f}(x, y); b = {f}([x, x], [y, y]); if ~(isequal(a, b(1)) || (isnan(a) && isnan(b(1)))), bad{{end+1}} = sprintf('{f}(%g, %g)', x, y); end, end, end\n");
    }
    src += "n = numel(bad);";
    let it = run(&src);
    if num(&it, "n") != [0.0] {
        panic!("{}", it.get_var("bad").unwrap().display("bad"));
    }
}

#[test]
fn scalar_builtins_respect_shadowing_and_odd_arguments() {
    let it = run(
        "function y = mymax(a, b)\n  y = -1;\nend\n\
         a1 = sqrt(-4); a2 = abs(true); a3 = max(int8(3), 2); a4 = abs([-1 2]);\n\
         c = {-5}; a5 = abs(c{:}); s.v = -2; a6 = abs(s.v); a7 = mod(-7, 3) + rem(-7, 3);\n\
         abs = [10 20]; a8 = abs(2);",
    );
    assert!(matches!(it.get_var("a1"), Some(Value::Complex(_))), "sqrt(-4) is complex");
    assert_eq!(num(&it, "a2"), [1.0]);
    assert!(matches!(it.get_var("a2"), Some(Value::Num(_))), "abs(true) is a double");
    assert!(matches!(it.get_var("a3"), Some(Value::Typed(_))), "max(int8(3), 2) stays int8");
    assert_eq!(num(&it, "a4"), [1.0, 2.0]);
    assert_eq!(num(&it, "a5"), [5.0]);
    assert_eq!(num(&it, "a6"), [2.0]);
    assert_eq!(num(&it, "a7"), [1.0]);
    assert_eq!(num(&it, "a8"), [20.0], "a variable named abs is indexed");
    let it = run("function y = abs(x)\n  y = 42;\nend\nr = abs(-1) + 0;");
    assert_eq!(num(&it, "r"), [42.0], "a user function named abs wins over the builtin");
    assert!(err("x = max(1, 2, 3, 4);").contains("max"));
}

#[test]
fn int64_and_uint64_are_exact_beyond_2_to_53() {
    let shown = |src: &str, var: &str| {
        let it = run(src);
        it.get_var(var).unwrap().display(var).trim().to_string()
    };
    let cases: &[(&str, &str)] = &[
        ("x = intmax('int64');", "x = 9223372036854775807"),
        ("x = intmin('int64');", "x = -9223372036854775808"),
        ("x = intmax('uint64');", "x = 18446744073709551615"),
        ("x = intmax('int64') - 1;", "x = 9223372036854775806"),
        ("x = intmax('uint64') - 1;", "x = 18446744073709551614"),
        ("x = int64(2)^53 + 1;", "x = 9007199254740993"),
        ("x = int64(9007199254740992) + int64(3);", "x = 9007199254740995"),
        ("x = int64(2)^62 * 2;", "x = 9223372036854775807"),
        ("x = -intmin('int64');", "x = 9223372036854775807"),
        ("x = -(intmax('int64') - 5);", "x = -9223372036854775802"),
        ("x = (intmax('uint64') - 1) / 2;", "x = 9223372036854775807"),
        ("x = idivide(intmax('uint64') - 1, uint64(2));", "x = 9223372036854775807"),
        ("x = idivide(int64(-7), int64(2), 'floor');", "x = -4"),
        ("x = idivide(int64(-7), int64(2), 'ceil');", "x = -3"),
        ("x = idivide(int64(7), int64(2), 'round');", "x = 4"),
        ("x = int64(5) / int64(2);", "x = 3"),
        ("x = int64(-5) / int64(2);", "x = -3"),
        ("x = int64(7) / 0;", "x = 9223372036854775807"),
        ("x = int64(2)^0.5;", "x = 1"),
        ("v = [intmax('int64') - 1, 5]; x = v(1);", "x = 9223372036854775806"),
        ("v = [intmax('int64') - 1; 5]'; x = v(1);", "x = 9223372036854775806"),
        ("v = int64([1 2 3]); v(2) = intmax('int64') - 2; x = v(2);", "x = 9223372036854775805"),
        ("v = zeros(1, 2, 'int64'); v(4) = intmax('int64'); x = v(4) - 1;", "x = 9223372036854775806"),
        ("v = reshape([intmax('int64') - 1, 1, 2, 3], 2, 2); x = v(1, 1);", "x = 9223372036854775806"),
        ("v = repmat(intmax('uint64') - 1, 2, 2); x = v(2, 2);", "x = 18446744073709551614"),
        ("x = abs(intmin('int64') + 1);", "x = 9223372036854775807"),
        ("x = mod(intmax('int64'), int64(10));", "x = 7"),
        ("x = rem(-intmax('int64'), int64(10));", "x = -7"),
        ("x = bitand(intmax('uint64'), uint64(255));", "x = 255"),
        ("x = bitshift(uint64(1), 63);", "x = 9223372036854775808"),
        ("x = bitxor(intmax('uint64'), uint64(1));", "x = 18446744073709551614"),
        ("x = uint64(intmax('int64')) + 1;", "x = 9223372036854775808"),
        ("x = int64(intmax('uint64'));", "x = 9223372036854775807"),
        ("x = cast(intmax('int64') - 1, 'uint64');", "x = 9223372036854775806"),
        ("x = int8(intmax('int64'));", "x = 127"),
    ];
    let mut bad = Vec::new();
    for (src, want) in cases {
        let got = shown(src, "x");
        if got != *want {
            bad.push(format!("{src}  →  {got}  (want {want})"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let it = run(
        "a = intmax('int64'); b = a - 1;\n\
         t1 = a > b; t2 = a == b; t3 = isequal(a, b); t4 = isequal(a, a); t5 = b < a;\n\
         t6 = intmax('uint64') > intmax('int64'); t7 = (intmax('uint64') - 1) ~= intmax('uint64');",
    );
    for (v, want) in [("t1", 1.0), ("t2", 0.0), ("t3", 0.0), ("t4", 1.0), ("t5", 1.0), ("t6", 1.0), ("t7", 1.0)] {
        assert_eq!(num(&it, v), [want], "{v}");
    }
    let it = run("v = [intmax('int64') - 1, intmax('int64')];");
    assert!(it.get_var("v").unwrap().display("v").contains("9223372036854775806  9223372036854775807"));
}
