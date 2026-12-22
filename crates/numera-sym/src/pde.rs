//! Separable linear PDEs in two variables by separation of variables: `pdsolve`.
//!
//! An equation `Σ cᵢ ∂ᵢu/∂xⁱ + Σ dⱼ ∂ʲu/∂tʲ = 0` for `u(x, t)` with constant coefficients,
//! second order in `x` and without mixed derivatives (the heat, wave, Laplace, telegraph and
//! Helmholtz equations), separates as `u = X(x)·T(t)` with
//! `P(∂ₓ)X = μX` and `Q(∂ₜ)T = −μT`. The separation constant is written through `λ` so
//! that `X` oscillates: `X = e^(−p₁x/2p₂)·(C1·cos(λx) + C2·sin(λx))`.
//!
//! With homogeneous boundary conditions at two points of `x` (the value or the derivative
//! in `x` zero at each end), `λ` takes the eigenvalues `nπ/L` (or `(n − 1/2)π/L`) and the
//! answer is the `n`-th mode with the condition that `n` is an integer in range.

use crate::algebra::{expand, simplify, subs};
use crate::conditions::{all_of, integer_condition};
use crate::expr::{Cmp, Expr, Func, Node};
use crate::num::Num;
use crate::solve::fresh_name;
use std::collections::BTreeMap;

/// A solution: the value of `u`, the parameters it uses, and the conditions on them.
#[derive(Clone, Debug)]
pub struct PdeSolution {
    pub value: Expr,
    pub parameters: Vec<Expr>,
    pub conditions: Vec<Expr>,
}

fn lhs_minus_rhs(eq: &Expr) -> Expr {
    match eq.node() {
        Node::Eq(a, b) => a - b,
        _ => eq.clone(),
    }
}

/// The unknown: the first function of two symbols in `e`.
fn unknown(e: &Expr) -> Option<(String, Expr, Expr)> {
    let mut found = None;
    e.map(&mut |n: &Expr| {
        if found.is_none() {
            if let Node::Pfun(f, a, _) = n.node() {
                if a.len() == 2 && a[0].as_sym().is_some() && a[1].as_sym().is_some() {
                    found = Some((f.to_string(), a[0].clone(), a[1].clone()));
                }
            }
        }
        n.clone()
    });
    found
}

