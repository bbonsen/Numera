//! The Risch algorithm for algebraic functions of one radical (Trager's plan, steps (a)
//! to (c), and (d) for square roots), and of square roots of several bases ([`Roots`]).
//!
//! The integrand lies in `K = ℚ(x)[Y]/(Yⁿ − G)`, with `G` a polynomial whose factors
//! have multiplicities below `n` and coprime to `n` together (so `Yⁿ − G` is
//! irreducible). The integrand's own radical `b^(1/n)` is `σ·Y` with `σ ∈ ℚ(x)`.
//!
//! In the basis `1, Y, …, Yⁿ⁻¹` the derivation is diagonal: `(a·Yᵏ)' = (a' + k·G'/(n·G)·a)·Yᵏ`.
//! The automorphism `Y ↦ ζ·Y` (`ζ` a primitive `n`-th root of unity) commutes with it, so
//! if `∫ f = v₀ + Σ cᵢ·log vᵢ` (Liouville) then each component `aₖ·Yᵏ` of `f` is
//! `(bₖ·Yᵏ)'` plus the `Yᵏ`-component of the logarithmic part, with `bₖ ∈ ℚ(x)`:
//!
//! - `k = 0` is a rational integral, always elementary;
//! - for `k ≥ 1` the rational part is the solution of the Risch differential equation
//!   `b' + k·G'/(n·G)·b = aₖ` in `ℚ(x)`, which takes the place of Hermite reduction in
//!   the integral basis (its poles, also at the ramified places and at infinity, come out
//!   of the same degree bounds);
//! - a logarithmic differential whose residues are all zero is zero (write it with
//!   coefficients independent over ℚ: each `vᵢ` then has no zeros or poles, so it is a
//!   constant). So when every residue of `aₖ·Yᵏ·dx` is zero and the equation has no
//!   solution, `∫ f` is not elementary. The residues are computed at the places over
//!   the roots of the denominator (in `ℚ(α)`, `α` a root of each irreducible factor) and
//!   over infinity; at a ramified place where `Yᵏ` has a fractional exponent there is
//!   none.
//! - otherwise, for a square root (`n = 2`) with every nonzero residue rational: the
//!   residues span one line `c·ℤ`, and the logarithmic part is
//!   `c/m·log((p + q·Y)/(p − q·Y))` for a function `p + q·Y` with zeros of order
//!   `m·q_P` at the places `P` (Trager's step (d): the divisor must be torsion; `m` is
//!   searched up to a bound). A place over an irrational root `α` takes part when its
//!   residue is rational (then `Y(α) ∈ ℚ(α)`), with its conditions split into coordinates.
//!   Then the remainder goes through the equation above.
//!
//! Each answer is checked numerically against the integrand before it is returned.

use super::*;

/// `ℚ(x)[Y]/(Yⁿ − G)` and the way back to the integrand's radical `base^(1/n) = σ·c·Y`.
#[derive(Clone)]
struct Field {
    n: usize,
    g: R,
    sigma: R,
    base: Expr,
    /// The base as a quotient of polynomials, for the answer.
    shown: Expr,
    x: Expr,
    /// A constant `c = s^(1/n)` taken out of `Y` ([`scaled_component`]); 1 otherwise.
    scale: Expr,
}

/// An element `Σ aₖ·Yᵏ`, `k < n`.
type Elt = Vec<R>;

impl Field {
    fn zero(&self) -> Elt {
        vec![R::zero(); self.n]
    }
    fn constant(&self, r: R) -> Elt {
        let mut v = self.zero();
        v[0] = r;
        v
    }
    fn add(&self, a: &Elt, b: &Elt) -> Elt {
        a.iter().zip(b).map(|(p, q)| p.add(q)).collect()
    }
    fn scale(&self, a: &Elt, r: &R) -> Elt {
        a.iter().map(|p| p.mul(r)).collect()
    }
    fn mul(&self, a: &Elt, b: &Elt) -> Elt {
        let mut out = self.zero();
        for (i, p) in a.iter().enumerate() {
            if p.is_zero() {
                continue;
            }
            for (j, q) in b.iter().enumerate() {
                if q.is_zero() {
                    continue;
                }
                let t = p.mul(q);
                if i + j >= self.n {
                    out[i + j - self.n] = out[i + j - self.n].add(&t.mul(&self.g));
                } else {
                    out[i + j] = out[i + j].add(&t);
                }
            }
        }
        out
    }
    /// `Yᵐ = G^⌊m/n⌋·Y^(m mod n)` for any integer `m`.
    fn y_pow(&self, m: i64) -> Elt {
        let n = self.n as i64;
        let mut v = self.zero();
        v[m.rem_euclid(n) as usize] = self.g.powi(m.div_euclid(n));
        v
    }
    /// `1/a`, through `s·a + t·(Yⁿ − G) = 1`.
    fn inv(&self, a: &Elt) -> Option<Elt> {
        let ap = Pl::new(a.clone());
        if ap.is_zero() {
            return None;
        }
        let mut m = vec![self.g.neg()];
        m.resize(self.n, R::zero());
        m.push(R::one());
        let (s, _, g) = ext_euclid(&ap, &Pl::new(m));
        if g.deg() != 0 || s.0.len() > self.n {
            return None;
        }
        let mut out = self.zero();
        for (i, c) in s.0.into_iter().enumerate() {
            out[i] = c;
        }
        Some(out)
    }
    fn powi(&self, a: &Elt, k: i64) -> Option<Elt> {
        let b = if k < 0 { self.inv(a)? } else { a.clone() };
        let mut acc = self.constant(R::one());
        for _ in 0..k.unsigned_abs() {
            acc = self.mul(&acc, &b);
        }
        Some(acc)
    }
    /// The derivation: `(Σ aₖ·Yᵏ)' = Σ (aₖ' + k·G'/(n·G)·aₖ)·Yᵏ`.
    fn d(&self, ctx: &Ctx, a: &Elt) -> Elt {
        let lg = ctx.d(&self.g).div(&self.g);
        a.iter()
            .enumerate()
            .map(|(k, c)| ctx.d(c).add(&c.mul(&lg).scale(&Num::rat(k as i128, self.n as i128))))
            .collect()
    }
    fn conv(&self, ctx: &mut Ctx, e: &Expr) -> Option<Elt> {
        if e.free_of(&self.x) {
            return Some(self.constant(ctx.conv(e)?));
        }
        match e.node() {
            Node::Add(v) => {
                let mut acc = self.zero();
                for t in v {
                    acc = self.add(&acc, &self.conv(ctx, t)?);
                }
                Some(acc)
            }
            Node::Mul(v) => {
                let mut acc = self.constant(R::one());
                for t in v {
                    acc = self.mul(&acc, &self.conv(ctx, t)?);
                }
                Some(acc)
            }
            Node::Pow(b, k) if *b == self.base && !k.is_integer() => {
                // base^(m/n) = σᵐ·Yᵐ
                let m = k.as_num()?.mul(Num::int(self.n as i128)).as_integer()?;
                if m.abs() > 64 * self.n as i128 {
                    return None;
                }
                Some(self.scale(&self.y_pow(m as i64), &self.sigma.powi(m as i64)))
            }
            Node::Pow(b, k) if k.is_integer() => {
                let k = k.as_num()?.as_integer()?;
                if k.abs() > 64 {
                    return None;
                }
                let b = self.conv(ctx, b)?;
                self.powi(&b, k as i64)
            }
            _ => Some(self.constant(ctx.conv(e)?)),
        }
    }
    /// `Yᵏ` as an expression: `base^(k/n)/(σ·c)ᵏ`.
    fn y_expr(&self, ctx: &Ctx, k: i64) -> Expr {
        Expr::pow(self.shown.clone(), Expr::num(Num::rat(k as i128, self.n as i128))) * ctx.expr(&self.sigma.powi(-k)) / Expr::pow(self.scale.clone(), Expr::int(k as i128))
    }
    fn expr(&self, ctx: &Ctx, a: &Elt) -> Expr {
        Expr::add(
            a.iter()
                .enumerate()
                .filter(|(_, c)| !c.is_zero())
                .map(|(k, c)| if k == 0 { ctx.expr(c) } else { ctx.expr(c) * self.y_expr(ctx, k as i64) })
                .collect(),
        )
    }
}

/// The radical of `e`: one base `b` (rational in `x`) under fractional exponents with
/// common denominator `n`.
fn find_radical(e: &Expr, x: &Expr, base: &mut Option<Expr>, n: &mut i128) -> Option<()> {
    if e.free_of(x) {
        return Some(());
    }
    match e.node() {
        Node::Sym(_) => Some(()),
        Node::Add(v) | Node::Mul(v) => v.iter().try_for_each(|t| find_radical(t, x, base, n)),
        Node::Pow(b, k) if k.free_of(x) && !matches!(b.node(), Node::Const(Const::E)) => {
            if k.is_integer() {
                return find_radical(b, x, base, n);
            }
            let q = k.as_num().filter(|q| q.is_exact())?;
            if !rational_in(b, x) || base.as_ref().is_some_and(|b0| b0 != b) {
                return None;
            }
            *base = Some(b.clone());
            *n = Num::int(*n).lcm(q.denom()).as_integer()?;
            (*n <= 12).then_some(())
        }
        _ => None,
    }
}

fn rational_in(e: &Expr, x: &Expr) -> bool {
    e.free_of(x)
        || match e.node() {
            Node::Sym(_) => true,
            Node::Add(v) | Node::Mul(v) => v.iter().all(|t| rational_in(t, x)),
            Node::Pow(b, k) => k.is_integer() && rational_in(b, x),
            _ => false,
        }
}

fn to_upoly(p: &Rp) -> Option<UPoly> {
    Some(UPoly::new(p.0.iter().map(|c| c.as_num()).collect::<Option<_>>()?))
}
fn from_upoly(p: &UPoly) -> Rp {
    Pl::new(p.0.iter().map(|c| R::num(c.clone())).collect())
}

/// The field for the radical of `f`, with `f` in it.
fn field_of(ctx: &mut Ctx, f: &Expr, x: &Expr) -> Option<(Field, Elt)> {
    let (mut base, mut n) = (None, 1);
    find_radical(f, x, &mut base, &mut n)?;
    let base = base?;
    let n = n as usize;
    if n < 2 {
        return None;
    }
    let (field, _) = radical(ctx, base, n, x)?;
    let e = field.conv(ctx, f)?;
    Some((field, e))
}

