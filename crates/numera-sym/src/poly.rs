//! Univariate polynomials over ℚ: arithmetic, GCD, square-free decomposition, numeric
//! roots, and factorization into irreducible factors over ℚ; plus [`factor`] for
//! expressions.

use crate::algebra::{cancel, expand_poly as expand, numden};
use crate::eval::Complex;
use crate::expr::{Expr, Node};
use crate::mpoly::{self, P};
use crate::num::Num;

/// Coefficients lowest power first, without trailing zeros.
#[derive(Clone, Debug, PartialEq)]
pub struct UPoly(pub Vec<Num>);

impl UPoly {
    pub fn new(mut c: Vec<Num>) -> UPoly {
        while c.last().is_some_and(|x| x.is_zero()) {
            c.pop();
        }
        UPoly(c)
    }
    pub fn constant(c: Num) -> UPoly {
        UPoly::new(vec![c])
    }
    /// `a·x + b`.
    pub fn linear(a: Num, b: Num) -> UPoly {
        UPoly::new(vec![b, a])
    }
    pub fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
    /// Degree (0 for the zero polynomial).
    pub fn deg(&self) -> usize {
        self.0.len().saturating_sub(1)
    }
    pub fn lc(&self) -> Num {
        self.0.last().cloned().unwrap_or(Num::ZERO)
    }
    pub fn is_exact(&self) -> bool {
        self.0.iter().all(|c| c.is_exact())
    }
    pub fn add(&self, o: &UPoly) -> UPoly {
        let n = self.0.len().max(o.0.len());
        UPoly::new((0..n).map(|i| self.0.get(i).cloned().unwrap_or(Num::ZERO).add(o.0.get(i).cloned().unwrap_or(Num::ZERO))).collect())
    }
    pub fn scale(&self, k: Num) -> UPoly {
        UPoly::new(self.0.iter().map(|c| c.mul(k.clone())).collect())
    }
    pub fn sub(&self, o: &UPoly) -> UPoly {
        self.add(&o.scale(Num::MINUS_ONE))
    }
    pub fn mul(&self, o: &UPoly) -> UPoly {
        if self.is_zero() || o.is_zero() {
            return UPoly(vec![]);
        }
        let mut c = vec![Num::ZERO; self.0.len() + o.0.len() - 1];
        for (i, a) in self.0.iter().enumerate() {
            for (j, b) in o.0.iter().enumerate() {
                c[i + j] = c[i + j].add(a.mul(b.clone()));
            }
        }
        UPoly::new(c)
    }
    /// Quotient and remainder.
    pub fn divrem(&self, d: &UPoly) -> (UPoly, UPoly) {
        let mut r = self.0.clone();
        if d.is_zero() || r.len() < d.0.len() {
            return (UPoly(vec![]), self.clone());
        }
        let mut q = vec![Num::ZERO; r.len() - d.0.len() + 1];
        let lc = d.lc();
        for k in (0..q.len()).rev() {
            let c = r[k + d.0.len() - 1].div(&lc);
            q[k] = c.clone();
            for (j, dc) in d.0.iter().enumerate() {
                r[k + j] = r[k + j].sub(c.mul(dc.clone()));
            }
            r[k + d.0.len() - 1] = Num::ZERO;
        }
        (UPoly::new(q), UPoly::new(r))
    }
    pub fn monic(&self) -> UPoly {
        if self.is_zero() {
            return self.clone();
        }
        self.scale(self.lc().recip())
    }
    pub fn gcd(&self, o: &UPoly) -> UPoly {
        self.gcd_primitive(o).monic()
    }
    /// The gcd as a primitive integer polynomial: a remainder sequence with the content
    /// removed at every step, which keeps exact coefficients from growing (plain Euclid
    /// over ℚ overflows quickly).
    pub fn gcd_primitive(&self, o: &UPoly) -> UPoly {
        if !self.is_exact() || !o.is_exact() {
            let (mut a, mut b) = (self.clone(), o.clone());
            while !b.is_zero() {
                let r = a.divrem(&b).1;
                a = b;
                b = r;
            }
            return a;
        }
        if coprime_mod_p(self, o) {
            return UPoly::constant(Num::ONE);
        }
        let prim = |p: &UPoly| if p.is_zero() { p.clone() } else { p.primitive().1 };
        let (mut a, mut b) = (prim(self), prim(o));
        while !b.is_zero() {
            let r = prim(&a.divrem(&b).1);
            a = b;
            b = r;
        }
        a
    }
    pub fn deriv(&self) -> UPoly {
        UPoly::new(self.0.iter().enumerate().skip(1).map(|(i, c)| c.mul(Num::int(i as i128))).collect())
    }
    pub fn eval(&self, x: Num) -> Num {
        self.0.iter().rev().fold(Num::ZERO, |acc, c| acc.mul(x.clone()).add(c.clone()))
    }
    pub fn eval_c(&self, z: Complex) -> Complex {
        self.0.iter().rev().fold(Complex::ZERO, |acc, c| acc.mul(z).add(Complex::real(c.to_f64())))
    }
    /// Content and primitive integer polynomial with a positive leading coefficient.
    pub fn primitive(&self) -> (Num, UPoly) {
        let mut g = Num::ZERO;
        for c in &self.0 {
            g = mpoly::rat_gcd(g, c.clone());
        }
        if g.is_zero() {
            return (Num::ONE, self.clone());
        }
        if self.lc().is_negative() {
            g = g.neg();
        }
        (g.clone(), self.scale(g.recip()))
    }
    pub fn to_expr(&self, x: &Expr) -> Expr {
        Expr::add(self.0.iter().enumerate().map(|(i, c)| Expr::num(c.clone()) * x.powi(i as i128)).collect())
    }
    /// The polynomial in `x` that `e` is, if its coefficients are numbers.
    pub fn from_expr(e: &Expr, x: &Expr) -> Option<UPoly> {
        let c = crate::algebra::coeffs(e, x)?;
        Some(UPoly::new(c.iter().map(|c| c.as_num()).collect::<Option<Vec<_>>>()?))
    }

