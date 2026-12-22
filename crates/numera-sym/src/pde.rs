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

    // conditions in t (u(x, t0) == f(x), ∂u/∂t(x, t0) == g(x)) and in x (at the two ends)
    let (tconds, xconds) = split_conditions(bcs, &name, &x, &t)?;
    if !tconds.is_empty() && xconds.is_empty() {
        return Err(format!("conditions in {t} need homogeneous boundary conditions at both ends in {x} too, such as {name}(0, {t}) == 0 and {name}(L, {t}) == 0"));
    }
    // eigenvalues from the boundary conditions
    let modes = if xconds.is_empty() { None } else { Some(eigen_modes(&xconds, &name, &x, &t, &p1, &used)?) };

    // X: P(∂ₓ)X = μX with μ = p0 − p2λ² − p1²/(4p2), so the roots are −p1/(2p2) ± iλ
    let mu = simplify(&(&p0 - &(&p2 * &lambda.powi(2)) - &(p1.powi(2) / (Expr::int(4) * p2.clone()))));
    let damp = simplify(&(p1.neg() / (Expr::int(2) * p2.clone())));
    let tq = TimeEq { q1: q1.clone(), q2: q2.clone(), order: qt, t: t.clone() };
    let Some(m) = modes else {
        let osc = &c1 * &Expr::fun(Func::Cos, &lambda * &x) + &c2 * &Expr::fun(Func::Sin, &lambda * &x);
        let (a, b) = tq.basis(&mu);
        let tpart = &c3 * &a + &c4 * &b;
        let value = simplify(&(osc * (damp * x.clone()).exp() * tpart));
        return Ok(PdeSolution { value, parameters: vec![lambda.clone()], conditions: vec![crate::conditions::symtrue()] });
    };
    let mu = simplify(&subs(&mu, &lambda, &m.lam));
    if tconds.is_empty() {
        // T: Q(∂ₜ)T + μT = 0; its constants are C1, C2
        let (a, b) = tq.basis(&mu);
        let tpart = if qt == 1 { &c1 * &a } else { &c1 * &a + &c2 * &b };
        return Ok(PdeSolution { value: simplify(&(&m.xm * &tpart)), parameters: vec![m.n.clone()], conditions: vec![m.cond.clone()] });
    }
    if tconds.len() != qt as usize {
        return Err(format!(
            "the equation is order {qt} in {t}, so it needs {qt} condition{} in {t} ({name}(x, 0) == f(x){}); {} given",
            if qt == 1 { "" } else { "s" },
            if qt == 2 { ", and subs(diff(u, t), t, 0) == g(x) or a value at a second time" } else { "" },
            tconds.len()
        ));
    }
    let value = fourier_series(&m, &mu, &tq, &tconds, &x)?;
    Ok(PdeSolution { value, parameters: vec![], conditions: vec![] })
}

/// A condition in `t`: `∂ᵏu/∂tᵏ(x, t0) == f(x)`.
struct TimeCondition {
    t0: Expr,
    order: u32,
    f: Expr,
}

/// Sort the conditions into those in `t` and those at the ends in `x`.
fn split_conditions(bcs: &[Expr], name: &str, x: &Expr, t: &Expr) -> Result<(Vec<TimeCondition>, Vec<Expr>), String> {
    let (mut tc, mut xc) = (Vec::new(), Vec::new());
    for bc in bcs {
        if let Node::Eq(l, r) = bc.node() {
            if let Node::Pfun(g, a, k) = l.node() {
                if **g == *name && a[0] == *x && a[1].free_of(x) && a[1].free_of(t) && k[0] == 0 && k[1] <= 1 {
                    if !r.free_of(t) || has_unknown(r, name) {
                        return Err(format!("the condition {bc} must give a function of {x} alone"));
                    }
                    tc.push(TimeCondition { t0: a[1].clone(), order: k[1], f: r.clone() });
                    continue;
                }
            }
        }
        xc.push(bc.clone());
    }
    Ok((tc, xc))
}

/// `Q(∂ₜ)T + μT = 0` with `Q = q2·∂ₜ² + q1·∂ₜ` (or `q1·∂ₜ` alone).
struct TimeEq {
    q1: Expr,
    q2: Expr,
    order: u32,
    t: Expr,
}

