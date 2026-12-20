//! Ordinary differential equations (`dsolve`).
//!
//! The unknown functions are `Node::Ufun` nodes: `y(t)` and its derivatives `y'(t)`, ….
//! Handled, in this order:
//!
//! * linear equations with constant coefficients, any order: the homogeneous solution
//!   from the roots of the characteristic polynomial (`t^j e^(rt)`, and
//!   `t^j e^(at) cos/sin(bt)` for complex pairs), a particular solution from the Laplace
//!   transform (zero initial state) or else by variation of parameters;
//! * first-order linear equations `y' + p(t) y = q(t)` by an integrating factor;
//! * separable first-order equations `y' = f(t) g(y)`, solved for `y` where possible;
//! * systems of linear equations with constant coefficients, by Laplace transform.
//!
//! Initial conditions (`y(0) == 1`, `y'(0) == 0`) fix the constants `C1, C2, …`.

use crate::algebra::{cancel, expand, expand_poly, simplify, subs, subs_many};
use crate::calculus::{diff, diff_n, integrate};
use crate::expr::{Expr, Node};
use crate::matrix::SymMatrix;

/// The solutions for one unknown function.
#[derive(Clone, Debug)]
pub struct OdeSolution {
    /// Name of the unknown function.
    pub name: String,
    /// One expression, or several for nonlinear equations with more than one branch.
    pub values: Vec<Expr>,
}

fn lhs_minus_rhs(e: &Expr) -> Expr {
    match e.node() {
        Node::Eq(a, b) => a - b,
        _ => e.clone(),
    }
}

/// Undefined-function nodes in `e`: (name, argument, order).
fn ufuns(e: &Expr, out: &mut Vec<(String, Expr, u32)>) {
    if let Node::Ufun(f, a, k) = e.node() {
        let item = (f.to_string(), a.clone(), *k);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    for c in e.args() {
        ufuns(&c, out);
    }
}

fn constant(i: usize) -> Expr {
    Expr::sym(&format!("C{i}"))
}

/// Solve differential equations `eqs` with conditions `conds`.
pub fn dsolve(eqs: &[Expr], conds: &[Expr]) -> Result<Vec<OdeSolution>, String> {
    if eqs.is_empty() {
        return Err("dsolve needs at least one equation".into());
    }
    let mut nodes = Vec::new();
    for e in eqs {
        ufuns(e, &mut nodes);
    }
    let mut names: Vec<String> = nodes.iter().map(|n| n.0.clone()).collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Err("the equations contain no unknown function: declare it with syms y(t)".into());
    }
    let t = nodes[0].1.clone();
    if t.as_sym().is_none() || nodes.iter().any(|n| n.1 != t) {
        return Err("the unknown functions must all depend on the same variable, as in y(t)".into());
    }
    if names.len() != eqs.len() {
        return Err(format!("{} equations for {} unknown functions ({})", eqs.len(), names.len(), names.join(", ")));
    }
    let used: Vec<Expr> = eqs.iter().chain(conds).flat_map(|e| e.symbols()).collect();
    let mut next_c = 1;
    let mut fresh = || loop {
        let c = constant(next_c);
        next_c += 1;
        if !used.contains(&c) {
            return c;
        }
    };
    if names.len() == 1 {
        let name = &names[0];
        let order = nodes.iter().map(|n| n.2).max().unwrap();
        let f = lhs_minus_rhs(&eqs[0]);
        let (general, consts) = solve_single(&f, name, &t, order, &mut fresh)?;
        let mut values = Vec::new();
        for g in general {
            values.extend(apply_conditions(&[(name.clone(), g)], &consts, conds, &t)?.into_iter().map(|mut v| v.remove(0)));
        }
        if values.is_empty() {
            return Err("no solution satisfies the conditions".into());
        }
        return Ok(vec![OdeSolution { name: name.clone(), values }]);
    }
    let (sols, consts) = solve_system(eqs, &names, &nodes, &t, &mut fresh)?;
    let fixed = apply_conditions(&sols, &consts, conds, &t)?;
    let first = fixed.into_iter().next().ok_or("no solution satisfies the conditions")?;
    Ok(names.iter().cloned().zip(first).map(|(name, v)| OdeSolution { name, values: vec![v] }).collect())
}

