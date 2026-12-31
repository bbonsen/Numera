//! The Risch algorithm for transcendental elementary integrands (Bronstein, *Symbolic
//! Integration I*, chapters 5 and 6).
//!
//! The integrand is written as a rational function in a tower of monomials over `ℚ(x)`:
//! `t = e^a` (exponential, `Dt = a'·t`), `t = log(a)` and `t = atan(a)` (primitive,
//! `Dt ∈ K`). The structure theorem decides whether each new monomial is independent of
//! the earlier ones; a dependent one (`e^(2x)` after `e^x`, `log(x²)` after `log(x)`) is
//! rewritten in terms of them.
//!
//! In each field `K(t)` the integral is split by Hermite reduction and the
//! Rothstein–Trager resultant into a rational part, a logarithmic part and a polynomial
//! (exponential case: Laurent polynomial) part. The polynomial part is handled by
//! recursion into `K`: for a primitive `t` by integrating the coefficients from the top
//! down, for an exponential `t` by solving one Risch differential equation `y' + f·y = g`
//! in `K` per power of `t`. The Risch equation is solved in full: weak normalisation,
//! normal and special denominators, degree bounds and Rothstein's SPDE reduction, with the
//! cancellation cases for exponential and primitive monomials.
//!
//! Trigonometric functions enter through `sin u = (e^(iu) − e^(−iu))/(2i)` (and `cos`,
//! `tan`): `i` is a constant with `i² = −1` (elements keep real denominators), each
//! `e^(i·u)` is an exponential monomial, and the antiderivative found is turned back into
//! a real one, `Re F`, by the conjugation `i → −i`, `e^(iu) → e^(−iu)` (`cos`, `sin` and
//! `atan` of real parts, `log` of `|v|²`). A fractional multiple of an exponential
//! (`e^(x/2)` next to `e^x`) refines the monomial to a common base. Residues that are the
//! roots of an irreducible polynomial of degree three or more give a `rootsum` (the gcd of
//! Rothstein–Trager computed in `K(α)`).
//!
//! Every answer is one of three: an antiderivative, a proof that none is elementary, or
//! "cannot tell". The last covers cancellation cases in which the homogeneous equation has
//! solutions, numeric constants other than `π` in a proof (`e^10`, `log 3`, floats:
//! antiderivatives only), `atan` monomials together with trigonometric ones
//! (antiderivatives only), and algebraic functions (`sqrt(x)`, `x^(1/3)`), which are not
//! part of the tower at all, except `asin(u)`, `acos(u)` and square roots of quadratics:
//! a substitution ([`Subst`]: `u = sin θ`, Euler's `u = (t ∓ 1/t)/2`, or `v = u(x)` for
//! a nonlinear `asin` argument) puts them in the tower. Other algebraic integrands of one
//! radical go to the algebraic Risch algorithm in [`algebraic`].
//! In such a tower, pairs of complex residues and root sums get real forms through
//! `Re Σ α·log v_α = ½·Σ α·log(v_α·σv_α)`. With symbolic parameters a proof holds for generic values of them; it
//! lists the parameter expressions it needs to be nonzero: those it divided by, the
//! conditions that keep each monomial transcendental, and the resultants and
//! discriminants of the polynomials in `x`.

use crate::expr::{Const, Expr, Func, Node};
use crate::mpoly::{self, P};
use crate::num::Num;
use crate::poly::{factor_upoly, UPoly};
use std::cell::Cell;
use std::collections::BTreeMap;

mod algebraic;
mod gosper;
pub use gosper::{gosper, hyper, hyper_product, term_ratio, zeilberger, Recurrence};

/// The result of [`risch`].
#[derive(Debug, Clone)]
pub enum Verdict {
    /// An elementary antiderivative.
    Found(Expr),
    /// A proof that no elementary antiderivative exists. With symbolic parameters the proof
    /// is for generic values of them; it divided by the listed expressions, so it needs
    /// each of them to be nonzero (empty: no condition).
    NonElementary(Vec<Expr>),
    /// The integrand lies outside what this decides.
    Unknown,
}

/// Three-way answers inside the algorithm: `No` is a proof (no solution exists),
/// `Unknown` is not.
enum Out<T> {
    Yes(T),
    No,
    Unknown,
}
use Out::{No, Yes};

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Out::Yes(v) => v,
            Out::No => return Out::No,
            Out::Unknown => return Out::Unknown,
        }
    };
}
macro_rules! opt {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return unk!(),
        }
    };
}
/// `Out::Unknown`, traced to stderr when `NUMERA_RISCH_TRACE` is set (for debugging).
macro_rules! unk {
    () => {{
        if std::env::var_os("NUMERA_RISCH_TRACE").is_some() {
            eprintln!("risch: cannot tell (line {})", line!());
        }
        Out::Unknown
    }};
}

/// A note to stderr when `NUMERA_RISCH_TRACE` is set.
fn trace(what: &str) {
    if std::env::var_os("NUMERA_RISCH_TRACE").is_some() {
        eprintln!("risch: {what}");
    }
}

// ------------------------------------------------------------------ budget

