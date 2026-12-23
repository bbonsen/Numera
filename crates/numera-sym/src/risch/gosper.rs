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

/// Solutions of `Σⱼ xⱼ·colⱼ = rhs` (coefficientwise in `k`), free unknowns set to 0.
fn solve_linear(cols: &[Rp], rhs: &Rp) -> Option<Vec<R>> {
    let rows_n = cols.iter().map(|c| c.0.len()).chain([rhs.0.len()]).max().unwrap_or(0);
    let at = |p: &Rp, i: usize| p.0.get(i).cloned().unwrap_or_else(R::zero);
    let m = cols.len();
    let mut rows: Vec<Vec<R>> = (0..rows_n).map(|i| cols.iter().map(|c| at(c, i)).chain([at(rhs, i)]).collect()).collect();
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
                for j in 0..=m {
                    let t = rows[r][j].mul(&f);
                    rows[i][j] = rows[i][j].sub(&t);
                }
            }
        }
        pivots.push(col);
        r += 1;
    }
    // an equation 0 = rhs ≠ 0 left over: no solution
    if rows[r..].iter().any(|row| !row[m].is_zero()) {
        return None;
    }
    let mut x = vec![R::zero(); m];
    for (i, &pc) in pivots.iter().enumerate() {
        x[pc] = rows[i][m].clone();
    }
    Some(x)
}

/// `z(k)` with `z(k + 1) − z(k) = t(k)` and `z/t` rational, if there is one.
pub fn gosper(t: &Expr, k: &Expr) -> Option<Expr> {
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
    // the Gosper form r = a/b·c(k + 1)/c(k)
    let (mut a, mut b, mut c) = (num, den, one_p());
    for h in shifts(&ctx, &a, &b, k)? {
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
    // a(k)·x(k + 1) − b(k − 1)·x(k) = c(k): the degree of x
    let b1 = shift(&b, -1);
    let (da, db) = (a.deg(), b1.deg());
    let dc = c.deg();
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
    if !(0..=40).contains(&dx) {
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
    let xs = solve_linear(&cols, &c)?;
    let x = Pl::new(xs);
    if x.is_zero() || BROKEN.with(|b| b.get()) {
        return None;
    }
    let y = from_poly(&b1.mul(&x), XV).div(&from_poly(&c, XV));
    // the rational factors of t join y, so that their poles and zeros cancel
    let (rat, other): (Vec<Expr>, Vec<Expr>) = t.factors().into_iter().partition(|f| is_rational(f, k));
    let y = y.mul(&ctx.conv(&Expr::mul(rat))?);
    Some(crate::algebra::cancel(&ctx.expr(&y)) * Expr::mul(other))
}