    /// Square-free decomposition (Yun): monic factors with their multiplicities.
    pub fn squarefree(&self) -> Vec<(UPoly, usize)> {
        let a = if self.is_exact() { self.primitive().1 } else { self.monic() };
        if a.deg() == 0 {
            return vec![];
        }
        let b = a.deriv();
        let c = a.gcd_primitive(&b);
        let mut w = a.divrem(&c).0;
        let mut y = b.divrem(&c).0;
        let mut z = y.sub(&w.deriv());
        let mut out = Vec::new();
        let mut i = 1;
        while w.deg() > 0 && i < 1000 {
            let g = w.gcd_primitive(&z);
            if g.deg() > 0 {
                out.push((g.clone(), i));
            }
            w = w.divrem(&g).0;
            y = z.divrem(&g).0;
            z = y.sub(&w.deriv());
            i += 1;
        }
        out
    }

    /// All complex roots (Aberth–Ehrlich iteration, then Newton polishing).
    pub fn roots(&self) -> Vec<Complex> {
        let n = self.deg();
        if n == 0 {
            return vec![];
        }
        let a: Vec<f64> = self.0.iter().map(|c| c.to_f64()).collect();
        let lc = a[n];
        let monic: Vec<f64> = a.iter().map(|c| c / lc).collect();
        if n == 1 {
            return vec![Complex::real(-monic[0])];
        }
        // Fujiwara's bound 2·max |a_(n−k)/a_n|^(1/k): far tighter than 1 + max |a_k| for
        // polynomials with large coefficients, where starting too far out stalls the iteration
        let radius = (1..=n).fold(0.0f64, |m, k| m.max(monic[n - k].abs().powf(1.0 / k as f64))).max(1e-3);
        let p = |z: Complex| monic.iter().rev().fold(Complex::ZERO, |acc, c| acc.mul(z).add(Complex::real(*c)));
        let dp = |z: Complex| {
            monic.iter().enumerate().skip(1).rev().fold(Complex::ZERO, |acc, (i, c)| acc.mul(z).add(Complex::real(*c * i as f64)))
        };
        let mut z: Vec<Complex> = (0..n)
            .map(|k| {
                let t = 2.0 * std::f64::consts::PI * k as f64 / n as f64 + 0.4;
                Complex::new(radius * t.cos(), radius * t.sin())
            })
            .collect();
        for _ in 0..800 {
            let mut moved = 0.0f64;
            for i in 0..n {
                let pz = p(z[i]);
                if pz.abs() == 0.0 {
                    continue;
                }
                let ratio = pz.div(dp(z[i]));
                let mut s = Complex::ZERO;
                for j in 0..n {
                    if j != i {
                        s = s.add(Complex::ONE.div(z[i].sub(z[j])));
                    }
                }
                let w = ratio.div(Complex::ONE.sub(ratio.mul(s)));
                if w.re.is_finite() && w.im.is_finite() {
                    z[i] = z[i].sub(w);
                    moved = moved.max(w.abs() / (1.0 + z[i].abs()));
                }
            }
            if moved < 1e-15 {
                break;
            }
        }
        for zi in z.iter_mut() {
            for _ in 0..3 {
                let d = dp(*zi);
                if d.abs() == 0.0 {
                    break;
                }
                let step = p(*zi).div(d);
                if step.re.is_finite() && step.im.is_finite() {
                    *zi = zi.sub(step);
                }
            }
            if zi.im.abs() < 1e-12 * (1.0 + zi.re.abs()) {
                zi.im = 0.0;
            }
        }
        z.sort_by(|a, b| (a.im != 0.0).cmp(&(b.im != 0.0)).then(a.re.partial_cmp(&b.re).unwrap_or(std::cmp::Ordering::Equal)).then(b.im.partial_cmp(&a.im).unwrap_or(std::cmp::Ordering::Equal)));
        z
    }
}

