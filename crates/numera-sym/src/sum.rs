//! Sums `Σ_{n=lo}^{hi} f(n)`: `symsum`.
//!
//! A sum with integer bounds and at most [`MAX_TERMS`] terms is added up exactly. A sum
//! with symbolic bounds or to infinity gets a closed form when its terms are of a kind
//! summed here ([`closed_form`]): polynomials times geometric terms, rational functions
//! that telescope, `p(n)·cⁿ/n!` to infinity (`e^c`) and `1/n^(2m)` to infinity (`ζ(2m)`).
//! Any other sum stays an unevaluated node
//! `symsum(f, n, lo, hi)`: a `Pfun` named `symsum`. It prints, differentiates term by term,
//! and evaluates numerically by adding terms until the tail is negligible, so a Fourier
//! series from `pdsolve` can be plotted and checked.

use crate::algebra::subs;
use crate::eval::{eval_complex, Complex};
use crate::expr::{Expr, Func, Node};
use crate::num::Num;

/// The most terms added up exactly.
pub const MAX_TERMS: i128 = 10_000;
/// The most terms of an infinite series added up in a numeric evaluation.
const MAX_NUMERIC_TERMS: i64 = 200_000;

/// `symsum(f, n, lo, hi)`: an exact sum when the bounds are integers close enough together,
/// otherwise the unevaluated sum.
pub fn symsum(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr) -> Result<Expr, String> {
    if n.as_sym().is_none() {
        return Err(format!("the summation index must be a symbol, not {n}"));
    }
    let bound = |b: &Expr| b.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer());
    if let (Some(a), Some(b)) = (bound(lo), bound(hi)) {
        if b < a {
            return Ok(Expr::zero());
        }
        if b - a < MAX_TERMS {
            return Ok(Expr::add((a..=b).map(|k| subs(f, n, &Expr::int(k))).collect()));
        }
    }
    if f.free_of(n) && is_finite_number(lo) && is_finite_number(hi) {
        return Ok(f * &(hi - lo + Expr::one()));
    }
    if let Some(c) = closed_form(f, n, lo, hi) {
        return Ok(real_form(&c, f, lo, hi));
    }
    Ok(unevaluated(f, n, lo, hi))
}

/// A closed form of a real sum written with complex numbers (powers of conjugate roots
/// of a recurrence) in real form: `(1/2 + √3·i/2)^n → cos(π·n/3) + …`. Kept as it is
/// unless the real form has no `i` left and agrees with it at the first values.
fn real_form(c: &Expr, f: &Expr, lo: &Expr, hi: &Expr) -> Expr {
    let i = Expr::i();
    if !c.contains(&i) || f.contains(&i) || lo.contains(&i) || hi.contains(&i) {
        return c.clone();
    }
    let r = crate::algebra::simplify(&crate::transform::realify(c));
    if r.contains(&i) {
        return c.clone();
    }
    let syms = hi.symbols();
    let [m] = syms.as_slice() else { return c.clone() };
    let at = |e: &Expr, v: i128| crate::eval::eval_const(&subs(e, m, &Expr::int(v))).ok();
    let agree = (0..8).all(|v| match (at(c, v), at(&r, v)) {
        (Some(a), Some(b)) => (a.re - b.re).abs() + (a.im - b.im).abs() <= 1e-9 * (1.0 + a.re.abs()),
        _ => false,
    });
    if agree {
        r
    } else {
        c.clone()
    }
}

fn is_finite_number(e: &Expr) -> bool {
    e.as_num().is_some_and(|v| v.to_f64().is_finite())
}

/// The unevaluated node.
pub fn unevaluated(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr) -> Expr {
    Expr::pfun("symsum", vec![f.clone(), n.clone(), lo.clone(), hi.clone()], vec![0; 4])
}

/// The parts `(f, n, lo, hi)` of an unevaluated sum.
pub fn parts(e: &Expr) -> Option<(&Expr, &Expr, &Expr, &Expr)> {
    match e.node() {
        Node::Pfun(name, a, k) if &**name == "symsum" && a.len() == 4 && k.iter().all(|&o| o == 0) => Some((&a[0], &a[1], &a[2], &a[3])),
        _ => None,
    }
}

/// Whether `name` with these derivative orders is a sum node.
pub fn is_symsum(name: &str, args: &[Expr], orders: &[u32]) -> bool {
    name == "symsum" && args.len() == 4 && orders.iter().all(|&o| o == 0)
}

/// The numeric value of a sum node: terms in order until the last 50 are all below 1e-17
/// of the running total (or the total is 0 and they are exactly 0), at most
/// [`MAX_NUMERIC_TERMS`] terms, then a power-law tail of one sign is added in closed form;
/// a tail whose terms change sign is accepted when they are below 1e-10 of the total. Any
/// other series that converges slower than that is reported.
pub fn eval_sum(args: &[Expr], env: &dyn Fn(&str) -> Option<Complex>) -> Result<Complex, String> {
    let (f, n) = (&args[0], args[1].as_sym().ok_or("symsum index")?.to_string());
    let lo = eval_complex(&args[2], env)?;
    let hi = eval_complex(&args[3], env)?;
    if lo.im != 0.0 || hi.im != 0.0 || !lo.re.is_finite() || lo.re.fract() != 0.0 || hi.re.is_nan() {
        return Err("symsum with bounds that are not integers".into());
    }
    let a = lo.re as i64;
    let b = if hi.re.is_infinite() { if hi.re > 0.0 { i64::MAX } else { a - 1 } } else { hi.re.floor() as i64 };
    let mut acc = Complex::ZERO;
    let mut small = 0;
    let mut k = a;
    while k <= b {
        let kv = Complex::real(k as f64);
        let env2 = |s: &str| if s == n { Some(kv) } else { env(s) };
        let t = eval_complex(f, &env2)?;
        acc = acc.add(t);
        if b == i64::MAX {
            let size = t.re.hypot(t.im);
            let total = acc.re.hypot(acc.im);
            if size <= 1e-17 * total || size == 0.0 {
                small += 1;
                if small >= 50 {
                    break;
                }
            } else {
                small = 0;
            }
            if k - a >= MAX_NUMERIC_TERMS {
                if size > 1e-15 * total.max(1e-300) {
                    // a tail C·k^(−p) of one sign: add it by Euler–Maclaurin, ∫ − f(N)/2
                    let at = |j: i64| {
                        let jv = Complex::real(j as f64);
                        eval_complex(f, &|s: &str| if s == n { Some(jv) } else { env(s) })
                    };
                    let (kh, th, tp) = (a + (k - a) / 2, at(a + (k - a) / 2)?, at(k - 1)?);
                    let real = t.im == 0.0 && th.im == 0.0 && tp.im == 0.0;
                    let one_sign = t.re * th.re > 0.0 && t.re * tp.re > 0.0 && th.re.abs() > tp.re.abs() && tp.re.abs() > t.re.abs();
                    let p = (th.re / t.re).ln() / (k as f64 / kh as f64).ln();
                    if real && one_sign && p > 1.05 {
                        acc = acc.add(Complex::real(t.re * (k as f64 / (p - 1.0) - 0.5)));
                    } else if size > 1e-10 * total.max(1e-300) {
                        // terms that change sign leave a tail about the size of the last ones
                        return Err("an infinite series that converges too slowly to add up numerically".into());
                    }
                }
                break;
            }
        }
        k += 1;
    }
    Ok(acc)
}

