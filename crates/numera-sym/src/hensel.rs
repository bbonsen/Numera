//! Multivariate factorization over ℚ by Hensel lifting (Wang's method, without a modulus).
//!
//! A square-free polynomial `q(x, y₁, …, y_k)` is evaluated at `y = a`, the univariate
//! image is factored, and a split of the image factors into two groups is lifted back to
//! a factorization of `q` in all `y` at once (the ideal `(y − a)`), correcting by one total
//! degree per step. The leading coefficient `L(y)` of `q` in `x` is imposed on both
//! factors (lifting `L·q` instead of `q`), so the lift is unique and the primitive parts
//! are the true factors. A split of the image that does not come from a true
//! factorization fails the final exact check, and the next split is tried.

use std::collections::BTreeMap;

use crate::algebra::{cancel, coeffs, numden};
use crate::expr::Expr;
use crate::mpoly;
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};

type Mono = Vec<u32>;

/// A sparse polynomial: exponents (variable 0 is the main variable `x`) → coefficient.
#[derive(Clone, PartialEq, Debug)]
struct MP(BTreeMap<Mono, Num>);

impl MP {
    fn zero() -> MP {
        MP(BTreeMap::new())
    }
    fn add_term(&mut self, m: Mono, c: Num) {
        if c.is_zero() {
            return;
        }
        let e = self.0.entry(m.clone()).or_insert(Num::ZERO);
        *e = e.add(c);
        if e.is_zero() {
            self.0.remove(&m);
        }
    }
    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
    fn exact(&self) -> bool {
        self.0.values().all(|c| c.is_exact())
    }
    fn add(&self, o: &MP) -> MP {
        let mut r = self.clone();
        for (m, c) in &o.0 {
            r.add_term(m.clone(), c.clone());
        }
        r
    }
    fn sub(&self, o: &MP) -> MP {
        let mut r = self.clone();
        for (m, c) in &o.0 {
            r.add_term(m.clone(), c.neg());
        }
        r
    }
    fn mul(&self, o: &MP) -> MP {
        let mut r = MP::zero();
        for (a, x) in &self.0 {
            for (b, y) in &o.0 {
                r.add_term(a.iter().zip(b).map(|(i, j)| i + j).collect(), x.mul(y.clone()));
            }
        }
        r
    }
    fn deg(&self, i: usize) -> u32 {
        self.0.keys().map(|m| m[i]).max().unwrap_or(0)
    }
    /// Total degree in the variables other than `x`.
    fn rest_deg(&self) -> u32 {
        self.0.keys().map(|m| m[1..].iter().sum()).max().unwrap_or(0)
    }
    /// The leading coefficient in `x`, a polynomial in the other variables.
    fn lc0(&self) -> MP {
        let d = self.deg(0);
        let mut r = MP::zero();
        for (m, c) in &self.0 {
            if m[0] == d {
                let mut m = m.clone();
                m[0] = 0;
                r.add_term(m, c.clone());
            }
        }
        r
    }
    /// `v_i → v_i + a`.
    fn shift(&self, i: usize, a: Num) -> MP {
        if a.is_zero() {
            return self.clone();
        }
        let mut r = MP::zero();
        for (m, c) in &self.0 {
            let k = m[i];
            let mut binom = Num::ONE;
            for j in 0..=k {
                // C(k, j)·a^(k−j)·v^j
                let mut mm = m.clone();
                mm[i] = j;
                r.add_term(mm, c.mul(&binom).mul(a.powi((k - j) as i64)));
                binom = binom.mul(Num::int((k - j) as i128)).div(Num::int(j as i128 + 1));
            }
        }
        r
    }
    /// The terms of total degree `d` in the other variables, as `(monomial, poly in x)`.
    fn homogeneous(&self, d: u32) -> Vec<(Mono, UPoly)> {
        let mut by: BTreeMap<Mono, Vec<Num>> = BTreeMap::new();
        for (m, c) in &self.0 {
            if m[1..].iter().sum::<u32>() == d {
                let mut rest = m.clone();
                rest[0] = 0;
                let v = by.entry(rest).or_default();
                let k = m[0] as usize;
                if v.len() <= k {
                    v.resize(k + 1, Num::ZERO);
                }
                v[k] = c.clone();
            }
        }
        by.into_iter().map(|(m, v)| (m, UPoly::new(v))).collect()
    }
    /// `u(x)·mono`.
    fn from_upoly(u: &UPoly, mono: &Mono) -> MP {
        let mut r = MP::zero();
        for (k, c) in u.0.iter().enumerate() {
            let mut m = mono.clone();
            m[0] += k as u32;
            r.add_term(m, c.clone());
        }
        r
    }
    /// The value at `y = 0` as a polynomial in `x`.
    fn at_zero(&self) -> UPoly {
        let mut v = vec![Num::ZERO; self.deg(0) as usize + 1];
        for (m, c) in &self.0 {
            if m[1..].iter().all(|&e| e == 0) {
                v[m[0] as usize] = c.clone();
            }
        }
        UPoly::new(v)
    }
}

