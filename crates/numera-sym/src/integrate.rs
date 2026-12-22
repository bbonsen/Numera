//! Integration methods beyond the table in [`crate::calculus`]: a "Risch-lite" set of
//! heuristics, each of which either finds an antiderivative or gives up.
//!
//! * `∫ f(x)·δ(u)` and `∫ f(x)·θ(u)` by the sifting property;
//! * exponentials times sin/cos, by complex exponentials;
//! * products and powers of sin/cos, by product-to-sum formulas; `tan²`, `sec²`, `csc²`;
//! * rational functions of `e^(kx)`, by `u = e^(gx)`;
//! * `p(x)·e^(q(x))`, by the ansatz `r(x)·e^q` (the polynomial case of the Risch
//!   algorithm), with `erf` for the Gaussian remainder when `q` is quadratic;
//! * integration by parts for powers of `log` and inverse trigonometric functions;
//! * `(αx + β)·Q^(k/2)` for a quadratic `Q` (`asin`, `log`, `sqrt`);
//! * rational functions with symbolic or irrational coefficients, by partial fractions over
//!   the exact roots of the denominator (logs and atans).

use crate::algebra::{cancel, coeffs, expand_poly, numden, simplify, subs};
use crate::calculus::{diff, diff_n, integrate_depth};
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use crate::poly::UPoly;

/// Try each method in turn.
pub(crate) fn heuristics(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    exp_trig(g, x, depth)
        .or_else(|| trig_products(g, x, depth))
        .or_else(|| exp_substitution(g, x, depth))
        .or_else(|| exp_polynomial(g, x))
        .or_else(|| exp_rational(g, x))
        .or_else(|| parts(g, x, depth))
        .or_else(|| quadratic_root(g, x))
        .or_else(|| rational_roots(g, x))
        .or_else(|| sqrt_substitution(g, x, depth))
        .or_else(|| log_substitution(g, x, depth))
        .or_else(|| polynomial_parts(g, x, depth))
        .or_else(|| hyperbolic_to_exp(g, x, depth))
        .or_else(|| weierstrass(g, x, depth))
}

/// `x = u²` when `x` appears with half-integer powers: `∫ e^(−x)/√x dx = √π·erf(√x)`.
fn sqrt_substitution(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let half = |r: &Expr| r.as_num().is_some_and(|n| !n.is_integer() && n.mul(Num::int(2)).is_integer());
    // c·x with c free of x
    let scaled = |b: &Expr| -> Option<Expr> {
        if b == x {
            return Some(Expr::one());
        }
        let c = cancel(&(b / x));
        c.free_of(x).then_some(c)
    };
    let mut found = false;
    g.map(&mut |n| {
        if matches!(n.node(), Node::Pow(b, r) if half(r) && scaled(b).is_some()) {
            found = true;
        }
        n.clone()
    });
    if !found {
        return None;
    }
    let u = Expr::sym("\u{1}u");
    // top down, so that x^(1/2) is seen before its x
    fn rep(e: &Expr, x: &Expr, u: &Expr, half: &dyn Fn(&Expr) -> bool, scaled: &dyn Fn(&Expr) -> Option<Expr>) -> Expr {
        match e.node() {
            Node::Pow(b, r) if half(r) && scaled(b).is_some() => {
                Expr::pow(scaled(b).unwrap(), r.clone()) * Expr::pow(u.clone(), Expr::num(r.as_num().unwrap().mul(Num::int(2))))
            }
            _ if e == x => u.powi(2),
            _ => {
                let a = e.args();
                if a.is_empty() {
                    e.clone()
                } else {
                    e.with_args(a.iter().map(|c| rep(c, x, u, half, scaled)).collect())
                }
            }
        }
    }
    let h = rep(g, x, &u, &half, &scaled);
    if !h.free_of(x) {
        return None;
    }
    let r = integrate_depth(&(Expr::int(2) * u.clone() * h), &u, depth + 1)?;
    Some(subs(&r, &u, &x.sqrt()))
}

/// Methods that must run before substitution (which would find worse forms).
pub(crate) fn early(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    sifting(g, x, depth).or_else(|| trig_special(g, x))
}

/// `u = a·x + b` with `a`, `b` free of `x`: `(a, b)`.
fn linear(u: &Expr, x: &Expr) -> Option<(Expr, Expr)> {
    let c = coeffs(u, x)?;
    (c.len() == 2).then(|| (c[1].clone(), c[0].clone()))
}

fn split(g: &Expr, pick: impl Fn(&Expr) -> bool) -> Option<(Expr, Expr)> {
    let fs = g.factors();
    let i = fs.iter().position(&pick)?;
    let rest = Expr::mul(fs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, f)| f.clone()).collect());
    Some((fs[i].clone(), rest))
}

// ------------------------------------------------------------------ δ and θ

