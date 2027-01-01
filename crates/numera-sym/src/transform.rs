//! Integral transforms: Laplace (`laplace`, `ilaplace`) and Z (`ztrans`, `iztrans`), plus
//! partial fractions (`partfrac`).
//!
//! The forward transforms work term by term on the expanded expression: a term
//! `c · t^k · e^(a·t) · g(t)` with `g` one of `1, sin, cos, sinh, cosh` uses the table for
//! `g`, the shift theorem for `e^(a·t)` and `(-d/ds)^k` for `t^k`; unit steps and deltas
//! at `t = τ` give `e^(-τ·s)` factors; derivatives of an undefined function `y(t)` give
//! `s^k·Y(s) - …` with the initial values. The inverse transforms group terms by their
//! `e^(-τ·s)` factor and invert each rational part by residues, at exact poles (rational,
//! radical or complex — complex pairs are combined into real `e^(αt)·cos/sin(βt)` form).

use crate::algebra::{cancel, coeffs, expand_poly, numden, simplify, subs};
use crate::calculus::diff;
use crate::expr::{Const, Expr, Func, Node};
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};

/// `u = a·x + b` with `a`, `b` free of `x`.
fn linear(u: &Expr, x: &Expr) -> Option<(Expr, Expr)> {
    let c = coeffs(u, x)?;
    match c.len() {
        1 => Some((Expr::zero(), c[0].clone())),
        2 => Some((c[1].clone(), c[0].clone())),
        _ => None,
    }
}

/// Γ(x) for positive integers and half-integers.
fn gamma(x: Num) -> Option<Expr> {
    if x.is_integer() && x.is_positive() {
        let mut f = Num::ONE;
        for k in 1..x.as_integer()? {
            f = f.mul(Num::int(k));
        }
        return Some(Expr::num(f));
    }
    if x.denom() == Num::int(2) && x.is_positive() {
        // Γ(k + 1/2) = (2k)! / (4^k k!) · √π
        let k = x.sub(Num::rat(1, 2)).as_integer()?;
        let mut c = Num::ONE;
        for j in 1..=k {
            c = c.mul(Num::rat(2 * j - 1, 2));
        }
        return Some(Expr::num(c) * Expr::pi().sqrt());
    }
    None
}

/// The name of the transform of an undefined function: `laplace(y)`.
fn transformed_name(kind: &str, f: &str) -> String {
    format!("{kind}({f})")
}

// ------------------------------------------------------------------ Laplace

/// The Laplace transform `∫_0^∞ f(t) e^(-s t) dt`.
pub fn laplace(f: &Expr, t: &Expr, s: &Expr) -> Result<Expr, String> {
    if let Node::Eq(a, b) = f.node() {
        return Ok(Expr::equation(laplace(a, t, s)?, laplace(b, t, s)?));
    }
    let mut out = Vec::new();
    // terms with a factor 1/t together: L{g(t)/t} = ∫_s^∞ G(σ) dσ, which converges only for
    // the sum ((1 - e^(-t))/t, sin(t)/t)
    let (over_t, terms): (Vec<Expr>, Vec<Expr>) = expand_poly(f).terms().into_iter().partition(|term| {
        term.factors().iter().any(|x| matches!(x.node(), Node::Pow(b, k) if b == t && k.as_num() == Some(Num::int(-1))))
    });
    if !over_t.is_empty() {
        let g = expand_poly(&(Expr::add(over_t.clone()) * t.clone()));
        let big_g = laplace(&g, t, s)?;
        let sigma = Expr::sym("\u{1}sigma");
        let inf = Expr::float(f64::INFINITY);
        let r = crate::calculus::definite(&subs(&big_g, s, &sigma), &sigma, s, &inf)
            .map_err(|m| format!("no Laplace transform found for {}: {m}", Expr::add(over_t)))?;
        out.push(simplify(&r));
    }
    for term in terms {
        // steps and deltas first: the shift theorem undoes their offsets (sin(t - 2)·θ(t - 2))
        let shifted = term.factors().iter().any(|x| matches!(x.node(), Node::Fun(Func::Heaviside | Func::Dirac, u) if !u.free_of(t)));
        if shifted {
            out.push(laplace_term(&term, t, s)?);
            continue;
        }
        for part in linear_terms(&term, t) {
            out.push(laplace_term(&part, t, s)?);
        }
    }
    Ok(Expr::add(out))
}

/// Expand `e` into terms with at most one `sin`/`cos`/`sinh`/`cosh` factor each, whose
/// arguments are `a·t` without offset: angle addition and product-to-sum formulas.
pub(crate) fn linear_terms(e: &Expr, t: &Expr) -> Vec<Expr> {
    let trig = |f: &Expr| matches!(f.node(), Node::Fun(Func::Sin | Func::Cos | Func::Sinh | Func::Cosh, u) if !u.free_of(t));
    // offsets: sin(a t + b) = sin(a t) cos b + cos(a t) sin b
    let shifted = e.map(&mut |x: &Expr| {
        if let Node::Fun(f @ (Func::Sin | Func::Cos), u) = x.node() {
            if let Some((a, b)) = linear(u, t) {
                if !b.is_zero() && !a.is_zero() {
                    let at = a * t.clone();
                    let (sa, ca) = (Expr::fun(Func::Sin, at.clone()), Expr::fun(Func::Cos, at));
                    let (sb, cb) = (Expr::fun(Func::Sin, b.clone()), Expr::fun(Func::Cos, b));
                    return if *f == Func::Sin { sa * cb + ca * sb } else { ca * cb - sa * sb };
                }
            }
        }
        x.clone()
    });
    let mut out = Vec::new();
    let mut stack: Vec<Expr> = expand_poly(&shifted).terms();
    while let Some(term) = stack.pop() {
        // factors as a list, powers of trig functions unrolled
        let mut fs = Vec::new();
        let mut others = Vec::new();
        for f in term.factors() {
            let (b, k) = f.base_exp();
            if trig(&b) {
                if let Some(k) = k.as_integer_small().filter(|&k| k > 0) {
                    for _ in 0..k {
                        fs.push(b.clone());
                    }
                    continue;
                }
            }
            others.push(f);
        }
        if fs.len() < 2 {
            out.push(term);
            continue;
        }
        if fs.iter().any(|f| matches!(f.node(), Node::Fun(Func::Sinh | Func::Cosh, _))) {
            let r = rewrite_hyperbolic(&term);
            stack.extend(expand_poly(&r).terms());
            continue;
        }
        let (Node::Fun(f1, a), Node::Fun(f2, b)) = (fs[0].node(), fs[1].node()) else { unreachable!() };
        let half = Expr::rat(1, 2);
        let (d, s) = (expand_poly(&(a - b)), expand_poly(&(a + b)));
        let comb = match (f1, f2) {
            (Func::Sin, Func::Sin) => half * (Expr::fun(Func::Cos, d) - Expr::fun(Func::Cos, s)),
            (Func::Cos, Func::Cos) => half * (Expr::fun(Func::Cos, d) + Expr::fun(Func::Cos, s)),
            (Func::Sin, Func::Cos) => half * (Expr::fun(Func::Sin, s) + Expr::fun(Func::Sin, d)),
            _ => half * (Expr::fun(Func::Sin, s) - Expr::fun(Func::Sin, d)),
        };
        let mut rest = others;
        rest.extend(fs[2..].iter().cloned());
        rest.push(comb);
        stack.extend(expand_poly(&Expr::mul(rest)).terms());
    }
    out
}

