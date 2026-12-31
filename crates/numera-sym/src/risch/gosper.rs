//! Gosper's algorithm: indefinite sums of hypergeometric terms.
//!
//! A term `t(k)` is hypergeometric when `r(k) = t(k + 1)/t(k)` is a rational function of
//! `k`; here `r` is read off the factors of `t` (powers `c^(a·k + b)`, `factorial` and
//! `nchoosek` of arguments with integer steps, rational functions of `k`). Gosper writes
//! `r = a(k)/b(k)·c(k + 1)/c(k)` with `gcd(a(k), b(k + h)) = 1` for every integer
//! `h ≥ 0`, and looks for a polynomial `x` with `a(k)·x(k + 1) − b(k − 1)·x(k) = c(k)`
//! (its degree is bounded by the leading coefficients). Then
//! `z(k) = b(k − 1)·x(k)/c(k)·t(k)` has `z(k + 1) − z(k) = t(k)`, so
//! `Σ_{k=lo}^{hi} t(k) = z(hi + 1) − z(lo)`.
//!
//! Coefficients may hold symbols (`nchoosek(n, k)`), as rational functions in them. The
//! shifts `h` are found with the symbols set to fixed numbers and then confirmed by an
//! exact gcd, so a shift that depends on a symbol (`h = n`) is missed: the sum is then
//! left as it is. A result is never wrong for that reason, only missing; the caller also
//! checks it against the sum added up numerically.

use super::*;

/// `e` with `k + 1` for `k`.
fn next(e: &Expr, k: &Expr) -> Expr {
    crate::algebra::subs(e, k, &(k.clone() + Expr::one()))
}

fn is_rational(e: &Expr, k: &Expr) -> bool {
    e.free_of(k)
        || match e.node() {
            Node::Sym(_) => true,
            Node::Add(v) | Node::Mul(v) => v.iter().all(|t| is_rational(t, k)),
            Node::Pow(b, p) => p.is_integer() && is_rational(b, k),
            _ => false,
        }
}

/// `u(k + 1)!/u(k)!` when `u` steps by an integer `d`, `|d| ≤ 12`.
fn factorial_ratio(u: &Expr, k: &Expr) -> Option<Expr> {
    let d = crate::algebra::simplify(&(next(u, k) - u.clone())).as_num()?.as_integer()?;
    if d.abs() > 12 {
        return None;
    }
    Some(if d >= 0 {
        Expr::mul((1..=d).map(|j| u.clone() + Expr::int(j)).collect())
    } else {
        Expr::one() / Expr::mul((0..-d).map(|j| u.clone() - Expr::int(j)).collect())
    })
}

/// A fresh start for one public call: the failure flag, the work count and the clock of
/// an earlier call in this thread (an integral, say) must not leak into this one; each
/// call gets the clock of one integral.
fn fresh() {
    BROKEN.with(|b| b.set(false));
    WORK.with(|w| w.set(0));
    let scale = TIME_SCALE.with(|t| t.get());
    DEADLINE.with(|d| d.set((scale > 0).then(|| std::time::Instant::now() + MAX_TIME * scale)));
}

/// `t(k + 1)/t(k)` for a hypergeometric term `t` (see `ratio`).
pub fn term_ratio(t: &Expr, k: &Expr) -> Option<Expr> {
    ratio(t, k)
}

/// `t(k + 1)/t(k)` as an expression rational in `k`, from the factors of `t`.
fn ratio(t: &Expr, k: &Expr) -> Option<Expr> {
    if t.free_of(k) {
        return Some(Expr::one());
    }
    match t.node() {
        Node::Mul(v) => Some(Expr::mul(v.iter().map(|f| ratio(f, k)).collect::<Option<_>>()?)),
        Node::Pow(b, p) if b.free_of(k) => {
            let d = crate::algebra::simplify(&(next(p, k) - p.clone()));
            d.free_of(k).then(|| Expr::pow(b.clone(), d))
        }
        Node::Pow(b, p) if p.is_integer() && !is_rational(b, k) => Some(Expr::pow(ratio(b, k)?, p.clone())),
        Node::Pfun(f, a, o) if &**f == "factorial" && a.len() == 1 && o[0] == 0 => factorial_ratio(&a[0], k),
        Node::Pfun(f, a, o) if &**f == "nchoosek" && a.len() == 2 && o.iter().all(|&o| o == 0) => {
            let (u, v) = (&a[0], &a[1]);
            Some(factorial_ratio(u, k)? / (factorial_ratio(v, k)? * factorial_ratio(&(u.clone() - v.clone()), k)?))
        }
        _ if is_rational(t, k) => Some(next(t, k) / t.clone()),
        _ => None,
    }
}

