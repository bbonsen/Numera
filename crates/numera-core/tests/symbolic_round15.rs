//! Round 15 of the symbolic engine: a correctness sweep. Results of `limit`, `dsolve`,
//! `laplace`/`ilaplace` and `ztrans`/`iztrans` are compared with numbers computed
//! independently (points near the limit, the equation and its conditions, numeric
//! integrals and series), edge values included; and `kroneckerDelta` through `latex`,
//! `subs`, `double` and `matlabFunction`.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}")).trim().to_string()
}
fn number(it: &mut Interpreter, src: &str) -> f64 {
    let out = shown(it, &format!("sprintf('%.17g', double({src}))"));
    let (_, v) = out.split_once(" =").unwrap_or_else(|| panic!("{src} printed {out}"));
    let v = v.trim().trim_matches('"').trim_matches('\'');
    match v {
        "Inf" => f64::INFINITY,
        "-Inf" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        _ => v.parse().unwrap_or_else(|e| panic!("{src}: {v}: {e}")),
    }
}
fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + b.abs())
}

#[test]
fn limits_against_nearby_values() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    // (f, a, direction, the limit)
    let cases: &[(&str, &str, &str, f64)] = &[
        ("sin(x)/x", "0", "", 1.0),
        ("(1 - cos(x))/x^2", "0", "", 0.5),
        ("x*log(x)", "0", "'right'", 0.0),
        ("x^x", "0", "'right'", 1.0),
        ("(1 + 2/x)^(3*x)", "Inf", "", 6f64.exp()),
        ("(sqrt(x + 1) - sqrt(x))*sqrt(x)", "Inf", "", 0.5),
        ("atan(x)", "-Inf", "", -std::f64::consts::FRAC_PI_2),
        ("exp(1/x)", "0", "'left'", 0.0),
        ("abs(x)/x", "0", "'left'", -1.0),
        ("(tan(x) - sin(x))/x^3", "0", "", 0.5),
        ("x*sin(1/x)", "0", "", 0.0),
        ("cos(x)^(1/x^2)", "0", "", (-0.5f64).exp()),
        ("x - sqrt(x^2 + x)", "Inf", "", -0.5),
        ("x - sqrt(x^2 + x)", "-Inf", "", f64::NEG_INFINITY),
        ("(1/x - 1/sin(x))", "0", "", 0.0),
        ("(x + 1)^(1/log(x))", "Inf", "", 1f64.exp()),
        ("sqrt(x^2 + 1)/x", "-Inf", "", -1.0),
        ("exp(-1/x^2)/x^10", "0", "", 0.0),
        ("sinh(x)/exp(x)", "Inf", "", 0.5),
        ("(1 - x)^(1/x)", "0", "", (-1f64).exp()),
        ("x*(pi/2 - atan(x))", "Inf", "", 1.0),
        ("log(x^2 + 1) - 2*log(x)", "Inf", "", 0.0),
        ("1/(x - 1)^2", "1", "", f64::INFINITY),
        ("1/x", "0", "'right'", f64::INFINITY),
    ];
    for (f, a, d, want) in cases {
        let call = if d.is_empty() { format!("limit({f}, x, {a})") } else { format!("limit({f}, x, {a}, {d})") };
        let got = number(&mut it, &call);
        assert!(got == *want || close(got, *want, 1e-12), "{call} = {got}, not {want}");
    }
    // the sides differ: NaN
    assert!(number(&mut it, "limit(1/(x - 1), x, 1)").is_nan());
}