fn laplace_term(term: &Expr, t: &Expr, s: &Expr) -> Result<Expr, String> {
    if term.free_of(t) {
        return Ok(term / s);
    }
    // a step or delta: the shift theorem works on the rest of the term as a whole
    if let Some(r) = term.factors().into_iter().find(|x| matches!(x.node(), Node::Fun(Func::Heaviside | Func::Dirac, u) if !u.free_of(t))) {
        return shifted_transform(term, &r, t, s);
    }
    if let Some(r) = laplace_special(term, t, s) {
        return Ok(r);
    }
    let mut c = Vec::new();
    let mut k = Num::ZERO; // power of t
    let mut shift = Expr::zero(); // e^(shift·t)
    let mut kernel: Option<Expr> = None;
    let mut rest: Vec<Expr> = Vec::new(); // factors handled by step/delta theorems
    for f in term.factors() {
        if f.free_of(t) {
            c.push(f);
            continue;
        }
        if f == *t {
            k = k.add(Num::ONE);
            continue;
        }
        match f.node() {
            Node::Pow(b, e) if b == t && e.as_num().is_some() => {
                k = k.add(e.as_num().unwrap());
                continue;
            }
            Node::Pow(b, e) if b.free_of(t) => {
                if let Some((a, b0)) = linear(e, t) {
                    // b^(a t + b0) = b^b0 · e^(a log(b) t)
                    let lb = if matches!(b.node(), Node::Const(Const::E)) { Expr::one() } else { b.log() };
                    c.push(Expr::pow(b.clone(), b0));
                    shift = shift + a * lb;
                    continue;
                }
            }
            Node::Fun(Func::Sin | Func::Cos | Func::Sinh | Func::Cosh, u) if kernel.is_none() => {
                if let Some((_, b0)) = linear(u, t) {
                    if b0.is_zero() {
                        kernel = Some(f.clone());
                        continue;
                    }
                }
            }
            Node::Fun(Func::SinInt | Func::CosInt, u) if kernel.is_none() && linear(u, t).is_some_and(|(_, b0)| b0.is_zero()) => {
                kernel = Some(f.clone());
                continue;
            }
            Node::Pfun(..) if kernel.is_none() => {
                if let Some((_, nu, u)) = crate::special::as_bessel(&f) {
                    let whole = nu.as_num().is_some_and(|n| n.is_integer() && !n.is_negative());
                    if whole && matches!(crate::special::as_bessel(&f), Some(("besselj" | "besseli", ..))) && linear(u, t).is_some_and(|(_, b0)| b0.is_zero()) {
                        kernel = Some(f.clone());
                        continue;
                    }
                }
            }
            Node::Ufun(..) => {
                rest.push(f.clone());
                continue;
            }
            _ => {}
        }
        return Err(format!("no Laplace transform found for {term}"));
    }
    let c = Expr::mul(c);
    if !rest.is_empty() {
        if rest.len() > 1 {
            return Err(format!("no Laplace transform found for {term}"));
        }
        // g(t)·θ(t - τ) or g(t)·δ(t - τ) or y^(k)(t)
        let g = term / &(rest[0].clone() * c.clone());
        let r = &rest[0];
        return match r.node() {
            Node::Ufun(name, u, order) if &**name == "dirac" && g.free_of(t) => {
                // δ^(k)(a t + b) = δ^(k)(t - τ)/a^(k+1) for a > 0; L{δ^(k)(t - τ)} = s^k e^(-τ s), τ ≥ 0
                let (a, b0) = linear(u, t).filter(|(a, _)| !a.is_zero()).ok_or_else(|| format!("no Laplace transform found for {term}"))?;
                if a.as_num().is_some_and(|n| n.is_negative()) {
                    return Err(format!("no Laplace transform found for {term}"));
                }
                let tau = simplify(&(b0.neg() / a.clone()));
                if tau.as_num().is_some_and(|n| n.is_negative()) {
                    return Ok(Expr::zero());
                }
                Ok(c * g * s.powi(*order as i128) * (tau.neg() * s.clone()).exp() / a.powi(*order as i128 + 1))
            }
            Node::Ufun(name, u, order) if u == t && g.free_of(t) => {
                // L{y^(k)} = s^k Y - Σ s^(k-1-j) y^(j)(0)
                let y = Expr::ufun(&transformed_name("laplace", name), s.clone(), 0);
                let mut r = s.powi(*order as i128) * y;
                for j in 0..*order {
                    r = r - s.powi((*order - 1 - j) as i128) * Expr::ufun(name, Expr::zero(), j);
                }
                Ok(c * g * r)
            }
            _ => Err(format!("no Laplace transform found for {term}")),
        };
    }
    // base transform of the kernel
    let base = match kernel.as_ref().map(|k| k.node()) {
        None => {
            if k.is_integer() && !k.is_negative() {
                s.recip()
            } else {
                // t^ν = Γ(ν+1)/s^(ν+1) for ν > -1
                let g = gamma(k.add(Num::ONE)).ok_or_else(|| format!("no Laplace transform found for {term}"))?;
                let r = g / Expr::pow(s.clone(), Expr::num(k.add(Num::ONE)));
                k = Num::ZERO;
                r
            }
        }
        Some(Node::Fun(f, u)) => {
            let (b, _) = linear(u, t).unwrap();
            let s2 = s.powi(2);
            match f {
                Func::Sin => b.clone() / (s2 + b.powi(2)),
                Func::Cos => s.clone() / (s2 + b.powi(2)),
                Func::Sinh => b.clone() / (s2 - b.powi(2)),
                // L{Si(bt)} = atan(b/s)/s, L{Ci(bt)} = −log(1 + s²/b²)/(2s)
                Func::SinInt => Expr::fun(Func::Atan, b / s.clone()) / s.clone(),
                Func::CosInt => {
                    let l = if b.is_one() { (s2 + Expr::one()).log() } else { (Expr::one() + s2 / b.powi(2)).log() };
                    (l / (Expr::int(2) * s.clone())).neg()
                }
                _ => s.clone() / (s2 - b.powi(2)),
            }
        }
        Some(Node::Pfun(..)) => {
            // L{Jₙ(bt)} = bⁿ/(√(s² + b²)·(s + √(s² + b²))ⁿ), Iₙ with s² − b²
            let (name, nu, u) = crate::special::as_bessel(kernel.as_ref().unwrap()).unwrap();
            let (b, _) = linear(u, t).unwrap();
            let b2 = if name == "besselj" { b.powi(2) } else { b.powi(2).neg() };
            let r = (s.powi(2) + b2).sqrt();
            let n = nu.as_num().unwrap().as_integer().unwrap();
            if n == 0 {
                r.recip()
            } else {
                b.powi(n) / (r.clone() * (s + &r).powi(n))
            }
        }
        _ => unreachable!(),
    };
    if !k.is_integer() {
        return Err(format!("no Laplace transform found for {term}"));
    }
    // t^k: (-d/ds)^k
    let mut r = base;
    let kk = k.as_integer().unwrap();
    for _ in 0..kk {
        r = diff(&r, s).neg();
    }
    if kk > 0 {
        r = crate::poly::factor(&cancel(&r));
    }
    if !shift.is_zero() {
        r = subs(&r, s, &(s - &shift));
    }
    Ok(c * r)
}

/// Euler's constant γ (`eulergamma`).
pub fn euler_gamma() -> Expr {
    Expr::pfun("eulergamma", vec![], vec![])
}

/// `L{c·e^(kt)·g(t)}` for `g` one of `log(b·t)`, `erf(b·t)` and `t^a` with a symbolic `a`:
/// `L{log t} = −(γ + log s)/s`, `L{erf(bt)} = e^(s²/(4b²))·(1 − erf(s/(2b)))/s`,
/// `L{t^a} = Γ(a + 1)/s^(a + 1)` (for `a > −1`), then `s → s − k`.
fn laplace_special(term: &Expr, t: &Expr, s: &Expr) -> Option<Expr> {
    let mut c = Vec::new();
    let mut shift = Expr::zero();
    let mut g = None;
    for f in term.factors() {
        if f.free_of(t) {
            c.push(f);
            continue;
        }
        match f.node() {
            Node::Pow(b, e) if matches!(b.node(), Node::Const(Const::E)) => {
                let (k, b0) = linear(e, t)?;
                shift = shift + k;
                c.push(b0.exp());
            }
            _ if g.is_none() => g = Some(f),
            _ => return None,
        }
    }
    let g = g?;
    let base = match g.node() {
        Node::Fun(Func::Log, u) => {
            let (b, b0) = linear(u, t)?;
            if !b0.is_zero() {
                return None;
            }
            let lb = if b.is_one() { Expr::zero() } else { b.log() };
            (lb - euler_gamma() - s.log()) / s.clone()
        }
        Node::Fun(Func::Erf, u) => {
            let (b, b0) = linear(u, t)?;
            if !b0.is_zero() {
                return None;
            }
            (s.powi(2) / (Expr::int(4) * b.powi(2))).exp() * (Expr::one() - Expr::fun(Func::Erf, s.clone() / (Expr::int(2) * b))) / s.clone()
        }
        Node::Pow(b, a) if b == t && a.free_of(t) && a.as_num().is_none() => {
            let a1 = simplify(&(a.clone() + Expr::one()));
            Expr::pfun("gamma", vec![a1.clone()], vec![0]) / Expr::pow(s.clone(), a1)
        }
        _ => return None,
    };
    let r = if shift.is_zero() { base } else { subs(&base, s, &(s - &simplify(&shift))) };
    Some(Expr::mul(c) * r)
}