impl TimeEq {
    /// Two independent solutions (the second is 0 for a first-order equation).
    fn basis(&self, mu: &Expr) -> (Expr, Expr) {
        let t = &self.t;
        if self.order == 1 {
            return ((simplify(&(mu.neg() / self.q1.clone())) * t.clone()).exp(), Expr::zero());
        }
        // q2 r² + q1 r + μ = 0: r = α ± √D
        let alpha = simplify(&(self.q1.neg() / (Expr::int(2) * self.q2.clone())));
        let d = simplify(&(alpha.powi(2) - mu / &self.q2));
        let growth = (&alpha * t).exp();
        if d.is_zero() {
            return (growth.clone(), growth * t.clone());
        }
        if let Some(beta) = square_root(&d.neg()) {
            (&growth * &Expr::fun(Func::Cos, &beta * t), growth * Expr::fun(Func::Sin, &beta * t))
        } else if let Some(beta) = square_root(&d) {
            (((&alpha + &beta) * t.clone()).exp(), ((&alpha - &beta) * t.clone()).exp())
        } else {
            let r = d.sqrt();
            (((&alpha + &r) * t.clone()).exp(), ((&alpha - &r) * t.clone()).exp())
        }
    }

    /// `T(t)` with the conditions `T^(kⱼ)(t0ⱼ) = cⱼ`.
    fn fit(&self, mu: &Expr, conds: &[TimeCondition], c: &[Expr]) -> Result<Expr, String> {
        let (a, b) = self.basis(mu);
        let at = |f: &Expr, j: usize| simplify(&subs(&crate::calculus::diff_n(f, &self.t, conds[j].order as usize), &self.t, &conds[j].t0));
        if self.order == 1 {
            let a0 = at(&a, 0);
            if a0.is_zero() {
                return Err("the condition in t cannot be met".into());
            }
            return Ok(simplify(&(&c[0] / &a0)) * a);
        }
        let (a0, b0, a1, b1) = (at(&a, 0), at(&b, 0), at(&a, 1), at(&b, 1));
        let det = simplify(&(&a0 * &b1 - &(&b0 * &a1)));
        if det.is_zero() {
            return Err("the two conditions in t do not fix the solution (for this mode they are not independent)".into());
        }
        let k1 = simplify(&((&c[0] * &b1 - &(&c[1] * &b0)) / det.clone()));
        let k2 = simplify(&((&a0 * &c[1] - &(&a1 * &c[0])) / det));
        Ok(&k1 * &a + &k2 * &b)
    }
}

/// The coefficients of `f` in the eigenmodes: explicit coefficients for single modes, and a
/// formula `c(n)` valid from `start` on.
struct Expansion {
    explicit: BTreeMap<i128, Expr>,
    general: Expr,
    start: i128,
}

/// `u = Σ cₙ Xₙ(x) Tₙ(t)`: expand each condition in `t` in the eigenfunctions, fit each
/// mode's `T`, and add up. A sum of finitely many modes is exact; otherwise the tail is a
/// `symsum` from the first `n` where the general coefficient holds.
fn fourier_series(m: &Modes, mu: &Expr, tq: &TimeEq, tconds: &[TimeCondition], x: &Expr) -> Result<Expr, String> {
    // n is an integer ≥ 1 while the coefficients are worked out
    let name = m.n.as_sym().unwrap().to_string();
    let saved = crate::assume::get(&name);
    crate::assume::set(&name, crate::assume::Props { integer: true, ..crate::assume::Props::POSITIVE });
    let result = (|| {
        let exps: Vec<Expansion> = tconds.iter().map(|c| expand_in_modes(&c.f, m, x)).collect::<Result<_, _>>()?;
        let start = exps.iter().map(|e| e.start).max().unwrap_or(m.lowest);
        let mut ks: Vec<i128> = (m.lowest..start).collect();
        for e in &exps {
            ks.extend(e.explicit.keys().filter(|&&k| k >= start));
        }
        ks.sort();
        ks.dedup();
        let mut out = Vec::new();
        let mode = |nv: &Expr, c: &[Expr]| -> Result<Expr, String> {
            if c.iter().all(|v| v.is_zero()) {
                return Ok(Expr::zero());
            }
            let mu_n = simplify(&subs(mu, &m.n, nv));
            let tpart = tq.fit(&mu_n, tconds, c)?;
            Ok(simplify(&(subs(&m.xm, &m.n, nv) * tpart)))
        };
        for &k in &ks {
            let kv = Expr::int(k);
            let c: Vec<Expr> = exps
                .iter()
                .map(|e| {
                    let mut v = e.explicit.get(&k).cloned().unwrap_or_else(Expr::zero);
                    if k >= e.start {
                        v = &v + &subs(&e.general, &m.n, &kv);
                    }
                    simplify(&v)
                })
                .collect();
            out.push(mode(&kv, &c)?);
        }
        let general: Vec<Expr> = exps.iter().map(|e| e.general.clone()).collect();
        if general.iter().any(|g| !g.is_zero()) {
            let term = mode(&m.n, &general)?;
            if !term.is_zero() {
                out.push(crate::sum::unevaluated(&term, &m.n, &Expr::int(start), &Expr::float(f64::INFINITY)));
            }
        }
        Ok(Expr::add(out))
    })();
    crate::assume::set(&name, saved);
    result
}