/// `p(k + s)`.
fn shift(p: &Rp, s: i64) -> Rp {
    let lin = Pl::new(vec![R::num(Num::int(s as i128)), R::one()]);
    let mut acc: Rp = Pl::zero();
    for c in p.0.iter().rev() {
        acc = acc.mul(&lin).add(&Pl::new(vec![c.clone()]));
    }
    acc
}

fn monic(p: &Rp) -> Rp {
    let l = p.lc().inv();
    Pl::new(p.0.iter().map(|c| c.mul(&l)).collect())
}

fn pgcd(a: &Rp, b: &Rp) -> Rp {
    monic(&ext_euclid(a, b).2)
}

/// `p/q` when `q` divides `p`.
fn exact_div(p: &Rp, q: &Rp) -> Option<Rp> {
    let (d, r) = p.divrem(q);
    r.is_zero().then_some(d)
}

/// The integers `h ≥ 0` for which `a(k)` and `b(k + h)` may have a common factor: with
/// the symbols set to fixed numbers, `h` with `fa(k) = fb(k + h)` for monic irreducible
/// factors `fa | a`, `fb | b` (`fa₍d−1₎ = fb₍d−1₎ + d·h`).
fn shifts(ctx: &Ctx, a: &Rp, b: &Rp, k: &Expr) -> Option<Vec<i64>> {
    let mut vals = Vec::new();
    let poly = |p: &Rp| -> Option<UPoly> {
        let mut e = ctx.expr(&from_poly(p, XV));
        // the same numbers for both polynomials: by the symbol's name
        for s in e.symbols().into_iter().filter(|s| s != k) {
            let h = s.as_sym().unwrap_or_default().bytes().fold(0i128, |acc, c| (acc * 31 + c as i128) % 97);
            e = crate::algebra::subs(&e, &s, &Expr::num(Num::rat(7 + 4 * h, 3 + 2 * h)));
        }
        UPoly::from_expr(&crate::algebra::expand(&e), k)
    };
    let (au, bu) = (poly(a)?, poly(b)?);
    let (_, fa) = factor_upoly(&au);
    let (_, fb) = factor_upoly(&bu);
    for (p, _) in &fa {
        for (q, _) in &fb {
            let (p, q) = (p.monic(), q.monic());
            let d = p.deg();
            if d == 0 || q.deg() != d {
                continue;
            }
            let h = p.0[d - 1].sub(&q.0[d - 1]).div(Num::int(d as i128));
            let Some(h) = h.as_integer().filter(|h| (0..=200).contains(h)) else { continue };
            let lin = UPoly::new(vec![Num::int(h), Num::ONE]);
            let qh = q.0.iter().rev().fold(UPoly::new(vec![]), |acc, c| acc.mul(&lin).add(&UPoly::constant(c.clone())));
            if qh == p && !vals.contains(&(h as i64)) {
                vals.push(h as i64);
            }
        }
    }
    vals.sort_unstable();
    Some(vals)
}

/// A basis of the solutions of `Σⱼ xⱼ·colⱼ = 0` (coefficientwise in `k`).
fn null_space(cols: &[Rp]) -> Vec<Vec<R>> {
    let rows_n = cols.iter().map(|c| c.0.len()).max().unwrap_or(0);
    let at = |p: &Rp, i: usize| p.0.get(i).cloned().unwrap_or_else(R::zero);
    let m = cols.len();
    let mut rows: Vec<Vec<R>> = (0..rows_n).map(|i| cols.iter().map(|c| at(c, i)).collect()).collect();
    let mut pivots = Vec::new();
    let mut r = 0;
    for col in 0..m {
        let Some(p) = (r..rows.len()).find(|&i| !rows[i][col].is_zero()) else { continue };
        rows.swap(r, p);
        let inv = rows[r][col].inv();
        for v in rows[r].iter_mut() {
            *v = v.mul(&inv);
        }
        for i in 0..rows.len() {
            if i != r && !rows[i][col].is_zero() {
                let f = rows[i][col].clone();
                for j in 0..m {
                    let t = rows[r][j].mul(&f);
                    rows[i][j] = rows[i][j].sub(&t);
                }
            }
        }
        pivots.push(col);
        r += 1;
        if BROKEN.with(|b| b.get()) {
            return Vec::new();
        }
    }
    (0..m)
        .filter(|c| !pivots.contains(c))
        .map(|free| {
            let mut v = vec![R::zero(); m];
            v[free] = R::one();
            for (i, &pc) in pivots.iter().enumerate() {
                v[pc] = rows[i][free].neg();
            }
            v
        })
        .collect()
}

