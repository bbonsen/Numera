//! Symbolic math in the language: known derivatives, factorizations, solutions and
//! integrals, plus display, conversions and the control-toolbox bridge.

use numera_core::{Interpreter, Value};

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
fn with_syms() -> Interpreter {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x y s a b");
    it
}
/// The value printed as `ans = …`.
fn ans(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    out.strip_prefix("ans = ").unwrap_or_else(|| panic!("{src} printed {out}")).trim_end().to_string()
}

#[test]
fn syms_and_arithmetic() {
    let mut it = with_syms();
    assert_eq!(shown(&mut it, "f = x^2 + 2*x + 1"), "f = x^2 + 2*x + 1\n");
    assert_eq!(ans(&mut it, "x + x - 2*x"), "0");
    assert_eq!(ans(&mut it, "(x*y)^2 / x"), "x*y^2");
    assert_eq!(ans(&mut it, "class(x)"), "sym");
    assert_eq!(ans(&mut it, "z = sym(\"z\"); z * 3 / 6"), "z/2");
    assert_eq!(ans(&mut it, "sym(0.1) + 1/5"), "3/10");
    assert_eq!(ans(&mut it, "sqrt(sym(8))"), "2*sqrt(2)");
    assert_eq!(ans(&mut it, "cos(sym(pi)/3)"), "1/2");
    assert_eq!(ans(&mut it, "exp(log(x))"), "x");
    assert_eq!(ans(&mut it, "1 - x"), "1 - x");
    assert_eq!(ans(&mut it, "str2sym(\"x^2 + sin(y)\")"), "x^2 + sin(y)");
    // an anonymous function applied to a symbol builds an expression
    assert_eq!(ans(&mut it, "g = @(t) t^2 + 1; g(x + 1)"), "(x + 1)^2 + 1");
}

