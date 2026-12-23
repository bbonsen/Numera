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
use crate::expr::{Expr, Node};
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
        return Ok(c);
    }
    Ok(unevaluated(f, n, lo, hi))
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
    })?;
    // the shorter of the two forms
    let simple = crate::algebra::simplify(&g);
    let g = if simple.to_string().len() <= g.to_string().len() { simple } else { g };
    checks(f, n, lo, hi, &g).then_some(g)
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
    for trial in 0..2 {
        let env = |s: &str| -> Option<Complex> {
            if let Some(i) = bound_syms.iter().position(|b| b == s) {
                return Some(Complex::real((4 + 3 * trial + i) as f64));
            }
            others.iter().position(|b| b == s).map(|i| Complex::real(0.37 + 0.11 * (i + trial) as f64))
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
        if !total.is_zero() {
            return None;
        }
        let a = class.iter().map(|&j| roots[j].0.clone()).min_by(|x, y| x.cmp_value(y))?;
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
        let n = Expr::sym("n");
        let inf = Expr::float(f64::INFINITY);
        closed(k(), Expr::one(), n.clone());
        closed(k().powi(2) * Expr::pow(Expr::int(3), k()), Expr::one(), n.clone());
        closed(Expr::one() / (k() * (k() + Expr::one())), Expr::one(), n.clone());
        let z = closed(Expr::one() / k().powi(2), Expr::one(), inf.clone());
        assert_eq!(z, Expr::pi().powi(2) / Expr::int(6));
        closed(Expr::pow(Expr::sym("x"), k()) / crate::special::factorial(&k()).unwrap(), Expr::zero(), inf.clone());
        // not summed: the harmonic numbers, a divergent series, a sum of sines
        for f in [Expr::one() / k(), k(), Expr::fun(crate::expr::Func::Sin, k())] {
            assert!(parts(&symsum(&f, &k(), &Expr::one(), &n).unwrap()).is_some() || f == k());
        }
        assert!(parts(&symsum(&k(), &k(), &Expr::one(), &inf).unwrap()).is_some());
    }
}