thread_local! {
    static WORK: Cell<u64> = const { Cell::new(0) };
    static BROKEN: Cell<bool> = const { Cell::new(false) };
    static DEADLINE: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    /// The variable of `i = √−1` when the integrand has trigonometric functions: field
    /// elements are then reduced with `i² = −1` and kept with real denominators.
    static IVAR: Cell<Option<usize>> = const { Cell::new(None) };
    /// Parameter polynomials that a proof divided by (its conditions: each `≠ 0`).
    static CONDS: std::cell::RefCell<Vec<P>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn ivar() -> Option<usize> {
    IVAR.with(|v| v.get())
}
const MAX_WORK: u64 = 300_000;
/// Wall-clock limit for one integral.
const MAX_TIME: std::time::Duration = std::time::Duration::from_millis(600);
thread_local! {
    /// A factor on [`MAX_TIME`]; 0 means no clock at all (see [`set_time_scale`]).
    static TIME_SCALE: Cell<u32> = const { Cell::new(1) };
}

/// For tests: a factor on the time limit of [`risch`] in this thread, or 0 for none, so
/// the answer depends only on the work and size budgets, not on the machine's load
/// (the clock limit stays for interactive use, where a hard case must not hang).
pub fn set_time_scale(scale: u32) {
    TIME_SCALE.with(|t| t.set(scale));
}
fn spend() {
    WORK.with(|w| {
        let n = w.get() + 1;
        w.set(n);
        if n % 32 == 0 && DEADLINE.with(|d| d.get()).is_some_and(|d| std::time::Instant::now() > d) {
            w.set(MAX_WORK + 1);
        }
    });
}
fn exhausted() -> bool {
    WORK.with(|w| w.get() > MAX_WORK)
}
/// An internal invariant failed: the answer is then reported as "cannot tell".
fn broken() {
    BROKEN.with(|b| b.set(true));
}

// ------------------------------------------------------------------ variables

/// The polynomial variable of tower level `k` (`x` is level 0). Higher levels get smaller
/// indices, so the top monomial is the outermost variable of a [`P`].
const XV: usize = 999;
/// The first parameter (a constant: `pi`, a symbol, `sqrt(2)`, …).
const PV: usize = 1000;
/// The residue variable `z` of the Rothstein–Trager resultant.
const ZV: usize = 5000;
fn lv(k: usize) -> usize {
    XV - k
}

/// The number of terms of `p` (roughly the cost of using it).
fn p_size(p: &P) -> usize {
    match p {
        P::C(_) => 1,
        P::V(_, cs) => cs.iter().map(p_size).sum::<usize>().max(1),
    }
}
/// The largest product of term counts [`R::mul`] forms.
const MAX_PRODUCT: usize = 250_000;

fn p_has(p: &P, l: usize) -> bool {
    match p {
        P::C(_) => false,
        P::V(m, cs) => *m == l || (*m < l && cs.iter().any(|c| p_has(c, l))),
    }
}
fn p_vars(p: &P, out: &mut Vec<usize>) {
    if let P::V(m, cs) = p {
        if !out.contains(m) {
            out.push(*m);
        }
        for c in cs {
            p_vars(c, out);
        }
    }
}
/// Coefficients of `p` as a polynomial in `v_l`, wherever `v_l` sits in the order.
fn p_coeffs(p: &P, l: usize) -> Vec<P> {
    match p {
        P::V(m, cs) if *m == l => cs.clone(),
        P::V(m, cs) if *m < l => {
            let parts: Vec<Vec<P>> = cs.iter().map(|c| p_coeffs(c, l)).collect();
            let deg = parts.iter().map(|v| v.len()).max().unwrap_or(1);
            (0..deg)
                .map(|j| {
                    let mut acc = P::zero();
                    for (i, v) in parts.iter().enumerate() {
                        if let Some(c) = v.get(j) {
                            acc = acc.add(&c.mul(&P::var_pow(*m, i)));
                        }
                    }
                    acc
                })
                .collect()
        }
        _ => vec![p.clone()],
    }
}
fn p_eval(p: &P, val: &dyn Fn(usize) -> Num) -> Num {
    match p {
        P::C(n) => n.clone(),
        P::V(l, cs) => {
            let v = val(*l);
            cs.iter().rev().fold(Num::ZERO, |acc, c| acc.mul(&v).add(p_eval(c, val)))
        }
    }
}

/// The coefficients of `p` as a polynomial in every variable with index `≤ top` (the tower
/// variables from level `XV − top` up).
fn tower_coeffs(p: &P, top: usize, out: &mut Vec<P>) {
    let mut vs = Vec::new();
    p_vars(p, &mut vs);
    match vs.into_iter().filter(|&v| v <= top).min() {
        None => out.push(p.clone()),
        Some(v) => {
            for c in p_coeffs(p, v) {
                if !c.is_zero() {
                    tower_coeffs(&c, top, out);
                }
            }
        }
    }
}

/// Whether `r` (with `i`) has a nonzero imaginary part, so is certainly not an integer.
fn not_real(r: &R) -> bool {
    ivar().is_some_and(|iv| r.has(iv) && !split_i(&r.n, iv).1.is_zero())
}

/// `r` with the variable `v` replaced by `val`.
fn subst(r: &R, v: usize, val: &R) -> R {
    let sub = |p: &P| p_coeffs(p, v).iter().rev().fold(R::zero(), |acc, c| acc.mul(val).add(&R::poly(c.clone())));
    if !r.has(v) {
        return r.clone();
    }
    sub(&r.n).div(&sub(&r.d))
}

/// The distinct roots in `ℚ(i)` of `Σ s_j·z^j` (coefficients in `ℚ(i)`), if they are all
/// there.
fn gauss_roots(s: &[R]) -> Option<Vec<R>> {
    let iv = ivar()?;
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for c in s {
        let P::C(d) = &c.d else { return None };
        let (a, b) = split_i(&c.n, iv);
        match (a, b) {
            (P::C(a), P::C(b)) => {
                re.push(a.div(d));
                im.push(b.div(d));
            }
            _ => return None,
        }
    }
    let (pa, pb) = (UPoly::new(re), UPoly::new(im));
    // the norm p·p̄ = A² + B² has rational coefficients
    let (_, fs) = factor_upoly(&pa.mul(&pa).add(&pb.mul(&pb)));
    let i = R::var(iv);
    let mut cands = Vec::new();
    for (f, _) in fs {
        match f.deg() {
            1 => cands.push(R::num(f.0[0].div(&f.0[1]).neg())),
            2 => {
                let (p, q) = (f.0[1].div(&f.0[2]), f.0[0].div(&f.0[2]));
                let m2 = q.sub(p.mul(&p).div(Num::int(4)));
                if let Some(m) = rat_sqrt(&m2) {
                    let c = R::num(p.div(Num::int(2)).neg());
                    cands.push(c.add(&i.scale(&m)));
                    cands.push(c.sub(&i.scale(&m)));
                }
            }
            _ => {}
        }
    }
    let mut roots: Vec<R> = Vec::new();
    for r in cands {
        let v = s.iter().rev().fold(R::zero(), |acc, c| acc.mul(&r).add(c));
        if v.is_zero() && !roots.contains(&r) {
            roots.push(r);
        }
    }
    let pz: Rp = Pl::new(s.to_vec());
    let sqf = pz.divrem(&pz.gcd(&dtp(&pz))).0;
    (sqf.deg() == roots.len() as i64).then_some(roots)
}

/// The exact square root of a positive rational, if it has one.
fn rat_sqrt(m: &Num) -> Option<Num> {
    if !m.is_positive() {
        return None;
    }
    let (n, d) = (m.numer().to_f64().sqrt(), m.denom().to_f64().sqrt());
    let r = Num::int(n.round() as i128).div(Num::int(d.round() as i128));
    (r.mul(&r) == *m).then_some(r)
}

/// `p = re + i·im` with `i² = −1` (`i` the variable `iv`).
fn split_i(p: &P, iv: usize) -> (P, P) {
    let (mut re, mut im) = (P::zero(), P::zero());
    for (k, c) in p_coeffs(p, iv).iter().enumerate() {
        let c = if k % 4 >= 2 { c.neg() } else { c.clone() };
        if k % 2 == 0 {
            re = re.add(&c);
        } else {
            im = im.add(&c);
        }
    }
    (re, im)
}

// ------------------------------------------------------------------ the field

/// A rational function `n/d` over ℚ in the tower variables, parameters and `z`, in lowest
/// terms with the leading number of `d` equal to 1 (so equal values are equal structs).
#[derive(Clone, Debug, PartialEq)]
struct R {
    n: P,
    d: P,
}

impl R {
    fn zero() -> R {
        R { n: P::zero(), d: P::one() }
    }
    fn one() -> R {
        R { n: P::one(), d: P::one() }
    }
    fn num(k: Num) -> R {
        R { n: P::C(k), d: P::one() }
    }
    fn int(k: i64) -> R {
        R::num(Num::int(k as i128))
    }
    fn var(l: usize) -> R {
        R { n: P::var_pow(l, 1), d: P::one() }
    }
    fn poly(p: P) -> R {
        R { n: p, d: P::one() }
    }
    fn new(n: P, d: P) -> R {
        spend();
        if n.is_zero() {
            return R::zero();
        }
        if d.is_zero() {
            broken();
            return R::zero();
        }
        // with i: reduce i² = −1 and make the denominator real (n/d = n·d̄/(d·d̄))
        let (n, d) = match ivar() {
            Some(iv) if p_has(&n, iv) || p_has(&d, iv) => {
                let i = P::var_pow(iv, 1);
                let (n0, n1) = split_i(&n, iv);
                let (d0, d1) = split_i(&d, iv);
                if d1.is_zero() {
                    (n0.add(&n1.mul(&i)), d0)
                } else {
                    let (a, b) = split_i(&n0.add(&n1.mul(&i)).mul(&d0.sub(&d1.mul(&i))), iv);
                    (a.add(&b.mul(&i)), d0.mul(&d0).add(&d1.mul(&d1)))
                }
            }
            _ => (n, d),
        };
        if n.is_zero() {
            return R::zero();
        }
        let g = mpoly::gcd(&n, &d);
        let (n, d) = match (n.div_exact(&g), d.div_exact(&g)) {
            (Some(a), Some(b)) => (a, b),
            _ => (n, d),
        };
        let c = d.lc_num().recip();
        R { n: n.scale(c.clone()), d: d.scale(c) }
    }
    fn is_zero(&self) -> bool {
        self.n.is_zero()
    }
    fn is_one(&self) -> bool {
        self.n.is_one() && self.d.is_one()
    }
    fn add(&self, o: &R) -> R {
        if self.is_zero() {
            return o.clone();
        }
        if o.is_zero() {
            return self.clone();
        }
        if self.d == o.d {
            return R::new(self.n.add(&o.n), self.d.clone());
        }
        R::new(self.n.mul(&o.d).add(&o.n.mul(&self.d)), self.d.mul(&o.d))
    }
    fn neg(&self) -> R {
        R { n: self.n.neg(), d: self.d.clone() }
    }
    fn sub(&self, o: &R) -> R {
        self.add(&o.neg())
    }
    fn mul(&self, o: &R) -> R {
        if self.is_zero() || o.is_zero() {
            return R::zero();
        }
        // a product too large to form in the time allowed: stop (the answer is "cannot tell")
        let cost = (p_size(&self.n) + p_size(&self.d)) * (p_size(&o.n) + p_size(&o.d));
        // a large product also checks the clock (many of them add up)
        let late = cost > 2_000 && DEADLINE.with(|d| d.get()).is_some_and(|t| std::time::Instant::now() > t);
        if cost > MAX_PRODUCT || late {
            WORK.with(|w| w.set(MAX_WORK + 1));
            broken();
            return R::zero();
        }
        if self.is_one() {
            return o.clone();
        }
        if o.is_one() {
            return self.clone();
        }
        R::new(self.n.mul(&o.n), self.d.mul(&o.d))
    }
    fn inv(&self) -> R {
        if self.is_zero() {
            broken();
            return R::zero();
        }
        // a proof that divides by a parameter expression holds where it is not zero
        let mut vs = Vec::new();
        p_vars(&self.n, &mut vs);
        if !vs.is_empty() && vs.iter().all(|&v| (PV..ZV).contains(&v) && Some(v) != ivar()) {
            CONDS.with(|c| {
                let mut c = c.borrow_mut();
                if !c.contains(&self.n) {
                    c.push(self.n.clone());
                }
            });
        }
        R::new(self.d.clone(), self.n.clone())
    }
    fn div(&self, o: &R) -> R {
        self.mul(&o.inv())
    }
    fn scale(&self, k: &Num) -> R {
        self.mul(&R::num(k.clone()))
    }
    fn powi(&self, k: i64) -> R {
        if k < 0 {
            return self.inv().powi(-k);
        }
        let mut acc = R::one();
        for _ in 0..k {
            acc = acc.mul(self);
        }
        acc
    }
    fn as_num(&self) -> Option<Num> {
        match (&self.n, &self.d) {
            (P::C(a), P::C(b)) => Some(a.div(b)),
            _ => None,
        }
    }
    /// The outermost variable index (`usize::MAX` for a number).
    fn top(&self) -> usize {
        self.n.level().min(self.d.level())
    }
    fn has(&self, l: usize) -> bool {
        p_has(&self.n, l) || p_has(&self.d, l)
    }
    fn eval(&self, val: &dyn Fn(usize) -> Num) -> Option<Num> {
        let d = p_eval(&self.d, val);
        (!d.is_zero()).then(|| p_eval(&self.n, val).div(d))
    }
}

/// A field for polynomial arithmetic: [`R`], or `R(α)` for a root of a quadratic.
trait Fld: Clone + PartialEq {
    fn fadd(&self, o: &Self) -> Self;
    fn fneg(&self) -> Self;
    fn fmul(&self, o: &Self) -> Self;
    fn finv(&self) -> Self;
    fn fzero(&self) -> Self;
    fn fis_zero(&self) -> bool;
}

impl Fld for R {
    fn fadd(&self, o: &R) -> R {
        self.add(o)
    }
    fn fneg(&self) -> R {
        self.neg()
    }
    fn fmul(&self, o: &R) -> R {
        self.mul(o)
    }
    fn finv(&self) -> R {
        self.inv()
    }
    fn fzero(&self) -> R {
        R::zero()
    }
    fn fis_zero(&self) -> bool {
        self.is_zero()
    }
}

/// `u + w·α` with `α² + p·α + q = 0`.
#[derive(Clone, Debug, PartialEq)]
struct Q2 {
    u: R,
    w: R,
    p: Num,
    q: Num,
}

impl Fld for Q2 {
    fn fadd(&self, o: &Q2) -> Q2 {
        Q2 { u: self.u.add(&o.u), w: self.w.add(&o.w), ..self.clone() }
    }
    fn fneg(&self) -> Q2 {
        Q2 { u: self.u.neg(), w: self.w.neg(), ..self.clone() }
    }
    fn fmul(&self, o: &Q2) -> Q2 {
        let ww = self.w.mul(&o.w);
        Q2 {
            u: self.u.mul(&o.u).sub(&ww.scale(&self.q)),
            w: self.u.mul(&o.w).add(&o.u.mul(&self.w)).sub(&ww.scale(&self.p)),
            ..self.clone()
        }
    }
    fn finv(&self) -> Q2 {
        // (u + wα)(u + wᾱ) = u² − p·u·w + q·w²
        let n = self.u.mul(&self.u).sub(&self.u.mul(&self.w).scale(&self.p)).add(&self.w.mul(&self.w).scale(&self.q));
        let ni = n.inv();
        Q2 { u: self.u.sub(&self.w.scale(&self.p)).mul(&ni), w: self.w.neg().mul(&ni), ..self.clone() }
    }
    fn fzero(&self) -> Q2 {
        Q2 { u: R::zero(), w: R::zero(), ..self.clone() }
    }
    fn fis_zero(&self) -> bool {
        self.u.is_zero() && self.w.is_zero()
    }
}

/// A polynomial with coefficients in a field, lowest power first, no trailing zeros.
#[derive(Clone, Debug, PartialEq)]
struct Pl<F>(Vec<F>);

impl<F: Fld> Pl<F> {
    fn new(mut v: Vec<F>) -> Self {
        while v.last().is_some_and(|c| c.fis_zero()) {
            v.pop();
        }
        Pl(v)
    }
    fn zero() -> Self {
        Pl(Vec::new())
    }
    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
    fn deg(&self) -> i64 {
        self.0.len() as i64 - 1
    }
    fn lc(&self) -> &F {
        self.0.last().expect("a nonzero polynomial")
    }
    fn add(&self, o: &Self) -> Self {
        let n = self.0.len().max(o.0.len());
        Pl::new(
            (0..n)
                .map(|i| match (self.0.get(i), o.0.get(i)) {
                    (Some(a), Some(b)) => a.fadd(b),
                    (Some(a), None) | (None, Some(a)) => a.clone(),
                    (None, None) => unreachable!(),
                })
                .collect(),
        )
    }
    fn neg(&self) -> Self {
        Pl(self.0.iter().map(|c| c.fneg()).collect())
    }
    fn sub(&self, o: &Self) -> Self {
        self.add(&o.neg())
    }
    fn scale(&self, k: &F) -> Self {
        Pl::new(self.0.iter().map(|c| c.fmul(k)).collect())
    }
    fn mul(&self, o: &Self) -> Self {
        if self.is_zero() || o.is_zero() {
            return Pl::zero();
        }
        let mut v = vec![self.0[0].fzero(); self.0.len() + o.0.len() - 1];
        for (i, a) in self.0.iter().enumerate() {
            if a.fis_zero() {
                continue;
            }
            for (j, b) in o.0.iter().enumerate() {
                v[i + j] = v[i + j].fadd(&a.fmul(b));
            }
        }
        Pl::new(v)
    }
    fn shift(&self, k: usize) -> Self {
        if self.is_zero() {
            return Pl::zero();
        }
        let mut v = vec![self.0[0].fzero(); k];
        v.extend(self.0.iter().cloned());
        Pl(v)
    }
    fn divrem(&self, d: &Self) -> (Self, Self) {
        let mut r = self.clone();
        if d.is_zero() {
            broken();
            return (Pl::zero(), r);
        }
        if r.deg() < d.deg() {
            return (Pl::zero(), r);
        }
        let inv = d.lc().finv();
        let mut q = vec![d.lc().fzero(); (r.deg() - d.deg() + 1) as usize];
        while !r.is_zero() && r.deg() >= d.deg() {
            if exhausted() {
                broken();
                break;
            }
            let k = (r.deg() - d.deg()) as usize;
            let c = r.lc().fmul(&inv);
            let before = r.deg();
            r = r.sub(&d.scale(&c).shift(k));
            q[k] = c;
            if r.deg() >= before {
                broken();
                break;
            }
        }
        (Pl::new(q), r)
    }
    fn monic(&self) -> Self {
        if self.is_zero() {
            return Pl::zero();
        }
        self.scale(&self.lc().finv())
    }
    fn gcd(&self, o: &Self) -> Self {
        let (mut a, mut b) = (self.clone(), o.clone());
        while !b.is_zero() {
            if exhausted() {
                broken();
                break;
            }
            let r = a.divrem(&b).1;
            a = b;
            b = r;
        }
        a.monic()
    }
}

type Rp = Pl<R>;

/// `K(α)` for a root `α` of an irreducible polynomial `f` over ℚ: a polynomial in `α` of
/// degree below `deg f`, coefficients in `K`.
#[derive(Clone, Debug, PartialEq)]
struct Alg {
    c: Rp,
    f: std::rc::Rc<Rp>,
}
impl Fld for Alg {
    fn fadd(&self, o: &Alg) -> Alg {
        Alg { c: self.c.add(&o.c), f: self.f.clone() }
    }
    fn fneg(&self) -> Alg {
        Alg { c: self.c.neg(), f: self.f.clone() }
    }
    fn fmul(&self, o: &Alg) -> Alg {
        Alg { c: self.c.mul(&o.c).divrem(&self.f).1, f: self.f.clone() }
    }
    fn finv(&self) -> Alg {
        let (s, _, g) = ext_euclid(&self.c, &self.f);
        if g.deg() != 0 {
            broken();
        }
        Alg { c: s, f: self.f.clone() }
    }
    fn fzero(&self) -> Alg {
        Alg { c: Rp::zero(), f: self.f.clone() }
    }
    fn fis_zero(&self) -> bool {
        self.c.is_zero()
    }
}

fn monomial(c: R, k: usize) -> Rp {
    Pl::new(vec![c]).shift(k)
}
fn one_p() -> Rp {
    Pl(vec![R::one()])
}
/// `r` as a polynomial in `v_l`, if its denominator is free of `v_l`.
fn to_poly(r: &R, l: usize) -> Option<Rp> {
    if p_has(&r.d, l) {
        return None;
    }
    Some(Pl::new(p_coeffs(&r.n, l).into_iter().map(|c| R::new(c, r.d.clone())).collect()))
}
/// Numerator and monic denominator of `r` as polynomials in `v_l`, coprime.
fn frac(r: &R, l: usize) -> (Rp, Rp) {
    let mut n = Pl::new(p_coeffs(&r.n, l).into_iter().map(R::poly).collect());
    let mut d = Pl::new(p_coeffs(&r.d, l).into_iter().map(R::poly).collect());
    let common = |iv: usize| {
        // a common factor over ℚ(i) divides gcd(n·n̄, d) over ℚ
        let (n0, n1) = split_i(&r.n, iv);
        p_has(&mpoly::gcd(&n0.mul(&n0).add(&n1.mul(&n1)), &r.d), l)
    };
    if ivar().is_some_and(|iv| d.deg() > 0 && p_has(&r.n, iv) && common(iv)) {
        // a factor such as t − i is common to n and the real d only over ℚ(i)
        let g = n.gcd(&d);
        if g.deg() > 0 && !exhausted() {
            let (n2, d2) = (n.divrem(&g).0, d.divrem(&g).0);
            if exhausted() || d2.is_zero() {
                broken();
            } else {
                (n, d) = (n2, d2);
            }
        }
    }
    let inv = d.lc().inv();
    (n.scale(&inv), d.scale(&inv))
}
fn from_poly(p: &Rp, l: usize) -> R {
    let t = R::var(l);
    p.0.iter().rev().fold(R::zero(), |acc, c| acc.mul(&t).add(c))
}
/// The formal derivative `d/dt`.
fn dtp(p: &Rp) -> Rp {
    Pl::new(p.0.iter().enumerate().skip(1).map(|(i, c)| c.scale(&Num::int(i as i128))).collect())
}
/// `gcd(a, b)` (monic) in `K[v_l]` through the multivariate GCD of the numerators
/// (Gauss's lemma), which keeps coefficients smaller than Euclid over `K`.
fn rgcd(a: &Rp, b: &Rp, l: usize) -> Rp {
    if a.is_zero() {
        return b.monic();
    }
    if b.is_zero() {
        return a.monic();
    }
    if ivar().is_some() {
        // the multivariate GCD over ℚ does not know i² = −1
        return a.gcd(b).monic();
    }
    let g = mpoly::gcd(&from_poly(a, l).n, &from_poly(b, l).n);
    match to_poly(&R::poly(g), l) {
        Some(p) if !p.is_zero() => p.monic(),
        _ => {
            broken();
            one_p()
        }
    }
}
/// Square-free decomposition (Yun): entry `i` is the product of the factors of
/// multiplicity `i + 1`, each monic.
fn squarefree(f: &Rp, l: usize) -> Vec<Rp> {
    let f = f.monic();
    let fp = dtp(&f);
    let b = rgcd(&f, &fp, l);
    let mut c = f.divrem(&b).0;
    let mut d = fp.divrem(&b).0.sub(&dtp(&c));
    let mut out = Vec::new();
    while c.deg() > 0 {
        let a = rgcd(&c, &d, l);
        c = c.divrem(&a).0;
        d = d.divrem(&a).0.sub(&dtp(&c));
        out.push(a);
        if out.len() > 64 {
            broken();
            break;
        }
    }
    out
}
/// `(s, t, g)` with `s·a + t·b = g = gcd(a, b)` (monic).
fn ext_euclid(a: &Rp, b: &Rp) -> (Rp, Rp, Rp) {
    let (mut r0, mut r1) = (a.clone(), b.clone());
    let (mut s0, mut s1) = (one_p(), Rp::zero());
    let (mut t0, mut t1) = (Rp::zero(), one_p());
    while !r1.is_zero() {
        if exhausted() {
            broken();
            break;
        }
        let (q, r) = r0.divrem(&r1);
        let s2 = s0.sub(&q.mul(&s1));
        let t2 = t0.sub(&q.mul(&t1));
        r0 = r1;
        r1 = r;
        s0 = s1;
        s1 = s2;
        t0 = t1;
        t1 = t2;
    }
    if r0.is_zero() {
        return (s0, t0, r0);
    }
    let inv = r0.lc().inv();
    (s0.scale(&inv), t0.scale(&inv), r0.scale(&inv))
}
/// `(s, t)` with `s·a + t·b = c` and `deg s < deg b`, when `gcd(a, b)` divides `c`.
fn diophantine(a: &Rp, b: &Rp, c: &Rp) -> Option<(Rp, Rp)> {
    let (s0, t0, g) = ext_euclid(a, b);
    let (q, r) = c.divrem(&g);
    if !r.is_zero() {
        return None;
    }
    let (s, t) = (s0.mul(&q), t0.mul(&q));
    let (qq, s) = s.divrem(b);
    Some((s, t.add(&qq.mul(a))))
}
/// The resultant of `a` and `b` (Euclidean remainder sequence over the field).
fn resultant(a: &Rp, b: &Rp) -> R {
    let (mut a, mut b) = (a.clone(), b.clone());
    let mut acc = R::one();
    loop {
        if a.is_zero() || b.is_zero() || exhausted() {
            return R::zero();
        }
        let (da, db) = (a.deg(), b.deg());
        if db == 0 {
            return acc.mul(&b.lc().powi(da));
        }
        if da == 0 {
            return acc.mul(&a.lc().powi(db));
        }
        let r = a.divrem(&b).1;
        if r.is_zero() {
            return R::zero();
        }
        if (da * db) % 2 == 1 {
            acc = acc.neg();
        }
        acc = acc.mul(&b.lc().powi(da - r.deg()));
        a = b;
        b = r;
    }
}

// ------------------------------------------------------------------ the tower

#[derive(Clone, Debug)]
enum Kind {
    Base,
    Log,
    Atan,
    /// `Dt = a'·t`, holding `a'`.
    Exp(R),
}

#[derive(Clone, Debug)]
struct Lev {
    kind: Kind,
    /// The monomial as an expression (`x`, `e^u`, `log(u)`, `atan(u)`).
    expr: Expr,
    /// The argument `u` as a field element (for `x`: `x`).
    arg: R,
    dt: R,
    /// For an exponential: the exponent `u0` it was built from (`t = e^(u0/den)`).
    key: Expr,
    den: i64,
    /// For `t = e^(i·u)` (a trigonometric monomial): the real `u`.
    trig: Option<R>,
}

/// The logarithmic part and the rest of an integral.
#[derive(Clone, Debug)]
struct Int {
    rat: R,
    logs: Vec<(R, R)>,
    extra: Vec<Extra>,
}

/// A sum over the roots of a polynomial, kept as data until the end (its real form for
/// a trigonometric tower needs the whole tower): `c·Σ α·log(a + α·b)` over the roots of
/// `z² + p·z + q`, or `c·Σ_{f(α)=0} α·log(v(α))` with `v` in the variable `ZV`.
#[derive(Clone, Debug)]
enum Extra {
    Quad { a: R, b: R, p: Num, q: Num, c: R },
    Roots { f: Rp, v: R, c: R },
}
impl Int {
    fn zero() -> Int {
        Int { rat: R::zero(), logs: Vec::new(), extra: Vec::new() }
    }
    fn rat(r: R) -> Int {
        Int { rat: r, ..Int::zero() }
    }
    fn absorb(&mut self, o: Int) {
        self.rat = self.rat.add(&o.rat);
        self.logs.extend(o.logs);
        self.extra.extend(o.extra);
    }
}

struct Ctx {
    x: Expr,
    /// The integrand in the tower.
    f: R,
    levs: Vec<Lev>,
    params: Vec<Expr>,
    kmap: Vec<(Expr, R)>,
    /// Real expressions for levels built on trigonometric ones (`log(cos x)` instead of
    /// its form in `e^(i·x)`), filled in by [`Ctx::real_int_expr`].
    real: std::cell::RefCell<Vec<Option<Expr>>>,
    /// The constants `c` of arctangents that are not new monomials, `atan(tan x) = x + c`
    /// (`c` is constant between the jumps): the symbol and its value as an expression.
    consts: Vec<(Expr, Expr)>,
}

enum Fail {
    Unsupported,
    /// Build the exponential of exponent `.0` as `t = e^(.0/.1)`, so that a fractional
    /// multiple of it (`e^(x/2)` next to `e^x`) is a power of `t`.
    Refine(Expr, i64),
}

impl Ctx {
    fn level(&self, r: &R) -> Option<usize> {
        let i = r.top();
        (i <= XV && i + self.levs.len() > XV).then(|| XV - i)
    }
    fn is_const(&self, r: &R) -> bool {
        self.level(r).is_none()
    }
    fn dp(&self, p: &P) -> R {
        let mut acc = R::zero();
        for (k, lev) in self.levs.iter().enumerate() {
            let l = lv(k);
            if p_has(p, l) {
                acc = acc.add(&R::poly(p.deriv(l)).mul(&lev.dt));
            }
        }
        acc
    }
    /// The derivation `D = d/dx` on the tower.
    fn d(&self, r: &R) -> R {
        if self.is_const(r) {
            return R::zero();
        }
        let (dn, dd) = (self.dp(&r.n), self.dp(&r.d));
        let (n, d) = (R::poly(r.n.clone()), R::poly(r.d.clone()));
        dn.mul(&d).sub(&n.mul(&dd)).div(&d.mul(&d))
    }
    /// `D` on a polynomial in the level-`k` monomial.
    fn dpoly(&self, p: &Rp, k: usize) -> Rp {
        let l = lv(k);
        match to_poly(&self.d(&from_poly(p, l)), l) {
            Some(q) => q,
            None => {
                broken();
                Rp::zero()
            }
        }
    }
    fn normal_part(&self, d: &Rp, k: usize) -> (Rp, usize) {
        match self.levs[k].kind {
            Kind::Exp(_) => {
                let e = d.0.iter().take_while(|c| c.is_zero()).count();
                (Pl(d.0[e..].to_vec()), e)
            }
            _ => (d.clone(), 0),
        }
    }

    // -------------------------------------------------------------- building

    fn param(&mut self, e: &Expr) -> R {
        let j = match self.params.iter().position(|p| p == e) {
            Some(j) => j,
            None => {
                self.params.push(e.clone());
                self.params.len() - 1
            }
        };
        R::var(PV + j)
    }

    fn conv(&mut self, e: &Expr) -> Option<R> {
        let x = self.x.clone();
        match e.node() {
            // a float is kept as a constant of its own (no proof is claimed with one)
            Node::Num(n) if !n.is_exact() => Some(self.param(e)),
            Node::Num(n) => Some(R::num(n.clone())),
            Node::Sym(_) if *e == x => Some(R::var(XV)),
            Node::Add(v) => {
                let mut acc = R::zero();
                for t in v {
                    acc = acc.add(&self.conv(t)?);
                }
                Some(acc)
            }
            Node::Mul(v) => {
                let mut acc = R::one();
                for t in v {
                    acc = acc.mul(&self.conv(t)?);
                }
                Some(acc)
            }
            Node::Pow(b, k) if k.as_num().is_some_and(|n| n.is_integer()) => {
                let k = k.as_num()?.as_integer()?;
                if k.abs() > 64 {
                    return None;
                }
                let b = self.conv(b)?;
                if b.is_zero() && k < 0 {
                    return None;
                }
                Some(b.powi(k as i64))
            }
            _ if e.free_of(&x) => Some(self.param(e)),
            Node::Pow(..) | Node::Fun(Func::Log | Func::Atan, _) => self.kmap.iter().find(|(k, _)| k == e).map(|(_, r)| r.clone()),
            _ => None,
        }
    }

    fn var_expr(&self, l: usize) -> Expr {
        if l <= XV {
            if let Some(Some(e)) = self.real.borrow().get(XV - l) {
                return e.clone();
            }
            self.levs[XV - l].expr.clone()
        } else if (PV..ZV).contains(&l) {
            self.params[l - PV].clone()
        } else {
            self.z_sym()
        }
    }
    /// The name of the bound variable of a `rootsum`.
    fn z_sym(&self) -> Expr {
        let z = Expr::sym("z");
        if self.x == z || self.params.contains(&z) {
            Expr::sym("_z")
        } else {
            z
        }
    }
    /// `Σ c_j·z^j` for constant coefficients.
    fn poly_z(&self, f: &Rp, e: &dyn Fn(&R) -> Option<Expr>) -> Option<Expr> {
        let z = self.z_sym();
        let mut terms = Vec::new();
        for (j, c) in f.0.iter().enumerate() {
            terms.push(e(c)? * z.powi(j as i128));
        }
        Some(Expr::add(terms))
    }
    /// `Σ α·log(a + α·b)` over the roots of `z² + p·z + q` (irreducible), with `e` giving
    /// the expression of an element: a logarithm and, for complex roots, an arctangent.
    #[allow(clippy::too_many_arguments)]
    fn quad_expr(&self, a: &R, b: &R, p: &Num, q: &Num, e: &dyn Fn(&R) -> Option<Expr>) -> Option<Expr> {
        // Σ α·log(A + αB) = −p/2·log(N) + (√Δ/2)·log((U + √Δ/2·B)/(U − √Δ/2·B))
        let half_p = p.div(Num::int(2));
        let nn = a.mul(a).sub(&a.mul(b).scale(p)).add(&b.mul(b).scale(q));
        let mut terms = vec![Expr::num(half_p.neg()) * e(&nn)?.log()];
        let delta = p.mul(p).sub(q.mul(Num::int(4)));
        let u = e(&a.sub(&b.scale(&half_p)))?;
        let b = e(b)?;
        if delta.is_positive() {
            let s = Expr::num(delta).sqrt() / Expr::int(2);
            terms.push(s.clone() * ((u.clone() + s.clone() * b.clone()) / (u - s * b)).log());
        } else {
            let s = Expr::num(delta.neg()).sqrt() / Expr::int(2);
            terms.push(Expr::int(-2) * s.clone() * Expr::fun(Func::Atan, s * b / u));
        }
        Some(Expr::add(terms))
    }
    fn extra_expr(&self, x: &Extra) -> Expr {
        let e = |r: &R| Some(self.expr(r));
        let z = self.z_sym();
        match x {
            Extra::Quad { a, b, p, q, c } => self.expr(c) * self.quad_expr(a, b, p, q, &e).unwrap_or_else(Expr::zero),
            Extra::Roots { f, v, c } => {
                let g = self.expr(c) * z.clone() * self.expr(v).log();
                crate::sum::rootsum(&self.poly_z(f, &e).unwrap_or_else(Expr::zero), &z, &g)
            }
        }
    }
    /// The real part of an [`Extra`] in a trigonometric tower.
    fn real_extra_expr(&self, x: &Extra) -> Option<Expr> {
        let e = |r: &R| self.re_expr(r);
        let z = self.z_sym();
        let real_f = |f: &Rp| f.0.iter().all(|c| self.sigma(c) == *c);
        match x {
            Extra::Quad { a, b, p, q, c } if self.sigma(c) == *c => {
                // Re Σ α·log v_α = ½·Σ α·log(v_α·σv_α) (the roots are closed under
                // conjugation), and v·σv = A' + α·B' with A', B' fixed by σ
                let (sa, sb) = (self.sigma(a), self.sigma(b));
                let a2 = a.mul(&sa).sub(&b.mul(&sb).scale(q));
                let b2 = a.mul(&sb).add(&b.mul(&sa)).sub(&b.mul(&sb).scale(p));
                Some(e(c)? * self.quad_expr(&a2, &b2, p, q, &e)? / Expr::int(2))
            }
            Extra::Quad { a, b, p, q, c } => {
                let f = Pl::new(vec![R::num(q.clone()), R::num(p.clone()), R::one()]);
                let v = a.add(&R::var(ZV).mul(b));
                self.real_extra_expr(&Extra::Roots { f, v, c: c.clone() })
            }
            Extra::Roots { f, v, c } if real_f(f) => {
                // Re Σ c·α·log v_α, with α kept as a (formally real) variable
                let g = Expr::add(self.real_log_terms(&c.mul(&R::var(ZV)), v)?);
                Some(crate::sum::rootsum(&self.poly_z(f, &e)?, &z, &g))
            }
            Extra::Roots { .. } => {
                trace("a root sum with complex coefficients");
                None
            }
        }
    }
    fn p_expr(&self, p: &P) -> Expr {
        match p {
            P::C(n) => Expr::num(n.clone()),
            P::V(l, cs) => {
                let v = self.var_expr(*l);
                Expr::add(cs.iter().enumerate().filter(|(_, c)| !c.is_zero()).map(|(i, c)| self.p_expr(c) * v.powi(i as i128)).collect())
            }
        }
    }
    fn expr(&self, r: &R) -> Expr {
        self.p_expr(&r.n) / self.p_expr(&r.d)
    }
    /// `r` as polynomial part plus proper fraction in its top monomial (no large
    /// cancelling constants in one numerator).
    fn rat_expr(&self, r: &R) -> Expr {
        let Some(k) = self.level(r) else { return self.expr(r) };
        let l = lv(k);
        let (n, d) = frac(r, l);
        let (q, rem) = n.divrem(&d);
        let t = self.var_expr(l);
        let mut terms: Vec<Expr> = q.0.iter().enumerate().filter(|(_, c)| !c.is_zero()).map(|(i, c)| self.rat_expr(c) * t.powi(i as i128)).collect();
        if !rem.is_zero() {
            terms.push(self.expr(&from_poly(&rem, l).div(&from_poly(&d, l))));
        }
        Expr::add(terms)
    }
    fn int_expr(&self, i: &Int) -> Expr {
        let mut terms = vec![self.rat_expr(&i.rat)];
        for (c, v) in &i.logs {
            terms.push(self.expr(c) * self.expr(v).log());
        }
        terms.extend(i.extra.iter().map(|x| self.extra_expr(x)));
        Expr::add(terms)
    }

    // ---------------------------------------------------------- real forms

    /// The variables of the trigonometric levels (`t = e^(i·u)`).
    fn trig_vars(&self) -> Vec<usize> {
        self.levs.iter().enumerate().filter(|(_, l)| l.trig.is_some()).map(|(k, _)| lv(k)).collect()
    }

    /// Complex conjugation for real `x` and real constants: `i → −i`, `e^(i·u) → e^(−i·u)`.
    fn sigma(&self, r: &R) -> R {
        let Some(iv) = ivar() else { return r.clone() };
        let (mut n, mut d) = (R::poly(r.n.clone()), R::poly(r.d.clone()));
        let mut subs = vec![(iv, R::var(iv).neg())];
        subs.extend(self.trig_vars().into_iter().map(|v| (v, R::var(v).inv())));
        for (v, val) in subs {
            n = subst(&n, v, &val);
            d = subst(&d, v, &val);
        }
        n.div(&d)
    }

    /// A real expression for an element that `sigma` leaves fixed (`None` if it is not).
    fn re_expr(&self, w: &R) -> Option<Expr> {
        let tv = self.trig_vars();
        let Some(&l) = tv.iter().filter(|&&v| w.has(v)).min() else {
            if ivar().is_some_and(|iv| w.has(iv)) {
                trace(&format!("a value that is not real: {}", self.expr(w)));
                return None;
            }
            return Some(self.rat_expr(w));
        };
        // w = n/d = n·σ(d)/(d·σ(d)), both parts fixed by σ and Laurent in t
        let d = R::poly(w.d.clone());
        let sd = self.sigma(&d);
        let num = R::poly(w.n.clone()).mul(&sd);
        let den = d.mul(&sd);
        Some(self.laurent_re(&num, XV - l)? / self.laurent_re(&den, XV - l)?)
    }

    /// `Σ c_j·t^j` (Laurent in the trigonometric monomial `t = e^(i·u)` of level `k`, fixed
    /// by `sigma`) as `c_0 + Σ 2·(Re c_j·cos(j·u) − Im c_j·sin(j·u))`.
    fn laurent_re(&self, w: &R, k: usize) -> Option<Expr> {
        let (l, iv) = (lv(k), ivar()?);
        let (n, d) = frac(w, l);
        let m = d.0.iter().take_while(|c| c.is_zero()).count();
        if d.deg() != m as i64 {
            trace("not a Laurent polynomial");
            return None;
        }
        let coef = |j: i64| n.0.get((j + m as i64) as usize).filter(|_| j + m as i64 >= 0).cloned().unwrap_or_else(R::zero);
        let u = self.re_expr(self.levs[k].trig.as_ref()?)?;
        let c0 = coef(0);
        if self.sigma(&c0) != c0 {
            trace("a constant term that is not real");
            return None;
        }
        let mut terms = vec![self.re_expr(&c0)?];
        let two_i = R::var(iv).scale(&Num::int(2));
        for j in 1..=(n.deg() - m as i64).max(m as i64) {
            let (c, cm) = (coef(j), coef(-j));
            let sc = self.sigma(&c);
            if sc != cm {
                trace("coefficients that are not conjugate");
                return None;
            }
            let re = c.add(&sc).scale(&Num::rat(1, 2));
            let im = c.sub(&sc).div(&two_i);
            let ju = Expr::int(j as i128) * u.clone();
            if !re.is_zero() {
                terms.push(Expr::int(2) * self.re_expr(&re)? * Expr::fun(Func::Cos, ju.clone()));
            }
            if !im.is_zero() {
                terms.push(Expr::int(-2) * self.re_expr(&im)? * Expr::fun(Func::Sin, ju));
            }
        }
        Some(Expr::add(terms))
    }

    /// The real part of an antiderivative found with `i` (for a real integrand it is one
    /// too): `Re(c·log v) = Re c·log|v| − Im c·arg v`.
    fn real_int_expr(&self, i: &Int) -> Option<Expr> {
        if ivar().is_none() {
            return Some(self.int_expr(i));
        }
        // every level other than e^(i·u) must be real, and every u; a real level built on
        // a trigonometric one gets a real expression
        let i_sym = Expr::sym(I_NAME);
        for (k, lev) in self.levs.iter().enumerate().skip(1) {
            let a = lev.trig.as_ref().unwrap_or(&lev.arg);
            if self.sigma(a) != *a {
                trace(&format!("a level that is not real: {}", lev.expr));
                return None;
            }
            let real = if lev.trig.is_none() && lev.expr.contains(&i_sym) {
                let ra = self.re_expr(&lev.arg)?;
                Some(match lev.kind {
                    Kind::Exp(_) => ra.exp(),
                    Kind::Log => ra.log(),
                    _ => Expr::fun(Func::Atan, ra),
                })
            } else {
                None
            };
            let mut r = self.real.borrow_mut();
            r.resize(k + 1, None);
            r[k] = real;
        }
        let half = Num::rat(1, 2);
        let mut terms = vec![self.re_expr(&i.rat.add(&self.sigma(&i.rat)).scale(&half))?];
        for (c, v) in &i.logs {
            terms.extend(self.real_log_terms(c, v)?);
        }
        for x in &i.extra {
            terms.push(self.real_extra_expr(x)?);
        }
        Some(Expr::add(terms))
    }

    /// `Re(c·log v) = Re c·log(v·σv)/2 − Im c·atan(Im v/Re v)`.
    fn real_log_terms(&self, c: &R, v: &R) -> Option<Vec<Expr>> {
        let iv = ivar()?;
        let half = Num::rat(1, 2);
        let two_i = R::var(iv).scale(&Num::int(2));
        let mut terms = Vec::new();
        let sc = self.sigma(c);
        let (cre, cim) = (c.add(&sc).scale(&half), c.sub(&sc).div(&two_i));
        let sv = self.sigma(v);
        if !cre.is_zero() {
            terms.push(self.re_expr(&cre)? * self.re_expr(&v.mul(&sv))?.log() / Expr::int(2));
        }
        let (vre, vim) = (v.add(&sv).scale(&half), v.sub(&sv).div(&two_i));
        if !cim.is_zero() && !vre.is_zero() && !vim.is_zero() {
            terms.push(Expr::int(-1) * self.re_expr(&cim)? * Expr::fun(Func::Atan, self.re_expr(&vim)? / self.re_expr(&vre)?));
        }
        Some(terms)
    }

    /// Whether `target` is a ℚ-linear combination of `basis`: `Some(Some(q))` (exact,
    /// verified), `Some(None)` (certainly not) or `None` (cannot tell).
    fn qspan(&self, target: &R, basis: &[R]) -> Option<Option<Vec<Num>>> {
        let m = basis.len();
        if m == 0 {
            return Some(target.is_zero().then(Vec::new));
        }
        let mut vars = Vec::new();
        for r in basis.iter().chain(std::iter::once(target)) {
            p_vars(&r.n, &mut vars);
            p_vars(&r.d, &mut vars);
        }
        for attempt in 0..4u64 {
            let mut rows = Vec::new();
            let mut pt = 0u64;
            while rows.len() < m + 3 && pt < 4 * (m as u64 + 3) {
                pt += 1;
                let val = |v: usize| sample(v as u64, pt, attempt);
                let mut row = Vec::with_capacity(m + 1);
                for r in basis.iter().chain(std::iter::once(target)) {
                    match r.eval(&val) {
                        Some(n) => row.push(n),
                        None => break,
                    }
                }
                if row.len() == m + 1 {
                    rows.push(row);
                }
            }
            match solve_overdetermined(rows, m) {
                Lin::Inconsistent => return Some(None),
                Lin::Unique(q) => {
                    let mut rest = target.clone();
                    for (b, c) in basis.iter().zip(&q) {
                        rest = rest.sub(&b.scale(c));
                    }
                    return Some(rest.is_zero().then_some(q));
                }
                Lin::Under => continue,
            }
        }
        let _ = vars;
        None
    }

    fn build(x: &Expr, e: &Expr, ks: &[Expr], refine: &[(Expr, i64)], params: &[Expr]) -> Result<(Ctx, R), Fail> {
        let mut c = Ctx {
            x: x.clone(),
            f: R::zero(),
            levs: vec![Lev { kind: Kind::Base, expr: x.clone(), arg: R::var(XV), dt: R::one(), key: x.clone(), den: 1, trig: None }],
            params: params.to_vec(),
            kmap: Vec::new(),
            real: std::cell::RefCell::new(Vec::new()),
            consts: Vec::new(),
        };
        for k in ks {
            let new_t = R::var(lv(c.levs.len()));
            match k.node() {
                Node::Pow(_, u) => {
                    let a = c.conv(u).ok_or(Fail::Unsupported)?;
                    let val = c.exp_of(u, &a, refine)?;
                    c.kmap.push((k.clone(), val));
                }
                Node::Fun(Func::Log, u) => {
                    let a = c.conv(u).ok_or(Fail::Unsupported)?;
                    let dt = c.d(&a).div(&a);
                    let (basis, which) = c.span_basis(false);
                    match c.qspan(&dt, &basis).ok_or(Fail::Unsupported)? {
                        None => {
                            // log(c·u0) = log(c) + t with the monomial t = log(u0)
                            let (mut u0, mut cs): (Vec<Expr>, Vec<Expr>) = u.factors().into_iter().partition(|f| !f.free_of(x));
                            if cs.iter().any(|c| c.contains(&Expr::sym(I_NAME))) {
                                // log(sin x) = log((t − 1/t)/(2i)): keep a factor i with its real argument
                                u0.append(&mut cs);
                            }
                            let (cst, u0) = (Expr::mul(cs), Expr::mul(u0));
                            let a = if cst.is_one() { a } else { c.conv(&u0).ok_or(Fail::Unsupported)? };
                            c.levs.push(Lev { kind: Kind::Log, expr: u0.log(), arg: a, dt, key: u0.clone(), den: 1, trig: None });
                            c.kmap.push((u0.log(), new_t.clone()));
                            let val = if cst.is_one() { new_t } else { new_t.add(&c.conv(&cst.log()).ok_or(Fail::Unsupported)?) };
                            c.kmap.push((k.clone(), val));
                        }
                        Some(qs) => {
                            // log(u) = Σ q·a_j + Σ r·t_k + log(K)/den with K constant
                            let den = qs.iter().fold(Num::ONE, |acc, q| acc.lcm(q.denom()));
                            let den_i = den.as_integer().filter(|d| *d <= 64).ok_or(Fail::Unsupported)? as i64;
                            let mut val = R::zero();
                            let mut kk = a.powi(den_i);
                            for (q, &j) in qs.iter().zip(&which) {
                                if q.is_zero() {
                                    continue;
                                }
                                let lev = c.levs[j].clone();
                                let tj = R::var(lv(j));
                                let qd = q.mul(&den).as_integer().ok_or(Fail::Unsupported)? as i64;
                                match lev.kind {
                                    Kind::Exp(_) => {
                                        val = val.add(&lev.arg.scale(q));
                                        kk = kk.mul(&tj.powi(-qd));
                                    }
                                    _ => {
                                        val = val.add(&tj.scale(q));
                                        kk = kk.mul(&lev.arg.powi(-qd));
                                    }
                                }
                            }
                            if !c.is_const(&kk) {
                                return Err(Fail::Unsupported);
                            }
                            if !kk.is_one() {
                                let ce = c.expr(&kk).log() / Expr::num(den);
                                val = val.add(&c.conv(&ce).ok_or(Fail::Unsupported)?);
                            }
                            c.kmap.push((k.clone(), val));
                        }
                    }
                }
                Node::Fun(Func::Atan, u) if c.atan_of_trig(k, u).is_some() => {}
                Node::Fun(Func::Atan, u) => {
                    let a = c.conv(u).ok_or(Fail::Unsupported)?;
                    let dt = c.d(&a).div(&R::one().add(&a.mul(&a)));
                    let (basis, _) = c.span_basis(true);
                    match c.qspan(&dt, &basis).ok_or(Fail::Unsupported)? {
                        None => {
                            c.levs.push(Lev { kind: Kind::Atan, expr: k.clone(), arg: a, dt, key: k.clone(), den: 1, trig: None });
                            c.kmap.push((k.clone(), new_t));
                        }
                        Some(_) => return Err(Fail::Unsupported),
                    }
                }
                _ => return Err(Fail::Unsupported),
            }
        }
        let f = c.conv(e).ok_or(Fail::Unsupported)?;
        c.f = f.clone();
        Ok((c, f))
    }

    /// `atan(u)` for `u` in a trigonometric tower with `(1 + i·u)/(1 − i·u) = κ·Π t_j^(n_j)`
    /// (`t_j = e^(i·v_j)`, `κ` constant): `atan(u) = Σ n_j·v_j/2 + c` with `c` constant
    /// between the jumps of `u` (`atan(tan x) = x + c`). `c` is a new constant (a symbol
    /// standing for `atan(u) − Σ n_j·v_j/2`); records the value in `kmap`.
    fn atan_of_trig(&mut self, k: &Expr, u: &Expr) -> Option<()> {
        let iv = ivar()?;
        let a = self.conv(u)?;
        let i = R::var(iv);
        let num = R::one().add(&i.mul(&a));
        let den = R::one().sub(&i.mul(&a));
        if num.is_zero() || den.is_zero() {
            return None;
        }
        let r = num.div(&den);
        let trig: Vec<(usize, R, R)> = self
            .levs
            .iter()
            .enumerate()
            .filter_map(|(j, l)| match (&l.kind, &l.trig) {
                (Kind::Exp(ap), Some(v)) => Some((j, ap.clone(), v.clone())),
                _ => None,
            })
            .collect();
        if trig.is_empty() {
            return None;
        }
        let basis: Vec<R> = trig.iter().map(|(_, ap, _)| ap.clone()).collect();
        let qs = self.qspan(&self.d(&r).div(&r), &basis)??;
        let mut rest = r;
        let mut val = R::zero();
        for (q, (j, _, v)) in qs.iter().zip(&trig) {
            let n = q.as_integer()?;
            rest = rest.div(&R::var(lv(*j)).powi(n as i64));
            val = val.add(&v.scale(&Num::rat(n, 2)));
        }
        if !self.is_const(&rest) {
            return None;
        }
        let sym = Expr::sym(&format!("%risch_c{}", self.consts.len()));
        let value = Expr::fun(Func::Atan, self.re_expr(&a)?) - self.re_expr(&val)?;
        val = val.add(&self.param(&sym));
        self.consts.push((sym, value));
        self.kmap.push((k.clone(), val));
        Some(())
    }

    /// `e^u` (with `a` = `u` in the field): a new exponential level, or the value of a
    /// dependent one in terms of the levels so far.
    fn exp_of(&mut self, u: &Expr, a: &R, refine: &[(Expr, i64)]) -> Result<R, Fail> {
        let x = self.x.clone();
        // a complex exponent: e^(p + i·q) = e^p·e^(i·q), each built on its own
        if let Some(iv) = ivar() {
            if a.has(iv) || self.trig_vars().iter().any(|&v| a.has(v)) {
                // real and imaginary parts through the conjugation (i·sin x has no i)
                let sa = self.sigma(a);
                let re = a.add(&sa).scale(&Num::rat(1, 2));
                let im = a.sub(&sa).div(&R::var(iv).scale(&Num::int(2)));
                if !re.is_zero() && !im.is_zero() {
                    let (ue, ie) = (self.expr(&re), self.expr(&im) * self.i_expr());
                    let ia = im.mul(&R::var(iv));
                    return Ok(self.exp_of(&ue, &re, refine)?.mul(&self.exp_of(&ie, &ia, refine)?));
                }
            }
        }
        let new_t = R::var(lv(self.levs.len()));
        let ap = self.d(a);
        let (basis, which) = self.span_basis(false);
        match self.qspan(&ap, &basis).ok_or(Fail::Unsupported)? {
            None => {
                // e^(u0 + c) = e^c·t^den with the monomial t = e^(u0/den)
                let (u0, cs): (Vec<Expr>, Vec<Expr>) = u.terms().into_iter().partition(|t| !t.free_of(&x));
                let (cst, u0) = (Expr::add(cs), Expr::add(u0));
                let a0 = if cst.is_zero() { a.clone() } else { self.conv(&u0).ok_or(Fail::Unsupported)? };
                let den = refine.iter().find(|(k, _)| *k == u0).map_or(1, |(_, d)| *d);
                let (a0, ap0) = (a0.scale(&Num::rat(1, den as i128)), ap.scale(&Num::rat(1, den as i128)));
                // e^(i·u) with a real u is a trigonometric monomial; any other exponent
                // must be real
                let trig = match ivar() {
                    Some(iv) if self.sigma(&a0) != a0 => {
                        let u = a0.div(&R::var(iv));
                        if self.sigma(&u) != u {
                            return Err(Fail::Unsupported);
                        }
                        Some(u)
                    }
                    _ => None,
                };
                let expr = (u0.clone() / Expr::int(den as i128)).exp();
                self.levs.push(Lev { kind: Kind::Exp(ap0.clone()), expr: expr.clone(), arg: a0, dt: ap0.mul(&new_t), key: u0, den, trig });
                self.kmap.push((expr, new_t.clone()));
                let c = self.conv_const(&cst)?;
                Ok(new_t.powi(den).mul(&self.const_exp(&c)?))
            }
            Some(qs) => {
                let (mut val, mut cst) = (R::one(), a.clone());
                for (q, &j) in qs.iter().zip(&which) {
                    if q.is_zero() {
                        continue;
                    }
                    let lev = self.levs[j].clone();
                    let tj = R::var(lv(j));
                    let Some(qi) = q.is_integer().then(|| q.as_integer()).flatten() else {
                        return Err(match lev.kind {
                            // a fractional multiple of an exponential: refine its monomial
                            Kind::Exp(_) => Fail::Refine(lev.key.clone(), lev.den * q.denom().as_integer().unwrap_or(1) as i64),
                            _ => Fail::Unsupported,
                        });
                    };
                    match lev.kind {
                        Kind::Exp(_) => {
                            val = val.mul(&tj.powi(qi as i64));
                            cst = cst.sub(&lev.arg.scale(q));
                        }
                        _ => {
                            val = val.mul(&lev.arg.powi(qi as i64));
                            cst = cst.sub(&tj.scale(q));
                        }
                    }
                }
                if !self.is_const(&cst) {
                    return Err(Fail::Unsupported);
                }
                Ok(val.mul(&self.const_exp(&cst)?))
            }
        }
    }

    fn conv_const(&mut self, c: &Expr) -> Result<R, Fail> {
        self.conv(c).ok_or(Fail::Unsupported)
    }

    /// `e^c` for a constant `c` (with `i`: `e^(p + i·q) = e^p·(cos q + i·sin q)`).
    fn const_exp(&mut self, c: &R) -> Result<R, Fail> {
        if c.is_zero() {
            return Ok(R::one());
        }
        let (re, im) = match ivar() {
            Some(iv) if c.has(iv) => {
                let (n0, n1) = split_i(&c.n, iv);
                (R::new(n0, c.d.clone()), R::new(n1, c.d.clone()))
            }
            _ => (c.clone(), R::zero()),
        };
        let mut v = R::one();
        if !re.is_zero() {
            let e = self.expr(&re).exp();
            v = self.conv_const(&e)?;
        }
        if !im.is_zero() {
            let q = self.expr(&im);
            let (cq, sq) = (self.conv_const(&Expr::fun(Func::Cos, q.clone()))?, self.conv_const(&Expr::fun(Func::Sin, q))?);
            v = v.mul(&cq.add(&sq.mul(&R::var(ivar().ok_or(Fail::Unsupported)?))));
        }
        Ok(v)
    }

    /// `i` as an expression (the symbol the trigonometric rewrite uses).
    fn i_expr(&self) -> Expr {
        Expr::sym(I_NAME)
    }

    /// The derivatives that span the structure theorem's test: `a'` of every exponential
    /// and `Dt` of every logarithm (or of every arctangent).
    fn span_basis(&self, atan: bool) -> (Vec<R>, Vec<usize>) {
        let mut b = Vec::new();
        let mut w = Vec::new();
        for (j, lev) in self.levs.iter().enumerate() {
            match (&lev.kind, atan) {
                (Kind::Exp(ap), false) => {
                    b.push(ap.clone());
                    w.push(j);
                }
                (Kind::Log, false) | (Kind::Atan, true) => {
                    b.push(lev.dt.clone());
                    w.push(j);
                }
                _ => {}
            }
        }
        (b, w)
    }

    // -------------------------------------------------------------- integration

    /// `∫ f` for `f` in the field of levels `0..=k`.
    fn integrate(&self, f: &R, k: usize) -> Out<Int> {
        if exhausted() {
            return unk!();
        }
        if f.is_zero() {
            return Yes(Int::zero());
        }
        match self.level(f) {
            None => return Yes(Int::rat(f.mul(&R::var(XV)))),
            Some(j) if j < k => return self.integrate(f, j),
            _ => {}
        }
        match self.integrate_whole(f, k) {
            Out::Unknown => {}
            r => return r,
        }
        let Some(parts) = self.param_split(f) else { return Out::Unknown };
        // f = Σ π_j·g_j with constant monomials π_j: integrate each g_j
        let mut out = Int::zero();
        let mut nos = 0;
        for (pi, g) in parts {
            match self.integrate(&g, k) {
                Yes(i) => out.absorb(self.scale_int(i, &pi)),
                No => {
                    // the non-elementary part counts only where its coefficient is nonzero
                    CONDS.with(|c| c.borrow_mut().push(pi.n.clone()));
                    nos += 1;
                }
                Out::Unknown => return Out::Unknown,
            }
        }
        // one non-elementary part and the rest elementary: the sum is not elementary
        match nos {
            0 => Yes(out),
            1 => No,
            _ => unk!(),
        }
    }

    fn integrate_whole(&self, f: &R, k: usize) -> Out<Int> {
        let l = lv(k);
        let kind = self.levs[k].kind.clone();
        let (a, d) = frac(f, l);
        let (dn, e) = self.normal_part(&d, k);
        let (q, rm) = a.divrem(&d);
        let mut lau: BTreeMap<i64, R> = BTreeMap::new();
        let put = |lau: &mut BTreeMap<i64, R>, i: i64, c: &R| {
            if !c.is_zero() {
                let v = lau.remove(&i).unwrap_or_else(R::zero).add(c);
                if !v.is_zero() {
                    lau.insert(i, v);
                }
            }
        };
        for (i, c) in q.0.iter().enumerate() {
            put(&mut lau, i as i64, c);
        }
        let (na, nd) = if e > 0 {
            if dn.deg() == 0 {
                for (i, c) in rm.0.iter().enumerate() {
                    put(&mut lau, i as i64 - e as i64, c);
                }
                (Rp::zero(), one_p())
            } else {
                let te = one_p().shift(e);
                let (s, w) = opt!(diophantine(&dn, &te, &rm));
                for (i, c) in s.0.iter().enumerate() {
                    put(&mut lau, i as i64 - e as i64, c);
                }
                (w, dn)
            }
        } else {
            (rm, d)
        };
        let mut out = Int::zero();
        if nd.deg() > 0 && !na.is_zero() {
            let (g, a2, d2) = self.hermite(na, nd, k);
            out.rat = g;
            let (q2, r2) = a2.divrem(&d2);
            for (i, c) in q2.0.iter().enumerate() {
                put(&mut lau, i as i64, c);
            }
            if !r2.is_zero() {
                let (lg, rem) = tri!(self.residues(&r2, &d2, k));
                out.absorb(lg);
                let (rn, rd) = frac(&rem, l);
                let j = rd.0.iter().take_while(|c| c.is_zero()).count();
                if rd.deg() as usize != j || (j > 0 && !matches!(kind, Kind::Exp(_))) {
                    broken();
                    return unk!();
                }
                let lc = rd.lc().clone();
                for (i, c) in rn.0.iter().enumerate() {
                    put(&mut lau, i as i64 - j as i64, &c.div(&lc));
                }
            }
        }
        match kind {
            Kind::Base => {
                for (i, c) in lau {
                    if i < 0 || !self.is_const(&c) {
                        broken();
                        return unk!();
                    }
                    out.rat = out.rat.add(&c.scale(&Num::rat(1, i as i128 + 1)).mul(&R::var(XV).powi(i + 1)));
                }
            }
            Kind::Log | Kind::Atan => {
                if lau.keys().any(|&i| i < 0) {
                    broken();
                    return unk!();
                }
                let deg = lau.keys().max().copied().unwrap_or(-1);
                let p = Pl::new((0..=deg).map(|i| lau.get(&i).cloned().unwrap_or_else(R::zero)).collect());
                out.absorb(tri!(self.prim_poly(&p, k, true)));
            }
            Kind::Exp(ap) => {
                let t = R::var(l);
                for (i, c) in lau {
                    if i == 0 {
                        out.absorb(tri!(self.integrate(&c, k - 1)));
                    } else {
                        let y = tri!(self.rde(&ap.scale(&Num::int(i as i128)), &c, k - 1));
                        out.rat = out.rat.add(&y.mul(&t.powi(i)));
                    }
                }
            }
        }
        Yes(out)
    }

    /// `f = Σ π_j·g_j` with distinct monomials `π_j` in the parameters and parameter-free
    /// `g_j`, when there are two or more and the denominator is free of parameters.
    fn param_split(&self, f: &R) -> Option<Vec<(R, R)>> {
        let mut pv = Vec::new();
        p_vars(&f.n, &mut pv);
        pv.retain(|&v| (PV..ZV).contains(&v));
        if pv.is_empty() || {
            let mut dv = Vec::new();
            p_vars(&f.d, &mut dv);
            dv.iter().any(|&v| (PV..ZV).contains(&v))
        } {
            return None;
        }
        let mut parts = vec![(P::one(), f.n.clone())];
        for v in pv {
            let mut next = Vec::new();
            for (m, c) in parts {
                for (i, ci) in p_coeffs(&c, v).into_iter().enumerate() {
                    if !ci.is_zero() {
                        next.push((m.mul(&P::var_pow(v, i)), ci));
                    }
                }
            }
            parts = next;
        }
        (parts.len() >= 2).then(|| parts.into_iter().map(|(m, c)| (R::poly(m), R::new(c, f.d.clone()))).collect())
    }

    fn scale_int(&self, i: Int, c: &R) -> Int {
        let scale = |x: Extra| match x {
            Extra::Quad { a, b, p, q, c: c0 } => Extra::Quad { a, b, p, q, c: c0.mul(c) },
            Extra::Roots { f, v, c: c0 } => Extra::Roots { f, v, c: c0.mul(c) },
        };
        Int { rat: i.rat.mul(c), logs: i.logs.into_iter().map(|(k, v)| (k.mul(c), v)).collect(), extra: i.extra.into_iter().map(scale).collect() }
    }

    /// Hermite reduction of `a/d` (`d` normal): `(g, a2, d2)` with `a/d = Dg + a2/d2` and
    /// `d2` square-free.
    fn hermite(&self, a: Rp, d: Rp, k: usize) -> (R, Rp, Rp) {
        let l = lv(k);
        let mut g = R::zero();
        let (mut a, mut d) = (a, d);
        let sq = squarefree(&d, l);
        for (i, v) in sq.iter().enumerate() {
            let m = i + 1;
            if m < 2 || v.deg() <= 0 {
                continue;
            }
            let mut vm = one_p();
            for _ in 0..m {
                vm = vm.mul(v);
            }
            let u = d.divrem(&vm).0;
            for j in (1..m).rev() {
                let dv = self.dpoly(v, k);
                let rhs = a.scale(&R::int(-(j as i64)).inv());
                let Some((b, c)) = diophantine(&u.mul(&dv), v, &rhs) else {
                    broken();
                    return (g, a, d);
                };
                let mut vj = one_p();
                for _ in 0..j {
                    vj = vj.mul(v);
                }
                g = g.add(&from_poly(&b, l).div(&from_poly(&vj, l)));
                a = c.scale(&R::int(-(j as i64))).sub(&u.mul(&self.dpoly(&b, k)));
            }
            d = u.mul(v);
        }
        (g, a, d)
    }

    /// The Rothstein–Trager logarithmic part of `a/d` (`d` square-free and normal, `deg a <
    /// deg d`) and the remainder `a/d − D(log part)`, which has no normal poles. `No` when
    /// a residue is not constant.
    fn residues(&self, a: &Rp, d: &Rp, k: usize) -> Out<(Int, R)> {
        let l = lv(k);
        let dd = self.dpoly(d, k);
        let z = R::var(ZV);
        let res = resultant(d, &a.sub(&dd.scale(&z)));
        let zc = opt!(z_coeffs(&res));
        if zc.len() < 2 {
            broken();
            return unk!();
        }
        let lc = zc.last().unwrap().clone();
        let s: Vec<R> = zc.iter().map(|c| c.div(&lc)).collect();
        if s.iter().any(|c| !self.is_const(c)) {
            return No;
        }
        let mut out = Int::zero();
        let mut rem = from_poly(a, l).div(&from_poly(d, l));
        let nums: Option<Vec<Num>> = s.iter().map(|c| c.as_num()).collect();
        let gauss = if ivar().is_some() { gauss_roots(&s) } else { None };
        let linear = |alpha: R, out: &mut Int, rem: &mut R| {
            let v = rgcd(d, &a.sub(&dd.scale(&alpha)), l);
            if v.deg() <= 0 {
                return;
            }
            let vr = from_poly(&v, l);
            *rem = rem.sub(&alpha.mul(&self.d(&vr)).div(&vr));
            out.logs.push((alpha, vr));
        };
        match nums {
            _ if gauss.is_some() => {
                for r in gauss.unwrap_or_default() {
                    linear(r, &mut out, &mut rem);
                }
            }
            Some(ns) => {
                let (_, fs) = factor_upoly(&UPoly::new(ns));
                for (f, _) in fs {
                    match f.deg() {
                        1 => linear(R::num(f.0[0].div(&f.0[1]).neg()), &mut out, &mut rem),
                        2 => {
                            let (p, q) = (f.0[1].div(&f.0[2]), f.0[0].div(&f.0[2]));
                            let half_p = R::num(p.div(Num::int(2)).neg());
                            let m = rat_sqrt(&q.mul(Num::int(4)).sub(p.mul(&p)));
                            match (ivar(), m) {
                                // roots in ℚ(i): −p/2 ± i·m/2
                                (Some(iv), Some(m)) => {
                                    let im = R::var(iv).scale(&m.div(Num::int(2)));
                                    linear(half_p.add(&im), &mut out, &mut rem);
                                    linear(half_p.sub(&im), &mut out, &mut rem);
                                }
                                _ => self.quadratic(a, d, &dd, p, q, k, &mut out, &mut rem),
                            }
                        }
                        _ => self.root_sum(a, d, &dd, &f, k, &mut out, &mut rem),
                    }
                }
            }
            None if s.len() == 2 => linear(s[0].neg(), &mut out, &mut rem),
            None => return unk!(),
        }
        Yes((out, rem))
    }

    /// `Σ_{f(α)=0} α·log(gcd(d, a − α·Dd))` for an irreducible `f` of degree three or more,
    /// as a `rootsum` (the gcd is computed in `K(α)[t]`), and the remainder without those
    /// poles: for an exponential `t` also `−n·a'·Σα` with `n` the degree of the gcd.
    #[allow(clippy::too_many_arguments)]
    fn root_sum(&self, a: &Rp, d: &Rp, dd: &Rp, f: &UPoly, k: usize, out: &mut Int, rem: &mut R) {
        let l = lv(k);
        let lc = f.lc();
        let fz: Rp = Pl::new(f.0.iter().map(|c| R::num(c.div(&lc))).collect());
        let fr = std::rc::Rc::new(fz.clone());
        let mk = |c: Rp| Alg { c, f: fr.clone() };
        let dq: Pl<Alg> = Pl::new(d.0.iter().map(|c| mk(Pl::new(vec![c.clone()]))).collect());
        let n = a.0.len().max(dd.0.len());
        let aq: Pl<Alg> = Pl::new(
            (0..n)
                .map(|i| mk(Pl::new(vec![a.0.get(i).cloned().unwrap_or_else(R::zero), dd.0.get(i).map(|c| c.neg()).unwrap_or_else(R::zero)])))
                .collect(),
        );
        let v = dq.gcd(&aq);
        if v.deg() <= 0 {
            broken();
            return;
        }
        // the poles that belong to these residues: V = gcd(d, Res_z(f, a − z·Dd))
        let m = fz.deg() as usize;
        let mut nres = Rp::zero();
        for (j, c) in fz.0.iter().enumerate() {
            let mut term = Pl::new(vec![c.clone()]);
            for _ in 0..j {
                term = term.mul(a);
            }
            for _ in j..m {
                term = term.mul(dd);
            }
            nres = nres.add(&term);
        }
        let vv = rgcd(d, &nres, l);
        let w = d.divrem(&vv).0;
        let Some((s, _)) = diophantine(&w, &vv, a) else {
            broken();
            return;
        };
        *rem = rem.sub(&from_poly(&s, l).div(&from_poly(&vv, l)));
        if let Kind::Exp(ap) = &self.levs[k].kind {
            let trace = fz.0[m - 1].neg();
            *rem = rem.sub(&ap.mul(&trace).scale(&Num::int(v.deg() as i128)));
        }
        // Σ α·log(v(α, t)), with α the variable ZV
        let zr = |p: &Rp| p.0.iter().rev().fold(R::zero(), |acc, c| acc.mul(&R::var(ZV)).add(c));
        let t = R::var(l);
        let ve = v.0.iter().rev().fold(R::zero(), |acc, c| acc.mul(&t).add(&zr(&c.c)));
        out.extra.push(Extra::Roots { f: fz, v: ve, c: R::one() });
    }

    /// The pair of logarithms for the roots of `z² + p·z + q` (irreducible over ℚ), as a
    /// real expression: a logarithm and an arctangent when the roots are complex.
    #[allow(clippy::too_many_arguments)]
    fn quadratic(&self, a: &Rp, d: &Rp, dd: &Rp, p: Num, q: Num, k: usize, out: &mut Int, rem: &mut R) {
        let l = lv(k);
        let mk = |u: R, w: R| Q2 { u, w, p: p.clone(), q: q.clone() };
        let dq: Pl<Q2> = Pl::new(d.0.iter().map(|c| mk(c.clone(), R::zero())).collect());
        let n = a.0.len().max(dd.0.len());
        let aq: Pl<Q2> = Pl::new(
            (0..n)
                .map(|i| mk(a.0.get(i).cloned().unwrap_or_else(R::zero), dd.0.get(i).map(|c| c.neg()).unwrap_or_else(R::zero)))
                .collect(),
        );
        let v = dq.gcd(&aq);
        if v.deg() <= 0 {
            return;
        }
        let ar = from_poly(&Pl::new(v.0.iter().map(|c| c.u.clone()).collect()), l);
        let br = from_poly(&Pl::new(v.0.iter().map(|c| c.w.clone()).collect()), l);
        // remainder: the trace of α·DV/V
        let vv = mk(ar.clone(), br.clone());
        let x = mk(R::zero(), R::one()).fmul(&mk(self.d(&ar), self.d(&br))).fmul(&vv.finv());
        *rem = rem.sub(&x.u.scale(&Num::int(2)).sub(&x.w.scale(&p)));
        out.extra.push(Extra::Quad { a: ar, b: br, p, q, c: R::one() });
    }

    /// Logarithms `Σ c·log(v)` that equal `c_k·t_k + r` up to a constant, with `t_k` the
    /// level-`k` monomial and `r` built from the monomials below it (`log(x)` when
    /// `t_1 = log(x)`): `(c_k, r)`, or `None`.
    fn fold_logs(&self, ip: &Int, k: usize) -> Option<(R, R)> {
        let mut sum = R::zero();
        for (c, v) in &ip.logs {
            sum = sum.add(&c.mul(&self.d(v)).div(v));
        }
        for x in &ip.extra {
            sum = sum.add(&self.extra_deriv(x)?);
        }
        if sum.is_zero() {
            return Some((R::zero(), R::zero()));
        }
        let q = sum.div(&self.levs[k].dt);
        if self.is_const(&q) {
            return Some((q, R::zero()));
        }
        let mut basis = vec![self.levs[k].dt.clone()];
        let mut which = vec![k];
        for (j, lev) in self.levs.iter().enumerate().take(k) {
            match &lev.kind {
                Kind::Log => basis.push(lev.dt.clone()),
                Kind::Exp(ap) => basis.push(ap.clone()),
                _ => continue,
            }
            which.push(j);
        }
        let fold = |w: &R| -> Option<Vec<Num>> { self.qspan(w, &basis).flatten() };
        let term = |j: usize| match self.levs[j].kind {
            Kind::Exp(_) => self.levs[j].arg.clone(),
            _ => R::var(lv(j)),
        };
        if let Some(qs) = fold(&sum) {
            let mut r = R::zero();
            for (q, &j) in qs.iter().zip(&which).skip(1) {
                r = r.add(&term(j).scale(q));
            }
            return Some((R::num(qs[0].clone()), r));
        }
        // one logarithm at a time, for coefficients that are not rational (π, e, …)
        if !ip.extra.is_empty() {
            return None;
        }
        let (mut ck, mut r) = (R::zero(), R::zero());
        for (c, v) in &ip.logs {
            let qs = fold(&self.d(v).div(v))?;
            ck = ck.add(&c.scale(&qs[0]));
            for (q, &j) in qs.iter().zip(&which).skip(1) {
                r = r.add(&term(j).mul(c).scale(q));
            }
        }
        Some((ck, r))
    }

    /// The derivative of an [`Extra`] (in the field): for a pair of roots the trace of
    /// `α·DV/V`, `V = A + α·B`; `None` for a root sum.
    fn extra_deriv(&self, x: &Extra) -> Option<R> {
        let Extra::Quad { a, b, p, q, c } = x else { return None };
        let mk = |u: R, w: R| Q2 { u, w, p: p.clone(), q: q.clone() };
        let y = mk(R::zero(), R::one()).fmul(&mk(self.d(a), self.d(b))).fmul(&mk(a.clone(), b.clone()).finv());
        Some(y.u.scale(&Num::int(2)).sub(&y.w.scale(p)).mul(c))
    }

    /// [`Ctx::fold_logs`] for `∫ p_m` computed in the field below level `k`. When that
    /// field is `C(x)` a failure is a proof: `L − c·Dt` would be a sum of logarithmic
    /// derivatives (simple poles, no polynomial part) equal to a derivative in `C(x)`
    /// (no simple poles), so both are zero.
    fn fold_or_no(&self, ip: &Int, k: usize) -> Out<(R, R)> {
        if ip.extra.iter().any(|x| matches!(x, Extra::Roots { .. })) {
            return unk!();
        }
        match self.fold_logs(ip, k) {
            Some(v) => Yes(v),
            None if k == 1 => No,
            None => unk!(),
        }
    }

    /// `∫ p` for a polynomial `p` in a primitive monomial `t` (level `k`): from the top
    /// coefficient down, each `∫ p_m` must be `q_m + c·t` with `q_m` in the field below.
    /// With `logs` false new logarithms are not allowed (the result must lie in `K[t]`).
    fn prim_poly(&self, p: &Rp, k: usize, logs: bool) -> Out<Int> {
        let l = lv(k);
        let t = R::var(l);
        let mut p = p.clone();
        let mut out = Int::zero();
        while p.deg() >= 1 {
            let m = p.deg();
            let ip = tri!(self.integrate(p.lc(), k - 1));
            let (c, r) = tri!(self.fold_or_no(&ip, k));
            let c = c.scale(&Num::rat(1, m as i128 + 1));
            let contrib = c.mul(&t.powi(m + 1)).add(&ip.rat.add(&r).mul(&t.powi(m)));
            out.rat = out.rat.add(&contrib);
            let next = p.sub(&opt!(to_poly(&self.d(&contrib), l)));
            if next.deg() >= m {
                broken();
                return unk!();
            }
            p = next;
        }
        if let Some(p0) = p.0.first() {
            let ip = tri!(self.integrate(p0, k - 1));
            match self.fold_logs(&ip, k) {
                Some((c, r)) => out.rat = out.rat.add(&ip.rat).add(&r).add(&c.mul(&t)),
                _ if logs => out.absorb(ip),
                _ => {
                    tri!(self.fold_or_no(&ip, k));
                    return unk!();
                }
            }
        }
        Yes(out)
    }

    // -------------------------------------------------------------- Risch equation

    /// A solution `y` of `Dy + f·y = g` in the field of levels `0..=k`; `No` when none
    /// exists.
    fn rde(&self, f: &R, g: &R, k: usize) -> Out<R> {
        if exhausted() {
            return unk!();
        }
        if g.is_zero() {
            return Yes(R::zero());
        }
        let mut k = k;
        while k >= 1 && !f.has(lv(k)) && !g.has(lv(k)) {
            match self.levs[k].kind {
                Kind::Exp(_) => k -= 1,
                _ if f.is_zero() => {
                    // y = ∫ g, with at most a constant times the monomial as a new term
                    let ip = tri!(self.integrate(g, k - 1));
                    let (c, r) = tri!(self.fold_or_no(&ip, k));
                    return Yes(ip.rat.add(&r).add(&c.mul(&R::var(lv(k)))));
                }
                _ => match self.is_logderiv(&f.neg(), k - 1) {
                    Yes(false) => k -= 1,
                    _ => return unk!(),
                },
            }
        }
        let y = tri!(self.rde_at(f, g, k));
        // the equation must hold exactly
        if !self.d(&y).add(&f.mul(&y)).sub(g).is_zero() {
            broken();
            return unk!();
        }
        Yes(y)
    }

    fn rde_at(&self, f: &R, g: &R, k: usize) -> Out<R> {
        let l = lv(k);
        let kind = self.levs[k].kind.clone();
        let (mut f, mut g) = (f.clone(), g.clone());
        // weak normalisation: simple normal poles of f with positive integer residues
        let mut qw = R::one();
        let (fnum, fden) = frac(&f, l);
        let (dnf, _) = self.normal_part(&fden, k);
        if dnf.deg() > 0 {
            let g1 = rgcd(&dnf, &dtp(&dnf), l);
            let dstar = dnf.divrem(&g1).0;
            let d1 = dstar.divrem(&rgcd(&dstar, &g1, l)).0;
            if d1.deg() > 0 {
                let e = fden.divrem(&d1).0;
                let (w, _) = opt!(diophantine(&e, &d1, &fnum));
                let dd1 = self.dpoly(&d1, k);
                let res = resultant(&d1, &w.sub(&dd1.scale(&R::var(ZV))));
                let zc = opt!(z_coeffs(&res));
                for n in int_roots(&zc) {
                    if n <= 0 {
                        continue;
                    }
                    let qn = rgcd(&d1, &w.sub(&dd1.scale(&R::int(n as i64))), l);
                    qw = qw.mul(&from_poly(&qn, l).powi(n as i64));
                }
                if !qw.is_one() {
                    f = f.sub(&self.d(&qw).div(&qw));
                    g = g.mul(&qw);
                }
            }
        }
        // normal denominator: y = q/h
        let (_, fden) = frac(&f, l);
        let (_, gden) = frac(&g, l);
        let (dn, _) = self.normal_part(&fden, k);
        let (en, _) = self.normal_part(&gden, k);
        let p = rgcd(&dn, &en, l);
        let h = rgcd(&en, &dtp(&en), l).divrem(&rgcd(&p, &dtp(&p), l)).0;
        let hr = from_poly(&h, l);
        let dnr = from_poly(&dn, l);
        // h·dn·Dq + (dn·h·f − dn·Dh)·q = dn·h²·g
        let a = dn.mul(&h);
        let b = dnr.mul(&hr.mul(&f).sub(&self.d(&hr)));
        let c = dnr.mul(&hr).mul(&hr).mul(&g);
        let (bn, bd) = frac(&b, l);
        let (cn, cd) = frac(&c, l);
        let (bdn, eb) = self.normal_part(&bd, k);
        let (cdn, ec) = self.normal_part(&cd, k);
        if bdn.deg() > 0 {
            broken();
            return unk!();
        }
        if cdn.deg() > 0 {
            return No;
        }
        let b = bn.scale(&bdn.lc().inv());
        let c = cn.scale(&cdn.lc().inv());
        // special denominator (exponential): y = s·t^n
        let (a, b, c, nsp) = match &kind {
            Kind::Exp(ap) => {
                let order = |p: &Rp, e: usize| p.0.iter().take_while(|c| c.is_zero()).count() as i64 - e as i64;
                let nb = if b.is_zero() { i64::MAX } else { order(&b, eb) };
                let nc = order(&c, ec);
                let mut n = 0.min(nc - 0.min(nb));
                if nb == 0 {
                    let alpha = b.0[eb].div(&a.0[0]).neg();
                    match self.exp_logderiv_m(&alpha, ap, k - 1) {
                        Yes(Some(m)) => n = n.min(m),
                        Yes(None) => {}
                        _ => return unk!(),
                    }
                }
                let big_n = 0.max(if nb == i64::MAX { 0 } else { -nb }).max(n - nc);
                // a·Ds + (b + n·a·a')·s = c·t^(−n), times t^N
                let a2 = a.shift(big_n as usize);
                let bb = b.add(&a.shift(eb).scale(&ap.scale(&Num::int(n as i128))));
                let b2 = shift_signed(&bb, big_n - eb as i64);
                let c2 = shift_signed(&c, big_n - n - ec as i64);
                (a2, b2, c2, n)
            }
            _ => {
                if eb > 0 || ec > 0 {
                    broken();
                    return unk!();
                }
                (a, b, c, 0)
            }
        };
        if c.is_zero() {
            return Yes(R::zero());
        }
        let n = tri!(self.degree_bound(&a, &b, &c, k));
        let (b1, c1, m, alpha, beta) = tri!(self.spde(a, b, c, n, k));
        let hq = tri!(self.poly_rde(&b1, &c1, m, k));
        let q = alpha.mul(&hq).add(&beta);
        let y = from_poly(&q, l).mul(&R::var(l).powi(nsp)).div(&hr).div(&qw);
        Yes(y)
    }

    fn degree_bound(&self, a: &Rp, b: &Rp, c: &Rp, k: usize) -> Out<i64> {
        let (da, db, dc) = (a.deg(), b.deg(), c.deg());
        Yes(match &self.levs[k].kind {
            Kind::Base => {
                if b.is_zero() {
                    0.max(dc - da + 1)
                } else {
                    let mut n = 0.max(dc - db.max(da - 1));
                    if db == da - 1 {
                        let alpha = b.lc().div(a.lc()).neg();
                        if let Some(v) = alpha.as_num() {
                            if v.is_integer() && !v.is_negative() {
                                n = n.max(opt!(v.as_integer()) as i64);
                            }
                        }
                    }
                    n
                }
            }
            Kind::Log | Kind::Atan => {
                if b.is_zero() {
                    0.max(dc - da + 1)
                } else {
                    let mut n = if db > da { 0.max(dc - db) } else { 0.max(dc - da) };
                    if da == db + 1 {
                        // α = m·Dt + Dz raises the bound to m
                        let alpha = b.lc().div(a.lc()).neg();
                        match self.integrate(&alpha, k - 1) {
                            Yes(ip) => match self.fold_or_no(&ip, k) {
                                Yes((m, _)) => {
                                    if let Some(v) = m.as_num() {
                                        if v.is_integer() && !v.is_negative() {
                                            n = n.max(opt!(v.as_integer()) as i64);
                                        }
                                    } else if !not_real(&m) {
                                        return unk!();
                                    }
                                }
                                No => {}
                                Out::Unknown => return unk!(),
                            },
                            No => {}
                            Out::Unknown => return unk!(),
                        }
                    }
                    if da == db {
                        let alpha = b.lc().div(a.lc()).neg();
                        match self.is_logderiv(&alpha, k - 1) {
                            Yes(false) => {}
                            _ => return unk!(),
                        }
                    }
                    n
                }
            }
            Kind::Exp(ap) => {
                let mut n = 0.max(dc - db.max(da));
                if da == db {
                    let alpha = b.lc().div(a.lc()).neg();
                    match self.exp_logderiv_m(&alpha, ap, k - 1) {
                        Yes(Some(m)) => n = n.max(m),
                        Yes(None) => {}
                        _ => return unk!(),
                    }
                }
                n
            }
        })
    }

    /// Rothstein's SPDE: the solutions of `a·Dq + b·q = c` with `deg q ≤ n` are
    /// `q = α·h + β` for the solutions `h` of `Dh + b1·h = c1` with `deg h ≤ m`.
    #[allow(clippy::type_complexity)]
    fn spde(&self, a: Rp, b: Rp, c: Rp, n: i64, k: usize) -> Out<(Rp, Rp, i64, Rp, Rp)> {
        if exhausted() {
            return unk!();
        }
        if n < 0 {
            return if c.is_zero() { Yes((Rp::zero(), Rp::zero(), -1, Rp::zero(), Rp::zero())) } else { No };
        }
        let g = rgcd(&a, &b, lv(k));
        let (cg, r) = c.divrem(&g);
        if !r.is_zero() {
            return No;
        }
        let (a, b, c) = (a.divrem(&g).0, b.divrem(&g).0, cg);
        if a.deg() == 0 {
            let ai = a.lc().inv();
            return Yes((b.scale(&ai), c.scale(&ai), n, one_p(), Rp::zero()));
        }
        let (r, z) = opt!(diophantine(&b, &a, &c));
        let b2 = b.add(&self.dpoly(&a, k));
        let c2 = z.sub(&self.dpoly(&r, k));
        let (b1, c1, m, al, be) = tri!(self.spde(a.clone(), b2, c2, n - a.deg(), k));
        Yes((b1, c1, m, a.mul(&al), a.mul(&be).add(&r)))
    }

    /// `Dh + b·h = c` in `K[t]` with `deg h ≤ n`.
    fn poly_rde(&self, b: &Rp, c: &Rp, n: i64, k: usize) -> Out<Rp> {
        if c.is_zero() {
            return Yes(Rp::zero());
        }
        let kind = self.levs[k].kind.clone();
        if !b.is_zero() && (matches!(kind, Kind::Base) || b.deg() >= 1) {
            // no cancellation: the top coefficients follow one by one
            let (mut q, mut c, mut n) = (Rp::zero(), c.clone(), n);
            while !c.is_zero() {
                let m = c.deg() - b.deg();
                if n < 0 || m < 0 || m > n {
                    return No;
                }
                let p = monomial(c.lc().div(b.lc()), m as usize);
                q = q.add(&p);
                n = m - 1;
                let next = c.sub(&self.dpoly(&p, k)).sub(&b.mul(&p));
                if next.deg() >= c.deg() {
                    broken();
                    return unk!();
                }
                c = next;
            }
            return Yes(q);
        }
        let b0 = b.0.first().cloned().unwrap_or_else(R::zero);
        match kind {
            Kind::Base => {
                // b = 0: h = ∫ c
                if c.deg() + 1 > n {
                    return No;
                }
                Yes(Pl::new(std::iter::once(R::zero()).chain(c.0.iter().enumerate().map(|(i, ci)| ci.scale(&Num::rat(1, i as i128 + 1)))).collect()))
            }
            Kind::Exp(ap) => {
                // D(h_i t^i) = (Dh_i + i·a'·h_i)·t^i: one equation per power
                if c.deg() > n {
                    return No;
                }
                let mut h = Vec::new();
                for (i, ci) in c.0.iter().enumerate() {
                    h.push(tri!(self.rde(&b0.add(&ap.scale(&Num::int(i as i128))), ci, k - 1)));
                }
                Yes(Pl::new(h))
            }
            Kind::Log | Kind::Atan => {
                if b0.is_zero() {
                    let ip = tri!(self.prim_poly(c, k, false));
                    let h = opt!(to_poly(&ip.rat, lv(k)));
                    if h.deg() > n {
                        return No;
                    }
                    return Yes(h);
                }
                match self.is_logderiv(&b0.neg(), k - 1) {
                    Yes(false) => {}
                    _ => return unk!(),
                }
                // unique solution, from the top: Dh_i + b·h_i = c_i − (i+1)·h_{i+1}·Dt
                if c.deg() > n {
                    return No;
                }
                let dt = &self.levs[k].dt;
                let dc = c.deg() as usize;
                let mut h = vec![R::zero(); dc + 2];
                for i in (0..=dc).rev() {
                    let rhs = c.0[i].sub(&h[i + 1].mul(dt).scale(&Num::int(i as i128 + 1)));
                    h[i] = tri!(self.rde(&b0, &rhs, k - 1));
                }
                Yes(Pl::new(h))
            }
        }
    }

    /// The level-`j` part of a logarithmic derivative: `w = Σ n_i·Dv_i/v_i + rest` with
    /// integers `n_i`, normal `v_i` in the level-`j` monomial and `rest` below level `j`.
    /// `Yes(None)` when `w` has no such form (a polynomial part of positive degree, a
    /// special or multiple pole, or a residue that is not an integer).
    fn log_split(&self, w: &R, j: usize) -> Out<Option<R>> {
        let l = lv(j);
        let (wn, wd) = frac(w, l);
        if matches!(self.levs[j].kind, Kind::Exp(_)) && wd.0.first().is_some_and(|c| c.is_zero()) {
            return Yes(None);
        }
        let (q, r) = wn.divrem(&wd);
        if q.deg() >= 1 {
            return Yes(None);
        }
        let mut rest = w.clone();
        if !r.is_zero() {
            if rgcd(&wd, &dtp(&wd), l).deg() > 0 {
                return Yes(None);
            }
            let dd = self.dpoly(&wd, j);
            let res = resultant(&wd, &r.sub(&dd.scale(&R::var(ZV))));
            let zc = opt!(z_coeffs(&res));
            if zc.len() < 2 {
                return unk!();
            }
            let lc = zc.last().unwrap().clone();
            let s: Vec<R> = zc.iter().map(|c| c.div(&lc)).collect();
            if s.iter().any(|c| !self.is_const(c)) {
                return Yes(None);
            }
            let nums: Option<Vec<Num>> = s.iter().map(|c| c.as_num()).collect();
            let Some(ns) = nums else {
                // one residue that is a symbolic constant, or a coefficient that is not
                // real (integer residues give rational ones): not all integers
                return if s.len() == 2 || s.iter().any(not_real) { Yes(None) } else { unk!() };
            };
            let (_, fs) = factor_upoly(&UPoly::new(ns));
            for (f, _) in fs {
                if f.deg() != 1 {
                    return Yes(None);
                }
                let n = f.0[0].div(&f.0[1]).neg();
                if !n.is_integer() {
                    return Yes(None);
                }
                let v = rgcd(&wd, &r.sub(&dd.scale(&R::num(n.clone()))), l);
                let vr = from_poly(&v, l);
                rest = rest.sub(&self.d(&vr).div(&vr).scale(&n));
            }
        }
        if self.level(&rest).is_some_and(|i| i >= j) {
            broken();
            return unk!();
        }
        Yes(Some(rest))
    }

    /// Whether `w = Dz/z` for some `z` in the field of levels `0..=k`.
    fn is_logderiv(&self, w: &R, k: usize) -> Out<bool> {
        if exhausted() {
            return unk!();
        }
        if w.is_zero() {
            return Yes(true);
        }
        let lvl = self.level(w);
        if lvl.is_none_or(|j| j < k) {
            if k == 0 {
                return Yes(false); // a nonzero constant: z = e^(c·x)
            }
            return match &self.levs[k].kind {
                // z = t^m·z0 adds m·a'
                Kind::Exp(ap) => match self.exp_logderiv_m(w, ap, k - 1) {
                    Yes(m) => Yes(m.is_some()),
                    No => No,
                    Out::Unknown => unk!(),
                },
                _ => self.is_logderiv(w, k - 1),
            };
        }
        let Some(rest) = tri!(self.log_split(w, k)) else { return Yes(false) };
        if k == 0 {
            return Yes(rest.is_zero());
        }
        self.is_logderiv_below(&rest, k)
    }

    /// `is_logderiv` for an element below level `k`, in the field of levels `0..=k`.
    fn is_logderiv_below(&self, w: &R, k: usize) -> Out<bool> {
        match &self.levs[k].kind {
            Kind::Exp(ap) => match self.exp_logderiv_m(w, ap, k - 1) {
                Yes(m) => Yes(m.is_some()),
                No => No,
                Out::Unknown => unk!(),
            },
            _ => self.is_logderiv(w, k - 1),
        }
    }

    /// The integer `m` with `α − m·a'` a logarithmic derivative in the field of levels
    /// `0..=k`, where `a'` belongs to an exponential monomial over that field (so at most
    /// one `m` works): `Yes(Some(m))`, `Yes(None)` (there is none), or `Unknown`.
    fn exp_logderiv_m(&self, alpha: &R, ap: &R, k: usize) -> Out<Option<i64>> {
        if exhausted() {
            return unk!();
        }
        if alpha.is_zero() {
            return Yes(Some(0));
        }
        let ratio = alpha.div(ap);
        if self.is_const(&ratio) {
            // (r − m)·a' = Dz/z puts e^((r−m)·a) in the field: only r − m = 0
            // (a symbolic constant such as 1/log(3) is not an integer)
            return match ratio.as_num() {
                Some(r) if r.is_integer() => Yes(r.as_integer().map(|m| m as i64)),
                _ => Yes(None),
            };
        }
        let (la, lp) = (self.level(alpha), self.level(ap));
        let j = match (la, lp) {
            (Some(a), Some(b)) => a.max(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => return unk!(),
        };
        if j < k {
            // exponentials between j and k could add further multiples of their a'
            if self.levs[j + 1..=k].iter().any(|l| matches!(l.kind, Kind::Exp(_))) {
                return unk!();
            }
        }
        if lp.is_none_or(|b| b < j) {
            // a' lies below level j: split off α's level-j part, which m does not touch
            let Some(rest) = tri!(self.log_split(alpha, j)) else { return Yes(None) };
            if j == 0 {
                return Yes(if rest.is_zero() { Some(0) } else { opt!(self.const_multiple(&rest, ap)) });
            }
            return match &self.levs[j].kind {
                Kind::Exp(_) => match self.exp_logderiv_m(&rest, ap, j - 1) {
                    Yes(Some(m)) => Yes(Some(m)),
                    _ => unk!(),
                },
                _ => self.exp_logderiv_m(&rest, ap, j - 1),
            };
        }
        // a' has level j: a term of nonzero degree in its polynomial (Laurent) part fixes m
        let l = lv(j);
        let laurent = |r: &R| -> Option<BTreeMap<i64, R>> {
            let (n, d) = frac(r, l);
            let e = d.0.iter().take_while(|c| c.is_zero()).count();
            let dn = Pl(d.0[e..].to_vec());
            let (q, rm) = n.divrem(&d);
            let mut out = BTreeMap::new();
            for (i, c) in q.0.iter().enumerate() {
                if !c.is_zero() {
                    out.insert(i as i64, c.clone());
                }
            }
            if e > 0 && !rm.is_zero() {
                let (s, _) = diophantine(&dn, &one_p().shift(e), &rm)?;
                for (i, c) in s.0.iter().enumerate() {
                    if !c.is_zero() {
                        out.insert(i as i64 - e as i64, c.clone());
                    }
                }
            }
            Some(out)
        };
        let (pa, pp) = (opt!(laurent(alpha)), opt!(laurent(ap)));
        let ratio = match pp.iter().find(|(i, _)| **i != 0) {
            Some((deg, cp)) => pa.get(deg).cloned().unwrap_or_else(R::zero).div(cp),
            None => {
                // a' = Da has only multiple normal poles and α − m·a' only simple ones, so
                // their Hermite parts (linear in the integrand, unique) must agree
                let gp = opt!(self.hermite_part(ap, j));
                if gp.is_zero() {
                    return unk!();
                }
                opt!(self.hermite_part(alpha, j)).div(&gp)
            }
        };
        let Some(m) = ratio.as_num() else { return Yes(None) };
        if !m.is_integer() {
            return Yes(None);
        }
        let mi = opt!(m.as_integer()) as i64;
        match self.is_logderiv(&alpha.sub(&ap.scale(&m)), k) {
            Yes(true) => Yes(Some(mi)),
            Yes(false) => Yes(None),
            _ => unk!(),
        }
    }

    /// The rational part `g` of the Hermite reduction of the normal part of `r` at level
    /// `j` (zero when `r` has no normal poles).
    fn hermite_part(&self, r: &R, j: usize) -> Option<R> {
        let (n, d) = frac(r, lv(j));
        let (dn, e) = self.normal_part(&d, j);
        if dn.deg() <= 0 {
            return Some(R::zero());
        }
        let rm = n.divrem(&d).1;
        let w = if e > 0 { diophantine(&dn, &one_p().shift(e), &rm)?.1 } else { rm };
        Some(self.hermite(w, dn, j).0)
    }

    /// `m` with `w = m·a'` for constants (level 0 remainder of a logarithmic derivative):
    /// `Some(Some(m))`, `Some(None)` when there is none, `None` when this cannot tell.
    fn const_multiple(&self, w: &R, ap: &R) -> Option<Option<i64>> {
        let r = w.div(ap);
        if !self.is_const(&r) {
            return Some(None);
        }
        let r = r.as_num()?;
        Some(r.is_integer().then(|| r.as_integer().map(|m| m as i64)).flatten())
    }
}

/// `p·t^s` for a possibly negative `s` (the dropped low coefficients must be zero).
fn shift_signed(p: &Rp, s: i64) -> Rp {
    if s >= 0 {
        return p.shift(s as usize);
    }
    let s = (-s) as usize;
    if p.0.iter().take(s).any(|c| !c.is_zero()) {
        broken();
    }
    Pl::new(p.0.iter().skip(s).cloned().collect())
}

/// The coefficients of a resultant as a polynomial in `z`.
fn z_coeffs(res: &R) -> Option<Vec<R>> {
    if p_has(&res.d, ZV) {
        return None;
    }
    Some(p_coeffs(&res.n, ZV).into_iter().map(|c| R::new(c, res.d.clone())).collect())
}

/// The integer roots of `Σ c_j z^j` (candidates from a numeric specialisation, each
/// checked exactly).
fn int_roots(cs: &[R]) -> Vec<i128> {
    if cs.len() < 2 {
        return Vec::new();
    }
    let mut vars = Vec::new();
    for c in cs {
        p_vars(&c.n, &mut vars);
        p_vars(&c.d, &mut vars);
    }
    let mut out = Vec::new();
    for attempt in 0..3 {
        let val = |v: usize| sample(v as u64, 101, attempt);
        let nums: Option<Vec<Num>> = cs.iter().map(|c| c.eval(&val)).collect();
        let Some(ns) = nums else { continue };
        if ns.last().is_none_or(|n| n.is_zero()) {
            continue;
        }
        let (_, fs) = factor_upoly(&UPoly::new(ns));
        for (f, _) in fs {
            if f.deg() == 1 {
                let r = f.0[0].div(&f.0[1]).neg();
                if let Some(n) = r.is_integer().then(|| r.as_integer()).flatten() {
                    let v = cs.iter().rev().fold(R::zero(), |acc, c| acc.mul(&R::num(r.clone())).add(c));
                    if v.is_zero() && !out.contains(&n) {
                        out.push(n);
                    }
                }
            }
        }
        break;
    }
    out
}

/// A pseudo-random rational sample value for variable `v` at point `pt`.
fn sample(v: u64, pt: u64, attempt: u64) -> Num {
    let mut h = v.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ pt.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ attempt.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    let n = (h % 199) as i128 - 99;
    let d = ((h >> 16) % 23) as i128 + 2;
    Num::rat(if n == 0 { 101 } else { n }, d)
}

enum Lin {
    Inconsistent,
    Unique(Vec<Num>),
    Under,
}

/// Exact Gauss–Jordan on an overdetermined augmented system with `m` unknowns.
fn solve_overdetermined(mut rows: Vec<Vec<Num>>, m: usize) -> Lin {
    let mut r = 0;
    let mut pivots = Vec::new();
    for col in 0..m {
        let Some(p) = (r..rows.len()).find(|&i| !rows[i][col].is_zero()) else { continue };
        rows.swap(r, p);
        let pv = rows[r][col].clone();
        for v in rows[r].iter_mut() {
            *v = v.div(&pv);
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
        return Lin::Inconsistent;
    }
    if pivots.len() < m {
        return Lin::Under;
    }
    Lin::Unique((0..m).map(|i| rows[i][m].clone()).collect())
}

// ------------------------------------------------------------------ front end

/// Rewrite into exponentials, logarithms and arctangents: `b^u = e^(u·log b)`, hyperbolic
/// functions through `e^u`. `None` for algebraic or trigonometric parts.
fn prep(e: &Expr, x: &Expr) -> Option<Expr> {
    if e.free_of(x) {
        return Some(e.clone());
    }
    Some(match e.node() {
        Node::Sym(_) => e.clone(),
        Node::Add(v) => Expr::add(v.iter().map(|t| prep(t, x)).collect::<Option<_>>()?),
        Node::Mul(v) => Expr::mul(v.iter().map(|t| prep(t, x)).collect::<Option<_>>()?),
        Node::Pow(b, k) => {
            if matches!(b.node(), Node::Const(Const::E)) {
                prep(k, x)?.exp()
            } else if k.free_of(x) {
                if !k.is_integer() {
                    return None;
                }
                Expr::pow(prep(b, x)?, k.clone())
            } else {
                (prep(k, x)? * prep(b, x)?.log()).exp()
            }
        }
        Node::Fun(f @ (Func::Log | Func::Atan), u) => Expr::fun(*f, prep(u, x)?),
        Node::Fun(Func::Sinh, u) => {
            let u = prep(u, x)?;
            (u.exp() - u.neg().exp()) / Expr::int(2)
        }
        Node::Fun(Func::Cosh, u) => {
            let u = prep(u, x)?;
            (u.exp() + u.neg().exp()) / Expr::int(2)
        }
        Node::Fun(Func::Tanh, u) => {
            let w = (Expr::int(2) * prep(u, x)?).exp();
            (w.clone() - Expr::one()) / (w + Expr::one())
        }
        // trigonometric functions through e^(i·u), i = √−1 (a symbol here)
        Node::Fun(f @ (Func::Sin | Func::Cos | Func::Tan), u) => {
            let i = Expr::sym(I_NAME);
            let w = (i.clone() * prep(u, x)?).exp();
            let wi = Expr::one() / w.clone();
            match f {
                Func::Sin => (w - wi) / (Expr::int(2) * i),
                Func::Cos => (w + wi) / Expr::int(2),
                _ => (w.clone() - wi.clone()) / (i * (w + wi)),
            }
        }
        _ => return None,
    })
}

/// The name of the symbol that stands for `√−1` inside the algorithm.
const I_NAME: &str = "%risch_i";

/// The exponential, logarithm and arctangent kernels, arguments before the functions.
fn kernels(e: &Expr, x: &Expr, out: &mut Vec<Expr>) {
    if e.free_of(x) {
        return;
    }
    for a in e.args() {
        kernels(&a, x, out);
    }
    let is_kernel = match e.node() {
        Node::Pow(b, u) => matches!(b.node(), Node::Const(Const::E)) && !u.free_of(x),
        Node::Fun(Func::Log | Func::Atan, _) => true,
        _ => false,
    };
    if is_kernel && !out.contains(e) {
        out.push(e.clone());
    }
}

/// Integrate `e` with respect to `x` by the Risch algorithm.
pub fn risch(e: &Expr, x: &Expr) -> Verdict {
    WORK.with(|w| w.set(0));
    BROKEN.with(|b| b.set(false));
    let scale = TIME_SCALE.with(|t| t.get());
    let limit = MAX_TIME * scale;
    let deadline = (scale > 0).then(|| std::time::Instant::now() + limit);
    DEADLINE.with(|d| d.set(deadline));
    let outer = mpoly::deadline();
    if let Some(d) = deadline {
        mpoly::set_deadline(Some(d + limit / 4));
    }
    let v = dispatch(e, x, 0);
    mpoly::set_deadline(outer);
    DEADLINE.with(|d| d.set(None));
    v
}

/// Which square root an integrand has, with `u` linear in `x`: `√(1 − u²)` (`u = sin θ`),
/// `√(1 + u²)` (`u = (t − 1/t)/2`, `t = e^asinh u`) or `√(u² − 1)` (`u = (t + 1/t)/2`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Radical {
    Sin,
    Sinh,
    Cosh,
}

/// A change of variable after which the integrand is in the transcendental tower: `g`
/// in the new variable `var`, with `∫ f dx = ∫ g d var`. Each one here is invertible by
/// elementary (or algebraic) functions, so `∫ f` is elementary exactly when `∫ g` is, and
/// a proof carries over. The answer goes back through `back` (after a trigonometric
/// expansion when `expand`) and is checked numerically.
struct Subst {
    g: Expr,
    var: Expr,
    back: Vec<(Expr, Expr)>,
    expand: bool,
}
impl Subst {
    fn verdict(&self, f: &Expr, x: &Expr, depth: usize) -> Verdict {
        match dispatch(&self.g, &self.var, depth + 1) {
            Verdict::Found(big_g) => {
                let ex = if self.expand { crate::algebra::expand(&big_g) } else { big_g };
                let big_f = crate::algebra::subs_many(&ex, &self.back);
                let mut cands = Vec::new();
                if !self.expand {
                    // tidy: (u + root)^k·… expanded, with root² = 1 ± u², when shorter
                    let tidy = crate::algebra::expand_poly(&big_f);
                    if tidy.to_string().len() < big_f.to_string().len() {
                        cands.push(tidy);
                    }
                }
                cands.push(big_f);
                // without the 1/t = u − root rule (the last pair is t itself)
                if self.back.len() > 2 {
                    let plain = [self.back[0].clone(), self.back[self.back.len() - 1].clone()];
                    cands.push(crate::algebra::subs_many(&ex, &plain));
                }
                match cands.into_iter().find(|c| c.free_of(&self.var) && crate::check::antiderivative(f, c, x) == Some(true)) {
                    Some(c) => Verdict::Found(c),
                    None => {
                        trace("a substitution gave an answer that does not check");
                        Verdict::Unknown
                    }
                }
            }
            v => v,
        }
    }
}

/// The Risch algorithm on `e`, or on `e` after a substitution ([`Subst`]) that puts it in
/// the tower.
fn dispatch(e: &Expr, x: &Expr, depth: usize) -> Verdict {
    if prep(e, x).is_some() || depth > 2 {
        return risch_inner(e, x);
    }
    if let Some(s) = radical_subst(e, x).or_else(|| inner_subst(e, x)) {
        let v = s.verdict(e, x, depth);
        if !matches!(v, Verdict::Unknown) {
            return v;
        }
    }
    if let Some(s) = root_subst(e, x) {
        let v = s.verdict(e, x, depth);
        if !matches!(v, Verdict::Unknown) {
            return v;
        }
    }
    algebraic::algebraic(e, x, depth)
}

/// A mixed tower with one radical: `t = b^(1/n)` when the integrand has exponentials,
/// logarithms or trigonometric functions and one radical base `b` that is linear
/// fractional in `w`, `tⁿ = (α·w + β)/(γ·w + δ)`, with `w = x` or `w = e^(c·x)`.
/// Then `w` is a rational function `W(t)`, and `x = W(t)` or `x = log(W(t))/c` with
/// `e^(j·c·x) = W(t)ʲ`: the integrand becomes one in the transcendental tower over `ℚ(t)`
/// (`log(√(x + 1) + 1)`, `exp(x^(1/3))`, `√(eˣ + 1)`). The fields `ℚ(x, b^(1/n))` (and
/// with `e^(c·x)`) and `ℚ(t)` are the same, so a proof in `t` holds for `x`.
fn root_subst(f: &Expr, x: &Expr) -> Option<Subst> {
    use crate::algebra::{cancel, numden, subs};
    fn radical(e: &Expr, x: &Expr, base: &mut Option<Expr>, n: &mut i128) -> Option<()> {
        if e.free_of(x) {
            return Some(());
        }
        if let Node::Pow(b, k) = e.node() {
            if k.free_of(x) && !k.is_integer() && !matches!(b.node(), Node::Const(Const::E)) {
                let q = k.as_num().filter(|q| q.is_exact())?;
                if base.as_ref().is_some_and(|b0| b0 != b) {
                    return None;
                }
                *base = Some(b.clone());
                *n = Num::int(*n).lcm(q.denom()).as_integer()?;
                return (*n <= 12).then_some(());
            }
        }
        e.args().iter().try_for_each(|a| radical(a, x, base, n))
    }
    fn transcendental(e: &Expr) -> bool {
        matches!(e.node(), Node::Fun(..)) || matches!(e.node(), Node::Pow(b, _) if matches!(b.node(), Node::Const(Const::E))) || e.args().iter().any(transcendental)
    }
    if !transcendental(f) {
        return None;
    }
    let (mut base, mut n) = (None, 1i128);
    radical(f, x, &mut base, &mut n)?;
    let b = base?;
    fn function(e: &Expr) -> bool {
        matches!(e.node(), Node::Fun(..)) || e.args().iter().any(function)
    }
    if n < 2 || function(&b) {
        return None;
    }
    let t = Expr::sym("%risch_t");
    let tn = t.clone().powi(n);
    // the radical's powers as powers of t
    fn powers(e: &Expr, b: &Expr, t: &Expr, n: i128) -> Option<Expr> {
        if let Node::Pow(b0, k) = e.node() {
            if b0 == b && !k.is_integer() {
                let m = k.as_num()?.mul(Num::int(n)).as_integer()?;
                return Some(Expr::pow(t.clone(), Expr::int(m)));
            }
        }
        let a = e.args();
        if a.is_empty() {
            return Some(e.clone());
        }
        Some(e.with_args(a.iter().map(|y| powers(y, b, t, n)).collect::<Option<_>>()?))
    }
    // e^(j·c·x) as wʲ, with w a symbol
    fn exps(e: &Expr, x: &Expr, c: &Expr, w: &Expr) -> Expr {
        if let Node::Pow(b0, u) = e.node() {
            if matches!(b0.node(), Node::Const(Const::E)) {
                if let Some(j) = crate::algebra::cancel(&(u.clone() / (c.clone() * x.clone()))).as_num().filter(|j| j.is_integer()).and_then(|j| j.as_integer()) {
                    return Expr::pow(w.clone(), Expr::int(j));
                }
            }
        }
        let a = e.args();
        if a.is_empty() {
            return e.clone();
        }
        e.with_args(a.iter().map(|y| exps(y, x, c, w)).collect())
    }
    // w = x, or w = e^(c·x) for the first exponential in b
    fn first_exp(e: &Expr, x: &Expr) -> Option<Expr> {
        if let Node::Pow(b0, u) = e.node() {
            if matches!(b0.node(), Node::Const(Const::E)) && !u.free_of(x) {
                let c = crate::algebra::cancel(&(u.clone() / x.clone()));
                return c.free_of(x).then_some(c);
            }
        }
        e.args().iter().find_map(|a| first_exp(a, x))
    }
    let w = Expr::sym("%risch_w");
    let (c, bw) = match first_exp(&b, x) {
        Some(c) => (Some(c.clone()), exps(&b, x, &c, &w)),
        None => (None, subs(&b, x, &w)),
    };
    if !bw.free_of(x) {
        return None;
    }
    // tⁿ = (α·w + β)/(γ·w + δ)  ⇒  w = (δ·tⁿ − β)/(α − γ·tⁿ)
    let (num, den) = numden(&cancel(&bw));
    let (pn, pd) = (crate::poly::UPoly::from_expr(&crate::algebra::expand(&num), &w)?, crate::poly::UPoly::from_expr(&crate::algebra::expand(&den), &w)?);
    if pn.deg() > 1 || pd.deg() > 1 || (pn.deg() < 1 && pd.deg() < 1) {
        return None;
    }
    let co = |p: &crate::poly::UPoly, i: usize| Expr::num(p.0.get(i).cloned().unwrap_or(Num::ZERO));
    let (al, be, ga, de) = (co(&pn, 1), co(&pn, 0), co(&pd, 1), co(&pd, 0));
    if cancel(&(al.clone() * de.clone() - be.clone() * ga.clone())).is_zero() {
        return None;
    }
    let big_w = cancel(&((de * tn.clone() - be) / (al - ga * tn)));
    let g = powers(f, &b, &t, n)?;
    let (g, big_x) = match &c {
        None => (subs(&g, x, &big_w), big_w.clone()),
        Some(c) => {
            let g = subs(&exps(&g, x, c, &w), &w, &big_w);
            let lx = big_w.clone().log() / c.clone();
            (subs(&g, x, &lx), lx)
        }
    };
    if !g.free_of(x) || !g.free_of(&w) {
        return None;
    }
    let g = g * crate::calculus::diff(&big_x, &t);
    let root = Expr::pow(b.clone(), Expr::num(Num::rat(1, n)));
    trace("a radical in a mixed tower: t = b^(1/n)");
    Some(Subst { g, var: t, back: vec![(Expr::sym("%risch_t"), root)], expand: false })
}

fn has_fun(e: &Expr, fun: Func) -> bool {
    matches!(e.node(), Node::Fun(g, _) if *g == fun) || e.args().iter().any(|a| has_fun(a, fun))
}

/// [`Subst`] for `asin(u)`, `acos(u)` and powers of `√(κ·(1 − u²))`, `√(κ·(1 + u²))` or
/// `√(κ·(u² − 1))` (`κ > 0`, `u` linear in `x`; `u` read from the `asin`/`acos` argument
/// or from the quadratic under the root).
fn radical_subst(f: &Expr, x: &Expr) -> Option<Subst> {
    use crate::algebra::{cancel, subs};
    use crate::calculus::diff;
    let mut args = Vec::new();
    let mut bases = Vec::new();
    collect_arcsine(f, x, &mut args, &mut bases)?;
    let zero = Expr::zero();
    let (u, kind) = match args.first() {
        Some(u) => (u.clone(), Radical::Sin),
        None => {
            let w = bases.first()?;
            let at0 = |e: &Expr| subs(e, x, &zero).as_num();
            let d1 = diff(w, x);
            let (c0, c1, c2) = (at0(w)?, at0(&d1)?, at0(&diff(&d1, x))?.div(Num::int(2)));
            if c2.is_zero() || !cancel(&(w.clone() - Expr::num(c0.clone()) - Expr::num(c1.clone()) * x.clone() - Expr::num(c2.clone()) * x.powi(2))).is_zero() {
                return None;
            }
            // w = c2·((x + h)² − r²), h = c1/(2c2), r² = (c1² − 4·c0·c2)/(4·c2²)
            let r2 = c1.mul(&c1).sub(c0.mul(&c2).mul(Num::int(4))).div(c2.mul(&c2).mul(Num::int(4)));
            let xh = x.clone() + Expr::num(c1.div(c2.mul(Num::int(2))));
            let kind = match (c2.is_negative(), r2.is_positive(), r2.is_zero()) {
                (_, _, true) => return None,
                (true, true, _) => Radical::Sin,
                (true, false, _) => return None,
                (false, true, _) => Radical::Cosh,
                (false, false, _) => Radical::Sinh,
            };
            (xh / Expr::num(if r2.is_positive() { r2 } else { r2.neg() }).sqrt(), kind)
        }
    };
    if args.iter().any(|a| !cancel(&(a.clone() - u.clone())).is_zero()) {
        return None;
    }
    let a = diff(&u, x);
    if !a.free_of(x) || a.is_zero() {
        return None;
    }
    let b = cancel(&(u.clone() - a.clone() * x.clone()));
    if !b.free_of(x) {
        return None;
    }
    let u2 = u.powi(2);
    let under = match kind {
        Radical::Sin => Expr::one() - u2,
        Radical::Sinh => Expr::one() + u2,
        Radical::Cosh => u2 - Expr::one(),
    };
    let mut kappas = Vec::new();
    for w in &bases {
        let k = cancel(&(w.clone() / under.clone()));
        if !k.as_num().is_some_and(|k| k.is_positive() && k.is_exact()) {
            return None;
        }
        kappas.push((w.clone(), k));
    }
    let half = |e: Expr| e / Expr::int(2);
    let root = under.sqrt();
    let (var, us, rad, du, fa, back, expand) = match kind {
        Radical::Sin => {
            let th = Expr::sym("%risch_theta");
            let (st, ct) = (Expr::fun(Func::Sin, th.clone()), Expr::fun(Func::Cos, th.clone()));
            let acos = has_fun(f, Func::Acos) && !has_fun(f, Func::Asin);
            let th_back = if acos { half(Expr::pi()) - Expr::fun(Func::Acos, u.clone()) } else { Expr::fun(Func::Asin, u.clone()) };
            let back = vec![(st.clone(), u.clone()), (ct.clone(), root), (th.clone(), th_back)];
            let fa = (th.clone(), half(Expr::pi()) - th.clone());
            (th, st, ct.clone(), ct, fa, back, true)
        }
        _ => {
            // u = (t ∓ 1/t)/2, the root (t ± 1/t)/2, t = u + root
            let t = Expr::sym("%risch_t");
            let ti = Expr::one() / t.clone();
            let s = if kind == Radical::Sinh { Expr::one() } else { Expr::int(-1) };
            let us = half(t.clone() - s.clone() * ti.clone());
            let rad = half(t.clone() + s.clone() * ti.clone());
            let du = half(Expr::one() + s * ti.powi(2));
            let tb = u.clone() + root.clone();
            // 1/t = u − root: powers of t and 1/t expand to polynomials in u and the root
            let mut back = vec![(t.clone().log(), tb.clone().log())];
            for k in 1..=12 {
                back.push((t.powi(-k), (u.clone() - root.clone()).powi(k)));
            }
            back.push((t.clone(), tb));
            (t.clone(), us, rad, du, (t.clone(), t), back, false)
        }
    };
    let xs = (us - b) / a.clone();
    let m = Map { x, kappas: &kappas, rad: &rad, asin: &fa.0, acos: &fa.1, xs: &xs };
    let g = m.map(f)? * du / a;
    Some(Subst { g, var, back, expand })
}

/// The arguments of `asin`/`acos` and the bases of half-integer powers in `f` (`None`
/// for another algebraic part, or when there is nothing to substitute).
fn collect_arcsine(f: &Expr, x: &Expr, args: &mut Vec<Expr>, bases: &mut Vec<Expr>) -> Option<()> {
    fn walk(e: &Expr, x: &Expr, args: &mut Vec<Expr>, bases: &mut Vec<Expr>) -> Option<()> {
        if e.free_of(x) {
            return Some(());
        }
        match e.node() {
            Node::Fun(Func::Asin | Func::Acos, u) => {
                if !args.contains(u) {
                    args.push(u.clone());
                }
            }
            Node::Pow(b, k) if !k.is_integer() && k.free_of(x) && !matches!(b.node(), Node::Const(Const::E)) => {
                let k = k.as_num()?;
                if !k.is_exact() || k.denom() != Num::int(2) {
                    return None;
                }
                if !bases.contains(b) {
                    bases.push(b.clone());
                }
            }
            _ => {}
        }
        for a in e.args() {
            walk(&a, x, args, bases)?;
        }
        Some(())
    }
    walk(f, x, args, bases)?;
    (!args.is_empty() || !bases.is_empty()).then_some(())
}

/// The integrand of a [`radical_subst`] in the new variable.
struct Map<'a> {
    x: &'a Expr,
    kappas: &'a [(Expr, Expr)],
    /// The square root `√(1 ∓ u²)` in the new variable.
    rad: &'a Expr,
    asin: &'a Expr,
    acos: &'a Expr,
    xs: &'a Expr,
}
impl Map<'_> {
    fn map(&self, e: &Expr) -> Option<Expr> {
        if e.free_of(self.x) {
            return Some(e.clone());
        }
        if e == self.x {
            return Some(self.xs.clone());
        }
        Some(match e.node() {
            Node::Fun(Func::Asin, _) => self.asin.clone(),
            Node::Fun(Func::Acos, _) => self.acos.clone(),
            Node::Pow(b, k) if !k.is_integer() && self.kappas.iter().any(|(w, _)| w == b) => {
                // (κ·rad²)^(n/2) = κ^(n/2)·rad^n
                let kap = &self.kappas.iter().find(|(w, _)| w == b)?.1;
                let n = k.as_num()?.mul(Num::int(2)).as_integer()?;
                Expr::pow(kap.clone(), k.clone()) * self.rad.powi(n)
            }
            _ => e.with_args(e.args().iter().map(|a| self.map(a)).collect::<Option<_>>()?),
        })
    }
}