#[test]
fn derivatives() {
    let mut it = with_syms();
    let cases = [
        ("diff(x^3, x)", "3*x^2"),
        ("diff(sin(x^2), x)", "2*x*cos(x^2)"),
        ("diff(x*exp(x))", "x*exp(x) + exp(x)"),
        ("diff(log(x))", "1/x"),
        ("diff(1/(x + 1))", "-1/(x + 1)^2"),
        ("diff(atan(x))", "1/(x^2 + 1)"),
        ("diff(x^5, x, 3)", "60*x^2"),
        ("diff(x^2*y^3, x, y)", "6*x*y^2"),
        ("diff(a*x^2 + b*x, x)", "2*a*x + b"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
}

#[test]
fn simplification_edge_cases() {
    let mut it = with_syms();
    let cases = [
        ("simplify(sin(x)^2 + cos(x)^2)", "1"),
        ("simplify((x^2 - 1)/(x - 1))", "x + 1"),
        ("simplify(x^2 + 2*x + 1)", "(x + 1)^2"),
        ("simplify(tan(x)*cos(x))", "sin(x)"),
        ("simplify(1/x + 1/y)", "(x + y)/(x*y)"),
        ("simplify((x + 1)*(x - 1) - x^2)", "-1"),
        ("simplify(exp(x)*exp(-x))", "1"),
        ("expand((x + y)^3)", "x^3 + 3*x^2*y + 3*x*y^2 + y^3"),
        ("expand(sin(x + y))", "sin(x)*cos(y) + sin(y)*cos(x)"),
        ("collect(a*x + b*x + a*x^2, x)", "a*x^2 + x*(a + b)"),
        ("x^0", "1"),
        ("0*x", "0"),
        ("(x^2)^3", "x^6"),
        ("sqrt(sym(-4))", "2i"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
}

#[test]
fn factorizations() {
    let mut it = with_syms();
    let cases = [
        ("factor(x^2 - 1)", "(x - 1)*(x + 1)"),
        ("factor(x^3 - 4*x)", "x*(x - 2)*(x + 2)"),
        ("factor(2*x^2 - 2)", "2*(x - 1)*(x + 1)"),
        ("factor(x^4 + 4)", "(x^2 - 2*x + 2)*(x^2 + 2*x + 2)"),
        ("factor(6*x^2 - x - 1)", "(2*x - 1)*(3*x + 1)"),
        ("factor(x^3 - 3*x^2 + 3*x - 1)", "(x - 1)^3"),
        ("factor(x^2*y + x*y^2)", "x*y*(x + y)"),
        ("factor((x^2 - 1)/(x^2 + 2*x + 1))", "(x - 1)/(x + 1)"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
}

fn column(it: &mut Interpreter, src: &str) -> Vec<String> {
    shown(it, &format!("r__ = {src};"));
    match it.get_var("r__") {
        Some(Value::Sym(m)) => {
            let mut v: Vec<String> = m.data.iter().map(|e| e.to_string()).collect();
            v.sort();
            v
        }
        other => panic!("{src} gave {other:?}"),
    }
}

#[test]
fn solutions() {
    let mut it = with_syms();
    assert_eq!(column(&mut it, "solve(2*x - 3 == 0, x)"), ["3/2"]);
    assert_eq!(column(&mut it, "solve(x^2 == 4)"), ["-2", "2"]);
    assert_eq!(column(&mut it, "solve(x^2 - 2*x - 1)"), ["1 + sqrt(2)", "1 - sqrt(2)"]);
    assert_eq!(column(&mut it, "solve(x^2 + 1)"), ["-1i", "1i"]);
    assert_eq!(column(&mut it, "solve(x^3 - 6*x^2 + 11*x - 6)"), ["1", "2", "3"]);
    assert_eq!(column(&mut it, "solve(exp(x) == 2)"), ["log(2)"]);
    assert_eq!(column(&mut it, "solve(a*x + b, x)"), ["-b/a"]);
    shown(&mut it, "S = solve([x + y == 3, x - y == 1], [x y]);");
    assert_eq!(ans(&mut it, "S.y"), "1");
    // nonlinear systems: one column per unknown, a row per solution
    shown(&mut it, "[xs, ys] = solve([x^2 + y^2 == 25, x - y == 1], [x y]);");
    assert_eq!(column(&mut it, "xs"), ["-3", "4"]);
    assert_eq!(column(&mut it, "ys"), ["-4", "3"]);
    assert_eq!(column(&mut it, "solve([x*y == 6, x + y == 5], [x y]).x"), ["2", "3"]);
    // radicals for cubics and quartics: check numerically
    shown(&mut it, "r = double(solve(x^3 - 3*x + 1)); q = double(solve(x^4 - 10*x^2 + 1));");
    let r = it.get_var("r").unwrap().to_matrix().unwrap();
    for v in &r.data {
        assert!((v.powi(3) - 3.0 * v + 1.0).abs() < 1e-9);
    }
    assert_eq!(r.numel(), 3);
    let q = it.get_var("q").unwrap().to_matrix().unwrap();
    assert_eq!(q.numel(), 4);
    for v in &q.data {
        assert!((v.powi(4) - 10.0 * v * v + 1.0).abs() < 1e-8);
    }
    // degree 5 falls back to numeric roots
    shown(&mut it, "p5 = solve(x^5 - x - 1);");
    assert_eq!(it.get_var("p5").unwrap().size(), (5, 1));
    shown(&mut it, "[x0, y0] = solve([2*x + y == 5, x - y == 1], [x y]);");
    assert_eq!(it.get_var("x0").unwrap().to_matrix().unwrap().data, vec![2.0]);
}

#[test]
fn integrals() {
    let mut it = with_syms();
    let cases = [
        ("int(x^2)", "x^3/3"),
        ("int(1/x)", "log(x)"),
        ("int(cos(2*x))", "sin(2*x)/2"),
        ("int(x*exp(x))", "exp(x)*(x - 1)"),
        ("int(1/(x^2 + 1))", "atan(x)"),
        ("int(x^2, x, 0, 3)", "9"),
        ("int(sin(x), 0, sym(pi))", "2"),
        ("int(exp(-a*x), x)", "-exp(-a*x)/a"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
    // antiderivatives verified by differentiating back
    for f in [
        "x^2*sin(x)",
        "x*log(x)",
        "1/(x^2 - 1)",
        "(x^3 + 1)/(x^2 + 2*x + 5)",
        "1/(x^2 + 1)^2",
        "1/((x - 1)^2*(x + 2))",
        "x*exp(x^2)",
        "sin(x)^3*cos(x)",
        "x/sqrt(x^2 + 4)",
    ] {
        let out = ans(&mut it, &format!("isAlways(diff(int({f}), x) == {f})"));
        assert_eq!(out, "1", "∫ {f}");
    }
    let e = it.eval("int(exp(x^3))").unwrap_err();
    assert!(e.message.contains("closed-form"), "{e}");
}

#[test]
fn taylor_subs_coeffs() {
    let mut it = with_syms();
    assert_eq!(ans(&mut it, "taylor(exp(x), x, 'Order', 4)"), "x^3/6 + x^2/2 + x + 1");
    assert_eq!(ans(&mut it, "taylor(sin(x), x)"), "x^5/120 - x^3/6 + x");
    assert_eq!(ans(&mut it, "taylor(log(x), x, 1, 3)"), "-(x - 1)^2/2 + x - 1");
    assert_eq!(ans(&mut it, "subs(x^2 + y, x, 3)"), "y + 9");
    assert_eq!(ans(&mut it, "subs(x*y, [x y], [2 5])"), "10");
    assert_eq!(ans(&mut it, "numel(subs(x^2, x, [1 2 3]))"), "3");
    assert_eq!(shown(&mut it, "c = coeffs(3*x^2 - 1, x)"), "c =\n\n  [-1, 3]\n\n");
    assert_eq!(shown(&mut it, "c = coeffs(3*x^2 - 1, x, 'All')"), "c =\n\n  [3, 0, -1]\n\n");
    assert_eq!(shown(&mut it, "p = sym2poly(x^2 - 3*x + 2)"), "p =\n\n    1   -3    2\n\n");
    assert_eq!(ans(&mut it, "poly2sym([1 0 -2], s)"), "s^2 - 2");
    assert_eq!(ans(&mut it, "y = 4; subs(x + y)"), "x + 4");
}

#[test]
fn matrices() {
    let mut it = with_syms();
    shown(&mut it, "syms x y");
    assert_eq!(shown(&mut it, "J = jacobian([x^2*y; sin(x) + y], [x y])"), "J =\n\n  [ 2*x*y, x^2]\n  [cos(x),   1]\n\n");
    assert_eq!(ans(&mut it, "J(2, 1)"), "cos(x)");
    assert_eq!(ans(&mut it, "A = [0 1; -2 -3]; det(s*eye(2) - A)"), "s^2 + 3*s + 2");
    assert_eq!(ans(&mut it, "M = [s -1; 2 s + 3]; isAlways(M*inv(M) == eye(2))"), "1");
    assert_eq!(shown(&mut it, "H = hessian(x^2*y, [x y])"), "H =\n\n  [2*y, 2*x]\n  [2*x,   0]\n\n");
    shown(&mut it, "B = sym(\"b\", [2 2]); B(1, 2) = x;");
    assert_eq!(ans(&mut it, "B(1, 2) + B(2, 2)"), "b2_2 + x");
    assert_eq!(it.get_var("B").unwrap().size(), (2, 2));
}

#[test]
fn numeric_conversion() {
    let mut it = with_syms();
    shown(&mut it, "h = matlabFunction(x^2 + 2*x); v = h([1 2 3]); d = double(sym(pi)/2);");
    assert_eq!(it.get_var("v").unwrap().to_matrix().unwrap().data, vec![3.0, 8.0, 15.0]);
    assert!((it.get_var("d").unwrap().as_scalar().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
    shown(&mut it, "k = matlabFunction(x*y + sin(x), 'Vars', [y x]); w = k(2, 0);");
    assert_eq!(it.get_var("w").unwrap().as_scalar().unwrap(), 0.0);
    let e = it.eval("double(x + 1)").unwrap_err();
    assert!(e.hint.unwrap().contains("subs"));
    assert_eq!(ans(&mut it, "vpa(sqrt(sym(2)))"), "1.4142135623730950488016887242097");
}

#[test]
fn latex_and_show() {
    let mut it = with_syms();
    assert_eq!(ans(&mut it, "latex(x^2/(x + 1))"), "\\frac{x^{2}}{x + 1}");
    assert_eq!(ans(&mut it, "latex(sin(x)^2 + sqrt(y))"), "\\sin^{2}\\left(x\\right) + \\sqrt{y}");
    assert_eq!(ans(&mut it, "syms omega_n zeta; latex(omega_n^2/(s^2 + 2*zeta*omega_n*s + omega_n^2))"),
        "\\frac{\\omega_{n}^{2}}{s^{2} + 2 \\omega_{n} s \\zeta + \\omega_{n}^{2}}");
    assert_eq!(ans(&mut it, "latex([x 1; 0 x])"), "\\begin{bmatrix} x & 1 \\\\ 0 & x \\end{bmatrix}");
    it.take_figures();
    shown(&mut it, "show('f', x^2/2)");
    let figs = it.take_figures();
    assert_eq!(figs.len(), 1);
    assert_eq!(figs[0].math.as_deref(), Some("f = \\frac{x^{2}}{2}"));
}

#[test]
fn control_bridge() {
    let mut it = with_syms();
    assert_eq!(shown(&mut it, "G = tf(10/(s^2 + 2*s + 10))"), "G(s) = 10 / (s^2 + 2 s + 10)\n");
    assert_eq!(ans(&mut it, "sym(tf([1 2], [1 3 2]))"), "1/(s + 1)");
    assert_eq!(ans(&mut it, "H = tf([1], [1 1]); sym(feedback(H, 1))"), "1/(s + 2)");
    let e = it.eval("tf(a/(s + 1))").unwrap_err();
    assert!(e.message.contains("one variable"), "{e}");
}

#[test]
fn friendly_errors() {
    let mut it = with_syms();
    let e = it.eval("x | y").unwrap_err();
    assert!(e.hint.is_some());
    let e = it.eval("taylor(1/x, x)").unwrap_err();
    assert!(e.message.contains("singular"));
    let e = it.eval("diff(x^2, 2*x)").unwrap_err();
    assert!(e.hint.unwrap().contains("syms"));
}

#[test]
fn example_notebook_runs() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/symbolic.nmd")).unwrap();
    let dir = std::env::temp_dir().join(format!("numera-symbolic-nb-{}", std::process::id()));
    let mut it = Interpreter::new();
    let report = numera_core::notebook::run(&src, &mut it, &dir, "figs").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.failed, None, "{}", report.markdown);
    assert!(report.markdown.contains("kk = 4"));
}

// ------------------------------------------------------------------ phase 4, part 2

#[test]
fn limits() {
    let mut it = with_syms();
    let cases = [
        ("limit(sin(x)/x, x, 0)", "1"),
        ("limit((1 - cos(x))/x^2, x, 0)", "1/2"),
        ("limit((1 + 1/x)^x, x, Inf)", "exp(1)"),
        ("limit((1 + a/x)^x, x, Inf)", "exp(a)"),
        ("limit(x*exp(-x), x, Inf)", "0"),
        ("limit(x*log(x), x, 0, 'right')", "0"),
        ("limit(sqrt(x^2 + x) - x, x, Inf)", "1/2"),
        ("limit(1/x, x, 0, 'right')", "Inf"),
        ("limit(1/x, x, 0, 'left')", "-Inf"),
        ("limit(1/x, x, 0)", "NaN"),
        ("limit(abs(x)/x, x, 0, 'left')", "-1"),
        ("limit(sin(1/x), x, 0)", "NaN"),
        ("limit(atan(x), x, -Inf)", "-pi/2"),
        ("limit((x^2 - 4)/(x - 2), x, 2)", "4"),
        ("limit((x^2 - 4)/(x - 2), 2)", "4"),
        ("limit(x^2 + 3)", "3"),
        ("limit(sin(x)/x, x, Inf)", "0"),
        ("limit((exp(x) - 1 - x)/x^2, x, 0)", "1/2"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
    // taylor now handles removable singularities
    assert_eq!(ans(&mut it, "taylor(sin(x)/x, x, 'Order', 5)"), "x^4/120 - x^2/6 + 1");
}

#[test]
fn transforms() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms t s n z w");
    let cases = [
        ("laplace(t^2*exp(-t))", "2/(s + 1)^3"),
        ("laplace(sin(w*t))", "w/(w^2 + s^2)"),
        ("laplace(heaviside(t - 2))", "exp(-2*s)/s"),
        ("laplace(sin(t)^2)", "1/(2*s) - s/(2*(s^2 + 4))"),
        ("ilaplace(1/(s*(s + 1)))", "1 - exp(-t)"),
        ("ilaplace(1/(s^2 + 2*s + 5))", "exp(-t)*sin(2*t)/2"),
        ("ilaplace(exp(-3*s)/(s + 1))", "exp(3 - t)*heaviside(t - 3)"),
        ("ilaplace(tf(1, [1 3 2]))", "exp(-t) - exp(-2*t)"),
        ("ztrans(n)", "z/(z - 1)^2"),
        ("ztrans(2^n)", "z/(z - 2)"),
        ("iztrans(z/(z - 1/2))", "(1/2)^n"),
        ("iztrans(z/((z - 1)*(z - 2)))", "2^n - 1"),
        ("partfrac((s + 3)/(s^2 + 3*s + 2), s)", "2/(s + 1) - 1/(s + 2)"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
    // round trip and the tf bridge: the step response of 1/(s^2 + 3s + 2)
    assert_eq!(ans(&mut it, "simplify(ilaplace(laplace(t*exp(-2*t))))"), "t*exp(-2*t)");
    assert_eq!(ans(&mut it, "G = tf(1, [1 3 2]); y = ilaplace(sym(G)/s); subs(y, t, 0)"), "0");
    assert_eq!(ans(&mut it, "limit(y, t, Inf)"), "1/2");
    // laplace result → transfer function
    let g1 = shown(&mut it, "G1 = tf(laplace(exp(-t)))");
    let g2 = shown(&mut Interpreter::new(), "G1 = tf(1, [1 1])");
    assert_eq!(g1, g2);
}

#[test]
fn differential_equations() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms y(t)");
    assert_eq!(shown(&mut it, "y"), "y(t) = y(t)\n");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t, 2) + 3*diff(y, t) + 2*y == 0)"), "C1*exp(-t) + C2*exp(-2*t)");
    shown(&mut it, "Dy = diff(y, t);");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t, 2) + 3*diff(y, t) + 2*y == 0, y(0) == 1, Dy(0) == 0)"), "2*exp(-t) - exp(-2*t)");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t) + y == 1, y(0) == 0)"), "1 - exp(-t)");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t, 2) + y == cos(t), y(0) == 0, Dy(0) == 0)"), "t*sin(t)/2");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t) == y^2, y(0) == 1)"), "-1/(t - 1)");
    assert_eq!(ans(&mut it, "dsolve(diff(y, t) == -2*t*y, y(0) == 1)"), "exp(-t^2)");
    // a system: x' = y, y' = -x
    shown(&mut it, "syms u(t) v(t)");
    assert_eq!(shown(&mut it, "[U, V] = dsolve(diff(u, t) == v, diff(v, t) == -u, u(0) == 1, v(0) == 0)"), "U = cos(t)\nV = -sin(t)\n");
    // a symbolic function by assignment
    shown(&mut it, "syms x");
    assert_eq!(shown(&mut it, "f(x) = x^2 + 1"), "f(x) = x^2 + 1\n");
    assert_eq!(ans(&mut it, "f(3)"), "10");
    assert_eq!(shown(&mut it, "df = diff(f)"), "df(x) = 2*x\n");
    assert_eq!(ans(&mut it, "df(1)"), "2");
}