/// Whether `a` and `b` are certainly coprime over ℚ: their images modulo a prime that
/// keeps both degrees have gcd 1 (a common factor over ℚ would survive the reduction).
fn coprime_mod_p(a: &UPoly, b: &UPoly) -> bool {
    fn md(x: i128, p: i128) -> i128 {
        x.rem_euclid(p)
    }
    fn inv(x: i128, p: i128) -> i128 {
        // Fermat: x^(p−2)
        let (mut r, mut b, mut e) = (1i128, md(x, p), p - 2);
        while e > 0 {
            if e & 1 == 1 {
                r = r * b % p;
            }
            b = b * b % p;
            e >>= 1;
        }
        r
    }
    let image = |u: &UPoly, p: i128| -> Option<Vec<i128>> {
        let v: Option<Vec<i128>> = u.0.iter().map(|c| c.mod_prime(p as u64).map(|x| x as i128)).collect();
        let v = v?;
        (v.last().is_some_and(|&l| l != 0)).then_some(v)
    };
    if a.deg() == 0 || b.deg() == 0 {
        return !a.is_zero() && !b.is_zero();
    }
    for p in [1_000_003i128, 998_244_353, 2_147_483_647] {
        let (Some(mut x), Some(mut y)) = (image(a, p), image(b, p)) else { continue };
        // Euclid over Z_p
        while !y.is_empty() {
            while x.len() >= y.len() {
                let k = x[x.len() - 1] * inv(y[y.len() - 1], p) % p;
                let off = x.len() - y.len();
                for (j, c) in y.iter().enumerate() {
                    x[off + j] = md(x[off + j] - k * c, p);
                }
                while x.last() == Some(&0) {
                    x.pop();
                }
                if x.is_empty() {
                    break;
                }
            }
            std::mem::swap(&mut x, &mut y);
        }
        return x.len() == 1;
    }
    false
}

/// The positive divisors of an integer, from its factorisation by trial division (primes
/// below 10⁵; a cofactor left over counts as one prime). For an integer beyond `i128` only
/// the small divisors. At most 4096 divisors.
fn divisors(n: &Num) -> Vec<i128> {
    let Some(n) = n.as_integer() else {
        let Some(r) = n.to_bigrat() else { return vec![1] };
        return (1..5_000u64).filter(|&d| r.num.rem_u64(d) == 0).map(|d| d as i128).collect();
    };
    let mut m = n.unsigned_abs();
    if m == 0 {
        return vec![1];
    }
    let mut factors: Vec<(u128, u32)> = Vec::new();
    let mut d: u128 = 2;
    while d < 100_000 && d * d <= m {
        let divides = match u64::try_from(m) {
            Ok(m64) => m64 % d as u64 == 0,
            Err(_) => m % d == 0,
        };
        if divides {
            let mut e = 0;
            while m % d == 0 {
                m /= d;
                e += 1;
            }
            factors.push((d, e));
        }
        d += if d == 2 { 1 } else { 2 };
    }
    if m > 1 {
        factors.push((m, 1));
    }
    let mut out: Vec<u128> = vec![1];
    for (p, e) in factors {
        let mut next = Vec::with_capacity(out.len() * (e as usize + 1));
        for &x in &out {
            let mut v = x;
            next.push(v);
            for _ in 0..e {
                v *= p;
                next.push(v);
            }
        }
        out = next;
        if out.len() > 4096 {
            break;
        }
    }
    let mut out: Vec<i128> = out.into_iter().filter_map(|x| i128::try_from(x).ok()).collect();
    out.sort();
    out.truncate(4096);
    out
}

