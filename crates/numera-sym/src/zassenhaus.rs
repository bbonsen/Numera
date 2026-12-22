//! Univariate factorization over ℤ by the Berlekamp–Zassenhaus method: factor modulo a
//! small prime `p` (Cantor–Zassenhaus), lift the factors to a modulus `p^(2^j)` beyond the
//! Mignotte bound (Hensel, quadratically, along a binary tree), and recombine subsets of the
//! lifted factors into true factors, each checked by exact division.
//!
//! Exact numbers of any size (see [`crate::bigint`]) carry the lifted coefficients, so the
//! input coefficients need not fit in a machine word.

use crate::num::Num;
use crate::poly::UPoly;

// ------------------------------------------------------------------ polynomials over F_p

/// A polynomial over `F_p`, lowest power first, without trailing zeros (`p < 2³¹`).
type Fp = Vec<u64>;

fn trim(mut a: Fp) -> Fp {
    while a.last() == Some(&0) {
        a.pop();
    }
    a
}

fn pow_mod(mut b: u64, mut e: u64, p: u64) -> u64 {
    let mut r = 1;
    b %= p;
    while e > 0 {
        if e & 1 == 1 {
            r = r * b % p;
        }
        b = b * b % p;
        e >>= 1;
    }
    r
}

fn inv_mod(a: u64, p: u64) -> u64 {
    pow_mod(a, p - 2, p)
}

fn fp_sub(a: &Fp, b: &Fp, p: u64) -> Fp {
    let n = a.len().max(b.len());
    trim((0..n).map(|i| (a.get(i).copied().unwrap_or(0) + p - b.get(i).copied().unwrap_or(0)) % p).collect())
}

fn fp_mul(a: &Fp, b: &Fp, p: u64) -> Fp {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut c = vec![0u64; a.len() + b.len() - 1];
    for (i, &x) in a.iter().enumerate() {
        if x == 0 {
            continue;
        }
        for (j, &y) in b.iter().enumerate() {
            c[i + j] = (c[i + j] + x * y) % p;
        }
    }
    trim(c)
}

fn fp_divrem(a: &Fp, m: &Fp, p: u64) -> (Fp, Fp) {
    let mut r = a.clone();
    if r.len() < m.len() {
        return (vec![], r);
    }
    let il = inv_mod(*m.last().unwrap(), p);
    let mut q = vec![0u64; r.len() - m.len() + 1];
    while r.len() >= m.len() && !r.is_empty() {
        let off = r.len() - m.len();
        let k = r[r.len() - 1] * il % p;
        q[off] = k;
        for (j, &c) in m.iter().enumerate() {
            r[off + j] = (r[off + j] + p - k * c % p) % p;
        }
        r = trim(r);
    }
    (trim(q), r)
}

fn fp_rem(a: &Fp, m: &Fp, p: u64) -> Fp {
    fp_divrem(a, m, p).1
}

fn fp_monic(a: &Fp, p: u64) -> Fp {
    match a.last() {
        None => vec![],
        Some(&l) => {
            let il = inv_mod(l, p);
            a.iter().map(|&c| c * il % p).collect()
        }
    }
}

fn fp_gcd(a: &Fp, b: &Fp, p: u64) -> Fp {
    let (mut x, mut y) = (a.clone(), b.clone());
    while !y.is_empty() {
        let r = fp_rem(&x, &y, p);
        x = y;
        y = r;
    }
    fp_monic(&x, p)
}

/// `(s, t)` with `s·a + t·b = 1` for coprime `a`, `b`.
fn fp_bezout(a: &Fp, b: &Fp, p: u64) -> Option<(Fp, Fp)> {
    let (mut r0, mut r1) = (a.clone(), b.clone());
    let (mut s0, mut s1) = (vec![1u64], vec![]);
    let (mut t0, mut t1) = (vec![], vec![1u64]);
    while !r1.is_empty() {
        let (q, r) = fp_divrem(&r0, &r1, p);
        let s2 = fp_sub(&s0, &fp_mul(&q, &s1, p), p);
        let t2 = fp_sub(&t0, &fp_mul(&q, &t1, p), p);
        (r0, r1, s0, s1, t0, t1) = (r1, r, s1, s2, t1, t2);
    }
    if r0.len() != 1 {
        return None;
    }
    let il = inv_mod(r0[0], p);
    let sc = |v: &Fp| trim(v.iter().map(|&c| c * il % p).collect());
    Some((sc(&s0), sc(&t0)))
}

fn fp_powmod(b: &Fp, mut e: u64, m: &Fp, p: u64) -> Fp {
    let mut r = vec![1u64];
    let mut b = fp_rem(b, m, p);
    while e > 0 {
        if e & 1 == 1 {
            r = fp_rem(&fp_mul(&r, &b, p), m, p);
        }
        b = fp_rem(&fp_mul(&b, &b, p), m, p);
        e >>= 1;
    }
    r
}

