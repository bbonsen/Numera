//! Exact rational numbers (`i128` numerator and denominator) with an `f64` fallback.
//!
//! Arithmetic stays exact as long as it fits in `i128`; on overflow, or when a float takes
//! part, the result becomes a float. Floats are therefore only used where they are needed.
// Copy-type arithmetic helpers named like the operators on purpose (`a.add(b)`).
#![allow(clippy::should_implement_trait)]

use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug)]
pub enum Num {
    /// `n/d` in lowest terms with `d > 0`.
    Rat(i128, i128),
    Float(f64),
}

pub fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.min(i128::MAX as u128) as i128
}

impl Num {
    pub const ZERO: Num = Num::Rat(0, 1);
    pub const ONE: Num = Num::Rat(1, 1);
    pub const MINUS_ONE: Num = Num::Rat(-1, 1);

    pub fn int(n: i128) -> Num {
        Num::Rat(n, 1)
    }
    /// `n/d`, reduced. A zero denominator gives a float infinity or NaN.
    pub fn rat(n: i128, d: i128) -> Num {
        if d == 0 {
            return Num::Float(n as f64 / 0.0);
        }
        let g = gcd(n, d);
        let (mut n, mut d) = (n / g, d / g);
        if d < 0 {
            match (n.checked_neg(), d.checked_neg()) {
                (Some(a), Some(b)) => (n, d) = (a, b),
                _ => return Num::Float(n as f64 / d as f64),
            }
        }
        Num::Rat(n, d)
    }
    pub fn float(x: f64) -> Num {
        Num::Float(if x == 0.0 { 0.0 } else { x })
    }

    /// The exact rational with the same value when there is a short one (0.1 → 1/10),
    /// otherwise a float.
    pub fn from_f64(x: f64) -> Num {
        if !x.is_finite() {
            return Num::Float(x);
        }
        if x.fract() == 0.0 && x.abs() < 1e18 {
            return Num::int(x as i128);
        }
        match approx_rational(x, 1_000_000) {
            Some((p, q)) if p as f64 / q as f64 == x => Num::rat(p, q),
            _ => Num::Float(x),
        }
    }

    pub fn to_f64(self) -> f64 {
        match self {
            Num::Rat(n, d) => n as f64 / d as f64,
            Num::Float(x) => x,
        }
    }
    pub fn is_exact(self) -> bool {
        matches!(self, Num::Rat(..))
    }
    pub fn is_zero(self) -> bool {
        match self {
            Num::Rat(n, _) => n == 0,
            Num::Float(x) => x == 0.0,
        }
    }
    pub fn is_one(self) -> bool {
        matches!(self, Num::Rat(1, 1))
    }
    pub fn is_minus_one(self) -> bool {
        matches!(self, Num::Rat(-1, 1))
    }
    pub fn is_integer(self) -> bool {
        matches!(self, Num::Rat(_, 1))
    }
    pub fn as_integer(self) -> Option<i128> {
        match self {
            Num::Rat(n, 1) => Some(n),
            _ => None,
        }
    }
    pub fn is_negative(self) -> bool {
        match self {
            Num::Rat(n, _) => n < 0,
            Num::Float(x) => x < 0.0,
        }
    }
    pub fn is_positive(self) -> bool {
        !self.is_zero() && !self.is_negative()
    }
    pub fn numer(self) -> i128 {
        match self {
            Num::Rat(n, _) => n,
            Num::Float(_) => 0,
        }
    }
    pub fn denom(self) -> i128 {
        match self {
            Num::Rat(_, d) => d,
            Num::Float(_) => 1,
        }
    }

    pub fn neg(self) -> Num {
        match self {
            Num::Rat(n, d) => match n.checked_neg() {
                Some(m) => Num::Rat(m, d),
                None => Num::Float(-(n as f64) / d as f64),
            },
            Num::Float(x) => Num::float(-x),
        }
    }
    pub fn abs(self) -> Num {
        if self.is_negative() {
            self.neg()
        } else {
            self
        }
    }
    pub fn add(self, o: Num) -> Num {
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            let g = gcd(b, d);
            let r = (|| {
                let l = (b / g).checked_mul(d)?;
                let x = a.checked_mul(l / b)?;
                let y = c.checked_mul(l / d)?;
                Some(Num::rat(x.checked_add(y)?, l))
            })();
            if let Some(r) = r {
                return r;
            }
        }
        Num::float(self.to_f64() + o.to_f64())
    }
    pub fn sub(self, o: Num) -> Num {
        self.add(o.neg())
    }
    pub fn mul(self, o: Num) -> Num {
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            let g1 = gcd(a, d);
            let g2 = gcd(c, b);
            let r = (|| {
                let n = (a / g1.max(1)).checked_mul(c / g2.max(1))?;
                let m = (b / g2.max(1)).checked_mul(d / g1.max(1))?;
                Some(Num::rat(n, m))
            })();
            if let Some(r) = r {
                return r;
            }
        }
        Num::float(self.to_f64() * o.to_f64())
    }
    pub fn recip(self) -> Num {
        match self {
            Num::Rat(n, d) => Num::rat(d, n),
            Num::Float(x) => Num::float(1.0 / x),
        }
    }
    pub fn div(self, o: Num) -> Num {
        self.mul(o.recip())
    }
    pub fn powi(self, k: i64) -> Num {
        if k < 0 {
            return self.powi(-k).recip();
        }
        if let Num::Rat(n, d) = self {
            if let (Some(a), Some(b)) = (checked_pow(n, k as u32), checked_pow(d, k as u32)) {
                return Num::Rat(a, b);
            }
        }
        Num::float(self.to_f64().powi(k as i32))
    }
    /// Floor as an integer (exact numbers only).
    pub fn floor(self) -> Option<i128> {
        match self {
            Num::Rat(n, d) => Some(n.div_euclid(d)),
            Num::Float(_) => None,
        }
    }
}