/// `L{g(t)·θ(a t - b)}` and `L{g(t)·δ(a t - b)}` by the shift theorem.
fn shifted_transform(term: &Expr, r: &Expr, t: &Expr, s: &Expr) -> Result<Expr, String> {
    let g = term / r;
    let Node::Fun(f, u) = r.node() else { unreachable!() };
    let (a, b0) = linear(u, t).filter(|(a, _)| !a.is_zero()).ok_or_else(|| format!("no Laplace transform found for {term}"))?;
    if a.as_num().is_some_and(|n| n.is_negative()) {
        return Err(format!("no Laplace transform found for {term}"));
    }
    let tau = simplify(&(b0.neg() / a.clone()));
    if *f == Func::Dirac {
        // δ(a(t - τ)) = δ(t - τ)/|a|
        if tau.as_num().is_some_and(|n| n.is_negative()) {
            return Ok(Expr::zero());
        }
        return Ok(subs(&g, t, &tau) * (tau.neg() * s.clone()).exp() / a);
    }
    if tau.as_num().is_some_and(|n| !n.is_positive()) {
        return laplace(&g, t, s);
    }
    let shifted = laplace(&subs(&g, t, &(t + &tau)), t, s)?;
    Ok((tau.neg() * s.clone()).exp() * shifted)
}

// ------------------------------------------------------------------ poles and residues

/// Divide the polynomial with coefficients `c` (lowest first) by `(x - p)`.
fn synthetic_div(c: &[Expr], p: &Expr) -> Vec<Expr> {
    let n = c.len();
    if n <= 1 {
        return vec![Expr::zero()];
    }
    let mut q = vec![Expr::zero(); n - 1];
    let mut acc = c[n - 1].clone();
    for i in (0..n - 1).rev() {
        q[i] = acc.clone();
        acc = expand_poly(&(&c[i] + &(p * &acc)));
    }
    q
}

/// The poles of `num/den` (in `x`) with multiplicities.
pub(crate) fn poles(den: &Expr, x: &Expr) -> Result<Vec<(Expr, usize)>, String> {
    let dc = coeffs(den, x).ok_or_else(|| format!("the denominator {den} is not a polynomial in {x}"))?;
    let mut out = Vec::new();
    if dc.iter().all(|c| c.as_num().is_some_and(|n| n.is_exact())) {
        let p = UPoly::new(dc.iter().map(|c| c.as_num().unwrap()).collect());
        let (_, fs) = factor_upoly(&p);
        for (f, m) in fs {
            if f.deg() == 0 {
                continue;
            }
            for r in crate::solve::solve_upoly(&f) {
                out.push((simplify(&r), m));
            }
        }
        return Ok(out);
    }
    let fac = crate::poly::factor(den);
    for f in fac.factors() {
        let (b, e) = f.base_exp();
        if b.free_of(x) {
            continue;
        }
        let m = e.as_num().and_then(|n| n.as_integer()).filter(|&m| m > 0).ok_or("bad factor")? as usize;
        // a quadratic whose discriminant is minus a square, −c·w² (c > 0): the roots are
        // p ± i·√c·w, not p ± √(−c·w²)/2, so the answers come out in sin/cos form
        if let Some(q) = coeffs(&b, x).filter(|q| q.len() == 3) {
            let disc = expand_poly(&(q[1].powi(2) - Expr::int(4) * &q[0] * &q[2]));
            if let Some(w) = square_root_of(&disc.neg()) {
                let two_a = Expr::int(2) * &q[2];
                for sg in [1, -1] {
                    out.push((simplify(&((q[1].neg() + Expr::int(sg) * Expr::i() * &w) / &two_a)), m));
                }
                continue;
            }
        }
        for r in crate::solve::solve(&b, x)? {
            out.push((simplify(&r), m));
        }
    }
    Ok(out)
}

/// `w` with `w² = e` when `e` is a positive rational times a product of powers of
/// polynomials in symbols (`4·a² → 2·a`, `4·a → 2·√a`); None when the rational is
/// negative (the roots are real: `s² − a²`), or when `e` has no symbol (numeric roots are
/// found the usual way).
fn square_root_of(e: &Expr) -> Option<Expr> {
    if e.is_constant() || e.is_zero() {
        return None;
    }
    let f = crate::poly::factor(e);
    let mut out = Vec::new();
    for fac in f.factors() {
        if let Some(c) = fac.as_num() {
            if !c.is_exact() || c.is_negative() {
                return None;
            }
            out.push(simplify(&fac.sqrt()));
            continue;
        }
        let (b, k) = fac.base_exp();
        fn poly_like(e: &Expr) -> bool {
            match e.node() {
                Node::Sym(_) => true,
                Node::Num(n) => n.is_exact(),
                Node::Add(v) | Node::Mul(v) => v.iter().all(poly_like),
                Node::Pow(b, k) => poly_like(b) && k.as_num().is_some_and(|n| n.is_integer() && !n.is_negative()),
                _ => false,
            }
        }
        if !poly_like(&b) {
            return None;
        }
        // an odd power keeps a square root: the pair p ± i·w is still right, w² = e;
        // a whole content comes out of the root (√(4c − 4) = 2·√(c − 1))
        let k = k.as_num().and_then(|n| n.as_integer()).filter(|k| *k > 0)?;
        let (c, b) = match b.node() {
            Node::Add(v) if k % 2 == 1 => {
                let g = v.iter().filter_map(|x| x.factors().into_iter().find_map(|f| f.as_num()).or(Some(Num::ONE))).filter_map(|n| n.as_integer().map(|z| z.abs())).fold(0i128, |g, z| {
                    let (mut a, mut b) = (g, z);
                    while b != 0 {
                        (a, b) = (b, a % b);
                    }
                    a
                });
                if g > 1 {
                    (Expr::int(g), expand_poly(&(b.clone() / Expr::int(g))))
                } else {
                    (Expr::one(), b.clone())
                }
            }
            _ => (Expr::one(), b.clone()),
        };
        out.push(simplify(&Expr::pow(c, Expr::rat(k, 2))));
        out.push(Expr::pow(b, Expr::rat(k, 2)));
    }
    Some(Expr::mul(out))
}

/// Replace `1/(a + b·i)` by `(a - b·i)/(a² + b²)` so complex values come out as `p + q·i`.
fn rationalize_complex(e: &Expr) -> Expr {
    e.map(&mut |x: &Expr| {
        if let Node::Pow(b, k) = x.node() {
            if let Some(n) = k.as_integer_small() {
                if n < 0 && b.contains(&Expr::i()) && matches!(b.node(), Node::Add(_)) {
                    let conj = subs(b, &Expr::i(), &Expr::i().neg());
                    let norm = simplify(&expand_poly(&(b * &conj)));
                    if norm.free_of(&Expr::i()) {
                        return expand_poly(&Expr::pow(conj / norm, Expr::int(-n as i128)));
                    }
                }
            }
        }
        x.clone()
    })
}