/// One equation: the general solution(s) and their constants.
fn solve_single(f: &Expr, name: &str, t: &Expr, order: u32, fresh: &mut dyn FnMut() -> Expr) -> Result<(Vec<Expr>, Vec<Expr>), String> {
    // y^(k)(t) → Y_k
    let ys: Vec<Expr> = (0..=order).map(|k| Expr::sym(&format!("\u{1}Y{k}"))).collect();
    let pairs: Vec<(Expr, Expr)> = (0..=order).map(|k| (Expr::ufun(name, t.clone(), k), ys[k as usize].clone())).collect();
    let g = subs_many(f, &pairs);
    let mut chk = Vec::new();
    ufuns(&g, &mut chk);
    if !chk.is_empty() {
        return Err(format!("cannot solve: {name} appears with an argument other than {t}"));
    }
    if let Some((a, r)) = linear_parts(&g, &ys) {
        if a.iter().all(|c| c.free_of(t)) {
            return constant_coefficients(&a, &r, t, fresh);
        }
        if order == 1 {
            return first_order_linear(&a, &r, t, fresh);
        }
        return Err(format!("dsolve solves linear equations of order {order} only with constant coefficients"));
    }
    if order == 1 {
        return separable(&g, &ys[0], &ys[1], t, fresh);
    }
    Err("dsolve solves linear equations with constant coefficients, first-order linear and separable equations".into())
}

/// `g = Σ a_k Y_k + r` with `a_k`, `r` free of the `Y`: returns `(a, r)`.
fn linear_parts(g: &Expr, ys: &[Expr]) -> Option<(Vec<Expr>, Expr)> {
    let e = expand_poly(g);
    let zero: Vec<(Expr, Expr)> = ys.iter().map(|y| (y.clone(), Expr::zero())).collect();
    let r = subs_many(&e, &zero);
    let mut a = Vec::new();
    for y in ys {
        let c = cancel(&diff(&e, y));
        if ys.iter().any(|w| !c.free_of(w)) {
            return None;
        }
        a.push(c);
    }
    Some((a, r))
}