/// `ℚ(x)[Y]/(Yⁿ − G)` for `base^(1/n)`, and `G` as a polynomial.
fn radical(ctx: &mut Ctx, base: Expr, n: usize, x: &Expr) -> Option<(Field, UPoly)> {
    let b = ctx.conv(&base)?;
    // b = N/D: (N·Dⁿ⁻¹)^(1/n) = D·b^(1/n)
    let (num, den) = frac(&b, XV);
    let g0 = num.mul(&(0..n - 1).fold(one_p(), |acc, _| acc.mul(&den)));
    let g0u = to_upoly(&g0)?;
    if g0u.deg() == 0 {
        return None;
    }
    // pull out n-th powers: G0 = Hⁿ·G
    let mut h = UPoly::constant(Num::ONE);
    let mut common = n;
    for (p, e) in g0u.squarefree() {
        for _ in 0..e / n {
            h = h.mul(&p);
        }
        if e % n != 0 {
            common = gcd_usize(common, e % n);
        }
    }
    if common != 1 {
        // a perfect power under the root (Yⁿ − G reducible)
        return None;
    }
    let mut hn = UPoly::constant(Num::ONE);
    for _ in 0..n {
        hn = hn.mul(&h);
    }
    let (gq, rem) = g0u.divrem(&hn);
    if !rem.is_zero() {
        return None;
    }
    let g = from_poly(&from_upoly(&gq), XV);
    // base^(1/n) = H·Y/D... with Y = G^(1/n): b^(1/n) = (G0)^(1/n)/D = H·Y/D
    let sigma = from_poly(&from_upoly(&h), XV).div(&from_poly(&den, XV));
    let shown = ctx.expr(&b);
    Some((Field { n, g, sigma, base, shown, x: x.clone(), scale: Expr::one() }, gq))
}

fn gcd_usize(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd_usize(b, a % b)
    }
}

// ------------------------------------------------------------------ residues

/// `p(α + t)` as a polynomial in `t`.
fn shifted<F: Fld>(p: &Rp, alpha: &F, lift: &dyn Fn(&R) -> F) -> Pl<F> {
    let lin = Pl::new(vec![alpha.clone(), lift(&R::one())]);
    let mut acc: Pl<F> = Pl::zero();
    for c in p.0.iter().rev() {
        acc = acc.mul(&lin).add(&Pl::new(vec![lift(c)]));
    }
    acc
}

fn coef<F: Fld>(a: &[F], i: usize, zero: &F) -> F {
    a.get(i).cloned().unwrap_or_else(|| zero.clone())
}
fn ser_mul<F: Fld>(a: &[F], b: &[F], m: usize, zero: &F) -> Vec<F> {
    (0..m).map(|k| (0..=k).fold(zero.clone(), |acc, i| acc.fadd(&coef(a, i, zero).fmul(&coef(b, k - i, zero))))).collect()
}
fn ser_inv<F: Fld>(a: &[F], m: usize, zero: &F) -> Vec<F> {
    let a0 = a[0].finv();
    let mut out: Vec<F> = Vec::with_capacity(m);
    for k in 0..m {
        if k == 0 {
            out.push(a0.clone());
            continue;
        }
        let s = (1..=k).fold(zero.clone(), |acc, i| acc.fadd(&coef(a, i, zero).fmul(&out[k - i])));
        out.push(s.fmul(&a0).fneg());
    }
    out
}
/// `(a/a₀)^r` to order `m`, by the binomial series.
fn ser_pow<F: Fld>(a: &[F], r: &Num, m: usize, zero: &F, lift: &dyn Fn(&R) -> F) -> Vec<F> {
    let a0i = a[0].finv();
    let mut u: Vec<F> = (0..m).map(|i| coef(a, i, zero).fmul(&a0i)).collect();
    u[0] = zero.clone();
    let mut out: Vec<F> = vec![zero.clone(); m];
    out[0] = lift(&R::one());
    let mut term = out.clone();
    let mut binom = Num::ONE;
    for j in 1..m {
        term = ser_mul(&term, &u, m, zero);
        binom = binom.mul(r.sub(Num::int(j as i128 - 1))).div(Num::int(j as i128));
        let b = lift(&R::num(binom.clone()));
        for (o, t) in out.iter_mut().zip(&term) {
            *o = o.fadd(&t.fmul(&b));
        }
    }
    out
}

/// The residue at `t = 0` of `num(t)/den(t)·(h(t)/h(0))^r`, with `h(0) ≠ 0`.
fn laurent_residue<F: Fld>(num: &Pl<F>, den: &Pl<F>, h: &Pl<F>, r: &Num, lift: &dyn Fn(&R) -> F) -> Option<F> {
    let zero = lift(&R::zero());
    let m = den.0.iter().take_while(|c| c.fis_zero()).count();
    if m == 0 || num.is_zero() {
        return Some(zero);
    }
    let rest = &den.0[m..];
    if h.is_zero() || h.0[0].fis_zero() || m > 40 {
        return None;
    }
    let inv = ser_inv(rest, m, &zero);
    let pw = ser_pow(&h.0, r, m, &zero, lift);
    let s = ser_mul(&ser_mul(&num.0, &inv, m, &zero), &pw, m, &zero);
    Some(s[m - 1].clone())
}

/// A nonzero residue of `a·Yᵏ·dx`. Over a root `α` of an irreducible factor `P` of the
/// denominator, `a·Yᵏ` has residue `ρ·βᵏ` at the place with `Y(α) = β`, `ρ ∈ ℚ(α)` (`v`:
/// its coordinates in `1, α, …`); over infinity, `ρ·λᵏ` at the place where
/// `Y ~ λ·x^(δ/n)` (`P` is `None`).
#[derive(Clone, Debug)]
struct Res {
    p: Option<UPoly>,
    v: Vec<Num>,
}

/// The places with a nonzero residue of `a·Yᵏ·dx`, or `None` if unknown.
fn residues(field: &Field, a: &R, k: usize) -> Option<Vec<Res>> {
    let n = field.n;
    let mut out = Vec::new();
    let (an, ad) = frac(a, XV);
    let (gp, _) = frac(&field.g, XV);
    let r = Num::rat(k as i128, n as i128);
    let adu = to_upoly(&ad)?;
    let (_, fs) = factor_upoly(&adu);
    for (pf, mult) in fs {
        let pr = from_upoly(&pf);
        // the multiplicity of the factor in G
        let mut e = 0;
        let mut h = gp.clone();
        loop {
            let (q, rem) = h.divrem(&pr);
            if !rem.is_zero() {
                break;
            }
            h = q;
            e += 1;
        }
        if !(e * k).is_multiple_of(n) {
            // a fractional power of the local parameter: no residue
            continue;
        }
        let s = e * k / n;
        if mult <= s {
            continue;
        }
        // ã = a·P^s: numerator an·P^s, denominator ad
        let mut anum = an.clone();
        for _ in 0..s {
            anum = anum.mul(&pr);
        }
        if pf.deg() == 1 {
            let alpha = pf.0[0].div(&pf.0[1]).neg();
            let lift = |c: &R| c.clone();
            let al = R::num(alpha.clone());
            let rho = laurent_residue(&shifted(&anum, &al, &lift), &shifted(&ad, &al, &lift), &shifted(&h, &al, &lift), &r, &lift)?;
            if !rho.is_zero() {
                out.push(Res { p: Some(pf.monic()), v: vec![rho.as_num()?] });
            }
        } else {
            let f = std::rc::Rc::new(pr.monic());
            let lift = |c: &R| Alg { c: Pl::new(vec![c.clone()]), f: f.clone() };
            let al = Alg { c: Pl::new(vec![R::zero(), R::one()]), f: f.clone() };
            let rho = laurent_residue(&shifted(&anum, &al, &lift), &shifted(&ad, &al, &lift), &shifted(&h, &al, &lift), &r, &lift)?;
            if !rho.fis_zero() {
                let mut v: Vec<Num> = rho.c.0.iter().map(|c| c.as_num()).collect::<Option<_>>()?;
                v.resize(pf.deg(), Num::ZERO);
                out.push(Res { p: Some(pf.monic()), v });
            }
        }
    }
    // infinity: x = 1/s, a·Yᵏ·dx = −a(1/s)·s^(−δk/n − 2)·(Ĝ(s)/lc)^(k/n)·lc^(k/n)·ds
    let delta = gp.deg() as usize;
    if (delta * k).is_multiple_of(n) {
        let s0 = (delta * k / n) as i64;
        let rev = |p: &Rp| Pl::new(p.0.iter().rev().cloned().collect::<Vec<_>>());
        let v = ad.deg() - an.deg() - s0 - 2;
        if v < 0 {
            let num = rev(&an).neg();
            let den = rev(&ad).shift((-v) as usize);
            let lift = |c: &R| c.clone();
            let rho = laurent_residue(&num, &den, &rev(&gp), &r, &lift)?;
            if !rho.is_zero() {
                out.push(Res { p: None, v: vec![rho.as_num()?] });
            }
        }
    }
    Some(out)
}

// ------------------------------------------------------------------ logarithmic part

/// The places over the poles with their residues for `n = 2`: `(α, β, residue at (α, β))`
/// with `β ∈ ℚ(α)` (one logarithm with a rational coefficient needs the residue
/// rational, the same at the conjugate places), and `(λ, residue at ∞₊)`; then the
/// residues as `c·q` with whole `q`. None when a residue is not rational.
#[allow(clippy::type_complexity)]
fn residue_places(field: &Field, res: &[Res]) -> Option<(Vec<(Alg, Alg, Num)>, Option<(Num, Num)>, Num, Vec<i64>, i64)> {
    if field.n != 2 {
        return None;
    }
    let (gp, _) = frac(&field.g, XV);
    let gu = to_upoly(&gp)?;
    // over a root α of P the residue at (α, β) is ρ·β, so β = r/ρ with r² = ρ²·G(α)
    let mut fin: Vec<(Alg, Alg, Num)> = Vec::new();
    let mut inf: Option<(Num, Num)> = None;
    for r in res {
        match &r.p {
            Some(pf) => {
                let f = std::rc::Rc::new(from_upoly(pf));
                let lift = |c: &R| Alg { c: Pl::new(vec![c.clone()]), f: f.clone() };
                let al = Alg { c: Pl::new(vec![R::zero(), R::one()]).divrem(&f).1, f: f.clone() };
                let rho = Alg { c: Pl::new(r.v.iter().map(|c| R::num(c.clone())).collect()), f: f.clone() };
                let g_al = shifted(&gp, &al, &lift).0.first().cloned()?;
                let sq = rho.fmul(&rho).fmul(&g_al);
                if sq.c.deg() > 0 {
                    return None;
                }
                let res_r = rat_sqrt(&sq.c.0.first()?.as_num()?)?;
                let beta = rho.finv().fmul(&lift(&R::num(res_r.clone())));
                fin.push((al, beta, res_r));
            }
            None => {
                let lam = rat_sqrt(&gu.lc())?;
                inf = Some((lam.clone(), r.v[0].mul(&lam)));
            }
        }
    }
    let all: Vec<Num> = fin.iter().map(|f| f.2.clone()).chain(inf.iter().map(|i| i.1.clone())).collect();
    if all.is_empty() {
        return None;
    }
    let num_g = all.iter().fold(Num::ZERO, |acc, r| acc.gcd(r.numer()));
    let den_l = all.iter().fold(Num::ONE, |acc, r| acc.lcm(r.denom()));
    let c = num_g.div(&den_l);
    let qs: Vec<i64> = all.iter().map(|r| r.div(&c).as_integer().map(|v| v as i64)).collect::<Option<_>>()?;
    let qinf = if inf.is_some() { qs[fin.len()] } else { 0 };
    let qf = qs[..fin.len()].to_vec();
    Some((fin, inf, c, qf, qinf))
}