/// `∫ f·δ(ax + b) = f(r)·θ(ax + b)/a` and `∫ f·θ(u) = (F(x) − F(r))·θ(u)` with `r = −b/a`;
/// `∫ c·δ^(k)(u) = c·δ^(k−1)(u)/a`.
fn sifting(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    if let Some((d, f)) = split(g, |h| matches!(h.node(), Node::Ufun(n, u, _) if &**n == "dirac" && !u.free_of(x))) {
        let Node::Ufun(_, u, k) = d.node() else { unreachable!() };
        let (a, _) = linear(u, x)?;
        if !f.free_of(x) {
            return None;
        }
        let lower = if *k == 1 { Expr::fun(Func::Dirac, u.clone()) } else { Expr::ufun("dirac", u.clone(), k - 1) };
        return Some(f * lower / a);
    }
    let (h, f) = split(g, |h| matches!(h.node(), Node::Fun(Func::Dirac | Func::Heaviside, u) if !u.free_of(x)))?;
    if f.free_of(x) {
        return None; // the table does these
    }
    let Node::Fun(kind, u) = h.node() else { unreachable!() };
    let (a, b) = linear(u, x)?;
    let r = simplify(&(b.neg() / a.clone()));
    let step = Expr::fun(Func::Heaviside, u.clone());
    if *kind == Func::Dirac {
        return Some(simplify(&subs(&f, x, &r)) * step / a);
    }
    let big_f = integrate_depth(&f, x, depth + 1)?;
    Some(simplify(&(big_f.clone() - subs(&big_f, x, &r))) * step)
}

// ------------------------------------------------------------------ trigonometric

/// `tan(u)²`, `1/cos(u)²`, `1/sin(u)²` and `1/(cos u · sin u)` of a linear `u`.
fn trig_special(g: &Expr, x: &Expr) -> Option<Expr> {
    let Node::Pow(b, n) = g.node() else { return None };
    let Node::Fun(f, u) = b.node() else { return None };
    let (a, _) = linear(u, x)?;
    let tan = Expr::fun(Func::Tan, u.clone());
    let k = n.as_num()?.as_integer()?;
    match (f, k) {
        (Func::Tan, 2) => Some(tan / a - x.clone()),
        (Func::Cos, -2) => Some(tan / a),
        (Func::Sin, -2) => Some((Expr::fun(Func::Cos, u.clone()) / Expr::fun(Func::Sin, u.clone())).neg() / a),
        (Func::Cosh, -2) => Some(Expr::fun(Func::Tanh, u.clone()) / a),
        (Func::Sinh, -2) => Some((Expr::fun(Func::Cosh, u.clone()) / Expr::fun(Func::Sinh, u.clone())).neg() / a),
        (Func::Tanh, 2) => Some(x.clone() - Expr::fun(Func::Tanh, u.clone()) / a),
        _ => None,
    }
}

fn trig_of_linear(f: &Expr, x: &Expr) -> bool {
    matches!(f.node(), Node::Fun(Func::Sin | Func::Cos, u) if !u.free_of(x) && linear(u, x).is_some())
}

/// `p(x)·e^(ax)·sin(bx)`: write sin and cos as complex exponentials, integrate, and take
/// the result back to real form.
fn exp_trig(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let fs = g.factors();
    let has_exp = fs.iter().any(|f| matches!(f.node(), Node::Pow(b, p) if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x)));
    let has_trig = fs.iter().any(|f| trig_of_linear(&f.base_exp().0, x));
    if !has_exp || !has_trig {
        return None;
    }
    let i = Expr::i();
    let h = g.map(&mut |e: &Expr| match e.node() {
        Node::Fun(Func::Sin, u) if !u.free_of(x) => ((&i * u).exp() - (i.neg() * u.clone()).exp()) / (Expr::int(2) * i.clone()),
        Node::Fun(Func::Cos, u) if !u.free_of(x) => ((&i * u).exp() + (i.neg() * u.clone()).exp()) / Expr::int(2),
        _ => e.clone(),
    });
    let mut out = Vec::new();
    for term in expand_poly(&h).terms() {
        out.push(integrate_depth(&term, x, depth + 1)?);
    }
    let r = crate::transform::realify(&Expr::add(out));
    if r.contains(&i) {
        return None;
    }
    Some(simplify(&r))
}

/// Products and powers of sin/cos (and sinh/cosh) of linear arguments: product-to-sum.
fn trig_products(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let count: i128 = g
        .factors()
        .iter()
        .map(|f| {
            let (b, k) = f.base_exp();
            let hyper = matches!(b.node(), Node::Fun(Func::Sinh | Func::Cosh, u) if linear(u, x).is_some());
            if trig_of_linear(&b, x) || hyper {
                k.as_num().and_then(|n| n.as_integer()).filter(|&k| k > 0).unwrap_or(0)
            } else {
                0
            }
        })
        .sum();
    if count < 2 {
        return None;
    }
    let terms = crate::transform::linear_terms(g, x);
    let sum = Expr::add(terms.clone());
    if sum == *g {
        return None;
    }
    let mut out = Vec::new();
    for t in terms {
        out.push(integrate_depth(&t, x, depth + 1)?);
    }
    Some(Expr::add(out))
}