fn fp_deriv(a: &Fp, p: u64) -> Fp {
    trim(a.iter().enumerate().skip(1).map(|(i, &c)| c * (i as u64 % p) % p).collect())
}

/// A small deterministic generator for the random splitting polynomials.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, p: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % p
    }
}

/// The monic irreducible factors of a monic square-free `f` over `F_p` (`p` odd):
/// distinct-degree, then equal-degree factorization.
fn factor_mod_p(f: &Fp, p: u64) -> Vec<Fp> {
    let mut out = Vec::new();
    let mut f = f.clone();
    let x = vec![0, 1];
    let mut h = x.clone();
    let mut d = 1;
    let mut rng = Lcg(0x5eed ^ p);
    while f.len() > 1 && 2 * d < f.len() {
        h = fp_powmod(&h, p, &f, p);
        let g = fp_gcd(&f, &fp_sub(&h, &x, p), p);
        if g.len() > 1 {
            equal_degree(&g, d, p, &mut rng, &mut out);
            f = fp_divrem(&f, &g, p).0;
            h = fp_rem(&h, &f, p);
        }
        d += 1;
    }
    if f.len() > 1 {
        out.push(fp_monic(&f, p));
    }
    out
}

/// Split `g`, a product of irreducibles of degree `d`, into them (Cantor–Zassenhaus).
fn equal_degree(g: &Fp, d: usize, p: u64, rng: &mut Lcg, out: &mut Vec<Fp>) {
    let n = g.len() - 1;
    if n == d {
        out.push(fp_monic(g, p));
        return;
    }
    loop {
        let a = trim((0..n).map(|_| rng.next(p)).collect());
        if a.len() < 2 {
            continue;
        }
        // a^((p^d − 1)/2) = (a·a^p·…·a^(p^(d−1)))^((p − 1)/2)
        let mut t = a.clone();
        let mut acc = a;
        for _ in 1..d {
            t = fp_powmod(&t, p, g, p);
            acc = fp_rem(&fp_mul(&acc, &t, p), g, p);
        }
        let b = fp_powmod(&acc, (p - 1) / 2, g, p);
        let c = fp_gcd(g, &fp_sub(&b, &vec![1], p), p);
        if c.len() > 1 && c.len() < g.len() {
            let rest = fp_divrem(g, &c, p).0;
            equal_degree(&c, d, p, rng, out);
            equal_degree(&rest, d, p, rng, out);
            return;
        }
    }
}

// ------------------------------------------------------------------ polynomials over ℤ/M

/// A polynomial over `ℤ/M` with representatives in `[0, M)`.
type Zp = Vec<Num>;

fn md(x: &Num, m: &Num) -> Num {
    let r = x.rem_int(m).unwrap_or(Num::ZERO);
    if r.is_negative() {
        r.add(m)
    } else {
        r
    }
}

/// The representative in `(−M/2, M/2]`.
fn symmetric(x: &Num, m: &Num) -> Num {
    let r = md(x, m);
    if r.mul(Num::int(2)).cmp_value(m) == std::cmp::Ordering::Greater {
        r.sub(m)
    } else {
        r
    }
}

fn ztrim(mut a: Zp) -> Zp {
    while a.last().is_some_and(|c| c.is_zero()) {
        a.pop();
    }
    a
}

fn zred(a: &[Num], m: &Num) -> Zp {
    ztrim(a.iter().map(|c| md(c, m)).collect())
}

fn zadd(a: &Zp, b: &Zp, m: &Num) -> Zp {
    let n = a.len().max(b.len());
    ztrim((0..n).map(|i| md(&a.get(i).cloned().unwrap_or(Num::ZERO).add(b.get(i).cloned().unwrap_or(Num::ZERO)), m)).collect())
}

fn zsub(a: &Zp, b: &Zp, m: &Num) -> Zp {
    let n = a.len().max(b.len());
    ztrim((0..n).map(|i| md(&a.get(i).cloned().unwrap_or(Num::ZERO).sub(b.get(i).cloned().unwrap_or(Num::ZERO)), m)).collect())
}

fn zmul(a: &Zp, b: &Zp, m: &Num) -> Zp {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut c = vec![Num::ZERO; a.len() + b.len() - 1];
    for (i, x) in a.iter().enumerate() {
        if x.is_zero() {
            continue;
        }
        for (j, y) in b.iter().enumerate() {
            c[i + j] = c[i + j].add(x.mul(y));
        }
    }
    zred(&c, m)
}