/// `v = u(x)` for an `asin`/`acos` of a rational function `u` that is not linear:
/// `∫ f dx = ∫ h(v) dv` with `h = f/u'` written in `v` alone (`asin(x^2)·x`). `x` is an
/// algebraic function of `v`, so `∫ f` is elementary exactly when `∫ h` is.
fn inner_subst(f: &Expr, x: &Expr) -> Option<Subst> {
    use crate::algebra::{cancel, subs, subs_power};
    fn rational(e: &Expr, x: &Expr) -> bool {
        e.free_of(x)
            || match e.node() {
                Node::Sym(_) => true,
                Node::Add(v) | Node::Mul(v) => v.iter().all(|t| rational(t, x)),
                Node::Pow(b, k) => k.is_integer() && rational(b, x),
                _ => false,
            }
    }
    let mut args = Vec::new();
    let mut bases = Vec::new();
    collect_arcsine(f, x, &mut args, &mut bases)?;
    let u = args.into_iter().find(|u| rational(u, x) && !crate::calculus::diff(u, x).free_of(x))?;
    let du = crate::calculus::diff(&u, x);
    let v = Expr::sym("%risch_v");
    let in_v = |h: &Expr| {
        let mut hv = subs(h, &u, &v);
        // u = x^k: every power of x that is a multiple of k
        if !hv.free_of(x) && matches!(u.node(), Node::Pow(b, _) if b == x) {
            hv = subs_power(&hv, &u, &v);
        }
        hv.free_of(x).then_some(hv)
    };
    let h = f.clone() / du.clone();
    // cancel only a small quotient (it can be slow)
    let hv = in_v(&h).or_else(|| (h.to_string().len() < 120 && !h.contains(&Expr::e())).then(|| in_v(&cancel(&h))).flatten())?;
    // a numeric check that h(u(x))·u'(x) = f
    for p in [0.31, 0.57] {
        let at = |e: &Expr| crate::check::value_at(e, x, crate::eval::Complex::real(p));
        let (l, r) = (at(&(subs(&hv, &v, &u) * du.clone()))?, at(f)?);
        if l.sub(r).abs() > 1e-9 * (1.0 + r.abs()) {
            return None;
        }
    }
    Some(Subst { g: hv, var: v, back: vec![(Expr::sym("%risch_v"), u)], expand: false })
}