// ------------------------------------------------------------------ exponentials

/// A rational function of `e^(k_i x)` (rational `k_i`): `u = e^(gx)`, `g = gcd(k_i)`.
fn exp_substitution(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let mut ks: Vec<Num> = Vec::new();
    let mut ok = true;
    collect_exp(g, x, &mut ks, &mut ok);
    if !ok || ks.is_empty() {
        return None;
    }
    let g0 = if ks.iter().all(|k| k.is_zero()) { Num::ZERO } else { crate::num::content(&ks) };
    let u = Expr::sym("\u{1}U");
    let h = replace_exp(g, x, &u, g0.clone())?;
    if !h.free_of(x) {
        return None;
    }
    let h = cancel(&(h / (Expr::num(g0.clone()) * u.clone())));
    let r = integrate_depth(&h, &u, depth + 1)?;
    Some(simplify(&subs(&r, &u, &(Expr::num(g0) * x.clone()).exp())))
}

fn collect_exp(e: &Expr, x: &Expr, ks: &mut Vec<Num>, ok: &mut bool) {
    if let Node::Pow(b, p) = e.node() {
        if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x) {
            match linear(p, x).and_then(|(a, _)| a.as_num()).filter(|a| a.is_exact()) {
                Some(a) => ks.push(a),
                None => *ok = false,
            }
            return;
        }
    }
    if let Node::Fun(Func::Sinh | Func::Cosh | Func::Tanh, _) = e.node() {
        *ok = false; // rewritten elsewhere
    }
    for c in e.args() {
        collect_exp(&c, x, ks, ok);
    }
}

fn replace_exp(e: &Expr, x: &Expr, u: &Expr, g0: Num) -> Option<Expr> {
    if let Node::Pow(b, p) = e.node() {
        if matches!(b.node(), Node::Const(Const::E)) && !p.free_of(x) {
            let (a, c) = linear(p, x)?;
            return Some(c.exp() * Expr::pow(u.clone(), Expr::num(a.as_num()?.div(g0))));
        }
    }
    let a = e.args();
    if a.is_empty() {
        return Some(e.clone());
    }
    let mut out = Vec::new();
    for c in a {
        out.push(replace_exp(&c, x, u, g0.clone())?);
    }
    Some(e.with_args(out))
}

/// `∫ p(x)·e^(q(x))` for polynomials `p` and `q` (deg q ≥ 2): `r' + q'·r = p` has a
/// polynomial solution `r`, or (deg q = 2) leaves a constant times the Gaussian integral.
fn exp_polynomial(g: &Expr, x: &Expr) -> Option<Expr> {
    let (h, p) = split(g, |h| matches!(h.node(), Node::Pow(b, q) if matches!(b.node(), Node::Const(Const::E)) && coeffs(q, x).is_some_and(|c| c.len() >= 3)))?;
    let Node::Pow(_, q) = h.node() else { unreachable!() };
    let pc = coeffs(&p, x)?;
    let qc = coeffs(q, x)?;
    let n = pc.len() - 1;
    let d = qc.len() - 1;
    let dq = diff(q, x);
    let gaussian = d == 2;
    if n + 1 < d && !gaussian {
        return None;
    }
    let m = (n + 2).checked_sub(d); // deg r = n − (d − 1): this many coefficients
    let rs: Vec<Expr> = (0..m.unwrap_or(0)).map(|k| Expr::sym(&format!("\u{1}r{k}"))).collect();
    let r = Expr::add(rs.iter().enumerate().map(|(k, c)| c * &x.powi(k as i128)).collect());
    let c0 = Expr::sym("\u{1}r_c");
    let mut vars = rs.clone();
    let mut resid = diff(&r, x) + dq * r.clone() - p.clone();
    if gaussian {
        resid = resid + c0.clone();
        vars.push(c0.clone());
    }
    let rc = coeffs(&resid, x)?;
    let eqs: Vec<Expr> = rc.iter().map(|c| Expr::equation(c.clone(), Expr::zero())).collect();
    let sol = if vars.is_empty() { vec![] } else { crate::solve::solve_linear_system(&eqs, &vars).ok()? };
    let pairs: Vec<(Expr, Expr)> = vars.iter().cloned().zip(sol).collect();
    let fill = |e: &Expr| pairs.iter().fold(e.clone(), |acc, (v, s)| subs(&acc, v, s));
    if !vars.is_empty() && !simplify(&fill(&resid)).is_zero() {
        return None;
    }
    let mut out = simplify(&fill(&r)) * h.clone();
    if gaussian {
        let c = simplify(&fill(&c0));
        if !c.is_zero() {
            out = out + c * gaussian_integral(&qc, x)?;
        }
    }
    Some(out)
}

