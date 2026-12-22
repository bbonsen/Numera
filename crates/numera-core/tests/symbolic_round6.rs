//! Round 6 of the symbolic engine: the Risch algorithm for trigonometric integrands,
//! proofs with symbolic parameters, and exponentials with fractional multiples, through
//! `int`. Each case failed before its change. (`rootsum` answers are checked in
//! `symbolic_cross_checks.rs`: the heuristics, which run first, give the integrals that
//! `int` sees in radicals or floats.)

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
fn error(it: &mut Interpreter, src: &str) -> String {
    match it.eval(src) {
        Ok(out) => panic!("{src} printed {out} instead of an error"),
        Err(e) => e.to_string(),
    }
}
/// The value printed as `ans = …`.
fn ans(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    let (_, v) = out.split_once(" =").unwrap_or_else(|| panic!("{src} printed {out}"));
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn number(it: &mut Interpreter, src: &str) -> f64 {
    ans(it, &format!("sprintf('%.15g', double({src}))")).trim_matches('"').trim_matches('\'').parse().unwrap_or_else(|e| panic!("{src}: {e}"))
}
/// `|F'(p) − f(p)|` for the antiderivative `F` that `int` returns.
fn residual(it: &mut Interpreter, f: &str, p: f64) -> f64 {
    shown(it, &format!("syms x; f = {f}; F = int(f, x);"));
    number(it, &format!("subs(diff(F, x) - f, x, {p})")).abs()
}

#[test]
fn trigonometric_and_root_sum_integrals_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in [
        "x^2*exp(x)*cos(x)",
        "x*tan(x)^2",
        "sin(log(x))",
        "exp(x)*sin(x)*x",
        "cos(2*x)*sin(x)*exp(x)",
        "1/(x^3 + x + 1)",
        "x/(x^4 + x + 1)",
        "exp(x)/(exp(3*x) + exp(x) + 1)",
        "exp(x/2)/(1 + exp(x))",
        "x*exp(x/2)*exp(x/3)",
    ] {
        for p in [0.3, 1.1] {
            let r = residual(&mut it, f, p);
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
}

#[test]
fn proofs_with_trigonometric_functions_and_parameters() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    shown(&mut it, "syms x a");
    // (sin(x)/x is sinint(x) by the heuristics, which run first)
    for f in ["sin(x^2)", "exp(x^2)*cos(x)", "exp(x)*sin(x)/x", "cos(x)/log(x)", "exp(x/2)/x + exp(x)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("(it has no elementary antiderivative)"), "{f}: {e}");
    }
    for f in ["exp(a*x^3)", "exp(a*x)/x", "sin(a*x)/(x + 1)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("for generic values of a; the proof assumes a ≠ 0"), "{f}: {e}");
    }
    let e = error(&mut it, "int(log(x)/(x + a), x)");
    assert!(e.contains("the proof assumes a ≠ 0"), "{e}");
}