fn risch_inner(e: &Expr, x: &Expr) -> Verdict {
    let Some(p) = prep(e, x) else { return Verdict::Unknown };
    let i_sym = Expr::sym(I_NAME);
    let trig = p.contains(&i_sym);
    let params = if trig { vec![i_sym] } else { Vec::new() };
    IVAR.with(|v| v.set(trig.then_some(PV)));
    CONDS.with(|c| c.borrow_mut().clear());
    let v = risch_tower(&p, x, &params);
    IVAR.with(|v| v.set(None));
    v
}

fn risch_tower(p: &Expr, x: &Expr, params: &[Expr]) -> Verdict {
    let mut ks = Vec::new();
    kernels(p, x, &mut ks);
    let mut refine: Vec<(Expr, i64)> = Vec::new();
    let mut built = None;
    for _ in 0..8 {
        match Ctx::build(x, p, &ks, &refine, params) {
            Ok(b) => {
                built = Some(b);
                break;
            }
            Err(Fail::Refine(key, den)) if den > 1 && den <= 64 => {
                refine.retain(|(k, _)| *k != key);
                refine.push((key, den));
            }
            Err(_) => {
                trace("the tower could not be built");
                return Verdict::Unknown;
            }
        }
    }
    let Some((ctx, f)) = built else { return Verdict::Unknown };
    let top = ctx.level(&f).unwrap_or(0);
    let out = ctx.integrate(&f, top);
    if BROKEN.with(|b| b.get()) || mpoly::timed_out() {
        return Verdict::Unknown;
    }
    match out {
        Yes(i) => match ctx.real_int_expr(&i) {
            Some(g) if !g.contains(&Expr::sym(I_NAME)) => {
                // with the constant c of atan(tan x) = x + c the answer must hold at c = 0
                // too: a term such as −1/c is a constant for c ≠ 0 only
                let at_zero: Vec<(Expr, Expr)> = ctx.consts.iter().map(|(c, _)| (c.clone(), Expr::zero())).collect();
                let g0 = crate::algebra::subs_many(&g, &at_zero);
                let finite = [0.31, 0.77, 1.43].iter().all(|&p| {
                    crate::check::value_at(&g0, x, crate::eval::Complex::real(p)).is_some_and(|v| v.re.is_finite() && v.im.is_finite())
                });
                if !ctx.consts.is_empty() && !finite {
                    trace("an answer that fails where the constant of an arctangent is 0");
                    return Verdict::Unknown;
                }
                Verdict::Found(crate::algebra::subs_many(&g, &ctx.consts))
            }
            _ => {
                trace("no real form for the antiderivative");
                Verdict::Unknown
            }
        },
        No if !exhausted() && ctx.consts.is_empty() => ctx.proof(),
        No if !exhausted() => ctx.proof_with_constant(&f, top),
        _ => Verdict::Unknown,
    }
}