/// `∫ e^(αx² + βx + γ) dx` for `α < 0` (or of unknown sign): `erf`.
fn gaussian_integral(qc: &[Expr], x: &Expr) -> Option<Expr> {
    let (g, b, a) = (&qc[0], &qc[1], &qc[2]);
    if a.as_num().is_some_and(|n| n.is_positive()) || crate::assume::range(a).is_some_and(|r| r.is_pos()) {
        return None; // erfi: not elementary and not available
    }
    let s = simplify(&a.neg().sqrt());
    let shift = simplify(&(b / &(Expr::int(2) * a.clone())));
    let k = simplify(&(g - &(b.powi(2) / (Expr::int(4) * a.clone()))));
    Some(Expr::pi().sqrt() / (Expr::int(2) * s.clone()) * k.exp() * Expr::fun(Func::Erf, s * (x + &shift)))
}

/// `∫ R(x)·e^(q(x))` for a rational function `R` (with a nonconstant denominator) and a
/// polynomial `q`: the rational Risch differential equation `y' + q'·y = R`.
fn exp_rational(g: &Expr, x: &Expr) -> Option<Expr> {
    let (h, r) = split(g, |h| matches!(h.node(), Node::Pow(b, q) if matches!(b.node(), Node::Const(Const::E)) && coeffs(q, x).is_some_and(|c| c.len() >= 2)))?;
    let Node::Pow(_, q) = h.node() else { unreachable!() };
    if !r.factors().iter().all(|f| f.free_of(x) || coeffs(f, x).is_some() || matches!(f.node(), Node::Pow(b, k) if coeffs(b, x).is_some() && k.is_integer())) {
        return None;
    }
    rde_rational(&r, q, x)?.map(|y| y * h)
}

/// The rational solution `y` of `y' + q'·y = R` for a polynomial `q` (degree ≥ 1) and a
/// rational function `R` with exact coefficients in its denominator. `Some(None)` when there
/// is none, which proves `∫ R·e^q` is not elementary (Risch); `None` when this cannot tell.
///
/// A pole of order `m` of `R` is a pole of order `m − 1` of `y`, so `y = N/E` with
/// `E = gcd(D, D')`; `q'·y` dominates at infinity, which fixes `deg N`.
pub(crate) fn rde_rational(r: &Expr, q: &Expr, x: &Expr) -> Option<Option<Expr>> {
    let (a, d) = numden(&cancel(r));
    let ac = coeffs(&expand_poly(&a), x)?;
    let pd = UPoly::from_expr(&expand_poly(&d), x)?;
    if !pd.is_exact() || pd.deg() == 0 {
        return None;
    }
    let dq = coeffs(q, x)?.len() - 1;
    if dq == 0 || ac.iter().all(|c| c.is_zero()) {
        return None;
    }
    let pe = pd.gcd(&pd.deriv());
    let deg_n = (ac.len() - 1) as i64 - pd.deg() as i64 + pe.deg() as i64 - (dq as i64 - 1);
    if deg_n < 0 {
        return Some(None);
    }
    let (de, ee) = (pd.to_expr(x), pe.to_expr(x));
    let d_over_e = pd.divrem(&pe).0.to_expr(x);
    let ns: Vec<Expr> = (0..=deg_n).map(|j| Expr::sym(&format!("\u{1}y{j}"))).collect();
    let nn = Expr::add(ns.iter().enumerate().map(|(j, c)| c * &x.powi(j as i128)).collect());
    // (N'E − NE')·D/E + q'·N·D = A·E, with A/D scaled to the monic D
    let scale = d.clone() / de.clone();
    let a = cancel(&(a / scale));
    let resid = (diff(&nn, x) * ee.clone() - &nn * &diff(&ee, x)) * d_over_e + diff(q, x) * nn.clone() * de - a * ee.clone();
    let eqs: Vec<Expr> = coeffs(&expand_poly(&resid), x)?.into_iter().map(|c| Expr::equation(c, Expr::zero())).collect();
    let Ok(sol) = crate::solve::solve_linear_system(&eqs, &ns) else { return Some(None) };
    let fill = |e: &Expr| ns.iter().zip(&sol).fold(e.clone(), |acc, (v, s)| subs(&acc, v, s));
    if !simplify(&expand_poly(&fill(&resid))).is_zero() {
        return Some(None);
    }
    Some(Some(simplify(&cancel(&(fill(&nn) / ee)))))
}

// ------------------------------------------------------------------ substitutions