#[test]
fn laplace_pairs_against_numeric_integrals() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms t s");
    for f in [
        "t^3", "t*exp(-t)", "exp(-t)*sin(t)", "t^2*cos(t)", "heaviside(t - 2)*t", "sqrt(t)", "1/sqrt(t)", "sin(t)/t",
        "(1 - exp(-t))/t", "besselj(0, t)", "cos(t)^3", "t*exp(-2*t)*cos(3*t)", "sinint(t)", "cosint(t)",
        "heaviside(t - 1)*sin(t - 1)", "sin(t + 1)",
    ] {
        shown(&mut it, &format!("f = {f}; F = laplace(f, t, s); g = matlabFunction(f, 'Vars', t);"));
        for s0 in [2.5, 4.0] {
            let num = number(&mut it, &format!("integral(@(u) arrayfun(g, u).*exp(-{s0}*u), 0, Inf)"));
            let sym = number(&mut it, &format!("subs(F, s, {s0})"));
            assert!(close(sym, num, 1e-6), "laplace({f}) at s = {s0}: {sym} vs {num}");
        }
    }
    // inverse transforms, checked by transforming the answer numerically (growing ones on [0, 40])
    for (big_f, top) in [
        ("1/((s + 1)*(s + 2))", "Inf"), ("(s + 3)/(s^2 + 2*s + 5)", "Inf"), ("1/(s^2 + 1)^2", "Inf"), ("1/(s^3 + 1)", "40"),
        ("1/(s^4 - 1)", "40"), ("exp(-s)/(s + 1)", "Inf"), ("1/s^(3/2)", "Inf"), ("log((s + 1)/s)", "Inf"),
        ("atan(1/s)", "Inf"), ("1/sqrt(s^2 + 1)", "Inf"), ("exp(-sqrt(s))", "Inf"), ("(2*s^2 + 1)/(s*(s + 1)^2)", "40"),
        ("1/(s*sqrt(s + 1))", "Inf"), ("(1 - exp(-s))/s", "Inf"), ("exp(-s)*s/(s^2 + 1)", "Inf"), ("log(s^2 + 1)/s", "Inf"),
    ] {
        shown(&mut it, &format!("F = {big_f}; f = ilaplace(F, s, t); g = matlabFunction(f, 'Vars', t);"));
        for s0 in [2.5, 4.0] {
            let num = number(&mut it, &format!("integral(@(u) arrayfun(g, u).*exp(-{s0}*u), 0, {top})"));
            let want = number(&mut it, &format!("subs(F, s, {s0})"));
            assert!(close(num, want, 1e-6), "ilaplace({big_f}) at s = {s0}: {num} vs {want}");
        }
    }
}

#[test]
fn z_transforms_against_series() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms n z");
    let series = |it: &mut Interpreter, f: &str, z0: f64| -> f64 {
        number(it, &format!("sum(arrayfun(@(k) double(subs({f}, n, k)), 0:120) .* {z0}.^-(0:120))"))
    };
    for f in [
        "n^3", "n*2^n", "(-1)^n", "n*sin(n)", "exp(-n)", "kroneckerDelta(n)", "kroneckerDelta(n - 2)", "heaviside(n - 3)",
        "n*(-1)^n", "2^n*cos(n)", "sin(n)/2^n", "cosh(n)", "heaviside(n - 1)*n", "3^(n + 1)",
    ] {
        shown(&mut it, &format!("F = ztrans({f}, n, z);"));
        for z0 in [6.0, 9.0] {
            let num = series(&mut it, f, z0);
            let sym = number(&mut it, &format!("subs(F, z, {z0})"));
            assert!(close(sym, num, 1e-9), "ztrans({f}) at z = {z0}: {sym} vs {num}");
        }
    }
    // positive powers of z were dropped (iztrans(z) gave 0)
    assert_eq!(shown(&mut it, "iztrans(z, z, n)"), "ans = kroneckerDelta(n + 1)");
    assert_eq!(shown(&mut it, "iztrans(z^2/(z - 1), z, n)"), "ans = kroneckerDelta(n + 1) + 1");
    for big_f in [
        "1/(z - 1)", "z^2/((z - 1)*(z - 2))", "z/(z^2 - z + 1)", "(z + 1)/(z - 1)^3", "1", "1/((z - 1)*(z + 1))",
        "z^2/(z^2 + z + 1)", "z/(z - 1)^3", "1/(z^2*(z - 3))",
    ] {
        shown(&mut it, &format!("f = iztrans({big_f}, z, n);"));
        let f = shown(&mut it, "disp(char(f))");
        for z0 in [6.0, 9.0] {
            let num = series(&mut it, &f, z0);
            let want = number(&mut it, &format!("subs({big_f}, z, {z0})"));
            assert!(close(num, want, 1e-9), "iztrans({big_f}) = {f} at z = {z0}: {num} vs {want}");
        }
    }
}