impl Ctx {
    /// Parameter polynomials whose vanishing changes the shape of the problem: each
    /// monomial must stay transcendental (`a ≠ 0` for `e^(a·x²)`), and the polynomials in
    /// `x` of the integrand and of the arguments must keep their common roots (`a ≠ 0` for
    /// `log(x)/(x + a)`): resultants and discriminants of a coprime basis of them.
    fn generic_conditions(&self) -> Vec<P> {
        let mut out = Vec::new();
        if self.params.is_empty() {
            return out;
        }
        let gcd_all = |ps: &[P]| ps.iter().fold(P::zero(), |g, p| if g.is_zero() { p.clone() } else { mpoly::gcd(&g, p) });
        let mut xpolys: Vec<P> = Vec::new();
        for (k, lev) in self.levs.iter().enumerate().skip(1) {
            let w = match &lev.kind {
                Kind::Exp(ap) => ap.clone(),
                _ => lev.dt.clone(),
            };
            let mut cs = Vec::new();
            tower_coeffs(&w.n, XV, &mut cs);
            if let Some(iv) = ivar() {
                // e^(i·a·x): the condition is on a, the coefficient of i
                cs = cs.iter().flat_map(|c| { let (re, im) = split_i(c, iv); [re, im] }).filter(|c| !c.is_zero()).collect();
            }
            out.push(gcd_all(&cs));
            if self.level(&lev.arg).is_none_or(|j| j == 0) && k > 0 {
                xpolys.push(lev.arg.n.clone());
                xpolys.push(lev.arg.d.clone());
            }
        }
        for p in [&self.f.n, &self.f.d] {
            let mut cs = Vec::new();
            tower_coeffs(p, XV - 1, &mut cs);
            xpolys.push(gcd_all(&cs));
        }
        // a coprime basis of the x-dependent polynomials
        let mut basis: Vec<P> = Vec::new();
        for p in xpolys {
            let mut work = vec![p];
            while let Some(mut a) = work.pop() {
                if !p_has(&a, XV) {
                    continue;
                }
                let mut i = 0;
                while i < basis.len() {
                    let g = mpoly::gcd(&a, &basis[i]);
                    if p_has(&g, XV) {
                        let b = basis.remove(i);
                        if let (Some(a2), Some(b2)) = (a.div_exact(&g), b.div_exact(&g)) {
                            work.push(b2);
                            work.push(g);
                            a = a2;
                            i = 0;
                            continue;
                        }
                        basis.insert(i, b);
                    }
                    i += 1;
                }
                if p_has(&a, XV) && !basis.contains(&a) {
                    basis.push(a);
                }
            }
        }
        let xp = |p: &P| to_poly(&R::poly(p.clone()), XV);
        for (i, a) in basis.iter().enumerate() {
            let Some(pa) = xp(a) else { continue };
            out.push(pa.lc().n.clone());
            if pa.deg() > 1 {
                out.push(resultant(&pa, &dtp(&pa)).n);
            }
            for b in &basis[i + 1..] {
                if let Some(pb) = xp(b) {
                    out.push(resultant(&pa, &pb).n);
                }
            }
        }
        out.retain(|p| {
            let mut vs = Vec::new();
            p_vars(p, &mut vs);
            !vs.is_empty() && vs.iter().all(|&v| (PV..ZV).contains(&v) && Some(v) != ivar())
        });
        out
    }