/// The Gosper form `r = a/b·c(k + 1)/c(k)` of `r = num/den`, as `(a, b(k − 1), c)`.
fn gosper_form(ctx: &Ctx, num: Rp, den: Rp, k: &Expr) -> Option<(Rp, Rp, Rp)> {
    let (mut a, mut b, mut c) = (num, den, one_p());
    for h in shifts(ctx, &a, &b, k)? {
        let g = pgcd(&a, &shift(&b, h));
        if g.deg() < 1 {
            continue;
        }
        a = exact_div(&a, &g)?;
        b = exact_div(&b, &shift(&g, -h))?;
        for j in 1..=h {
            c = c.mul(&shift(&g, -j));
        }
    }
    Some((a, shift(&b, -1), c))
}

/// For a term `(Σⱼ λⱼ·pⱼ(k))·F(k)` with `F(k + 1)/F(k) = num/den`: constants `λ`, not
/// all 0, and a polynomial `x` with `a(k)·x(k + 1) − b(k − 1)·x(k) = c(k)·Σ λⱼ·pⱼ(k)`.
/// Then `G = b(k − 1)·x/c·F` has `G(k + 1) − G(k) = (Σ λⱼ·pⱼ)·F`.
struct Telescoper {
    lambda: Vec<R>,
    x: Rp,
    b1: Rp,
    c: Rp,
}

fn telescoper(ctx: &Ctx, num: Rp, den: Rp, ps: &[Rp], k: &Expr) -> Option<Telescoper> {
    let (a, b1, c) = gosper_form(ctx, num, den, k)?;
    // the degree of x
    let (da, db) = (a.deg(), b1.deg());
    let dc = c.deg() + ps.iter().map(|p| p.deg()).max()?;
    let mut dx = dc - da.max(db);
    if da == db && a.lc() == b1.lc() {
        dx = dc - da + 1;
        let at = |p: &Rp, i: i64| if i >= 0 { p.0.get(i as usize).cloned().unwrap_or_else(R::zero) } else { R::zero() };
        // (β − α)/lc, with a = lc·kᵐ + α·kᵐ⁻¹ + …, b(k − 1) = lc·kᵐ + β·kᵐ⁻¹ + …
        let s = at(&b1, da - 1).sub(&at(&a, da - 1)).div(a.lc());
        if let Some(v) = s.as_num().and_then(|v| v.as_integer()) {
            dx = dx.max(v as i64);
        }
    }
    let dx = dx.max(-1);
    if dx > 40 {
        return None;
    }
    let kp1 = Pl::new(vec![R::one(), R::one()]);
    let kk = Pl::new(vec![R::zero(), R::one()]);
    let (mut pa, mut pb) = (one_p(), one_p());
    let mut cols = Vec::new();
    for _ in 0..=dx {
        cols.push(a.mul(&pa).sub(&b1.mul(&pb)));
        pa = pa.mul(&kp1);
        pb = pb.mul(&kk);
    }
    let nx = cols.len();
    for p in ps {
        cols.push(c.mul(p).neg());
    }
    let basis = null_space(&cols);
    let mut sol = basis.iter().find(|v| v[nx..].iter().any(|l| !l.is_zero()))?.clone();
    // solutions with all λ = 0 (z = y·F constant: F is rational) lower the degree of x,
    // so that z can vanish at infinity: take out their top coefficients
    let mut homog: Vec<Vec<R>> = basis.into_iter().filter(|v| v[nx..].iter().all(|l| l.is_zero())).collect();
    for i in (0..nx).rev() {
        let Some(h) = homog.iter().position(|h| !h[i].is_zero() && h[i + 1..nx].iter().all(|c| c.is_zero())) else { continue };
        let h = homog.remove(h);
        let f = sol[i].div(&h[i]);
        for (s, hc) in sol.iter_mut().zip(&h) {
            *s = s.sub(&hc.mul(&f));
        }
        for o in homog.iter_mut() {
            let g = o[i].div(&h[i]);
            for (oc, hc) in o.iter_mut().zip(&h) {
                *oc = oc.sub(&hc.mul(&g));
            }
        }
    }
    if BROKEN.with(|b| b.get()) {
        return None;
    }
    Some(Telescoper { lambda: sol[nx..].to_vec(), x: Pl::new(sol[..nx].to_vec()), b1, c })
}

/// Gosper's antidifference of `t`: `z(k + 1) − z(k) = t(k)`.
pub struct Gosper {
    pub z: Expr,
    /// Whether `z(k) → 0` for `k → ∞` (then `Σ_{k≥lo} t = −z(lo)`).
    pub vanishes: bool,
}