/// `rootsum(p, z, g)`: the sum of `g` over the roots `z` of the polynomial `p(z)` (each as
/// often as its multiplicity), which `int` uses for logarithmic parts whose residues are
/// the roots of an irreducible polynomial of degree three or more (Rothstein–Trager). A
/// `Pfun` named `rootsum`: it prints, differentiates under the sum, and evaluates
/// numerically from the roots of `p`.
pub fn rootsum(p: &Expr, z: &Expr, g: &Expr) -> Expr {
    Expr::pfun("rootsum", vec![p.clone(), z.clone(), g.clone()], vec![0; 3])
}

/// Whether `name` with these derivative orders is a root-sum node.
pub fn is_rootsum(name: &str, args: &[Expr], orders: &[u32]) -> bool {
    name == "rootsum" && args.len() == 3 && orders.iter().all(|&o| o == 0)
}

/// The numeric value of a root sum.
pub fn eval_rootsum(args: &[Expr], env: &dyn Fn(&str) -> Option<Complex>) -> Result<Complex, String> {
    let z = args[1].as_sym().ok_or("rootsum variable")?.to_string();
    let cs = crate::algebra::coeffs(&args[0], &args[1]).ok_or("rootsum of a non-polynomial")?;
    let mut nums = Vec::new();
    for c in &cs {
        let v = eval_complex(c, env)?;
        if v.im.abs() > 1e-14 * (1.0 + v.re.abs()) {
            return Err("rootsum with a complex polynomial".into());
        }
        nums.push(crate::num::Num::from_f64(v.re));
    }
    let mut acc = Complex::ZERO;
    for r in crate::poly::UPoly::new(nums).roots() {
        acc = acc.add(eval_complex(&args[2], &|s: &str| if s == z { Some(r) } else { env(s) })?);
    }
    Ok(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_and_infinite() {
        let n = Expr::sym("n");
        let s = symsum(&n.powi(2), &n, &Expr::int(1), &Expr::int(10)).unwrap();
        assert_eq!(s.to_string(), "385");
        let inf = Expr::float(f64::INFINITY);
        // ζ(3) has no closed form here: the sum stays, and adds up numerically
        let s = symsum(&(Expr::one() / n.powi(3)), &n, &Expr::int(1), &inf).unwrap();
        assert!(s.to_string().starts_with("symsum("));
        let v = crate::eval::eval_const(&s).unwrap().re;
        assert!((v - 1.202_056_903_159_594_3).abs() < 1e-9, "{v}");
        let x = Expr::sym("x");
        let d = crate::calculus::diff(&unevaluated(&(&x * &n), &n, &Expr::int(1), &inf), &x);
        assert_eq!(d.to_string(), "symsum(n, n, 1, Inf)");
    }
}

// ------------------------------------------------------------------ closed forms

/// A closed form of `Σ_{n=lo}^{hi} f(n)`, checked numerically against the sum at sample
/// values of the bounds and the other symbols, or `None`.
pub fn closed_form(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr) -> Option<Expr> {
    let inf = hi.as_num().is_some_and(|v| v.to_f64() == f64::INFINITY);
    if !lo.free_of(n) || !hi.free_of(n) || lo.as_num().is_some_and(|v| !v.to_f64().is_finite()) {
        return None;
    }
    let g = rational_sum(f, n, lo, hi, inf).or_else(|| {
        let ex = crate::algebra::expand(f);
        let parts: Option<Vec<Expr>> = ex.terms().iter().map(|t| term_sum(t, n, lo, hi, inf)).collect();
        parts.map(Expr::add)
    })
    .or_else(|| if inf { None } else { gosper_sum(f, n, lo, hi) })
    .or_else(|| if inf { None } else { zeilberger_sum(f, n, lo, hi) });
    let Some(g) = g else { return if inf { gosper_inf(f, n, lo) } else { None } };
    // the shorter of the two forms
    let simple = crate::algebra::simplify(&g);
    let g = if simple.to_string().len() <= g.to_string().len() { simple } else { g };
    let g = if has_factorial(&g) { binomials(&tidy_factorials(&g)) } else { g };
    if !checks(f, n, lo, hi, &g) {
        return if inf { gosper_inf(f, n, lo) } else { None };
    }
    if inf { Some(g) } else { small_cases(f, n, lo, hi, &g) }
}

/// The closed form `g` at the first whole values of the symbol in the upper bound, where
/// answers from recurrences can be wrong (`Σ (−1)^k·nchoosek(n, k)` is 0 except at
/// `n = 0`). Each wrong value is mended with a `kroneckerDelta` term. None when `g` is
/// also wrong further on, or when a value cannot be found.
fn small_cases(f: &Expr, k: &Expr, lo: &Expr, hi: &Expr, g: &Expr) -> Option<Expr> {
    const POINTS: i128 = 6;
    const MENDED: i128 = 4;
    let syms = hi.symbols();
    let ([m], Some(l)) = (syms.as_slice(), lo.as_num().filter(|v| v.is_integer())) else { return Some(g.clone()) };
    let at = |e: &Expr, v: i128| crate::algebra::simplify(&crate::algebra::subs(e, m, &Expr::int(v)));
    let whole = |e: &Expr| e.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer());
    // the upper bound a·m + b with a whole a > 0
    let (Some(b), Some(h1)) = (whole(&at(hi, 0)), whole(&at(hi, 1))) else { return Some(g.clone()) };
    let a = h1 - b;
    let linear = crate::algebra::simplify(&(hi.clone() - Expr::int(a) * m.clone() - Expr::int(b))).is_zero();
    if a <= 0 || !linear {
        return Some(g.clone());
    }
    // the first m ≥ 0 with an upper bound of lo − 1 or more (the empty sum is 0)
    let l = l.as_integer()? - 1;
    let start = (l - b).max(0).div_euclid(a) + i128::from((l - b).max(0).rem_euclid(a) != 0);
    // nchoosek(n, n) and the like, when the tidier form still checks
    let tidy = crate::algebra::simplify(&boundary_tidy(g, m));
    let mut out = if tidy.to_string().len() < g.to_string().len() && checks(f, k, lo, hi, &tidy) { tidy } else { g.clone() };
    let g = out.clone();
    for j in 0..POINTS {
        let v = start + j;
        let (top, gv) = (at(hi, v), crate::algebra::simplify(&numeric_factorials(&at(&g, v))));
        if checks(&at(f, v), k, lo, &top, &gv) {
            continue;
        }
        if j >= MENDED {
            return None;
        }
        let exact = value_at(f, k, lo, hi, m, v)?;
        let d = crate::algebra::simplify(&(exact - gv));
        if !is_finite_everywhere(&d) {
            return None;
        }
        out = out + d * Expr::fun(Func::KroneckerDelta, m.clone() - Expr::int(v));
    }
    Some(out)
}

/// Whether `e` evaluates to a finite number at sample values of its symbols.
fn is_finite_everywhere(e: &Expr) -> bool {
    let syms: Vec<String> = e.symbols().iter().filter_map(|s| s.as_sym().map(str::to_string)).collect();
    (0..3).all(|t| {
        let env = |s: &str| syms.iter().position(|b| b == s).map(|i| Complex::real(0.37 + 0.11 * (i + t) as f64));
        eval_complex(e, &env).is_ok_and(|z| z.re.is_finite() && z.im.is_finite())
    })
}