fn from_expr(e: &Expr, vars: &[Expr]) -> Option<MP> {
    let mut r = MP::zero();
    for t in crate::algebra::expand(e).terms() {
        let (c, rest) = t.split_coeff();
        let mut m = vec![0u32; vars.len()];
        for f in rest.factors() {
            if f.as_num().is_some() {
                continue;
            }
            let (b, k) = f.base_exp();
            let i = vars.iter().position(|v| *v == b)?;
            m[i] += u32::try_from(k.as_num()?.as_integer()?).ok()?;
        }
        r.add_term(m, c);
    }
    Some(r)
}

fn to_expr(p: &MP, vars: &[Expr]) -> Expr {
    Expr::add(
        p.0.iter()
            .map(|(m, c)| {
                let mut f = vec![Expr::num(c.clone())];
                for (v, &k) in vars.iter().zip(m) {
                    if k > 0 {
                        f.push(v.powi(k as i128));
                    }
                }
                Expr::mul(f)
            })
            .collect(),
    )
}

/// `s, t` with `s·a + t·b = 1` for coprime `a, b`.
fn bezout(a: &UPoly, b: &UPoly) -> Option<(UPoly, UPoly)> {
    let (mut r0, mut r1) = (a.clone(), b.clone());
    let (mut s0, mut s1) = (UPoly::constant(Num::ONE), UPoly::new(vec![]));
    let (mut t0, mut t1) = (UPoly::new(vec![]), UPoly::constant(Num::ONE));
    while !r1.is_zero() {
        let (q, r) = r0.divrem(&r1);
        let s2 = s0.sub(&q.mul(&s1));
        let t2 = t0.sub(&q.mul(&t1));
        (r0, r1, s0, s1, t0, t1) = (r1, r, s1, s2, t1, t2);
    }
    if r0.deg() != 0 || r0.is_zero() {
        return None;
    }
    let k = r0.lc().recip();
    Some((s0.scale(k.clone()), t0.scale(k)))
}

/// Lift `q ≡ g₀·h₀` at `y = 0` (with `lc_x(q)` imposed on both) to `L·q = g·h`; `g`.
fn lift(q: &MP, ug: &UPoly, uh: &UPoly) -> Option<MP> {
    let n = q.0.keys().next()?.len();
    let l = q.lc0();
    let big = l.mul(q);
    let l0 = l.at_zero().lc();
    let g0 = ug.scale(l0.div(ug.lc()));
    let h0 = uh.scale(l0.div(uh.lc()));
    let (dg, dh) = (g0.deg(), h0.deg());
    let zero: Mono = vec![0; n];
    let with_lc = |u: &UPoly, d: usize| {
        let mut low = u.clone();
        low.0.truncate(d);
        let mut lead = zero.clone();
        lead[0] = d as u32;
        MP::from_upoly(&UPoly::new(low.0), &zero).add(&l.mul(&MP::from_upoly(&UPoly::constant(Num::ONE), &lead)))
    };
    let mut g = with_lc(&g0, dg);
    let mut h = with_lc(&h0, dh);
    let (s, t) = bezout(&h0, &g0)?;
    for d in 1..=big.rest_deg() {
        let e = big.sub(&g.mul(&h));
        if e.is_zero() {
            break;
        }
        if !e.exact() || e.0.len() > 4000 {
            return None;
        }
        for (mono, c) in e.homogeneous(d) {
            let tau = c.mul(&s).divrem(&g0).1;
            let sigma = c.mul(&t).divrem(&h0).1;
            g = g.add(&MP::from_upoly(&tau, &mono));
            h = h.add(&MP::from_upoly(&sigma, &mono));
        }
    }
    (big.sub(&g.mul(&h)).is_zero()).then_some(g)
}