/// Irreducible factors over ℚ of a square-free primitive integer polynomial (each returned
/// primitive with a positive leading coefficient).
pub fn factor_squarefree(p: &UPoly) -> Vec<UPoly> {
    let mut out = Vec::new();
    let mut q = p.primitive().1;
    if !q.is_exact() || q.deg() == 0 {
        return if q.deg() == 0 { out } else { vec![q] };
    }
    // x as a factor
    if q.0[0].is_zero() {
        out.push(UPoly::linear(Num::ONE, Num::ZERO));
        q = UPoly::new(q.0[1..].to_vec());
    }
    // Berlekamp–Zassenhaus; the numeric searches below are the fallback
    if q.deg() >= 2 {
        if let Some(fs) = crate::zassenhaus::factor(&q) {
            out.extend(fs.into_iter().map(|f| f.primitive().1));
            return out;
        }
    }
    // rational roots p/s with s | lc, found numerically and checked exactly
    let lc_divs = divisors(&q.lc().numer());
    let mut changed = true;
    while changed && q.deg() >= 1 {
        changed = false;
        if q.deg() == 1 {
            break;
        }
        for r in q.roots() {
            if r.im != 0.0 || !r.re.is_finite() {
                continue;
            }
            for &s in &lc_divs {
                let num = (r.re * s as f64).round();
                if num.abs() > 1e15 {
                    continue;
                }
                // exact trial division (evaluating at num/s can overflow into floats)
                let lin = UPoly::linear(Num::int(s), Num::int(-(num as i128))).primitive().1;
                let (quo, rem) = q.divrem(&lin);
                if rem.is_zero() && quo.is_exact() {
                    out.push(lin);
                    q = quo.primitive().1;
                    changed = true;
                    break;
                }
            }
            if changed {
                break;
            }
        }
    }
    if q.deg() == 0 {
        return out;
    }
    if q.deg() <= 3 {
        out.push(q);
        return out;
    }
    out.extend(split_by_root_subsets(&q));
    out
}

/// Factor a square-free integer polynomial without rational roots by trying products of
/// subsets of its numeric roots as candidate factors and checking them exactly.
fn split_by_root_subsets(q: &UPoly) -> Vec<UPoly> {
    let n = q.deg();
    if !(4..=24).contains(&n) {
        return vec![q.clone()];
    }
    let roots = q.roots();
    let mults = divisors(&q.lc().numer());
    let mut budget = 300_000usize;
    for k in 2..=n / 2 {
        let mut idx: Vec<usize> = (0..k).collect();
        loop {
            budget = budget.saturating_sub(1);
            if budget == 0 {
                return vec![q.clone()];
            }
            // product of (x - r_i)
            let mut g = vec![Complex::ONE];
            for &i in &idx {
                let mut ng = vec![Complex::ZERO; g.len() + 1];
                for (j, c) in g.iter().enumerate() {
                    ng[j + 1] = ng[j + 1].add(*c);
                    ng[j] = ng[j].sub(c.mul(roots[i]));
                }
                g = ng;
            }
            let scale = g.iter().fold(1.0f64, |m, c| m.max(c.abs()));
            if g.iter().all(|c| c.im.abs() < 1e-6 * scale) {
                for &m in &mults {
                    let coeffs: Vec<f64> = g.iter().map(|c| c.re * m as f64).collect();
                    if coeffs.iter().all(|c| c.abs() < 1e15 && (c - c.round()).abs() < 1e-6 * (1.0 + c.abs())) {
                        let cand = UPoly::new(coeffs.iter().map(|c| Num::int(c.round() as i128)).collect());
                        // a factor's constant term divides the constant term (cheap, and it rules
                        // out most candidates before the exact division)
                        if cand.0.is_empty() || !q.0[0].rem_int(&cand.0[0]).is_some_and(|r| r.is_zero()) {
                            continue;
                        }
                        let (quo, rem) = q.divrem(&cand);
                        if rem.is_zero() && quo.is_exact() && cand.deg() > 0 {
                            let mut out = split_by_root_subsets(&cand.primitive().1);
                            out.extend(split_by_root_subsets(&quo.primitive().1));
                            return out;
                        }
                    }
                }
            }
            // next combination
            let mut i = k;
            loop {
                if i == 0 {
                    break;
                }
                i -= 1;
                if idx[i] < n - k + i {
                    idx[i] += 1;
                    for j in i + 1..k {
                        idx[j] = idx[j - 1] + 1;
                    }
                    break;
                }
                if i == 0 {
                    idx.clear();
                }
            }
            if idx.is_empty() {
                break;
            }
        }
    }
    vec![q.clone()]
}