/// `z(k)` with `z(k + 1) − z(k) = t(k)` and `z/t` rational, if there is one.
pub fn gosper(t: &Expr, k: &Expr) -> Option<Gosper> {
    fresh();
    if !matches!(k.node(), Node::Sym(_)) || t.free_of(k) {
        return None;
    }
    let r = ratio(t, k)?;
    let (mut ctx, _) = Ctx::build(k, &Expr::zero(), &[], &[], &[]).ok()?;
    let rr = ctx.conv(&r)?;
    if rr.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    let (num, den) = frac(&rr, XV);
    let tel = telescoper(&ctx, num.clone(), den.clone(), &[one_p()], k)?;
    let l = tel.lambda[0].inv();
    let x = Pl::new(tel.x.0.iter().map(|c| c.mul(&l)).collect());
    if x.is_zero() {
        return None;
    }
    let y = from_poly(&tel.b1.mul(&x), XV).div(&from_poly(&tel.c, XV));
    let vanishes = vanishes(&num, &den, tel.b1.mul(&x).deg() - tel.c.deg());
    // the rational factors of t join y, so that their poles and zeros cancel
    let (rat, other): (Vec<Expr>, Vec<Expr>) = t.factors().into_iter().partition(|f| is_rational(f, k));
    let y = y.mul(&ctx.conv(&Expr::mul(rat))?);
    Some(Gosper { z: crate::algebra::cancel(&ctx.expr(&y)) * Expr::mul(other), vanishes })
}

/// Whether `y(k)·t(k) → 0` for `deg y = dy` and `t(k + 1)/t(k) = num/den`: `t` behaves
/// like `C·Lᵏ·kˢ` with `L = lc(num)/lc(den)` and `s` from the next coefficients (or
/// decays faster than any geometric series when `deg num < deg den`). `L` and `s` must
/// be numbers.
fn vanishes(num: &Rp, den: &Rp, dy: i64) -> bool {
    let (dn, dd) = (num.deg(), den.deg());
    if dn != dd {
        return dn < dd;
    }
    let Some(l) = num.lc().div(den.lc()).as_num() else { return false };
    let l = l.to_f64().abs();
    if l != 1.0 {
        return l < 1.0;
    }
    let at = |p: &Rp, i: i64| if i >= 0 { p.0.get(i as usize).cloned().unwrap_or_else(R::zero) } else { R::zero() };
    let s = at(num, dn - 1).div(num.lc()).sub(&at(den, dd - 1).div(den.lc()));
    s.as_num().is_some_and(|s| dy as f64 + s.to_f64() < 0.0)
}

/// A recurrence from Zeilberger's algorithm: `Σⱼ λⱼ(n)·F(n + j, k) = G(n, k + 1) − G(n, k)`.
pub struct Recurrence {
    /// `λ₀, …, λ_J`, rational in `n` (and the other symbols).
    pub coeffs: Vec<Expr>,
    /// The certificate `G(n, k) = num/den·F(n, k)`: `num` and `den`, polynomials in `k`.
    pub num: Expr,
    pub den: Expr,
}

/// Zeilberger's algorithm of order `order` for `S(n) = Σ_k F(n, k)`: a telescoper
/// `Σⱼ λⱼ·F(n + j, k) = G(n, k + 1) − G(n, k)` with `G/F` rational. With
/// `F(n + j, k) = uⱼ/vⱼ·F(n, k)` and `V = lcm vⱼ`, the term is `(Σ λⱼ·uⱼ·V/vⱼ)·F/V`, a
/// [`telescoper`] problem in `k`. The caller adds the boundary terms of its sum.
pub fn zeilberger(f: &Expr, n: &Expr, k: &Expr, order: usize) -> Option<Recurrence> {
    fresh();
    if !matches!(k.node(), Node::Sym(_)) || !matches!(n.node(), Node::Sym(_)) || f.free_of(k) || f.free_of(n) || order == 0 {
        return None;
    }
    let rk = ratio(f, k)?;
    let rn = ratio(f, n)?;
    let (mut ctx, _) = Ctx::build(k, &Expr::zero(), &[], &[], &[]).ok()?;
    let rkr = ctx.conv(&rk)?;
    if rkr.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    // F(n + j, k)/F(n, k) = Π_{i<j} R(n + i, k)
    let mut fracs = vec![(one_p(), one_p())];
    let mut acc = Expr::one();
    for j in 1..=order {
        acc = acc * crate::algebra::subs(&rn, n, &(n.clone() + Expr::int(j as i128 - 1)));
        let r = ctx.conv(&acc)?;
        if r.is_zero() {
            return None;
        }
        fracs.push(frac(&r, XV));
    }
    let mut big_v = one_p();
    for (_, v) in &fracs {
        let g = pgcd(&big_v, v);
        big_v = exact_div(&big_v.mul(v), &g)?;
    }
    let ps: Vec<Rp> = fracs.iter().map(|(u, v)| exact_div(&big_v, v).map(|q| u.mul(&q))).collect::<Option<_>>()?;
    let fbar = rkr.mul(&from_poly(&big_v, XV)).div(&from_poly(&shift(&big_v, 1), XV));
    let (num, den) = frac(&fbar, XV);
    let tel = telescoper(&ctx, num, den, &ps, k)?;
    if tel.lambda[order].is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    // G = b(k − 1)·x/c·F/V
    let gr = from_poly(&tel.b1.mul(&tel.x), XV).div(&from_poly(&tel.c.mul(&big_v), XV));
    let (gn, gd) = frac(&gr, XV);
    Some(Recurrence {
        coeffs: tel.lambda.iter().map(|l| crate::algebra::cancel(&ctx.expr(l))).collect(),
        num: ctx.expr(&from_poly(&gn, XV)),
        den: ctx.expr(&from_poly(&gd, XV)),
    })
}