/// The value at sample points: the symbols of the bounds at small integers, the others at
/// fixed reals, against the sum added up numerically.
fn checks(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr, g: &Expr) -> bool {
    let name = n.as_sym().unwrap_or_default().to_string();
    let mut bound_syms: Vec<String> = Vec::new();
    for e in [lo, hi] {
        for s in e.symbols() {
            if let Some(v) = s.as_sym() {
                if !bound_syms.iter().any(|b| b == v) {
                    bound_syms.push(v.to_string());
                }
            }
        }
    }
    let mut others: Vec<String> = Vec::new();
    for s in f.symbols() {
        if let Some(v) = s.as_sym() {
            if v != name && !bound_syms.iter().any(|b| b == v) && !others.iter().any(|b| b == v) {
                others.push(v.to_string());
            }
        }
    }
    let args = [f.clone(), n.clone(), lo.clone(), hi.clone()];
    // whole numbers for the other symbols when they may sit inside factorials
    let whole = has_factorial(f) || has_factorial(g);
    for trial in 0..3 {
        let env = |s: &str| -> Option<Complex> {
            if let Some(i) = bound_syms.iter().position(|b| b == s) {
                return Some(Complex::real((4 + 3 * trial + i) as f64));
            }
            others.iter().position(|b| b == s).map(|i| {
                if whole {
                    Complex::real((3 + 2 * i + trial) as f64)
                } else {
                    Complex::real(0.37 + 0.11 * (i + trial) as f64)
                }
            })
        };
        let (Ok(a), Ok(b)) = (eval_complex(g, &env), eval_sum(&args, &env)) else { return false };
        let size = 1.0 + b.re.hypot(b.im);
        let diff = a.sub(b).re.hypot(a.sub(b).im);
        if diff.is_nan() || diff > 1e-9 * size {
            return false;
        }
    }
    true
}

/// `Σ_{n=lo}^{hi} f = z(hi + 1) − z(lo)` with Gosper's `z` ([`crate::risch::gosper`]).
fn gosper_sum(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr) -> Option<Expr> {
    let g = crate::risch::gosper(f, n)?;
    let at = |v: Expr| tidy_factorials(&numeric_factorials(&crate::algebra::subs(&g.z, n, &v)));
    Some(at(hi.clone() + Expr::one()) - at(lo.clone()))
}

/// `Σ_{n=lo}^{∞} f = −z(lo)` when Gosper's `z` tends to 0 (from the ratio of the terms).
/// The finite identity is checked at sample upper bounds, since terms such as
/// `nchoosek(2n, n)/4ⁿ` cannot be added up numerically far enough.
fn gosper_inf(f: &Expr, n: &Expr, lo: &Expr) -> Option<Expr> {
    let g = crate::risch::gosper(f, n)?;
    if !g.vanishes {
        return None;
    }
    let at = |v: Expr| tidy_factorials(&numeric_factorials(&crate::algebra::subs(&g.z, n, &v)));
    let top = Expr::sym("symsum_upper_bound_");
    let finite = at(top.clone() + Expr::one()) - at(lo.clone());
    checks(f, n, lo, &top, &finite).then(|| crate::algebra::simplify(&at(lo.clone()).neg()))
}

/// A definite sum `S(m) = Σ_{k=lo}^{m+c} F(m, k)` by Zeilberger. First order 1 with
/// natural boundaries: `S(m + 1) = ρ(m)·S(m)`, so `S(m) = S(m₀)·Π_{i=m₀}^{m−1} ρ(i)`.
/// Otherwise [`recurrence_sum`] with recurrences of order 1 to 3.
fn zeilberger_sum(f: &Expr, k: &Expr, lo: &Expr, hi: &Expr) -> Option<Expr> {
    lo.as_num().filter(|v| v.is_integer())?;
    let syms = hi.symbols();
    let [m] = syms.as_slice() else { return None };
    let c = crate::algebra::simplify(&(hi.clone() - m.clone())).as_num().filter(|v| v.is_integer())?.as_integer()?;
    let order1 = || -> Option<Expr> {
        let rec = crate::risch::zeilberger(f, m, k, 1)?;
        if rec.coeffs[0].is_zero() {
            return None;
        }
        let rho = crate::algebra::cancel(&(rec.coeffs[0].clone() / rec.coeffs[1].clone()).neg());
        let (prod, m0) = crate::risch::hyper_product(&rho, m, 0)?;
        let s0 = value_at(f, k, lo, hi, m, m0)?;
        let g = binomials(&tidy_factorials(&numeric_factorials(&(crate::algebra::simplify(&s0) * prod))));
        checks(f, k, lo, hi, &g).then_some(g)
    };
    order1().or_else(|| (1..=3).find_map(|order| recurrence_sum(f, k, lo, hi, m, c, order)))
}

/// Whether `e` is rational in `m`.
fn is_rational_in(e: &Expr, m: &Expr) -> bool {
    e.free_of(m)
        || match e.node() {
            Node::Sym(_) => true,
            Node::Add(v) | Node::Mul(v) => v.iter().all(|t| is_rational_in(t, m)),
            Node::Pow(b, p) => p.is_integer() && is_rational_in(b, m),
            _ => false,
        }
}

/// Binomials at the boundary of a definite sum, for `m ≥ 0`: `nchoosek(a, a − j)` and
/// `nchoosek(a, j)` for a whole `0 ≤ j ≤ 4` as polynomials; `nchoosek(a, b)` as 0 when
/// `b − a` or `−b` is `α·m + j` (whole `α ≥ 0`, `j > 0`), or `a` is a whole `c < b − m`.
fn boundary_tidy(e: &Expr, m: &Expr) -> Expr {
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    let e = e.with_args(a.iter().map(|x| boundary_tidy(x, m)).collect());
    let Node::Pfun(f, a, _) = e.node() else { return e };
    if &**f != "nchoosek" || a.len() != 2 {
        return e;
    }
    let whole = |x: &Expr| x.as_num().filter(|v| v.is_integer()).and_then(|v| v.as_integer());
    let poly = |top: &Expr, j: i128| -> Expr {
        let mut p = Expr::one();
        for i in 0..j {
            p = p * (top.clone() - Expr::int(i)) / Expr::int(i + 1);
        }
        crate::algebra::expand(&p)
    };
    // zero when `b − a` or `−b` is `α·m + j` with whole `α ≥ 0`, `j > 0`
    let positive = |d: &Expr| {
        crate::poly::UPoly::from_expr(&crate::algebra::expand(d), m).is_some_and(|p| {
            p.deg() <= 1
                && p.0.iter().all(|c| c.is_integer())
                && p.0.first().is_some_and(|c| c.is_positive())
                && p.0.get(1).is_none_or(|c| !c.is_negative())
        })
    };
    if positive(&(a[1].clone() - a[0].clone())) || positive(&a[1].neg()) {
        return Expr::zero();
    }
    let d = whole(&crate::algebra::simplify(&(a[1].clone() - a[0].clone())));
    match d {
        Some(d) if d > 0 => return Expr::zero(),
        Some(d) if -d <= 4 => return poly(&a[0], -d),
        _ => {}
    }
    if let Some(j) = whole(&a[1]).filter(|j| (0..=4).contains(j)) {
        return poly(&a[0], j);
    }
    // nchoosek(c, m + j) for a whole c ≥ 0 is 0 from m = c − j + 1 on: also when that is
    // a few values in, which `small_cases` then mends (nchoosek(1, m + 1) at m = 0)
    if let (Some(c), Some(j)) = (whole(&a[0]), whole(&crate::algebra::simplify(&(a[1].clone() - m.clone())))) {
        if c >= 0 && j > c - 3 {
            return Expr::zero();
        }
    }
    e
}