/// For `n = 2`: `c/m·log(w)`, `w = (p + q·Y)/(p − q·Y)`, whose residues are those of
/// `a·Y·dx` (places with rational coordinates only). Returns `c/m` and `p + q·Y`.
fn log_part(field: &Field, res: &[Res]) -> Option<(Num, Elt)> {
    log_part_for(field, res, &(1..=12).collect::<Vec<_>>(), 48)
}

/// [`log_part`] for the multiples `m` in `ms`, with at most `cap` zeros in all.
fn log_part_for(field: &Field, res: &[Res], ms: &[i64], cap: i64) -> Option<(Num, Elt)> {
    let (gp, _) = frac(&field.g, XV);
    let gu = to_upoly(&gp)?;
    let delta = gu.deg();
    let (fin, inf, c, qf, qinf) = residue_places(field, res)?;
    let qf = &qf[..];
    let lam = inf.as_ref().map(|i| i.0.clone());
    for &m in ms {
        let big_m: i64 = fin.iter().zip(qf).map(|(f, q)| f.0.f.deg() * m * q.abs()).sum();
        let mq = m * qinf;
        if big_m > cap {
            continue;
        }
        // the pole orders of p + q·Y: for odd δ one ramified place at infinity, where
        // ord p ≥ −M and ord(q·Y) = −2·deg q − δ ≥ −M; for even δ two places ∞±, with
        // pole orders (M ∓ m·q∞)/2
        let (dmax, dq) = if delta % 2 == 1 {
            if mq != 0 {
                continue;
            }
            (big_m / 2, (big_m - delta as i64).div_euclid(2))
        } else {
            if (big_m + mq.abs()) % 2 != 0 || (mq != 0 && lam.is_none()) {
                continue;
            }
            let dmax = (big_m + mq.abs()) / 2;
            (dmax, dmax - delta as i64 / 2)
        };
        if dq < 0 {
            continue;
        }
        let np = (dmax + 1) as usize;
        let nq = (dq + 1) as usize;
        let mut rows: Vec<Vec<Num>> = Vec::new();
        // zeros of p + q·Y of order m·|q_P| at the place (α, ±β) (and so at its
        // conjugates): each condition over ℚ(α) is one row per coordinate
        for ((alpha, beta, _), q) in fin.iter().zip(qf) {
            let order = (m * q.abs()) as usize;
            let sign = if *q > 0 { beta.clone() } else { beta.fneg() };
            let f = alpha.f.clone();
            let d = f.deg() as usize;
            let lift = |c: &R| Alg { c: Pl::new(vec![c.clone()]), f: f.clone() };
            let zero = lift(&R::zero());
            // Y(α + t) = sign·(G(α + t)/G(α))^(1/2)
            let gs = shifted(&gp, alpha, &lift);
            let ys: Vec<Alg> = ser_pow(&gs.0, &Num::rat(1, 2), order, &zero, &lift).iter().map(|c| c.fmul(&sign)).collect();
            // (α + t)^i
            let mut powers: Vec<Vec<Alg>> = Vec::new();
            let mut cur = vec![lift(&R::one())];
            for _ in 0..np.max(nq) {
                powers.push(cur.clone());
                let mut next = vec![zero.clone(); cur.len() + 1];
                for (i, c) in cur.iter().enumerate() {
                    next[i] = next[i].fadd(&c.fmul(alpha));
                    next[i + 1] = next[i + 1].fadd(c);
                }
                cur = next;
            }
            let at = |v: &Vec<Alg>, j: usize| v.get(j).cloned().unwrap_or_else(|| zero.clone());
            for t in 0..order {
                let mut row: Vec<Alg> = vec![zero.clone(); np + nq];
                for (i, slot) in row.iter_mut().enumerate().take(np) {
                    *slot = at(&powers[i], t);
                }
                for i in 0..nq {
                    row[np + i] = (0..=t).fold(zero.clone(), |acc, j| acc.fadd(&at(&powers[i], j).fmul(&ys[t - j])));
                }
                for k in 0..d {
                    rows.push(row.iter().map(|c| c.c.0.get(k).and_then(|r| r.as_num()).unwrap_or(Num::ZERO)).collect());
                }
            }
        }
        // at infinity: p + q·Y has a pole of order dmax − |mq| at ∞ with Y ~ s·λ·x^(δ/2),
        // s the sign of mq
        if mq != 0 {
            let lam = lam.clone()?;
            let sgn = if mq > 0 { lam.clone() } else { lam.neg() };
            let half = (delta / 2) as i64;
            let cut = mq.unsigned_abs() as usize;
            // Y = sgn·x^(δ/2)·S(1/x), S = (Ĝ(s)/lc)^(1/2)
            let rev = Pl::new(gp.0.iter().rev().cloned().collect::<Vec<_>>());
            let lift = |c: &R| c.clone();
            let ss: Vec<Num> = ser_pow(&rev.0, &Num::rat(1, 2), cut + nq + 1, &R::zero(), &lift).iter().map(|c| c.as_num()).collect::<Option<_>>()?;
            // the coefficient of x^e for e in dmax − cut + 1 ..= dmax must vanish
            for e in (dmax - cut as i64 + 1)..=dmax {
                let mut row = vec![Num::ZERO; np + nq];
                if e >= 0 && (e as usize) < np {
                    row[e as usize] = Num::ONE;
                }
                for i in 0..nq {
                    // q_i·x^(i + half − j)·S_j: j = i + half − e
                    let j = i as i64 + half - e;
                    if j >= 0 && (j as usize) < ss.len() {
                        row[np + i] = sgn.mul(&ss[j as usize]);
                    }
                }
                rows.push(row);
            }
        }
        let Some(sol) = nullvector(rows, np + nq) else { continue };
        let p = Pl::new(sol[..np].iter().map(|c| R::num(c.clone())).collect::<Vec<_>>());
        let q = Pl::new(sol[np..].iter().map(|c| R::num(c.clone())).collect::<Vec<_>>());
        if q.is_zero() {
            continue;
        }
        // integer coefficients, positive leading one (w = v/v̄ does not change)
        let cs: Vec<Num> = sol.iter().filter(|c| !c.is_zero()).cloned().collect();
        let l = cs.iter().fold(Num::ONE, |acc, c| acc.lcm(c.denom()));
        let g = cs.iter().fold(Num::ZERO, |acc, c| acc.gcd(c.mul(&l).numer()));
        let mut k = l.div(&g);
        if q.lc().as_num().is_some_and(|c| c.is_negative()) {
            k = k.neg();
        }
        let kr = R::num(k);
        if fin.iter().any(|f| f.0.f.deg() > 1) {
            trace("algebraic: a logarithm with zeros at irrational places");
        }
        return Some((c.div(Num::int(m as i128)), vec![from_poly(&p, XV).mul(&kr), from_poly(&q, XV).mul(&kr)]));
    }
    None
}

// ------------------------------------------------------------------ torsion modulo primes

/// What reduction modulo primes says about the divisor `D` of the logarithmic part.
enum Torsion {
    /// Two primes give different orders: `D` is not torsion.
    Not(i128, i64, i128, i64),
    /// Every prime tried gives this order.
    Order(i64),
    Unknown,
}

fn ppow(mut b: i128, mut e: i128, p: i128) -> i128 {
    let mut r = 1;
    b = b.rem_euclid(p);
    while e > 0 {
        if e & 1 == 1 {
            r = r * b % p;
        }
        b = b * b % p;
        e >>= 1;
    }
    r
}
fn pinv(a: i128, p: i128) -> i128 {
    ppow(a, p - 2, p)
}
fn pnum(q: &Num, p: i128) -> Option<i128> {
    let d = q.denom().as_integer()?.rem_euclid(p);
    (d != 0).then(|| q.numer().as_integer().map(|n| n.rem_euclid(p) * pinv(d, p) % p)).flatten()
}
fn peval(c: &[i128], x: i128, p: i128) -> i128 {
    c.iter().rev().fold(0, |acc, k| (acc * x + k) % p)
}
/// `√h` as a power series mod `p`, `h(0) = 1`.
fn psqrt(h: &[i128], m: usize, p: i128) -> Vec<i128> {
    let i2 = pinv(2, p);
    let mut s = vec![0; m];
    if m > 0 {
        s[0] = 1;
    }
    for k in 1..m {
        let mut acc = h.get(k).copied().unwrap_or(0);
        for i in 1..k {
            acc -= s[i] * s[k - i] % p;
        }
        s[k] = acc.rem_euclid(p) * i2 % p;
    }
    s
}
fn binom_p(n: usize, k: usize, p: i128) -> i128 {
    if k > n {
        return 0;
    }
    let mut r = 1;
    for i in 0..k {
        r = r * ((n - i) as i128 % p) % p * pinv((i + 1) as i128 % p, p) % p;
    }
    r
}
/// Whether the null space of `rows` mod `p` has a vector with a nonzero entry among
/// the columns `from..`.
fn null_reaches(mut rows: Vec<Vec<i128>>, cols: usize, from: usize, p: i128) -> bool {
    let mut piv = Vec::new();
    let mut r = 0;
    for c in 0..cols {
        let Some(i) = (r..rows.len()).find(|&i| rows[i][c] != 0) else { continue };
        rows.swap(r, i);
        let iv = pinv(rows[r][c], p);
        for v in rows[r].iter_mut() {
            *v = *v * iv % p;
        }
        for i in 0..rows.len() {
            if i != r && rows[i][c] != 0 {
                let f = rows[i][c];
                let (top, rest) = if i < r { let (a, b) = rows.split_at_mut(r); (&b[0], &mut a[i]) } else { let (a, b) = rows.split_at_mut(i); (&a[r], &mut b[0]) };
                for (x, y) in rest.iter_mut().zip(top.iter()) {
                    *x = (*x - f * y).rem_euclid(p);
                }
            }
        }
        piv.push(c);
        r += 1;
        if r == rows.len() {
            break;
        }
    }
    // a free column gives a basis vector: 1 there, −(entry) at each pivot of its rows
    (0..cols).filter(|c| !piv.contains(c)).any(|fc| fc >= from || piv.iter().enumerate().any(|(ri, &pc)| pc >= from && rows[ri][fc] != 0))
}