/// The primitive part of `g` as a polynomial in `x` (content: gcd of its coefficients).
fn primitive_in(g: &Expr, x: &Expr, vars: &[Expr]) -> Expr {
    let Some(cs) = coeffs(g, x) else { return g.clone() };
    let mut cont: Option<mpoly::P> = None;
    for c in cs.iter().filter(|c| !c.is_zero()) {
        let Some(p) = mpoly::from_expr(c, vars) else { return g.clone() };
        cont = Some(match cont {
            None => p,
            Some(a) => mpoly::gcd(&a, &p),
        });
    }
    match cont {
        Some(c) => cancel(&(g / &mpoly::to_expr(&c, vars))),
        None => g.clone(),
    }
}

/// Points to evaluate at: zero first, then small integers.
fn points(k: usize, count: usize) -> Vec<Vec<i128>> {
    let vals = [0i128, 1, -1, 2, -2, 3, -3, 5];
    let mut out = vec![vec![0; k]];
    let mut seed = 7u64;
    let mut tries = 0;
    while out.len() < count && tries < 200 {
        tries += 1;
        let p: Vec<i128> = (0..k)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                vals[(seed >> 33) as usize % vals.len()]
            })
            .collect();
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn subsets(r: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    fn rec(start: usize, r: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..r {
            cur.push(i);
            rec(i + 1, r, k, cur, out);
            cur.pop();
        }
    }
    rec(0, r, k, &mut cur, &mut out);
    out
}