fn checked_pow(mut b: i128, mut e: u32) -> Option<i128> {
    let mut r: i128 = 1;
    while e > 0 {
        if e & 1 == 1 {
            r = r.checked_mul(b)?;
        }
        e >>= 1;
        if e > 0 {
            b = b.checked_mul(b)?;
        }
    }
    Some(r)
}

/// Exact integer `k`-th root of `n ≥ 0`, if `n` is a perfect `k`-th power.
pub fn exact_root(n: i128, k: u32) -> Option<i128> {
    if n < 0 {
        return None;
    }
    if n < 2 || k == 1 {
        return Some(n);
    }
    let guess = (n as f64).powf(1.0 / k as f64).round() as i128;
    (guess.saturating_sub(2).max(0)..=guess + 2).find(|&r| checked_pow(r, k) == Some(n))
}

/// Split `n > 0` as `a^k · b` with `b` free of small `k`-th powers (trial division by primes < 2000).
pub fn extract_power(mut n: i128, k: u32) -> (i128, i128) {
    let mut a: i128 = 1;
    let mut p: i128 = 2;
    while p < 2000 {
        let Some(pk) = checked_pow(p, k) else { break };
        if pk > n {
            break;
        }
        while n % pk == 0 {
            n /= pk;
            a *= p;
        }
        p += if p == 2 { 1 } else { 2 };
    }
    (a, n)
}

/// Best rational approximation with denominator at most `max_den` (continued fractions).
pub fn approx_rational(x: f64, max_den: i128) -> Option<(i128, i128)> {
    if !x.is_finite() || x.abs() > 1e15 {
        return None;
    }
    let (mut h0, mut h1, mut k0, mut k1) = (0i128, 1i128, 1i128, 0i128);
    let mut v = x;
    for _ in 0..64 {
        let a = v.floor();
        if a.abs() > 1e15 {
            break;
        }
        let ai = a as i128;
        let h2 = ai.checked_mul(h1)?.checked_add(h0)?;
        let k2 = ai.checked_mul(k1)?.checked_add(k0)?;
        if k2 > max_den {
            break;
        }
        (h0, h1, k0, k1) = (h1, h2, k1, k2);
        let f = v - a;
        if f.abs() < 1e-18 || h1 as f64 / k1 as f64 == x {
            break;
        }
        v = 1.0 / f;
    }
    (k1 != 0).then_some((h1, k1))
}

impl PartialEq for Num {
    fn eq(&self, o: &Num) -> bool {
        match (self, o) {
            (Num::Rat(a, b), Num::Rat(c, d)) => a == c && b == d,
            (Num::Float(x), Num::Float(y)) => x.to_bits() == y.to_bits(),
            _ => false,
        }
    }
}
impl Eq for Num {}
impl Hash for Num {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            Num::Rat(n, d) => {
                0u8.hash(h);
                n.hash(h);
                d.hash(h);
            }
            Num::Float(x) => {
                1u8.hash(h);
                x.to_bits().hash(h);
            }
        }
    }
}
impl Num {
    /// Numeric comparison (by value).
    pub fn cmp_value(self, o: Num) -> Ordering {
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            if let (Some(x), Some(y)) = (a.checked_mul(d), c.checked_mul(b)) {
                return x.cmp(&y);
            }
        }
        self.to_f64().partial_cmp(&o.to_f64()).unwrap_or(Ordering::Equal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic() {
        assert_eq!(Num::rat(2, 4), Num::rat(1, 2));
        assert_eq!(Num::rat(1, 3).add(Num::rat(1, 6)), Num::rat(1, 2));
        assert_eq!(Num::rat(-3, -6), Num::rat(1, 2));
        assert_eq!(Num::rat(2, 3).powi(-2), Num::rat(9, 4));
        assert_eq!(Num::from_f64(0.1), Num::rat(1, 10));
        assert_eq!(Num::from_f64(0.75), Num::rat(3, 4));
        assert!(!Num::from_f64(std::f64::consts::PI).is_exact());
        assert_eq!(exact_root(27, 3), Some(3));
        assert_eq!(extract_power(72, 2), (6, 2));
        let big = Num::int(i128::MAX / 2);
        assert!(!big.mul(big).is_exact());
    }
}