/// The order of `D` in the Jacobian of the reduction of `Y² = G` mod `p` (genus 1:
/// `deg G` 3 or 4), or None when `p` is not a good prime for it. `D` has zeros of order
/// `m·|q|` at `(a, ±β(a))` for the roots `a` of each place's polynomial, as in
/// [`log_part_for`], and `m·D` is principal when such a `p + q·Y` exists.
#[allow(clippy::type_complexity)]
fn order_mod(gu: &UPoly, fin: &[(Alg, Alg, Num)], qf: &[i64], inf: &Option<(Num, Num)>, qinf: i64, p: i128) -> Option<i64> {
    let delta = gu.deg();
    let g: Vec<i128> = gu.0.iter().map(|c| pnum(c, p)).collect::<Option<_>>()?;
    let lc = *g.last()?;
    if lc == 0 {
        return None;
    }
    // squarefree mod p: no common root of G and G' in F_p is not enough, so test the
    // discriminant through the resultant over F_p by brute gcd
    let dg: Vec<i128> = g.iter().enumerate().skip(1).map(|(i, c)| c * i as i128 % p).collect();
    if pgcd_deg(&g, &dg, p) > 0 {
        return None;
    }
    // the points
    let mut pts: Vec<(i128, i128, i64)> = Vec::new(); // (a, y, |q|) with the sign in y
    for ((al, beta, _), q) in fin.iter().zip(qf) {
        let pf: Vec<i128> = to_upoly(&al.f)?.0.iter().map(|c| pnum(c, p)).collect::<Option<_>>()?;
        let bc: Vec<i128> = beta.c.0.iter().map(|c| c.as_num().and_then(|v| pnum(&v, p))).collect::<Option<_>>()?;
        let roots: Vec<i128> = (0..p).filter(|&a| peval(&pf, a, p) == 0).collect();
        if roots.len() != pf.len() - 1 {
            return None;
        }
        for a in roots {
            let b = peval(&bc, a, p);
            if b == 0 || b * b % p != peval(&g, a, p) {
                return None;
            }
            pts.push((a, if *q > 0 { b } else { (p - b) % p }, q.abs()));
        }
    }
    let mut xs: Vec<i128> = pts.iter().map(|t| t.0).collect();
    xs.sort();
    xs.dedup();
    if xs.len() != pts.len() {
        return None;
    }
    let lam = match inf {
        Some((l, _)) => Some(pnum(l, p)?),
        None => None,
    };
    if lam == Some(0) {
        return None;
    }
    // #E(F_p): affine points and those at infinity
    let chi = |v: i128| if v == 0 { 0 } else if ppow(v, (p - 1) / 2, p) == 1 { 1 } else { -1 };
    let mut count: i64 = (0..p).map(|x| 1 + chi(peval(&g, x, p))).sum::<i64>();
    count += if delta == 3 { 1 } else { 1 + chi(lc) };
    let mut divisors: Vec<i64> = (1..=count).filter(|d| count % d == 0).collect();
    divisors.sort();
    for m in divisors {
        if m == 1 && pts.is_empty() {
            continue;
        }
        let big_m: i64 = pts.iter().map(|t| m * t.2).sum();
        let mq = m * qinf;
        let (dmax, dq) = if delta % 2 == 1 {
            if mq != 0 {
                return None;
            }
            (big_m / 2, (big_m - delta as i64).div_euclid(2))
        } else {
            if (big_m + mq.abs()) % 2 != 0 {
                continue;
            }
            let dmax = (big_m + mq.abs()) / 2;
            (dmax, dmax - delta as i64 / 2)
        };
        if dq < 0 || big_m > 400 {
            continue;
        }
        let (np, nq) = ((dmax + 1) as usize, (dq + 1) as usize);
        let mut rows: Vec<Vec<i128>> = Vec::new();
        for &(a, y, q) in &pts {
            let order = (m * q) as usize;
            // Y(a + t) = y·√(G(a + t)/G(a))
            let ga = peval(&g, a, p);
            let iga = pinv(ga, p);
            let shifted: Vec<i128> = (0..g.len()).map(|k| (k..g.len()).fold(0, |acc, i| (acc + g[i] * binom_p(i, k, p) % p * ppow(a, (i - k) as i128, p)) % p) * iga % p).collect();
            let ys: Vec<i128> = psqrt(&shifted, order, p).iter().map(|c| c * y % p).collect();
            let pw = |i: usize, t: usize| if t > i { 0 } else { binom_p(i, t, p) * ppow(a, (i - t) as i128, p) % p };
            for t in 0..order {
                let mut row = vec![0i128; np + nq];
                for (i, slot) in row.iter_mut().enumerate().take(np) {
                    *slot = pw(i, t);
                }
                for i in 0..nq {
                    row[np + i] = (0..=t).fold(0, |acc, j| (acc + pw(i, j) * ys[t - j]) % p);
                }
                rows.push(row);
            }
        }
        if mq != 0 {
            let l = lam?;
            let sgn = if mq > 0 { l } else { (p - l) % p };
            let half = (delta / 2) as i64;
            let cut = mq.unsigned_abs() as usize;
            let rev: Vec<i128> = g.iter().rev().map(|c| c * pinv(lc, p) % p).collect();
            let ss = psqrt(&rev, cut + nq + 1, p);
            for e in (dmax - cut as i64 + 1)..=dmax {
                let mut row = vec![0i128; np + nq];
                if e >= 0 && (e as usize) < np {
                    row[e as usize] = 1;
                }
                for i in 0..nq {
                    let j = i as i64 + half - e;
                    if j >= 0 && (j as usize) < ss.len() {
                        row[np + i] = sgn * ss[j as usize] % p;
                    }
                }
                rows.push(row);
            }
        }
        if rows.is_empty() || null_reaches(rows, np + nq, np, p) {
            return Some(m);
        }
    }
    None
}

/// The degree of `gcd(a, b)` over `F_p`.
fn pgcd_deg(a: &[i128], b: &[i128], p: i128) -> usize {
    let trim = |v: &mut Vec<i128>| {
        while v.last() == Some(&0) {
            v.pop();
        }
    };
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    trim(&mut a);
    trim(&mut b);
    while !b.is_empty() {
        // a mod b
        let ib = pinv(*b.last().unwrap(), p);
        while a.len() >= b.len() && !a.is_empty() {
            let f = a.last().unwrap() * ib % p;
            let sh = a.len() - b.len();
            for (i, c) in b.iter().enumerate() {
                a[sh + i] = (a[sh + i] - f * c).rem_euclid(p);
            }
            trim(&mut a);
        }
        std::mem::swap(&mut a, &mut b);
    }
    a.len().saturating_sub(1)
}

/// The order of the divisor of the residues (`n = 2`, genus 1) at several good primes
/// `p ≥ 3`. The torsion of the Jacobian over ℚ maps one to one into its reduction at
/// such a prime, so a torsion divisor has the same order at every one of them: two
/// different orders prove that `D` is not torsion, and then no logarithmic part has
/// these residues.
fn torsion_mod_primes(field: &Field, res: &[Res]) -> Torsion {
    let (gp, _) = frac(&field.g, XV);
    let Some(gu) = to_upoly(&gp) else { return Torsion::Unknown };
    if !matches!(gu.deg(), 3 | 4) {
        return Torsion::Unknown;
    }
    let Some((fin, inf, _, qf, qinf)) = residue_places(field, res) else { return Torsion::Unknown };
    let mut seen: Vec<(i128, i64)> = Vec::new();
    for p in (3..200i128).filter(|&p| (2..p).take_while(|d| d * d <= p).all(|d| p % d != 0)) {
        let Some(n) = order_mod(&gu, &fin, &qf, &inf, qinf, p) else { continue };
        if let Some(&(p0, n0)) = seen.iter().find(|s| s.1 != n) {
            return Torsion::Not(p0, n0, p, n);
        }
        seen.push((p, n));
        if seen.len() >= 4 {
            return Torsion::Order(n);
        }
    }
    Torsion::Unknown
}

/// A nonzero vector in the null space of `rows` (`m` columns), if there is one.
fn nullvector(mut rows: Vec<Vec<Num>>, m: usize) -> Option<Vec<Num>> {
    let mut pivots = Vec::new();
    let mut r = 0;
    for col in 0..m {
        let Some(p) = (r..rows.len()).find(|&i| !rows[i][col].is_zero()) else { continue };
        rows.swap(r, p);
        let inv = rows[r][col].recip();
        for v in rows[r].iter_mut() {
            *v = v.mul(&inv);
        }
        for i in 0..rows.len() {
            if i != r && !rows[i][col].is_zero() {
                let f = rows[i][col].clone();
                let pivot = rows[r].clone();
                for (a, b) in rows[i].iter_mut().zip(&pivot) {
                    *a = a.sub(f.mul(b));
                }
            }
        }
        pivots.push(col);
        r += 1;
        if r == rows.len() {
            break;
        }
    }
    let free = (0..m).find(|c| !pivots.contains(c))?;
    let mut v = vec![Num::ZERO; m];
    v[free] = Num::ONE;
    for (i, &pc) in pivots.iter().enumerate() {
        v[pc] = rows[i][free].neg();
    }
    Some(v)
}

// ------------------------------------------------------------------ the algorithm

/// `∫ f dx` for `f` in one radical extension of `ℚ(x)`: an answer (checked), a proof, or
/// "cannot tell".
pub(super) fn algebraic(f: &Expr, x: &Expr, depth: usize) -> Verdict {
    let Ok((mut ctx, _)) = Ctx::build(x, &Expr::zero(), &[], &[], &[]) else { return Verdict::Unknown };
    let Some((field, e)) = field_of(&mut ctx, f, x) else {
        if let Some(v) = log_radical(f, x) {
            return v;
        }
        return several_square_roots(f, x, depth).unwrap_or(Verdict::Unknown);
    };
    if let Some(v) = mobius(&mut ctx, &field, &e, f, x) {
        return v;
    }
    // a proof needs the integrand over ℚ (no constants kept as symbols)
    let exact = ctx.params.is_empty();
    let mut terms = Vec::new();
    let mut unknown = false;
    let mut proof = false;
    if !e[0].is_zero() {
        match ctx.integrate(&e[0], 0) {
            Yes(i) => terms.push(ctx.int_expr(&i)),
            _ => unknown = true,
        }
    }
    for (k, a) in e.iter().enumerate().skip(1) {
        if a.is_zero() {
            continue;
        }
        match component(&field, &mut ctx, f, x, a, k, exact, true) {
            Part::Found(t) => terms.extend(t),
            Part::Proof => proof = true,
            Part::Unknown => unknown = true,
        }
    }
    if BROKEN.with(|b| b.get()) || mpoly::timed_out() {
        return Verdict::Unknown;
    }
    if proof {
        return Verdict::NonElementary(Vec::new());
    }
    if unknown {
        return Verdict::Unknown;
    }
    let g = Expr::add(terms);
    if crate::check::antiderivative(f, &g, x) == Some(true) {
        Verdict::Found(g)
    } else {
        trace("algebraic: an answer that does not check");
        Verdict::Unknown
    }
}

/// `∫ a·Yᵏ` (`k ≥ 1`): the rational part from `b' + k·G'/(n·G)·b = a`, else a logarithmic
/// part ([`log_component`], also over a number field, [`scaled_component`]).
#[allow(clippy::too_many_arguments)]
fn component(field: &Field, ctx: &mut Ctx, f: &Expr, x: &Expr, a: &R, k: usize, exact: bool, literal: bool) -> Part {
    let r = ctx.d(&field.g).div(&field.g).scale(&Num::rat(k as i128, field.n as i128));
    match ctx.rde(&r, a, 0) {
        Yes(b) => {
            let mut v = field.zero();
            v[k] = b;
            Part::Found(vec![field.expr(ctx, &v)])
        }
        No if exact => match log_component(field, ctx, f, x, a, k, literal) {
            Part::Unknown => scaled_component(field, ctx, f, x, a, k),
            p => p,
        },
        _ => Part::Unknown,
    }
}

