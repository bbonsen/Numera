//! Special functions: the sine and cosine integrals `sinint`/`cosint` (one-argument
//! [`Func`]s) and the Bessel functions `besselj`, `bessely`, `besseli`, `besselk` of an order
//! and an argument.
//!
//! A Bessel function is a [`Node::Pfun`] with one of the four names and derivative orders zero,
//! built by [`bessel`], which applies MATLAB's automatic rules: negative integer orders, the
//! value at zero, and the elementary forms of order ±1/2. [`bessel_diff`] gives the derivative
//! in the argument by the recurrences. Numeric values come from a function registered by the
//! host ([`set_bessel_numeric`]): numera-core has the real-order algorithms.

use crate::eval::Complex;
use crate::expr::{Expr, Func, Node};
use crate::num::Num;
use std::sync::OnceLock;

/// The four Bessel functions.
pub const BESSEL: [&str; 4] = ["besselj", "bessely", "besseli", "besselk"];

pub fn is_bessel(name: &str) -> bool {
    BESSEL.contains(&name)
}

/// A Bessel function as an expression node (`Some((name, order, argument))`).
pub fn as_bessel(e: &Expr) -> Option<(&str, &Expr, &Expr)> {
    match e.node() {
        Node::Pfun(f, a, k) if is_bessel(f) && a.len() == 2 && k.iter().all(|&o| o == 0) => Some((f, &a[0], &a[1])),
        _ => None,
    }
}

/// Numeric Bessel function `(name, ν, x) → value` for real `ν` and `x`.
pub type BesselNumeric = fn(&str, f64, f64) -> f64;

static NUMERIC: OnceLock<BesselNumeric> = OnceLock::new();

/// Register the numeric Bessel functions (once; later calls are ignored).
pub fn set_bessel_numeric(f: BesselNumeric) {
    let _ = NUMERIC.set(f);
}

/// The numeric value, if a numeric implementation is registered and the result is real.
pub fn bessel_numeric(name: &str, nu: f64, x: f64) -> Option<f64> {
    NUMERIC.get().map(|f| f(name, nu, x)).filter(|v| !v.is_nan())
}

/// `name(nu, x)` with MATLAB's automatic simplifications.
pub fn bessel(name: &str, nu: Expr, x: Expr) -> Expr {
    let plain = |nu: Expr, x: Expr| Expr::pfun(name, vec![nu, x], vec![0, 0]);
    // a float (or vpa) order or argument with a numeric partner: a number
    if let (Some((a, fa)), Some((b, fb))) = (float_of(&nu), float_of(&x)) {
        if fa || fb {
            if let Some(v) = bessel_numeric(name, a, b) {
                return Expr::float(v);
            }
        }
    }
    let Some(n) = nu.as_num() else {
        return plain(nu, x);
    };
    // K₋ᵥ = Kᵥ; integer orders: J₋ₙ = (−1)ⁿJₙ, Y likewise, I₋ₙ = Iₙ
    if n.is_negative() && (name == "besselk" || n.is_integer()) {
        let sign = if n.is_odd() && (name == "besselj" || name == "bessely") { -1 } else { 1 };
        return Expr::int(sign) * bessel(name, Expr::num(n.neg()), x);
    }
    if x.is_zero() {
        return match name {
            "besselj" | "besseli" if n.is_zero() => Expr::one(),
            "besselj" | "besseli" if n.is_positive() => Expr::zero(),
            "bessely" => Expr::float(f64::NEG_INFINITY),
            "besselk" => Expr::float(f64::INFINITY),
            _ => plain(nu, x),
        };
    }
    // order ±1/2: elementary
    if n == Num::rat(1, 2) || n == Num::rat(-1, 2) {
        let up = n.is_positive();
        let r = Expr::int(2).sqrt() / (Expr::pi().sqrt() * x.sqrt());
        return match name {
            "besselj" => r * Expr::fun(if up { Func::Sin } else { Func::Cos }, x),
            "bessely" => {
                if up {
                    (r * Expr::fun(Func::Cos, x)).neg()
                } else {
                    r * Expr::fun(Func::Sin, x)
                }
            }
            "besseli" => r * Expr::fun(if up { Func::Sinh } else { Func::Cosh }, x),
            _ => Expr::pi().sqrt() / (Expr::int(2).sqrt() * x.sqrt()) * x.neg().exp(),
        };
    }
    plain(nu, x)
}

