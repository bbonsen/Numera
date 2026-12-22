//! Sums `Σ_{n=lo}^{hi} f(n)`: `symsum`.
//!
//! A sum with integer bounds and at most [`MAX_TERMS`] terms is added up exactly. Any other
//! sum (an infinite series, or symbolic bounds) stays an unevaluated node
//! `symsum(f, n, lo, hi)`: a `Pfun` named `symsum`. It prints, differentiates term by term,
//! and evaluates numerically by adding terms until the tail is negligible, so a Fourier
//! series from `pdsolve` can be plotted and checked.

use crate::algebra::subs;
use crate::eval::{eval_complex, Complex};
use crate::expr::{Expr, Node};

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
        let s = symsum(&(Expr::one() / n.powi(4)), &n, &Expr::int(1), &inf).unwrap();
        assert!(s.to_string().starts_with("symsum("));
        let v = crate::eval::eval_const(&s).unwrap().re;
        assert!((v - std::f64::consts::PI.powi(4) / 90.0).abs() < 1e-12, "{v}");
        let x = Expr::sym("x");
        let d = crate::calculus::diff(&unevaluated(&(&x * &n), &n, &Expr::int(1), &inf), &x);
        assert_eq!(d.to_string(), "symsum(n, n, 1, Inf)");
    }
}