    /// A proof with the constant `c` of `atan(tan x) = x + c`, which takes the values
    /// `c = 0` and nonzero multiples of `π` on different intervals: with `f = A + c·B`, `f`
    /// has no elementary integral for any `c` when `∫ A` has none and `∫ B` is elementary.
    fn proof_with_constant(&self, f: &R, top: usize) -> Verdict {
        if self.consts.len() != 1 {
            return Verdict::Unknown;
        }
        let Some(j) = self.params.iter().position(|p| *p == self.consts[0].0) else { return Verdict::Unknown };
        let v = PV + j;
        let a = subst(f, v, &R::zero());
        let b = subst(f, v, &R::one()).sub(&a);
        if subst(f, v, &R::int(2)) != a.add(&b.scale(&Num::int(2))) {
            return Verdict::Unknown;
        }
        CONDS.with(|c| c.borrow_mut().clear());
        if !matches!(self.integrate(&a, top), No) {
            return Verdict::Unknown;
        }
        let conds = CONDS.with(|c| c.borrow().clone());
        let elementary_b = matches!(self.integrate(&b, top), Yes(_));
        CONDS.with(|c| *c.borrow_mut() = conds);
        if !elementary_b || exhausted() || BROKEN.with(|b| b.get()) {
            return Verdict::Unknown;
        }
        self.proof()
    }