fn constant_coefficients(a: &[Expr], r: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<(Vec<Expr>, Vec<Expr>), String> {
    let lam = Expr::sym("\u{1}lambda");
    let p = Expr::add(a.iter().enumerate().map(|(k, c)| c * &lam.powi(k as i128)).collect());
    let mut basis = Vec::new();
    let mut roots = crate::transform::poles(&p, &lam)?;
    // slowest mode first: C1*exp(-t) + C2*exp(-2*t)
    let key = |r: &Expr| crate::eval::eval_const(r).map(|z| -z.re).unwrap_or(0.0);
    roots.sort_by(|a, b| key(&a.0).partial_cmp(&key(&b.0)).unwrap_or(std::cmp::Ordering::Equal));
    for (root, m) in roots {
        let parts = if root.contains(&Expr::i()) { crate::transform::re_im(&root) } else { None };
        for j in 0..m {
            let tj = t.powi(j as i128);
            match &parts {
                Some((re, im)) => {
                    // one of each conjugate pair, the one with positive imaginary part
                    let v = crate::eval::eval_const(im).map(|z| z.re).unwrap_or(1.0);
                    if v < 0.0 {
                        continue;
                    }
                    let e = (re * t).exp();
                    let w = im * t;
                    basis.push(&tj * &e * Expr::fun(crate::expr::Func::Cos, w.clone()));
                    basis.push(&tj * &e * Expr::fun(crate::expr::Func::Sin, w));
                }
                None => basis.push(&tj * &(&root * t).exp()),
            }
        }
    }
    let n = a.len() - 1;
    if basis.len() != n {
        return Err("could not find all roots of the characteristic polynomial".into());
    }
    // particular solution of Σ a_k y^(k) = -r
    let mut yp = Expr::zero();
    if !r.is_zero() {
        yp = particular_laplace(&p, &lam, &r.neg(), t).or_else(|_| variation_of_parameters(&basis, &a[n], &r.neg(), t))?;
        yp = drop_homogeneous(&yp, &basis, t);
    }
    let consts: Vec<Expr> = (0..n).map(|_| fresh()).collect();
    let y = Expr::add(consts.iter().zip(&basis).map(|(c, b)| c * b).collect::<Vec<_>>()) + yp;
    Ok((vec![y], consts))
}

fn particular_laplace(p: &Expr, lam: &Expr, rhs: &Expr, t: &Expr) -> Result<Expr, String> {
    let s = Expr::sym("\u{1}s");
    let rs = crate::transform::laplace(rhs, t, &s)?;
    let ps = subs(p, lam, &s);
    let y = crate::transform::ilaplace(&(rs / ps), &s, t)?;
    if y.contains(&s) {
        return Err("laplace".into());
    }
    Ok(y)
}

/// `y_p = Σ φ_i ∫ W_i/W · q/a_n dt` (Cramer's rule on the Wronskian system).
fn variation_of_parameters(basis: &[Expr], an: &Expr, rhs: &Expr, t: &Expr) -> Result<Expr, String> {
    let n = basis.len();
    let mut w = SymMatrix::zeros(n, n);
    for (j, phi) in basis.iter().enumerate() {
        for i in 0..n {
            w.set(i, j, diff_n(phi, t, i));
        }
    }
    let mut b = SymMatrix::zeros(n, 1);
    b.set(n - 1, 0, rhs / an);
    let u = w.solve(&b).map_err(|e| format!("variation of parameters: {e}"))?;
    let mut out = Vec::new();
    for (i, phi) in basis.iter().enumerate() {
        let integrand = simplify(u.get(i, 0));
        let ui = integrate(&integrand, t).ok_or_else(|| format!("could not integrate {integrand}"))?;
        out.push(phi * &ui);
    }
    Ok(simplify(&Expr::add(out)))
}

/// Remove terms of a particular solution that solve the homogeneous equation.
fn drop_homogeneous(yp: &Expr, basis: &[Expr], t: &Expr) -> Expr {
    let ex = expand_poly(&expand(yp));
    let keep: Vec<Expr> = ex.terms().into_iter().filter(|term| !basis.iter().any(|b| cancel(&(term / b)).free_of(t))).collect();
    let r = Expr::add(keep);
    let s = simplify(&r);
    if s.size() < r.size() {
        s
    } else {
        r
    }
}

fn first_order_linear(a: &[Expr], r: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<(Vec<Expr>, Vec<Expr>), String> {
    // a1 y' + a0 y + r = 0  →  y' + P y = Q
    let p = simplify(&(&a[0] / &a[1]));
    let q = simplify(&(r.neg() / a[1].clone()));
    let ip = integrate(&p, t).ok_or_else(|| format!("could not integrate {p}"))?;
    let mu = simplify(&ip.exp());
    let iq = integrate(&simplify(&(&mu * &q)), t).ok_or_else(|| format!("could not integrate {}", &mu * &q))?;
    let c = fresh();
    let y = simplify(&((iq + c.clone()) / mu));
    Ok((vec![y], vec![c]))
}

fn separable(g: &Expr, y0: &Expr, y1: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<(Vec<Expr>, Vec<Expr>), String> {
    let rhs = crate::solve::solve(g, y1).map_err(|e| format!("cannot solve the equation for the derivative: {e}"))?;
    if rhs.is_empty() {
        return Err("cannot solve the equation for the derivative".into());
    }
    let c = fresh();
    let mut out = Vec::new();
    for h in rhs {
        // h = f(t)·g(y)
        let (ft, gy) = split_product(&h, t, y0).ok_or_else(|| format!("the equation {y1} = {h} is not separable"))?;
        // ∫ dy/g(y) = ∫ f dt + C
        let lhs = integrate(&simplify(&gy.recip()), y0).ok_or_else(|| format!("could not integrate 1/({gy})"))?;
        let rhs = integrate(&ft, t).ok_or_else(|| format!("could not integrate {ft}"))? + c.clone();
        let sols = crate::solve::solve(&Expr::equation(lhs.clone(), rhs.clone()), y0).unwrap_or_default();
        if sols.is_empty() {
            return Err(format!("found the implicit solution {} = {}, but could not solve it for y", lhs, rhs));
        }
        for s in sols {
            out.push(simplify(&s));
        }
        // equilibrium solutions g(y) = 0
        if let Ok(eq) = crate::solve::solve(&gy, y0) {
            for e in eq {
                if e.free_of(t) && !out.contains(&e) {
                    out.push(e);
                }
            }
        }
    }
    Ok((out, vec![c]))
}

/// Write `h` as `f(t)·g(y)`.
fn split_product(h: &Expr, t: &Expr, y: &Expr) -> Option<(Expr, Expr)> {
    for cand in [h.clone(), crate::poly::factor(&cancel(h)), crate::poly::factor(&expand(h))] {
        let mut ft = Vec::new();
        let mut gy = Vec::new();
        let mut ok = true;
        for f in cand.factors() {
            if f.free_of(y) {
                ft.push(f);
            } else if f.free_of(t) {
                gy.push(f);
            } else {
                // exp(t + y) = exp(t)·exp(y)
                let ex = expand(&f);
                if ex != f && ex.factors().iter().all(|g| g.free_of(y) || g.free_of(t)) {
                    for g in ex.factors() {
                        if g.free_of(y) {
                            ft.push(g)
                        } else {
                            gy.push(g)
                        }
                    }
                } else {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some((Expr::mul(ft), Expr::mul(gy)));
        }
    }
    None
}

/// Linear systems with constant coefficients by Laplace transform; the initial values
/// `y_i^(k)(0)` become the constants.
type Solutions = (Vec<(String, Expr)>, Vec<Expr>);

fn solve_system(eqs: &[Expr], names: &[String], nodes: &[(String, Expr, u32)], t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<Solutions, String> {
    let s = Expr::sym("\u{1}s");
    let mut consts = Vec::new();
    let mut init = Vec::new();
    for n in names {
        let order = nodes.iter().filter(|x| &x.0 == n).map(|x| x.2).max().unwrap_or(0);
        for k in 0..order {
            let c = fresh();
            init.push((Expr::ufun(n, Expr::zero(), k), c.clone()));
            consts.push(c);
        }
    }
    let ys: Vec<Expr> = names.iter().map(|n| Expr::sym(&format!("\u{1}L_{n}"))).collect();
    let mut leqs = Vec::new();
    for e in eqs {
        let le = crate::transform::laplace(&lhs_minus_rhs(e), t, &s).map_err(|m| format!("dsolve solves systems of linear equations with constant coefficients ({m})"))?;
        let mut le = subs_many(&le, &init);
        for (n, y) in names.iter().zip(&ys) {
            le = subs(&le, &Expr::ufun(&format!("laplace({n})"), s.clone(), 0), y);
        }
        leqs.push(le);
    }
    let sol = crate::solve::solve_linear_system(&leqs, &ys).map_err(|m| format!("dsolve: {m}"))?;
    let mut out = Vec::new();
    for (n, ys) in names.iter().zip(sol) {
        let y = crate::transform::ilaplace(&cancel(&ys), &s, t)?;
        out.push((n.clone(), y));
    }
    Ok((out, consts))
}

/// The smaller of the expanded and the simplified form.
fn tidy(e: &Expr) -> Expr {
    let ex = expand_poly(e);
    let s = simplify(&ex);
    if s.size() < ex.size() {
        s
    } else {
        ex
    }
}

/// Fix constants from conditions `y^(k)(t0) == v`. Returns one or more solution sets (one
/// expression per unknown function, in the order given).
fn apply_conditions(sols: &[(String, Expr)], consts: &[Expr], conds: &[Expr], t: &Expr) -> Result<Vec<Vec<Expr>>, String> {
    if conds.is_empty() {
        return Ok(vec![sols.iter().map(|(_, y)| y.clone()).collect()]);
    }
    let mut eqs = Vec::new();
    for c in conds {
        let Node::Eq(l, r) = c.node() else { return Err(format!("{c} is not a condition such as y(0) == 1")) };
        let (fname, t0, k, val) = match (l.node(), r.node()) {
            (Node::Ufun(f, a, k), _) => (f, a, *k, r),
            (_, Node::Ufun(f, a, k)) => (f, a, *k, l),
            _ => return Err(format!("{c} is not a condition such as y(0) == 1")),
        };
        if !t0.free_of(t) {
            return Err(format!("the condition {c} must be at a point, such as y(0)"));
        }
        let (_, y) = sols.iter().find(|(n, _)| **n == **fname).ok_or_else(|| format!("the condition {c} is about an unknown function that does not appear in the equations"))?;
        let v = subs(&diff_n(y, t, k as usize), t, t0);
        eqs.push(Expr::equation(v, val.clone()));
    }
    let used: Vec<Expr> = consts.iter().filter(|c| eqs.iter().any(|e| e.contains(c))).cloned().collect();
    let free: Vec<Expr> = used.iter().take(eqs.len()).cloned().collect();
    let mut results = Vec::new();
    match crate::solve::solve_linear_system(&eqs, &free) {
        Ok(vals) => {
            let pairs: Vec<(Expr, Expr)> = free.iter().cloned().zip(vals).collect();
            results.push(sols.iter().map(|(_, y)| tidy(&subs_many(y, &pairs))).collect());
        }
        Err(_) if free.len() == 1 && eqs.len() == 1 => {
            // a nonlinear condition in one constant (separable equations)
            for v in crate::solve::solve(&eqs[0], &free[0])? {
                results.push(sols.iter().map(|(_, y)| tidy(&subs(y, &free[0], &v))).collect());
            }
        }
        Err(e) if free.is_empty() => {
            // an equilibrium solution: keep it if it satisfies the conditions
            let _ = e;
            if eqs.iter().all(|e| crate::algebra::is_zero(&lhs_minus_rhs(e))) {
                results.push(sols.iter().map(|(_, y)| y.clone()).collect());
            }
        }
        Err(e) => return Err(format!("cannot apply the conditions: {e}")),
    }
    // drop candidates that violate a condition (e.g. the wrong branch of a square root)
    results.retain(|r: &Vec<Expr>| {
        conds.iter().all(|c| {
            let Node::Eq(l, rv) = c.node() else { return true };
            let (Node::Ufun(f, a, k), v) = (l.node(), rv) else { return true };
            let Some(i) = sols.iter().position(|(n, _)| **n == **f) else { return true };
            let val = subs(&diff_n(&r[i], t, *k as usize), t, a);
            !val.is_constant() || crate::algebra::is_zero(&(val - v.clone()))
        })
    });
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::Func;

    fn t() -> Expr {
        Expr::sym("t")
    }
    fn y(k: u32) -> Expr {
        Expr::ufun("y", t(), k)
    }
    fn at(v: i128, k: u32) -> Expr {
        Expr::ufun("y", Expr::int(v), k)
    }
    fn one(eq: Expr, conds: &[Expr]) -> String {
        let r = dsolve(&[eq], conds).unwrap();
        r[0].values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ; ")
    }
    fn check(eq: &Expr, sol: &Expr) {
        let f = lhs_minus_rhs(eq);
        let mut g = f.clone();
        for k in (0..4).rev() {
            g = subs(&g, &y(k), &diff_n(sol, &t(), k as usize));
        }
        assert!(crate::algebra::is_zero(&g), "{sol} does not solve {eq}: residual {}", simplify(&g));
    }

    #[test]
    fn constant_coefficient_odes() {
        // y'' + 3y' + 2y = 0
        let eq = Expr::equation(y(2) + Expr::int(3) * y(1) + Expr::int(2) * y(0), Expr::zero());
        assert_eq!(one(eq.clone(), &[]), "C1*exp(-t) + C2*exp(-2*t)");
        let s = one(eq.clone(), &[Expr::equation(at(0, 0), Expr::one()), Expr::equation(at(0, 1), Expr::zero())]);
        assert_eq!(s, "2*exp(-t) - exp(-2*t)");
        // oscillator with forcing: y'' + 4y = sin(t)
        let eq = Expr::equation(y(2) + Expr::int(4) * y(0), Expr::fun(Func::Sin, t()));
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // resonance: y'' + y = cos(t)
        let eq = Expr::equation(y(2) + y(0), Expr::fun(Func::Cos, t()));
        let r = dsolve(std::slice::from_ref(&eq), &[Expr::equation(at(0, 0), Expr::zero()), Expr::equation(at(0, 1), Expr::zero())]).unwrap();
        assert_eq!(r[0].values[0].to_string(), "t*sin(t)/2");
        // repeated root and polynomial forcing: y'' - 2y' + y = t
        let eq = Expr::equation(y(2) - Expr::int(2) * y(1) + y(0), t());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // damped: y'' + 2y' + 5y = 0
        let eq = Expr::equation(y(2) + Expr::int(2) * y(1) + Expr::int(5) * y(0), Expr::zero());
        assert_eq!(one(eq, &[]), "C1*exp(-t)*cos(2*t) + C2*exp(-t)*sin(2*t)");
        // first order with a step input: y' + y = 1, y(0) = 0
        let eq = Expr::equation(y(1) + y(0), Expr::one());
        assert_eq!(one(eq, &[Expr::equation(at(0, 0), Expr::zero())]), "1 - exp(-t)");
    }

    #[test]
    fn first_order_and_separable() {
        // y' + 2t y = t
        let eq = Expr::equation(y(1) + Expr::int(2) * t() * y(0), t());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // y' = y^2, y(0) = 1  →  1/(1 - t)
        let eq = Expr::equation(y(1), y(0).powi(2));
        let s = one(eq.clone(), &[Expr::equation(at(0, 0), Expr::one())]);
        assert_eq!(s, "-1/(t - 1)");
        // y' = t*y
        let eq = Expr::equation(y(1), t() * y(0));
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
    }

    #[test]
    fn systems() {
        // x' = y, y' = -x, x(0) = 1, y(0) = 0
        let x = |k| Expr::ufun("x", t(), k);
        let yy = |k| Expr::ufun("y", t(), k);
        let r = dsolve(
            &[Expr::equation(x(1), yy(0)), Expr::equation(yy(1), x(0).neg())],
            &[Expr::equation(Expr::ufun("x", Expr::zero(), 0), Expr::one()), Expr::equation(Expr::ufun("y", Expr::zero(), 0), Expr::zero())],
        )
        .unwrap();
        assert_eq!(r[0].values[0].to_string(), "cos(t)");
        assert_eq!(r[1].values[0].to_string(), "-sin(t)");
    }
}