/// A function of `log(x)` and powers of `x`: `x = e^u`, `dx = e^u du`
/// (`∫ sin(log x) dx = x·(sin(log x) − cos(log x))/2`).
fn log_substitution(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let lx = x.log();
    let mut has_log = false;
    g.map(&mut |n: &Expr| {
        has_log |= *n == lx;
        n.clone()
    });
    if !has_log {
        return None;
    }
    let u = Expr::sym("\u{1}lu");
    let gu = subs(&subs(g, &lx, &u), x, &u.exp()) * u.exp();
    let gu = simplify(&gu);
    if !gu.free_of(x) || gu.factors().iter().any(|f| matches!(f.node(), Node::Fun(Func::Log, _))) {
        return None;
    }
    let r = integrate_depth(&gu, &u, depth + 1)?;
    Some(simplify(&subs(&r, &u, &lx)))
}

/// A rational function of `sin(u)` and `cos(u)` for one linear `u = a·x + b`: `t = tan(u/2)`,
/// `sin u = 2t/(1 + t²)`, `cos u = (1 − t²)/(1 + t²)`, `dx = 2 dt/(a(1 + t²))`. The result
/// jumps where `tan(u/2)` has poles; definite integrals add those jumps back.
fn weierstrass(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let mut arg: Option<Expr> = None;
    let mut ok = true;
    g.map(&mut |n: &Expr| {
        if let Node::Fun(Func::Sin | Func::Cos | Func::Tan, u) = n.node() {
            if !u.free_of(x) {
                match &arg {
                    None => arg = Some(u.clone()),
                    Some(v) if v == u => {}
                    _ => ok = false,
                }
            }
        }
        n.clone()
    });
    let u = arg.filter(|_| ok)?;
    let (a, _) = linear(&u, x)?;
    let t = Expr::sym("\u{1}wt");
    let den = Expr::one() + t.powi(2);
    let (sn, cs) = (Expr::int(2) * t.clone() / den.clone(), (Expr::one() - t.powi(2)) / den.clone());
    let gt = g.map(&mut |n: &Expr| match n.node() {
        Node::Fun(Func::Sin, v) if *v == u => sn.clone(),
        Node::Fun(Func::Cos, v) if *v == u => cs.clone(),
        Node::Fun(Func::Tan, v) if *v == u => sn.clone() / cs.clone(),
        _ => n.clone(),
    });
    if !gt.free_of(x) {
        return None;
    }
    let gt = cancel(&(gt * Expr::int(2) / (a * den)));
    let r = integrate_depth(&gt, &t, depth + 1)?;
    // atan(t) = u/2 up to a constant on each piece
    let half = &u / &Expr::int(2);
    let r = r.map(&mut |n: &Expr| match n.node() {
        Node::Fun(Func::Atan, v) if *v == t => half.clone(),
        _ => n.clone(),
    });
    Some(simplify(&subs(&r, &t, &Expr::fun(Func::Tan, half.clone()))))
}

/// `sinh`, `cosh` and `tanh` written with exponentials.
fn hyperbolic_to_exp(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let mut found = false;
    let h = g.map(&mut |n: &Expr| match n.node() {
        Node::Fun(f @ (Func::Sinh | Func::Cosh | Func::Tanh), u) if !u.free_of(x) => {
            found = true;
            let (p, m) = (u.exp(), u.neg().exp());
            match f {
                Func::Sinh => (p - m) / Expr::int(2),
                Func::Cosh => (p + m) / Expr::int(2),
                _ => (p.clone() - m.clone()) / (p + m),
            }
        }
        _ => n.clone(),
    });
    if !found {
        return None;
    }
    let r = integrate_depth(&cancel(&h), x, depth + 1)?;
    Some(simplify(&r))
}

/// `∫ p·h = p·H − ∫ p'·H` for a polynomial `p` and a factor `h` with a known integral `H`
/// (`∫ x/cosh(x)² = x·tanh(x) − log(cosh(x))`). The degree of `p` drops each time.
fn polynomial_parts(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let (mut p, mut h) = (Vec::new(), Vec::new());
    for f in g.factors() {
        if coeffs(&f, x).is_some_and(|c| c.len() >= 2) {
            p.push(f)
        } else {
            h.push(f)
        }
    }
    if p.is_empty() || h.is_empty() || depth > 4 {
        return None;
    }
    let (p, h) = (Expr::mul(p), Expr::mul(h));
    let big_h = integrate_depth(&h, x, depth + 1)?;
    let rest = integrate_depth(&(diff(&p, x) * big_h.clone()), x, depth + 1)?;
    Some(p * big_h - rest)
}

/// `(P·h, P·h')` for `∫ p·h = P·h − ∫ P·h'` with `h` a log or inverse trigonometric
/// kernel: the integral split by parts, its remainder left for the caller to combine with
/// other terms (`∫ e^x·log(x) + e^x/x = e^x·log(x)`).
pub(crate) fn parts_split(g: &Expr, x: &Expr, depth: usize) -> Option<(Expr, Expr)> {
    let (h, p) = split(g, parts_kernel(x))?;
    let big_p = integrate_depth(&p, x, depth + 1)?;
    let rest = cancel(&(big_p.clone() * diff(&h, x)));
    Some((big_p * h, rest))
}