/// One split of a square-free polynomial `p` in the variables `vars` (at least two of
/// them occur): `Some([p])` when it is irreducible, `Some([g, h])` with `p = g·h`, and
/// `None` when the method cannot decide (inexact numbers, too many image factors).
pub(crate) fn split(p: &Expr, vars: &[Expr]) -> Option<Vec<Expr>> {
    let vs: Vec<Expr> = vars.iter().filter(|v| !p.free_of(v)).cloned().collect();
    if vs.len() < 2 {
        return None;
    }
    // main variable: the one of least degree first
    let mut order: Vec<(u32, usize)> = Vec::new();
    {
        let mp = from_expr(p, &vs)?;
        for i in 0..vs.len() {
            order.push((mp.deg(i), i));
        }
    }
    order.sort();
    for &(_, mi) in &order {
        let mut ordered = vec![vs[mi].clone()];
        ordered.extend(vs.iter().enumerate().filter(|(i, _)| *i != mi).map(|(_, v)| v.clone()));
        let q = from_expr(p, &ordered)?;
        if !q.exact() {
            return None;
        }
        // content in the other variables first (an image cannot see it)
        let pp = primitive_in(p, &ordered[0], &ordered);
        let (cont, den) = numden(&cancel(&(p / &pp)));
        if vs.iter().any(|v| !cont.free_of(v)) && vs.iter().all(|v| den.free_of(v)) {
            return Some(vec![cancel(&(cont / den)), pp]);
        }
        let dx = q.deg(0);
        for pt in points(ordered.len() - 1, 12) {
            let mut shifted = q.clone();
            for (i, a) in pt.iter().enumerate() {
                shifted = shifted.shift(i + 1, Num::int(*a));
            }
            let u = shifted.at_zero();
            if u.deg() as u32 != dx || dx == 0 {
                continue;
            }
            if u.gcd(&u.deriv()).deg() > 0 {
                continue;
            }
            let (_, fs) = factor_upoly(&u);
            if fs.iter().any(|(_, m)| *m > 1) {
                continue;
            }
            let r = fs.len();
            if r == 1 {
                return Some(vec![p.clone()]);
            }
            if r > 10 {
                return None;
            }
            for k in 1..=r / 2 {
                for sub in subsets(r, k) {
                    if 2 * k == r && sub[0] != 0 {
                        continue;
                    }
                    let mut ug = UPoly::constant(Num::ONE);
                    let mut uh = UPoly::constant(Num::ONE);
                    for (i, (f, _)) in fs.iter().enumerate() {
                        if sub.contains(&i) {
                            ug = ug.mul(f);
                        } else {
                            uh = uh.mul(f);
                        }
                    }
                    let Some(mut g) = lift(&shifted, &ug, &uh) else { continue };
                    for (i, a) in pt.iter().enumerate() {
                        g = g.shift(i + 1, Num::int(-*a));
                    }
                    let ge = primitive_in(&to_expr(&g, &ordered), &ordered[0], &ordered);
                    let (h, den) = numden(&cancel(&(p / &ge)));
                    if vs.iter().all(|v| den.free_of(v)) {
                        return Some(vec![ge, cancel(&(h / den))]);
                    }
                }
            }
            // no split of the image lifts: irreducible
            return Some(vec![p.clone()]);
        }
    }
    None
}

/// All irreducible factors of a square-free `p` (repeated splitting), or `None`.
pub(crate) fn factors(p: &Expr, vars: &[Expr]) -> Option<Vec<Expr>> {
    let mut todo = vec![p.clone()];
    let mut out = Vec::new();
    let mut steps = 0;
    while let Some(f) = todo.pop() {
        steps += 1;
        if steps > 40 {
            return None;
        }
        if vars.iter().filter(|v| !f.free_of(v)).count() < 2 {
            out.push(f);
            continue;
        }
        let parts = split(&f, vars)?;
        if parts.len() == 1 {
            out.push(f);
        } else {
            todo.extend(parts);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use crate::algebra::expand;
    use crate::expr::Expr;
    use crate::poly::factor;

    #[test]
    fn hensel_factors() {
        let (x, y, z) = (Expr::sym("x"), Expr::sym("y"), Expr::sym("z"));
        let one = Expr::one;
        // the classic symmetric cubic
        let p = x.powi(3) + y.powi(3) + z.powi(3) - Expr::int(3) * &x * &y * &z;
        assert_eq!(factor(&p).to_string(), "(x + y + z)*(x^2 - x*y - x*z + y^2 - y*z + z^2)");
        // three factors in three variables, lifted from an expanded product
        let p = expand(&((x.powi(2) * &y + &z + one()) * (&x * z.powi(2) - &y + Expr::int(3)) * (&x + &y + &z)));
        assert_eq!(factor(&p).to_string(), "(x^2*y + z + 1)*(x*z^2 - y + 3)*(x + y + z)");
        // a repeated factor of higher degree
        let p = expand(&((x.powi(3) * y.powi(2) + Expr::int(2) * &y - &x).powi(2) * (&x * &y - one())));
        assert_eq!(factor(&p).to_string(), "(x*y - 1)*(x^3*y^2 - x + 2*y)^2");
        // x^6 - y^6 into four factors; x^2 + y^2 stays
        assert_eq!(factor(&(x.powi(6) - y.powi(6))).to_string(), "(x + y)*(x - y)*(x^2 - x*y + y^2)*(x^2 + x*y + y^2)");
        assert_eq!(factor(&(x.powi(2) + y.powi(2))).to_string(), "x^2 + y^2");
    }
}