#[test]
fn dsolve_solutions_satisfy_their_equations() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms y(t); Dy = diff(y, t); D2y = diff(y, t, 2); D3y = diff(y, t, 3);");
    // (dsolve call, residual in Y, conditions in Y)
    let cases: &[(&str, &str, &[&str])] = &[
        ("dsolve(Dy + y == sin(t), y(0) == 0)", "diff(Y,t) + Y - sin(t)", &["subs(Y,t,0)"]),
        ("dsolve(D2y - 3*Dy + 2*y == exp(3*t), y(0) == 0, Dy(0) == 1)", "diff(Y,t,2) - 3*diff(Y,t) + 2*Y - exp(3*t)", &["subs(Y,t,0)", "subs(diff(Y,t),t,0) - 1"]),
        ("dsolve(D2y + y == cos(t), y(0) == 0, Dy(0) == 0)", "diff(Y,t,2) + Y - cos(t)", &["subs(Y,t,0)", "subs(diff(Y,t),t,0)"]),
        ("dsolve(Dy == 1 + y^2, y(0) == 0)", "diff(Y,t) - 1 - Y^2", &["subs(Y,t,0)"]),
        ("dsolve(t^2*D2y + t*Dy - y == 0, y(1) == 1, Dy(1) == 0)", "t^2*diff(Y,t,2) + t*diff(Y,t) - Y", &["subs(Y,t,1) - 1", "subs(diff(Y,t),t,1)"]),
        ("dsolve(Dy == y*(1 - y), y(0) == 1/2)", "diff(Y,t) - Y*(1 - Y)", &["subs(Y,t,0) - 1/2"]),
        ("dsolve(D3y - y == 0, y(0) == 1, Dy(0) == 0, D2y(0) == 0)", "diff(Y,t,3) - Y", &["subs(Y,t,0) - 1", "subs(diff(Y,t),t,0)", "subs(diff(Y,t,2),t,0)"]),
        // the residual has dirac terms at t = 1, and is checked away from it
        ("dsolve(D2y + 4*y == heaviside(t-1), y(0) == 0, Dy(0) == 0)", "diff(Y,t,2) + 4*Y - heaviside(t-1)", &["subs(Y,t,0)", "subs(diff(Y,t),t,0)"]),
        ("dsolve(Dy == exp(t - y), y(0) == 0)", "diff(Y,t) - exp(t - Y)", &["subs(Y,t,0)"]),
        ("dsolve(D2y + 2*Dy + 5*y == exp(-t)*sin(2*t), y(0) == 0, Dy(0) == 0)", "diff(Y,t,2) + 2*diff(Y,t) + 5*Y - exp(-t)*sin(2*t)", &["subs(Y,t,0)", "subs(diff(Y,t),t,0)"]),
        ("dsolve(D2y - y == 0, y(0) == 0, y(1) == 1)", "diff(Y,t,2) - Y", &["subs(Y,t,0)", "subs(Y,t,1) - 1"]),
        ("dsolve(D2y - 2*Dy + y == exp(t)/t, y(1) == 0, Dy(1) == 0)", "diff(Y,t,2) - 2*diff(Y,t) + Y - exp(t)/t", &["subs(Y,t,1)", "subs(diff(Y,t),t,1)"]),
        ("dsolve(Dy == sqrt(y), y(0) == 1)", "diff(Y,t) - sqrt(Y)", &["subs(Y,t,0) - 1"]),
    ];
    for (call, residual, conds) in cases {
        shown(&mut it, &format!("Y = {call};"));
        for tt in [0.45, 1.7, 2.6] {
            let r = number(&mut it, &format!("subs({residual}, t, {tt})"));
            assert!(r.abs() < 1e-9, "{call}: residual {r} at t = {tt}");
        }
        for c in *conds {
            let r = number(&mut it, c);
            assert!(r.abs() < 1e-9, "{call}: {c} = {r}");
        }
    }
}

