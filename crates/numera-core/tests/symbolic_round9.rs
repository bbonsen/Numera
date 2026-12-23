//! Round 9 of the symbolic engine, through `int`: the Risch algorithm for algebraic
//! functions of one radical (rational part, logarithms whose residues lie at places with
//! rational coordinates or come from sums in the integrand, radicals of linear fractional
//! functions) and proofs for elliptic and hyperelliptic integrals. Each case failed
//! before its change.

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
fn algebraic_integrals_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in [
        "1/(x*sqrt(x^3 + 1))",
        "sqrt(x^3 + 1)/x",
        "(x + 1)/((x - 2)*sqrt(x^3 + 1))",
        "x/sqrt(x^4 + 1)",
        "1/(x*sqrt(x^4 + 1))",
        "(5*x^4 + 1)/(2*sqrt(x^5 + x))",
        "5*x^4/((sqrt(x^5 + 2) + 1)*sqrt(x^5 + 2))",
        "x^(1/3)/(x + 1)",
        "sqrt((x + 1)/(x - 1))",
        "((x + 1)/(x - 1))^(1/3)",
    ] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        for p in [1.3, 2.7] {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
}

#[test]
fn elliptic_and_hyperelliptic_integrals_are_not_elementary() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    for f in ["1/sqrt(x^3 + 1)", "sqrt(1 - x^4)", "sqrt(x^5 + x)", "x/sqrt(x^6 + 1)", "1/((x - 2)*sqrt(x^3 + 1))", "(3*x^2 + 2)/(2*sqrt(x^3 + 1))"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}

#[test]
fn sums_in_closed_form() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n x");
    // polynomial, geometric and telescoping sums with a symbolic bound, checked at n = 6
    for (f, lo) in [("k^3", "1"), ("k*2^k", "0"), ("k^2*3^k", "1"), ("x^k", "0"), ("1/(k*(k + 1))", "1"), ("1/((k + 1)*(k + 3))", "0")] {
        shown(&mut it, &format!("S = symsum({f}, k, {lo}, n);"));
        let closed = shown(&mut it, "S");
        assert!(!closed.contains("symsum"), "{f}: {closed}");
        let a = number(&mut it, "subs(subs(S, n, 6), x, 0.4)");
        let b = number(&mut it, &format!("subs(symsum({f}, k, {lo}, 6), x, 0.4)"));
        assert!((a - b).abs() < 1e-9 * (1.0 + b.abs()), "{f}: {a} vs {b}");
    }
    // series
    for (f, lo, v) in [
        ("1/k^2", "1", std::f64::consts::PI.powi(2) / 6.0),
        ("1/k^4", "2", std::f64::consts::PI.powi(4) / 90.0 - 1.0),
        ("k/2^k", "1", 2.0),
        ("1/(4*k^2 - 1)", "1", 0.5),
        ("k^2/factorial(k)", "0", 2.0 * std::f64::consts::E),
    ] {
        let s = shown(&mut it, &format!("symsum({f}, k, {lo}, Inf)"));
        assert!(!s.contains("symsum"), "{f}: {s}");
        let a = number(&mut it, &format!("symsum({f}, k, {lo}, Inf)"));
        assert!((a - v).abs() < 1e-12, "{f}: {a}");
    }
    let s = shown(&mut it, "symsum(x^k/factorial(k), k, 0, Inf)");
    assert!(s.contains("exp(x)"), "{s}");
    // no closed form here: the sum stays as it is (Σ 1/k is harmonic(n) since round 10)
    assert!(shown(&mut it, "symsum(1/k^3, k, 1, n)").contains("symsum"));
}