/// Solve a separable PDE; `bcs` are boundary conditions in the first variable.
pub fn pdsolve(eq: &Expr, bcs: &[Expr]) -> Result<PdeSolution, String> {
    let e = lhs_minus_rhs(eq);
    let (name, x, t) = unknown(&e).ok_or("no unknown function of two variables, such as u(x, t), in the equation")?;
    // the coefficients of ∂ⁱ⁺ʲu/∂xⁱ∂tʲ
    let mut c: BTreeMap<(u32, u32), Expr> = BTreeMap::new();
    for term in expand(&e).terms() {
        let mut coef = Vec::new();
        let mut order = None;
        for f in term.factors() {
            match f.node() {
                Node::Pfun(g, a, k) if **g == *name && a[0] == x && a[1] == t && order.is_none() => order = Some((k[0], k[1])),
                _ if f.free_of(&x) && f.free_of(&t) && !has_unknown(&f, &name) => coef.push(f),
                _ => return Err(format!("the term {term} is not a constant times a derivative of {name}: only linear equations with constant coefficients separate")),
            }
        }
        let Some(o) = order else {
            return Err(format!("the equation has a term without {name} ({term}): only homogeneous equations separate"));
        };
        if o.0 > 0 && o.1 > 0 {
            return Err(format!("the mixed derivative in {term} keeps the variables from separating"));
        }
        let entry = c.entry(o).or_insert_with(Expr::zero);
        *entry = &*entry + &Expr::mul(coef);
    }
    let get = |o: (u32, u32)| c.get(&o).cloned().map(|v| simplify(&v)).unwrap_or_else(Expr::zero);
    let px = c.keys().filter(|o| o.1 == 0).map(|o| o.0).max().unwrap_or(0);
    let qt = c.keys().filter(|o| o.0 == 0).map(|o| o.1).max().unwrap_or(0);
    if px != 2 || !(1..=2).contains(&qt) {
        return Err(format!(
            "pdsolve needs second order in {x} and first or second order in {t} (heat, wave and Laplace equations); this equation has orders {px} and {qt}"
        ));
    }
    let (p0, p1, p2) = (get((0, 0)), get((1, 0)), get((2, 0)));
    let (q1, q2) = (get((0, 1)), get((0, 2)));
    let used: Vec<String> = e.symbols().iter().map(|s| s.to_string()).chain([name.clone()]).collect();
    let lambda = Expr::sym(&fresh_name("lambda", &used));
    let (c1, c2, c3, c4) = (Expr::sym("C1"), Expr::sym("C2"), Expr::sym("C3"), Expr::sym("C4"));

    // eigenvalues from the boundary conditions
    let modes = if bcs.is_empty() { None } else { Some(eigen_modes(bcs, &name, &x, &t, &p1, &used)?) };

    // X: P(∂ₓ)X = μX with μ = p0 − p2λ² − p1²/(4p2), so the roots are −p1/(2p2) ± iλ
    let mu = simplify(&(&p0 - &(&p2 * &lambda.powi(2)) - &(p1.powi(2) / (Expr::int(4) * p2.clone()))));
    let damp = simplify(&(p1.neg() / (Expr::int(2) * p2.clone())));
    let (xpart, lam, params, conds) = match &modes {
        None => {
            let osc = &c1 * &Expr::fun(Func::Cos, &lambda * &x) + &c2 * &Expr::fun(Func::Sin, &lambda * &x);
            (osc * (damp * x.clone()).exp(), lambda.clone(), vec![lambda.clone()], vec![crate::conditions::symtrue()])
        }
        Some((xm, lam, n, cond)) => (xm.clone(), lam.clone(), vec![n.clone()], vec![cond.clone()]),
    };
    let mu = simplify(&subs(&mu, &lambda, &lam));
    // T: Q(∂ₜ)T + μT = 0; with modes its constants are C1, C2
    let (k1, k2) = if modes.is_some() { (c1, c2) } else { (c3, c4) };
    let tpart = if qt == 1 {
        &k1 * &(simplify(&(mu.neg() / q1)) * t.clone()).exp()
    } else {
        // q2 r² + q1 r + μ = 0: r = α ± √D
        let alpha = simplify(&(q1.neg() / (Expr::int(2) * q2.clone())));
        let d = simplify(&(alpha.powi(2) - &mu / &q2));
        let growth = (&alpha * &t).exp();
        if let Some(beta) = square_root(&d.neg()) {
            growth * (&k1 * &Expr::fun(Func::Cos, &beta * &t) + &k2 * &Expr::fun(Func::Sin, &beta * &t))
        } else if let Some(beta) = square_root(&d) {
            &k1 * &((&alpha + &beta) * t.clone()).exp() + &k2 * &((&alpha - &beta) * t.clone()).exp()
        } else {
            let r = d.sqrt();
            &k1 * &((&alpha + &r) * t.clone()).exp() + &k2 * &((&alpha - &r) * t.clone()).exp()
        }
    };
    Ok(PdeSolution { value: simplify(&(xpart * tpart)), parameters: params, conditions: conds })
}

fn has_unknown(e: &Expr, name: &str) -> bool {
    let mut found = false;
    e.map(&mut |n: &Expr| {
        if matches!(n.node(), Node::Pfun(g, ..) if **g == *name) {
            found = true;
        }
        n.clone()
    });
    found
}

/// `√w` when `w` is a positive number times even powers: `c²λ²` → `cλ`.
fn square_root(w: &Expr) -> Option<Expr> {
    let (k, rest) = w.split_coeff();
    if !k.is_positive() {
        return None;
    }
    let k = k.exact_root(2)?;
    let mut out = vec![Expr::num(k)];
    for f in rest.factors() {
        if f.is_one() {
            continue;
        }
        match f.node() {
            Node::Pow(b, e) if e.as_num().is_some_and(|n| n.is_integer() && n.is_even()) => {
                out.push(Expr::pow(b.clone(), Expr::num(e.as_num().unwrap().div(Num::int(2)))))
            }
            Node::Const(_) => out.push(f.sqrt()),
            _ => return None,
        }
    }
    Some(Expr::mul(out))
}