/// Hypergeometric terms in `m` in one shape, so that like terms meet: binomials as
/// factorials, `factorial(u + j)` as `factorial(u)·(u + 1)···(u + j)`, and `c^(u + j)` as
/// `c^j·c^u`.
fn canonical_terms(e: &Expr, m: &Expr) -> Expr {
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    let e = e.with_args(a.iter().map(|x| canonical_terms(x, m)).collect());
    let fact = |x: Expr| Expr::pfun("factorial", vec![crate::algebra::simplify(&x)], vec![0]);
    match e.node() {
        Node::Pfun(f, a, _) if &**f == "nchoosek" && a.len() == 2 && !e.free_of(m) => {
            let (top, bot) = (a[0].clone(), a[1].clone());
            canonical_terms(&(fact(top.clone()) / (fact(bot.clone()) * fact(top - bot))), m)
        }
        Node::Pfun(f, a, _) if &**f == "factorial" && a.len() == 1 && !e.free_of(m) => {
            let (u, j) = offset(&a[0]);
            if j == 0 || j.abs() > 12 || u.free_of(m) {
                return e;
            }
            let between = |lo: i128, hi: i128| Expr::mul((lo + 1..=hi).map(|l| u.clone() + Expr::int(l)).collect());
            if j > 0 { fact(u.clone()) * between(0, j) } else { fact(u.clone()) / between(j, 0) }
        }
        Node::Pow(b, p) if b.free_of(m) && !p.free_of(m) => {
            let (u, j) = offset(p);
            if j == 0 { e.clone() } else { Expr::pow(b.clone(), Expr::int(j)) * Expr::pow(b.clone(), u) }
        }
        _ => e,
    }
}

/// `S(m)` at a whole `m`, added up.
fn value_at(f: &Expr, k: &Expr, lo: &Expr, hi: &Expr, m: &Expr, at: i128) -> Option<Expr> {
    let sub = |e: &Expr| crate::algebra::subs(e, m, &Expr::int(at));
    let top = crate::algebra::simplify(&sub(hi));
    if top.as_num().is_some_and(|t| lo.as_num().is_some_and(|l| t.to_f64() < l.to_f64())) {
        return Some(Expr::zero());
    }
    let s = numeric_factorials(&symsum(&sub(f), k, lo, &top).ok()?);
    if parts(&s).is_some() || s.to_string().contains("symsum") {
        return None;
    }
    Some(crate::algebra::cancel(&tidy_factorials(&s)))
}

/// `S(m)` from Zeilberger's recurrence of order `order`,
/// `Σⱼ λⱼ·S(m + j) = G(m, m + c + 1) − G(m, lo) + Σⱼ λⱼ·Σ_{i=1}^{j} F(m + j, m + c + i)`.
/// Each hypergeometric term `t` (ratio `q`) on the right is removed by the operator
/// `E − q`; the homogeneous recurrence then goes to Hyper ([`crate::risch::hyper`]), and
/// `S` is fitted as a combination of its solutions from the first values, then checked
/// at three more. If `S` is no such combination, there is no answer.
fn recurrence_sum(f: &Expr, k: &Expr, lo: &Expr, hi: &Expr, m: &Expr, c: i128, order: usize) -> Option<Expr> {
    let rec = crate::risch::zeilberger(f, m, k, order)?;
    let tidy = |e: &Expr| tidy_factorials(&numeric_factorials(&crate::algebra::simplify(e)));
    let mj = |j: i128| m.clone() + Expr::int(j);
    let top = |j: i128| mj(c + j);
    // Σⱼ λⱼ·F(m + j, kk)
    let step = |kk: &Expr| -> Expr {
        Expr::add(rec.coeffs.iter().enumerate().map(|(j, l)| l.clone() * crate::algebra::subs(&crate::algebra::subs(f, m, &mj(j as i128)), k, kk)).collect())
    };
    // G(m, kk), moved by `dir` (with G(k + 1) = G(k) + step(k)) off a pole of its factor
    let g_at = |kk: Expr, dir: i128| -> Option<Expr> {
        let mut extra = Expr::zero();
        let mut at = kk;
        for _ in 0..6 {
            if !crate::algebra::cancel(&crate::algebra::subs(&rec.den, k, &at)).is_zero() {
                let g = crate::algebra::subs(&(rec.num.clone() / rec.den.clone() * f.clone()), k, &at);
                return Some(g + extra);
            }
            let next = crate::algebra::simplify(&(at.clone() + Expr::int(dir)));
            // up: G(at) = G(at − 1) + step(at − 1); down: G(at) = G(at + 1) − step(at)
            extra = if dir < 0 { extra + step(&next) } else { extra - step(&at) };
            at = next;
        }
        None
    };
    let mut rhs = g_at(top(1), -1)? - g_at(lo.clone(), 1)?;
    for (j, l) in rec.coeffs.iter().enumerate().skip(1) {
        let fj = crate::algebra::subs(f, m, &mj(j as i128));
        for i in 1..=j as i128 {
            let kk = crate::algebra::simplify(&top(i));
            rhs = rhs + l.clone() * crate::algebra::subs(&fj, k, &kk);
        }
    }
    let rhs = canonical_terms(&boundary_tidy(&numeric_factorials(&rhs), m), m);
    // a rational right side (the common case: the binomials at the boundary are
    // polynomials) is one piece; cancel it rather than expand it
    let rhs = if is_rational_in(&rhs, m) { crate::algebra::cancel(&rhs) } else { crate::algebra::expand(&boundary_tidy(&tidy(&rhs), m)) };
    if rhs.to_string().len() > 4000 {
        return None;
    }
    // the hypergeometric pieces of the right side, merged when their quotient is rational
    let mut pieces: Vec<(Expr, Expr)> = Vec::new();
    let terms = if is_rational_in(&rhs, m) { vec![rhs.clone()] } else { rhs.terms() };
    for t in terms {
        let t = boundary_tidy(&tidy(&t), m);
        if t.is_zero() {
            continue;
        }
        let same = |t2: &Expr| is_rational_in(&crate::algebra::cancel(&crate::algebra::simplify(&tidy_factorials(&(t.clone() / t2.clone())))), m);
        match pieces.iter_mut().find(|(t2, _)| same(t2)) {
            Some(p) => p.0 = p.0.clone() + t,
            None => pieces.push((t, Expr::zero())),
        }
    }
    pieces.retain(|(t, _)| !crate::algebra::cancel(t).is_zero());
    for p in pieces.iter_mut() {
        // the piece is t₀·r with t₀ its first term and r rational
        let t0 = p.0.terms().into_iter().next()?;
        let r = crate::algebra::cancel(&crate::algebra::simplify(&tidy_factorials(&(p.0.clone() / t0.clone()))));
        let up_r = crate::algebra::subs(&r, m, &mj(1));
        p.1 = crate::algebra::cancel(&(crate::risch::term_ratio(&t0, m)? * up_r / r));
    }
    let mut merged: Vec<(Expr, Expr)> = Vec::new();
    for (t, q) in pieces {
        match merged.iter_mut().find(|(_, q2)| crate::algebra::cancel(&(q2.clone() - q.clone())).is_zero()) {
            Some(p) => p.0 = p.0.clone() + t,
            None => merged.push((t, q)),
        }
    }
    let mut pieces = merged;
    if pieces.len() > 3 {
        return None;
    }
    let mut coeffs = rec.coeffs.clone();
    while let Some((_, q)) = pieces.pop() {
        let up = |e: &Expr| crate::algebra::subs(e, m, &mj(1));
        let n = coeffs.len();
        coeffs = (0..=n)
            .map(|j| {
                let a = if j >= 1 { up(&coeffs[j - 1]) } else { Expr::zero() };
                let b = if j < n { q.clone() * coeffs[j].clone() } else { Expr::zero() };
                crate::algebra::cancel(&(a - b))
            })
            .collect();
        for (t, q2) in pieces.iter_mut() {
            let d = crate::algebra::cancel(&(q2.clone() - q.clone()));
            *t = t.clone() * d.clone();
            *q2 = crate::algebra::cancel(&(q2.clone() * up(&d) / d));
        }
    }
    let sols = crate::risch::hyper(&coeffs, m);
    if sols.is_empty() || sols.len() > 6 {
        return None;
    }
    let start = (lo.as_num()?.as_integer()? - c).max(0);
    let mut terms = Vec::new();
    let mut m0 = start;
    for (ratio, cpoly) in &sols {
        let (p, n0) = crate::risch::hyper_product(ratio, m, start)?;
        m0 = m0.max(n0);
        terms.push(cpoly.clone() * p);
    }
    let s = terms.len();
    let at = |e: &Expr, v: i128| crate::algebra::cancel(&tidy(&crate::algebra::subs(e, m, &Expr::int(v))));
    // fitted from m0, or from one or two later values when the first ones are exceptions
    // (Σ nchoosek(2n, 2k) = 4ⁿ/2 only from n = 1), which `small_cases` then mends
    let values: Vec<Expr> = (0..s as i128 + 5).map(|i| value_at(f, k, lo, hi, m, m0 + i)).collect::<Option<_>>()?;
    (0..3).find_map(|shift| {
        let mut rows: Vec<Vec<Expr>> =
            (shift..shift + s).map(|i| terms.iter().map(|t| at(t, m0 + i as i128)).chain([values[i].clone()]).collect()).collect();
        let cs = crate::matrix::gauss_jordan(&mut rows, s).ok()?;
        let g = Expr::add(cs.iter().zip(&terms).map(|(c, t)| binomials(&tidy(&(crate::algebra::cancel(c) * t.clone())))).collect());
        for (i, value) in values.iter().enumerate().skip(shift + s).take(3) {
            if !crate::algebra::cancel(&(at(&g, m0 + i as i128) - value.clone())).is_zero() {
                return None;
            }
        }
        checks(f, k, lo, hi, &g).then_some(g)
    })
}