/// Full factorization over ℚ: `(constant, [(irreducible primitive factor, multiplicity)])`.
pub fn factor_upoly(p: &UPoly) -> (Num, Vec<(UPoly, usize)>) {
    if p.deg() == 0 || !p.is_exact() {
        return (p.lc(), if p.deg() == 0 { vec![] } else { vec![(p.clone(), 1)] });
    }
    let mut fs = Vec::new();
    for (g, m) in p.squarefree() {
        for f in factor_squarefree(&g.primitive().1) {
            fs.push((f, m));
        }
    }
    // the constant makes the leading coefficients agree
    let mut lc = Num::ONE;
    for (f, m) in &fs {
        lc = lc.mul(f.lc().powi(*m as i64));
    }
    // by degree; linear factors by their root, smallest first
    let root = |f: &UPoly| if f.deg() == 1 { f.0[0].div(&f.0[1]).neg().to_f64() } else { 0.0 };
    fs.sort_by(|a, b| a.0.deg().cmp(&b.0.deg()).then(root(&a.0).total_cmp(&root(&b.0))));
    (p.lc().div(lc), fs)
}

// ------------------------------------------------------------------ factor for expressions

/// Factor an expression: polynomials over ℚ in one variable into irreducible factors;
/// in several variables, common factors (content) and repeated factors are pulled out.
/// Rational functions are factored in numerator and denominator.
pub fn factor(e: &Expr) -> Expr {
    if let Node::Eq(a, b) = e.node() {
        return Expr::equation(factor(a), factor(b));
    }
    let c = cancel(e);
    let (n, d) = numden(&c);
    let fnum = factor_poly(&n);
    if d.is_one() {
        return fnum;
    }
    let fden = factor_poly(&d);
    Expr::mul_raw(vec![fnum, fden.recip()])
}

fn factor_poly(p: &Expr) -> Expr {
    let p = expand(p);
    if p.as_num().is_some() {
        return p;
    }
    let mut vars = Vec::new();
    if mpoly::kernels(&p, &mut vars).is_none() {
        return p;
    }
    vars.sort();
    if vars.len() == 1 {
        if let Some(u) = UPoly::from_expr(&p, &vars[0]) {
            if u.is_exact() {
                let (c, fs) = factor_upoly(&u);
                let mut parts = vec![Expr::num(c)];
                for (f, m) in fs {
                    parts.push(f.to_expr(&vars[0]).powi(m as i128));
                }
                return Expr::mul_raw(parts);
            }
        }
    }
    let Some(mp) = mpoly::from_expr(&p, &vars) else { return p };
    let mut parts = Vec::new();
    factor_mpoly(&mp, &vars, &mut parts);
    // split the square-free parts into irreducible factors
    let mut out = Vec::new();
    for part in parts {
        let (b, k) = part.base_exp();
        let many = vars.iter().filter(|v| !b.free_of(v)).count() >= 2;
        if many && matches!(b.node(), Node::Add(_)) && k.as_num().is_some() {
            // Hensel lifting; Kronecker substitution when it cannot decide
            let fs = crate::hensel::factors(&b, &vars).map(normalise_signs).unwrap_or_else(|| kronecker_split(&b, &vars));
            for f in fs {
                let f = if vars.iter().filter(|v| !f.free_of(v)).count() < 2 && f.as_num().is_none() { factor_poly(&f) } else { f };
                out.push(Expr::pow(f, k.clone()));
            }
        } else {
            out.push(part);
        }
    }
    Expr::mul_raw(out)
}