fn parts_kernel(x: &Expr) -> impl Fn(&Expr) -> bool + '_ {
    move |h: &Expr| match h.node() {
        Node::Fun(Func::Log | Func::Atan | Func::Asin | Func::Acos | Func::Erf, u) => !u.free_of(x),
        Node::Pow(b, k) => {
            matches!(b.node(), Node::Fun(Func::Log, u) if !u.free_of(x)) && k.as_num().is_some_and(|k| k.is_integer() && k.is_positive())
        }
        _ => false,
    }
}

// ------------------------------------------------------------------ by parts

/// `∫ p·h = P·h − ∫ P·h'` for `h` a power of `log(u)` or an inverse trigonometric function,
/// and `p` anything that integrates (including 1).
fn parts(g: &Expr, x: &Expr, depth: usize) -> Option<Expr> {
    let kernel = parts_kernel(x);
    let (h, p) = split(g, &kernel)?;
    if p.factors().iter().any(&kernel) {
        return None;
    }
    let big_p = integrate_depth(&p, x, depth + 1)?;
    let rest = cancel(&(big_p.clone() * diff(&h, x)));
    let ir = integrate_depth(&rest, x, depth + 1)?;
    Some(big_p * h - ir)
}

// ------------------------------------------------------------------ square roots of quadratics

/// `(αx + β)·Q^k` with `Q = ax² + bx + c` and `k ∈ {−1/2, 1/2, −3/2}`.
fn quadratic_root(g: &Expr, x: &Expr) -> Option<Expr> {
    let (h, lin) = split(g, |h| {
        matches!(h.node(), Node::Pow(q, k) if k.as_num().is_some_and(|k| k.denom() == Num::int(2)) && coeffs(q, x).is_some_and(|c| c.len() == 3))
    })?;
    let Node::Pow(q, k) = h.node() else { unreachable!() };
    let k = k.as_num()?;
    let lc = coeffs(&lin, x)?;
    if lc.len() > 2 {
        return polynomial_root(q, k, &lin, x);
    }
    let (beta, alpha) = (lc[0].clone(), lc.get(1).cloned().unwrap_or_else(Expr::zero));
    let qc = coeffs(q, x)?;
    let (c, b, a) = (&qc[0], &qc[1], &qc[2]);
    // αx + β = (α/2a)·Q' + (β − αb/2a)
    let k1 = k.add(Num::ONE);
    let mut out = Vec::new();
    if !alpha.is_zero() {
        out.push(&alpha / &(Expr::int(2) * a.clone()) * Expr::pow(q.clone(), Expr::num(k1.clone())) / Expr::num(k1));
    }
    let rest = simplify(&(beta - &alpha * b / (Expr::int(2) * a.clone())));
    if !rest.is_zero() {
        out.push(rest * plain_root(q, a, b, c, k, x)?);
    }
    Some(Expr::add(out))
}

/// `∫ p(x)·Q^k dx` for a polynomial `p` and `k = ±1/2`: the ansatz `r(x)·√Q + λ∫dx/√Q`
/// with `deg r = deg p − 1` (for `k = 1/2`, `p·√Q = p·Q/√Q`): `r'·Q + r·Q'/2 + λ = p`.
fn polynomial_root(q: &Expr, k: Num, p: &Expr, x: &Expr) -> Option<Expr> {
    let p = if k == Num::rat(1, 2) {
        expand_poly(&(p * q))
    } else if k == Num::rat(-1, 2) {
        p.clone()
    } else {
        return None;
    };
    let n = coeffs(&p, x)?.len() - 1;
    let rs: Vec<Expr> = (0..n).map(|j| Expr::sym(&format!("\u{1}q{j}"))).collect();
    let lam = Expr::sym("\u{1}q_l");
    let r = Expr::add(rs.iter().enumerate().map(|(j, c)| c * &x.powi(j as i128)).collect());
    let resid = diff(&r, x) * q.clone() + &r * &diff(q, x) / Expr::int(2) + lam.clone() - p;
    let eqs: Vec<Expr> = coeffs(&expand_poly(&resid), x)?.into_iter().map(|c| Expr::equation(c, Expr::zero())).collect();
    let mut vars = rs.clone();
    vars.push(lam.clone());
    let sol = crate::solve::solve_linear_system(&eqs, &vars).ok()?;
    let fill = |e: &Expr| vars.iter().zip(&sol).fold(e.clone(), |acc, (v, s)| subs(&acc, v, s));
    if !simplify(&fill(&resid)).is_zero() {
        return None;
    }
    let qc = coeffs(q, x)?;
    let mut out = simplify(&fill(&r)) * q.sqrt();
    let l = simplify(&fill(&lam));
    if !l.is_zero() {
        out = out + l * plain_root(q, &qc[2], &qc[1], &qc[0], Num::rat(-1, 2), x)?;
    }
    Some(out)
}

