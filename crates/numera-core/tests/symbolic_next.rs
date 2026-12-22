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
