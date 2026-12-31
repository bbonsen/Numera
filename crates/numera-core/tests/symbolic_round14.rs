//! Round 14 of the symbolic engine: closed forms of definite sums checked at their first
//! values (and mended with `kroneckerDelta` where a recurrence's answer is wrong there);
//! `int` with residues in a number field; one radical in a tower of exponentials and
//! logarithms. Each case failed or was wrong before its change.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}")).trim().to_string()
}
fn number(it: &mut Interpreter, src: &str) -> f64 {
    let out = shown(it, &format!("sprintf('%.15g', double({src}))"));
    let (_, v) = out.split_once(" =").unwrap_or_else(|| panic!("{src} printed {out}"));
    v.trim().trim_matches('"').trim_matches('\'').parse().unwrap_or_else(|e| panic!("{src}: {e}"))
}

#[test]
fn definite_sums_at_their_first_values() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms k n");
    // was 0, which is wrong at n = 0
    let s = shown(&mut it, "symsum((-1)^k*nchoosek(n, k), k, 0, n)");
    assert!(s.contains("kroneckerDelta(n)"), "{s}");
    // each closed form against the sum added up, from n = 0 (the empty sum where the
    // lower bound is 1) to n = 7
    let cases = [
        ("(-1)^k*nchoosek(n, k)", "0", "n"),
        ("(-1)^k*k*nchoosek(n, k)", "0", "n"),
        ("(-1)^k*nchoosek(n, k)", "1", "n"),
        ("(-1)^k*nchoosek(n, k)", "0", "n - 1"),
        ("nchoosek(n, k)", "0", "n"),
        ("k*nchoosek(n, k)", "0", "n"),
        ("nchoosek(n, k)^2", "0", "n"),
        ("nchoosek(n, k)/(k + 1)", "0", "n"),
        ("nchoosek(2*n, 2*k)", "0", "n"),
        ("nchoosek(n, 2*k)", "0", "n"),
        ("nchoosek(2*n, k)", "0", "n"),
        ("(-1)^k*nchoosek(2*n, k)", "0", "2*n"),
        ("k*factorial(k)", "0", "n"),
    ];
    for (f, lo, hi) in cases {
        let s = shown(&mut it, &format!("S = symsum({f}, k, {lo}, {hi})"));
        assert!(!s.contains("symsum"), "{f}: {s}");
        for nv in 0..8 {
            let closed = number(&mut it, &format!("subs(S, n, {nv})"));
            let direct = number(&mut it, &format!("symsum(subs({f}, n, {nv}), k, {lo}, subs({hi}, n, {nv}))"));
            assert!((closed - direct).abs() < 1e-9 * (1.0 + direct.abs()), "{f} from {lo} to {hi} at n = {nv}: {closed} vs {direct}");
        }
    }
}

/// `F` from `int`, its derivative against the integrand at two points, by a central
/// difference of `F` itself.
fn check_integral(it: &mut Interpreter, f: &str) {
    let out = shown(it, &format!("F = int({f}, x)"));
    assert!(!out.contains("int("), "{f}: {out}");
    for p in [1.3, 2.7] {
        let h = 1e-5;
        let d = (number(it, &format!("subs(F, x, {})", p + h)) - number(it, &format!("subs(F, x, {})", p - h))) / (2.0 * h);
        let v = number(it, &format!("subs({f}, x, {p})"));
        assert!((d - v).abs() < 1e-5 * (1.0 + v.abs()), "{f} at {p}: F' = {d}, f = {v}; F = {out}");
        let exact = number(it, &format!("subs(diff(F, x) - ({f}), x, {p})"));
        assert!(exact.abs() < 1e-9 * (1.0 + v.abs()), "{f} at {p}: diff(F) - f = {exact}");
    }
}

#[test]
fn integrals_over_number_fields_and_mixed_towers() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    for f in [
        // residues ±1/sqrt(2), ±1/sqrt(3), and at the irrational places x^3 = 2, x^2 = 3
        "1/(x*sqrt(x^3 + 2))",
        "1/(x*(x^3 + 2)^(1/3))",
        "1/(x*sqrt(x^4 + 3))",
        "x^2/((x^3 - 2)*sqrt(x^3 + 1))",
        "x/((x^2 - 3)*sqrt(x^4 + 1))",
        // one radical with exponentials and logarithms
        "log(sqrt(x + 1) + 1)",
        "exp(x^(1/3))",
        "log(x^2 + 1)/sqrt(x)",
        "sqrt(exp(x) + 1)",
        "1/(1 + sqrt(exp(x) - 1))",
    ] {
        check_integral(&mut it, f);
    }
    // proofs: a logarithm over Q(sqrt(2)) and an elliptic integral left over; erfi; Ei
    for f in ["(1/x + 1)/sqrt(x^3 + 2)", "sqrt(x)*exp(x)", "exp(sqrt(x))/x"] {
        let e = it.eval(&format!("int({f}, x)")).map(|o| o.to_string()).unwrap_or_else(|e| e.to_string());
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}