/// The eigenfunctions in `x` from two homogeneous conditions `u(a, t) == 0` or
/// `∂u/∂x(a, t) == 0`: `(Xₙ(x), λₙ, n, condition on n)`.
fn eigen_modes(bcs: &[Expr], name: &str, x: &Expr, t: &Expr, p1: &Expr, used: &[String]) -> Result<(Expr, Expr, Expr, Expr), String> {
    if !p1.is_zero() {
        return Err("boundary conditions need an equation without a first derivative in the first variable".into());
    }
    let mut ends: Vec<(Expr, bool)> = Vec::new(); // (point, Neumann)
    for bc in bcs {
        let e = lhs_minus_rhs(bc);
        let ok = match e.node() {
            Node::Pfun(g, a, k) if **g == *name && a[1] == *t && a[0].free_of(x) && a[0].free_of(t) && k[1] == 0 && k[0] <= 1 => {
                ends.push((a[0].clone(), k[0] == 1));
                true
            }
            _ => false,
        };
        if !ok {
            return Err(format!(
                "pdsolve supports boundary conditions {name}(a, {t}) == 0 and subs(diff({name}, {x}), {x}, a) == 0 at two points a; not {bc}"
            ));
        }
    }
    if ends.len() != 2 {
        return Err("give boundary conditions at two points (both ends of the interval)".into());
    }
    // order the ends: a number comparison when possible, otherwise as given
    if let (Ok(a), Ok(b)) = (crate::eval::eval_const(&ends[0].0), crate::eval::eval_const(&ends[1].0)) {
        if a.re > b.re {
            ends.swap(0, 1);
        }
    }
    let (a, na) = ends[0].clone();
    let (b, nb) = ends[1].clone();
    let len = simplify(&(&b - &a));
    if len.is_zero() {
        return Err("the two boundary conditions are at the same point".into());
    }
    let n = Expr::sym(&fresh_name("n", used));
    let pi = Expr::pi();
    let s = x - &a;
    // λ = nπ/L for equal kinds of ends, (n − 1/2)π/L for mixed ones
    let (lam, lowest) = if na == nb { (&n * &pi / len.clone(), if na { 0 } else { 1 }) } else { ((&n - &Expr::rat(1, 2)) * pi / len.clone(), 1) };
    let lam = simplify(&lam);
    let arg = simplify(&(&lam * &s));
    let xm = if na { Expr::fun(Func::Cos, arg) } else { Expr::fun(Func::Sin, arg) };
    let cond = all_of(vec![integer_condition(&n), Expr::relation(Cmp::Le, Expr::int(lowest), n.clone())]);
    Ok((xm, lam, n, cond))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(k: [u32; 2]) -> Expr {
        Expr::pfun("u", vec![Expr::sym("x"), Expr::sym("t")], k.to_vec())
    }

    #[test]
    fn heat_wave_and_laplace() {
        let k = Expr::sym("k");
        let heat = Expr::equation(u([0, 1]), &k * &u([2, 0]));
        let s = pdsolve(&heat, &[]).unwrap();
        assert_eq!(s.value.to_string(), "C3*exp(-k*lambda^2*t)*(C1*cos(lambda*x) + C2*sin(lambda*x))");
        let c = Expr::sym("c");
        let wave = Expr::equation(u([0, 2]), c.powi(2) * u([2, 0]));
        let s = pdsolve(&wave, &[]).unwrap();
        assert_eq!(s.value.to_string(), "(C1*cos(lambda*x) + C2*sin(lambda*x))*(C3*cos(c*lambda*t) + C4*sin(c*lambda*t))");
        let laplace = Expr::equation(u([2, 0]) + u([0, 2]), Expr::zero());
        let s = pdsolve(&laplace, &[]).unwrap();
        assert_eq!(s.value.to_string(), "(C1*cos(lambda*x) + C2*sin(lambda*x))*(C3*exp(lambda*t) + C4*exp(-lambda*t))");
    }

    #[test]
    fn modes_from_boundary_conditions() {
        let l = Expr::sym("L");
        let heat = Expr::equation(u([0, 1]), u([2, 0]));
        let at = |p: Expr, k: u32| Expr::equation(Expr::pfun("u", vec![p, Expr::sym("t")], vec![k, 0]), Expr::zero());
        let s = pdsolve(&heat, &[at(Expr::zero(), 0), at(l.clone(), 0)]).unwrap();
        assert_eq!(s.value.to_string(), "C1*exp(-pi^2*n^2*t/L^2)*sin(pi*n*x/L)");
        assert_eq!(s.conditions[0].to_string(), "in(n, 'integer') & 1 <= n");
        let s = pdsolve(&heat, &[at(Expr::zero(), 1), at(Expr::one(), 1)]).unwrap();
        assert_eq!(s.value.to_string(), "C1*exp(-pi^2*n^2*t)*cos(pi*n*x)");
        assert!(pdsolve(&Expr::equation(u([1, 1]), u([2, 0])), &[]).is_err());
    }
}