/// A radical together with one logarithm `θ = log u` (`u` rational in `x`), the
/// integrand linear in `θ`: `f = A·θ + B` with `A`, `B` in `K = ℚ(x)[Y]/(Yⁿ − G)`.
/// `θ` is transcendental over `K`, and by Liouville's theorem for a primitive monomial
/// `∫ f = c·θ² + Q·θ + (an integral in K)` with `c` constant and `Q ∈ K`. The derivation
/// keeps the components `Yᵏ` apart, and `θ' ∈ ℚ(x)`, so:
///
/// - the component `k = 0`, `A₀·θ + B₀ ∈ ℚ(x, θ)`, goes to the Risch algorithm for the
///   transcendental tower;
/// - for `k ≥ 1` the `θ` coefficient needs `(Qₖ·Yᵏ)' = Aₖ·Yᵏ` exactly (no logarithm can
///   come from this component, and `c·θ²` lies in `k = 0`): if `b' + k·G'/(n·G)·b = Aₖ`
///   has no solution in `ℚ(x)`, `∫ f` is not elementary; otherwise the rest
///   `(Bₖ − Qₖ·θ')·Yᵏ` is a plain component of `K` ([`component`]).
///
/// `∫ log(x)/(x·√(x³ + 1))` is not elementary: `∫ dx/(x·√(x³ + 1))` has a logarithm.
fn log_radical(f: &Expr, x: &Expr) -> Option<Verdict> {
    // the one logarithm
    fn logs(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
        if let Node::Fun(Func::Log, u) = e.node() {
            if !u.free_of(x) && !out.contains(u) {
                out.push(u.clone());
            }
        }
        for a in e.args() {
            logs(&a, x, out);
        }
    }
    let mut us = Vec::new();
    logs(f, x, &mut us);
    let [u] = us.as_slice() else { return None };
    if !rational_in(u, x) {
        return None;
    }
    let th = Expr::sym("%risch_theta");
    let g = crate::algebra::expand(&crate::algebra::subs(f, &Expr::fun(Func::Log, u.clone()), &th));
    let big_a = crate::algebra::simplify(&crate::calculus::diff(&g, &th));
    let big_b = crate::algebra::subs(&g, &th, &Expr::zero());
    if !big_a.free_of(&th) || big_a.is_zero() {
        return None;
    }
    let Ok((mut ctx, _)) = Ctx::build(x, &Expr::zero(), &[], &[], &[]) else { return None };
    let (mut base, mut n) = (None, 1);
    find_radical(&(big_a.clone() + big_b.clone()), x, &mut base, &mut n)?;
    let (field, _) = radical(&mut ctx, base?, n as usize, x)?;
    if n < 2 || !ctx.params.is_empty() {
        return None;
    }
    let ea = field.conv(&mut ctx, &big_a)?;
    let eb = field.conv(&mut ctx, &big_b)?;
    let ur = ctx.conv(u)?;
    let dth = ctx.d(&ur).div(&ur);
    let log_u = Expr::fun(Func::Log, u.clone());
    let mut terms = Vec::new();
    let mut unknown = false;
    // k = 0: in the transcendental tower
    if !ea[0].is_zero() || !eb[0].is_zero() {
        let e0 = ctx.expr(&ea[0]) * log_u.clone() + ctx.expr(&eb[0]);
        match super::risch(&e0, x) {
            Verdict::Found(i) => terms.push(i),
            Verdict::NonElementary(c) if c.is_empty() => {
                trace("algebraic: a logarithm with a radical, the part without the radical is not elementary");
                return Some(Verdict::NonElementary(Vec::new()));
            }
            _ => unknown = true,
        }
    }
    for k in 1..field.n {
        let mut rest = eb[k].clone();
        if !ea[k].is_zero() {
            let r = ctx.d(&field.g).div(&field.g).scale(&Num::rat(k as i128, field.n as i128));
            match ctx.rde(&r, &ea[k], 0) {
                Yes(q) => {
                    let mut v = field.zero();
                    v[k] = q.clone();
                    terms.push(field.expr(&ctx, &v) * log_u.clone());
                    rest = rest.sub(&q.mul(&dth));
                }
                No => {
                    trace("algebraic: a logarithm with a radical whose coefficient has no rational antiderivative");
                    return Some(Verdict::NonElementary(Vec::new()));
                }
                _ => return Some(Verdict::Unknown),
            }
        }
        if rest.is_zero() {
            continue;
        }
        match component(&field, &mut ctx, f, x, &rest, k, true, false) {
            Part::Found(t) => terms.extend(t),
            Part::Proof => {
                trace("algebraic: a logarithm with a radical, and the rest is not elementary");
                return Some(Verdict::NonElementary(Vec::new()));
            }
            Part::Unknown => unknown = true,
        }
    }
    if BROKEN.with(|b| b.get()) || mpoly::timed_out() || unknown {
        return Some(Verdict::Unknown);
    }
    let g = Expr::add(terms);
    Some(if crate::check::antiderivative(f, &g, x) == Some(true) {
        trace("algebraic: a logarithm with a radical");
        Verdict::Found(g)
    } else {
        trace("algebraic: an answer with a logarithm and a radical that does not check");
        Verdict::Unknown
    })
}

/// What [`log_component`] found for one component.
enum Part {
    Found(Vec<Expr>),
    Proof,
    Unknown,
}

/// `∫ a·Yᵏ` (`k ≥ 1`) when `b' + k·G'/(n·G)·b = a` has no solution in `ℚ(x)`: a
/// logarithmic part from the residues, then the rest through that equation. `literal`
/// lets sums in the integrand be candidates for the logarithms.
fn log_component(field: &Field, ctx: &mut Ctx, f: &Expr, x: &Expr, a: &R, k: usize, literal: bool) -> Part {
    let r = ctx.d(&field.g).div(&field.g).scale(&Num::rat(k as i128, field.n as i128));
    let Some(res) = residues(field, a, k) else { return Part::Unknown };
    if res.is_empty() {
        trace("algebraic: no rational part and no residues");
        return Part::Proof;
    }
    let slot = |b: R| {
        let mut v = field.zero();
        v[k] = b;
        v
    };
    if matches!(field.n, 3 | 4 | 6) {
        let Some((rem, log_expr)) = higher_logs(field, ctx, a, k, &res) else { return Part::Unknown };
        return match ctx.rde(&r, &rem, 0) {
            Yes(b) => Part::Found(vec![field.expr(ctx, &slot(b)), log_expr]),
            No if residues(field, &rem, k).is_some_and(|r| r.is_empty()) => {
                trace("algebraic: a logarithmic part (higher root), and the rest is not elementary");
                Part::Proof
            }
            _ => Part::Unknown,
        };
    }
    if k != 1 || field.n != 2 {
        return Part::Unknown;
    }
    let mut cands = if literal { literal_candidates(field, ctx, f) } else { Vec::new() };
    match log_part(field, &res) {
        Some((_, v)) => cands.push(v),
        None if residue_places(field, &res).is_some() => match torsion_mod_primes(field, &res) {
            Torsion::Not(p1, n1, p2, n2) => {
                trace(&format!("algebraic: the divisor of the residues has order {n1} mod {p1} and {n2} mod {p2}, so it is not torsion"));
                return Part::Proof;
            }
            Torsion::Order(m) => {
                if let Some((_, v)) = log_part_for(field, &res, &[m], 600) {
                    trace(&format!("algebraic: a torsion divisor of order {m}, from its reductions"));
                    cands.push(v);
                }
            }
            Torsion::Unknown => {}
        },
        None => {}
    }
    let Some((logs, rem)) = match_logs(field, ctx, a, &res, &cands) else { return Part::Unknown };
    match ctx.rde(&r, &rem, 0) {
        Yes(b) => {
            let mut out = vec![field.expr(ctx, &slot(b))];
            for (c, v) in logs {
                let vb = vec![v[0].clone(), v[1].neg()];
                out.push(Expr::num(c) * positive_log(&field.expr(ctx, &v), &field.expr(ctx, &vb), field, ctx, x));
            }
            Part::Found(out)
        }
        // the logarithmic part is fixed by the residues (two with the same residues
        // differ by one with none, which is 0): the rest must be the derivative of b·Y
        No if residues(field, &rem, 1).is_some_and(|r| r.is_empty()) => {
            trace("algebraic: a logarithmic part, and the rest is not elementary");
            Part::Proof
        }
        _ => Part::Unknown,
    }
}

/// Residues over a number field: when the residues of `a·Yᵏ·dx` are rational multiples
/// of `cᵏ` with `c = s^(1/n)` (`∫ dx/(x·√(x³ + 2))` has residues `±1/√2` at `x = 0`),
/// `Y = c·Y'` with `Y'ⁿ = G/s` turns them into rational ones, and
/// `∫ a·Yᵏ = cᵏ·∫ a·Y'ᵏ`. The candidates for `s` are the values of `G` at the rational
/// poles of `a` (also irrational ones where the value is rational) and its leading
/// coefficient, and for a square root the squares of the residues, without their `n`-th
/// powers.
fn scaled_component(field: &Field, ctx: &mut Ctx, f: &Expr, x: &Expr, a: &R, k: usize) -> Part {
    let n = field.n;
    let (gp, _) = frac(&field.g, XV);
    let Some(gu) = to_upoly(&gp) else { return Part::Unknown };
    let (_, ad) = frac(a, XV);
    let Some(adu) = to_upoly(&ad) else { return Part::Unknown };
    let mut values = vec![gu.lc()];
    for (pf, _) in factor_upoly(&adu).1 {
        if pf.deg() == 1 {
            values.push(gu.eval(pf.0[0].div(&pf.0[1]).neg()));
        } else {
            // G(α) at an irrational root α, when it is rational
            let (_, rem) = gu.divrem(&pf);
            if rem.deg() == 0 {
                values.push(rem.0.first().cloned().unwrap_or(Num::ZERO));
            }
        }
    }
    // for a square root, the squares ρ²·G(α) of the residues ρ·β themselves
    if n == 2 {
        for r in residues(field, a, k).unwrap_or_default() {
            let Some(pf) = &r.p else { continue };
            let fp = std::rc::Rc::new(from_upoly(pf));
            let lift = |c: &R| Alg { c: Pl::new(vec![c.clone()]), f: fp.clone() };
            let al = Alg { c: Pl::new(vec![R::zero(), R::one()]).divrem(&fp).1, f: fp.clone() };
            let rho = Alg { c: Pl::new(r.v.iter().map(|c| R::num(c.clone())).collect()), f: fp.clone() };
            let Some(g_al) = shifted(&gp, &al, &lift).0.first().cloned() else { continue };
            let sq = rho.fmul(&rho).fmul(&g_al);
            if sq.c.deg() <= 0 {
                if let Some(v) = sq.c.0.first().and_then(|c| c.as_num()) {
                    values.insert(0, v);
                }
            }
        }
    }
    let mut seen: Vec<Num> = Vec::new();
    for v in values {
        let Some(s) = power_free(&v, n) else { continue };
        if s.is_one() || seen.contains(&s) || (n.is_multiple_of(2) && s.is_negative()) {
            continue;
        }
        seen.push(s.clone());
        // the real n-th root, also of a negative s for odd n
        let root = Expr::pow(Expr::num(s.abs()), Expr::num(Num::rat(1, n as i128)));
        let c = if s.is_negative() { root.neg() } else { root };
        let scaled = Field { g: field.g.scale(&Num::ONE.div(&s)), scale: field.scale.clone() * c.clone(), ..field.clone() };
        match log_component(&scaled, ctx, f, x, a, k, false) {
            Part::Found(t) => {
                trace("algebraic: residues in a number field");
                let ck = Expr::pow(c, Expr::int(k as i128));
                return Part::Found(t.into_iter().map(|e| ck.clone() * e).collect());
            }
            Part::Proof => return Part::Proof,
            Part::Unknown => {}
        }
    }
    Part::Unknown
}