/// `∫ Q^k dx` for `Q = a(x + h)² + D`.
fn plain_root(q: &Expr, a: &Expr, b: &Expr, c: &Expr, k: Num, x: &Expr) -> Option<Expr> {
    let h = simplify(&(b / &(Expr::int(2) * a.clone())));
    let dd = simplify(&(c - &(b.powi(2) / (Expr::int(4) * a.clone()))));
    let xh = x + &h;
    let inv_sqrt = || -> Option<Expr> {
        let neg = a.as_num().is_some_and(|n| n.is_negative()) || crate::assume::range(a).is_some_and(|r| r.is_neg());
        if neg {
            let s = simplify(&a.neg().sqrt());
            Some(Expr::fun(Func::Asin, simplify(&(&s * &xh / dd.sqrt()))) / s)
        } else {
            let s = simplify(&a.sqrt());
            Some((xh.clone() + q.sqrt() / s.clone()).log() / s)
        }
    };
    if k == Num::rat(-1, 2) {
        inv_sqrt()
    } else if k == Num::rat(1, 2) {
        Some(&xh * &q.sqrt() / Expr::int(2) + dd.clone() / Expr::int(2) * inv_sqrt()?)
    } else if k == Num::rat(-3, 2) {
        if dd.is_zero() {
            return None;
        }
        Some(&xh / &(dd * q.sqrt()))
    } else {
        None
    }
}

// ------------------------------------------------------------------ rational functions

/// `√(c·b²) → √c·b` (formally, ignoring the sign of `b`).
fn formal_sqrt(e: &Expr) -> Expr {
    e.map(&mut |s: &Expr| {
        if let Node::Pow(b, h) = s.node() {
            if h.as_num() == Some(Num::rat(1, 2)) {
                let mut out = Vec::new();
                let mut inner = Vec::new();
                for f in b.factors() {
                    let (fb, fe) = f.base_exp();
                    match fe.as_num().and_then(|n| n.as_integer()) {
                        Some(k) if k % 2 == 0 && !fb.is_constant() => out.push(fb.powi(k / 2)),
                        _ => inner.push(f),
                    }
                }
                if !out.is_empty() {
                    out.push(Expr::mul(inner).sqrt());
                    return Expr::mul(out);
                }
            }
        }
        s.clone()
    })
}

/// A rational function whose coefficients are symbolic or irrational: polynomial part plus
/// partial fractions over the exact roots of the denominator.
fn rational_roots(g: &Expr, x: &Expr) -> Option<Expr> {
    let (n, d) = numden(&cancel(g));
    let nc = coeffs(&n, x)?;
    let dc = coeffs(&d, x)?;
    if dc.len() < 2 {
        return None;
    }
    // polynomial division
    let mut rem = nc.clone();
    let lead = dc.last().unwrap().clone();
    let mut quo = vec![Expr::zero(); nc.len().saturating_sub(dc.len() - 1).max(1)];
    while rem.len() >= dc.len() {
        let sh = rem.len() - dc.len();
        let f = cancel(&(rem.last().unwrap() / &lead));
        quo[sh] = f.clone();
        for (j, dj) in dc.iter().enumerate() {
            rem[sh + j] = cancel(&(&rem[sh + j] - &(&f * dj)));
        }
        rem.pop();
    }
    let poly = Expr::add(quo.iter().enumerate().map(|(k, c)| c * &x.powi(k as i128 + 1) / Expr::int(k as i128 + 1)).collect());
    let num = Expr::add(rem.iter().enumerate().map(|(k, c)| c * &x.powi(k as i128)).collect());
    if num.is_zero() {
        return Some(poly);
    }
    // the roots come in ± pairs from the radicals, so √(b²) → b keeps the set of roots
    let roots: Vec<(Expr, usize)> = crate::transform::poles(&d, x).ok()?.into_iter().map(|(r, m)| (simplify(&formal_sqrt(&r)), m)).collect();
    if roots.iter().map(|(_, m)| m).sum::<usize>() != dc.len() - 1 {
        return None;
    }
    let i = Expr::i();
    let mut out = vec![poly];
    for (k, (r, m)) in roots.iter().enumerate() {
        let complex = crate::transform::re_im(r).filter(|(_, im)| !im.is_zero());
        if let Some((_, im)) = &complex {
            // one of each conjugate pair; only simple complex poles
            if *m > 1 {
                return None;
            }
            let negative = match crate::eval::eval_const(im) {
                Ok(z) => z.re < 0.0,
                Err(_) => im.is_negative_term(),
            };
            if negative {
                continue;
            }
        }
        // (x − r)^m · num/d = num / (lead · Π_{others} (x − r_j)^m_j)
        let mut rest = lead.clone();
        for (j, (rj, mj)) in roots.iter().enumerate() {
            if j != k {
                rest = rest * (x - rj).powi(*mj as i128);
            }
        }
        let phi = &num / &rest;
        for j in 1..=*m {
            // coefficient of 1/(x − r)^j
            let order = m - j;
            let mut fact = 1i128;
            for q in 1..=order as i128 {
                fact *= q;
            }
            let cj = simplify(&(subs(&diff_n(&phi, x, order), x, r) / Expr::int(fact)));
            if cj.is_zero() {
                continue;
            }
            if let Some((p, q)) = &complex {
                // A log(x − r) + conj: Re(A)·log((x − p)² + q²) − 2·Im(A)·atan((x − p)/q)
                let (ar, ai) = crate::transform::re_im(&cj)?;
                let xp = x - p;
                out.push(simplify(&ar) * (xp.powi(2) + q.powi(2)).log());
                out.push(Expr::int(-2) * simplify(&ai) * Expr::fun(Func::Atan, simplify(&(xp / q.clone()))));
                continue;
            }
            if j == 1 {
                out.push(cj * (x - r).log());
            } else {
                out.push(cj.neg() / (Expr::int(j as i128 - 1) * (x - r).powi(j as i128 - 1)));
            }
        }
    }
    let res = Expr::add(out);
    if res.contains(&i) {
        return None;
    }
    Some(res)
}