/// Expand `f(x)` in the eigenfunctions `Xₙ`: terms that are single modes are read off, the
/// rest is projected, `cₙ = ∫ f·Xₙ dx / ∫ Xₙ² dx`. Values of `n` where that formula has a
/// pole (a mode hidden in a product, such as `x·sin(πx)`) are worked out on their own.
fn expand_in_modes(f: &Expr, m: &Modes, x: &Expr) -> Result<Expansion, String> {
    let mut explicit: BTreeMap<i128, Expr> = BTreeMap::new();
    let mut rest = Vec::new();
    // the terms as given: expand would rewrite sin(4πx) through sin(πx) and cos(πx)
    for term in f.terms() {
        match single_mode(&term, m, x) {
            Some((k, c)) => {
                let e = explicit.entry(k).or_insert_with(Expr::zero);
                *e = simplify(&(&*e + &c));
            }
            None => rest.push(term),
        }
    }
    let rest = Expr::add(rest);
    let mut start = m.lowest;
    if rest.is_zero() {
        return Ok(Expansion { explicit, general: Expr::zero(), start });
    }
    let project = |nv: &Expr| -> Result<Expr, String> {
        let xn = subs(&m.xm, &m.n, nv);
        let num = crate::calculus::definite(&(&rest * &xn), x, &m.a, &m.b)?;
        let den = crate::calculus::definite(&xn.powi(2), x, &m.a, &m.b)?;
        Ok(simplify(&(num / den)))
    };
    // the general formula for n ≥ 1, with ∫ Xₙ² = L/2
    let xn = &m.xm;
    let integral = crate::calculus::definite(&(&rest * xn), x, &m.a, &m.b).map_err(|e| format!("the coefficients of {rest} in the modes: {e}"))?;
    let general = simplify(&(Expr::int(2) * integral / m.len.clone()));
    // poles of the formula at integers n ≥ lowest, and n = 0 (the constant mode)
    let mut special: Vec<i128> = if m.lowest == 0 { vec![0] } else { vec![] };
    let (_, den) = crate::algebra::numden(&general);
    for fac in den.factors() {
        let base = match fac.node() {
            Node::Pow(b, _) => b.clone(),
            _ => fac.clone(),
        };
        if base.free_of(&m.n) {
            continue;
        }
        let roots = crate::solve::solve(&Expr::equation(base.clone(), Expr::zero()), &m.n)
            .map_err(|e| format!("the poles of the coefficient formula {general}: {e}"))?;
        for r in roots {
            if let Some(k) = r.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer()) {
                if k >= m.lowest {
                    special.push(k);
                }
            }
        }
    }
    if let Some(&mx) = special.iter().max() {
        start = mx + 1;
    }
    for k in m.lowest..start {
        let c = project(&Expr::int(k))?;
        let e = explicit.entry(k).or_insert_with(Expr::zero);
        *e = simplify(&(&*e + &c));
    }
    Ok(Expansion { explicit, general, start })
}

/// `term = c·Xₖ(x)` for an integer `k` in range: `(k, c)`.
fn single_mode(term: &Expr, m: &Modes, x: &Expr) -> Option<(i128, Expr)> {
    if term.free_of(x) {
        // the constant mode X₀ = 1 of two Neumann ends
        return (m.lowest == 0).then(|| (0, term.clone()));
    }
    let (want, base_arg) = match m.xm.node() {
        Node::Fun(f, a) => (*f, a.clone()),
        _ => return None,
    };
    for fac in term.factors() {
        let Node::Fun(f, a) = fac.node() else { continue };
        if *f != want {
            continue;
        }
        let c = simplify(&(term / &fac));
        if !c.free_of(x) {
            return None;
        }
        // a = λₖ(x − a0), base_arg = λₙ(x − a0): λ is linear in n
        let at0 = subs(&base_arg, &m.n, &Expr::zero());
        let slope = simplify(&(subs(&base_arg, &m.n, &Expr::one()) - at0.clone()));
        let k = simplify(&((a - &at0) / slope));
        let k = k.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer())?;
        if k < m.lowest {
            // sin(−u) = −sin(u), cos(−u) = cos(u)
            return None;
        }
        return Some((k, c));
    }
    None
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

/// The eigenfunctions `Xₙ(x)` on `[a, b]`, the eigenvalues `λₙ`, the parameter `n`, the
/// condition on it and its lowest value.
struct Modes {
    xm: Expr,
    lam: Expr,
    n: Expr,
    cond: Expr,
    a: Expr,
    b: Expr,
    len: Expr,
    lowest: i128,
}

/// The eigenfunctions in `x` from two homogeneous conditions `u(a, t) == 0` or
/// `∂u/∂x(a, t) == 0`.
fn eigen_modes(bcs: &[Expr], name: &str, x: &Expr, t: &Expr, p1: &Expr, used: &[String]) -> Result<Modes, String> {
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
    Ok(Modes { xm, lam, n, cond, a, b, len, lowest })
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