/// Irreducible factors over ℚ of a square-free multivariate polynomial by Kronecker's
/// method: map `v₀ → z`, `v₁ → z^(D₀)`, `v₂ → z^(D₀D₁)`, … (`Dᵢ` = 1 + degree in `vᵢ`),
/// factor the univariate image, and try products of its factors, mapped back, as divisors.
/// The images of the true factors are such products, and the map is invertible on
/// polynomials within the degree bounds.
fn kronecker_split(p: &Expr, vars: &[Expr]) -> Vec<Expr> {
    let vs: Vec<Expr> = vars.iter().filter(|v| !p.free_of(v)).cloned().collect();
    let mut radix = Vec::new();
    for v in &vs {
        match crate::algebra::coeffs(p, v) {
            Some(c) => radix.push(c.len() as u64),
            None => return vec![p.clone()],
        }
    }
    let mut weights = Vec::new();
    let mut w: u64 = 1;
    for d in &radix {
        weights.push(w);
        w = match w.checked_mul(*d) {
            Some(x) if x <= 40 => x,
            _ => return vec![p.clone()], // the image would be too large
        };
    }
    let z = Expr::sym("\u{1}kz");
    let pairs: Vec<(Expr, Expr)> = vs.iter().zip(&weights).map(|(v, w)| (v.clone(), z.powi(*w as i128))).collect();
    let Some(img) = UPoly::from_expr(&expand(&crate::algebra::subs_many(p, &pairs)), &z) else { return vec![p.clone()] };
    if !img.is_exact() {
        return vec![p.clone()];
    }
    let (_, fs) = factor_upoly(&img);
    let mut pieces: Vec<UPoly> = Vec::new();
    for (f, m) in fs {
        for _ in 0..m {
            pieces.push(f.clone());
        }
    }
    if pieces.len() < 2 || pieces.len() > 16 {
        return vec![p.clone()];
    }
    let invert = |g: &UPoly| -> Option<Expr> {
        let mut terms = Vec::new();
        for (e, c) in g.0.iter().enumerate() {
            if c.is_zero() {
                continue;
            }
            let mut rem = e as u64;
            let mut mono = vec![Expr::num(c.clone())];
            for (v, d) in vs.iter().zip(&radix) {
                mono.push(v.powi((rem % d) as i128));
                rem /= d;
            }
            if rem != 0 {
                return None;
            }
            terms.push(Expr::mul(mono));
        }
        Some(Expr::add(terms))
    };
    let mut rest = p.clone();
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    let mut size = 1;
    while size * 2 <= used.iter().filter(|u| !**u).count() {
        let free: Vec<usize> = (0..pieces.len()).filter(|&i| !used[i]).collect();
        let mut found = None;
        for combo in combinations(&free, size) {
            let g = combo.iter().fold(UPoly::constant(Num::ONE), |acc, &i| acc.mul(&pieces[i])).primitive().1;
            let Some(c) = invert(&g) else { continue };
            if vs.iter().all(|v| c.free_of(v)) {
                continue;
            }
            let (q, d) = numden(&cancel(&(rest.clone() / c.clone())));
            if vs.iter().all(|v| d.free_of(v)) {
                found = Some((combo, c, q / d));
                break;
            }
        }
        match found {
            Some((combo, c, q)) => {
                for i in combo {
                    used[i] = true;
                }
                out.push(c);
                rest = expand(&q);
            }
            None => size += 1,
        }
    }
    if out.is_empty() {
        return vec![p.clone()];
    }
    // the last factor carries the constant; every factor reads with a positive leading term
    out.push(rest);
    normalise_signs(out)
}

/// Integer coefficients and a positive leading term for every factor; the constants
/// collected in front.
fn normalise_signs(fs: Vec<Expr>) -> Vec<Expr> {
    let mut out = Vec::new();
    let mut k = Num::ONE;
    for f in fs {
        if let Some(n) = f.as_num() {
            k = k.mul(n);
            continue;
        }
        // clear denominators and the numeric content
        let ts = expand(&f).terms();
        let cs: Vec<Num> = ts.iter().map(|t| t.split_coeff().0).collect();
        let scale = if cs.iter().all(|c| c.is_exact()) { crate::num::content(&cs).recip() } else { Num::ONE };
        k = k.div(&scale);
        out.push(expand(&(Expr::num(scale) * f)));
    }
    let mut negative = k.is_negative();
    if negative {
        k = k.neg();
    }
    for f in out.iter_mut() {
        if leading_negative(f) {
            *f = expand(&f.neg());
            negative = !negative;
        }
    }
    if negative {
        k = k.neg();
    }
    if !k.is_one() {
        out.insert(0, Expr::num(k));
    }
    out
}