/// Hypergeometric solutions of `Σⱼ pⱼ(n)·y(n + j) = 0` (Petkovšek's Hyper): the ratios
/// `y(n + 1)/y(n) = Z·A(n)/B(n)·C(n + 1)/C(n)` with `A` a monic divisor of `p₀(n)`, `B` of
/// `p_J(n − J + 1)`, `Z` a root (free of `n`, found as a linear factor) of the leading
/// coefficients, and `C` a polynomial. Returned as `(Z·A/B, C)`. The `pⱼ` must split into
/// linear factors in `n`; otherwise nothing is returned.
pub fn hyper(coeffs: &[Expr], n: &Expr) -> Vec<(Expr, Expr)> {
    fresh();
    hyper_inner(coeffs, n).unwrap_or_default()
}

fn hyper_inner(coeffs: &[Expr], n: &Expr) -> Option<Vec<(Expr, Expr)>> {
    let order = coeffs.len().checked_sub(1).filter(|&j| j >= 1)?;
    let (mut ctx, _) = Ctx::build(n, &Expr::zero(), &[], &[], &[]).ok()?;
    let rs: Vec<R> = coeffs.iter().map(|c| ctx.conv(c)).collect::<Option<_>>()?;
    // polynomial coefficients: clear the denominators
    let mut den = one_p();
    for r in &rs {
        let (_, d) = frac(r, XV);
        let g = pgcd(&den, &d);
        den = exact_div(&den.mul(&d), &g)?;
    }
    let ps: Vec<Rp> = rs
        .iter()
        .map(|r| {
            let (nu, d) = frac(r, XV);
            exact_div(&den, &d).map(|q| nu.mul(&q))
        })
        .collect::<Option<_>>()?;
    if ps[0].is_zero() || ps[order].is_zero() {
        return None;
    }
    let (_, ra) = linear_roots(&mut ctx, &ps[0], n)?;
    let (_, rb) = linear_roots(&mut ctx, &shift(&ps[order], 1 - order as i64), n)?;
    if ra.len() > 6 || rb.len() > 6 {
        return None;
    }
    let lin = |r: &R| Pl::new(vec![r.neg(), R::one()]);
    let subsets = |roots: &[R]| -> Vec<Rp> {
        let mut out: Vec<Rp> = Vec::new();
        for mask in 0u32..1 << roots.len() {
            let p = roots.iter().enumerate().filter(|(i, _)| mask >> i & 1 == 1).fold(one_p(), |acc, (_, r)| acc.mul(&lin(r)));
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    };
    let mut found: Vec<(Expr, Expr)> = Vec::new();
    for a in subsets(&ra) {
        for b in subsets(&rb) {
            // Pⱼ = pⱼ·Π_{i<j} A(n + i)·Π_{j≤i<J} B(n + i)
            let big_p: Vec<Rp> = (0..=order)
                .map(|j| {
                    let mut p = ps[j].clone();
                    for i in 0..j {
                        p = p.mul(&shift(&a, i as i64));
                    }
                    for i in j..order {
                        p = p.mul(&shift(&b, i as i64));
                    }
                    p
                })
                .collect();
            let d = big_p.iter().map(|p| p.deg()).max()?;
            let zpoly = Pl::new((0..=order).map(|j| if big_p[j].deg() == d { big_p[j].lc().clone() } else { R::zero() }).collect::<Vec<_>>());
            if zpoly.deg() < 1 {
                continue;
            }
            // the rational roots (none when the polynomial has irrational ones only)
            let zs = linear_roots(&mut ctx, &zpoly, n).map(|r| r.1).unwrap_or_default();
            for z in zs.iter().filter(|z| !z.is_zero()) {
                if z.as_num().is_none() && !ctx.expr(z).free_of(n) {
                    continue;
                }
                // a polynomial C with Σ Zʲ·Pⱼ(n)·C(n + j) = 0, of degree up to 8
                let mut c_found = None;
                for dc in 0..=8i64 {
                    let cols: Vec<Rp> = (0..=dc)
                        .map(|e| {
                            (0..=order).fold(Pl::zero(), |acc: Rp, j| {
                                let zj = (0..j).fold(R::one(), |p, _| p.mul(z));
                                let mono = shift(&Pl::new((0..=e).map(|i| if i == e { R::one() } else { R::zero() }).collect::<Vec<_>>()), j as i64);
                                acc.add(&big_p[j].mul(&mono).mul(&Pl::new(vec![zj])))
                            })
                        })
                        .collect();
                    if let Some(v) = null_space(&cols).into_iter().next() {
                        c_found = Some(Pl::new(v));
                        break;
                    }
                }
                let Some(c) = c_found else { continue };
                let ratio = z.mul(&from_poly(&a, XV)).div(&from_poly(&b, XV));
                let pair = (crate::algebra::cancel(&ctx.expr(&ratio)), crate::algebra::cancel(&ctx.expr(&from_poly(&c, XV))));
                let full = crate::algebra::cancel(&(pair.0.clone() * crate::algebra::subs(&pair.1, n, &(n.clone() + Expr::one())) / pair.1.clone()));
                if !found.iter().any(|(r, c)| crate::algebra::cancel(&(r.clone() * crate::algebra::subs(c, n, &(n.clone() + Expr::one())) / c.clone())) == full) {
                    found.push(pair);
                }
            }
            // Z = p ± q·√δ from an irreducible quadratic factor of the Z polynomial
            for (zp, zq, dd) in quadratic_roots(&zpoly) {
                let zexpr = Expr::num(zp.clone()) + Expr::num(zq.clone()) * Expr::num(dd.clone()).sqrt();
                // Zʲ = uⱼ + vⱼ·√δ
                let mut uv = vec![(Num::ONE, Num::ZERO)];
                for _ in 0..order {
                    let (u, v) = uv.last().unwrap().clone();
                    uv.push((u.mul(&zp).add(&v.mul(&zq).mul(&dd)), u.mul(&zq).add(&v.mul(&zp))));
                }
                let mut c_found = None;
                for dc in 0..=6i64 {
                    // C = C₁ + √δ·C₂: the rational part and the √δ part of Σ Zʲ·Pⱼ·C(n + j),
                    // stacked into one polynomial (the √δ part times n^K)
                    let big_k = big_p.iter().map(|p| p.deg()).max().unwrap_or(0) + dc + 2;
                    let nk = Pl::new((0..=big_k).map(|i| if i == big_k { R::one() } else { R::zero() }).collect::<Vec<_>>());
                    let mono = |e: i64, j: usize| shift(&Pl::new((0..=e).map(|i| if i == e { R::one() } else { R::zero() }).collect::<Vec<_>>()), j as i64);
                    let part = |e: i64, w: &dyn Fn(usize) -> Num| (0..=order).fold(Pl::zero(), |acc: Rp, j| acc.add(&big_p[j].mul(&mono(e, j)).mul(&Pl::new(vec![R::num(w(j))]))));
                    let mut cols: Vec<Rp> = Vec::new();
                    for e in 0..=dc {
                        cols.push(part(e, &|j| uv[j].0.clone()).add(&nk.mul(&part(e, &|j| uv[j].1.clone()))));
                    }
                    for e in 0..=dc {
                        cols.push(part(e, &|j| uv[j].1.mul(&dd)).add(&nk.mul(&part(e, &|j| uv[j].0.clone()))));
                    }
                    if let Some(v) = null_space(&cols).into_iter().next() {
                        let w = (dc + 1) as usize;
                        c_found = Some((Pl::new(v[..w].to_vec()), Pl::new(v[w..].to_vec())));
                        break;
                    }
                }
                let Some((c1, c2)) = c_found else { continue };
                let ratio = zexpr * ctx.expr(&from_poly(&a, XV).div(&from_poly(&b, XV)));
                let c = ctx.expr(&from_poly(&c1, XV)) + Expr::num(dd.clone()).sqrt() * ctx.expr(&from_poly(&c2, XV));
                found.push((crate::algebra::cancel(&ratio), crate::algebra::expand(&c)));
            }
            if BROKEN.with(|b| b.get()) {
                return None;
            }
        }
    }
    Some(found)
}

/// The roots `p ± q·√δ` (`δ` a whole number without square factors) of the
/// irreducible quadratic factors of a polynomial with rational coefficients.
fn quadratic_roots(zpoly: &Rp) -> Vec<(Num, Num, Num)> {
    let Some(cs) = zpoly.0.iter().map(|c| c.as_num()).collect::<Option<Vec<Num>>>() else { return Vec::new() };
    let (_, fs) = factor_upoly(&UPoly::new(cs));
    let mut out = Vec::new();
    for (f, _) in fs.iter().filter(|(f, _)| f.deg() == 2) {
        // z² + b·z + c: z = −b/2 ± √(b² − 4c)/2
        let f = f.monic();
        let (b, c) = (f.0[1].clone(), f.0[0].clone());
        let disc = b.mul(&b).sub(&c.mul(Num::int(4)));
        // √disc = s·√δ with δ squarefree
        let Some((s, dd)) = split_square(&disc) else { continue };
        let p = b.neg().div(Num::int(2));
        for sign in [1, -1] {
            out.push((p.clone(), s.mul(Num::int(sign)).div(Num::int(2)), dd.clone()));
        }
    }
    out
}

/// `q = s²·δ` with `δ` a whole number without square factors (small numbers only).
fn split_square(q: &Num) -> Option<(Num, Num)> {
    let (n, d) = (q.numer().as_integer()?, q.denom().as_integer()?);
    // q = n·d/d²
    let mut m = n.checked_mul(d)?;
    let sign = m.signum();
    m = m.abs();
    let (mut s, mut dd) = (1i128, 1i128);
    let mut p = 2i128;
    while p * p <= m && p < 100_000 {
        let mut e = 0;
        while m % p == 0 {
            m /= p;
            e += 1;
        }
        s *= p.pow(e / 2);
        if e % 2 == 1 {
            dd *= p;
        }
        p += 1;
    }
    if m >= 100_000 * 100_000 {
        return None;
    }
    dd *= m;
    Some((Num::int(s).div(Num::int(d)), Num::int(sign * dd)))
}

/// `p` with the symbols other than `n` set to numbers (`shift[i]` added to the `i`-th).
fn specialize(ctx: &Ctx, p: &Rp, n: &Expr, syms: &[Expr], shift: &[i128]) -> Option<UPoly> {
    let mut e = ctx.expr(&from_poly(p, XV));
    for (i, s) in syms.iter().enumerate() {
        e = crate::algebra::subs(&e, s, &Expr::num(Num::rat(7 + 11 * i as i128 + 3 * shift[i], 3)));
    }
    UPoly::from_expr(&crate::algebra::expand(&e), n)
}

/// The rational roots of a polynomial over ℚ.
fn rational_roots(p: &UPoly) -> Vec<Num> {
    let (_, fs) = factor_upoly(p);
    fs.iter().filter(|(f, _)| f.deg() == 1).map(|(f, _)| f.0[0].div(&f.0[1]).neg()).collect()
}

/// `p = lc·Π (n − rᵢ)` with each root `rᵢ` free of `n`, affine in the other symbols: a
/// root is fitted from the rational roots with the symbols at numbers (the base point and
/// one step in each symbol) and kept when `n − r` divides `p` exactly.
fn linear_roots(ctx: &mut Ctx, p: &Rp, n: &Expr) -> Option<(R, Vec<R>)> {
    let mut p = p.clone();
    let mut roots = Vec::new();
    while p.deg() > 0 {
        let root = if p.deg() == 1 {
            p.0[0].div(&p.0[1]).neg()
        } else {
            let syms: Vec<Expr> = ctx.expr(&from_poly(&p, XV)).symbols().into_iter().filter(|s| s != n).collect();
            if syms.len() > 3 || p.deg() > 6 {
                return None;
            }
            let zero = vec![0; syms.len()];
            let base = rational_roots(&specialize(ctx, &p, n, &syms, &zero)?);
            let steps: Vec<Vec<Num>> = (0..syms.len())
                .map(|i| {
                    let mut s = zero.clone();
                    s[i] = 1;
                    specialize(ctx, &p, n, &syms, &s).map(|u| rational_roots(&u))
                })
                .collect::<Option<_>>()?;
            let mut found = None;
            let total: usize = steps.iter().map(|s| s.len()).product();
            'search: for r0 in &base {
                for idx in 0..total.min(4096) {
                    // one candidate root per choice of a root at each step (a step adds 1)
                    let mut rest = idx;
                    let mut e = Expr::num(r0.clone());
                    for (i, sym) in syms.iter().enumerate() {
                        let c = steps[i][rest % steps[i].len()].sub(r0);
                        rest /= steps[i].len();
                        e = e + Expr::num(c) * (sym.clone() - Expr::num(Num::rat(7 + 11 * i as i128, 3)));
                    }
                    let r = ctx.conv(&e)?;
                    if p.divrem(&Pl::new(vec![r.neg(), R::one()])).1.is_zero() {
                        found = Some(r);
                        break 'search;
                    }
                }
            }
            found?
        };
        let lin = Pl::new(vec![root.neg(), R::one()]);
        p = exact_div(&p, &lin)?;
        roots.push(root);
    }
    Some((p.lc().clone(), roots))
}