#[test]
fn assumptions_in_simplify_and_solve() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    assert_eq!(ans(&mut it, "simplify(sqrt(x^2))"), "sqrt(x^2)");
    shown(&mut it, "assume(x, 'real')");
    assert_eq!(ans(&mut it, "simplify(sqrt(x^2))"), "abs(x)");
    shown(&mut it, "assume(x > 0)");
    assert_eq!(ans(&mut it, "simplify(sqrt(x^2))"), "x");
    assert_eq!(ans(&mut it, "simplify(abs(x) + log(x^2))"), "x + 2*log(x)");
    assert_eq!(ans(&mut it, "solve(x^2 == 9, x)"), "3");
    assert_eq!(ans(&mut it, "isAlways(x + 1 > 0)"), "1");
    shown(&mut it, "syms y positive");
    assert_eq!(ans(&mut it, "simplify(log(x*y))"), "log(x) + log(y)");
    assert!(shown(&mut it, "assumptions()").contains("0 < y"));
    // syms x clears the assumptions on x
    shown(&mut it, "syms x");
    assert_eq!(ans(&mut it, "simplify(sqrt(x^2))"), "sqrt(x^2)");
    assert!(shown(&mut it, "solve(x^2 == 9, x)").contains("-3"));
}

#[test]
fn phase_four_finish() {
    let mut it = with_syms();
    // multivariate factorization
    assert_eq!(ans(&mut it, "factor(x^3 - y^3)"), "(x - y)*(x^2 + x*y + y^2)");
    assert_eq!(ans(&mut it, "factor(x^2*y + x*y^2 + x + y)"), "(x*y + 1)*(x + y)");
    // nested exponentials
    assert_eq!(ans(&mut it, "limit(exp(x + exp(-x)) - exp(x), x, Inf)"), "1");
    assert_eq!(ans(&mut it, "limit(exp(exp(x))/x^100, x, Inf)"), "Inf");
    // reducible ODE (y missing)
    shown(&mut it, "syms z(t)");
    assert_eq!(ans(&mut it, "dsolve(t*diff(z, t, 2) + diff(z, t) == 0)"), "C2*log(t) + C1");
    // functions of several variables
    shown(&mut it, "syms f(u, v)");
    assert!(shown(&mut it, "diff(f, u, v)").contains("diff(f(u, v), u, v)"));
    assert_eq!(column(&mut it, "gradient(x^2*y, [x y])"), ["2*x*y", "x^2"]);
    assert_eq!(ans(&mut it, "divergence([x*y; y], [x y])"), "y + 1");
    assert_eq!(column(&mut it, "curl([-y; x; 0], [x y a])"), ["0", "0", "2"]);
    assert_eq!(ans(&mut it, "laplacian(x^2 + y^2, [x y])"), "4");
}