/// Whether the term of highest total degree (the one printed first) has a minus sign.
fn leading_negative(f: &Expr) -> bool {
    let deg = |t: &Expr| -> i128 { t.factors().iter().filter(|x| !x.is_constant()).map(|x| x.base_exp().1.as_num().and_then(|n| n.as_integer()).unwrap_or(1)).sum() };
    let ts = expand(f).terms();
    let top = ts.iter().map(deg).max().unwrap_or(0);
    ts.iter().filter(|t| deg(t) == top).max_by(|a, b| b.split_coeff().1.cmp(&a.split_coeff().1)).is_some_and(|t| t.is_negative_term())
}

fn combinations(items: &[usize], k: usize) -> Vec<Vec<usize>> {
    if k == 0 {
        return vec![vec![]];
    }
    let mut out = Vec::new();
    for (i, &x) in items.iter().enumerate() {
        for mut rest in combinations(&items[i + 1..], k - 1) {
            rest.insert(0, x);
            out.push(rest);
            if out.len() > 20_000 {
                return out;
            }
        }
    }
    out
}

/// Content (recursively) and square-free parts of a multivariate polynomial.
fn factor_mpoly(p: &P, vars: &[Expr], out: &mut Vec<Expr>) {
    let P::V(l, _) = p else {
        out.push(mpoly::to_expr(p, vars));
        return;
    };
    let l = *l;
    let cont = p.content();
    let prim = p.div_exact(&cont).unwrap_or_else(|| p.clone());
    // content with respect to v_l is a polynomial in later variables
    if matches!(cont, P::C(_)) {
        let c = p.num_content();
        out.push(Expr::num(c.clone()));
        squarefree_mpoly(&p.scale(c.recip()), l, vars, out);
    } else {
        factor_mpoly(&cont, vars, out);
        squarefree_mpoly(&prim, l, vars, out);
    }
}

fn squarefree_mpoly(p: &P, l: usize, vars: &[Expr], out: &mut Vec<Expr>) {
    if matches!(p, P::C(_)) {
        out.push(mpoly::to_expr(p, vars));
        return;
    }
    // square-free when an image in v_l alone keeps its degree and is square-free (a repeated
    // factor of positive degree in v_l would survive the evaluation); skips the costly gcd
    if image_squarefree(p, l, vars) {
        out.push(split_monomial_factors(p, vars));
        return;
    }
    // a lone variable power v^k
    let a = p.clone();
    let b = a.deriv(l);
    let c = mpoly::gcd(&a, &b);
    if matches!(c, P::C(_)) {
        out.push(split_monomial_factors(p, vars));
        return;
    }
    let mut w = a.div_exact(&c).unwrap_or_else(|| a.clone());
    let mut y = b.div_exact(&c).unwrap_or_else(|| b.clone());
    let mut z = y.sub(&w.deriv(l));
    let mut i = 1i128;
    let mut acc = P::one();
    while !matches!(w, P::C(_)) && i < 100 {
        let g = mpoly::gcd(&w, &z);
        if !matches!(g, P::C(_)) {
            out.push(split_monomial_factors(&g.primitive(), vars).powi(i));
            acc = acc.mul(&pow_p(&g.primitive(), i as usize));
        }
        w = w.div_exact(&g).unwrap_or(w);
        y = z.div_exact(&g).unwrap_or(z);
        z = y.sub(&w.deriv(l));
        i += 1;
    }
    // remaining constant factor so that the product is exact
    if let Some(rest) = p.div_exact(&acc) {
        if !rest.is_one() {
            out.push(mpoly::to_expr(&rest, vars));
        }
    }
}

fn image_squarefree(p: &P, l: usize, vars: &[Expr]) -> bool {
    let e = mpoly::to_expr(p, vars);
    let d = p.deg_at(l);
    for pt in [[3i128, -2, 5, 7, -4, 2, 11, -3], [-5, 4, 2, -7, 3, 6, -2, 9]] {
        let pairs: Vec<(Expr, Expr)> = vars.iter().enumerate().filter(|(i, _)| *i != l).map(|(i, v)| (v.clone(), Expr::int(pt[i % pt.len()]))).collect();
        let img = expand(&crate::algebra::subs_many(&e, &pairs));
        if let Some(u) = UPoly::from_expr(&img, &vars[l]) {
            if u.is_exact() && u.deg() == d && u.gcd(&u.deriv()).deg() == 0 {
                return true;
            }
        }
    }
    false
}

