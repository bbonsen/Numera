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

use crate::algebra::{cancel, coeffs, expand, expand_poly, numden, simplify, subs, subs_many};
use crate::calculus::{diff, diff_n, integrate};
use crate::expr::{Expr, Node};
use crate::matrix::SymMatrix;
use crate::num::Num;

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
        // a branch fitted to the conditions must also satisfy the equation next to them
        // (y' = sqrt(y), y(0) = 1 has (t + 2)^2/4, not (t − 2)^2/4)
        if let Some(t0) = condition_point(conds, name, &t) {
            values.retain(|v| satisfies_near(&f, name, &t, v, t0));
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

/// The numeric point `t0` of the first condition on `name` (`y(0) == 1` → 0).
fn condition_point(conds: &[Expr], name: &str, t: &Expr) -> Option<f64> {
    let mut found = Vec::new();
    for c in conds {
        ufuns(c, &mut found);
    }
    found.into_iter().filter(|(n, a, _)| n == name && a.free_of(t)).find_map(|(_, a, _)| {
        let z = crate::eval::eval_const(&a).ok()?;
        (z.im == 0.0 && z.re.is_finite()).then_some(z.re)
    })
}

/// Whether `v` satisfies `f = 0` (the equation with `name` and its derivatives) on at least
/// one side of `t0`, at the points where the residual can be evaluated. Undecided → true.
fn satisfies_near(f: &Expr, name: &str, t: &Expr, v: &Expr, t0: f64) -> bool {
    let mut found = Vec::new();
    ufuns(f, &mut found);
    let order = found.iter().map(|n| n.2).max().unwrap_or(0);
    let pairs: Vec<(Expr, Expr)> = (0..=order).map(|k| (Expr::ufun(name, t.clone(), k), diff_n(v, t, k as usize))).collect();
    let residual = subs_many(f, &pairs);
    let side = |s: f64| -> Option<bool> {
        let mut seen = false;
        for h in [0.05, 0.1, 0.2] {
            let p = crate::eval::Complex::real(t0 + s * h);
            let Some(r) = crate::check::value_at(&residual, t, p) else { continue };
            let scale = residual.terms().iter().filter_map(|u| crate::check::value_at(u, t, p)).map(|z| z.abs()).fold(1.0, f64::max);
            if r.abs() > 1e-8 * scale {
                return Some(false);
            }
            seen = true;
        }
        seen.then_some(true)
    };
    !matches!((side(1.0), side(-1.0)), (Some(false), Some(false)) | (Some(false), None) | (None, Some(false)))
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
    solve_y(&g, name, &ys, t, order, fresh)
}

/// The equation `g(t, Y0, …, Yn) = 0` in the placeholders `Y_k = y^(k)(t)`.
fn solve_y(g: &Expr, name: &str, ys: &[Expr], t: &Expr, order: u32, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    match solve_y_direct(g, name, ys, t, order, fresh) {
        Ok(r) => Ok(r),
        Err(m) => missing_y(g, name, ys, t, order, fresh).unwrap_or(Err(m)),
    }
}

/// `y` and its first `m − 1` derivatives absent: `v = y^(m)` solves an equation of order
/// `n − m`, then `y` is `v` integrated `m` times (plus a polynomial of degree `m − 1`).
fn missing_y(g: &Expr, name: &str, ys: &[Expr], t: &Expr, order: u32, fresh: &mut dyn FnMut() -> Expr) -> Option<Result<General, String>> {
    let m = (0..=order as usize).find(|&k| !g.free_of(&ys[k]))?;
    if m == 0 {
        return None;
    }
    let shift: Vec<(Expr, Expr)> = (m..=order as usize).map(|k| (ys[k].clone(), ys[k - m].clone())).collect();
    let h = subs_many(g, &shift);
    let low = order - m as u32;
    let (vs, mut consts) = if low == 0 {
        match crate::solve::solve(&h, &ys[0]) {
            Ok(v) if !v.is_empty() => (v, vec![]),
            _ => return Some(Err(format!("cannot solve the equation for the derivative of order {m}"))),
        }
    } else {
        match solve_y(&h, name, &ys[..=low as usize], t, low, fresh) {
            Ok(r) => r,
            Err(e) => return Some(Err(e)),
        }
    };
    let extra: Vec<Expr> = (0..m).map(|_| fresh()).collect();
    let mut out = Vec::new();
    for v in vs {
        let mut y = v;
        for _ in 0..m {
            y = match integrate(&simplify(&y), t) {
                Some(i) => i,
                None => return Some(Err(format!("could not integrate {y}"))),
            };
        }
        let poly = Expr::add(extra.iter().enumerate().map(|(j, c)| c * &t.powi((m - 1 - j) as i128)).collect());
        out.push(simplify(&(y + poly)));
    }
    consts.extend(extra);
    Some(Ok((out, consts)))
}

fn solve_y_direct(g: &Expr, name: &str, ys: &[Expr], t: &Expr, order: u32, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let g = g.clone();
    if let Some((a, r)) = linear_parts(&g, ys) {
        if a.iter().all(|c| c.free_of(t)) {
            return constant_coefficients(&a, &r, t, fresh);
        }
        if order == 1 {
            return first_order_linear(&a, &r, t, fresh);
        }
        if let Some(res) = cauchy_euler(&a, &r, t, fresh)? {
            return Ok(res);
        }
        if order == 2 {
            return reduction_of_order(&a, &r, t, fresh);
        }
        return Err(format!("dsolve solves linear equations of order {order} only with constant coefficients or of Cauchy–Euler type"));
    }
    if order == 1 {
        return first_order_nonlinear(&g, name, &ys[0], &ys[1], t, fresh);
    }
    Err("dsolve solves linear equations (constant coefficients, Cauchy–Euler, second order with a guessable solution) and first-order separable, homogeneous, Bernoulli and exact equations".into())
}

type General = (Vec<Expr>, Vec<Expr>);

/// `Σ c_k t^k y^(k) = q(t)`: with `t = e^x` the indicial polynomial `Σ c_k λ(λ-1)…(λ-k+1)`
/// gives `t^r log(t)^j` (and `t^a cos/sin(b log t)` for complex roots).
fn cauchy_euler(a: &[Expr], r: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<Option<General>, String> {
    let n = a.len() - 1;
    let lead = cancel(&(&a[n] / &t.powi(n as i128)));
    let mut c = Vec::new();
    for (k, ak) in a.iter().enumerate() {
        let ck = cancel(&(ak / &(t.powi(k as i128) * lead.clone())));
        if !ck.free_of(t) {
            return Ok(None);
        }
        c.push(ck);
    }
    let lam = Expr::sym("\u{1}lambda");
    let mut p = Vec::new();
    for (k, ck) in c.iter().enumerate() {
        let mut falling = Expr::one();
        for j in 0..k {
            falling = falling * (&lam - &Expr::int(j as i128));
        }
        p.push(ck * &falling);
    }
    let p = expand_poly(&Expr::add(p));
    let mut roots = crate::transform::poles(&p, &lam)?;
    let key = |r: &Expr| crate::eval::eval_const(r).map(|z| z.re).unwrap_or(0.0);
    roots.sort_by(|a, b| key(&a.0).partial_cmp(&key(&b.0)).unwrap_or(std::cmp::Ordering::Equal));
    let lt = t.log();
    let mut basis = Vec::new();
    for (root, m) in roots {
        let parts = if root.contains(&Expr::i()) { crate::transform::re_im(&root) } else { None };
        for j in 0..m {
            let lj = lt.powi(j as i128);
            match &parts {
                Some((re, im)) => {
                    if crate::eval::eval_const(im).map(|z| z.re).unwrap_or(1.0) < 0.0 {
                        continue;
                    }
                    let tp = Expr::pow(t.clone(), re.clone());
                    basis.push(&lj * &tp * Expr::fun(crate::expr::Func::Cos, im * &lt));
                    basis.push(&lj * &tp * Expr::fun(crate::expr::Func::Sin, im * &lt));
                }
                None => basis.push(&lj * &Expr::pow(t.clone(), root.clone())),
            }
        }
    }
    if basis.len() != n {
        return Err("could not find all roots of the indicial polynomial".into());
    }
    Ok(Some(combine(basis, &a[n], r, t, fresh)?))
}

/// `C1 φ1 + … + y_p`, with `y_p` by variation of parameters for `Σ a_k y^(k) + r = 0`.
fn combine(basis: Vec<Expr>, an: &Expr, r: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let mut yp = Expr::zero();
    if !r.is_zero() {
        yp = variation_of_parameters(&basis, an, &r.neg(), t)?;
        yp = drop_homogeneous(&yp, &basis, t);
    }
    let consts: Vec<Expr> = basis.iter().map(|_| fresh()).collect();
    let y = Expr::add(consts.iter().zip(&basis).map(|(c, b)| c * b).collect::<Vec<_>>()) + yp;
    Ok((vec![y], consts))
}

/// Second order `a2 y'' + a1 y' + a0 y + r = 0` with variable coefficients: guess one
/// solution `y1` (powers of t, exponentials), then `y2 = y1 ∫ e^(-∫a1/a2) / y1² dt`.
fn reduction_of_order(a: &[Expr], r: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let lhs = |y: &Expr| simplify(&(&a[2] * &diff_n(y, t, 2) + &a[1] * &diff(y, t) + &a[0] * y));
    let mut cands: Vec<Expr> = Vec::new();
    for k in [1, 2, 3, -1, -2, 4, 0] {
        cands.push(t.powi(k));
    }
    for k in [1, -1, 2, -2] {
        cands.push((Expr::int(k) * t.clone()).exp());
    }
    for k in [Expr::rat(1, 2), Expr::rat(-1, 2), Expr::one(), Expr::int(-1)] {
        cands.push((k * t.powi(2)).exp());
    }
    cands.push(Expr::fun(crate::expr::Func::Sin, t.clone()) / t.clone());
    cands.push(Expr::fun(crate::expr::Func::Cos, t.clone()) / t.clone());
    let y1 = cands
        .into_iter()
        .find(|y| crate::algebra::is_zero(&lhs(y)))
        .or_else(|| polynomial_solution(&lhs, t))
        .ok_or("dsolve: this second-order equation has variable coefficients and no solution of a simple form (polynomial, powers of t or exponentials) to start reduction of order from")?;
    let p = simplify(&(&a[1] / &a[2]));
    let ip = integrate(&p, t).ok_or_else(|| format!("could not integrate {p}"))?;
    let w = simplify(&(ip.neg().exp() / y1.powi(2)));
    let iw = integrate(&w, t).ok_or_else(|| {
        format!("one solution is {y1}; the second is ({y1})·∫ {w} d{t}, which has no closed form here", y1 = basis_form(&y1))
    })?;
    // the smallest of a few equivalent forms
    let raw = &y1 * &iw;
    let forms = [simplify(&raw), simplify(&expand_poly(&raw)), crate::poly::factor(&cancel(&raw))];
    let y2 = log_sum_basis(&raw, t).unwrap_or_else(|| basis_form(forms.iter().min_by_key(|f| f.size()).unwrap()));
    combine(vec![y1, y2], &a[2], r, t, fresh)
}

/// A polynomial solution of the homogeneous equation, of degree at most 8 (Hermite,
/// Laguerre and Legendre-type equations), found by undetermined coefficients.
fn polynomial_solution(lhs: &dyn Fn(&Expr) -> Expr, t: &Expr) -> Option<Expr> {
    for d in 1..=8usize {
        let cs: Vec<Expr> = (0..d).map(|k| Expr::sym(&format!("\u{1}p{k}"))).collect();
        let y = Expr::add(cs.iter().enumerate().map(|(k, c)| c * &t.powi(k as i128)).collect::<Vec<_>>()) + t.powi(d as i128);
        let res = crate::algebra::numden(&cancel(&lhs(&y))).0;
        let Some(co) = crate::algebra::coeffs(&res, t) else { continue };
        let eqs: Vec<Expr> = co.iter().map(|c| Expr::equation(c.clone(), Expr::zero())).collect();
        if let Ok(sol) = crate::solve::solve_linear_system(&eqs, &cs) {
            let pairs: Vec<(Expr, Expr)> = cs.iter().cloned().zip(sol).collect();
            let zero: Vec<(Expr, Expr)> = cs.iter().map(|c| (c.clone(), Expr::zero())).collect();
            let cand = expand_poly(&subs_many(&subs_many(&y, &pairs), &zero));
            if crate::algebra::is_zero(&lhs(&cand)) {
                return Some(basis_form(&cand));
            }
        }
    }
    None
}

/// A basis function `Σ p_k·(±log u_k ± …) + r` with polynomial `p_k` and `r` in integer
/// coefficients (no overall constant: the constant of the solution absorbs it), logs with
/// equal or opposite coefficients grouped: `(3t² − 1)·(log(t − 1) − log(t + 1)) + 6t`
/// rather than one large rational expression.
fn log_sum_basis(e: &Expr, t: &Expr) -> Option<Expr> {
    use crate::num::Num;
    use crate::poly::UPoly;
    let mut logs: Vec<Expr> = Vec::new();
    collect_logs(&expand(e), t, &mut logs);
    if logs.is_empty() || logs.len() > 4 {
        return None;
    }
    let syms: Vec<Expr> = (0..logs.len()).map(|k| Expr::sym(&format!("\u{1}L{k}"))).collect();
    let pairs: Vec<(Expr, Expr)> = logs.iter().cloned().zip(syms.iter().cloned()).collect();
    let g = expand(&subs_many(e, &pairs));
    let zero: Vec<(Expr, Expr)> = syms.iter().map(|s| (s.clone(), Expr::zero())).collect();
    let poly = |c: &Expr| -> Option<UPoly> {
        let c = cancel(c);
        UPoly::from_expr(&expand(&c), t).filter(|u| u.is_exact())
    };
    let mut cs = Vec::new();
    for s in &syms {
        let c = crate::algebra::coeffs(&g, s).filter(|c| c.len() <= 2)?;
        cs.push(poly(&subs_many(c.get(1)?, &zero))?);
    }
    let rest = poly(&subs_many(&g, &zero))?;
    // one scale for everything: integer coefficients without a common factor
    let all: Vec<Num> = cs.iter().chain(std::iter::once(&rest)).flat_map(|u| u.0.clone()).filter(|c| !c.is_zero()).collect();
    let k = crate::num::content(&all).recip();
    let mut used = vec![false; logs.len()];
    let mut parts = Vec::new();
    for i in 0..logs.len() {
        if used[i] || cs[i].is_zero() {
            continue;
        }
        used[i] = true;
        let ci = cs[i].scale(k.clone());
        let (content, mut p) = ci.primitive();
        let negative = content.is_negative();
        let content = content.abs();
        let mut inner = vec![logs[i].clone()];
        for j in i + 1..logs.len() {
            if used[j] {
                continue;
            }
            if cs[j].add(&cs[i]).is_zero() {
                used[j] = true;
                inner.push(logs[j].neg());
            } else if cs[j].sub(&cs[i]).is_zero() {
                used[j] = true;
                inner.push(logs[j].clone());
            }
        }
        // a positive polynomial in front; the sign moves into the logs
        if negative {
            inner = inner.iter().map(|l| l.neg()).collect();
        }
        let mut f = Vec::new();
        if !content.is_one() {
            f.push(Expr::num(content));
        }
        if p.deg() > 0 || !p.lc().is_one() {
            if p.lc().is_negative() {
                p = p.scale(Num::MINUS_ONE);
                inner = inner.iter().map(|l| l.neg()).collect();
            }
            f.push(p.to_expr(t));
        }
        f.push(Expr::add(inner));
        parts.push(Expr::mul_raw(f));
    }
    parts.push(rest.scale(k).to_expr(t));
    Some(Expr::add(parts))
}

fn collect_logs(e: &Expr, t: &Expr, out: &mut Vec<Expr>) {
    if let Node::Fun(crate::expr::Func::Log, u) = e.node() {
        if !u.free_of(t) && !out.contains(e) {
            out.push(e.clone());
        }
        return;
    }
    for a in e.args() {
        collect_logs(&a, t, out);
    }
}

/// A basis function without numeric factors or an overall minus sign (the constant absorbs them).
fn basis_form(e: &Expr) -> Expr {
    let e = match e.node() {
        Node::Mul(v) if v[0].as_num().is_some() => Expr::mul(v[1..].to_vec()),
        _ => e.clone(),
    };
    if let Node::Add(v) = e.node() {
        // integer coefficients: t^2 - 1/2 → 2*t^2 - 1
        let mut den = Num::ONE;
        for x in v {
            den = den.lcm(x.split_coeff().0.denom());
        }
        let e = if !den.is_one() { expand_poly(&(Expr::num(den) * e.clone())) } else { e.clone() };
        if e.terms().iter().all(|x| x.is_negative_term()) {
            return e.neg();
        }
        return e;
    }
    e
}

/// First-order equations that are not linear: separable, homogeneous `y' = F(y/t)`,
/// Bernoulli `y' + P y = Q y^n`, and exact `M + N y' = 0` (with an integrating factor
/// depending on t or y alone). Exact equations that cannot be solved for y give an
/// implicit solution `F(t, y(t)) == C1`.
#[allow(clippy::type_complexity)]
fn first_order_nonlinear(g: &Expr, name: &str, y0: &Expr, y1: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    // every method needs exactly one constant: share it so failed attempts do not use up C1
    let c1 = fresh();
    let fresh = &mut || c1.clone();
    let mut last = String::new();
    if let Ok(rhs) = crate::solve::solve(g, y1) {
        for h in &rhs {
            let attempts: [&dyn Fn(&mut dyn FnMut() -> Expr) -> Result<General, String>; 3] =
                [&|f| separable(h, y0, t, f), &|f| homogeneous(h, name, y0, t, f), &|f| bernoulli(h, y0, t, f)];
            for at in attempts {
                match at(fresh) {
                    Ok(r) if rhs.len() == 1 => return Ok(r),
                    Ok(_) => {}
                    Err(m) => last = m,
                }
            }
        }
        if rhs.len() > 1 {
            // several branches y' = h_i: solve each as separable when possible
            let c = fresh();
            let mut out = Vec::new();
            for h in &rhs {
                if let Ok((v, _)) = separable(h, y0, t, fresh) {
                    out.extend(v);
                }
            }
            if !out.is_empty() {
                return Ok((out, vec![c]));
            }
        }
    }
    let m = match exact(g, name, y0, y1, t, fresh) {
        Ok(r) => return Ok(r),
        Err(m) => m,
    };
    // then Riccati with a particular solution, and y' = F(k·t + y)
    if let Ok(rhs) = crate::solve::solve(g, y1) {
        if let [h] = rhs.as_slice() {
            for at in [riccati(h, y0, t, fresh), linear_argument(h, name, y0, t, fresh)] {
                match at {
                    Ok(r) => return Ok(r),
                    Err(e) => last = e,
                }
            }
        }
    }
    Err(if last.is_empty() { m } else { format!("{last}; {m}") })
}

/// `y' = F(y/t)`: with `y = t v`, `t v' = F(v) - v` is separable.
fn homogeneous(h: &Expr, name: &str, y0: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let v = Expr::sym("\u{1}v");
    let f = simplify(&subs(h, y0, &(&v * t)));
    if !f.free_of(t) {
        return Err(format!("{h} is not a function of y/t alone"));
    }
    let d = simplify(&(&f - &v));
    if d.is_zero() {
        return Err("degenerate homogeneous equation".into());
    }
    let lhs = integrate(&simplify(&d.recip()), &v).ok_or_else(|| format!("could not integrate 1/({d})"))?;
    let c = fresh();
    let rhs = t.log() + c.clone();
    let vs = crate::solve::solve(&Expr::equation(lhs.clone(), rhs), &v).unwrap_or_default();
    if vs.is_empty() {
        // implicit: G(y/t) − log(t) == C1 (y' = y/(t + y): log(y) − t/y == C1)
        let yt = Expr::ufun(name, t.clone(), 0);
        // log(v) = log(y) − log(t), so the log(t) cancels
        let split = lhs.map(&mut |x: &Expr| match x.node() {
            Node::Fun(crate::expr::Func::Log, a) if *a == v => yt.log() - t.log(),
            _ => x.clone(),
        });
        let g = simplify(&(subs(&split, &v, &(yt.clone() / t.clone())) - t.log()));
        return Ok((vec![Expr::equation(g, c.clone())], vec![c]));
    }
    Ok((vs.iter().map(|s| simplify(&(s * t))).collect(), vec![c]))
}

/// `y' = F(k·t + y)` for a constant `k`: `u = k·t + y` has `u' = k + F(u)`, separable
/// (`y' = (y + t)²` → `y = tan(t + C1) − t`).
fn linear_argument(h: &Expr, name: &str, y0: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let hy = diff(h, y0);
    if hy.is_zero() {
        return Err("no linear argument".into());
    }
    let k = simplify(&(diff(h, t) / hy));
    if !k.is_constant() || k.is_zero() {
        return Err(format!("{h} is not a function of a linear combination of t and y"));
    }
    let u = Expr::sym("\u{1}u");
    let f = simplify(&subs(h, y0, &(&u - &(&k * t))));
    if !f.free_of(t) {
        return Err(format!("{h} is not a function of a linear combination of t and y"));
    }
    let g = simplify(&(k.clone() + f));
    if g.is_zero() {
        return Err("degenerate equation".into());
    }
    // ∫ du/(k + F(u)) = t + C1
    let lhs = integrate(&simplify(&g.recip()), &u).ok_or_else(|| format!("could not integrate 1/({g})"))?;
    let c = fresh();
    let us = crate::solve::solve(&Expr::equation(lhs.clone(), t + &c), &u).unwrap_or_default();
    if us.is_empty() {
        // implicit: G(k·t + y) − t == C1
        let yt = Expr::ufun(name, t.clone(), 0);
        let imp = simplify(&(subs(&lhs, &u, &(&k * t + yt)) - t.clone()));
        return Ok((vec![Expr::equation(imp, c.clone())], vec![c]));
    }
    Ok((us.iter().map(|s| simplify(&(s.clone() - &k * t))).collect(), vec![c]))
}

/// Riccati `y' = a(t) + b(t)·y + c(t)·y²` with a particular solution `α·tᵏ`
/// (`k = −2 … 2`, `α` a root of the leading coefficient of the residual): then
/// `y = y_p + 1/w` with `w' = −(b + 2·c·y_p)·w − c`, linear.
fn riccati(h: &Expr, y0: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let e = expand_poly(h);
    let cy = coeffs(&e, y0).filter(|c| c.len() == 3).ok_or("not a Riccati equation")?;
    if cy.iter().any(|c| !c.free_of(y0)) || cy[2].is_zero() || cy[0].is_zero() {
        return Err("not a Riccati equation".into());
    }
    let alpha = Expr::sym("\u{1}alpha");
    for k in [-1i128, 1, 0, 2, -2] {
        let yp = &alpha * &t.powi(k);
        let res = cancel(&(diff(&yp, t) - subs(&e, y0, &yp)));
        let (num, _) = numden(&res);
        let Some(ct) = coeffs(&expand_poly(&num), t) else { continue };
        let Some(lead) = ct.iter().rev().find(|c| !crate::algebra::is_zero(c)) else { continue };
        let Ok(roots) = crate::solve::solve(lead, &alpha) else { continue };
        for r in roots {
            if !r.is_constant() || r.contains(&Expr::i()) {
                continue;
            }
            let ypr = simplify(&subs(&yp, &alpha, &r));
            if !crate::algebra::is_zero(&cancel(&subs(&res, &alpha, &r))) || ypr.is_zero() {
                continue;
            }
            let b = simplify(&(cy[1].clone() + Expr::int(2) * &cy[2] * &ypr));
            let (ws, consts) = first_order_linear(&[b, Expr::one()], &cy[2], t, fresh)?;
            return Ok((ws.iter().map(|w| simplify(&(ypr.clone() + w.recip()))).collect(), consts));
        }
    }
    Err("a Riccati equation without a particular solution of the form a*t^k".into())
}

/// `y' = -P y + Q y^n`: `v = y^(1-n)` solves `v' + (1-n) P v = (1-n) Q`.
fn bernoulli(h: &Expr, y0: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let ex = expand_poly(h);
    let mut lin = Vec::new();
    let mut pw: Option<(Expr, Vec<Expr>)> = None;
    for term in ex.terms() {
        let mut k = Expr::zero();
        let mut rest = Vec::new();
        for f in term.factors() {
            let (b, e) = f.base_exp();
            if b == *y0 {
                k = k + e;
            } else if f.free_of(y0) {
                rest.push(f);
            } else {
                return Err("not a Bernoulli equation".into());
            }
        }
        if k.is_one() {
            lin.push(Expr::mul(rest));
        } else if k.is_zero() || !k.free_of(t) {
            return Err("not a Bernoulli equation".into());
        } else {
            match &mut pw {
                None => pw = Some((k, vec![Expr::mul(rest)])),
                Some((k0, v)) if *k0 == k => v.push(Expr::mul(rest)),
                _ => return Err("not a Bernoulli equation".into()),
            }
        }
    }
    let Some((n, q)) = pw else { return Err("not a Bernoulli equation".into()) };
    let p = Expr::add(lin).neg();
    let q = Expr::add(q);
    let m = Expr::one() - n.clone();
    // v' + m P v = m Q
    let (vs, consts) = first_order_linear(&[&m * &p, Expr::one()], &(&m * &q).neg(), t, fresh)?;
    Ok((vs.iter().map(|v| simplify(&Expr::pow(v.clone(), m.recip()))).collect(), consts))
}

/// `M(t, y) + N(t, y) y' = 0` with `∂M/∂y = ∂N/∂t` (after an integrating factor `μ(t)` or
/// `μ(y)` if needed): the solution is `F = C` with `F_t = M`, `F_y = N`.
fn exact(g: &Expr, name: &str, y0: &Expr, y1: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    // y' = M/N as N·y' − M = 0: the numerator over a common denominator
    let e = expand_poly(&numden(&cancel(g)).0);
    let nn = cancel(&diff(&e, y1));
    if !nn.free_of(y1) {
        return Err("the equation is not of the form M + N y' = 0".into());
    }
    let mut m = subs(&e, y1, &Expr::zero());
    let mut nn = nn;
    let gap = |m: &Expr, n: &Expr| simplify(&(diff(m, y0) - diff(n, t)));
    let d = gap(&m, &nn);
    if !d.is_zero() {
        let ft = simplify(&(&d / &nn));
        let fy = simplify(&(d.neg() / m.clone()));
        let mu = if ft.free_of(y0) {
            simplify(&integrate(&ft, t).ok_or("integrating factor")?.exp())
        } else if fy.free_of(t) {
            simplify(&integrate(&fy, y0).ok_or("integrating factor")?.exp())
        } else {
            return Err("the equation is not exact and has no integrating factor depending on t or y alone".into());
        };
        m = simplify(&(&m * &mu));
        nn = simplify(&(&nn * &mu));
        if !gap(&m, &nn).is_zero() {
            return Err("could not make the equation exact".into());
        }
    }
    let fm = integrate(&m, t).ok_or_else(|| format!("could not integrate {m}"))?;
    let hp = simplify(&(&nn - &diff(&fm, y0)));
    if !hp.free_of(t) {
        return Err("the equation is not exact".into());
    }
    let h = integrate(&hp, y0).ok_or_else(|| format!("could not integrate {hp}"))?;
    let f = simplify(&(fm + h));
    let c = fresh();
    let sols = crate::solve::solve(&Expr::equation(f.clone(), c.clone()), y0).unwrap_or_default();
    if !sols.is_empty() {
        return Ok((sols.iter().map(simplify).collect(), vec![c]));
    }
    // implicit: F(t, y(t)) == C1
    let yt = Expr::ufun(name, t.clone(), 0);
    Ok((vec![Expr::equation(subs(&f, y0, &yt), c.clone())], vec![c]))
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
    let mut pairs: Vec<(Expr, Expr)> = Vec::new();
    for (root, m) in roots {
        let parts = if root.contains(&Expr::i()) { crate::transform::re_im(&root) } else { None };
        // one of each conjugate pair: the one with positive imaginary part, or for a
        // symbolic one (`±i·a`) the first that comes
        if let Some((re, im)) = &parts {
            let conj = pairs.iter().any(|(r0, i0)| crate::algebra::is_zero(&(r0.clone() - re.clone())) && crate::algebra::is_zero(&(i0.clone() + im.clone())));
            match crate::eval::eval_const(im).map(|z| z.re) {
                Ok(v) if v < 0.0 => continue,
                Err(_) if conj => continue,
                _ => pairs.push((re.clone(), im.clone())),
            }
        }
        for j in 0..m {
            let tj = t.powi(j as i128);
            match &parts {
                Some((re, im)) => {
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

/// `y' = h` with `h = f(t)·g(y)`.
fn separable(h: &Expr, y0: &Expr, t: &Expr, fresh: &mut dyn FnMut() -> Expr) -> Result<General, String> {
    let (ft, gy) = split_product(h, t, y0).ok_or_else(|| format!("y' = {h} is not separable"))?;
    let c = fresh();
    let mut out = Vec::new();
    {
        // ∫ dy/g(y) = ∫ f dt + C
        let lhs = integrate(&simplify(&gy.recip()), y0).ok_or_else(|| format!("could not integrate 1/({gy})"))?;
        let rhs = integrate(&ft, t).ok_or_else(|| format!("could not integrate {ft}"))? + c.clone();
        let sols = crate::solve::solve(&Expr::equation(lhs.clone(), rhs.clone()), y0).unwrap_or_default();
        if sols.is_empty() {
            return Err(format!("found the implicit solution {} = {}, but could not solve it for y", lhs, rhs).replace('\u{1}', ""));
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
        if let Node::Eq(l, r) = y.node() {
            // implicit solution F(t, y(t)) == C: F(t0, v) == C
            if k != 0 {
                return Err(format!("the condition {c} needs an explicit solution"));
            }
            let f = subs(&subs(&(l - r), &Expr::ufun(fname, t.clone(), 0), val), t, t0);
            eqs.push(Expr::equation(f, Expr::zero()));
            continue;
        }
        let v = subs(&diff_n(y, t, k as usize), t, t0);
        eqs.push(Expr::equation(v, val.clone()));
    }
    let used: Vec<Expr> = consts.iter().filter(|c| eqs.iter().any(|e| e.contains(c))).cloned().collect();
    let free: Vec<Expr> = used.iter().take(eqs.len()).cloned().collect();
    // a boundary-value problem: conditions at two or more points
    let mut points: Vec<Expr> = Vec::new();
    for c in conds {
        if let Node::Eq(l, r) = c.node() {
            for side in [l, r] {
                if let Node::Ufun(_, a, _) = side.node() {
                    if !points.contains(a) {
                        points.push(a.clone());
                    }
                }
            }
        }
    }
    let shown = conds.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ");
    let kind = if points.len() > 1 { "boundary conditions" } else { "conditions" };
    let mut results: Vec<Vec<Expr>> = Vec::new();
    match crate::solve::solve_linear_system(&eqs, &free) {
        Err(e) if e.contains("inconsistent") && !free.is_empty() => {
            return Err(if points.len() > 1 {
                format!("no solution satisfies the boundary conditions {shown}: the boundary-value problem has no solution (the points may be at an eigenvalue of the equation)")
            } else {
                format!("no solution satisfies the conditions {shown}: they contradict each other")
            });
        }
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
    // as many conditions as constants, yet a constant survives: infinitely many solutions
    let present: Vec<&Expr> = consts.iter().filter(|c| sols.iter().any(|(_, y)| y.contains(c))).collect();
    if conds.len() >= present.len() {
        for r in &results {
            if let Some(c) = present.iter().find(|c| r.iter().any(|y: &Expr| y.contains(c))) {
                let fam = r.iter().map(|y| y.to_string()).collect::<Vec<_>>().join(", ");
                return Err(format!("the {kind} {shown} do not determine a unique solution: {fam} solves the problem for every value of {c}"));
            }
        }
    }
    // drop candidates that violate a condition (e.g. the wrong branch of a square root)
    results.retain(|r: &Vec<Expr>| {
        conds.iter().all(|c| {
            let Node::Eq(l, rv) = c.node() else { return true };
            let (Node::Ufun(f, a, k), v) = (l.node(), rv) else { return true };
            let Some(i) = sols.iter().position(|(n, _)| **n == **f) else { return true };
            if matches!(r[i].node(), Node::Eq(..)) {
                return true;
            }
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
        if crate::algebra::is_zero(&g) {
            return;
        }
        // numerically, with C_k = k and a few values of t inside (0, 1)
        let consts: Vec<(Expr, Expr)> = (1..=4).map(|k| (Expr::sym(&format!("C{k}")), Expr::int(k))).collect();
        let g = crate::algebra::subs_many(&g, &consts);
        for v in [Expr::rat(3, 10), Expr::rat(1, 2), Expr::rat(7, 10)] {
            let z = crate::eval::eval_const(&subs(&g, &t(), &v)).unwrap();
            assert!(z.re.abs() < 1e-8 && z.im.abs() < 1e-8, "{sol} does not solve {eq}: residual {z:?} at t = {v}");
        }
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
    fn variable_coefficients() {
        let tt = t();
        // Cauchy–Euler: t^2 y'' - 2 t y' + 2 y = 0  →  C1 t + C2 t^2
        let eq = Expr::equation(tt.powi(2) * y(2) - Expr::int(2) * tt.clone() * y(1) + Expr::int(2) * y(0), Expr::zero());
        assert_eq!(one(eq.clone(), &[]), "C2*t^2 + C1*t");
        // with a repeated root and forcing: t^2 y'' + t y' = t  (λ² = 0 → 1, log t)
        let eq = Expr::equation(tt.powi(2) * y(2) + tt.clone() * y(1), tt.clone());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // complex indicial roots: t^2 y'' + t y' + y = 0
        let eq = Expr::equation(tt.powi(2) * y(2) + tt.clone() * y(1) + y(0), Expr::zero());
        assert_eq!(one(eq, &[]), "C1*cos(log(t)) + C2*sin(log(t))");
        // reduction of order: t y'' - (t + 1) y' + y = 0 has y1 = t + 1? (y1 = e^t works)
        let eq = Expr::equation(tt.clone() * y(2) - (tt.clone() + Expr::one()) * y(1) + y(0), Expr::zero());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
    }

    #[test]
    fn boundary_values() {
        let pi = Expr::constant(crate::expr::Const::Pi);
        let at_e = |p: Expr, k: u32| Expr::ufun("y", p, k);
        let osc = Expr::equation(y(2) + y(0), Expr::zero());
        // y'' + y = 0, y(0) = 0, y(pi/2) = 1
        let c = [Expr::equation(at(0, 0), Expr::zero()), Expr::equation(at_e(&pi / &Expr::int(2), 0), Expr::one())];
        assert_eq!(one(osc.clone(), &c), "sin(t)");
        // derivative condition at the far end
        let eq = Expr::equation(y(2), Expr::int(6) * t());
        let c = [Expr::equation(at(0, 0), Expr::one()), Expr::equation(at(1, 1), Expr::zero())];
        assert_eq!(one(eq, &c), "t^3 - 3*t + 1");
        // at an eigenvalue: no solution, or infinitely many
        let c = [Expr::equation(at(0, 0), Expr::zero()), Expr::equation(at_e(pi.clone(), 0), Expr::one())];
        assert!(dsolve(std::slice::from_ref(&osc), &c).unwrap_err().contains("no solution"));
        let c = [Expr::equation(at(0, 0), Expr::zero()), Expr::equation(at_e(pi, 0), Expr::zero())];
        assert!(dsolve(std::slice::from_ref(&osc), &c).unwrap_err().contains("unique"));
    }

    #[test]
    fn reducible_and_polynomial() {
        let tt = t();
        // y missing: t y'' + y' = 0 → C2 log t + C1
        let eq = Expr::equation(tt.clone() * y(2) + y(1), Expr::zero());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // nonlinear, y missing: y'' = y'^2
        let eq = Expr::equation(y(2), y(1).powi(2));
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // Legendre, n = 2: polynomial first solution 3t^2 - 1
        let eq = Expr::equation((Expr::one() - tt.powi(2)) * y(2) - Expr::int(2) * tt.clone() * y(1) + Expr::int(6) * y(0), Expr::zero());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        assert_eq!(r[0].values[0].to_string(), "C2*((3*t^2 - 1)*(log(t - 1) - log(t + 1)) + 6*t) + C1*(3*t^2 - 1)");
        check(&eq, &r[0].values[0]);
    }

    #[test]
    fn nonlinear_first_order() {
        let tt = t();
        // Bernoulli: y' + y = y^2
        let eq = Expr::equation(y(1) + y(0), y(0).powi(2));
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // homogeneous: y' = (t + y)/t
        let eq = Expr::equation(y(1), (tt.clone() + y(0)) / tt.clone());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        check(&eq, &r[0].values[0]);
        // exact: 2 t y + (t^2 + 3 y^2) y' = 0, implicit: t^2 y + y^3 == C1
        let eq = Expr::equation(Expr::int(2) * tt.clone() * y(0) + (tt.powi(2) + Expr::int(3) * y(0).powi(2)) * y(1), Expr::zero());
        let r = dsolve(std::slice::from_ref(&eq), &[]).unwrap();
        let s = r[0].values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ; ");
        assert!(s.contains("C1"), "{s}");
        // exact with a condition
        let eq2 = Expr::equation(Expr::int(2) * tt.clone() * y(0) + tt.powi(2) * y(1), Expr::zero());
        assert_eq!(one(eq2, &[Expr::equation(at(1, 0), Expr::int(3))]), "3/t^2");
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
