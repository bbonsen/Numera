//! Equation solving: polynomials (exact up to degree 4 when possible, numeric beyond),
//! equations solvable by isolating the unknown, and linear systems.

use crate::algebra::{cancel, coeffs, expand, numden, simplify, subs};
use crate::eval::eval_const;
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};

fn lhs_minus_rhs(eq: &Expr) -> Expr {
    match eq.node() {
        Node::Eq(a, b) => a - b,
        _ => eq.clone(),
    }
}

/// Solve `eq` (an equation, or an expression meant to equal zero) for `x`. Returns the
/// distinct solutions.
pub fn solve(eq: &Expr, x: &Expr) -> Result<Vec<Expr>, String> {
    let e = lhs_minus_rhs(eq);
    if e.free_of(x) {
        return if crate::algebra::is_zero(&e) {
            Err(format!("the equation holds for every value of {x}"))
        } else {
            Ok(vec![])
        };
    }
    let (n, d) = numden(&cancel(&e));
    let sols = match coeffs(&n, x) {
        Some(c) => solve_poly_coeffs(&c, x)?,
        None => isolate(&n, &Expr::zero(), x)?,
    };
    let mut out: Vec<Expr> = Vec::new();
    for s in sols {
        let s = simplify(&s);
        // drop solutions that make a denominator vanish
        if !d.free_of(x) {
            let dv = cancel(&subs(&d, x, &s));
            if dv.is_zero() {
                continue;
            }
        }
        if !out.contains(&s) && crate::assume::admits(x, &s) {
            out.push(s);
        }
    }
    Ok(out)
}

fn solve_poly_coeffs(c: &[Expr], x: &Expr) -> Result<Vec<Expr>, String> {
    let deg = c.len() - 1;
    if c.iter().all(|k| k.as_num().is_some_and(|n| n.is_exact())) {
        let p = UPoly::new(c.iter().map(|k| k.as_num().unwrap()).collect());
        return Ok(solve_upoly(&p));
    }
    if c.iter().all(|k| k.as_num().is_some()) {
        let p = UPoly::new(c.iter().map(|k| k.as_num().unwrap()).collect());
        return Ok(p.roots().into_iter().map(complex_expr).collect());
    }
    match deg {
        1 => Ok(vec![cancel(&(c[0].neg() / c[1].clone()))]),
        2 => Ok(quadratic(&c[2], &c[1], &c[0])),
        _ => {
            // maybe x^k·(lower degree) or a polynomial in x^k
            if c[0].is_zero() {
                let mut r = vec![Expr::zero()];
                r.extend(solve_poly_coeffs(&c[1..], x)?);
                return Ok(r);
            }
            Err(format!("cannot solve a degree-{deg} polynomial with symbolic coefficients for {x}"))
        }
    }
}

fn complex_expr(z: crate::eval::Complex) -> Expr {
    if z.im == 0.0 {
        Expr::float(z.re)
    } else {
        Expr::float(z.re) + Expr::float(z.im) * Expr::i()
    }
}

/// Roots of `a x² + b x + c`.
fn quadratic(a: &Expr, b: &Expr, c: &Expr) -> Vec<Expr> {
    let disc = cancel(&(b.powi(2) - Expr::int(4) * a.clone() * c.clone()));
    let s = disc.sqrt();
    let two_a = Expr::int(2) * a.clone();
    if disc.is_zero() {
        return vec![b.neg() / two_a];
    }
    vec![(b.neg() + s.clone()) / two_a.clone(), (b.neg() - s) / two_a]
}