fn pow_p(p: &P, k: usize) -> P {
    (0..k).fold(P::one(), |acc, _| acc.mul(p))
}

/// `x·(x + y)` instead of `x^2 + x·y` when every term shares a variable power.
fn split_monomial_factors(p: &P, vars: &[Expr]) -> Expr {
    let e = mpoly::to_expr(p, vars);
    let terms = e.terms();
    if terms.len() < 2 {
        return e;
    }
    let mut common: Option<Vec<(Expr, Num)>> = None;
    for t in &terms {
        let mut here = Vec::new();
        for f in t.factors() {
            if f.as_num().is_some() {
                continue;
            }
            let (b, x) = f.base_exp();
            if let Some(n) = x.as_num() {
                here.push((b, n));
            }
        }
        common = Some(match common {
            None => here,
            Some(c) => c
                .into_iter()
                .filter_map(|(b, n)| here.iter().find(|(b2, _)| *b2 == b).map(|(_, m)| (b, if n.cmp_value(m.clone()).is_le() { n } else { m.clone() })))
                .collect(),
        });
    }
    let common = common.unwrap_or_default();
    if common.is_empty() {
        return e;
    }
    let m = Expr::mul(common.iter().map(|(b, n)| Expr::pow(b.clone(), Expr::num(n.clone()))).collect());
    let rest = expand(&(e / m.clone()));
    Expr::mul_raw(vec![m, rest])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }

    #[test]
    fn multivariate_factors() {
        let (x, y) = (Expr::sym("x"), Expr::sym("y"));
        let f = |e: Expr| factor(&e).to_string();
        assert_eq!(f(x.powi(3) - y.powi(3)), "(x - y)*(x^2 + x*y + y^2)");
        assert_eq!(f(x.powi(4) - y.powi(4)), "(x + y)*(x - y)*(x^2 + y^2)");
        assert_eq!(f(x.powi(2) * y.clone() + x.clone() * y.powi(2) + x.clone() + y.clone()), "(x*y + 1)*(x + y)");
        assert_eq!(f(Expr::int(6) * x.powi(2) + Expr::int(5) * x.clone() * y.clone() - Expr::int(6) * y.powi(2)), "(3*x - 2*y)*(2*x + 3*y)");
        assert_eq!(f(x.powi(2) + y.powi(2)), "x^2 + y^2");
    }

    #[test]
    fn upoly_basics() {
        let p = UPoly::new(vec![Num::int(-1), Num::ZERO, Num::ONE]); // x^2 - 1
        let (q, r) = p.divrem(&UPoly::linear(Num::ONE, Num::ONE));
        assert_eq!(q, UPoly::linear(Num::ONE, Num::int(-1)));
        assert!(r.is_zero());
        let roots = p.roots();
        assert!((roots[0].re + 1.0).abs() < 1e-12 && (roots[1].re - 1.0).abs() < 1e-12);
    }

    #[test]
    fn factoring() {
        let f = |e: Expr| factor(&e).to_string();
        assert_eq!(f(x().powi(2) - Expr::one()), "(x - 1)*(x + 1)");
        assert_eq!(f(x().powi(3) - Expr::int(4) * x()), "x*(x - 2)*(x + 2)");
        assert_eq!(f(Expr::int(2) * x().powi(2) - Expr::int(2)), "2*(x - 1)*(x + 1)");
        assert_eq!(f(x().powi(2) + Expr::int(2) * x() + Expr::one()), "(x + 1)^2");
        assert_eq!(f(x().powi(4) + Expr::int(4)), "(x^2 - 2*x + 2)*(x^2 + 2*x + 2)");
        assert_eq!(f(x().powi(4) - Expr::one()), "(x - 1)*(x + 1)*(x^2 + 1)");
        assert_eq!(f(Expr::int(6) * x().powi(2) - x() - Expr::one()), "(2*x - 1)*(3*x + 1)");
        assert_eq!(f(Expr::one() - x().powi(2)), "-(x - 1)*(x + 1)");
        let y = Expr::sym("y");
        assert_eq!(f(x().powi(2) * &y + &x() * y.powi(2)), "x*y*(x + y)");
        assert_eq!(f(expand(&(x() + &y).powi(2))), "(x + y)^2");
        assert_eq!(f((x().powi(2) - Expr::one()) / (x().powi(2) + Expr::int(2) * x() + Expr::one())), "(x - 1)/(x + 1)");
    }
}
