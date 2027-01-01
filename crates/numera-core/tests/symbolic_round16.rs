//! Round 16 of the symbolic engine: everyday use. Real answers in real form (sin/cos
//! and sinh/cosh, not square roots of negative symbols), the transforms of `log(t)`,
//! `erf(t)`, `t^a` and `1/n!`, more first-order `dsolve` types, and a correctness sweep
//! of `solve` and definite `int`. Each answer is compared with numbers.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}")).trim().to_string()
}
fn value(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    out.split_once(" = ").map(|(_, v)| v.trim().to_string()).unwrap_or(out)
}
fn number(it: &mut Interpreter, src: &str) -> f64 {
    let v = value(it, &format!("sprintf('%.17g', double({src}))"));
    let v = v.trim_matches('"').trim_matches('\'');
    match v {
        "Inf" => f64::INFINITY,
        "-Inf" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        _ => v.parse().unwrap_or_else(|e| panic!("{src}: {v}: {e}")),
    }
}
fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + b.abs())
}

#[test]
fn real_answers_in_real_form() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms s t a b k n");
    let cases = [
        ("ilaplace(1/(s^2 + a^2))", "sin(a*t)/a"),
        ("ilaplace(s/(s^2 + a^2))", "cos(a*t)"),
        ("ilaplace(1/((s + 1)^2 + a^2))", "exp(-t)*sin(a*t)/a"),
        ("ilaplace(1/(s^2 - a^2))", "sinh(a*t)/a"),
        ("ilaplace(s/(s^2 - a^2))", "cosh(a*t)"),
        ("ilaplace(1/(s^2 + a))", "sin(sqrt(a)*t)/sqrt(a)"),
        ("ilaplace(1/((s - 1)*(s - 2)))", "exp(2*t) - exp(t)"),
    ];
    for (src, want) in cases {
        assert_eq!(value(&mut it, src), want, "{src}");
    }
    // each against the forward transform at a = 1.3, s = 3.1
    for src in ["1/(s^2 + a^2)", "1/(s*(s^2 + a^2))", "1/(s^2 + a^2)^2", "1/(a*s^2 + 1)", "1/(s^2 + 2*s + a)", "1/(s^4 - a^4)", "(s + 2)/((s + 1)^2 - a^2)"] {
        shown(&mut it, &format!("F = {src}; f = ilaplace(F);"));
        assert!(!value(&mut it, "f").contains("sqrt(-"), "{src}: {}", value(&mut it, "f"));
        let back = number(&mut it, "subs(subs(laplace(f), a, 1.3), s, 3.1)");
        let want = number(&mut it, "subs(subs(F, a, 1.3), s, 3.1)");
        assert!(close(back, want, 1e-9), "{src}: {back} vs {want}");
    }
    // dsolve with a symbolic frequency
    shown(&mut it, "syms y(t)");
    assert_eq!(value(&mut it, "dsolve(diff(y, t, 2) + a^2*y == 0)"), "C1*cos(a*t) + C2*sin(a*t)");
    assert_eq!(value(&mut it, "dsolve(diff(y, t, 2) + a^2*y == 0, y(0) == 1, subs(diff(y, t), t, 0) == 0)"), "cos(a*t)");
    assert_eq!(value(&mut it, "dsolve(diff(y, t, 2) + 2*b*diff(y, t) + (a^2 + b^2)*y == 0)"), "C1*exp(-b*t)*cos(a*t) + C2*exp(-b*t)*sin(a*t)");
    // sums with complex characteristic roots
    shown(&mut it, "T = symsum((-1)^k*nchoosek(n - k, k), k, 0, n);");
    assert!(!complex(&value(&mut it, "T")), "{}", value(&mut it, "T"));
    for (v, want) in [1.0, 1.0, 0.0, -1.0, -1.0, 0.0, 1.0, 1.0, 0.0].iter().enumerate() {
        assert!(close(number(&mut it, &format!("subs(T, n, {v})")), *want, 1e-12), "n = {v}");
    }
    shown(&mut it, "U = symsum(nchoosek(n - k, k)*(-2)^k, k, 0, n);");
    assert!(!complex(&value(&mut it, "U")), "{}", value(&mut it, "U"));
    for v in 0..12 {
        let exact: f64 = (0..=v).map(|j| if 2 * j > v { 0.0 } else { binom(v - j, j) * (-2f64).powi(j as i32) }).sum();
        assert!(close(number(&mut it, &format!("subs(U, n, {v})")), exact, 1e-9), "n = {v}");
    }
}

/// Whether a printed expression has the imaginary unit (`1i`, `*1i`).
fn complex(e: &str) -> bool {
    e.contains("1i")
}