/// In each product, `factorial(a)/(factorial(b)·factorial(a − b))` as `nchoosek(a, b)`.
fn binomials(e: &Expr) -> Expr {
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    let e = e.with_args(a.iter().map(binomials).collect());
    let Node::Mul(v) = e.node() else { return e };
    // (argument, power) of each factorial factor
    let fact = |t: &Expr| -> Option<(Expr, i128)> {
        let (b, p) = match t.node() {
            Node::Pow(b, p) => (b.clone(), p.as_num()?.as_integer()?),
            _ => (t.clone(), 1),
        };
        match b.node() {
            Node::Pfun(f, a, _) if &**f == "factorial" && a.len() == 1 => Some((a[0].clone(), p)),
            _ => None,
        }
    };
    let mut fs: Vec<(Expr, i128)> = Vec::new();
    let mut rest = Vec::new();
    for t in v {
        match fact(t) {
            Some(f) => fs.push(f),
            None => rest.push(t.clone()),
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        'outer: for i in 0..fs.len() {
            if fs[i].1 < 1 {
                continue;
            }
            for j in 0..fs.len() {
                if fs[j].1 > -1 || j == i {
                    continue;
                }
                let other = crate::algebra::simplify(&(fs[i].0.clone() - fs[j].0.clone()));
                let Some(l) = fs.iter().position(|f| f.1 <= -1 && f.0 == other && (f.0 != fs[j].0 || f.1 <= -2)) else { continue };
                rest.push(Expr::pfun("nchoosek", vec![fs[i].0.clone(), fs[j].0.clone()], vec![0, 0]));
                fs[i].1 -= 1;
                fs[j].1 += 1;
                fs[l].1 += 1;
                changed = true;
                break 'outer;
            }
        }
    }
    for (a, p) in fs {
        if p != 0 {
            rest.push(Expr::pow(Expr::pfun("factorial", vec![a], vec![0]), Expr::int(p)));
        }
    }
    Expr::mul(rest)
}

/// `u + j` as `(u, j)` for an integer `j`.
fn offset(e: &Expr) -> (Expr, i128) {
    if let Node::Add(v) = e.node() {
        if let Some(j) = v.iter().find_map(|t| t.as_num().and_then(|q| q.as_integer())) {
            return (e.clone() - Expr::int(j), j);
        }
    }
    (e.clone(), 0)
}

/// In each product, `factorial(u + i)/factorial(u + j)` written as the product of the
/// `j − i` factors between them.
fn tidy_factorials(e: &Expr) -> Expr {
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    let e = e.with_args(a.iter().map(tidy_factorials).collect());
    let Node::Mul(v) = e.node() else { return e };
    let fact = |t: &Expr| -> Option<(Expr, i128, i128)> {
        let (b, p) = match t.node() {
            Node::Pow(b, p) => (b.clone(), p.as_num()?.as_integer()?),
            _ => (t.clone(), 1),
        };
        match b.node() {
            Node::Pfun(f, a, _) if &**f == "factorial" && a.len() == 1 && p.abs() == 1 => {
                let (u, j) = offset(&a[0]);
                Some((u, j, p))
            }
            _ => None,
        }
    };
    let mut rest = Vec::new();
    let mut fs: Vec<(Expr, i128, i128)> = Vec::new();
    for t in v {
        match fact(t) {
            Some(f) => fs.push(f),
            None => rest.push(t.clone()),
        }
    }
    let mut used = vec![false; fs.len()];
    for i in 0..fs.len() {
        for j in 0..fs.len() {
            if used[i] || used[j] || fs[i].2 != 1 || fs[j].2 != -1 || fs[i].0 != fs[j].0 || (fs[i].1 - fs[j].1).abs() > 12 {
                continue;
            }
            let (u, hi, lo) = (&fs[i].0, fs[i].1, fs[j].1);
            let between = |a: i128, b: i128| Expr::mul((a + 1..=b).map(|l| u.clone() + Expr::int(l)).collect());
            rest.push(if hi >= lo { between(lo, hi) } else { Expr::one() / between(hi, lo) });
            used[i] = true;
            used[j] = true;
        }
    }
    for (f, u) in fs.iter().zip(&used) {
        if !u {
            let fe = Expr::pfun("factorial", vec![f.0.clone() + Expr::int(f.1)], vec![0]);
            rest.push(Expr::pow(fe, Expr::int(f.2)));
        }
    }
    Expr::mul(rest)
}