/// The value of a number, and whether it is a float (or a vpa number).
fn float_of(e: &Expr) -> Option<(f64, bool)> {
    match e.node() {
        Node::Num(n) => Some((n.to_f64(), !n.is_exact())),
        Node::Big(b) => Some((b.to_f64(), true)),
        _ => None,
    }
}

/// `∂/∂x name(ν, x)` by the recurrences: J' = (Jᵥ₋₁ − Jᵥ₊₁)/2 (Y likewise),
/// I' = (Iᵥ₋₁ + Iᵥ₊₁)/2, K' = −(Kᵥ₋₁ + Kᵥ₊₁)/2.
pub fn bessel_diff(name: &str, nu: &Expr, x: &Expr) -> Expr {
    let lo = bessel(name, nu - &Expr::one(), x.clone());
    let hi = bessel(name, nu + &Expr::one(), x.clone());
    let half = Expr::rat(1, 2);
    match name {
        "besseli" => half * (lo + hi),
        "besselk" => (half * (lo + hi)).neg(),
        _ => half * (lo - hi),
    }
}

/// LaTeX letter of a Bessel function.
pub fn bessel_letter(name: &str) -> &'static str {
    match name {
        "besselj" => "J",
        "bessely" => "Y",
        "besseli" => "I",
        _ => "K",
    }
}

/// `(Si(x), Ci(x))` for real `x ≠ 0` (Ci of a negative `x` is its real part, `Ci(|x|)`):
/// the power series below 2, a continued fraction for `E₁(ix)` above.
pub fn sici(x: f64) -> (f64, f64) {
    let t = x.abs();
    if t == 0.0 {
        return (0.0, f64::NEG_INFINITY);
    }
    if t.is_infinite() {
        return (std::f64::consts::FRAC_PI_2.copysign(x), 0.0);
    }
    let (si, ci) = if t > 2.0 {
        // Lentz's method for E₁(it) = e^(−it)·(1/(1 + it − 1/(3 + it − 4/(5 + it − …))))
        let mut b = Complex::new(1.0, t);
        let mut c = Complex::new(1e300, 0.0);
        let mut d = Complex::ONE.div(b);
        let mut h = d;
        for i in 2..200 {
            let a = -((i - 1) as f64).powi(2);
            b = b.add(Complex::real(2.0));
            d = Complex::ONE.div(Complex::real(a).mul(d).add(b));
            c = b.add(Complex::real(a).div(c));
            let del = c.mul(d);
            h = h.mul(del);
            if (del.re - 1.0).abs() + del.im.abs() < 1e-16 {
                break;
            }
        }
        let h = Complex::new(t.cos(), -t.sin()).mul(h);
        (std::f64::consts::FRAC_PI_2 + h.im, -h.re)
    } else {
        // Si = Σ (−1)^k t^(2k+1)/((2k+1)(2k+1)!), Ci = γ + ln t + Σ (−1)^k t^(2k)/(2k(2k)!)
        let (mut si, mut ci) = (0.0, 0.0);
        let mut fact = 1.0;
        for k in 1..60 {
            fact *= t / k as f64;
            let term = fact / k as f64;
            let sign = if (k / 2) % 2 == 0 { 1.0 } else { -1.0 };
            if k % 2 == 1 {
                si += sign * term;
            } else {
                ci += sign * term;
            }
            if term < 1e-18 {
                break;
            }
        }
        (si, ci + t.ln() + std::f64::consts::EULER_GAMMA)
    };
    (si.copysign(x), ci)
}

pub fn sinint(x: f64) -> f64 {
    sici(x).0
}

/// `Ci(x)` for `x > 0` (NaN below: it is complex there).
pub fn cosint(x: f64) -> f64 {
    if x < 0.0 {
        f64::NAN
    } else {
        sici(x).1
    }
}

/// `n!` exactly for a whole number `n ≥ 0` (kept as `factorial(n)` when it would pass the
/// exact-number size limit, or for a symbolic `n`).
pub fn factorial(n: &Expr) -> Result<Expr, String> {
    let Some(v) = n.as_num() else { return Ok(Expr::pfun("factorial", vec![n.clone()], vec![0])) };
    let k = v.as_integer().filter(|k| *k >= 0).ok_or_else(|| format!("factorial needs a whole number n >= 0, not {n}"))?;
    Ok(product(1, k).unwrap_or_else(|| Expr::pfun("factorial", vec![n.clone()], vec![0])))
}