/// Real and imaginary parts `(a, b)` of `a + b·i` (when `a` and `b` come out free of `i`).
pub(crate) fn re_im(z: &Expr) -> Option<(Expr, Expr)> {
    let z = expand_poly(&rationalize_complex(z));
    let mut re = Vec::new();
    let mut im = Vec::new();
    for t in z.terms() {
        if t.contains(&Expr::i()) {
            im.push(t / Expr::i());
        } else {
            re.push(t);
        }
    }
    let (a, b) = (simplify(&Expr::add(re)), simplify(&Expr::add(im)));
    if b.contains(&Expr::i()) || a.contains(&Expr::i()) {
        return None;
    }
    Some((a, b))
}

/// The polar form of a constant complex number `a + b·i`: `(r, θ)`.
fn polar(z: &Expr) -> Option<(Expr, Expr)> {
    let (a, b) = re_im(z)?;
    let r = simplify(&(a.powi(2) + b.powi(2)).sqrt());
    let av = crate::eval::eval_const(&a).ok()?.re;
    let th = if av == 0.0 {
        let bv = crate::eval::eval_const(&b).ok()?.re;
        Expr::rat(if bv > 0.0 { 1 } else { -1 }, 2) * Expr::pi()
    } else {
        let base = Expr::fun(Func::Atan, simplify(&(b.clone() / a.clone())));
        if av > 0.0 {
            base
        } else {
            let bv = crate::eval::eval_const(&b).ok()?.re;
            if bv >= 0.0 {
                base + Expr::pi()
            } else {
                base - Expr::pi()
            }
        }
    };
    Some((r, th))
}

/// Turn complex exponentials and powers of complex numbers into real trig form and drop
/// the imaginary parts that cancel: `e^((a+bi)t) → e^(at)(cos(bt) + i sin(bt))`.
pub(crate) fn realify(e: &Expr) -> Expr {
    let i = Expr::i();
    let ex = expand_poly(&rationalize_complex(e));
    let r = ex.map(&mut |x: &Expr| {
        if let Node::Pow(b, p) = x.node() {
            if matches!(b.node(), Node::Const(Const::E)) && p.contains(&i) {
                let (re, im): (Vec<Expr>, Vec<Expr>) = expand_poly(p).terms().into_iter().partition(|t| !t.contains(&i));
                let w = expand_poly(&(Expr::add(im) / i.clone()));
                if !w.contains(&i) {
                    return Expr::add(re).exp() * (Expr::fun(Func::Cos, w.clone()) + i.clone() * Expr::fun(Func::Sin, w));
                }
            }
            if b.contains(&i) && b.is_constant() && !p.is_constant() {
                if let Some((r, th)) = polar(b) {
                    let w = expand_poly(&(p * &th));
                    return Expr::pow(r, p.clone()) * (Expr::fun(Func::Cos, w.clone()) + i.clone() * Expr::fun(Func::Sin, w));
                }
            }
        }
        x.clone()
    });
    let r = expand_poly(&r);
    // drop imaginary parts that cancel numerically-exactly
    let mut re = Vec::new();
    let mut im = Vec::new();
    for t in r.terms() {
        if t.contains(&i) {
            im.push(t);
        } else {
            re.push(t);
        }
    }
    let imag = Expr::add(im);
    if imag.is_zero() || crate::algebra::is_zero(&imag) {
        Expr::add(re)
    } else {
        r
    }
}

/// Σ residues of `num/den · kernel(x)` over the poles of `num/den`.
fn sum_residues(num: &Expr, den: &Expr, x: &Expr, kernel: &Expr, skip_zero: bool) -> Result<Expr, String> {
    let dc = coeffs(den, x).ok_or_else(|| format!("the denominator {den} is not a polynomial in {x}"))?;
    let mut out = Vec::new();
    for (p, m) in poles(den, x)? {
        if skip_zero && p.is_zero() {
            continue;
        }
        let mut q = dc.clone();
        for _ in 0..m {
            q = synthetic_div(&q, &p);
        }
        let qe = Expr::add(q.iter().enumerate().map(|(i, c)| c * &x.powi(i as i128)).collect());
        let g = num / &qe * kernel.clone();
        let mut d = g;
        let mut fact = Num::ONE;
        for j in 1..m {
            d = diff(&d, x);
            fact = fact.mul(Num::int(j as i128));
        }
        let v = subs(&d, x, &p);
        out.push(Expr::num(fact.recip()) * rationalize_complex(&expand_poly(&v)));
    }
    Ok(Expr::add(out))
}

/// Split `F(s)` into groups by their `e^(-τ s)` factor: returns `(τ, part)` pairs.
fn split_delays(f: &Expr, s: &Expr) -> Result<Vec<(Expr, Expr)>, String> {
    let ex = expand_poly(f);
    let mut groups: Vec<(Expr, Vec<Expr>)> = Vec::new();
    for t in ex.terms() {
        let mut tau = Expr::zero();
        let mut rest = Vec::new();
        for fac in t.factors() {
            if let Node::Pow(b, e) = fac.node() {
                if matches!(b.node(), Node::Const(Const::E)) && !e.free_of(s) {
                    // a delay e^(−τs); any other exponential (e^(−a√s)) stays in the part
                    if let Some((a, b0)) = linear(e, s) {
                        tau = tau - a;
                        rest.push(b0.exp());
                        continue;
                    }
                }
            }
            rest.push(fac);
        }
        let tau = simplify(&tau);
        match groups.iter_mut().find(|(t0, _)| *t0 == tau) {
            Some(g) => g.1.push(Expr::mul(rest)),
            None => groups.push((tau, vec![Expr::mul(rest)])),
        }
    }
    Ok(groups.into_iter().map(|(t, v)| (t, Expr::add(v))).collect())
}

/// The inverse Laplace transform.
pub fn ilaplace(f: &Expr, s: &Expr, t: &Expr) -> Result<Expr, String> {
    if let Node::Eq(a, b) = f.node() {
        return Ok(Expr::equation(ilaplace(a, s, t)?, ilaplace(b, s, t)?));
    }
    let mut out = Vec::new();
    for (tau, part) in split_delays(f, s)? {
        let g = ilaplace_part(&part, s, t)?;
        if tau.is_zero() {
            out.push(g);
        } else {
            let tt = t - &tau;
            out.push(subs(&g, t, &tt) * Expr::fun(Func::Heaviside, tt));
        }
    }
    Ok(Expr::add(out))
}

fn ilaplace_part(f: &Expr, s: &Expr, t: &Expr) -> Result<Expr, String> {
    // transformed undefined functions and pure powers first, term by term
    let mut plain = Vec::new();
    let mut out = Vec::new();
    for term in expand_poly(f).terms() {
        let (c, rest): (Vec<Expr>, Vec<Expr>) = term.factors().into_iter().partition(|x| x.free_of(s));
        let c = Expr::mul(c);
        let rest = Expr::mul(rest);
        if let Node::Ufun(name, u, 0) = rest.node() {
            if u == s {
                if let Some(inner) = name.strip_prefix("laplace(").and_then(|n| n.strip_suffix(')')) {
                    out.push(c * Expr::ufun(inner, t.clone(), 0));
                    continue;
                }
            }
        }
        if let Node::Pow(b, e) = rest.node() {
            if b == s {
                if let Some(n) = e.as_num().filter(|n| !n.is_integer() && n.is_negative()) {
                    // s^(-ν) → t^(ν-1)/Γ(ν)
                    let nu = n.neg();
                    let g = gamma(nu.clone()).ok_or_else(|| format!("no inverse Laplace transform found for {term}"))?;
                    out.push(c * Expr::pow(t.clone(), Expr::num(nu.sub(Num::ONE))) / g);
                    continue;
                }
            }
        }
        plain.push(term);
    }
    let f = Expr::add(plain);
    if f.is_zero() {
        return Ok(Expr::add(out));
    }
    let (num, den) = numden(&cancel(&f));
    let (Some(nc), Some(dc)) = (coeffs(&num, s), coeffs(&den, s)) else {
        let r = NONRATIONAL_DEPTH.with(|d| {
            if d.get() >= 2 {
                return None;
            }
            d.set(d.get() + 1);
            let r = nonrational(&f, s, t);
            d.set(d.get() - 1);
            r
        });
        if let Some(r) = r {
            out.push(r);
            return Ok(Expr::add(out));
        }
        return Err(format!("no inverse Laplace transform found for {f}"));
    };
    let (mut num, den) = (num, den);
    if nc.len() >= dc.len() {
        // polynomial part → δ and its derivatives
        let (q, r) = poly_divrem(&nc, &dc);
        for (k, qk) in q.iter().enumerate() {
            if qk.is_zero() {
                continue;
            }
            let d = if k == 0 { Expr::fun(Func::Dirac, t.clone()) } else { Expr::ufun("dirac", t.clone(), k as u32) };
            out.push(simplify(qk) * d);
        }
        num = Expr::add(r.iter().enumerate().map(|(i, c)| c * &s.powi(i as i128)).collect());
    }
    if !num.is_zero() {
        let kernel = (s * t).exp();
        let r = sum_residues(&num, &den, s, &kernel, false)?;
        out.push(hyperbolic_pairs(&tidy(&realify(&r)), t));
    }
    Ok(Expr::add(out))
}