/// `factorial` and `nchoosek` of numbers worked out.
fn numeric_factorials(e: &Expr) -> Expr {
    let a = e.args();
    if a.is_empty() {
        return e.clone();
    }
    let e = e.with_args(a.iter().map(numeric_factorials).collect());
    match e.node() {
        Node::Pfun(f, a, _) if &**f == "factorial" && a[0].as_num().is_some() => crate::special::factorial(&a[0]).unwrap_or(e.clone()),
        Node::Pfun(f, a, _) if &**f == "nchoosek" && a.len() == 2 && a.iter().all(|v| v.as_num().is_some()) => {
            crate::special::nchoosek(&a[0], &a[1]).unwrap_or(e.clone())
        }
        Node::Pfun(f, a, _) if &**f == "nchoosek" && a.len() == 2 && a[1].is_zero() => Expr::one(),
        // n choose n + j is 0 for a whole j > 0
        Node::Pfun(f, a, _) if &**f == "nchoosek" && a.len() == 2 && crate::algebra::simplify(&(a[1].clone() - a[0].clone())).as_num().is_some_and(|d| d.is_integer() && d.is_positive()) => Expr::zero(),
        Node::Pfun(f, a, _) if &**f == "nchoosek" && a.len() == 2 && a[1].is_one() => a[0].clone(),
        _ => e,
    }
}

fn has_factorial(e: &Expr) -> bool {
    matches!(e.node(), Node::Pfun(f, ..) if &**f == "factorial" || &**f == "nchoosek") || e.args().iter().any(has_factorial)
}

fn binom(n: usize, k: usize) -> Num {
    (0..k).fold(Num::ONE, |acc, i| acc.mul(Num::int((n - i) as i128)).div(Num::int(i as i128 + 1)))
}

/// `q` with `c·q(n + 1) − q(n) = p(n)` (coefficients, lowest first): `deg q = deg p` for
/// `c ≠ 1`, `deg q = deg p + 1` (and `q(0) = 0`) for `c = 1`.
fn antidifference(p: &[Expr], c: &Expr) -> Vec<Expr> {
    let d = p.len();
    if c.is_one() {
        // Σ_{j>i} C(j, i)·q_j = p_i, from the top
        let mut q = vec![Expr::zero(); d + 1];
        for i in (0..d).rev() {
            let mut rhs = p[i].clone();
            for (j, qj) in q.iter().enumerate().skip(i + 2) {
                rhs = rhs - Expr::num(binom(j, i)) * qj.clone();
            }
            q[i + 1] = crate::algebra::simplify(&(rhs / Expr::num(binom(i + 1, i))));
        }
        q
    } else {
        // (c − 1)·q_i = p_i − c·Σ_{j>i} C(j, i)·q_j
        let mut q = vec![Expr::zero(); d];
        for i in (0..d).rev() {
            let mut rhs = p[i].clone();
            for (j, qj) in q.iter().enumerate().skip(i + 1) {
                rhs = rhs - c.clone() * Expr::num(binom(j, i)) * qj.clone();
            }
            q[i] = crate::algebra::simplify(&(rhs / (c.clone() - Expr::one())));
        }
        q
    }
}

fn poly_expr(q: &[Expr], n: &Expr) -> Expr {
    Expr::add(q.iter().enumerate().map(|(i, c)| c.clone() * n.powi(i as i128)).collect())
}

/// One term `C·p(n)·cⁿ` (or `C·p(n)·cⁿ/n!`, or `C/n^(2m)`) summed.
fn term_sum(t: &Expr, n: &Expr, lo: &Expr, hi: &Expr, inf: bool) -> Option<Expr> {
    let mut konst = Vec::new();
    let mut poly = Vec::new();
    let mut geo = Vec::new();
    let mut c = Expr::one();
    let mut fact = false;
    let mut inv_power = 0i128;
    for phi in t.factors() {
        if phi.free_of(n) {
            konst.push(phi);
            continue;
        }
        match phi.node() {
            Node::Pow(b, e) if b.free_of(n) => {
                // b^(α·n + β) = (b^α)ⁿ·b^β
                let ce = crate::algebra::coeffs(e, n).filter(|v| v.len() == 2)?;
                c = c * Expr::pow(b.clone(), ce[1].clone());
                geo.push(phi.clone());
                let _ = &ce[0];
            }
            Node::Pow(b, e) if matches!(b.node(), Node::Pfun(name, a, _) if &**name == "factorial" && a[0] == *n) && e.as_num().is_some_and(|v| v.is_minus_one()) => {
                if fact {
                    return None;
                }
                fact = true;
            }
            Node::Pow(b, e) if b == n && e.as_num().is_some_and(|v| v.is_integer() && v.is_negative()) => {
                inv_power += -e.as_num()?.as_integer()?;
            }
            _ => poly.push(phi.clone()),
        }
    }
    let konst = Expr::mul(konst);
    let p = crate::algebra::coeffs(&Expr::mul(poly), n)?;
    if p.iter().any(|c| !c.free_of(n)) {
        return None;
    }
    let lo_n = lo.as_num().and_then(|v| v.as_integer());
    if inv_power > 0 {
        // ζ(2m) − Σ_{k<lo} k^(−2m)
        let m = inv_power;
        if !inf || !geo.is_empty() || fact || p.len() != 1 || m % 2 != 0 || m > 20 {
            return None;
        }
        let lo = lo_n.filter(|&l| (1..=50).contains(&l))?;
        let head = Expr::add((1..lo).map(|k| Expr::num(Num::int(k).powi(-(m as i64)))).collect());
        return Some(konst * p[0].clone() * (zeta_even(m as usize)? - head));
    }
    let geo_expr = |at: &Expr| crate::algebra::subs(&Expr::mul(geo.clone()), n, at);
    if fact {
        // Σ_{n≥0} n^(i)·cⁿ/n! = cⁱ·e^c with falling factorials n^(i); then minus the
        // terms below lo
        let lo = lo_n.filter(|&l| (0..=50).contains(&l))?;
        if !inf {
            return None;
        }
        let d = p.len();
        let mut total = Expr::zero();
        for (j, pj) in p.iter().enumerate() {
            for i in 0..=j {
                let s2 = stirling2(j, i);
                if !s2.is_zero() {
                    total = total + pj.clone() * Expr::num(s2) * Expr::pow(c.clone(), Expr::int(i as i128));
                }
            }
        }
        let _ = d;
        // the factor c^n is geo(n)·(c^n/geo(n)): geo(0) holds the constant b^β parts
        let whole = total * c.exp() * geo_expr(&Expr::zero());
        let head = Expr::add(
            (0..lo)
                .map(|k| {
                    let kv = Expr::int(k);
                    crate::algebra::subs(&(poly_expr(&p, n) * Expr::mul(geo.clone())), n, &kv) / Expr::num(factorial(k))
                })
                .collect(),
        );
        return Some(konst * (whole - head));
    }
    let q = antidifference(&p, &c);
    let big_f = |at: &Expr| crate::algebra::expand_poly(&crate::algebra::subs(&poly_expr(&q, n), n, at)) * geo_expr(at);
    if inf {
        // only a geometric term with |c| < 1 has a limit 0
        let cv = eval_complex(&c, &|_| None).ok()?;
        if c.is_one() || cv.re.hypot(cv.im) >= 1.0 {
            return None;
        }
        return Some(konst * big_f(lo).neg());
    }
    Some(konst * (big_f(&(hi.clone() + Expr::one())) - big_f(lo)))
}