#[test]
fn boundary_values_groebner_hensel() {
    let mut it = with_syms();
    // boundary-value problems
    shown(&mut it, "syms z(t)");
    assert_eq!(ans(&mut it, "dsolve(diff(z, t, 2) + z == 0, z(0) == 0, z(pi/2) == 1)"), "sin(t)");
    let e = it.eval("dsolve(diff(z, t, 2) + z == 0, z(0) == 0, z(pi) == 1)").unwrap_err().to_string();
    assert!(e.contains("no solution"), "{e}");
    let e = it.eval("dsolve(diff(z, t, 2) + z == 0, z(0) == 0, z(pi) == 0)").unwrap_err().to_string();
    assert!(e.contains("unique"), "{e}");
    // Hensel lifting
    shown(&mut it, "syms c");
    assert_eq!(ans(&mut it, "factor(x^3 + y^3 + c^3 - 3*x*y*c)"), "(c + x + y)*(x^2 - c*x - x*y + c^2 - c*y + y^2)");
    // Gröbner bases
    assert_eq!(shown(&mut it, "gbasis([x^2 + y^2 - 25, x - y - 1], [x y], 'MonomialOrder', 'lexicographic')").split_whitespace().collect::<String>(), "ans=[x-y-1,y^2+y-12]");
    // a system solved through its lexicographic basis: 8 solutions
    shown(&mut it, "syms a b d");
    shown(&mut it, "S = solve([a + 2*b + 2*c + 2*d == 1, a^2 + 2*b^2 + 2*c^2 + 2*d^2 == a, 2*a*b + 2*b*c + 2*c*d == b, b^2 + 2*a*c + 2*b*d == c], [a b c d]);");
    assert_eq!(ans(&mut it, "numel(S.a)"), "8");
    let e = it.eval("solve([x^2 - y*c == 1, y^2 - x*c == 1, c^2 - x*y == 1], [x y c])").unwrap_err().to_string();
    assert!(e.contains("infinitely many"), "{e}");
}