thread_local! {
    /// Nesting of [`nonrational`] (its rules call `ilaplace` again).
    static NONRATIONAL_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The inverse transform of an `F(s)` that is not rational, by these rules in turn:
/// * a shift `F(s + a) ↔ e^(−at)·f(t)` that turns `(s + a)^ν` into a power of `s`
///   (`1/√(s + 1) → e^(−t)/√(πt)`);
/// * the table of `e^(−a√s)`, `e^(−a√s)/s` and `e^(−a√s)/√s`;
/// * `L{∫₀ᵗ f} = F(s)/s` (`1/(s√(s + 1)) → erf(√t)`);
/// * `L{t·f(t)} = −F'(s)` when `F` vanishes at infinity (`atan(1/s) → sin(t)/t`,
///   `log((s + a)/(s + b))`, `√(s + 1) − √s`).
fn nonrational(f: &Expr, s: &Expr, t: &Expr) -> Option<Expr> {
    // shifts: the roots of linear factors under fractional powers
    let mut shifts: Vec<Expr> = Vec::new();
    f.map(&mut |n| {
        if let Node::Pow(b, r) = n.node() {
            if r.as_num().is_some_and(|k| !k.is_integer()) {
                if let Some(c) = coeffs(b, s).filter(|c| c.len() == 2 && c[1].free_of(s)) {
                    let a = cancel(&(&c[0] / &c[1]));
                    if !a.is_zero() && !shifts.contains(&a) {
                        shifts.push(a);
                    }
                }
            }
        }
        n.clone()
    });
    for a in &shifts {
        let g = cancel(&subs(f, s, &(s - a)));
        if let Ok(r) = ilaplace_part(&g, s, t) {
            return Some(simplify(&(r * (a.neg() * t.clone()).exp())));
        }
    }
    if let Some(r) = exp_sqrt(f, s, t) {
        return Some(r);
    }
    if let Some(r) = special_table(f, s, t) {
        return Some(r);
    }
    // F(s)/s: the integral of the inverse transform of F
    let over_s = f.factors().iter().any(|x| matches!(x.node(), Node::Pow(b, k) if b == s && k.as_num().is_some_and(|k| k.is_minus_one())));
    if over_s {
        let g = cancel(&(f * s));
        if let Ok(h) = ilaplace_part(&g, s, t) {
            let tau = Expr::sym("\u{1}tau");
            if let Ok(r) = crate::calculus::definite(&subs(&h, t, &tau), &tau, &Expr::zero(), t) {
                return Some(simplify(&r));
            }
        }
    }
    // L{t·f(t)} = −F'(s), when F' is not much larger than F
    let decays = crate::limit::limit(f, s, &Expr::float(f64::INFINITY), crate::limit::Dir::Both).is_ok_and(|l| l.is_zero());
    if decays {
        let d = simplify(&diff(f, s));
        if d.size() <= 2 * f.size() + 4 {
            if let Ok(g) = ilaplace_part(&d, s, t) {
                return Some(simplify(&(g.neg() / t.clone())));
            }
        }
    }
    None
}

/// Transforms of special functions, term by term:
/// * `1/√(a s² + b s + c) → e^(−ht)·J₀(wt)/√a` (or `I₀` when `w²` is negative), with
///   `h = b/2a` and `w² = c/a − h²`;
/// * `atan(b/s)/s → sinint(bt)`;
/// * `log(a s² + c)/s → log(a) − 2·cosint(wt) + log(w²)` with `w² = c/a`.
fn special_table(f: &Expr, s: &Expr, t: &Expr) -> Option<Expr> {
    let mut out = Vec::new();
    for term in expand_poly(f).terms() {
        let (c, rest): (Vec<Expr>, Vec<Expr>) = term.factors().into_iter().partition(|x| x.free_of(s));
        let c = Expr::mul(c);
        let over_s = |x: &Expr| matches!(x.node(), Node::Pow(b, k) if b == s && k.as_num().is_some_and(|k| k.is_minus_one()));
        let r = match rest.as_slice() {
            [x] => match x.node() {
                Node::Pow(q, k) if k.as_num().is_some_and(|k| k == Num::rat(-1, 2)) => {
                    let q = coeffs(q, s).filter(|q| q.len() == 3 && q.iter().all(|x| x.free_of(s)))?;
                    let h = cancel(&(&q[1] / &(Expr::int(2) * q[2].clone())));
                    let w2 = cancel(&(&q[0] / &q[2] - h.powi(2)));
                    if w2.is_zero() {
                        return None;
                    }
                    let neg = w2.as_num().is_some_and(|n| n.is_negative());
                    let b = if neg { crate::special::bessel("besseli", Expr::zero(), w2.neg().sqrt() * t.clone()) } else { crate::special::bessel("besselj", Expr::zero(), w2.sqrt() * t.clone()) };
                    b * (h.neg() * t.clone()).exp() / q[2].sqrt()
                }
                _ => return None,
            },
            [x, y] | [y, x] if over_s(y) => match x.node() {
                Node::Fun(Func::Atan, u) => {
                    let b = cancel(&(u * s));
                    if !b.free_of(s) {
                        return None;
                    }
                    Expr::fun(Func::SinInt, b * t.clone())
                }
                Node::Fun(Func::Log, u) => {
                    let q = coeffs(u, s).filter(|q| q.len() == 3 && q[1].is_zero() && q.iter().all(|x| x.free_of(s)))?;
                    let w2 = cancel(&(&q[0] / &q[2]));
                    q[2].log() + w2.log() - Expr::int(2) * Expr::fun(Func::CosInt, w2.sqrt() * t.clone())
                }
                _ => return None,
            },
            _ => return None,
        };
        out.push(c * r);
    }
    Some(simplify(&Expr::add(out)))
}

/// `c·e^(−a√s)·s^m` for `m` = 0, −1 or −1/2, with `a` free of `s` (and positive).
fn exp_sqrt(f: &Expr, s: &Expr, t: &Expr) -> Option<Expr> {
    let mut out = Vec::new();
    for term in expand_poly(f).terms() {
        let mut c = Vec::new();
        let mut a: Option<Expr> = None;
        let mut m = Num::ZERO;
        for x in term.factors() {
            if x.free_of(s) {
                c.push(x);
                continue;
            }
            match x.node() {
                Node::Pow(b, u) if matches!(b.node(), Node::Const(Const::E)) && a.is_none() => {
                    let k = cancel(&(u / &s.sqrt()));
                    if !k.free_of(s) {
                        return None;
                    }
                    a = Some(k.neg());
                }
                Node::Pow(b, k) if b == s => m = m.add(k.as_num()?),
                _ if x == *s => m = m.add(Num::ONE),
                _ => return None,
            }
        }
        let a = a?;
        let c = Expr::mul(c);
        let e = (a.powi(2).neg() / (Expr::int(4) * t.clone())).exp();
        let r = if m.is_zero() {
            a / (Expr::int(2) * Expr::pi().sqrt() * Expr::pow(t.clone(), Expr::rat(3, 2))) * e
        } else if m == Num::MINUS_ONE {
            Expr::one() - Expr::fun(Func::Erf, a / (Expr::int(2) * t.sqrt()))
        } else if m == Num::rat(-1, 2) {
            e / (Expr::pi() * t.clone()).sqrt()
        } else {
            return None;
        };
        out.push(c * r);
    }
    Some(simplify(&Expr::add(out)))
}

/// `b^(n + k) → b^k·b^n` for a number `k`, so `3·3^(n-1)` becomes `3^n`.
fn split_pow_sums(e: &Expr) -> Expr {
    e.map(&mut |x: &Expr| {
        if let Node::Pow(b, p) = x.node() {
            if let Node::Add(v) = p.node() {
                if let Some(k) = v[0].as_num() {
                    if !matches!(b.node(), Node::Const(Const::E)) || k.is_integer() {
                        return Expr::pow(b.clone(), Expr::num(k)) * Expr::pow(b.clone(), Expr::add(v[1..].to_vec()));
                    }
                }
            }
        }
        x.clone()
    })
}

/// Simplify, but keep a sum of exponential terms as a sum.
fn tidy(e: &Expr) -> Expr {
    let e = &expand_poly(&split_pow_sums(e));
    let s = simplify(e);
    if crate::print::display_terms(&s).len() >= e.terms().len() || s.size() <= e.size() {
        s
    } else {
        e.clone()
    }
}

/// `A·e^((p + w)t) + B·e^((p − w)t) → e^(pt)·((A + B)·cosh(wt) + (A − B)·sinh(wt))` for a
/// number `p` and a `w` that is not a number (`1/(s² − a²) → sinh(a·t)/a`). Exponents
/// that are not such a pair stay (`(e^(at) − e^(bt))/(a − b)`).
fn hyperbolic_pairs(e: &Expr, t: &Expr) -> Expr {
    let ex = expand_poly(&split_pow_sums(e));
    // each term as (exponent coefficient κ in e^(κt), the rest)
    let mut terms: Vec<(Expr, Expr)> = Vec::new();
    for term in ex.terms() {
        let mut kappa = Vec::new();
        let mut rest = Vec::new();
        for f in term.factors() {
            match f.node() {
                Node::Pow(b, x) if matches!(b.node(), Node::Const(Const::E)) && !x.free_of(t) => match linear(x, t) {
                    Some((k, b0)) if b0.is_zero() => kappa.push(k),
                    _ => return e.clone(),
                },
                _ => rest.push(f),
            }
        }
        let k = simplify(&Expr::add(kappa));
        match terms.iter_mut().find(|(k0, _)| crate::algebra::is_zero(&(k0.clone() - k.clone()))) {
            Some(g) => g.1 = g.1.clone() + Expr::mul(rest),
            None => terms.push((k, Expr::mul(rest))),
        }
    }
    let mut used = vec![false; terms.len()];
    let mut out = Vec::new();
    let mut paired = false;
    for i in 0..terms.len() {
        if used[i] {
            continue;
        }
        let partner = (i + 1..terms.len()).find(|&j| {
            !used[j] && {
                let p = simplify(&((terms[i].0.clone() + terms[j].0.clone()) / Expr::int(2)));
                let w = simplify(&((terms[i].0.clone() - terms[j].0.clone()) / Expr::int(2)));
                p.as_num().is_some_and(|n| n.is_exact()) && !w.is_constant()
            }
        });
        let (k, a) = terms[i].clone();
        match partner {
            Some(j) => {
                used[j] = true;
                paired = true;
                let b = terms[j].1.clone();
                let p = simplify(&((k.clone() + terms[j].0.clone()) / Expr::int(2)));
                let w = simplify(&((k - terms[j].0.clone()) / Expr::int(2))) * t.clone();
                let hyp = simplify(&(a.clone() + b.clone())) * Expr::fun(Func::Cosh, w.clone()) + simplify(&(a - b)) * Expr::fun(Func::Sinh, w);
                out.push((p * t.clone()).exp() * hyp);
            }
            None => out.push((k * t.clone()).exp() * a),
        }
    }
    if paired {
        simplify(&Expr::add(out))
    } else {
        e.clone()
    }
}

/// Polynomial division with expression coefficients (lowest first): (quotient, remainder).
fn poly_divrem(n: &[Expr], d: &[Expr]) -> (Vec<Expr>, Vec<Expr>) {
    let mut r: Vec<Expr> = n.to_vec();
    let dl = d.len();
    let lc = d[dl - 1].clone();
    let mut q = vec![Expr::zero(); n.len() + 1 - dl];
    for k in (0..q.len()).rev() {
        let c = cancel(&(&r[k + dl - 1] / &lc));
        q[k] = c.clone();
        for (j, dj) in d.iter().enumerate() {
            r[k + j] = expand_poly(&(&r[k + j] - &(&c * dj)));
        }
    }
    r.truncate(dl - 1);
    if r.is_empty() {
        r.push(Expr::zero());
    }
    (q, r)
}

// ------------------------------------------------------------------ Z transform

/// The (unilateral) Z transform `Σ_{n≥0} f(n) z^(-n)`.
pub fn ztrans(f: &Expr, n: &Expr, z: &Expr) -> Result<Expr, String> {
    if let Node::Eq(a, b) = f.node() {
        return Ok(Expr::equation(ztrans(a, n, z)?, ztrans(b, n, z)?));
    }
    let mut out = Vec::new();
    for term in linear_terms(&binomials_as_polynomials(&rewrite_hyperbolic(f), n), n) {
        out.push(ztrans_term(&term, n, z)?);
    }
    let r = Expr::add(out);
    if out_len(&r) > 1 && r.symbols().len() == 1 {
        // several rational terms in z alone as one fraction: z/(z − 1)³ for nchoosek(n, 2)
        let (nu, de) = numden(&cancel(&r));
        if coeffs(&nu, z).is_some() && coeffs(&de, z).is_some() {
            let f = crate::poly::factor(&cancel(&r));
            if f.size() < r.size() {
                return Ok(f);
            }
        }
    }
    Ok(r)
}

fn out_len(e: &Expr) -> usize {
    e.terms().len()
}

/// `nchoosek(p(n), j)` for a whole `0 ≤ j ≤ 12` as the polynomial `p·(p − 1)·…/j!`.
fn binomials_as_polynomials(e: &Expr, n: &Expr) -> Expr {
    e.map(&mut |x: &Expr| match x.node() {
        Node::Pfun(name, a, o) if &**name == "nchoosek" && a.len() == 2 && o.iter().all(|&k| k == 0) && !a[0].free_of(n) => {
            match a[1].as_integer_small().filter(|j| (0..=12).contains(j)) {
                Some(j) => {
                    let mut p = Expr::one();
                    for i in 0..j {
                        p = p * (a[0].clone() - Expr::int(i as i128));
                    }
                    expand_poly(&(p / Expr::int((1..=j as i128).product::<i128>())))
                }
                None => x.clone(),
            }
        }
        _ => x.clone(),
    })
}

fn rewrite_hyperbolic(e: &Expr) -> Expr {
    e.map(&mut |x: &Expr| match x.node() {
        Node::Fun(Func::Sinh, u) => (u.exp() - u.neg().exp()) / Expr::int(2),
        Node::Fun(Func::Cosh, u) => (u.exp() + u.neg().exp()) / Expr::int(2),
        _ => x.clone(),
    })
}

fn ztrans_term(term: &Expr, n: &Expr, z: &Expr) -> Result<Expr, String> {
    let fail = || format!("no Z transform found for {term}");
    if term.free_of(n) {
        return Ok(term * &(z / &(z - &Expr::one())));
    }
    let mut c = Vec::new();
    let mut k = 0i128;
    let mut scale = Expr::one(); // a in a^n
    let mut kernel: Option<(Func, Expr)> = None;
    let mut special: Option<Expr> = None;
    // 1/n! (Σ zⁿ/n! = e^z) or 1/(n + 1) (Σ z⁻ⁿ/(n + 1) = z·log(z/(z − 1)))
    let mut series: Option<Expr> = None;
    for f in term.factors() {
        if f.free_of(n) {
            c.push(f);
            continue;
        }
        if f == *n {
            k += 1;
            continue;
        }
        match f.node() {
            Node::Pow(b, e) if e.as_integer_small() == Some(-1) && series.is_none() && kernel.is_none() => {
                // 1/(n + j)!: z^j·(e^(1/z) − Σ_{m<j} z^(−m)/m!)
                let shift = match b.node() {
                    Node::Pfun(name, a, o) if &**name == "factorial" && a.len() == 1 && o[0] == 0 => simplify(&(a[0].clone() - n.clone())).as_integer_small().filter(|j| (0..=8).contains(j)),
                    _ => None,
                };
                if let Some(j) = shift {
                    let mut head = Expr::zero();
                    let mut fact = 1i128;
                    for m in 0..j {
                        if m > 0 {
                            fact *= m as i128;
                        }
                        head = head + z.powi(-(m as i128)) / Expr::int(fact);
                    }
                    series = Some(z.powi(j as i128) * (z.recip().exp() - head));
                    continue;
                }
                if *b == n + &Expr::one() {
                    series = Some(z * &(z / &(z - &Expr::one())).log());
                    continue;
                }
            }
            Node::Pow(b, e) if b == n => {
                k += e.as_integer_small().filter(|&k| k >= 0).ok_or_else(fail)? as i128;
                continue;
            }
            Node::Pow(b, e) if b.free_of(n) => {
                let (a, b0) = linear(e, n).ok_or_else(fail)?;
                c.push(Expr::pow(b.clone(), b0));
                scale = scale * Expr::pow(b.clone(), a);
                continue;
            }
            Node::Fun(f @ (Func::Sin | Func::Cos), u) if kernel.is_none() && series.is_none() => {
                let (w, b0) = linear(u, n).ok_or_else(fail)?;
                if b0.is_zero() {
                    kernel = Some((*f, w));
                    continue;
                }
            }
            Node::Fun(Func::KroneckerDelta | Func::Heaviside, _) if special.is_none() => {
                special = Some(f.clone());
                continue;
            }
            _ => {}
        }
        return Err(fail());
    }
    let c = Expr::mul(c);
    if let Some(sp) = special {
        let g = term / &(sp.clone() * c.clone());
        let Node::Fun(f, u) = sp.node() else { unreachable!() };
        let (a, b0) = linear(u, n).filter(|(a, _)| a.is_one()).ok_or_else(fail)?;
        let _ = a;
        let m = b0.neg(); // δ(n - m), θ(n - m)
        let mi = m.as_integer_small().ok_or_else(fail)?;
        if *f == Func::KroneckerDelta {
            if mi < 0 {
                return Ok(Expr::zero());
            }
            return Ok(c * subs(&g, n, &m) * z.powi(-(mi as i128)));
        }
        if mi < 0 {
            return Ok(c * ztrans(&g, n, z)?);
        }
        // Σ_{n≥m} g(n) z^-n = z^-m Z{g(n + m)}, less half the n = m term: heaviside(0) = 1/2
        let shifted = ztrans(&subs(&g, n, &(n + &m)), n, z)?;
        let half = subs(&g, n, &m) / Expr::int(2);
        return Ok(c * crate::poly::factor(&cancel(&(z.powi(-(mi as i128)) * (shifted - half)))));
    }
    let base = match &kernel {
        None if series.is_some() => series.clone().unwrap(),
        None => z / &(z - &Expr::one()),
        Some((f, w)) => {
            let (sw, cw) = (Expr::fun(Func::Sin, w.clone()), Expr::fun(Func::Cos, w.clone()));
            let den = z.powi(2) - Expr::int(2) * z.clone() * cw.clone() + Expr::one();
            if *f == Func::Sin {
                z * &sw / den
            } else {
                z * &(z - &cw) / den
            }
        }
    };
    let mut r = if scale.is_one() { base } else { subs(&base, z, &(z / &scale)) };
    for _ in 0..k {
        r = (z.neg() * diff(&r, z)).clone();
    }
    if k > 0 || !scale.is_one() {
        r = crate::poly::factor(&cancel(&r));
    }
    Ok(c * r)
}

/// The inverse Z transform (for `n ≥ 0`).
pub fn iztrans(f: &Expr, z: &Expr, n: &Expr) -> Result<Expr, String> {
    if let Node::Eq(a, b) = f.node() {
        return Ok(Expr::equation(iztrans(a, z, n)?, iztrans(b, z, n)?));
    }
    let (num, den) = numden(&cancel(f));
    let (Some(cn), Some(cd)) = (coeffs(&num, z), coeffs(&den, z)) else {
        // c·e^(k/z) = Σ c·kⁿ/n!·z⁻ⁿ
        let (c, rest): (Vec<Expr>, Vec<Expr>) = f.factors().into_iter().partition(|x| x.free_of(z));
        if let [e] = rest.as_slice() {
            if let Node::Pow(b, x) = e.node() {
                if matches!(b.node(), Node::Const(Const::E)) {
                    let k = simplify(&(x.clone() * z.clone()));
                    if k.free_of(z) {
                        return Ok(Expr::mul(c) * Expr::pow(k, n.clone()) / Expr::pfun("factorial", vec![n.clone()], vec![0]));
                    }
                }
            }
        }
        return Err(format!("no inverse Z transform found for {f}"));
    };
    // positive powers c·zʲ of the polynomial part are sequences shifted to n = −j:
    // c·kroneckerDelta(n + j) (as in MATLAB; they add nothing for n ≥ 0 otherwise)
    let mut out = Vec::new();
    let mut num = num;
    if cn.len() > cd.len() {
        let (q, _) = poly_divrem(&cn, &cd);
        let mut high = Vec::new();
        for (j, c) in q.iter().enumerate().skip(1) {
            if !c.is_zero() {
                out.push(c.clone() * Expr::fun(Func::KroneckerDelta, n + &Expr::int(j as i128)));
                high.push(c.clone() * z.powi(j as i128));
            }
        }
        if !high.is_empty() {
            num = expand_poly(&(num - Expr::add(high) * den.clone()));
        }
    }
    // F(z)/z = z^(-m0)·h(z): Laurent part at 0 gives deltas, other poles residues of F z^(n-1)
    let g_den = expand_poly(&(den.clone() * z.clone()));
    let poles_all = poles(&g_den, z)?;
    if let Some((_, m0)) = poles_all.iter().find(|(p, _)| p.is_zero()) {
        // h(z) = num / (den·z / z^m0)
        let mut q = coeffs(&g_den, z).unwrap();
        for _ in 0..*m0 {
            q = synthetic_div(&q, &Expr::zero());
        }
        let qe = Expr::add(q.iter().enumerate().map(|(i, c)| c * &z.powi(i as i128)).collect());
        let h = &num / &qe;
        let mut d = h;
        let mut fact = Num::ONE;
        for j in 0..*m0 {
            if j > 0 {
                d = diff(&d, z);
                fact = fact.mul(Num::int(j as i128));
            }
            // coefficient of z^(j - m0) in F/z → z^(j - m0 + 1) in F → δ(n - (m0 - j - 1))
            let cj = simplify(&(subs(&d, z, &Expr::zero()) / Expr::num(fact.clone())));
            if !cj.is_zero() {
                out.push(cj * Expr::fun(Func::KroneckerDelta, n - &Expr::int(*m0 as i128 - 1 - j as i128)));
            }
        }
    }
    let kernel = Expr::pow(z.clone(), n.clone());
    let r = sum_residues(&num, &g_den, z, &kernel, true)?;
    out.push(tidy(&realify(&r)));
    Ok(Expr::add(out))
}

// ------------------------------------------------------------------ partial fractions

/// Partial fraction decomposition over the rationals: a polynomial plus `A/f^j` terms with
/// `f` irreducible over Q. Expressions with non-rational coefficients come back unchanged.
pub fn partfrac(e: &Expr, x: &Expr) -> Result<Expr, String> {
    let (num, den) = numden(&cancel(e));
    let to_up = |p: &Expr| -> Option<UPoly> {
        let c = coeffs(p, x)?;
        let v: Option<Vec<Num>> = c.iter().map(|k| k.as_num().filter(|n| n.is_exact())).collect();
        Some(UPoly::new(v?))
    };
    let (Some(pn), Some(pd)) = (to_up(&num), to_up(&den)) else {
        return Ok(e.clone());
    };
    if pd.deg() == 0 {
        return Ok(e.clone());
    }
    let (q, r) = pn.divrem(&pd);
    let (_, fs) = factor_upoly(&pd);
    let k = pd.lc();
    let r = r.scale(k.recip());
    let monic: Vec<(UPoly, usize)> = fs.iter().filter(|(f, _)| f.deg() > 0).map(|(f, m)| (f.monic(), *m)).collect();
    let mut dm = UPoly::constant(Num::ONE);
    for (f, m) in &monic {
        for _ in 0..*m {
            dm = dm.mul(f);
        }
    }
    // unknowns: numerator coefficients of A_ij / f_i^j
    let mut basis: Vec<UPoly> = Vec::new();
    let mut shape: Vec<(usize, usize, usize)> = Vec::new(); // (factor, j, power)
    for (i, (f, m)) in monic.iter().enumerate() {
        let mut fj = UPoly::constant(Num::ONE);
        for j in 1..=*m {
            fj = fj.mul(f);
            let b = dm.divrem(&fj).0;
            for xp in 0..f.deg() {
                let mut bx = b.clone();
                for _ in 0..xp {
                    bx = bx.mul(&UPoly::linear(Num::ONE, Num::ZERO));
                }
                basis.push(bx);
                shape.push((i, j, xp));
            }
        }
    }
    let nu = basis.len();
    let mut a: Vec<Vec<Num>> = (0..nu)
        .map(|row| {
            let mut v: Vec<Num> = basis.iter().map(|b| b.0.get(row).cloned().unwrap_or(Num::ZERO)).collect();
            v.push(r.0.get(row).cloned().unwrap_or(Num::ZERO));
            v
        })
        .collect();
    let sol = crate::calculus::solve_rational_system(&mut a).ok_or("partial fractions: singular system")?;
    let mut out = vec![q.to_expr(x)];
    let mut idx = 0;
    for (i, (f, m)) in monic.iter().enumerate() {
        for j in 1..=*m {
            let mut numer = Vec::new();
            while idx < nu && shape[idx].0 == i && shape[idx].1 == j {
                numer.push(Expr::num(<Num as Clone>::clone(&sol[idx])) * x.powi(shape[idx].2 as i128));
                idx += 1;
            }
            let numer = Expr::add(numer);
            if !numer.is_zero() {
                out.push(Expr::mul_raw(vec![numer, Expr::pow(f.to_expr(x), Expr::int(-(j as i128)))]));
            }
        }
    }
    Ok(Expr::add(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::algebra::{expand, is_zero};

    fn t() -> Expr {
        Expr::sym("t")
    }
    fn s() -> Expr {
        Expr::sym("s")
    }
    fn lap(f: Expr) -> String {
        laplace(&f, &t(), &s()).unwrap().to_string()
    }
    fn ilap(f: Expr) -> String {
        ilaplace(&f, &s(), &t()).unwrap().to_string()
    }

    #[test]
    fn laplace_table() {
        let sin = |e: Expr| Expr::fun(Func::Sin, e);
        let cos = |e: Expr| Expr::fun(Func::Cos, e);
        assert_eq!(lap(Expr::one()), "1/s");
        assert_eq!(lap(t().powi(3)), "6/s^4");
        assert_eq!(lap(t().neg().exp()), "1/(s + 1)");
        assert_eq!(lap(sin(Expr::int(2) * t())), "2/(s^2 + 4)");
        assert_eq!(lap(t().powi(2) * t().neg().exp()), "2/(s + 1)^3");
        assert_eq!(lap(t() * cos(t())), "(s - 1)*(s + 1)/(s^2 + 1)^2");
        assert_eq!(lap((Expr::int(-2) * t()).exp() * sin(Expr::int(3) * t())), "3/((s + 2)^2 + 9)");
        assert_eq!(lap(Expr::fun(Func::Heaviside, t() - Expr::int(2))), "exp(-2*s)/s");
        assert_eq!(lap(Expr::fun(Func::Dirac, t() - Expr::int(3))), "exp(-3*s)");
        let two = Expr::int(2);
        assert_eq!(lap(Expr::fun(Func::Heaviside, t() - two.clone()) * sin(t() - two)), "exp(-2*s)/(s^2 + 1)");
        assert_eq!(lap(t().sqrt()), "sqrt(pi)/(2*s^(3/2))");
        // y'' with initial values
        let y2 = Expr::ufun("y", t(), 2);
        assert_eq!(lap(y2), "s^2*laplace(y)(s) - s*y(0) - y'(0)");
    }

    #[test]
    fn inverse_laplace() {
        assert_eq!(ilap(Expr::one() / (s() * (s() + Expr::one()))), "1 - exp(-t)");
        assert_eq!(ilap(Expr::one() / (s().powi(2) + Expr::int(2) * s() + Expr::int(5))), "exp(-t)*sin(2*t)/2");
        assert_eq!(ilap(Expr::one() / (s() + Expr::int(2)).powi(3)), "t^2*exp(-2*t)/2");
        assert_eq!(ilap(s() / (s().powi(2) + Expr::int(4))), "cos(2*t)");
        assert_eq!(ilap(Expr::one()), "dirac(t)");
        assert_eq!(ilap((Expr::int(-2) * s()).exp() / s()), "heaviside(t - 2)");
        // round trips
        for f in [
            t().powi(2) * (Expr::int(3) * t()).exp(),
            Expr::fun(Func::Cos, Expr::int(3) * t()) * t().neg().exp(),
            t() * Expr::fun(Func::Sin, t()),
            Expr::fun(Func::Sinh, Expr::int(2) * t()) + t(),
        ] {
            let back = ilaplace(&laplace(&f, &t(), &s()).unwrap(), &s(), &t()).unwrap();
            assert!(is_zero(&expand(&rewrite_hyperbolic(&(back.clone() - f.clone())))), "{f} -> {back}");
        }
        // three real poles and a cubic: 1/((s+1)(s+2)(s+3))
        let f = Expr::one() / ((s() + Expr::one()) * (s() + Expr::int(2)) * (s() + Expr::int(3)));
        assert_eq!(ilap(f), "exp(-t)/2 - exp(-2*t) + exp(-3*t)/2");
    }

    #[test]
    fn z_transform() {
        let n = Expr::sym("n");
        let z = Expr::sym("z");
        let zt = |f: Expr| ztrans(&f, &n, &z).unwrap().to_string();
        assert_eq!(zt(Expr::one()), "z/(z - 1)");
        assert_eq!(zt(n.clone()), "z/(z - 1)^2");
        assert_eq!(zt(Expr::pow(Expr::rat(1, 2), n.clone())), "2*z/(2*z - 1)");
        assert_eq!(zt(Expr::fun(Func::KroneckerDelta, n.clone() - Expr::int(2))), "1/z^2");
        let izt = |f: Expr| iztrans(&f, &z, &n).unwrap().to_string();
        assert_eq!(izt(z.clone() / (z.clone() - Expr::int(2))), "2^n");
        assert_eq!(izt(Expr::one()), "kroneckerDelta(n)");
        // positive powers of z: sequences shifted to negative n (was 0 and 1)
        assert_eq!(izt(z.clone()), "kroneckerDelta(n + 1)");
        assert_eq!(izt(z.powi(2) / (z.clone() - Expr::one())), "kroneckerDelta(n + 1) + 1");
        for f in [Expr::pow(Expr::int(3), n.clone()) * n.clone(), n.powi(2), Expr::fun(Func::Cos, Expr::rat(1, 2) * Expr::pi() * n.clone())] {
            let back = iztrans(&ztrans(&f, &n, &z).unwrap(), &z, &n).unwrap();
            assert!(is_zero(&expand(&(back.clone() - f.clone()))), "{f} -> {back}");
        }
    }

    #[test]
    fn partial_fractions() {
        let x = Expr::sym("x");
        let f = (x.powi(2) + Expr::one()) / (x.powi(3) - x.clone());
        assert_eq!(partfrac(&f, &x).unwrap().to_string(), "1/(x - 1) + 1/(x + 1) - 1/x");
    }
}