#[cfg(test)]
mod tests {
    use crate::algebra::{is_zero, simplify};
    use crate::calculus::{definite, diff, integrate};
    use crate::expr::{Expr, Func};

    fn x() -> Expr {
        Expr::sym("x")
    }

    /// The antiderivative exists and differentiates back to the integrand.
    fn check(f: Expr) -> String {
        let r = integrate(&f, &x()).unwrap_or_else(|| panic!("no integral of {f}"));
        let back = simplify(&(diff(&r, &x()) - f.clone()));
        let ok = is_zero(&back)
            || (1..=5).all(|k| {
                let v = Expr::rat(k, 7) + Expr::rat(1, 3);
                let z = crate::eval::eval_const(&crate::algebra::subs(&back, &x(), &v)).map(|z| z.re.abs() < 1e-9 && z.im.abs() < 1e-9);
                z.unwrap_or(false)
            });
        assert!(ok, "d/dx {r} - {f} = {back}");
        r.to_string()
    }

    #[test]
    fn heuristics() {
        let sin = |u: Expr| Expr::fun(Func::Sin, u);
        let cos = |u: Expr| Expr::fun(Func::Cos, u);
        assert_eq!(check(x().exp() * sin(x())), "exp(x)*(sin(x) - cos(x))/2");
        check(x() * (Expr::int(2) * x()).exp() * cos(Expr::int(3) * x()));
        check(sin(x()).powi(3));
        check(sin(x()).powi(2) * cos(x()).powi(2));
        assert_eq!(check(Expr::fun(Func::Tan, x()).powi(2)), "tan(x) - x");
        check(Expr::one() / (Expr::one() + x().exp()));
        check(x().powi(2) * x().powi(2).neg().exp());
        assert_eq!(check((Expr::int(2) * x().powi(2) + Expr::one()) * x().powi(2).exp()), "x*exp(x^2)");
        check(x().log().powi(2));
        check(x() * Expr::fun(Func::Atan, x()));
        check((Expr::one() - x().powi(2)).sqrt());
        check((x().powi(2) + Expr::int(2) * x() + Expr::int(5)).sqrt().recip());
        let a = Expr::sym("a");
        assert_eq!(integrate(&(x().powi(2) + a.powi(2)).recip(), &x()).unwrap().to_string(), "atan(x/a)/a");
        check((x().powi(2) - Expr::int(2)).recip());
        check(Expr::fun(Func::Erf, x()));
        assert_eq!(check(x().powi(2).neg().exp()), "sqrt(pi)*erf(x)/2");
        assert!(crate::calculus::non_elementary(&x().powi(2).exp(), &x()));
    }

    #[test]
    fn improper() {
        let inf = Expr::float(f64::INFINITY);
        let d = |f: Expr, a: Expr, b: Expr| definite(&f, &x(), &a, &b).map(|r| r.to_string());
        assert_eq!(d(x().neg().exp(), Expr::zero(), inf.clone()).unwrap(), "1");
        assert_eq!(d(x().powi(2).neg().exp(), inf.neg(), inf.clone()).unwrap(), "sqrt(pi)");
        assert_eq!(d(x().log(), Expr::zero(), Expr::one()).unwrap(), "-1");
        assert!(d(x().recip(), Expr::zero(), Expr::one()).is_err());
        assert!(d(x().powi(-2), Expr::int(-1), Expr::one()).is_err());
        let delta = Expr::fun(Func::Dirac, x() - Expr::one()) * x().powi(2);
        assert_eq!(d(delta, Expr::zero(), Expr::int(3)).unwrap(), "1");
    }
}