/// The harmonic number `H(n) = 1 + 1/2 + … + 1/n`: exact for whole numbers `n ≤ 2000`,
/// otherwise kept as `harmonic(n)` (for real `x`, `H(x) = ψ(x + 1) + γ`).
pub fn harmonic(n: &Expr) -> Expr {
    if let Some(k) = n.as_num().filter(|v| v.is_exact()).and_then(|v| v.as_integer()).filter(|k| (0..=2000).contains(k)) {
        return Expr::num((1..=k).fold(Num::ZERO, |acc, i| acc.add(Num::rat(1, i))));
    }
    Expr::pfun("harmonic", vec![n.clone()], vec![0])
}

/// The binomial coefficient `n choose k` exactly for whole numbers `0 ≤ k ≤ n`.
pub fn nchoosek(n: &Expr, k: &Expr) -> Result<Expr, String> {
    let keep = || Expr::pfun("nchoosek", vec![n.clone(), k.clone()], vec![0, 0]);
    let (Some(nv), Some(kv)) = (n.as_num(), k.as_num()) else { return Ok(keep()) };
    let (Some(nn), Some(kk)) = (nv.as_integer(), kv.as_integer()) else {
        return Err("nchoosek needs whole numbers".into());
    };
    if nn < 0 || kk < 0 {
        return Err("nchoosek needs whole numbers n, k >= 0".into());
    }
    if kk > nn {
        return Ok(Expr::zero());
    }
    let kk = kk.min(nn - kk);
    // n·(n−1)···(n−k+1) / k!, each partial quotient a whole number
    let mut acc = Num::ONE;
    for i in 0..kk {
        acc = acc.mul(Num::int(nn - i)).div(Num::int(i + 1));
        if !acc.is_exact() {
            return Ok(keep());
        }
    }
    Ok(Expr::num(acc))
}

/// `lo·(lo+1)···hi` exactly, `None` past the exact-number size limit.
fn product(lo: i128, hi: i128) -> Option<Expr> {
    let mut acc = Num::ONE;
    for i in lo..=hi {
        acc = acc.mul(Num::int(i));
        if !acc.is_exact() {
            return None;
        }
    }
    Some(Expr::num(acc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_and_cosine_integrals() {
        // values from Abramowitz & Stegun, table 5.1
        for (x, si, ci) in [(0.5, 0.493_107_418_043_066_7, -0.177_784_078_806_612_7), (1.0, 0.946_083_070_367_183, 0.337_403_922_900_968_1), (2.0, 1.605_412_976_802_695, 0.422_980_828_774_865), (5.0, 1.549_931_244_944_674, -0.190_029_749_656_643_9), (20.0, 1.548_241_701_043_44, 0.044_419_820_845_353_32)] {
            let (s, c) = sici(x);
            assert!((s - si).abs() < 1e-13, "Si({x}) = {s}");
            assert!((c - ci).abs() < 1e-13, "Ci({x}) = {c}");
        }
        assert!((sinint(-1.0) + 0.946_083_070_367_183).abs() < 1e-14);
    }

    #[test]
    fn bessel_rules() {
        let x = Expr::sym("x");
        assert_eq!(bessel("besselj", Expr::int(-1), x.clone()).to_string(), "-besselj(1, x)");
        assert_eq!(bessel("besseli", Expr::int(-2), x.clone()).to_string(), "besseli(2, x)");
        assert_eq!(bessel("besselk", Expr::rat(-1, 3), x.clone()).to_string(), "besselk(1/3, x)");
        assert_eq!(bessel("besselj", Expr::int(0), Expr::zero()), Expr::one());
        assert_eq!(bessel("besselj", Expr::int(2), Expr::zero()), Expr::zero());
        assert_eq!(bessel("besselj", Expr::rat(1, 2), x.clone()).to_string(), "sqrt(2)*sin(x)/(sqrt(pi)*sqrt(x))");
        assert_eq!(bessel_diff("besselj", &Expr::int(0), &x).to_string(), "-besselj(1, x)");
        assert_eq!(bessel_diff("besselk", &Expr::int(0), &x).to_string(), "-besselk(1, x)");
    }
}
