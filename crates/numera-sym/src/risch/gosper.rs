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

/// Zeilberger's algorithm of order 1 for `S(n) = Σ_k F(n, k)`: `ρ(n)` with
/// `S(n + 1) = ρ(n)·S(n)` from a telescoper `λ₀·F(n, k) + λ₁·F(n + 1, k) = G(k + 1) − G(k)`
/// (`ρ = −λ₀/λ₁`). The recurrence holds when `G` vanishes at the ends of the sum (the
/// natural bounds of binomial sums); the caller checks the closed form numerically.
pub fn zeilberger(f: &Expr, n: &Expr, k: &Expr) -> Option<Expr> {
    if !matches!(k.node(), Node::Sym(_)) || !matches!(n.node(), Node::Sym(_)) || f.free_of(k) || f.free_of(n) {
        return None;
    }
    let rk = ratio(f, k)?;
    let rn = ratio(f, n)?;
    let (mut ctx, _) = Ctx::build(k, &Expr::zero(), &[], &[], &[]).ok()?;
    let rkr = ctx.conv(&rk)?;
    let rnr = ctx.conv(&rn)?;
    if rkr.is_zero() || rnr.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    // F(n + 1, k) = u/v·F(n, k); the term is (λ₀·v + λ₁·u)·F/v
    let (u, v) = frac(&rnr, XV);
    let fbar = rkr.mul(&from_poly(&v, XV)).div(&from_poly(&shift(&v, 1), XV));
    let (num, den) = frac(&fbar, XV);
    let tel = telescoper(&ctx, num, den, &[v, u], k)?;
    let (l0, l1) = (&tel.lambda[0], &tel.lambda[1]);
    if l1.is_zero() || l0.is_zero() {
        return None;
    }
    let rho = l0.div(l1).neg();
    if BROKEN.with(|b| b.get()) {
        return None;
    }
    Some(ctx.expr(&rho))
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
pub fn hyper_product(rho: &Expr, n: &Expr) -> Option<(Expr, i128)> {
    let (mut ctx, _) = Ctx::build(n, &Expr::zero(), &[], &[], &[]).ok()?;
    let r = ctx.conv(rho)?;
    if r.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    let (num, den) = frac(&r, XV);
    let (lc_n, rn) = linear_roots(&mut ctx, &num, n)?;
    let (lc_d, rd) = linear_roots(&mut ctx, &den, n)?;
    let mut n0 = 0i128;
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