/// `Γ(n + β)/Γ(n₀ + β)` (that is `Π_{m=n₀}^{n−1} (m + β)`) with factorials: `β` an integer,
/// a half-integer, or symbolic (then read as an integer).
fn gamma_ratio(beta: &Expr, n: &Expr, n0: i128) -> Option<Expr> {
    let fact = |e: Expr| Expr::pfun("factorial", vec![crate::algebra::simplify(&e)], vec![0]);
    match beta.as_num() {
        Some(b) if b.is_integer() => Some(fact(n.clone() + beta.clone() - Expr::one()) / fact(Expr::int(n0) + beta.clone() - Expr::one())),
        Some(b) if b.is_exact() && b.mul(Num::int(2)).is_integer() => {
            // Γ(x + 1/2) = (2x)!·√π/(4ˣ·x!)
            let j = b.sub(Num::rat(1, 2)).as_integer()?;
            let g = |x: Expr| fact(Expr::int(2) * x.clone()) / (Expr::pow(Expr::int(4), x.clone()) * fact(x));
            Some(g(n.clone() + Expr::int(j)) / g(Expr::int(n0 + j)))
        }
        Some(_) => None,
        None => Some(fact(n.clone() + beta.clone() - Expr::one()) / fact(Expr::int(n0) + beta.clone() - Expr::one())),
    }
}