    /// A proof's verdict: towers of exp and log (and trigonometric functions) over `ℚ(x)`,
    /// with `π` and symbols as constants (symbols: for generic values, with the
    /// conditions it divided by).
    fn proof(&self) -> Verdict {
        // atan(u) = (1/2i)·log((1 + iu)/(1 − iu)): with e^(i·v) levels too, an arctangent
        // may depend on them (atan(tan x) = x) in a way the tower does not see
        if ivar().is_some() && self.levs.iter().any(|l| matches!(l.kind, Kind::Atan)) {
            return Verdict::Unknown;
        }
        let ok = |p: &Expr| matches!(p.node(), Node::Const(Const::Pi) | Node::Sym(_));
        if !self.params.iter().all(ok) {
            return Verdict::Unknown;
        }
        let mut conds = Vec::new();
        let mut cands = CONDS.with(|c| c.borrow().clone());
        cands.extend(self.generic_conditions());
        for c in cands {
            let mut vs = Vec::new();
            p_vars(&c, &mut vs);
            // a nonzero polynomial in π and i alone (reduced by i² = −1) is not zero
            let known = |v: usize| matches!(self.params[v - PV].node(), Node::Const(Const::Pi)) || ivar() == Some(v);
            if vs.iter().all(|&v| known(v)) {
                continue;
            }
            let e = crate::poly::factor(&self.p_expr(&c));
            for f in e.factors() {
                let f = match f.node() {
                    Node::Pow(b, k) if k.as_num().is_some_and(|n| n.is_integer() && n.is_positive()) => b.clone(),
                    _ => f,
                };
                if !f.symbols().is_empty() && f != Expr::sym(I_NAME) && !conds.contains(&f) {
                    conds.push(f);
                }
            }
        }
        // the constant of atan(tan x) = x + c takes values the proof cannot exclude
        if conds.iter().any(|c| self.consts.iter().any(|(s, _)| c.contains(s))) {
            return Verdict::Unknown;
        }
        Verdict::NonElementary(conds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::sym("x")
    }
    fn found(e: Expr) -> Expr {
        set_time_scale(0);
        match risch(&e, &x()) {
            Verdict::Found(f) => {
                assert_eq!(crate::check::antiderivative(&e, &f, &x()), Some(true), "{e}: {f}");
                f
            }
            v => panic!("{e}: {v:?}"),
        }
    }
    fn none(e: Expr) {
        set_time_scale(0);
        let v = risch(&e, &x());
        assert!(matches!(v, Verdict::NonElementary(_)), "{e}: {v:?}");
    }

    #[test]
    fn rational_functions() {
        set_time_scale(0);
        found(Expr::one() / (x().powi(2) - Expr::int(2)));
        found(x() / (x().powi(2) + Expr::one()));
        found((x().powi(3) + Expr::one()) / (x().powi(2) - Expr::one()).powi(2));
        found(Expr::one() / (x().powi(3) + x() + Expr::one()) * (Expr::int(3) * x().powi(2) + Expr::one()));
    }

    #[test]
    fn logarithms() {
        set_time_scale(0);
        let l = x().log();
        found(l.clone());
        found(l.powi(3));
        found(l.clone() / x());
        found(Expr::one() / (x() * l.clone()));
        found(l.log() / x());
        none(Expr::one() / l.clone());
        none(l.log());
        none(l / (x() + Expr::one()));
    }

    #[test]
    fn exponentials() {
        set_time_scale(0);
        let ex = x().exp();
        found(x() * ex.clone());
        found(ex.clone() / (Expr::one() + ex.clone()));
        found(ex.exp() * ex.clone());
        found((Expr::int(2) * x()).exp() * ex.clone());
        none(x().powi(2).exp());
        none(ex.clone() / x());
        none(ex.exp());
        none(ex * x().log());
    }

    #[test]
    fn mixed_towers() {
        set_time_scale(0);
        let (ex, l) = (x().exp(), x().log());
        found(ex.clone() * l.clone() + ex.clone() / x());
        found((Expr::one() - l.clone()) / l.powi(2));
        found(ex.clone() / ((Expr::int(2) * x()).exp() + Expr::int(3) * ex.clone() + Expr::int(2)));
        none(Expr::one() / (ex + x()));
        none(x().powi(2).neg().exp() * l);
    }

    fn sin(e: Expr) -> Expr {
        Expr::fun(Func::Sin, e)
    }
    fn cos(e: Expr) -> Expr {
        Expr::fun(Func::Cos, e)
    }

    #[test]
    fn trigonometric_functions() {
        set_time_scale(0);
        let (s, c, ex) = (sin(x()), cos(x()), x().exp());
        found(x() * c.clone());
        found(Expr::fun(Func::Tan, x()));
        found(Expr::one() / c.clone());
        found(ex.clone() * s.clone());
        found(x().powi(2) * ex.clone() * c.clone());
        found(s.powi(3) * c.powi(2));
        found(x() * Expr::fun(Func::Tan, x()).powi(2));
        found(cos(Expr::int(2) * x()) * s.clone());
        found(sin(x() + Expr::one()));
        found(sin(x().log()));
        found(Expr::one() / (Expr::one() + s.clone()));
        // the answer is real
        let f = found(ex.clone() * s.clone());
        assert!(!f.contains(&Expr::sym(I_NAME)) && f.to_string().contains("sin"), "{f}");
        none(s.clone() / x());
        none(sin(x().powi(2)));
        none(x().powi(2).exp() * c.clone());
        none(x().log() * c);
    }

    #[test]
    fn fractional_exponentials() {
        set_time_scale(0);
        let half = (x() / Expr::int(2)).exp();
        found(half.clone() / (Expr::one() + x().exp()));
        found(half.clone() * x() * (x() / Expr::int(3)).exp());
        none(half / x() + x().exp());
    }

    #[test]
    fn symbolic_parameters() {
        set_time_scale(0);
        let a = Expr::sym("a");
        let proof = |e: Expr| match risch(&e, &x()) {
            Verdict::NonElementary(c) => c,
            v => panic!("{e}: {v:?}"),
        };
        assert_eq!(proof((a.clone() * x().powi(2)).exp()), vec![a.clone()]);
        assert_eq!(proof((a.clone() * x()).exp() / x()), vec![a.clone()]);
        // log(x)/x is elementary: the proof needs a ≠ 0
        assert_eq!(proof(x().log() / (x() + a.clone())), vec![a.clone()]);
        assert!(matches!(risch(&(x() * (a.clone() * x()).exp()), &x()), Verdict::Found(_)));
    }

    #[test]
    fn root_sums() {
        set_time_scale(0);
        let ex = x().exp();
        let cubic = |t: Expr| t.powi(3) + t + Expr::one();
        for f in [
            Expr::one() / cubic(x()),
            x() / (x().powi(4) + x() + Expr::one()),
            ex.clone() / cubic(ex.clone()),
            Expr::one() / (x() * cubic(x().log())),
            Expr::one() / ((Expr::int(3) * x()).exp() + ex + Expr::one()),
        ] {
            let g = found(f);
            assert!(g.to_string().contains("rootsum("), "{g}");
        }
    }

    /// Round 7: complex residues outside ℚ(i) and of degree three or more with
    /// trigonometric functions, with real answers.
    #[test]
    fn trigonometric_residues() {
        set_time_scale(0);
        let real = |f: Expr| {
            let g = found(f);
            assert!(!g.contains(&Expr::sym(I_NAME)), "{g}");
            g
        };
        let two = Expr::int(2);
        real(Expr::one() / (two.clone() + cos(x())));
        real(Expr::one() / (Expr::one() + cos(x()).powi(2)));
        real(Expr::one() / (two.clone() + sin(x()) + cos(x())));
        real(cos(x()) / (two.clone() + cos(x())));
        real(Expr::one() / (two.clone() + cos(x())).powi(2));
        for f in [sin(x()) / (Expr::one() + sin(x()).powi(3)), Expr::one() / (cos(x()).powi(3) + two.clone())] {
            assert!(real(f).to_string().contains("rootsum("));
        }
    }

    /// Round 7: `asin`/`acos` of a linear argument and `√(1 − u²)` through `u = sin θ`,
    /// and proofs with arctangents.
    #[test]
    fn inverse_trigonometric_functions() {
        set_time_scale(0);
        let asin = |e: Expr| Expr::fun(Func::Asin, e);
        let atan = |e: Expr| Expr::fun(Func::Atan, e);
        let s = (Expr::one() - x().powi(2)).sqrt();
        found(asin(x()).powi(2));
        found(asin(x()) / s.clone());
        found(Expr::one() / ((x() + Expr::int(2)) * s.clone()));
        found((Expr::int(4) - x().powi(2)).sqrt());
        found(x().powi(2) * (Expr::int(3) - Expr::int(2) * x() - x().powi(2)).sqrt());
        found(asin(x()).exp());
        let g = found(Expr::fun(Func::Acos, Expr::int(2) * x() + Expr::one()));
        assert!(g.to_string().contains("acos(") && !g.to_string().contains("asin("), "{g}");
        none(asin(x()) / x());
        none(asin(x()) / (Expr::one() + x().powi(2)));
        found(atan(x()) / (Expr::one() + x().powi(2)));
        found(atan(x()).powi(2) / (Expr::one() + x().powi(2)));
        none(atan(x()) / x());
        none(atan(x()).powi(2));
        none(atan(x() + Expr::one()) / (x() + Expr::int(2)));
        none(atan(x()) * x().exp());
        none(atan(x().exp()));
    }

    /// Round 8: `√(u² ± 1)` and other quadratic radicals through `u = (t ∓ 1/t)/2`, and
    /// `asin` of a nonlinear argument through `v = u(x)`.
    #[test]
    fn quadratic_radicals() {
        set_time_scale(0);
        let sq = |e: Expr| e.sqrt();
        let x2 = x().powi(2);
        let g = found(sq(x2.clone() + Expr::one()));
        assert!(g.to_string().contains("log(x + sqrt(x^2 + 1))"), "{g}");
        found(Expr::one() / sq(x2.clone() - Expr::one()));
        found(x2.clone() / sq(x2.clone() + Expr::int(4)));
        found(sq(x2.clone() + Expr::int(2) * x() + Expr::int(5)));
        found(Expr::one() / (x() * sq(x2.clone() + Expr::one())));
        found(x().powi(3) * sq(x2.clone() + Expr::one()));
        found(Expr::one() / ((x() + Expr::one()) * sq(x2.clone() - Expr::one())));
        none(x().exp() / sq(x2.clone() + Expr::one()));
        none(x().log() / sq(x2.clone() + Expr::one()));
        let asin2 = Expr::fun(Func::Asin, x2.clone());
        found(asin2.clone() * x());
        found(asin2.clone() * x() / sq(Expr::one() - x().powi(4)));
        none(asin2 / x());
    }

    /// Round 8: `atan(tan x) = x + c` in a trigonometric tower, with proofs only when
    /// they hold for every value of `c`.
    #[test]
    fn arctangents_of_trigonometric_functions() {
        set_time_scale(0);
        let at = |e: Expr| Expr::fun(Func::Atan, Expr::fun(Func::Tan, e));
        found(at(x()));
        found(at(x()) * cos(x()));
        found(at(x()).powi(2) * cos(x()));
        none(at(x()) * cos(x()) + sin(x().powi(2)));
        // elementary for c = 0 (|x| < π/4), not for c ≠ 0: cannot tell
        assert!(matches!(risch(&(at(Expr::int(2) * x()) * sin(x()) / x()), &x()), Verdict::Unknown));
        assert!(matches!(risch(&(at(x()) * sin(x().powi(2))), &x()), Verdict::Unknown));
    }

    /// Derivatives of elementary functions are never reported as non-elementary, and each
    /// antiderivative found differentiates back (numerically).
    #[test]
    fn algebraic_functions() {
        set_time_scale(0);
        let r = |e: Expr, k: i128| Expr::pow(e, Expr::num(Num::rat(1, k)));
        let c = x().powi(3) + Expr::one();
        let y = c.sqrt();
        // no logarithmic part: the rational part from b' + G'/(2G)·b = a
        found(x().powi(2) / y.clone());
        found((Expr::int(5) * x().powi(4) + Expr::one()) / (Expr::int(2) * (x().powi(5) + x()).sqrt()) + x());
        // logarithms at places with rational coordinates (a torsion divisor)
        found(Expr::one() / (x() * y.clone()));
        found(y.clone() / x());
        found((x() + Expr::one()) / ((x() - Expr::int(2)) * y.clone()));
        found(x() / (x().powi(4) + Expr::one()).sqrt());
        // logarithms of sums in the integrand, residues in ℚ(α)
        let y5 = (x().powi(5) + Expr::int(2)).sqrt();
        found(crate::calculus::diff(&(y5 + Expr::one()).log(), &x()));
        found(crate::calculus::diff(&(x().powi(3) + (x().powi(3) - x()).sqrt()).log(), &x()));
        // radicals of linear fractional functions (genus 0)
        found(r(x(), 3) / (x() + Expr::one()));
        found(((x() + Expr::one()) / (x() - Expr::one())).sqrt());
        found(x().powi(2) / r(c.clone(), 3));
        // proofs: elliptic and hyperelliptic integrals
        none(Expr::one() / y.clone());
        none((Expr::one() - x().powi(4)).sqrt());
        none((x().powi(5) + x()).sqrt());
        none(x() / (x().powi(6) + Expr::one()).sqrt());
        none((Expr::int(3) * x().powi(2) + Expr::int(2)) / (Expr::int(2) * y.clone()));
        // a logarithm, and an elliptic integral of the first kind left over
        none(Expr::one() / ((x() - Expr::int(2)) * y.clone()));
        // a logarithm with zeros at irrational places: d/dx log((v + Y)/(v − Y))/2 written
        // as one fraction times Y (v² − Y² = x⁴ − x³ + 4x² + 3 is irreducible)
        let v = x().powi(2) + Expr::int(2);
        let g = x().powi(3) + Expr::one();
        found(y.clone() * (Expr::int(3) * x().powi(2) * v.clone() / (Expr::int(2) * g.clone()) - Expr::int(2) * x()) / (v.powi(2) - g));
        // several square roots: one component each
        let (s1, s2) = (x().sqrt(), (x() + Expr::one()).sqrt());
        found(Expr::one() / (s1.clone() + s2.clone()));
        found(crate::calculus::diff(&(s1.clone() + s2.clone()).log(), &x()));
        found(x() / ((x().powi(2) + Expr::one()).sqrt() * (x().powi(2) + Expr::int(2)).sqrt()));
        found(crate::calculus::diff(&(s1.clone() * c.sqrt() / (s2.clone() + Expr::one())), &x()));
        none(s1.clone() + Expr::one() / c.sqrt());
        none(c.sqrt() + (x().powi(3) + Expr::int(2)).sqrt());
        none(s1 * s2 * c.sqrt());
        // logarithms for cube, fourth and sixth roots (residues at x = 0)
        let q = x().powi(2) + Expr::one();
        found(Expr::one() / (x() * r(q.clone(), 3)));
        found(r(q.clone(), 3) / x());
        found(Expr::one() / (x() * r(x().powi(3) + Expr::one(), 4)));
        found(Expr::one() / (x() * r(x().powi(5) + Expr::one(), 6)));
        // a logarithm, and an integral that is not elementary left over (Chebyshev)
        none(Expr::one() / (x() * r(q.clone(), 3)) + Expr::one() / r(q.clone(), 3));
        none(r(q, 3));
        // n divides deg G: n places over infinity, with residues there too, and residues
        // of both signs (one logarithm per place)
        let c3 = x().powi(3) + Expr::one();
        found(r(c3.clone(), 3) / x());
        found(x() * r(c3.clone(), 3));
        found(x() / r(c3.clone(), 3).powi(2));
        found(x() * r(c3.clone(), 3) - Expr::int(2) * r(c3.clone(), 3) / x());
        found(x().powi(2) * r(x().powi(4) + Expr::one(), 4) + r(x().powi(4) + Expr::one(), 4) / x());
        found(x().powi(4) * r(x().powi(6) + Expr::one(), 6));
        found(Expr::one() / (x() * r(Expr::int(7) * x() + Expr::one(), 3)) - Expr::one() / ((x() - Expr::one()) * r(Expr::int(7) * x() + Expr::one(), 3)));
        none(r(c3.clone(), 3) / x() + r(c3.clone(), 3));
        none(x() * r(c3, 3).powi(2));
        // residues in a number field: ±1/√2 at x = 0, through Y = √2·Y'
        let two = Expr::int(2);
        let three = Expr::int(3);
        let sq = |e: Expr| e.sqrt();
        found(Expr::one() / (x() * sq(x().powi(3) + two.clone())));
        found(Expr::one() / (x() * r(x().powi(3) + two.clone(), 3)));
        found(Expr::one() / (x() * r(x().powi(3) - two.clone(), 3)));
        found(Expr::one() / (x() * sq(x().powi(4) + three.clone())));
        found(Expr::one() / (x() * r(x().powi(4) + three.clone(), 4)));
        // at irrational places: x³ = 2 (G = 3 there), x² = 3 (residues ±√10/40)
        found(x().powi(2) / ((x().powi(3) - two.clone()) * sq(x().powi(3) + Expr::one())));
        found(x() / ((x().powi(2) - three) * sq(x().powi(4) + Expr::one())));
        // a logarithm over ℚ(√2), and an elliptic integral left over
        none((Expr::one() / x() + Expr::one()) / sq(x().powi(3) + two.clone()));
        none((Expr::one() / x() + x()) / r(x().powi(3) + two.clone(), 3));
        // residues that span one line, but a divisor that is not torsion: its orders in
        // the reductions mod two primes differ
        none(Expr::one() / ((x().powi(2) - two.clone()) * sq(x().powi(4) + Expr::one())));
        none(Expr::one() / ((x() + Expr::one()) * sq(x().powi(3) + two)));
        none(Expr::one() / (x() * sq(x().powi(4) + x() + Expr::one())));
    }

    #[test]
    fn derivatives_of_elementary_functions() {
        set_time_scale(0);
        let (ex, l) = (x().exp(), x().log());
        let i = |k: i128| Expr::int(k);
        let fs = vec![
            ex.clone() * l.clone(),
            l.clone().log() * x(),
            (ex.clone() + Expr::one()).log(),
            ex.clone() / (x() + Expr::one()),
            (x() * l.clone()).exp(),
            ex.exp() / x(),
            l.powi(2) * ex.clone() / (Expr::one() + x().powi(2)),
            (x().powi(2) + Expr::one()).log() * (x() * ex.clone()).exp(),
            Expr::one() / (ex.clone() + x()),
            (ex.clone() + l.clone()).log(),
            x().powi(3) * (x().powi(2)).neg().exp(),
            l.clone() / (l.clone() + Expr::one()),
            (i(2) * x()).exp() * l.clone().log(),
            (x() + l.clone()).powi(-2) * ex.clone(),
            ex.clone() * x() / (ex.clone() + i(2)).powi(2),
            Expr::fun(Func::Atan, ex.clone()) * x(),
            (l.clone() * l.clone() + i(1)).log() / x(),
            (ex.clone() * l.clone() + x()).powi(3),
            x().powi(2) * (l.clone() * ex.clone()).exp(),
            (ex.clone() / x()).log() * ex.clone(),
        ];
        let mut unknown = 0;
        for big_f in fs {
            let f = crate::calculus::diff(&big_f, &x());
            match risch(&f, &x()) {
                Verdict::Found(g) => assert_eq!(crate::check::antiderivative(&f, &g, &x()), Some(true), "{f}: {g}"),
                Verdict::NonElementary(_) => panic!("{f} (from {big_f}) reported as non-elementary"),
                Verdict::Unknown => {
                    eprintln!("unknown: {f}");
                    unknown += 1;
                }
            }
        }
        assert!(unknown <= 2, "{unknown} undecided");
    }

    /// One radical of a linear fractional function of `x` or of `e^(c·x)`, together with
    /// exponentials and logarithms: `t = b^(1/n)` puts it in the tower over `ℚ(t)`.
    #[test]
    fn radical_in_mixed_tower() {
        set_time_scale(0);
        let one = Expr::one();
        let r = |e: Expr, k: i128| Expr::pow(e, Expr::num(Num::rat(1, k)));
        found(((x() + one.clone()).sqrt() + one.clone()).log());
        found(r(x(), 3).exp());
        found((x().powi(2) + one.clone()).log() / x().sqrt());
        found((x().exp() + one.clone()).sqrt());
        found(one.clone() / (one.clone() + (x().exp() - one.clone()).sqrt()));
        found(x().sqrt().exp() * (x().log() / x().sqrt() + Expr::int(2) / x()));
        // erfi, Ei and dilogarithms
        none(x().sqrt().exp() * x().log() / x().sqrt());
        none(x().sqrt() * x().exp());
        none(x().sqrt().exp() / x());
        none(x() * (x().exp() + one.clone()).sqrt());
        none((x() + one.clone()).sqrt().exp() / ((x() + one.clone()).sqrt() + one.clone()));
        // a logarithm over a curve of genus 1: ∫ f = c·θ² + Q·θ + (an integral in K)
        let y3 = (x().powi(3) + one.clone()).sqrt();
        found(Expr::int(3) * x().powi(2) * x().log() / (Expr::int(2) * y3.clone()) + y3.clone() / x());
        found(x().log() * x().powi(2) / y3.clone());
        found(x().log() * x().powi(3) / (x().powi(4) + one.clone()).sqrt());
        found(x().log() * x().powi(2) / r(x().powi(3) + one.clone(), 3));
        none(x().log() / (x() * y3.clone()));
        none(y3.clone() * x().log());
        none((x() + one.clone()).log() * x().powi(2) / y3);
    }

    /// Random elementary functions: their derivatives are never reported non-elementary.
    #[test]
    fn random_derivatives() {
        let mut seed = std::env::var("RISCH_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(12345u64);
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let trig = std::env::var("RISCH_TRIG").is_ok_and(|v| v == "1");
        let arc = std::env::var("RISCH_ARC").is_ok_and(|v| v == "1");
        let alg2 = std::env::var("RISCH_ALG").is_ok_and(|v| v == "2");
        let alg = alg2 || std::env::var("RISCH_ALG").is_ok_and(|v| v == "1");
        let mode = if trig { 1 } else if arc { 2 } else if alg { 3 } else { 0 };
        // one radical for each expression in the algebraic mode
        let radicals = || {
            let x = Expr::sym("x");
            [
                (x.powi(3) + Expr::one()).sqrt(),
                (x.powi(4) + Expr::one()).sqrt(),
                (x.powi(3) - x.clone()).sqrt(),
                (x.powi(5) + Expr::int(2)).sqrt(),
                Expr::pow(x.powi(3) + Expr::one(), Expr::num(Num::rat(1, 3))),
                Expr::pow(x.clone() + Expr::int(2), Expr::num(Num::rat(1, 3))),
                (x.powi(4) + Expr::int(3) * x.powi(2) + Expr::one()).sqrt(),
            ]
        };
        thread_local! {
            static RAD: std::cell::RefCell<Option<Expr>> = const { std::cell::RefCell::new(None) };
            // a second square root (RISCH_ALG=2)
            static RAD2: std::cell::RefCell<Option<Expr>> = const { std::cell::RefCell::new(None) };
        }
        fn gen(depth: u32, r: &mut dyn FnMut() -> u64, mode: u8) -> Expr {
            let x = Expr::sym("x");
            if mode == 3 {
                let mut y = RAD.with(|c| c.borrow().clone()).expect("a radical");
                if let Some(y2) = RAD2.with(|c| c.borrow().clone()) {
                    if r().is_multiple_of(2) {
                        y = y2;
                    }
                }
                if depth == 0 {
                    return match r() % 6 {
                        0 | 1 => x,
                        2 => Expr::int((r() % 5) as i128 + 1),
                        3 => x.clone() + Expr::int((r() % 3) as i128 + 1),
                        4 => y.clone() + Expr::int((r() % 3) as i128),
                        _ => y,
                    };
                }
                let a = gen(depth - 1, r, mode);
                return match r() % 7 {
                    0 => a * gen(depth - 1, r, mode),
                    1 => a + gen(depth - 1, r, mode),
                    2 => a / gen(depth - 1, r, mode),
                    3 | 4 => a.log(),
                    5 => a.powi(2),
                    _ => a * y,
                };
            }
            if depth == 0 {
                return match r() % 5 {
                    0 | 1 => x,
                    2 => Expr::int((r() % 5) as i128 + 1),
                    3 => x.clone() + Expr::int((r() % 3) as i128 + 1),
                    _ => x.powi(2) + Expr::one(),
                };
            }
            let a = gen(depth - 1, r, mode);
            match (r() % [7, 11, 12][mode as usize], mode) {
                (0, _) => a.exp(),
                (1, _) => a.log(),
                (2, _) => a * gen(depth - 1, r, mode),
                (3, _) => a + gen(depth - 1, r, mode),
                (4, _) => a / gen(depth - 1, r, mode),
                (5, _) => (a * Expr::int(2)).exp() + x,
                (6, _) => a.powi(2),
                (7, 1) => Expr::fun(Func::Sin, a),
                (8, 1) => Expr::fun(Func::Cos, a),
                (9, 1) => Expr::fun(Func::Tan, a) * x,
                (_, 1) => Expr::fun(Func::Atan, Expr::fun(Func::Tan, a)) * x,
                (7, _) => Expr::fun(Func::Atan, a),
                (8, _) => Expr::fun(Func::Atan, a) * x,
                (9, _) => Expr::fun(Func::Asin, x / Expr::int((r() % 3) as i128 + 2)) * a,
                (10, _) => (x.powi(2) + Expr::int([1, -1, 2][(r() % 3) as usize])).sqrt() * a,
                _ => Expr::fun(Func::Asin, x.powi(2) / Expr::int((r() % 3) as i128 + 2)) * a,
            }
        }
        let (mut found, mut unknown) = (0, 0);
        let n = std::env::var("RISCH_N").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
        for _ in 0..n {
            let depth = std::env::var("RISCH_DEPTH").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
            if mode == 3 {
                let rs = radicals();
                let k = (next() % rs.len() as u64) as usize;
                RAD.with(|c| *c.borrow_mut() = Some(rs[k].clone()));
                if alg2 {
                    let x = Expr::sym("x");
                    let sq = [x.sqrt(), (x.clone() + Expr::one()).sqrt(), (x.powi(2) + Expr::one()).sqrt(), (x.powi(3) + Expr::one()).sqrt(), (x.powi(2) + Expr::int(2)).sqrt()];
                    let i = (next() % 5) as usize;
                    let j = (i + 1 + (next() % 4) as usize) % 5;
                    RAD.with(|c| *c.borrow_mut() = Some(sq[i].clone()));
                    RAD2.with(|c| *c.borrow_mut() = Some(sq[j].clone()));
                }
            }
            let big_f = gen(depth, &mut next, mode);
            if big_f.free_of(&x()) {
                continue;
            }
            let f = crate::calculus::diff(&big_f, &x());
            if f.is_zero() {
                continue;
            }
            let t = std::time::Instant::now();
            if std::env::var("RISCH_VERBOSE").is_ok() {
                eprintln!("try: {f}");
            }
            match risch(&f, &x()) {
                Verdict::Found(g) => {
                    // a dependent logarithm (log(x²) = 2·log(x)) holds for x > 0 only, and a
                    // sample point may sit next to a pole of tan
                    if crate::check::antiderivative(&f, &g, &x()) == Some(false) {
                        let dg = crate::calculus::diff(&g, &x());
                        for p in [0.37, 1.29, 2.71] {
                            let v = crate::eval::Complex::real(p);
                            if let (Some(a), Some(b)) = (crate::check::value_at(&dg, &x(), v), crate::check::value_at(&f, &x(), v)) {
                                // near a pole (tan) the difference loses its digits
                                if b.abs() > 1e4 {
                                    continue;
                                }
                                assert!(a.sub(b).abs() <= 1e-6 * (1.0 + a.abs()), "{f}: {g} at {p}");
                            }
                        }
                    }
                    found += 1;
                }
                Verdict::NonElementary(_) => panic!("{f} (from {big_f}) reported as non-elementary"),
                Verdict::Unknown => {
                    eprintln!("unknown ({:?}): {f}", t.elapsed());
                    unknown += 1;
                }
            }
            if t.elapsed().as_millis() > 500 {
                eprintln!("slow ({:?}): {f}", t.elapsed());
            }
        }
        eprintln!("found {found}, unknown {unknown}");
    }
}
