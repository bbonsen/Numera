//! Regression tests for the symbolic bugs found in the review of 0.5.0 (SY-1 to SY-9) and
//! the interval assumptions (GF-2). Each case returned a wrong answer before its fix.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
/// The value printed as `ans = …`.
fn ans(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    let v = out.strip_prefix("ans =").unwrap_or_else(|| panic!("{src} printed {out}"));
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn error(it: &mut Interpreter, src: &str) -> String {
    match it.eval(src) {
        Ok(out) => panic!("{src} printed {out} instead of an error"),
        Err(e) => e.to_string(),
    }
}

fn syms() -> Interpreter {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x a");
    it
}

#[test]
fn sy1_two_sided_limits_of_one_to_the_infinity() {
    let mut it = syms();
    assert_eq!(ans(&mut it, "limit((1+x)^(1/x), x, 0)"), "exp(1)");
    assert_eq!(ans(&mut it, "limit(cos(x)^(1/x^2), x, 0)"), "exp(-1/2)");
    assert_eq!(ans(&mut it, "limit((1+2*x)^(1/x), x, 0)"), "exp(2)");
    assert_eq!(ans(&mut it, "limit(x^(1/(x-1)), x, 1)"), "exp(1)");
    assert_eq!(ans(&mut it, "sym(1)^inf"), "NaN");
    assert_eq!(ans(&mut it, "sym(1)^(-inf)"), "NaN");
    // continuous functions still take the shortcut
    assert_eq!(ans(&mut it, "limit(x^2 + 1, x, 2)"), "5");
}

#[test]
fn sy2_definite_integrals_across_poles_and_jumps() {
    let mut it = syms();
    // a pole inside: Inf when both sides diverge upwards, NaN when they go both ways
    // (as MATLAB; round 16 — they were errors before)
    for (src, want) in [
        ("int(tan(x)^2, x, 0, pi)", "Inf"),
        ("int(1/sin(x)^2, x, 4, 8)", "Inf"),
        ("int(1/cos(x)^2, x, 4, 5)", "Inf"),
        ("int(tan(x), x, 0, pi)", "NaN"),
    ] {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
    // the antiderivative jumps at pi/2, the integrand does not
    assert_eq!(ans(&mut it, "int(1/(1+tan(x)^2), x, 0, pi)"), "pi/2");
    // an integrable singularity inside the interval
    assert_eq!(ans(&mut it, "int(log(x^2), x, -1, 1)"), "-4");
    assert_eq!(ans(&mut it, "int(x^(sym(-1)/3), x, 0, 8)"), "6");
}

#[test]
fn sy3_exponentials_inside_bounded_functions() {
    let mut it = syms();
    assert_eq!(ans(&mut it, "limit(atan(exp(x)), x, inf)"), "pi/2");
    assert_eq!(ans(&mut it, "limit(atan(exp(x)), x, -inf)"), "0");
    assert_eq!(ans(&mut it, "limit(cos(exp(-x)), x, inf)"), "1");
    assert_eq!(ans(&mut it, "limit(atan(sinh(x)), x, inf)"), "pi/2");
    assert_eq!(ans(&mut it, "limit(sin(exp(-x))*exp(x), x, inf)"), "1");
    assert_eq!(ans(&mut it, "int(exp(x)/(1+exp(2*x)), x, -inf, inf)"), "pi/2");
}

#[test]
fn sy4_spurious_roots_and_interval_assumptions() {
    let mut it = syms();
    for src in ["solve(sqrt(x)==-1, x)", "solve(abs(x)==-2, x)", "solve(asin(x)==5, x)", "solve(exp(x)==0, x)"] {
        assert_eq!(ans(&mut it, src), "[](0×0 sym)", "{src}");
    }
    assert_eq!(ans(&mut it, "solve(abs(x)==2, x).'"), "[2, -2]");
    shown(&mut it, "assume(x > 3)");
    assert_eq!(ans(&mut it, "solve(x^2==4, x)"), "[](0×0 sym)");
    assert_eq!(ans(&mut it, "solve(x^2==16, x)"), "4");
    shown(&mut it, "assume(x, 'clear')");
    assert_eq!(ans(&mut it, "solve(x^2==4, x).'"), "[-2, 2]");
}

#[test]
fn gf2_interval_assumptions_scoped_to_the_interpreter() {
    let mut it = syms();
    shown(&mut it, "assume(x > 3)");
    assert_eq!(ans(&mut it, "assumptions(x)"), "3 < x");
    assert_eq!(ans(&mut it, "simplify(abs(x - 3))"), "x - 3");
    assert_eq!(ans(&mut it, "isAlways(x > 2)"), "1");
    shown(&mut it, "assume(x >= -1); assumeAlso(x < 2)");
    assert_eq!(ans(&mut it, "assumptions(x)"), "[-1 <= x, x < 2]");
    assert_eq!(ans(&mut it, "solve(x^2 == 9, x)"), "[](0×0 sym)");
    assert!(error(&mut it, "assumeAlso(x > 5)").contains("contradicts"));
    // another interpreter on the same thread sees none of this
    let mut other = syms();
    assert_eq!(ans(&mut other, "solve(x^2 == 9, x).'"), "[-3, 3]");
    assert_eq!(ans(&mut it, "solve(x^2 == 1, x).'"), "[-1, 1]");
}

#[test]
fn sy5_simplify_of_nested_trig_stays_fast() {
    let mut it = syms();
    let start = std::time::Instant::now();
    assert_eq!(ans(&mut it, "simplify(sin(sin(sin(sin(x+1)+1)+1)+1))"), "sin(sin(sin(sin(x + 1) + 1) + 1) + 1)");
    shown(&mut it, "d = simplify(diff(sin(x)^5*exp(x^2)*log(x), x, 4));");
    assert_eq!(ans(&mut it, "isAlways(simplify(d - diff(sin(x)^5*exp(x^2)*log(x), x, 4)) == 0)"), "1");
    // both ran for minutes before the size budget (generous for slow debug builds)
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    assert_eq!(ans(&mut it, "simplify(sin(x)^2 + cos(x)^2)"), "1");
    assert_eq!(ans(&mut it, "simplify(sin(2*x)/cos(x))"), "2*sin(x)");
}

#[test]
fn sy6_exact_arithmetic_stays_exact() {
    let mut it = syms();
    assert_eq!(ans(&mut it, "sym(2)^5000/sym(2)^4999"), "2");
    assert_eq!(ans(&mut it, "sym(2)^70000 - sym(2)^70000"), "0");
    assert_eq!(ans(&mut it, "sym(2)^70000/sym(2)^69999"), "2");
    assert_eq!(ans(&mut it, "sym(2)^(-100000)"), "1/2^100000");
    assert_eq!(ans(&mut it, "factorial(sym(30))"), "265252859812191058636308480000000");
    assert_eq!(ans(&mut it, "nchoosek(sym(60), 30)"), "118264581564861424");
    assert_eq!(ans(&mut it, "sym(1e20) + 1"), "100000000000000000001");
    assert_eq!(ans(&mut it, "factorial(sym('n'))"), "factorial(n)");
}

#[test]
fn sy7_vpa_of_sin_and_cos_of_large_arguments() {
    let mut it = syms();
    assert_eq!(ans(&mut it, "vpa(sin(sym(10)^20), 30)"), "-0.645251285265780844205811711313");
    assert!(ans(&mut it, "vpa(cos(sym(10)^100), 20)").starts_with("-0.928081905074655343"));
}

#[test]
fn sy8_principal_branch_everywhere() {
    let mut it = syms();
    assert_eq!(ans(&mut it, "sym(-8)^(sym(1)/3)"), "2*(-1)^(1/3)");
    assert_eq!(ans(&mut it, "double(sym(-8)^(sym(1)/3))"), "1.0000 + 1.7321i");
    assert_eq!(ans(&mut it, "(x^3)^(sym(1)/3)"), "(x^3)^(1/3)");
    assert_eq!(ans(&mut it, "f = matlabFunction(x^(sym(1)/3)); f(-8)"), "1 + 1.7321i");
    assert_eq!(ans(&mut it, "sqrt(sym(-4))"), "2i");
}

#[test]
fn sy9_smaller_wrong_results() {
    let mut it = syms();
    shown(&mut it, "syms y(t) n z");
    assert_eq!(ans(&mut it, "dsolve(diff(y,t) == sqrt(y), y(0) == 1)"), "(t + 2)^2/4");
    assert_eq!(ans(&mut it, "ztrans(heaviside(n-3))"), "(z + 1)/(2*z^3*(z - 1))");
    assert_eq!(ans(&mut it, "heaviside(sym(0))"), "1/2");
    assert!(error(&mut it, "taylor(abs(x), x)").contains("not differentiable at x = 0"));
    assert_eq!(ans(&mut it, "taylor(abs(x), x, 1)"), "x");
}