/// `q` without its `n`-th powers, as a whole number `s` with `q/s` an `n`-th power
/// (`8/3 → 9` for `n = 2`: `8/3 = 9·(2/3)²·…`). None when it is too large to factor.
fn power_free(q: &Num, n: usize) -> Option<Num> {
    if q.is_zero() {
        return None;
    }
    // q = u/v = u·vⁿ⁻¹/vⁿ
    let mut s = q.numer().mul(q.denom().powi(n as i64 - 1)).as_integer()?;
    let sign = s.signum();
    s = s.abs();
    let mut out: i128 = 1;
    let mut p: i128 = 2;
    while p * p <= s && p < 100_000 {
        let mut e = 0;
        while s % p == 0 {
            s /= p;
            e += 1;
        }
        for _ in 0..e % n {
            out = out.checked_mul(p)?;
        }
        p += 1;
    }
    if s > 1 {
        if s >= 100_000 * 100_000 {
            return None;
        }
        out = out.checked_mul(s)?;
    }
    Some(Num::int(sign * out))
}

/// A radical of a linear fractional function, `b = (α·x + β)/(γ·x + δ)`: the curve has
/// genus 0 and `t = b^(1/n)` makes the integrand rational,
/// `x = (δ·tⁿ − β)/(α − γ·tⁿ)`. The rational integral is always elementary.
fn mobius(ctx: &mut Ctx, field: &Field, e: &Elt, f: &Expr, x: &Expr) -> Option<Verdict> {
    let b = ctx.conv(&field.base)?;
    let (num, den) = frac(&b, XV);
    if num.deg() > 1 || den.deg() > 1 || (num.deg() < 1 && den.deg() < 1) {
        return None;
    }
    let c = |p: &Rp, i: usize| p.0.get(i).cloned().unwrap_or_else(R::zero);
    let (al, be, ga, de) = (c(&num, 1), c(&num, 0), c(&den, 1), c(&den, 0));
    if al.mul(&de).sub(&be.mul(&ga)).is_zero() {
        return None;
    }
    // with t in the variable of x
    let t = R::var(XV);
    let tn = t.powi(field.n as i64);
    let big_x = de.mul(&tn).sub(&be).div(&al.sub(&ga.mul(&tn)));
    let dx = ctx.d(&big_x);
    // Y = b^(1/n)/σ = t/σ(X)
    let y = t.div(&subst(&field.sigma, XV, &big_x));
    let mut g = R::zero();
    for (k, a) in e.iter().enumerate() {
        if !a.is_zero() {
            g = g.add(&subst(a, XV, &big_x).mul(&y.powi(k as i64)));
        }
    }
    let g = g.mul(&dx);
    let Yes(i) = ctx.integrate(&g, 0) else { return Some(Verdict::Unknown) };
    if BROKEN.with(|b| b.get()) || mpoly::timed_out() {
        return Some(Verdict::Unknown);
    }
    let root = Expr::pow(field.shown.clone(), Expr::num(Num::rat(1, field.n as i128)));
    // the answer in t, written with t = root
    ctx.levs[0].expr = root;
    let big_g = ctx.int_expr(&i);
    ctx.levs[0].expr = x.clone();
    Some(if crate::check::antiderivative(f, &big_g, x) == Some(true) {
        Verdict::Found(big_g)
    } else {
        trace("algebraic: a rational substitution gave an answer that does not check");
        Verdict::Unknown
    })
}

/// `log(v/v̄)`, or `log(−v/v̄)` when that is the one real on the part of the line where
/// the radical is (the two differ by the constant `iπ`).
fn positive_log(v: &Expr, vb: &Expr, field: &Field, ctx: &Ctx, x: &Expr) -> Expr {
    let w = v.clone() / vb.clone();
    let root = field.y_expr(ctx, 1);
    for p in [1.3, 2.1, 0.7, 3.7, 0.4, -0.6, -1.4, 5.3] {
        let pt = crate::eval::Complex::real(p);
        let real = |e: &Expr| crate::check::value_at(e, x, pt).filter(|z| z.re.is_finite() && z.im.abs() < 1e-12 * (1.0 + z.re.abs()));
        if real(&root).is_none() {
            continue;
        }
        match real(&w) {
            Some(z) if z.re < 0.0 => return (v.clone() / vb.neg()).log(),
            Some(z) if z.re > 0.0 => return w.log(),
            _ => {}
        }
    }
    w.log()
}

/// Sums with the radical in them in the integrand (`√(x⁵ + 2) + 1`), as candidates `v`
/// for logarithms `log(v/v̄)` (`n = 2`).
fn literal_candidates(field: &Field, ctx: &mut Ctx, f: &Expr) -> Vec<Elt> {
    fn walk(e: &Expr, base: &Expr, out: &mut Vec<Expr>) {
        if matches!(e.node(), Node::Add(_)) && e.contains(base) && !out.contains(e) {
            out.push(e.clone());
        }
        for a in e.args() {
            walk(&a, base, out);
        }
    }
    let mut sums = Vec::new();
    walk(f, &field.base, &mut sums);
    let mut out: Vec<Elt> = Vec::new();
    for s in sums.into_iter().take(8) {
        if let Some(v) = field.conv(ctx, &s) {
            if !v[1].is_zero() && !v[0].is_zero() {
                out.push(v);
            }
        }
    }
    out
}

/// Constants `c_j` with `a·Y − Σ c_j·(log w_j)'` free of residues, `w_j = v_j/v̄_j`, and that
/// difference (its `Y` coefficient).
fn match_logs(field: &Field, ctx: &Ctx, a: &R, res: &[Res], cands: &[Elt]) -> Option<(Vec<(Num, Elt)>, R)> {
    let mut ls: Vec<(R, Vec<Res>)> = Vec::new();
    for v in cands {
        let vb = vec![v[0].clone(), v[1].neg()];
        let w = field.mul(v, &field.inv(&vb)?);
        let dl = field.mul(&field.d(ctx, &w), &field.inv(&w)?);
        if !dl[0].is_zero() {
            return None;
        }
        let r = residues(field, &dl[1], 1)?;
        ls.push((dl[1].clone(), r));
    }
    // one equation for each place and coordinate
    let mut keys: Vec<Option<UPoly>> = Vec::new();
    for r in res.iter().chain(ls.iter().flat_map(|l| l.1.iter())) {
        if !keys.contains(&r.p) {
            keys.push(r.p.clone());
        }
    }
    let find = |rs: &[Res], key: &Option<UPoly>, i: usize| rs.iter().find(|r| r.p == *key).map(|r| r.v.get(i).cloned().unwrap_or(Num::ZERO)).unwrap_or(Num::ZERO);
    let m = ls.len();
    let mut rows = Vec::new();
    for key in &keys {
        let d = key.as_ref().map_or(1, |p| p.deg());
        for i in 0..d {
            let mut row: Vec<Num> = ls.iter().map(|l| find(&l.1, key, i)).collect();
            row.push(find(res, key, i));
            rows.push(row);
        }
    }
    let c = particular_solution(rows, m)?;
    let mut rem = a.clone();
    let mut logs = Vec::new();
    for ((cj, (l, _)), v) in c.into_iter().zip(&ls).zip(cands) {
        if !cj.is_zero() {
            rem = rem.sub(&l.mul(&R::num(cj.clone())));
            logs.push((cj, v.clone()));
        }
    }
    Some((logs, rem))
}

/// A solution of the augmented system (`m` unknowns), free unknowns set to 0.
fn particular_solution(mut rows: Vec<Vec<Num>>, m: usize) -> Option<Vec<Num>> {
    let mut r = 0;
    let mut pivots = Vec::new();
    for col in 0..m {
        let Some(p) = (r..rows.len()).find(|&i| !rows[i][col].is_zero()) else { continue };
        rows.swap(r, p);
        let pv = rows[r][col].recip();
        for v in rows[r].iter_mut() {
            *v = v.mul(&pv);
        }
        for i in 0..rows.len() {
            if i != r && !rows[i][col].is_zero() {
                let f = rows[i][col].clone();
                let pr = rows[r].clone();
                for (v, p) in rows[i].iter_mut().zip(pr) {
                    *v = v.sub(f.mul(p));
                }
            }
        }
        pivots.push(col);
        r += 1;
    }
    if rows[r..].iter().any(|row| !row[m].is_zero()) {
        return None;
    }
    let mut out = vec![Num::ZERO; m];
    for (i, &pc) in pivots.iter().enumerate() {
        out[pc] = rows[i][m].clone();
    }
    Some(out)
}

// ------------------------------------------------------------------ several square roots

/// `ℚ(x)[Y₁, …, Yₘ]/(Yᵢ² − Gᵢ)` for square roots of different bases, `bᵢ^(1/2) = σᵢ·Yᵢ`.
///
/// The basis is the products `Y_S = Π_{i∈S} Yᵢ` over the subsets `S`, and the derivation
/// is diagonal in it again (`Y_S'/Y_S = Σ_{i∈S} Gᵢ'/(2·Gᵢ)`). The sign changes
/// `Yᵢ ↦ −Yᵢ` commute with it, so (as for one radical) an elementary integral of `f`
/// gives one of each component `a_S·Y_S`. When the `Gᵢ` are independent modulo squares
/// (no `Π_{i∈S} Gᵢ` is a constant times a square), `Y_S = H_S·√(G_S)` with `G_S` not a
/// square, and each component is an integrand of one radical. So `∫ f` is the sum of the
/// components' integrals, and it is not elementary as soon as one of them is not.
struct Roots {
    m: usize,
    g: Vec<R>,
    sigma: Vec<R>,
    bases: Vec<Expr>,
    x: Expr,
}

/// `Σ a_S·Y_S`, indexed by the bit set `S`.
type MElt = Vec<R>;