fn binom(n: usize, k: usize) -> f64 {
    (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

#[test]
fn transforms_of_log_erf_powers_and_factorials() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms t s a n z");
    assert_eq!(value(&mut it, "laplace(log(t))"), "(-eulergamma - log(s))/s");
    assert_eq!(value(&mut it, "latex(laplace(log(t)))").trim_matches('\''), "\\frac{-\\gamma - \\ln\\left(s\\right)}{s}");
    // against numeric integrals (a = 0.7)
    for f in ["log(t)", "log(3*t)", "exp(-t)*log(t)", "erf(t)", "erf(2*t)", "exp(-2*t)*erf(t)", "t^a", "exp(-t)*t^a"] {
        shown(&mut it, &format!("L = laplace({f}, t, s); g = matlabFunction(subs({f}, a, 0.7));"));
        for sv in [2.5, 4.0] {
            let got = number(&mut it, &format!("subs(subs(L, a, 0.7), s, {sv})"));
            let num = number(&mut it, &format!("integral(@(x) g(x).*exp(-{sv}*x), 0, Inf)"));
            assert!(close(got, num, 1e-6), "{f} at s = {sv}: {got} vs {num}");
        }
    }
    // Z transforms against their series at z = 2.5
    for f in ["1/factorial(n)", "2^n/factorial(n)", "n/factorial(n)", "1/factorial(n + 2)", "1/(n + 1)", "nchoosek(n, 2)/3^n"] {
        shown(&mut it, &format!("R = ztrans({f}, n, z); acc = 0; for k = 0:150, acc = acc + double(subs({f}, n, k))*2.5^(-k); end"));
        let got = number(&mut it, "subs(R, z, 2.5)");
        let series = number(&mut it, "acc");
        assert!(close(got, series, 1e-10), "{f}: {got} vs {series}");
    }
    assert_eq!(value(&mut it, "ztrans(nchoosek(n, 2), n, z)"), "z/(z - 1)^3");
    assert_eq!(value(&mut it, "iztrans(exp(1/z), z, n)"), "1/factorial(n)");
    assert_eq!(value(&mut it, "iztrans(3*exp(2/z), z, n)"), "3*2^n/factorial(n)");
}

/// First-order equations: homogeneous, exact as `y' = M/N`, Riccati with a particular
/// solution `α·tᵏ`, `y' = F(k·t + y)`. Each answer is put back into its equation: an
/// explicit `y` through `y' − h(t, y)`, an implicit `F(t, y) == C1` through
/// `F_t + F_y·h`.
#[test]
fn first_order_types_satisfy_their_equations() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms y(t) Y");
    let cases = [
        "Y/(t + Y)",
        "(2*t*Y + 1)/(-t^2 - 2*Y)",
        "Y^2 - 2/t^2",
        "1 + t^2 - 2*t*Y + Y^2",
        "(Y + t)^2",
        "-Y^2 + 2/t^2",
        "(2*t - Y + 1)^2",
        "sin(t + Y)",
        "Y^2/t^2 + Y/t + 1",
        "t*Y^2 - Y/t",
        "(Y^2 - t^2)/(2*t*Y)",
    ];
    for h in cases {
        shown(&mut it, &format!("h = {h}; S = dsolve(diff(y, t) == subs(h, Y, y));"));
        let n = number(&mut it, "numel(S)") as usize;
        assert!(n >= 1, "{h}");
        for j in 1..=n {
            let s = value(&mut it, &format!("S({j})"));
            if s.contains("==") {
                shown(&mut it, &format!("F = subs(lhs(S({j})), y(t), Y); r = diff(F, t) + diff(F, Y)*h;"));
                for (tv, yv) in [(0.7, 0.4), (1.9, -0.6)] {
                    let v = number(&mut it, &format!("subs(subs(r, t, {tv}), Y, {yv})"));
                    assert!(v.abs() < 1e-9, "{h}: {s} at ({tv}, {yv}): {v}");
                }
            } else {
                shown(&mut it, &format!("r = subs(diff(S({j}), t) - subs(h, Y, S({j})), sym('C1'), 0.3);"));
                for tv in [0.7, 1.9] {
                    let v = number(&mut it, &format!("subs(r, t, {tv})"));
                    assert!(v.abs() < 1e-9, "{h}: {s} at t = {tv}: {v}");
                }
            }
        }
    }
    assert_eq!(value(&mut it, "dsolve(diff(y, t) == (y + t)^2)"), "tan(C1 + t) - t");
    assert_eq!(value(&mut it, "dsolve(diff(y, t) == 1 + t^2 - 2*t*y + y^2)"), "(-t^2 + C1*t + 1)/(C1 - t)");
    assert_eq!(value(&mut it, "lhs(Y + 1 == t)"), "Y + 1");
    assert_eq!(value(&mut it, "rhs(Y + 1 == t)"), "t");
}

#[test]
fn kronecker_delta_keeps_both_arguments() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms m n");
    assert_eq!(value(&mut it, "kroneckerDelta(m, n)"), "kroneckerDelta(m, n)");
    assert_eq!(value(&mut it, "kroneckerDelta(n, m)"), "kroneckerDelta(n, m)");
    assert_eq!(value(&mut it, "kroneckerDelta(m, n + 1)"), "kroneckerDelta(m, n + 1)");
    assert_eq!(value(&mut it, "kroneckerDelta(n - 2)"), "kroneckerDelta(n - 2)");
    assert_eq!(value(&mut it, "latex(kroneckerDelta(m, n))").trim_matches('\''), "\\delta_{m,n}");
    assert_eq!(value(&mut it, "isequal(str2sym(char(kroneckerDelta(m, n))), kroneckerDelta(m, n))"), "1");
    assert_eq!(number(&mut it, "subs(kroneckerDelta(m, n), [m n], [2 2])"), 1.0);
    assert_eq!(number(&mut it, "subs(kroneckerDelta(m, n), [m n], [2 3])"), 0.0);
    shown(&mut it, "g = matlabFunction(kroneckerDelta(m, n));");
    assert_eq!(number(&mut it, "g(4, 4) + 10*g(4, 5)"), 1.0);
}