/// Exact roots of a polynomial with rational coefficients where radicals allow, numeric
/// roots otherwise.
pub fn solve_upoly(p: &UPoly) -> Vec<Expr> {
    let (_, fs) = factor_upoly(p);
    let mut out = Vec::new();
    for (f, _) in fs {
        for r in irreducible_roots(&f) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

fn n(v: Num) -> Expr {
    Expr::num(v)
}

fn irreducible_roots(f: &UPoly) -> Vec<Expr> {
    let c = &f.0;
    match f.deg() {
        0 => vec![],
        1 => vec![n(c[0].neg().div(c[1]))],
        2 => quadratic(&n(c[2]), &n(c[1]), &n(c[0])),
        3 => cubic(f),
        4 => quartic(f).unwrap_or_else(|| f.roots().into_iter().map(complex_expr).collect()),
        _ => f.roots().into_iter().map(complex_expr).collect(),
    }
}

/// Real cube root of a constant expression.
fn cbrt(a: &Expr) -> Expr {
    let neg = eval_const(a).map(|z| z.re < 0.0).unwrap_or(false);
    if neg {
        Expr::pow(a.neg(), Expr::rat(1, 3)).neg()
    } else {
        Expr::pow(a.clone(), Expr::rat(1, 3))
    }
}

/// Cardano's formula (one real root) or the trigonometric form (three real roots).
fn cubic(f: &UPoly) -> Vec<Expr> {
    let m = f.monic();
    let (b, c, d) = (m.0[2], m.0[1], m.0[0]);
    let three = Num::int(3);
    let shift = b.div(three).neg();
    let p = c.sub(b.mul(b).div(three));
    let q = Num::int(2).mul(b.powi(3)).div(Num::int(27)).sub(b.mul(c).div(three)).add(d);
    let disc = q.div(Num::int(2)).powi(2).add(p.div(three).powi(3));
    if disc.is_negative() {
        // t_k = 2 sqrt(-p/3) cos(acos(3q/(2p) sqrt(-3/p))/3 - 2πk/3)
        let mag = Expr::int(2) * n(p.div(three).neg()).sqrt();
        let arg = n(Num::int(3).mul(q).div(Num::int(2).mul(p))) * n(Num::int(-3).div(p)).sqrt();
        let theta = Expr::fun(Func::Acos, arg) / Expr::int(3);
        return (0..3)
            .map(|k| mag.clone() * Expr::fun(Func::Cos, theta.clone() - Expr::rat(2 * k, 3) * Expr::pi()) + n(shift))
            .collect();
    }
    let (u, v) = if p.is_zero() {
        (cbrt(&n(q.neg())), Expr::zero())
    } else {
        let u = cbrt(&(n(q.div(Num::int(2)).neg()) + n(disc).sqrt()));
        let v = n(p.div(three).neg()) / u.clone();
        (u, v)
    };
    let sum = u.clone() + v.clone();
    let diff = u - v;
    let im = Expr::rat(1, 2) * Expr::int(3).sqrt() * Expr::i() * diff;
    let re = sum.neg() / Expr::int(2) + n(shift);
    vec![sum + n(shift), re.clone() + im.clone(), re - im]
}

/// Biquadratic quartics, and Ferrari's method when the resolvent cubic has a rational root.
fn quartic(f: &UPoly) -> Option<Vec<Expr>> {
    let m = f.monic();
    let (b, c, d, e) = (m.0[3], m.0[2], m.0[1], m.0[0]);
    let shift = b.div(Num::int(4)).neg();
    let b2 = b.mul(b);
    let p = c.sub(Num::rat(3, 8).mul(b2));
    let q = b2.mul(b).div(Num::int(8)).sub(b.mul(c).div(Num::int(2))).add(d);
    let r = Num::rat(-3, 256).mul(b2.mul(b2)).add(b2.mul(c).div(Num::int(16))).sub(b.mul(d).div(Num::int(4))).add(e);
    let mut ys = Vec::new();
    if q.is_zero() {
        // y⁴ + p y² + r = 0
        for z in quadratic(&Expr::one(), &n(p), &n(r)) {
            let s = z.sqrt();
            ys.push(s.clone());
            ys.push(s.neg());
        }
    } else {
        // resolvent 8m³ + 8p m² + (2p² − 8r) m − q² = 0
        let res = UPoly::new(vec![q.mul(q).neg(), Num::int(2).mul(p.mul(p)).sub(Num::int(8).mul(r)), Num::int(8).mul(p), Num::int(8)]);
        let (_, fs) = factor_upoly(&res);
        let mroot = fs.iter().filter(|(g, _)| g.deg() == 1).map(|(g, _)| g.0[0].neg().div(g.0[1])).find(|v| !v.is_zero())?;
        let s = n(Num::int(2).mul(mroot)).sqrt();
        let base = n(p.div(Num::int(2)).add(mroot));
        let k = n(q) / (Expr::int(2) * s.clone());
        ys.extend(quadratic(&Expr::one(), &s.neg(), &(base.clone() + k.clone())));
        ys.extend(quadratic(&Expr::one(), &s, &(base - k)));
    }
    Some(ys.into_iter().map(|y| expand(&(y + n(shift)))).collect())
}

/// Solve `lhs = rhs` by undoing the outermost operation around the single occurrence of `x`.
fn isolate(lhs: &Expr, rhs: &Expr, x: &Expr) -> Result<Vec<Expr>, String> {
    if lhs == x {
        return Ok(vec![rhs.clone()]);
    }
    let fail = || Err(format!("could not solve for {x} exactly; for a numeric root use fzero, or roots for polynomials"));
    match lhs.node() {
        Node::Add(v) => {
            let (dep, ind): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| !t.free_of(x));
            if dep.len() != 1 {
                return fail();
            }
            isolate(&dep[0], &(rhs - &Expr::add(ind)), x)
        }
        Node::Mul(v) => {
            let (dep, ind): (Vec<Expr>, Vec<Expr>) = v.iter().cloned().partition(|t| !t.free_of(x));
            if dep.len() != 1 {
                // a product is zero when one of its factors is
                if rhs.is_zero() {
                    let mut out = Vec::new();
                    for f in dep {
                        out.extend(isolate(&f, rhs, x)?);
                    }
                    return Ok(out);
                }
                return fail();
            }
            isolate(&dep[0], &(rhs / &Expr::mul(ind)), x)
        }
        Node::Pow(b, k) if k.free_of(x) => {
            if rhs.is_zero() && !k.is_negative_term() {
                return isolate(b, rhs, x);
            }
            let root = Expr::pow(rhs.clone(), k.recip());
            let even = k.as_num().is_some_and(|q| q.is_integer() && q.numer() % 2 == 0);
            let mut out = isolate(b, &root, x)?;
            if even {
                out.extend(isolate(b, &root.neg(), x)?);
            }
            Ok(out)
        }
        Node::Pow(b, u) if b.free_of(x) => {
            let r = if matches!(b.node(), Node::Const(Const::E)) { rhs.log() } else { rhs.log() / b.log() };
            isolate(u, &r, x)
        }
        Node::Fun(f, u) => {
            let rs: Vec<Expr> = match f {
                Func::Log => vec![rhs.exp()],
                Func::Sin => {
                    let a = Expr::fun(Func::Asin, rhs.clone());
                    vec![a.clone(), Expr::pi() - a]
                }
                Func::Cos => {
                    let a = Expr::fun(Func::Acos, rhs.clone());
                    vec![a.clone(), a.neg()]
                }
                Func::Tan => vec![Expr::fun(Func::Atan, rhs.clone())],
                Func::Asin => vec![Expr::fun(Func::Sin, rhs.clone())],
                Func::Acos => vec![Expr::fun(Func::Cos, rhs.clone())],
                Func::Atan => vec![Expr::fun(Func::Tan, rhs.clone())],
                Func::Sinh => vec![(rhs.clone() + (rhs.powi(2) + Expr::one()).sqrt()).log()],
                Func::Abs => vec![rhs.clone(), rhs.neg()],
                _ => return fail(),
            };
            let mut out = Vec::new();
            for r in rs {
                out.extend(isolate(u, &r, x)?);
            }
            Ok(out)
        }
        _ => fail(),
    }
}

/// Solve a linear system `eqs` for `vars` exactly.
pub fn solve_linear_system(eqs: &[Expr], vars: &[Expr]) -> Result<Vec<Expr>, String> {
    let es: Vec<Expr> = eqs.iter().map(lhs_minus_rhs).collect();
    let zero_subs: Vec<(Expr, Expr)> = vars.iter().map(|v| (v.clone(), Expr::zero())).collect();
    let mut rows: Vec<Vec<Expr>> = Vec::new();
    for e in &es {
        let e = crate::algebra::expand_poly(e);
        let mut row = Vec::new();
        for v in vars {
            let c = cancel(&crate::calculus::diff(&e, v));
            if vars.iter().any(|w| !c.free_of(w)) {
                return Err(format!("the equations are not linear in {}", vars.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
            }
            row.push(c);
        }
        row.push(cancel(&crate::algebra::subs_many(&e, &zero_subs).neg()));
        rows.push(row);
    }
    crate::matrix::gauss_jordan(&mut rows, vars.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }

    fn sols(e: Expr) -> Vec<String> {
        let mut v: Vec<String> = solve(&e, &x()).unwrap().iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    }

    fn check_roots(p: Expr) {
        for s in solve(&p, &x()).unwrap() {
            let v = eval_const(&subs(&p, &x(), &s)).unwrap();
            assert!(v.abs() < 1e-9, "{p} at {s} = {v:?}");
        }
    }

    #[test]
    fn polynomials() {
        assert_eq!(sols(Expr::int(2) * x() - Expr::int(3)), vec!["3/2"]);
        assert_eq!(sols(x().powi(2) - Expr::int(4)), vec!["-2", "2"]);
        assert_eq!(sols(x().powi(2) - Expr::int(2)), vec!["-sqrt(2)", "sqrt(2)"]);
        assert_eq!(sols(x().powi(2) + Expr::one()), vec!["-1i", "1i"]);
        assert_eq!(sols(x().powi(3) - Expr::int(6) * x().powi(2) + Expr::int(11) * x() - Expr::int(6)), vec!["1", "2", "3"]);
        assert_eq!(sols((x() - Expr::one()).powi(2)), vec!["1"]);
        check_roots(x().powi(3) - Expr::int(2)); // one real root, Cardano
        check_roots(x().powi(3) - Expr::int(3) * x() + Expr::one()); // three real roots
        check_roots(x().powi(4) - Expr::int(10) * x().powi(2) + Expr::one()); // biquadratic
        check_roots(x().powi(4) + Expr::int(4) * x() - Expr::int(1)); // Ferrari or numeric
        check_roots(x().powi(5) - x() + Expr::one()); // numeric
        assert_eq!(solve(&(x().powi(5) - x() + Expr::one()), &x()).unwrap().len(), 5);
    }

    #[test]
    fn symbolic_coefficients() {
        let (a, b, c) = (Expr::sym("a"), Expr::sym("b"), Expr::sym("c"));
        let s = solve(&(&a * &x() + &b), &x()).unwrap();
        assert_eq!(s[0].to_string(), "-b/a");
        let s = solve(&(&a * x().powi(2) + &b * x() + c.clone()), &x()).unwrap();
        assert_eq!(s.len(), 2);
        assert!(crate::algebra::is_zero(&subs(&(&a * x().powi(2) + &b * x() + c), &x(), &s[0])));
    }

    #[test]
    fn non_polynomial() {
        assert_eq!(sols(x().exp() - Expr::int(2)), vec!["log(2)"]);
        assert_eq!(sols(Expr::fun(Func::Sin, x()) - Expr::rat(1, 2)), vec!["5*pi/6", "pi/6"]);
        assert_eq!(sols(Expr::one() / x() - Expr::int(2)), vec!["1/2"]);
        assert_eq!(sols(Expr::equation(x().log(), Expr::int(1))), vec!["exp(1)"]);
    }

    #[test]
    fn linear_systems() {
        let y = Expr::sym("y");
        let e1 = Expr::equation(x() + y.clone(), Expr::int(3));
        let e2 = Expr::equation(x() - y.clone(), Expr::int(1));
        let s = solve_linear_system(&[e1, e2], &[x(), y.clone()]).unwrap();
        assert_eq!(s, vec![Expr::int(2), Expr::one()]);
        let a = Expr::sym("a");
        let s = solve_linear_system(&[&a * &x() + y.clone() - Expr::one(), x() - y.clone()], &[x(), y]).unwrap();
        assert_eq!(s[0].to_string(), "1/(a + 1)");
    }
}