impl Roots {
    fn zero(&self) -> MElt {
        vec![R::zero(); 1 << self.m]
    }
    fn constant(&self, r: R) -> MElt {
        let mut v = self.zero();
        v[0] = r;
        v
    }
    fn add(&self, a: &MElt, b: &MElt) -> MElt {
        a.iter().zip(b).map(|(p, q)| p.add(q)).collect()
    }
    fn mul(&self, a: &MElt, b: &MElt) -> MElt {
        let mut out = self.zero();
        for (s, p) in a.iter().enumerate() {
            if p.is_zero() {
                continue;
            }
            for (t, q) in b.iter().enumerate() {
                if q.is_zero() {
                    continue;
                }
                let mut c = p.mul(q);
                for (i, g) in self.g.iter().enumerate() {
                    if (s & t) >> i & 1 == 1 {
                        c = c.mul(g);
                    }
                }
                out[s ^ t] = out[s ^ t].add(&c);
            }
        }
        out
    }
    /// `Yⱼ ↦ −Yⱼ`.
    fn conj(&self, a: &MElt, j: usize) -> MElt {
        a.iter().enumerate().map(|(s, c)| if s >> j & 1 == 1 { c.neg() } else { c.clone() }).collect()
    }
    /// `1/a`: multiplying by the conjugates one root at a time leaves an element of `ℚ(x)`.
    fn inv(&self, a: &MElt) -> Option<MElt> {
        let (mut num, mut cur) = (self.constant(R::one()), a.clone());
        for j in 0..self.m {
            let c = self.conj(&cur, j);
            num = self.mul(&num, &c);
            cur = self.mul(&cur, &c);
        }
        if cur[0].is_zero() || cur.iter().skip(1).any(|c| !c.is_zero()) {
            return None;
        }
        let r = R::one().div(&cur[0]);
        Some(num.iter().map(|c| c.mul(&r)).collect())
    }
    fn powi(&self, a: &MElt, k: i64) -> Option<MElt> {
        let b = if k < 0 { self.inv(a)? } else { a.clone() };
        let mut acc = self.constant(R::one());
        for _ in 0..k.unsigned_abs() {
            acc = self.mul(&acc, &b);
        }
        Some(acc)
    }
    fn conv(&self, ctx: &mut Ctx, e: &Expr) -> Option<MElt> {
        if e.free_of(&self.x) {
            return Some(self.constant(ctx.conv(e)?));
        }
        match e.node() {
            Node::Add(v) => {
                let mut acc = self.zero();
                for t in v {
                    acc = self.add(&acc, &self.conv(ctx, t)?);
                }
                Some(acc)
            }
            Node::Mul(v) => {
                let mut acc = self.constant(R::one());
                for t in v {
                    acc = self.mul(&acc, &self.conv(ctx, t)?);
                }
                Some(acc)
            }
            Node::Pow(b, k) if !k.is_integer() => {
                // bᵢ^(m/2) = σᵢᵐ·Yᵢᵐ, Yᵢᵐ = Gᵢ^⌊m/2⌋·Yᵢ^(m mod 2)
                let i = self.bases.iter().position(|b0| b0 == b)?;
                let m = k.as_num()?.mul(Num::int(2)).as_integer()?;
                if m.abs() > 64 {
                    return None;
                }
                let m = m as i64;
                let mut v = self.zero();
                v[(m.rem_euclid(2) as usize) << i] = self.g[i].powi(m.div_euclid(2)).mul(&self.sigma[i].powi(m));
                Some(v)
            }
            Node::Pow(b, k) => {
                let k = k.as_num()?.as_integer()?;
                if k.abs() > 64 {
                    return None;
                }
                let b = self.conv(ctx, b)?;
                self.powi(&b, k as i64)
            }
            _ => Some(self.constant(ctx.conv(e)?)),
        }
    }
}

/// The bases under square roots in `e`, when every fractional exponent is a half.
fn find_square_roots(e: &Expr, x: &Expr, out: &mut Vec<Expr>) -> Option<()> {
    if e.free_of(x) {
        return Some(());
    }
    match e.node() {
        Node::Sym(_) => Some(()),
        Node::Add(v) | Node::Mul(v) => v.iter().try_for_each(|t| find_square_roots(t, x, out)),
        Node::Pow(b, k) if k.free_of(x) && !matches!(b.node(), Node::Const(Const::E)) => {
            if k.is_integer() {
                return find_square_roots(b, x, out);
            }
            let q = k.as_num().filter(|q| q.is_exact())?;
            if q.denom().as_integer() != Some(2) || !rational_in(b, x) {
                return None;
            }
            if !out.contains(b) {
                out.push(b.clone());
            }
            (out.len() <= 3).then_some(())
        }
        _ => None,
    }
}

/// `e` with `(c·shown)^(m/2)` (`m` odd, `c > 0` rational) written as `c^(m/2)·rootᵐ`.
fn back_root(e: &Expr, shown: &Expr, root: &Expr) -> Expr {
    if let Node::Pow(b, k) = e.node() {
        if let Some(m) = k.as_num().and_then(|q| q.mul(Num::int(2)).as_integer()).filter(|m| m % 2 != 0) {
            let c = crate::algebra::cancel(&(b.clone() / shown.clone()));
            if c.as_num().is_some_and(|c| c.is_exact() && c.is_positive()) {
                return Expr::pow(c, k.clone()) * Expr::pow(root.clone(), Expr::int(m));
            }
        }
    }
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    e.with_args(a.iter().map(|c| back_root(c, shown, root)).collect())
}

/// `∫ f dx` for `f` with square roots of two or three different bases (see [`Roots`]),
/// or `None` when `f` is not of that kind.
fn several_square_roots(f: &Expr, x: &Expr, depth: usize) -> Option<Verdict> {
    let mut bases = Vec::new();
    find_square_roots(f, x, &mut bases)?;
    if bases.len() < 2 {
        return None;
    }
    let Ok((mut ctx, _)) = Ctx::build(x, &Expr::zero(), &[], &[], &[]) else { return Some(Verdict::Unknown) };
    let m = bases.len();
    let (mut g, mut sigma, mut gu) = (Vec::new(), Vec::new(), Vec::new());
    for b in &bases {
        let (field, gq) = radical(&mut ctx, b.clone(), 2, x)?;
        g.push(field.g);
        sigma.push(field.sigma);
        gu.push(gq);
    }
    // G_S (not a square) and H_S with Π_{i∈S} Gᵢ = H_S²·G_S
    let one = UPoly::constant(Num::ONE);
    let mut merged = vec![(one.clone(), one); 1 << m];
    for s in 1usize..1 << m {
        let i = s.trailing_zeros() as usize;
        let (ps, ph) = merged[s & !(1 << i)].clone();
        let d = ps.gcd(&gu[i]).monic();
        let (q, r) = ps.mul(&gu[i]).divrem(&d.mul(&d));
        if !r.is_zero() || q.deg() == 0 {
            trace("algebraic: square roots that are not independent");
            return Some(Verdict::Unknown);
        }
        merged[s] = (q, ph.mul(&d));
    }
    let roots = Roots { m, g, sigma, bases, x: x.clone() };
    let Some(e) = roots.conv(&mut ctx, f) else {
        trace("algebraic: an integrand outside the field of its square roots");
        return Some(Verdict::Unknown);
    };
    let (mut terms, mut conds) = (Vec::new(), Vec::new());
    let (mut unknown, mut proof) = (false, false);
    if !e[0].is_zero() {
        match ctx.integrate(&e[0], 0) {
            Yes(i) => terms.push(ctx.int_expr(&i)),
            _ => unknown = true,
        }
    }
    for (s, a) in e.iter().enumerate().skip(1) {
        if a.is_zero() {
            continue;
        }
        let (gs, hs) = (&merged[s].0, from_poly(&from_upoly(&merged[s].1), XV));
        let shown = ctx.expr(&from_poly(&from_upoly(gs), XV));
        let comp = ctx.expr(&a.mul(&hs)) * shown.clone().sqrt();
        match super::dispatch(&comp, x, depth + 1) {
            Verdict::Found(big_g) => {
                // √G_S = Y_S/H_S, Y_S = Π bᵢ^(1/2)/σᵢ
                let ys = Expr::mul(
                    (0..m)
                        .filter(|i| s >> i & 1 == 1)
                        .map(|i| roots.bases[i].clone().sqrt() * ctx.expr(&roots.sigma[i].powi(-1)))
                        .collect(),
                );
                terms.push(back_root(&big_g, &shown, &(ys / ctx.expr(&hs))));
            }
            Verdict::NonElementary(c) => {
                trace("algebraic: a component of several square roots is not elementary");
                proof = true;
                conds.extend(c);
            }
            Verdict::Unknown => {
                trace(&format!("algebraic: a component of several square roots is not decided: {comp}"));
                unknown = true
            }
        }
    }
    if BROKEN.with(|b| b.get()) || mpoly::timed_out() {
        return Some(Verdict::Unknown);
    }
    if proof {
        return Some(Verdict::NonElementary(conds));
    }
    if unknown {
        return Some(Verdict::Unknown);
    }
    let big_g = Expr::add(terms);
    Some(if crate::check::antiderivative(f, &big_g, x) == Some(true) {
        Verdict::Found(big_g)
    } else {
        trace("algebraic: several square roots gave an answer that does not check");
        Verdict::Unknown
    })
}

// ------------------------------------------------------------------ logarithms for higher roots

/// A rational `n`-th root of `q`, if there is one.
fn rat_root(q: &Num, n: usize) -> Option<Num> {
    let root_int = |v: i128| -> Option<i128> {
        if v < 0 && n.is_multiple_of(2) {
            return None;
        }
        let guess = (v.unsigned_abs() as f64).powf(1.0 / n as f64).round() as i128;
        (guess - 1..=guess + 1).map(|g| if v < 0 { -g } else { g }).find(|g| g.checked_pow(n as u32) == Some(v))
    };
    let (a, b) = (q.numer().as_integer()?, q.denom().as_integer()?);
    Some(Num::rat(root_int(a)?, root_int(b)?))
}

/// `cos(2π·j/n)` and `sin(2π·j/n)` for `n` in 1, 2, 3, 4, 6.
fn cos_sin(j: i64, n: i64) -> (Expr, Expr) {
    let g = Num::rat(j.rem_euclid(n) as i128, n as i128);
    let (p, q) = (g.numer().as_integer().unwrap_or(0), g.denom().as_integer().unwrap_or(1));
    let half = Expr::num(Num::rat(1, 2));
    let s3 = Expr::int(3).sqrt() * half.clone();
    match (p, q) {
        (0, _) => (Expr::one(), Expr::zero()),
        (1, 2) => (Expr::int(-1), Expr::zero()),
        (1, 4) => (Expr::zero(), Expr::one()),
        (3, 4) => (Expr::zero(), Expr::int(-1)),
        (1, 3) => (half.neg(), s3),
        (2, 3) => (half.neg(), s3.neg()),
        (1, 6) => (half, s3),
        _ => (half, s3.neg()),
    }
}

