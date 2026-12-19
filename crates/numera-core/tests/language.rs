use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap().to_matrix().unwrap().data
}
fn close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn arithmetic_and_precedence() {
    let it = run("a = 1 + 2 * 3; b = -2^2; c = 2^-1; d = (1:3)'; f = 10 - 2 - 3;");
    close(&num(&it, "a"), &[7.0]);
    close(&num(&it, "b"), &[-4.0]);
    close(&num(&it, "c"), &[0.5]);
    close(&num(&it, "d"), &[1.0, 2.0, 3.0]);
    close(&num(&it, "f"), &[5.0]);
}

#[test]
fn matrices_and_linear_algebra() {
    let it = run("A = [4 -2; 1 1]; b = [2; 3]; x = A \\ b; I = A * inv(A); d = det(A); B = A';");
    close(&num(&it, "x"), &[4.0 / 3.0, 5.0 / 3.0]);
    close(&num(&it, "I"), &[1.0, 0.0, 0.0, 1.0]);
    close(&num(&it, "d"), &[6.0]);
    close(&num(&it, "B"), &[4.0, -2.0, 1.0, 1.0]); // column-major of [4 1; -2 1]
}

#[test]
fn indexing() {
    let it = run(
        "A = [1 2 3; 4 5 6; 7 8 9]; r = A(2, :); c = A(:, end); e = A(end); l = A(A > 6)'; \
         v = []; v(3) = 5; A(1, 1) = 100; w = 1:5; w([1 2]) = [];",
    );
    close(&num(&it, "r"), &[4.0, 5.0, 6.0]);
    close(&num(&it, "c"), &[3.0, 6.0, 9.0]);
    close(&num(&it, "e"), &[9.0]);
    close(&num(&it, "l"), &[7.0, 8.0, 9.0]);
    close(&num(&it, "v"), &[0.0, 0.0, 5.0]);
    assert_eq!(num(&it, "A")[0], 100.0);
    close(&num(&it, "w"), &[3.0, 4.0, 5.0]);
    let it = run("v = 1:6; m = v(v > 3); s = size(m);");
    close(&num(&it, "s"), &[1.0, 3.0]);
}

#[test]
fn control_flow_and_functions() {
    let it = run(
        "function y = fact(n)\n  if n <= 1\n    y = 1;\n  else\n    y = n * fact(n - 1);\n  end\nend\n\
         s = 0; for k = 1:10, if mod(k, 2) == 0, continue; end, s = s + k; end\n\
         i = 0; while true, i = i + 1; if i >= 4, break, end, end\n\
         f5 = fact(5);\n\
         function [mn, mx] = range2(v)\n  mn = min(v); mx = max(v);\nend\n\
         [lo, hi] = range2([3 9 1]);",
    );
    close(&num(&it, "s"), &[25.0]);
    close(&num(&it, "i"), &[4.0]);
    close(&num(&it, "f5"), &[120.0]);
    close(&num(&it, "lo"), &[1.0]);
    close(&num(&it, "hi"), &[9.0]);
}

#[test]
fn anonymous_functions_and_ode() {
    let it = run("k = 3; f = @(x) k * x.^2; y = f([1 2]); g = @sin; z = g(0); \
                  [t, x] = ode45(@(t, x) -x, [0 1], 1); xe = x(end);");
    close(&num(&it, "y"), &[3.0, 12.0]);
    close(&num(&it, "z"), &[0.0]);
    assert!((num(&it, "xe")[0] - (-1.0f64).exp()).abs() < 1e-3);
}

#[test]
fn strings_and_printf() {
    let mut it = Interpreter::new();
    let out = it.eval("name = \"world\"; fprintf(\"hello %s, %5.2f|%d\\n\", name, pi, 42)").unwrap();
    assert_eq!(out, "hello world,  3.14|42\n");
    let out = it.eval("fprintf(\"%d \", [1 2 3])").unwrap();
    assert_eq!(out, "1 2 3 ");
    let out = it.eval("s = 'it''s'; disp(s)").unwrap();
    assert_eq!(out, "it's\n");
}

#[test]
fn display_format() {
    let mut it = Interpreter::new();
    assert_eq!(it.eval("x = 5").unwrap(), "x = 5\n");
    assert_eq!(it.eval("[1 2; 3 4]").unwrap(), "ans =\n\n   1   2\n   3   4\n\n");
    assert_eq!(it.eval("y = 1;").unwrap(), "");
}

#[test]
fn friendly_errors() {
    let mut it = Interpreter::new();
    let e = it.eval("x = [1 2 3] * [4 5 6]").unwrap_err();
    assert!(e.hint.unwrap().contains(".*"));
    let e = it.eval("y = sinn(1)").unwrap_err();
    assert!(e.hint.unwrap().contains("sin"));
    let e = it.eval("a = 1;\nb = a(3)").unwrap_err();
    assert_eq!(e.line, Some(2));
}

#[test]
fn plots_produce_svg() {
    let mut it = Interpreter::new();
    it.eval("x = linspace(0, 6, 50); plot(x, [sin(x); cos(x)], \"title\", \"waves\", \"legend\", \"sin, cos\")").unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 1);
    assert_eq!(figs[0].series.len(), 2);
    assert!(figs[0].to_svg().contains("waves"));
}

#[test]
fn logical_values() {
    let it = run("m = [1 5 3] > 2; c = class(m); n = sum(m);");
    assert_eq!(it.get_var("c"), Some(&Value::Str("logical".into())));
    close(&num(&it, "n"), &[2.0]);
}