fn factorial(k: i128) -> Num {
    (1..=k).fold(Num::ONE, |acc, i| acc.mul(Num::int(i)))
}

/// Stirling numbers of the second kind.
fn stirling2(n: usize, k: usize) -> Num {
    let mut row = vec![Num::ONE];
    for i in 1..=n {
        let mut next = vec![Num::ZERO; i + 1];
        for j in 1..=i {
            let a = if j < i { row[j].mul(Num::int(j as i128)) } else { Num::ZERO };
            next[j] = a.add(&row[j - 1]);
        }
        row = next;
    }
    row.get(k).cloned().unwrap_or(Num::ZERO)
}

/// `ζ(2m) = (−1)^(m+1)·B_(2m)·(2π)^(2m)/(2·(2m)!)`.
fn zeta_even(two_m: usize) -> Option<Expr> {
    // Bernoulli numbers: Σ_{j<k+1} C(k+1, j)·B_j = 0
    let mut b = vec![Num::ONE];
    for k in 1..=two_m {
        let s = (0..k).fold(Num::ZERO, |acc, j| acc.add(binom(k + 1, j).mul(&b[j])));
        b.push(s.neg().div(Num::int(k as i128 + 1)));
    }
    let m = two_m / 2;
    let sign = if m % 2 == 1 { Num::ONE } else { Num::int(-1) };
    let coef = sign.mul(&b[two_m]).mul(Num::int(2).powi(two_m as i64)).div(Num::int(2).mul(factorial(two_m as i128)));
    Some(Expr::num(coef) * Expr::pi().powi(two_m as i128))
}