/// A place of `Yⁿ = G` with rational coordinates: `(α, β)` over `x = α`, or `None` for the
/// place over infinity where `Y/x^(deg G/n) → γ` (when `n` divides `deg G`).
type Place = Option<(Num, Num)>;

/// For `n` in 3, 4, 6 and the component `a·Yᵏ` with every residue at a place with
/// rational coordinates: residues `c·q_P` with whole `q_P` of either sign. A function
/// `v₊ = Σ pᵢ·Yⁱ` with zeros of order `m·q_P` at the places with `q_P > 0` and poles of
/// equal order at the places over infinity (a torsion divisor, searched in a Riemann–Roch
/// space; see [`torsion_function`]) gives `L₊ = c/m·Σⱼ ω^(−j·k)·log σʲ(v₊)` (`σ: Y ↦ ω·Y`):
/// only its `Yᵏ` component survives in `L'`, its residue at `P` is `c·q_P`, and the poles
/// at infinity add nothing (they are the same at all conjugates). The places with
/// `q_P < 0` give `−L₋` the same way. Conjugate terms pair into `log|σʲ v|` and `atan`.
/// Returns the rest of `a` (after `L'`) and `L`.
fn higher_logs(field: &Field, ctx: &mut Ctx, a: &R, k: usize, res: &[Res]) -> Option<(R, Expr)> {
    let n = field.n;
    let (gp, _) = frac(&field.g, XV);
    let gu = to_upoly(&gp)?;
    let delta = gu.deg();
    let g = gcd_usize(delta, n);
    // the places over infinity are rational (and unramified) only when n | deg G
    let gamma = if g == n { rat_root(&gu.lc(), n) } else { None };
    let mut places: Vec<(Place, Num)> = Vec::new(); // (place, residue there)
    for r in res {
        match &r.p {
            Some(pf) if pf.deg() == 1 => {
                let alpha = pf.0[0].div(&pf.0[1]).neg();
                let beta = rat_root(&gu.eval(alpha.clone()), n)?;
                let rho = r.v[0].mul(beta.powi(k as i64));
                places.push((Some((alpha, beta)), rho));
            }
            None => {
                let gm = gamma.clone()?;
                places.push((None, r.v[0].mul(gm.powi(k as i64))));
            }
            _ => return None,
        }
    }
    if places.is_empty() {
        return None;
    }
    let num_g = places.iter().fold(Num::ZERO, |acc, p| acc.gcd(p.1.numer()));
    let den_l = places.iter().fold(Num::ONE, |acc, p| acc.lcm(p.1.denom()));
    let c = num_g.div(&den_l).abs();
    let qs: Vec<i64> = places.iter().map(|p| p.1.div(&c).as_integer().map(|v| v as i64)).collect::<Option<_>>()?;
    // one function per place (smaller logarithms), else one per sign
    let single: Vec<Vec<(Place, i64)>> = places.iter().zip(&qs).map(|(p, q)| vec![(p.0.clone(), *q)]).collect();
    let by_sign: Vec<Vec<(Place, i64)>> = [1i64, -1]
        .iter()
        .map(|sign| places.iter().zip(&qs).filter(|(_, q)| **q * sign > 0).map(|(p, q)| (p.0.clone(), *q)).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect();
    let groups = [single, by_sign];
    let mut found = None;
    'groups: for (gi, sets) in groups.iter().enumerate() {
        if gi == 1 && groups[1].len() == groups[0].len() {
            break;
        }
        let mut out = Vec::new();
        for set in sets {
            let sign = set[0].1.signum();
            // a single place: zeros of order m, coefficient c·q/m
            let (zs, scale): (Vec<(Place, i64)>, i64) = if set.len() == 1 { (vec![(set[0].0.clone(), 1)], set[0].1.abs()) } else { (set.iter().map(|(p, q)| (p.clone(), q.abs())).collect(), 1) };
            let Some((v, m)) = torsion_function(field, &gp, &gu, &zs, gamma.as_ref()) else { continue 'groups };
            out.push((v, c.mul(Num::int((sign * scale) as i128)).div(Num::int(m as i128))));
        }
        found = Some(out);
        break;
    }
    let mut rem = a.clone();
    let mut logs = Vec::new();
    for (v, cm) in found? {
        let w = field.mul(&field.d(ctx, &v), &field.inv(&v)?);
        rem = rem.sub(&w[k].scale(&cm.mul(Num::int(n as i128))));
        if BROKEN.with(|b| b.get()) {
            return None;
        }
        logs.push(Expr::num(cm) * conjugate_logs(field, ctx, &v, k));
    }
    trace("algebraic: logarithms for a higher root");
    Some((rem, Expr::add(logs)))
}

/// `Σⱼ ω^(−j·k)·log σʲ(v)` written real: `j` and `n − j` pair up into
/// `cos·log(re² + im²) + 2·sin·atan(im/re)`; for `j = n/2`, `σʲ v` is real.
fn conjugate_logs(field: &Field, ctx: &Ctx, v: &Elt, k: usize) -> Expr {
    let ni = field.n as i64;
    let part = |j: i64| -> (Expr, Expr) {
        let mut re = Vec::new();
        let mut im = Vec::new();
        for (i, p) in v.iter().enumerate() {
            if p.is_zero() {
                continue;
            }
            let term = ctx.expr(p) * if i == 0 { Expr::one() } else { field.y_expr(ctx, i as i64) };
            let (co, si) = cos_sin(j * i as i64, ni);
            re.push(co * term.clone());
            im.push(si * term);
        }
        (Expr::add(re), Expr::add(im))
    };
    let mut logs = vec![part(0).0.log()];
    for j in 1..ni {
        let (co, si) = cos_sin(j * k as i64, ni);
        let (re, im) = part(j);
        if 2 * j == ni {
            logs.push(co * re.powi(2).log() / Expr::int(2));
        } else if 2 * j < ni {
            let two = Expr::int(2);
            logs.push(co * (re.clone().powi(2) + im.clone().powi(2)).log() + two * si * Expr::fun(Func::Atan, im / re));
        }
    }
    Expr::add(logs)
}

/// The smallest `m ≤ 12` and a `v = Σ pᵢ·Yⁱ` (not in ℚ(x)) with zeros of order `m·q_P` at
/// the given places and poles of order at most `M = m·Σ q_P/g` at each of the `g` places
/// over infinity, `g = gcd(deg G, n)`: there, `pᵢ·Yⁱ` has a pole of order
/// `(n/g)·deg pᵢ + i·deg G/g`. At the place over infinity `(None)`, the zero is counted
/// from that pole: the expansion of `v` in `t = 1/x` starts at `t^(m·q − M)`.
fn torsion_function(field: &Field, gp: &Rp, gu: &UPoly, places: &[(Place, i64)], gamma: Option<&Num>) -> Option<(Elt, i64)> {
    let n = field.n;
    let delta = gu.deg();
    let g = gcd_usize(delta, n);
    let (ram, step) = ((n / g) as i64, (delta / g) as i64);
    let total_q: i64 = places.iter().map(|p| p.1).sum();
    let lift = |c: &R| c.clone();
    for m in 1..=12i64 {
        if (m * total_q) % g as i64 != 0 {
            continue;
        }
        let big_m = m * total_q / g as i64;
        if m * total_q > 48 {
            break;
        }
        let sizes: Vec<usize> = (0..n as i64).map(|i| if big_m >= i * step { ((big_m - i * step) / ram + 1) as usize } else { 0 }).collect();
        let total: usize = sizes.iter().sum();
        if total == 0 {
            continue;
        }
        let mut rows: Vec<Vec<Num>> = Vec::new();
        for (place, q) in places {
            let order = (m * q) as usize;
            match place {
                Some((alpha, beta)) => {
                    let gs = shifted(gp, &R::num(alpha.clone()), &lift);
                    // Yⁱ(α + t) = βⁱ·(G(α + t)/G(α))^(i/n)
                    let ys: Vec<Vec<Num>> = (0..n)
                        .map(|i| {
                            ser_pow(&gs.0, &Num::rat(i as i128, n as i128), order, &R::zero(), &lift)
                                .iter()
                                .map(|c| c.as_num().map(|v| v.mul(beta.powi(i as i64))))
                                .collect::<Option<Vec<Num>>>()
                        })
                        .collect::<Option<_>>()?;
                    // (α + t)^e
                    let maxe = sizes.iter().copied().max().unwrap_or(0);
                    let mut powers: Vec<Vec<Num>> = Vec::new();
                    let mut cur = vec![Num::ONE];
                    for _ in 0..maxe {
                        powers.push(cur.clone());
                        let mut next = vec![Num::ZERO; cur.len() + 1];
                        for (i, c) in cur.iter().enumerate() {
                            next[i] = next[i].add(c.mul(alpha));
                            next[i + 1] = next[i + 1].add(c);
                        }
                        cur = next;
                    }
                    for t in 0..order {
                        let mut row = Vec::with_capacity(total);
                        for (i, &sz) in sizes.iter().enumerate() {
                            for pe in powers.iter().take(sz) {
                                row.push((0..=t).fold(Num::ZERO, |acc, j| acc.add(pe.get(j).cloned().unwrap_or(Num::ZERO).mul(&ys[i][t - j]))));
                            }
                        }
                        rows.push(row);
                    }
                }
                None => {
                    // x = 1/t: xᵈ·Yⁱ = γⁱ·t^(−d − i·e)·(Ĝ(t)/lc)^(i/n), e = deg G/n
                    let gm = gamma?;
                    let e = (delta / n) as i64;
                    let rev = Pl::new(gp.0.iter().rev().cloned().collect::<Vec<_>>());
                    let ys: Vec<Vec<Num>> = (0..n)
                        .map(|i| ser_pow(&rev.0, &Num::rat(i as i128, n as i128), order, &R::zero(), &lift).iter().map(|c| c.as_num()).collect::<Option<Vec<Num>>>())
                        .collect::<Option<_>>()?;
                    // the coefficient of t^(s − M)
                    for s in 0..order as i64 {
                        let mut row = Vec::with_capacity(total);
                        for (i, &sz) in sizes.iter().enumerate() {
                            for d in 0..sz as i64 {
                                let shift = big_m - d - i as i64 * e;
                                let idx = s - shift;
                                let c = if shift >= 0 && idx >= 0 { ys[i].get(idx as usize).cloned().unwrap_or(Num::ZERO).mul(gm.powi(i as i64)) } else { Num::ZERO };
                                row.push(c);
                            }
                        }
                        rows.push(row);
                    }
                }
            }
        }
        let Some(sol) = nullvector(rows, total) else { continue };
        let mut v = field.zero();
        let mut at = 0;
        for (i, &sz) in sizes.iter().enumerate() {
            let p = Pl::new(sol[at..at + sz].iter().map(|c| R::num(c.clone())).collect::<Vec<_>>());
            v[i] = from_poly(&p, XV);
            at += sz;
        }
        if v.iter().skip(1).all(|p| p.is_zero()) {
            continue;
        }
        return Some((v, m));
    }
    None
}

