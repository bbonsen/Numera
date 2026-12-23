//! Round 10 of the symbolic engine: `int` with several square roots and with logarithms
//! whose zeros lie at irrational places; `symsum` by Gosper's algorithm and with harmonic
//! numbers; `harmonic`. Each case failed before its change.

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
fn integrals_with_several_roots_and_irrational_places() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in [
        "x/(sqrt(x^2 + 1)*sqrt(x^2 + 2))",
        "sqrt(x)/sqrt(x^3 + 1)*(x^3 + 1)",
        "sqrt(x^3 + 1)*(3*x^2*(x^2 + 2)/(2*(x^3 + 1)) - 2*x)/((x^2 + 2)^2 - x^3 - 1)",
        "sqrt(x^4 + 1)*(2*x^3*(x^2 + x)/(x^4 + 1) - (2*x + 1))/((x^2 + x)^2 - x^4 - 1)",
    ] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        for p in [1.3, 2.7] {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
    for f in ["sqrt(x) + 1/sqrt(x^3 + 1)", "sqrt(x^3 + 1) + sqrt(x^3 + 2)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}

#[test]
fn gosper_sums_and_harmonic_numbers() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n m");
    assert_eq!(shown(&mut it, "symsum(k*factorial(k), k, 0, n)").trim(), "ans = factorial(n + 1) - 1");
    for (f, lo) in [
        ("(-1)^k*nchoosek(m, k)", 0),
        ("(-1)^k*nchoosek(m, k)/(k + 1)", 0),
        ("k/factorial(k + 1)", 0),
        ("nchoosek(2*k, k)/4^k", 0),
        ("(4*k + 1)*factorial(k)/factorial(2*k + 1)", 0),
        ("1/k + 1/(k*(k + 2))", 1),
    ] {
        let s = shown(&mut it, &format!("S = symsum({f}, k, {lo}, n)"));
        assert!(!s.contains("symsum"), "{f}: {s}");
        // against the sum added up term by term at n = 7 (and m = 5)
        let direct = number(&mut it, &format!("symsum(subs({f}, m, 5), k, {lo}, 7)"));
        let closed = number(&mut it, "subs(S, [n m], [7 5])");
        assert!((direct - closed).abs() < 1e-9 * (1.0 + direct.abs()), "{f}: {direct} vs {closed}");
    }
    assert_eq!(shown(&mut it, "symsum(1/k, k, 1, n)").trim(), "ans = harmonic(n)");
    assert_eq!(shown(&mut it, "harmonic(sym(10))").trim(), "ans = 7381/2520");
    let h = number(&mut it, "harmonic(0.5)");
    assert!((h - (2.0 - 2.0 * 2f64.ln())).abs() < 1e-12, "{h}");
    // still left as sums: partial sums of k! and of binomial rows
    assert!(shown(&mut it, "symsum(factorial(k), k, 0, n)").contains("symsum"));
    assert!(shown(&mut it, "symsum(nchoosek(m, k), k, 0, n)").contains("symsum"));
}
