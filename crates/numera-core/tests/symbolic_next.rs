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

#[test]
fn bessel_and_sine_integral_functions() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x t s");
    // symbolic functions with derivatives and automatic rules
    assert_eq!(ans(&mut it, "diff(besselj(0, x), x)"), "-besselj(1, x)");
    assert_eq!(ans(&mut it, "diff(besseli(1, x), x)"), "besseli(0, x)/2 + besseli(2, x)/2");
    assert_eq!(ans(&mut it, "besselj(-1, x)"), "-besselj(1, x)");
    assert_eq!(ans(&mut it, "subs(besselj(0, x), x, 0)"), "1");
    assert_eq!(ans(&mut it, "besselj(1/2, x)"), "sqrt(2)*sin(x)/(sqrt(pi)*sqrt(x))");
    assert_eq!(ans(&mut it, "latex(besselk(0, t))"), "K_{0}\\left(t\\right)");
    assert_eq!(ans(&mut it, "diff(sinint(x), x)"), "sin(x)/x");
    assert_eq!(ans(&mut it, "int(cos(3*x)/x, x)"), "cosint(3*x)");
    assert_eq!(ans(&mut it, "int(sin(x)/x, 0, Inf)"), "pi/2");
    assert_eq!(ans(&mut it, "taylor(sinint(x), x)"), "x^5/600 - x^3/18 + x");
    // numeric values agree with the numeric builtins
    assert_eq!(ans(&mut it, "double(subs(besselj(0, x), x, 2.5)) - besselj(0, 2.5)"), "0");
    assert_eq!(ans(&mut it, "round(sinint(1)*1e10)"), "9460830704");
    assert_eq!(ans(&mut it, "f = matlabFunction(besselj(1, x)); f(3) - besselj(1, 3)"), "0");
    // Laplace transforms both ways
    assert_eq!(ans(&mut it, "ilaplace(1/sqrt(s^2 + 1))"), "besselj(0, t)");
    assert_eq!(ans(&mut it, "ilaplace(atan(1/s)/s)"), "sinint(t)");
    assert_eq!(ans(&mut it, "ilaplace(1/sqrt(s^2 + 2*s + 5))"), "exp(-t)*besselj(0, 2*t)");
    assert_eq!(ans(&mut it, "ilaplace(1/sqrt(s^2 - 4))"), "besseli(0, 2*t)");
    assert_eq!(ans(&mut it, "laplace(besselj(0, t))"), "1/sqrt(s^2 + 1)");
    assert_eq!(ans(&mut it, "laplace(besselj(1, 2*t))"), "2/(sqrt(s^2 + 4)*(s + sqrt(s^2 + 4)))");
    assert_eq!(ans(&mut it, "laplace(sinint(t))"), "atan(1/s)/s");
    assert_eq!(ans(&mut it, "laplace(cosint(t))"), "-log(s^2 + 1)/(2*s)");
    assert_eq!(ans(&mut it, "ilaplace(laplace(cosint(t)))"), "cosint(t)");
    assert_eq!(ans(&mut it, "laplace(t*besselj(0, t))"), "s/(s^2 + 1)^(3/2)");
}

#[test]
fn factoring_with_coefficients_beyond_machine_words() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x y");
    assert_eq!(
        ans(&mut it, "factor(expand(str2sym('(123456789012345678901*x^3 + 98765432109876543210*x + 7)*(31415926535897932384*x^2 - 27182818284590452353)')))"),
        "(31415926535897932384*x^2 - 27182818284590452353)*(123456789012345678901*x^3 + 98765432109876543210*x + 7)"
    );
    assert_eq!(
        ans(&mut it, "factor(expand(str2sym('(100000000000000000039*x^4 + x + 1)*(x^5 - 99999999999999999989*x + 3)*(2*x^3 + 5)')))"),
        "(100000000000000000039*x^4 + x + 1)*(x^5 - 99999999999999999989*x + 3)*(2*x^3 + 5)"
    );
    // irreducible over the rationals, though it splits modulo every prime
    assert_eq!(ans(&mut it, "factor(x^4 - 10*x^2 + 1)"), "x^4 - 10*x^2 + 1");
    // 15-digit coefficients in two variables (Hensel lifting over a univariate image)
    assert_eq!(
        ans(&mut it, "factor(expand((123456789012345*x^2*y + 98765432109876*y^3 + 1)*(987654321098765*x*y^2 - 123456789012345*x^3 + 7)))"),
        "-(123456789012345*x^3 - 987654321098765*x*y^2 - 7)*(123456789012345*x^2*y + 98765432109876*y^3 + 1)"
    );
}