#[test]
fn kronecker_delta_everywhere() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n");
    shown(&mut it, "S = symsum((-1)^k*nchoosek(n, k), k, 0, n);");
    assert_eq!(shown(&mut it, "disp(latex(S))"), "\\delta_{n,0}");
    assert_eq!(shown(&mut it, "disp(latex(kroneckerDelta(n - 2)))"), "\\delta_{n,2}");
    assert_eq!(number(&mut it, "subs(S, n, 0)"), 1.0);
    assert_eq!(number(&mut it, "subs(S, n, 3)"), 0.0);
    shown(&mut it, "g = matlabFunction(S + kroneckerDelta(n - 2));");
    assert_eq!(shown(&mut it, "disp(g([0 1 2 3]))").split_whitespace().collect::<Vec<_>>(), ["1", "0", "1", "0"]);
    // str2sym knows it, and nchoosek and factorial
    assert_eq!(shown(&mut it, "disp(char(str2sym('kroneckerDelta(n, 3) + nchoosek(n, 2)/factorial(n)')))"), "kroneckerDelta(n - 3) + nchoosek(n, 2)/factorial(n)");
    // derivatives of dirac vanish away from 0, and Inf/Inf is a plain NaN
    shown(&mut it, "syms t");
    assert_eq!(number(&mut it, "subs(diff(heaviside(t - 1)*(t - 1)^2, t, 2), t, 0.45)"), 0.0);
    assert_eq!(shown(&mut it, "double(subs(sinh(t)/exp(t), t, 1e4))"), "ans = NaN");
}

/// Sums whose recurrence has irrational characteristic roots (Hyper over ℚ(√d)), and
/// integrals with a logarithm next to a radical or residues that are not torsion.
#[test]
fn fibonacci_sums_and_genus_one_integrals() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n x");
    let fib = [1.0, 1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 34.0, 55.0, 89.0, 144.0, 233.0];
    shown(&mut it, "S = symsum(nchoosek(n - k, k), k, 0, n);");
    assert!(shown(&mut it, "S").contains("sqrt(5)"));
    for (v, want) in fib.iter().enumerate() {
        let got = number(&mut it, &format!("real(subs(S, n, {v}))"));
        assert!(close(got, *want, 1e-12), "F({}) = {got}", v + 1);
    }
    // Σ (−1)^k·C(n − k, k) has period 6: 1 1 0 −1 −1 0
    shown(&mut it, "T = symsum((-1)^k*nchoosek(n - k, k), k, 0, n);");
    for (v, want) in [1.0, 1.0, 0.0, -1.0, -1.0, 0.0, 1.0, 1.0].iter().enumerate() {
        let got = number(&mut it, &format!("real(subs(T, n, {v}))"));
        assert!(close(got, *want, 1e-12), "n = {v}: {got}");
    }
    // a logarithm next to a radical
    shown(&mut it, "f = log(x)*x^2/sqrt(x^3 + 1); g = int(f, x);");
    for t in ["0.7", "1.9", "3.2"] {
        let d = number(&mut it, &format!("subs(diff(g, x) - f, x, {t})"));
        assert!(d.abs() < 1e-10, "x = {t}: {d}");
    }
    for f in ["log(x)/(x*sqrt(x^3 + 1))", "sqrt(x^3 + 1)*log(x)", "1/((x^2 - 2)*sqrt(x^4 + 1))", "1/((x + 1)*sqrt(x^3 + 2))"] {
        let e = it.eval(&format!("int({f}, x)")).expect_err(f).to_string();
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}