/// `Π_{m=n₀}^{n−1} ρ(m)` for `ρ` rational in `n` with linear factors, and `n₀`: one more
/// than the largest integer zero or pole of `ρ` (at least 0).
pub fn hyper_product(rho: &Expr, n: &Expr, min_n0: i128) -> Option<(Expr, i128)> {
    fresh();
    let (mut ctx, _) = Ctx::build(n, &Expr::zero(), &[], &[], &[]).ok()?;
    let r = ctx.conv(rho)?;
    if r.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    let (num, den) = frac(&r, XV);
    let (lc_n, rn) = linear_roots(&mut ctx, &num, n)?;
    let (lc_d, rd) = linear_roots(&mut ctx, &den, n)?;
    let mut n0 = min_n0.max(0);
    for root in rn.iter().chain(&rd) {
        if let Some(v) = root.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer()) {
            n0 = n0.max(v + 1);
        }
    }
    let mut c = ctx.expr(&lc_n.div(&lc_d));
    let mut fs = Vec::new();
    for (root, up) in rn.iter().map(|r| (r, true)).chain(rd.iter().map(|r| (r, false))) {
        let r = ctx.expr(root);
        let g = if r.as_num().is_some() {
            gamma_ratio(&r.neg(), n, n0)?
        } else {
            // Π_{i=n₀}^{n−1} (i − r) = (−1)^(n−n₀)·(r − n₀)!/(r − n)! for a symbolic root
            c = c.neg();
            let fact = |e: Expr| Expr::pfun("factorial", vec![crate::algebra::simplify(&e)], vec![0]);
            fact(r.clone() - Expr::int(n0)) / fact(r - n.clone())
        };
        fs.push(if up { g } else { g.recip() });
    }
    let c = crate::algebra::simplify(&c);
    fs.push(Expr::pow(c, n.clone() - Expr::int(n0)));
    Some((Expr::mul(fs), n0))
}

#[cfg(test)]
mod hyper_tests {
    use super::*;

    /// Hyper with `Z` a quadratic irrationality: `y(n + 2) = y(n + 1) + y(n)`.
    #[test]
    fn hyper_over_quadratic_numbers() {
        let n = Expr::sym("n");
        let s = hyper(&[Expr::int(-1), Expr::int(-1), Expr::one()], &n);
        let shown: Vec<String> = s.iter().map(|(r, c)| format!("{r} {c}")).collect();
        assert_eq!(shown, ["1/2 + sqrt(5)/2 1", "1/2 - sqrt(5)/2 1"]);
        // rational roots as before
        assert_eq!(hyper(&[Expr::int(-2), Expr::int(-1), Expr::one()], &n).len(), 2);
    }
}