/// A rational `f(n)` with rational coefficients: the polynomial part by
/// [`antidifference`], the proper part when it telescopes (partial fractions over
/// simple rational roots, the coefficients of each class of roots that differ by
/// integers adding up to 0).
fn rational_sum(f: &Expr, n: &Expr, lo: &Expr, hi: &Expr, inf: bool) -> Option<Expr> {
    let (num, den) = crate::algebra::numden(&crate::algebra::cancel(f));
    let pn = crate::poly::UPoly::from_expr(&num, n)?;
    let pd = crate::poly::UPoly::from_expr(&den, n)?;
    if pd.deg() == 0 {
        return None;
    }
    let (q, r) = pn.divrem(&pd);
    let mut out = Expr::zero();
    if !q.is_zero() {
        if inf {
            return None;
        }
        let qc: Vec<Expr> = q.0.iter().map(|c| Expr::num(c.clone())).collect();
        let a = antidifference(&qc, &Expr::one());
        let big = |at: &Expr| crate::algebra::subs(&poly_expr(&a, n), n, at);
        out = big(&(hi.clone() + Expr::one())) - big(lo);
    }
    if r.is_zero() {
        return Some(out);
    }
    let (_, fs) = crate::poly::factor_upoly(&pd);
    let dd = pd.deriv();
    // roots −a with residues A = r(−a)/D'(−a)
    let mut roots: Vec<(Num, Num)> = Vec::new();
    for (fct, m) in fs {
        if fct.deg() != 1 || m != 1 {
            return None;
        }
        let root = fct.0[0].div(&fct.0[1]).neg();
        roots.push((root.neg(), r.eval(root.clone()).div(dd.eval(root))));
    }
    let mut used = vec![false; roots.len()];
    for i in 0..roots.len() {
        if used[i] {
            continue;
        }
        // the class of a_i modulo the integers, from its smallest member
        let class: Vec<usize> = (0..roots.len()).filter(|&j| roots[j].0.sub(&roots[i].0).is_integer()).collect();
        for &j in &class {
            used[j] = true;
        }
        let total = class.iter().fold(Num::ZERO, |acc, &j| acc.add(&roots[j].1));
        if !total.is_zero() && inf {
            return None;
        }
        let a = class.iter().map(|&j| roots[j].0.clone()).min_by(|x, y| x.cmp_value(y))?;
        if !total.is_zero() {
            // what does not telescope: Σ_{k=lo}^{hi} A/(k + a) = A·(H(hi + a) − H(lo + a − 1))
            let ae = Expr::num(a.clone());
            let h = |e: Expr| crate::special::harmonic(&crate::algebra::simplify(&e));
            out = out + Expr::num(total) * (h(hi.clone() + ae.clone()) - h(lo.clone() + ae - Expr::one()));
        }
        for &j in &class {
            let shift = roots[j].0.sub(&a).as_integer()?;
            if shift > 200 {
                return None;
            }
            let aj = Expr::num(roots[j].1.clone());
            let ae = Expr::num(a.clone());
            // A·[Σ_{i=1}^{s} 1/(hi + i + a) − Σ_{i=0}^{s−1} 1/(lo + i + a)]
            for t in 0..shift {
                if !inf {
                    out = out + aj.clone() / (hi.clone() + Expr::int(t + 1) + ae.clone());
                }
                out = out - aj.clone() / (lo.clone() + Expr::int(t) + ae.clone());
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod closed_tests {
    use super::*;

    fn k() -> Expr {
        Expr::sym("k")
    }
    fn closed(f: Expr, lo: Expr, hi: Expr) -> Expr {
        let s = symsum(&f, &k(), &lo, &hi).unwrap();
        assert!(parts(&s).is_none(), "{f}: {s}");
        s
    }

    #[test]
    fn closed_forms() {
        // the answers depend on the work budgets only, not on the machine's load
        crate::risch::set_time_scale(0);
        let n = Expr::sym("n");
        let inf = Expr::float(f64::INFINITY);
        closed(k(), Expr::one(), n.clone());
        closed(k().powi(2) * Expr::pow(Expr::int(3), k()), Expr::one(), n.clone());
        closed(Expr::one() / (k() * (k() + Expr::one())), Expr::one(), n.clone());
        let z = closed(Expr::one() / k().powi(2), Expr::one(), inf.clone());
        assert_eq!(z, Expr::pi().powi(2) / Expr::int(6));
        closed(Expr::pow(Expr::sym("x"), k()) / crate::special::factorial(&k()).unwrap(), Expr::zero(), inf.clone());
        // harmonic numbers for what does not telescope
        let h = closed(Expr::one() / (k() * (k() + Expr::int(2))) + Expr::one() / k(), Expr::one(), n.clone());
        assert!(h.to_string().contains("harmonic(n)"), "{h}");
        // Gosper: hypergeometric terms
        let fact = |e: Expr| crate::special::factorial(&e).unwrap();
        closed(k() * fact(k()), Expr::zero(), n.clone());
        closed(k() / fact(k() + Expr::one()), Expr::zero(), n.clone());
        let nk = crate::special::nchoosek(&Expr::sym("m"), &k()).unwrap();
        closed(Expr::pow(Expr::int(-1), k()) * nk.clone(), Expr::zero(), n.clone());
        closed(nk / (k() + Expr::one()) * Expr::pow(Expr::int(-1), k()), Expr::zero(), n.clone());
        closed(crate::special::nchoosek(&(Expr::int(2) * k()), &k()).unwrap() / Expr::pow(Expr::int(4), k()), Expr::zero(), n.clone());
        // Gosper to Inf (the term is rational, or decays like k^(-3/2))
        let z = closed(fact(k()) / fact(k() + Expr::int(3)), Expr::one(), inf.clone());
        assert_eq!(z, Expr::num(Num::rat(1, 12)));
        let z = closed(crate::special::nchoosek(&(Expr::int(2) * k()), &k()).unwrap() / ((k() + Expr::one()) * Expr::pow(Expr::int(4), k())), Expr::one(), inf.clone());
        assert!(z.is_one(), "{z}");
        // Zeilberger: definite binomial sums
        let nn = |a: Expr, b: Expr| crate::special::nchoosek(&a, &b).unwrap();
        let s = closed(nn(n.clone(), k()), Expr::zero(), n.clone());
        assert_eq!(s, Expr::pow(Expr::int(2), n.clone()));
        let s = closed(nn(n.clone(), k()).powi(2), Expr::zero(), n.clone());
        assert_eq!(s, nn(Expr::int(2) * n.clone(), n.clone()));
        let j = Expr::sym("j");
        let s = closed(nn(n.clone(), k()) * nn(Expr::sym("m"), j.clone() - k()), Expr::zero(), j.clone());
        assert_eq!(s, nn(Expr::sym("m") + n.clone(), j));
        closed(k() * nn(n.clone(), k()), Expr::zero(), n.clone());
        // Zeilberger with boundary terms: a sum of several hypergeometric terms
        let s = closed(nn(n.clone(), k()) / (k() + Expr::one()), Expr::zero(), n.clone());
        assert!(s.to_string().contains("2^n") && s.to_string().contains("n + 1"), "{s}");
        closed(nn(n.clone(), k()) / (k() + Expr::int(2)), Expr::zero(), n.clone());
        closed(nn(n.clone(), k()) * Expr::pow(Expr::sym("x"), k()) / (k() + Expr::one()), Expr::zero(), n.clone());
        let s = closed(nn(Expr::int(2) * n.clone(), k()), Expr::zero(), n.clone());
        assert!(s.to_string().contains("nchoosek(2*n, n)") && s.to_string().contains("4^n"), "{s}");
        closed(nn(n.clone() + Expr::one(), k()), Expr::zero(), n.clone());
        closed(nn(n.clone(), k()) / (k() + Expr::one()), Expr::one(), n.clone());
        // no hypergeometric closed form (Franel numbers; a sum that depends on the parity of n)
        for f in [nn(n.clone(), k()).powi(3), Expr::pow(Expr::int(-1), k()) * nn(n.clone(), k()).powi(2)] {
            assert!(parts(&symsum(&f, &k(), &Expr::zero(), &n).unwrap()).is_some(), "{f}");
        }
        // not summed: a divergent series, a sum of sines, partial sums of k!
        for f in [k(), Expr::fun(crate::expr::Func::Sin, k()), fact(k()), nn(n.clone(), k()).powi(3)] {
            assert!(parts(&symsum(&f, &k(), &Expr::one(), &n).unwrap()).is_some() || f == k());
        }
        assert!(parts(&symsum(&k(), &k(), &Expr::one(), &inf).unwrap()).is_some());
    }

    /// Every closed form of a definite sum, at n = 0 to 7 (and x = 0.7), against the sum
    /// added up: the first values are where answers from recurrences go wrong.
    #[test]
    fn small_values() {
        // the answers depend on the work budgets only, not on the machine's load
        crate::risch::set_time_scale(0);
        let n = Expr::sym("n");
        let x = Expr::sym("x");
        let nn = |a: Expr, b: Expr| crate::special::nchoosek(&a, &b).unwrap();
        let fact = |e: Expr| crate::special::factorial(&e).unwrap();
        let sign = Expr::pow(Expr::int(-1), k());
        let one = Expr::one();
        let two = Expr::int(2);
        let cases: Vec<(Expr, Expr, Expr)> = vec![
            (sign.clone() * nn(n.clone(), k()), Expr::zero(), n.clone()),
            (sign.clone() * k() * nn(n.clone(), k()), Expr::zero(), n.clone()),
            (sign.clone() * k().powi(2) * nn(n.clone(), k()), Expr::zero(), n.clone()),
            (sign.clone() * nn(n.clone(), k()) / (k() + one.clone()), Expr::zero(), n.clone()),
            (sign.clone() * nn(n.clone(), k()), Expr::one(), n.clone()),
            (nn(n.clone(), k()), Expr::zero(), n.clone()),
            (k() * nn(n.clone(), k()), Expr::zero(), n.clone()),
            (k().powi(2) * nn(n.clone(), k()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()).powi(2), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) / (k() + one.clone()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) / (k() + two.clone()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) / (k() + one.clone()), Expr::one(), n.clone()),
            (nn(two.clone() * n.clone(), k()), Expr::zero(), n.clone()),
            (nn(n.clone() + one.clone(), k()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) * Expr::pow(x.clone(), k()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) * Expr::pow(x.clone(), k()) / (k() + one.clone()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()) * nn(n.clone(), n.clone() - k()), Expr::zero(), n.clone()),
            (nn(n.clone(), k()), Expr::zero(), n.clone() - one.clone()),
            (sign.clone() * nn(n.clone(), k()), Expr::zero(), n.clone() - one.clone()),
            (nn(n.clone() + k(), k()) / Expr::pow(two.clone(), k()), Expr::zero(), n.clone()),
            (k() * fact(k()), Expr::zero(), n.clone()),
            (sign.clone() * nn(two.clone() * n.clone(), k()), Expr::zero(), two.clone() * n.clone()),
            (sign.clone() * nn(two.clone() * n.clone(), k()).powi(2), Expr::zero(), two.clone() * n.clone()),
            (Expr::pow(two.clone(), k()), Expr::zero(), n.clone()),
            (k().powi(3), Expr::one(), n.clone()),
            (nn(two.clone() * n.clone(), two.clone() * k()), Expr::zero(), n.clone()),
            (nn(n.clone(), two.clone() * k()), Expr::zero(), n.clone()),
            // Fibonacci numbers and their kin: Hyper over ℚ(√5), ℚ(√13), ℚ(√−3)
            (nn(n.clone() - k(), k()), Expr::zero(), n.clone()),
            (nn(n.clone() - k(), k()) * Expr::pow(Expr::int(3), k()), Expr::zero(), n.clone()),
            (nn(n.clone() + k(), two.clone() * k()), Expr::zero(), n.clone()),
            (sign.clone() * nn(n.clone() - k(), k()), Expr::zero(), n.clone()),
        ];
        let mut closed_count = 0;
        for (f, lo, hi) in &cases {
            let s = symsum(f, &k(), lo, hi).unwrap();
            if parts(&s).is_some() {
                continue;
            }
            closed_count += 1;
            for v in 0..8 {
                let env = |name: &str| match name {
                    "n" => Some(Complex::real(v as f64)),
                    "x" => Some(Complex::real(0.7)),
                    _ => None,
                };
                let want = eval_sum(&[f.clone(), k(), lo.clone(), hi.clone()], &env).unwrap();
                let got = eval_complex(&s, &env).unwrap_or_else(|e| panic!("{f}: {s} at n = {v}: {e}"));
                assert!(got.sub(want).re.hypot(got.sub(want).im) < 1e-9 * (1.0 + want.re.abs()), "{f} from {lo} to {hi}: {s} at n = {v} is {got:?}, not {want:?}");
            }
        }
        assert!(closed_count >= 26, "only {closed_count} closed");
        let s = symsum(&(sign * nn(n.clone(), k())), &k(), &Expr::zero(), &n).unwrap();
        assert_eq!(s.to_string(), "kroneckerDelta(n)");
    }
}