/// Division by a monic `h` over `ℤ/M`.
fn zdivrem(a: &Zp, h: &Zp, m: &Num) -> (Zp, Zp) {
    let mut r = a.clone();
    if r.len() < h.len() {
        return (vec![], r);
    }
    let mut q = vec![Num::ZERO; r.len() - h.len() + 1];
    while r.len() >= h.len() && !r.is_empty() {
        let off = r.len() - h.len();
        let k = r[r.len() - 1].clone();
        for (j, c) in h.iter().enumerate() {
            r[off + j] = md(&r[off + j].sub(k.mul(c)), m);
        }
        q[off] = k;
        r = ztrim(r);
    }
    (ztrim(q), r)
}

fn lift_fp(a: &Fp) -> Zp {
    a.iter().map(|&c| Num::int(c as i128)).collect()
}

/// One quadratic Hensel step (von zur Gathen & Gerhard, algorithm 15.10): from
/// `f ≡ g·h`, `s·g + t·h ≡ 1 (mod m)` with `h` monic to the same modulo `m²`.
fn hensel_step(f: &Zp, g: &Zp, h: &Zp, s: &Zp, t: &Zp, m2: &Num) -> (Zp, Zp, Zp, Zp) {
    let e = zsub(&zred(f, m2), &zmul(g, h, m2), m2);
    let (q, r) = zdivrem(&zmul(s, &e, m2), h, m2);
    let g1 = zadd(&zadd(g, &zmul(t, &e, m2), m2), &zmul(&q, g, m2), m2);
    let h1 = zadd(h, &r, m2);
    let b = zsub(&zadd(&zmul(s, &g1, m2), &zmul(t, &h1, m2), m2), &vec![Num::ONE], m2);
    let (c, d) = zdivrem(&zmul(s, &b, m2), &h1, m2);
    let s1 = zsub(s, &d, m2);
    let t1 = zsub(&zsub(t, &zmul(t, &b, m2), m2), &zmul(&c, &g1, m2), m2);
    (g1, h1, s1, t1)
}

/// `a⁻¹ mod p^(2^j)` by Newton's iteration from `a⁻¹ mod p`.
fn inverse_mod(a: &Num, p: u64, big: &Num) -> Num {
    let mut x = Num::int(inv_mod(a.mod_prime(p).unwrap_or(1), p) as i128);
    let mut m = Num::int(p as i128);
    while m.cmp_value(big) == std::cmp::Ordering::Less {
        m = m.mul(&m);
        x = md(&x.mul(Num::int(2).sub(a.mul(&x))), &m);
    }
    md(&x, big)
}

/// Lift `f ≡ lc(f)·Π facs (mod p)` to the monic factors modulo `big = p^(2^j)`.
fn lift_all(f: &Zp, facs: &[Fp], p: u64, big: &Num) -> Vec<Zp> {
    let lc = f.last().cloned().unwrap_or(Num::ONE);
    if facs.len() == 1 {
        let il = inverse_mod(&lc, p, big);
        return vec![zred(&f.iter().map(|c| c.mul(&il)).collect::<Vec<_>>(), big)];
    }
    let (left, right) = facs.split_at(facs.len() / 2);
    let lcp = lc.mod_prime(p).unwrap_or(0);
    let g0 = left.iter().fold(vec![lcp], |a, b| fp_mul(&a, b, p));
    let h0 = right.iter().fold(vec![1u64], |a, b| fp_mul(&a, b, p));
    let (s0, t0) = fp_bezout(&g0, &h0, p).expect("distinct factors modulo p are coprime");
    let (mut g, mut h, mut s, mut t) = (lift_fp(&g0), lift_fp(&h0), lift_fp(&s0), lift_fp(&t0));
    let mut m = Num::int(p as i128);
    while m.cmp_value(big) == std::cmp::Ordering::Less {
        m = m.mul(&m);
        (g, h, s, t) = hensel_step(f, &g, &h, &s, &t, &m);
    }
    let mut out = lift_all(&g, left, p, big);
    out.extend(lift_all(&h, right, p, big));
    out
}

// ------------------------------------------------------------------ the factorization

const PRIMES: [u64; 24] = [3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97];

