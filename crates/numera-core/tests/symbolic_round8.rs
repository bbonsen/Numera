//! Round 8 of the symbolic engine, through `int`: square roots of quadratics through
//! hyperbolic (Euler) substitutions, `asin`/`acos` of nonlinear arguments, and
//! `atan(tan x)` in trigonometric proofs. Each case failed before its change.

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
fn radical_integrals_differentiate_back() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    for (f, ps) in [
        ("sqrt(x^2 + 1)", [0.3, 1.7]),
        ("x^2/sqrt(x^2 + 4)", [0.3, 1.7]),
        ("sqrt(x^2 + 2*x + 5)", [0.3, 1.7]),
        ("1/(x*sqrt(x^2 + 1))", [0.3, 1.7]),
        ("x^3*sqrt(x^2 + 1)", [0.3, 1.7]),
        ("sqrt(x^2 - 1)", [1.3, 2.7]),
        ("1/((x + 1)*sqrt(x^2 - 1))", [1.3, 2.7]),
        ("x*asin(x^2)", [0.3, 0.7]),
        ("atan(tan(x))^2*cos(x)", [0.3, 0.7]),
    ] {
        shown(&mut it, &format!("syms x; f = {f}; F = int(f, x);"));
        for p in ps {
            let r = number(&mut it, &format!("subs(diff(F, x) - f, x, {p})")).abs();
            assert!(r < 1e-8, "{f} at {p}: residual {r}");
        }
    }
}

#[test]
fn proofs_with_radicals_and_arctangents_of_tangents() {
    // the answers must not depend on the machine's load
    numera_sym::risch::set_time_scale(0);
    let mut it = Interpreter::new();
    shown(&mut it, "syms x");
    for f in ["exp(x)/sqrt(x^2 + 1)", "log(x)/sqrt(x^2 + 1)", "asin(x^2)/x", "atan(tan(x))*cos(x) + sin(x^2)"] {
        let e = error(&mut it, &format!("int({f}, x)"));
        assert!(e.contains("no elementary antiderivative"), "{f}: {e}");
    }
}
