//! Round 4 of the language work: faster function calls (the workspace of a call reuses the
//! memory of earlier calls; `nargin`, `nargout` and captured values are read in place),
//! exact int64/uint64 in reductions, sorting and `sprintf`, and output while a run is going.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data
}
fn err(src: &str) -> String {
    Interpreter::new().eval(src).unwrap_err().message
}

#[test]
fn calls_keep_their_meaning() {
    let it = run(
        "function r = g(a, b)\n  if nargin < 2, b = 5; end\n  r = [a b nargin nargout];\nend\n\
         function r = bump(a)\n  nargin = nargin + 10;\n  r = nargin;\nend\n\
         function n = cnt(varargin)\n  n = nargin;\nend\n\
         function r = fact(n)\n  if n <= 1, r = 1; else, r = n * fact(n - 1); end\nend\n\
         function c = counter()\n  persistent k\n  if isempty(k), k = 0; end\n  k = k + 1;\n  c = k;\nend\n\
         function varargout = spread(v)\n  for i = 1:nargout, varargout{i} = v(i); end\nend\n\
         function [s, p] = sp(a, b)\n  s = a + b;\n  p = a * b;\nend\n\
         r1 = g(1); r2 = g(1, 2); r3 = bump(1); r4 = cnt(1, 2, 3); r5 = cnt();\n\
         r6 = fact(10); counter(); counter(); r7 = counter();\n\
         [x, y, z] = spread([7 8 9]); r8 = [x y z];\n\
         [s, p] = sp(3, 4); r9 = [s p]; r10 = sp(3, 4);\n\
         try, g(1, 2, 3); catch, end\n r11 = g(4);\n\
         c = {2, 3}; r12 = sp(c{:});\n\
         r13 = arrayfun(@(k) fact(k), 1:5);",
    );
    assert_eq!(num(&it, "r1"), [1.0, 5.0, 1.0, 1.0]);
    assert_eq!(num(&it, "r2"), [1.0, 2.0, 2.0, 1.0]);
    assert_eq!(num(&it, "r3"), [11.0]);
    assert_eq!(num(&it, "r4"), [3.0]);
    assert_eq!(num(&it, "r5"), [0.0]);
    assert_eq!(num(&it, "r6"), [3628800.0]);
    assert_eq!(num(&it, "r7"), [3.0]);
    assert_eq!(num(&it, "r8"), [7.0, 8.0, 9.0]);
    assert_eq!(num(&it, "r9"), [7.0, 12.0]);
    assert_eq!(num(&it, "r10"), [7.0]);
    assert_eq!(num(&it, "r11"), [4.0, 5.0, 1.0, 1.0]);
    assert_eq!(num(&it, "r12"), [5.0]);
    assert_eq!(num(&it, "r13"), [1.0, 2.0, 6.0, 24.0, 120.0]);
    // nothing of a call is left in the caller's workspace
    assert!(it.get_var("nargin").is_none() && it.get_var("a").is_none() && it.get_var("k").is_none());
}

#[test]
fn anonymous_functions_keep_their_meaning() {
    let it = run(
        "a = 2; f = @(v) v + a; a = 100; r1 = f(1);\n\
         b = 3; mk = @(k) @(v) v * k + b; h = mk(2); b = 0; r2 = h(5);\n\
         v = 100; g = @(v) v + 1; r3 = g(1); r4 = v;\n\
         s = 0; inc = @(x) x + 1; for k = 1:10, s = inc(s); end; r5 = s;\n\
         two = @() deal(1, 2); [p, q] = two(); r6 = [p q];\n\
         w = @(varargin) numel(varargin); r7 = w(1, 2, 3);\n\
         m = [10 20 30]; at = @(i) m(i); r8 = at(2) + at(3);\n\
         sq = @(x) x.^2; r9 = sq([1 2 3]);\n\
         c = {4, 5}; add = @(x, y) x + y; r10 = add(c{:});",
    );
    assert_eq!(num(&it, "r1"), [3.0]);
    assert_eq!(num(&it, "r2"), [13.0]);
    assert_eq!(num(&it, "r3"), [2.0]);
    assert_eq!(num(&it, "r4"), [100.0]);
    assert_eq!(num(&it, "r5"), [10.0]);
    assert_eq!(num(&it, "r6"), [1.0, 2.0]);
    assert_eq!(num(&it, "r7"), [3.0]);
    assert_eq!(num(&it, "r8"), [50.0]);
    assert_eq!(num(&it, "r9"), [1.0, 4.0, 9.0]);
    assert_eq!(num(&it, "r10"), [9.0]);
    assert!(matches!(it.get_var("f"), Some(Value::Func(_))));
}

#[test]
fn call_errors_are_unchanged() {
    assert!(err("f = @(v) v; f(1, 2)").contains("Too many arguments"), "{}", err("f = @(v) v; f(1, 2)"));
    let e = err("function r = g(a)\n  r = a;\nend\ng(1, 2)");
    assert!(e.contains("g: too many arguments"), "{e}");
    let e = err("function [a, b] = g()\n  a = 1;\nend\n[x, y] = g();");
    assert!(e.contains("output `b` was never assigned"), "{e}");
    let e = err("f = @() disp(1); x = f() + 1;");
    assert!(e.contains("no value"), "{e}");
    // deep recursion is an error, and afterwards the interpreter still calls functions
    // (debug builds have much larger stack frames: run on a thread with room for them)
    let mb = if cfg!(debug_assertions) { 64 } else { 8 };
    let (e, x) = std::thread::Builder::new()
        .stack_size(mb << 20)
        .spawn(|| {
            let mut it = Interpreter::new();
            it.eval("function r = d(n)\n  r = d(n + 1);\nend\nfunction r = one()\n  r = 1;\nend").unwrap();
            let e = it.eval("d(1)").unwrap_err().message;
            it.eval("x = one();").unwrap();
            (e, num(&it, "x"))
        })
        .unwrap()
        .join()
        .expect("no stack overflow");
    assert!(e.contains("recursion"), "{e}");
    assert_eq!(x, [1.0]);
}
