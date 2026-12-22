//! Round 7 of the symbolic engine, through `int`: complex residues with trigonometric
//! functions, `asin`/`acos` and `√(1 − u²)` through `u = sin θ`, proofs with
//! arctangents, and exact `rootsum` answers in place of floats for rational functions.
//! Each case failed before its change.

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
fn number(it: &mut Interpreter, src: &str) -> f64 {
    let out = shown(it, &format!("sprintf('%.15g', double({src}))"));
    let (_, v) = out.split_once(" =").unwrap_or_else(|| panic!("{src} printed {out}"));
    v.trim().trim_matches('"').trim_matches('\'').parse().unwrap_or_else(|e| panic!("{src}: {e}"))
}

#[test]
fn new_integrals_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in [
        "asin(x)^2",
        "x*acos(x)^2",
        "exp(asin(x))",
        "1/((x + 2)*sqrt(1 - x^2))",
        "x^2*sqrt(3 - 2*x - x^2)",
        "asin(x)*log(x)",
        "atan(x)^2/(1 + x^2)",
        "sin(x)/(1 + sin(x)^3)",
        "1/(cos(x)^3 + 2)",
        "1/(1 + cos(x)^2)",
    ] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        for p in [0.3, 0.7] {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
}

#[test]
fn proofs_with_inverse_trigonometric_functions() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    for f in ["asin(x)/x", "asin(x)/(1 + x^2)", "atan(x)/x", "atan(x)^2", "atan(exp(x))", "atan(x)*exp(x)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}

#[test]
fn rational_functions_get_exact_root_sums() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    let out = shown(&mut it, "syms x; F = int(x/(x^4 + x + 1), x)");
    assert!(out.contains("rootsum(") && !out.contains('.'), "{out}");
    let exact = number(&mut it, "subs(F, x, 1) - subs(F, x, 0)");
    let quad = number(&mut it, "integral(@(t) t./(t.^4 + t + 1), 0, 1)");
    assert!((exact - quad).abs() < 1e-9, "{exact} vs {quad}");
}
