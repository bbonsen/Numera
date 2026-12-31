//! Numeric cross-checks of symbolic results over lists of expressions (review gap GT-2):
//! every antiderivative is differentiated back, every `solve` root is substituted into its
//! equation, and every definite integral and limit is compared with quadrature or with
//! values of the function near the point. The same checks guard `int`, `solve` and
//! `limit` at run time (`numera_sym::check`).

use numera_core::symbolic::str2sym;
use numera_sym::{calculus, check, limit, solve, Dir, Expr};

fn e(s: &str) -> Expr {
    str2sym(s).unwrap_or_else(|err| panic!("{s}: {err}")).get(0, 0).clone()
}

fn x() -> Expr {
    Expr::sym("x")
}

#[test]
fn antiderivatives_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let integrands = [
        "x^3 - 2*x + 1",
        "1/(x^2 + 1)",
        "1/(x^2 - 4)",
        "x/(x^2 + 2*x + 5)",
        "(x^2 + 1)/(x^3 - x)",
        "exp(2*x)*sin(3*x)",
        "x^2*exp(-x)",
        "x*cos(x)",
        "log(x)",
        "x*log(x)^2",
        "sin(x)^2",
        "sin(x)^3*cos(x)",
        "tan(x)",
        "tan(x)^2",
        "1/cos(x)^2",
        "1/(1 + tan(x)^2)",
        "atan(x)",
        "asin(x)",
        "sqrt(x)",
        "1/sqrt(1 - x^2)",
        "x/sqrt(x^2 + 1)",
        "sinh(x)*cosh(x)",
        "exp(x)/(1 + exp(2*x))",
        "exp(-x^2)",
        "sin(x)/x",
        "cos(2*x)/x",
        "x^(-1/3)",
        "1/(x*log(x))",
        "exp(sqrt(x))",
        "abs(x)",
    ];
    let mut failed = Vec::new();
    for s in integrands {
        let f = e(s);
        let big_f = calculus::integrate(&f, &x()).unwrap_or_else(|| panic!("no antiderivative of {s}"));
        match check::antiderivative(&f, &big_f, &x()) {
            Some(true) => {}
            verdict => failed.push(format!("{s} → {big_f}: {verdict:?}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn solve_roots_satisfy_their_equations() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let equations = [
        "x^2 - 5*x + 6",
        "x^3 - 2",
        "x^4 - 10*x^2 + 1",
        "x^5 - 3*x + 1",
        "sqrt(x) - 3",
        "abs(x) - 2",
        "exp(2*x) - 3",
        "log(x) + 2",
        "sin(x) - 1/2",
        "cos(x) + 1",
        "tan(x) - 1",
        "asin(x) - 1/2",
        "atan(x) - 1",
        "x^(1/3) - 2",
        "(x - 1)/(x + 1) - 3",
        "1/x + 1/(x - 1) - 1",
    ];
    let mut failed = Vec::new();
    for s in equations {
        let eq = e(s);
        let roots = solve(&eq, &x()).unwrap_or_else(|err| panic!("{s}: {err}"));
        assert!(!roots.is_empty(), "{s}: no roots");
        for r in roots {
            if check::root(&eq, &x(), &r) != Some(true) {
                failed.push(format!("{s} at {r}"));
            }
        }
    }
    // equations without any solution give none
    for s in ["sqrt(x) + 1", "abs(x) + 2", "asin(x) - 5", "exp(x)", "exp(x) + 0*x"] {
        let roots = solve(&e(s), &x()).unwrap_or_default();
        assert!(roots.is_empty(), "{s}: {roots:?}");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn definite_integrals_agree_with_quadrature() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    // integrand, lower and upper limit
    let cases = [
        ("x^2", "0", "3"),
        ("sin(x)", "0", "pi"),
        ("exp(-x)", "0", "Inf"),
        ("exp(-x^2)", "-Inf", "Inf"),
        ("1/(x^2 + 1)", "-Inf", "Inf"),
        ("1/(1 + tan(x)^2)", "0", "pi"),
        ("1/(1 + tan(x)^2)", "-2", "7"),
        ("exp(x)/(1 + exp(2*x))", "-Inf", "Inf"),
        ("x*exp(-x)", "0", "Inf"),
        ("log(x)", "1", "3"),
        ("abs(x)", "-1", "2"),
        ("sin(x)^2", "0", "2*pi"),
        ("1/sqrt(1 - x^2)", "-1/2", "1/2"),
        ("x/(x^2 + 2*x + 5)", "-3", "4"),
        ("cos(x)^3", "1", "5"),
    ];
    let mut failed = Vec::new();
    for (f, a, b) in cases {
        let (f, a, b) = (e(f), e(a), e(b));
        let v = calculus::definite(&f, &x(), &a, &b).unwrap_or_else(|err| panic!("int({f}, {a}, {b}): {err}"));
        if check::definite(&f, &x(), &a, &b, &v) != Some(true) {
            failed.push(format!("int({f}, {a}, {b}) = {v}"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    // divergent integrals across poles are reported, not given a finite value
    for (f, a, b) in [("tan(x)^2", "0", "pi"), ("1/sin(x)^2", "4", "8"), ("1/cos(x)^2", "4", "5"), ("tan(x)", "0", "pi"), ("1/x", "-1", "1")] {
        assert!(calculus::definite(&e(f), &x(), &e(a), &e(b)).is_err(), "int({f}, {a}, {b})");
    }
}

#[test]
fn limits_agree_with_nearby_values() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    // function, point, side
    let cases = [
        ("(1 + x)^(1/x)", "0", Dir::Both),
        ("cos(x)^(1/x^2)", "0", Dir::Both),
        ("(1 + 2*x)^(1/x)", "0", Dir::Both),
        ("x^(1/(x - 1))", "1", Dir::Both),
        ("sin(x)/x", "0", Dir::Both),
        ("(1 - cos(x))/x^2", "0", Dir::Both),
        ("x*log(x)", "0", Dir::Right),
        ("atan(exp(x))", "Inf", Dir::Both),
        ("atan(exp(x))", "-Inf", Dir::Both),
        ("cos(exp(-x))", "Inf", Dir::Both),
        ("atan(sinh(x))", "Inf", Dir::Both),
        ("(1 + 1/x)^x", "Inf", Dir::Both),
        ("x*sin(1/x)", "Inf", Dir::Both),
        ("(x^2 + 1)/(3*x^2 - x)", "Inf", Dir::Both),
        ("exp(-x)*x^5", "Inf", Dir::Both),
        ("1/x", "0", Dir::Right),
    ];
    let mut failed = Vec::new();
    for (f, a, dir) in cases {
        let (f, a) = (e(f), e(a));
        let v = limit(&f, &x(), &a, dir).unwrap_or_else(|err| panic!("limit({f}, {a}): {err}"));
        if check::limit(&f, &x(), &a, dir, &v) != Some(true) {
            failed.push(format!("limit({f}, {a}) = {v}"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Round 4: the exponential and logarithmic cases of the integrator, each checked the same
/// way (differentiated back), and definite integrals that need the new methods.
#[test]
fn elementary_extensions_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let integrands = [
        "(x - 1)*exp(x)/x^2",
        "x*exp(x)/(x + 1)^2",
        "exp(2*x)*(2*x^2 - 2*x + 1)/x^2",
        "exp(x)/x - exp(x)/x^2",
        "exp(x)*log(x) + exp(x)/x",
        "sin(log(x))",
        "x*cos(log(x))",
        "log(x)^2*sin(log(x))/x",
        "exp(exp(x))*exp(x)",
        "x/cosh(x)^2",
        "x*tanh(x)^2",
        "x/sinh(x)^2",
        "sinh(x)*exp(x)",
        "x*asin(x)",
        "x*acos(x)",
        "x^3*sqrt(x^2 + 1)",
        "1/(2 + sin(x))",
        "1/(1 + sin(x) + cos(x))",
        "sin(x)/(1 + sin(x))",
        "1/(3 + 5*cos(2*x))",
        "atan(exp(x))*exp(x)",
    ];
    let mut failed = Vec::new();
    for s in integrands {
        let f = e(s);
        let big_f = calculus::integrate(&f, &x()).unwrap_or_else(|| panic!("no antiderivative of {s}"));
        match check::antiderivative(&f, &big_f, &x()) {
            Some(true) => {}
            verdict => failed.push(format!("{s} → {big_f}: {verdict:?}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    let cases = [
        ("1/(2 + cos(x))", "0", "10"),
        ("1/(2 + sin(x))", "-3", "9"),
        ("abs(x - 1/2)*sin(x)", "0", "1"),
        ("sign(x)*x^2*exp(x)", "-1", "2"),
        ("x/cosh(x)^2", "-1", "3"),
        ("sin(log(x))", "1", "10"),
    ];
    for (f, a, b) in cases {
        let (f, a, b) = (e(f), e(a), e(b));
        let v = calculus::definite(&f, &x(), &a, &b).unwrap_or_else(|err| panic!("int({f}, {a}, {b}): {err}"));
        if check::definite(&f, &x(), &a, &b, &v) != Some(true) {
            failed.push(format!("int({f}, {a}, {b}) = {v}"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Round 5: the Risch algorithm for towers of exponentials and logarithms. Derivatives of
/// elementary functions are integrated back (each checked numerically), and none is ever
/// reported as non-elementary; the integrands the heuristics alone did not do are marked.
#[test]
fn risch_towers_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    use numera_sym::risch::{risch, Verdict};
    let antiderivatives = [
        // the heuristics alone found no antiderivative of these derivatives
        "x^x/(1 + x)",
        "exp(exp(x))/(1 + x)",
        "exp(x)*log(x)/(x + 1)^2",
        "exp(x^2)/(log(x) + 1)",
        "log(x)*exp(x)/(x + exp(x))",
        "exp(x)/(log(x) + exp(x))",
        "x/(1 + log(x)*exp(x))",
        // towers that both find
        "exp(x)*log(x)",
        "log(log(x))*x",
        "log(exp(x) + 1)",
        "exp(x)/(x + 1)",
        "exp(x*log(x))",
        "exp(exp(x))/x",
        "log(x)^2*exp(x)/(1 + x^2)",
        "log(x^2 + 1)*exp(x*exp(x))",
        "1/(exp(x) + x)",
        "log(exp(x) + log(x))",
        "x^3*exp(-x^2)",
        "log(x)/(log(x) + 1)",
        "exp(2*x)*log(log(x))",
        "exp(x)/(x + log(x))^2",
        "x*exp(x)/(exp(x) + 2)^2",
        "atan(exp(x))*x",
        "log(log(x)^2 + 1)/x",
        "(exp(x)*log(x) + x)^3",
        "x^2*exp(log(x)*exp(x))",
        "log(exp(x)/x)*exp(x)",
        "exp(10)*x^4/(exp(x) + 9)^2",
        "exp(x + exp(2*x + 4))",
        "exp(2*x*exp(x)/(x^2 + 1))",
    ];
    let mut failed = Vec::new();
    for s in antiderivatives {
        let f = calculus::diff(&e(s), &x());
        if matches!(risch(&f, &x()), Verdict::NonElementary(_)) {
            failed.push(format!("d/dx {s} reported as not elementary"));
            continue;
        }
        match calculus::integrate(&f, &x()) {
            Some(big_f) if check::antiderivative(&f, &big_f, &x()) == Some(true) => {}
            other => failed.push(format!("d/dx {s} → {other:?}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Integrals proved non-elementary by the Risch algorithm: logarithmic integrals, the
/// exponential integral, the error function, dilogarithms and nested exponentials.
#[test]
fn risch_proves_non_elementary() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    use numera_sym::risch::{risch, Verdict};
    let proved = [
        "exp(x^2)",
        "exp(-x^2)",
        "pi*exp(x^2) + x",
        "exp(x)/x",
        "exp(1/x)",
        "x^5*exp(x)/(x + 1)",
        "x^3*exp(x^2)/(x^2 + 1)",
        "1/log(x)",
        "log(log(x))",
        "log(x)/(x + 1)",
        "log(x)*log(x + 1)",
        "exp(exp(x))",
        "x^x",
        "exp(x)*log(x)",
        "exp(x)*log(x)^2",
        "exp(-x^2)*log(x)",
        "1/(exp(x) + x)",
        "exp(x)/(exp(x) - x)",
        "x*exp(x^2)*log(x)",
        // round 6: trigonometric functions
        "exp(x)*sin(x)/x",
        "sin(x)/x",
        "cos(x^2)",
        // round 14: a radical in a mixed tower (t = sqrt(x); erfi, a log integral)
        "exp(x)/sqrt(x)",
        "1/log(x + sqrt(x))",
    ];
    let mut failed = Vec::new();
    for s in proved {
        match risch(&e(s), &x()) {
            Verdict::NonElementary(_) => {}
            v => failed.push(format!("{s}: {v:?}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    // with a numeric constant whose relations are unknown (log(3)): no proof is claimed
    for s in ["exp(log(3)*x^2)"] {
        assert!(matches!(risch(&e(s), &x()), Verdict::Unknown), "{s}");
    }
    // with a symbolic parameter: a proof for generic values, with its condition
    match risch(&e("exp(a*x^2)"), &x()) {
        Verdict::NonElementary(c) => assert_eq!(c, vec![e("a")]),
        v => panic!("exp(a*x^2): {v:?}"),
    }
}

/// Round 6: residues that are the roots of an irreducible cubic or quartic give a
/// `rootsum`, which differentiates back and evaluates numerically (a definite integral
/// from it against quadrature).
#[test]
fn risch_root_sums_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    use numera_sym::risch::{risch, Verdict};
    for s in ["1/(x^3 + x + 1)", "x/(x^4 + x + 1)", "exp(x)/(exp(3*x) + exp(x) + 1)", "1/(x*(log(x)^3 + log(x) + 1))"] {
        let f = e(s);
        let Verdict::Found(big_f) = risch(&f, &x()) else { panic!("{s}") };
        assert!(big_f.to_string().contains("rootsum("), "{s}: {big_f}");
        assert_eq!(check::antiderivative(&f, &big_f, &x()), Some(true), "{s}: {big_f}");
    }
    let f = e("1/(x^3 + x + 1)");
    let Verdict::Found(big_f) = risch(&f, &x()) else { panic!() };
    let at = |v: f64| check::value_at(&big_f, &x(), numera_sym::eval::Complex::real(v)).unwrap();
    let exact = at(1.0).sub(at(0.0));
    // Simpson's rule on [0, 1]
    let n = 2000;
    let g = |t: f64| 1.0 / (t * t * t + t + 1.0);
    let h = 1.0 / n as f64;
    let q = (0..=n).map(|i| g(i as f64 * h) * if i == 0 || i == n { 1.0 } else if i % 2 == 1 { 4.0 } else { 2.0 }).sum::<f64>() * h / 3.0;
    assert!((exact.re - q).abs() < 1e-9 && exact.im.abs() < 1e-9, "{exact:?} vs {q}");
}
