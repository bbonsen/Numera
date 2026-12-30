//! Round 12 of the symbolic engine: `symsum` of definite sums whose answer is a sum of
//! several hypergeometric terms (Zeilberger with boundary terms, solved by Hyper); `int`
//! with higher roots that have places at infinity and residues of both signs; the ranges
//! of fractional powers in the conditions of `solve`. Each case failed before its change.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}")).trim().to_string()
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
fn definite_sums_of_several_hypergeometric_terms() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n x");
    // each closed form against the sum added up term by term, n = 0 … 7
    for f in ["nchoosek(n, k)/(k + 1)", "nchoosek(n, k)/(k + 2)", "3^k*nchoosek(n, k)/(k + 1)", "nchoosek(2*n, k)", "nchoosek(n + 1, k)"] {
        let s = shown(&mut it, &format!("S = symsum({f}, k, 0, n)"));
        assert!(!s.contains("symsum"), "{f}: {s}");
        for nv in 0..8 {
            let closed = number(&mut it, &format!("subs(S, n, {nv})"));
            let direct = number(&mut it, &format!("symsum(subs({f}, n, {nv}), k, 0, {nv})"));
            assert!((closed - direct).abs() < 1e-9 * (1.0 + direct.abs()), "{f} at n = {nv}: {closed} vs {direct}");
        }
    }
    let s = shown(&mut it, "symsum(nchoosek(2*n, k), k, 0, n)");
    assert!(s.contains("nchoosek(2*n, n)") && s.contains("4^n"), "{s}");
    // a parameter
    let s = shown(&mut it, "symsum(nchoosek(n, k)*x^k/(k + 1), k, 0, n)");
    assert!(s.contains("(x + 1)^(n + 1)"), "{s}");
    // no hypergeometric closed form: the sums stay
    for f in ["nchoosek(n, k)^3", "(-1)^k*nchoosek(n, k)^2", "nchoosek(n, k)*nchoosek(2*k, k)*(-1)^k"] {
        let s = shown(&mut it, &format!("symsum({f}, k, 0, n)"));
        assert!(s.contains("symsum"), "{f}: {s}");
    }
}

#[test]
fn integrals_with_higher_roots_at_infinity() {
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in [
        "(x^3 + 1)^(1/3)/x",
        "x*(x^3 + 1)^(1/3)",
        "x/(x^3 + 1)^(2/3)",
        "x*(x^3 + 1)^(1/3) - 2*(x^3 + 1)^(1/3)/x",
        "x^2*(x^4 + 1)^(1/4) + (x^4 + 1)^(1/4)/x",
        "x^4*(x^6 + 1)^(1/6)",
    ] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        assert!(!shown(&mut it, "F").contains("int("), "{f}: not integrated");
        for p in [1.3, 2.7] {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
    for f in ["(x^3 + 1)^(1/3)/x + (x^3 + 1)^(1/3)", "x*(x^3 + 1)^(2/3)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}