/// The irreducible factors of a primitive square-free integer polynomial of degree ≥ 2 with
/// a nonzero constant term, or `None` when no suitable prime was found or the recombination
/// was too large.
pub(crate) fn factor(q: &UPoly) -> Option<Vec<UPoly>> {
    let n = q.deg();
    if n < 2 || !q.0.iter().all(|c| c.is_integer()) {
        return None;
    }
    // the prime with the fewest factors among the first few that keep q square-free
    let mut best: Option<(u64, Vec<Fp>)> = None;
    let mut tried = 0;
    for &p in &PRIMES {
        let Some(fp) = q.0.iter().map(|c| c.mod_prime(p)).collect::<Option<Vec<u64>>>() else { continue };
        let fp = trim(fp);
        if fp.len() != n + 1 {
            continue;
        }
        if fp_gcd(&fp, &fp_deriv(&fp, p), p).len() != 1 {
            continue;
        }
        let fs = factor_mod_p(&fp_monic(&fp, p), p);
        if fs.len() == 1 {
            return Some(vec![q.clone()]);
        }
        if best.as_ref().is_none_or(|(_, b)| fs.len() < b.len()) {
            best = Some((p, fs));
        }
        tried += 1;
        if tried == 5 {
            break;
        }
    }
    let (p, fs) = best?;
    // Mignotte: a factor's coefficients are at most 2ⁿ·‖q‖₂; with the leading coefficient
    // imposed, |lc|·2ⁿ·‖q‖₂; ‖q‖₂ ≤ (n + 1)·max|qᵢ|
    let max = q.0.iter().fold(Num::ZERO, |m, c| if c.abs().cmp_value(&m) == std::cmp::Ordering::Greater { c.abs() } else { m });
    let bound = Num::int(2).powi(n as i64 + 1).mul(Num::int(n as i128 + 1)).mul(max).mul(q.lc().abs());
    let mut big = Num::int(p as i128);
    while big.cmp_value(&bound) != std::cmp::Ordering::Greater {
        big = big.mul(&big);
    }
    let lifted = lift_all(&q.0, &fs, p, &big);
    recombine(q, &lifted, &big)
}

/// Zassenhaus recombination: subsets of the lifted factors, smallest first.
fn recombine(q: &UPoly, lifted: &[Zp], big: &Num) -> Option<Vec<UPoly>> {
    let mut f = q.clone();
    let mut rest: Vec<usize> = (0..lifted.len()).collect();
    let mut out = Vec::new();
    let mut budget = 1usize << 17;
    let mut k = 1;
    while 2 * k <= rest.len() {
        let mut found = None;
        let mut idx: Vec<usize> = (0..k).collect();
        'subsets: loop {
            budget = budget.checked_sub(1)?;
            let lc = f.lc();
            // the constant term of lc·Π must divide lc·f₀ (cheap, rules out most subsets)
            let c0 = idx.iter().fold(lc.clone(), |a, &i| md(&a.mul(&lifted[rest[i]][0]), big));
            let c0 = symmetric(&c0, big);
            let f0 = f.0[0].mul(&lc);
            if !c0.is_zero() && f0.rem_int(&c0).is_some_and(|r| r.is_zero()) {
                let g = idx.iter().fold(vec![lc.clone()], |a, &i| zmul(&a, &lifted[rest[i]], big));
                let g = UPoly::new(g.iter().map(|c| symmetric(c, big)).collect()).primitive().1;
                let (quo, r) = f.divrem(&g);
                if r.is_zero() && quo.0.iter().all(|c| c.is_integer()) {
                    found = Some((g, quo));
                    break 'subsets;
                }
            }
            // next k-subset of 0..rest.len()
            let m = rest.len();
            let mut i = k;
            loop {
                if i == 0 {
                    break 'subsets;
                }
                i -= 1;
                if idx[i] < m - k + i {
                    idx[i] += 1;
                    for j in i + 1..k {
                        idx[j] = idx[j - 1] + 1;
                    }
                    break;
                }
            }
        }
        match found {
            Some((g, quo)) => {
                out.push(g);
                f = quo.primitive().1;
                let used: Vec<usize> = idx.iter().map(|&i| rest[i]).collect();
                rest.retain(|i| !used.contains(i));
            }
            None => k += 1,
        }
    }
    if f.deg() > 0 {
        out.push(f);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(c: &[i128]) -> UPoly {
        UPoly::new(c.iter().map(|&x| Num::int(x)).collect())
    }

    #[test]
    fn factors_modulo_a_prime() {
        // x⁴ − 1 = (x − 1)(x + 1)(x² + 1) over F_7 (x² + 1 is irreducible there)
        let mut fs = factor_mod_p(&vec![6, 0, 0, 0, 1], 7);
        fs.sort();
        assert_eq!(fs, vec![vec![1, 0, 1], vec![1, 1], vec![6, 1]]);
    }

    #[test]
    fn swinnerton_dyer_and_big_coefficients() {
        // x⁴ − 10x² + 1 is irreducible over ℚ but splits modulo every prime
        assert_eq!(factor(&up(&[1, 0, -10, 0, 1])).unwrap().len(), 1);
        // (10¹⁸x² + 3)(x² − 7·10¹⁷x + 5)
        let a = UPoly::new(vec![Num::int(3), Num::ZERO, Num::int(1_000_000_000_000_000_000)]);
        let b = UPoly::new(vec![Num::int(5), Num::int(-700_000_000_000_000_000), Num::ONE]);
        let fs = factor(&a.mul(&b)).unwrap();
        assert_eq!(fs.len(), 2);
        assert!(fs.contains(&a) && fs.contains(&b));
    }
}