#[test]
fn conditions_from_the_domain_of_inverse_functions() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x a");
    let cond = |it: &mut Interpreter, eq: &str| shown(it, &format!("[s, p, c] = solve({eq}, x, 'ReturnConditions', true); c")).trim_start_matches("c = ").trim_end().to_string();
    assert_eq!(cond(&mut it, "sqrt(x) == a"), "0 <= real(a)");
    assert_eq!(cond(&mut it, "sqrt(x + 1) == a - 2"), "2 <= real(a)");
    assert_eq!(cond(&mut it, "log(x) == a"), "-pi < imag(a) & imag(a) <= pi");
    assert_eq!(cond(&mut it, "acos(x) == a"), "0 <= real(a) & real(a) <= pi");
    assert_eq!(cond(&mut it, "sqrt(x) == 4"), "symtrue");
    // a condition that fails: no solution, with or without ReturnConditions
    assert_eq!(ans(&mut it, "solve(sqrt(x) == -1, x)"), "[](0×0 sym)");
    shown(&mut it, "syms b real");
    assert_eq!(cond(&mut it, "sqrt(x) == b"), "0 <= b");
    assert_eq!(cond(&mut it, "log(x) == b"), "symtrue");
}

#[test]
fn conditions_from_fractional_powers() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms x a");
    let cond = |it: &mut Interpreter, eq: &str| shown(it, &format!("[s, p, c] = solve({eq}, x, 'ReturnConditions', true); c")).trim_start_matches("c = ").trim_end().to_string();
    let sol = |it: &mut Interpreter, eq: &str| shown(it, &format!("[s, p, c] = solve({eq}, x, 'ReturnConditions', true); s")).trim_start_matches("s = ").trim_end().to_string();
    assert_eq!(cond(&mut it, "x^(1/3) == a"), "-pi/3 < angle(a) & angle(a) <= pi/3");
    assert_eq!(sol(&mut it, "x^(1/3) == a"), "a^3");
    assert_eq!(cond(&mut it, "x^(2/3) == a"), "-2*pi/3 < angle(a) & angle(a) <= 2*pi/3");
    assert_eq!(cond(&mut it, "x^(1/3) == 2"), "symtrue");
    assert_eq!(cond(&mut it, "x^(3/2) == a"), "symtrue");
    // a cube root is never a negative number (the principal branch)
    assert_eq!(ans(&mut it, "solve(x^(1/3) == -2, x)"), "[](0×0 sym)");
    shown(&mut it, "syms b real");
    assert_eq!(cond(&mut it, "x^(1/4) == b"), "0 <= b");
    assert_eq!(cond(&mut it, "x^(-1/3) == b"), "0 < b");
}

#[test]
fn separable_partial_differential_equations() {
    let mut it = Interpreter::new();
    shown(&mut it, "syms u(x, t) k c L");
    assert_eq!(ans(&mut it, "pdsolve(diff(u, t) == k*diff(u, x, 2))"), "C3*exp(-k*lambda^2*t)*(C1*cos(lambda*x) + C2*sin(lambda*x))");
    assert_eq!(
        ans(&mut it, "pdsolve(diff(u, t, 2) == c^2*diff(u, x, 2))"),
        "(C1*cos(lambda*x) + C2*sin(lambda*x))*(C3*cos(c*lambda*t) + C4*sin(c*lambda*t))"
    );
    shown(&mut it, "[s, p, cn] = pdsolve(diff(u, t) == k*diff(u, x, 2), u(0, t) == 0, u(L, t) == 0);");
    assert_eq!(shown(&mut it, "s").trim_end(), "s = C1*exp(-pi^2*k*n^2*t/L^2)*sin(pi*n*x/L)");
    assert_eq!(shown(&mut it, "cn").trim_end(), "cn = in(n, 'integer') & 1 <= n");
    // each mode solves the equation
    assert_eq!(ans(&mut it, "simplify(diff(s, t) - k*diff(s, x, 2))"), "0");
    shown(&mut it, "syms v(x, y)");
    assert_eq!(ans(&mut it, "pdsolve(diff(v, x, 2) + diff(v, y, 2) == 0)"), "(C1*cos(lambda*x) + C2*sin(lambda*x))*(C3*exp(lambda*y) + C4*exp(-lambda*y))");
    assert!(it.eval("pdsolve(diff(diff(u, x), t) == diff(u, x, 2))").is_err());
}
