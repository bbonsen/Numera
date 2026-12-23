//! Round 11 of the symbolic engine: `int` with logarithms for cube and higher roots;
//! `symsum` by Gosper's algorithm to `Inf` and by Zeilberger's algorithm for definite
//! binomial sums. Each case failed before its change.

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
fn integrals_with_higher_roots() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for f in ["1/(x*(x^2 + 1)^(1/3))", "(x^2 + 1)^(1/3)/x", "1/(x*(x^4 + 1)^(1/3))", "1/(x*(x^3 + 1)^(1/4))", "1/(x*(x^5 + 1)^(1/6))"] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        assert!(!shown(&mut it, "F").contains('i'), "{f}: not real");
        for p in [1.3, 2.7] {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
    for f in ["(x^2 + 1)^(1/3)", "1/(x*(x^2 + 1)^(1/3)) + 1/(x^2 + 1)^(1/3)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}

#[test]
fn definite_and_infinite_hypergeometric_sums() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n m j");
    for (src, want) in [
        ("symsum(nchoosek(n, k), k, 0, n)", "ans = 2^n"),
        ("symsum(nchoosek(n, k)^2, k, 0, n)", "ans = nchoosek(2*n, n)"),
        ("symsum(nchoosek(n, k)*nchoosek(m, j - k), k, 0, j)", "ans = nchoosek(m + n, j)"),
        ("symsum(nchoosek(n, k)*2^k, k, 0, n)", "ans = 3^n"),
        ("symsum(factorial(k)/factorial(k + 3), k, 1, Inf)", "ans = 1/12"),
        ("symsum(nchoosek(2*k, k)/((k + 1)*4^k), k, 1, Inf)", "ans = 1"),
    ] {
        assert_eq!(shown(&mut it, src), want, "{src}");
    }
    // against the sum added up term by term at n = 6
    let s = shown(&mut it, "S = symsum(k^2*nchoosek(n, k), k, 0, n)");
    assert!(!s.contains("symsum"), "{s}");
    let closed = number(&mut it, "subs(S, n, 6)");
    assert!((closed - 672.0).abs() < 1e-9, "{closed}");
    // no closed form: the sum stays
    assert!(shown(&mut it, "symsum(nchoosek(n, k)^3, k, 0, n)").contains("symsum"));
}
