//! Symbolic math, phase 4 follow-up: exact numbers of any size, parametric solutions
//! (`ReturnConditions`) and inverse Laplace transforms of non-rational functions.

use numera_core::Interpreter;

fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
/// The value printed as `ans = …`.
fn ans(it: &mut Interpreter, src: &str) -> String {
    let out = shown(it, src);
    out.strip_prefix("ans = ").unwrap_or_else(|| panic!("{src} printed {out}")).trim_end().to_string()
}

#[test]
fn exact_numbers_of_any_size() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x y z");
    assert_eq!(ans(&mut it, "sym(2)^100"), "1267650600228229401496703205376");
    assert_eq!(ans(&mut it, "sym('123456789012345678901234567890') + 1"), "123456789012345678901234567891");
    assert_eq!(ans(&mut it, "str2sym('98765432109876543210*x') / 10"), "9876543210987654321*x");
    assert_eq!(ans(&mut it, "sym(3)^100 / sym(3)^98"), "9");
    // coefficients of 30 digits factor exactly (these used to turn into floats)
    assert_eq!(
        ans(&mut it, "factor(expand((123456789*x^2*y + 98765432*y^3 + 1)*(987654321*x*y^2 - 123456789*x^3 + 7)))"),
        "-(123456789*x^3 - 987654321*x*y^2 - 7)*(123456789*x^2*y + 98765432*y^3 + 1)"
    );
    // a Gröbner basis with 120-digit coefficients, and all 27 solutions of the system
    assert_eq!(ans(&mut it, "g = gbasis([x^3 - 2*y^2*z + 3, y^3 + 5*x*z^2 - 7, z^3 - 11*x*y + 13], [x y z], 'MonomialOrder', 'lexicographic'); numel(g)"), "3");
    shown(&mut it, "S = solve([x^3 - 2*y^2*z == -3, y^3 + 5*x*z^2 == 7, z^3 - 11*x*y == -13], [x y z]);");
    assert_eq!(ans(&mut it, "numel(S.x)"), "27");
    assert_eq!(ans(&mut it, "r = double([S.x S.y S.z]); max(abs(r(:,3).^3 - 11*r(:,1).*r(:,2) + 13)) < 1e-8"), "1");
}

#[test]
fn parametric_solutions_with_conditions() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x y z a");
    // periodic equations: every solution, with an integer parameter
    shown(&mut it, "S = solve(sin(x) == 0, x, 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "S.x"), "pi*k");
    assert_eq!(ans(&mut it, "S.parameters"), "k");
    assert_eq!(ans(&mut it, "S.conditions"), "in(k, 'integer')");
    shown(&mut it, "[s, p, c] = solve(cos(x) == 1/2, x, 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "s(1)"), "2*pi*k + pi/3");
    assert_eq!(ans(&mut it, "s(2)"), "2*pi*k - pi/3");
    assert_eq!(ans(&mut it, "c(2)"), "in(k, 'integer')");
    shown(&mut it, "S = solve(exp(x) == 2, x, 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "S.x"), "2*pi*k*1i + log(2)");
    // a polynomial has no parameters
    shown(&mut it, "S = solve(x^2 == 4, x, 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "numel(S.x)"), "2");
    assert_eq!(ans(&mut it, "isempty(S.parameters)"), "1");
    assert_eq!(ans(&mut it, "S.conditions(1)"), "symtrue");
    // a curve: the last unknown becomes the parameter z
    shown(&mut it, "S = solve(x^2 + y^2 == 1, [x y], 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "S.x(1)"), "sqrt(1 - z^2)");
    assert_eq!(ans(&mut it, "S.y(2)"), "z");
    // a line in space; z is an unknown here, so the parameter is z1
    shown(&mut it, "S = solve([x + y + z == 1, x - y == 2], [x y z], 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "S.x"), "3/2 - z1/2");
    assert_eq!(ans(&mut it, "S.parameters"), "z1");
    // a parameter in a denominator gives a condition
    shown(&mut it, "S = solve(x*y == a, [x y], 'ReturnConditions', true);");
    assert_eq!(ans(&mut it, "S.x"), "a/z");
    assert_eq!(ans(&mut it, "S.conditions"), "z ~= 0");
    // the error for infinitely many solutions points at the option
    let e = it.eval("solve([x + y + z == 1, x - y == 2], [x y z])").unwrap_err();
    assert!(e.to_string().contains("infinitely many") && format!("{e:?}").contains("ReturnConditions"), "{e:?}");
    assert_eq!(ans(&mut it, "solve(sin(x) == 1/2, x, 'PrincipalValue', true)"), "pi/6");
    assert!(it.eval("solve(x == 1, x, 'Bogus', true)").unwrap_err().to_string().contains("unknown option"));
}

#[test]
fn inverse_laplace_of_non_rational_functions() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms s t tau");
    let cases = [
        // F' rational: L{t f(t)} = -F'(s)
        ("ilaplace(atan(1/s))", "sin(t)/t"),
        ("ilaplace(atan(2/(s + 1)))", "exp(-t)*sin(2*t)/t"),
        ("ilaplace(log((s + 1)/(s + 2)))", "(exp(-2*t) - exp(-t))/t"),
        // shifted fractional powers
        ("ilaplace(1/sqrt(s + 1))", "exp(-t)/(sqrt(pi)*sqrt(t))"),
        ("ilaplace(1/(s + 2)^(3/2))", "2*sqrt(t)*exp(-2*t)/sqrt(pi)"),
        ("ilaplace(exp(-3*s)/sqrt(s + 1))", "exp(3 - t)*heaviside(t - 3)/(sqrt(pi)*sqrt(t - 3))"),
        // F(s)/s is an integral
        ("ilaplace(1/(s*sqrt(s + 1)))", "erf(sqrt(t))"),
        // e^(-a sqrt(s))
        ("ilaplace(exp(-sqrt(s)))", "exp(-1/(4*t))/(2*sqrt(pi)*t^(3/2))"),
        ("ilaplace(exp(-2*sqrt(s))/s)", "1 - erf(1/sqrt(t))"),
        ("ilaplace(exp(-sqrt(s))/sqrt(s))", "exp(-1/(4*t))/sqrt(pi*t)"),
        // the integrals these need: x = u^2
        ("int(exp(-tau)/sqrt(tau), tau)", "sqrt(pi)*erf(sqrt(tau))"),
    ];
    for (src, want) in cases {
        assert_eq!(ans(&mut it, src), want, "{src}");
    }
    // a check of one result against its forward transform
    assert_eq!(ans(&mut it, "simplify(laplace(sin(t)/t) - (pi/2 - atan(s)))"), "0");
    assert!(it.eval("ilaplace(log(s)/s)").unwrap_err().to_string().contains("no inverse Laplace transform"));
}
