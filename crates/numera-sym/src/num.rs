//! Exact rational numbers of any size, with an `f64` fallback.
//!
//! A value that fits is stored as an `i128` fraction (`Rat`), the fast path. When a result
//! does not fit, it is stored as a [`BigRat`] (`Big`) instead, so arithmetic stays exact
//! however large the numbers get (up to a size limit of [`MAX_BITS`], far beyond anything a
//! symbolic computation produces on purpose). A value is a float only when a float took part,
//! or past that limit. Every value has one representation: `Big` is only used for values that
//! do not fit in `Rat`, so equality and hashing stay structural.
// Arithmetic helpers named like the operators on purpose (`a.add(b)`).
#![allow(clippy::should_implement_trait)]

use crate::bigint::{BigInt, BigRat};
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Num {
    /// `n/d` in lowest terms with `d > 0`.
    Rat(i128, i128),
    /// A fraction too large for `Rat`, in lowest terms.
    Big(Rc<BigRat>),
    Float(f64),
}

/// Exact numbers larger than this many bits (numerator plus denominator, about 20 000 decimal
/// digits) become floats.
pub const MAX_BITS: u64 = 1 << 16;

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
                _ => return Num::from_bigrat(BigRat::new(BigInt::from_i128(n), BigInt::from_i128(d))),
            }
        }
        Num::Rat(n, d)
    }
    /// An exact integer of any size.
    pub fn from_bigint(n: BigInt) -> Num {
        Num::from_bigrat(BigRat { num: n, den: BigInt::one() })
    }
    /// A reduced fraction, in its canonical form: `Rat` when it fits, a float past [`MAX_BITS`].
    pub fn from_bigrat(r: BigRat) -> Num {
        if let (Some(n), Some(d)) = (r.num.to_i128(), r.den.to_i128()) {
            return Num::Rat(n, d);
        }
        if r.bits() > MAX_BITS {
            return Num::Float(r.to_f64());
        }
        Num::Big(Rc::new(r))
    }
    /// The exact value as a big fraction (`None` for floats).
    pub fn to_bigrat(&self) -> Option<BigRat> {
        match self {
            Num::Rat(n, d) => Some(BigRat::from_i128(*n, *d)),
            Num::Big(r) => Some((**r).clone()),
            Num::Float(_) => None,
        }
    }
    /// Parse a decimal integer or fraction such as `"-123456789012345678901234567890"` or
    /// `"22/7"`, exactly.
    pub fn parse(s: &str) -> Option<Num> {
        let s = s.trim();
        let (n, d) = match s.split_once('/') {
            Some((n, d)) => (BigInt::parse(n.trim())?, BigInt::parse(d.trim())?),
            None => (BigInt::parse(s)?, BigInt::one()),
        };
        if d.is_zero() {
            return None;
        }
        Some(Num::from_bigrat(BigRat::new(n, d)))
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
        if x.fract() == 0.0 && x.abs() < 1.7e38 {
            // every whole double below 2^127 is an exact i128 (1e20 stays 100000000000000000000)
            return Num::int(x as i128);
        }
        match approx_rational(x, 1_000_000) {
            Some((p, q)) if p as f64 / q as f64 == x => Num::rat(p, q),
            _ => Num::Float(x),
        }
    }

    pub fn to_f64(&self) -> f64 {
        match self {
            Num::Rat(n, d) => *n as f64 / *d as f64,
            Num::Big(r) => r.to_f64(),
            Num::Float(x) => *x,
        }
    }
    pub fn is_exact(&self) -> bool {
        !matches!(self, Num::Float(_))
    }
    pub fn is_zero(&self) -> bool {
        match self {
            Num::Rat(n, _) => *n == 0,
            Num::Big(_) => false,
            Num::Float(x) => *x == 0.0,
        }
    }
    pub fn is_one(&self) -> bool {
        matches!(self, Num::Rat(1, 1))
    }
    pub fn is_minus_one(&self) -> bool {
        matches!(self, Num::Rat(-1, 1))
    }
    pub fn is_integer(&self) -> bool {
        match self {
            Num::Rat(_, d) => *d == 1,
            Num::Big(r) => r.is_integer(),
            Num::Float(_) => false,
        }
    }
    /// The value as an `i128`, if it is an integer that fits.
    pub fn as_integer(&self) -> Option<i128> {
        match self {
            Num::Rat(n, 1) => Some(*n),
            _ => None,
        }
    }
    /// An exact odd integer.
    pub fn is_odd(&self) -> bool {
        match self {
            Num::Rat(n, 1) => n % 2 != 0,
            Num::Big(r) => r.is_integer() && r.num.is_odd(),
            _ => false,
        }
    }
    /// An exact even integer.
    pub fn is_even(&self) -> bool {
        self.is_integer() && !self.is_odd()
    }
    pub fn is_negative(&self) -> bool {
        match self {
            Num::Rat(n, _) => *n < 0,
            Num::Big(r) => r.num.is_negative(),
            Num::Float(x) => *x < 0.0,
        }
    }
    pub fn is_positive(&self) -> bool {
        !self.is_zero() && !self.is_negative()
    }
    /// The numerator, as an exact integer (zero for floats).
    pub fn numer(&self) -> Num {
        match self {
            Num::Rat(n, _) => Num::int(*n),
            Num::Big(r) => Num::from_bigint(r.num.clone()),
            Num::Float(_) => Num::ZERO,
        }
    }
    /// The denominator, as an exact positive integer (one for floats).
    pub fn denom(&self) -> Num {
        match self {
            Num::Rat(_, d) => Num::int(*d),
            Num::Big(r) => Num::from_bigint(r.den.clone()),
            Num::Float(_) => Num::ONE,
        }
    }
    /// The value modulo a prime `p` (`None` for floats or when `p` divides the denominator).
    pub fn mod_prime(&self, p: u64) -> Option<u64> {
        let r = self.to_bigrat()?;
        let d = r.den.rem_u64(p);
        if d == 0 {
            return None;
        }
        Some((r.num.rem_u64(p) as u128 * pow_mod(d, p - 2, p) as u128 % p as u128) as u64)
    }
    /// Bits of the exact value (numerator plus denominator); 0 for floats.
    pub fn bits(&self) -> u64 {
        match self {
            Num::Rat(n, d) => 256 - n.unsigned_abs().leading_zeros() as u64 - d.unsigned_abs().leading_zeros() as u64,
            Num::Big(r) => r.bits(),
            Num::Float(_) => 0,
        }
    }

    fn big_op(&self, o: &Num, f: impl Fn(&BigRat, &BigRat) -> BigRat, g: impl Fn(f64, f64) -> f64) -> Num {
        match (self.to_bigrat(), o.to_bigrat()) {
            (Some(a), Some(b)) => Num::from_bigrat(f(&a, &b)),
            _ => Num::float(g(self.to_f64(), o.to_f64())),
        }
    }

    pub fn neg(&self) -> Num {
        match self {
            Num::Rat(n, d) => match n.checked_neg() {
                Some(m) => Num::Rat(m, *d),
                None => Num::from_bigrat(BigRat::from_i128(*n, *d).neg()),
            },
            Num::Big(r) => Num::from_bigrat(r.neg()),
            Num::Float(x) => Num::float(-x),
        }
    }
    pub fn abs(&self) -> Num {
        if self.is_negative() {
            self.neg()
        } else {
            self.clone()
        }
    }
    pub fn add(&self, o: impl Borrow<Num>) -> Num {
        let o = o.borrow();
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            let (a, b, c, d) = (*a, *b, *c, *d);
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
        self.big_op(o, |a, b| a.add(b), |x, y| x + y)
    }
    pub fn sub(&self, o: impl Borrow<Num>) -> Num {
        self.add(o.borrow().neg())
    }
    pub fn mul(&self, o: impl Borrow<Num>) -> Num {
        let o = o.borrow();
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            let (a, b, c, d) = (*a, *b, *c, *d);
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
        self.big_op(o, |a, b| a.mul(b), |x, y| x * y)
    }
    pub fn recip(&self) -> Num {
        match self {
            Num::Rat(n, d) => Num::rat(*d, *n),
            Num::Big(r) => Num::from_bigrat(r.recip()),
            Num::Float(x) => Num::float(1.0 / x),
        }
    }
    pub fn div(&self, o: impl Borrow<Num>) -> Num {
        self.mul(o.borrow().recip())
    }
    pub fn powi(&self, k: i64) -> Num {
        if k < 0 {
            return self.powi(-k).recip();
        }
        if let Num::Rat(n, d) = self {
            if let (Some(a), Some(b)) = (checked_pow(*n, k as u32), checked_pow(*d, k as u32)) {
                return Num::Rat(a, b);
            }
        }
        if let Some(r) = self.to_bigrat() {
            if !r.num.is_zero() && r.bits().saturating_mul(k as u64) <= 2 * MAX_BITS && k <= u32::MAX as i64 {
                return Num::from_bigrat(BigRat { num: r.num.pow(k as u32), den: r.den.pow(k as u32) });
            }
        }
        Num::float(self.to_f64().powi(k.clamp(i32::MIN as i64, i32::MAX as i64) as i32))
    }
    /// Floor as an exact integer (exact numbers only).
    pub fn floor_num(&self) -> Option<Num> {
        match self {
            Num::Rat(n, d) => Some(Num::int(n.div_euclid(*d))),
            Num::Big(r) => Some(Num::from_bigint(r.num.div_floor(&r.den))),
            Num::Float(_) => None,
        }
    }
    /// Floor as an `i128` (exact numbers whose floor fits only).
    pub fn floor(&self) -> Option<i128> {
        self.floor_num()?.as_integer()
    }
    /// The non-negative gcd of two exact integers (or, for fractions, the gcd of the numerators
    /// over the lcm of the denominators, so that both are integer multiples of it).
    pub fn gcd(&self, o: impl Borrow<Num>) -> Num {
        let o = o.borrow();
        if let (Num::Rat(a, 1), Num::Rat(b, 1)) = (self, o) {
            let (mut x, mut y) = (a.unsigned_abs(), b.unsigned_abs());
            while y != 0 {
                (x, y) = (y, x % y);
            }
            if let Ok(g) = i128::try_from(x) {
                return Num::int(g);
            }
        }
        match (self.to_bigrat(), o.to_bigrat()) {
            (Some(a), Some(b)) => {
                let n = a.num.gcd(&b.num);
                let dg = a.den.gcd(&b.den);
                let l = a.den.div(&dg).mul(&b.den);
                Num::from_bigrat(BigRat::new(n, l))
            }
            _ => Num::ONE,
        }
    }
    /// The non-negative lcm of two exact integers.
    pub fn lcm(&self, o: impl Borrow<Num>) -> Num {
        let o = o.borrow();
        if self.is_zero() || o.is_zero() {
            return Num::ZERO;
        }
        self.div(self.gcd(o)).mul(o).abs()
    }
    /// Remainder of exact integers (sign of `self`), `None` otherwise or for a zero divisor.
    pub fn rem_int(&self, o: impl Borrow<Num>) -> Option<Num> {
        let o = o.borrow();
        if o.is_zero() || !self.is_integer() || !o.is_integer() {
            return None;
        }
        if let (Num::Rat(a, 1), Num::Rat(b, 1)) = (self, o) {
            return Some(Num::int(a.checked_rem(*b).unwrap_or(0)));
        }
        let (a, b) = (self.to_bigrat()?, o.to_bigrat()?);
        Some(Num::from_bigint(a.num.rem(&b.num)))
    }
    /// The exact `k`-th root of a non-negative exact number, when it is one.
    pub fn exact_root(&self, k: u32) -> Option<Num> {
        if self.is_negative() || k == 0 {
            return None;
        }
        match self {
            Num::Rat(n, d) => Some(Num::rat(exact_root(*n, k)?, exact_root(*d, k)?)),
            Num::Big(r) => Some(Num::from_bigrat(BigRat { num: r.num.exact_root(k)?, den: r.den.exact_root(k)? })),
            Num::Float(_) => None,
        }
    }
}

fn pow_mod(mut b: u64, mut e: u64, p: u64) -> u64 {
    let mut r = 1u128;
    let mut b128 = b as u128 % p as u128;
    while e > 0 {
        if e & 1 == 1 {
            r = r * b128 % p as u128;
        }
        b128 = b128 * b128 % p as u128;
        e >>= 1;
    }
    b = r as u64;
    b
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
pub fn extract_power(n: &Num, k: u32) -> (Num, Num) {
    let mut n = n.clone();
    let mut a = Num::ONE;
    let mut p: i128 = 2;
    while p < 2000 {
        let pk = Num::int(p).powi(k as i64);
        if !pk.is_exact() || pk.cmp_value(&n) == Ordering::Greater {
            break;
        }
        while n.rem_int(&pk).is_some_and(|r| r.is_zero()) {
            n = n.div(&pk);
            a = a.mul(Num::int(p));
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

/// The positive rational `c` with every coefficient an integer multiple of it and the quotients
/// coprime: the gcd of the numerators over the lcm of the denominators. One for no exact
/// coefficients.
pub fn content<'a>(cs: impl IntoIterator<Item = &'a Num>) -> Num {
    let mut num = Num::ZERO;
    let mut den = Num::ONE;
    for c in cs {
        if !c.is_exact() {
            continue;
        }
        num = num.gcd(c.numer());
        den = den.lcm(c.denom());
    }
    if num.is_zero() {
        Num::ONE
    } else {
        num.div(den)
    }
}

impl PartialEq for Num {
    fn eq(&self, o: &Num) -> bool {
        match (self, o) {
            (Num::Rat(a, b), Num::Rat(c, d)) => a == c && b == d,
            (Num::Big(a), Num::Big(b)) => a == b,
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
            Num::Big(r) => {
                2u8.hash(h);
                r.hash(h);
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
    pub fn cmp_value(&self, o: impl Borrow<Num>) -> Ordering {
        let o = o.borrow();
        if let (Num::Rat(a, b), Num::Rat(c, d)) = (self, o) {
            if let (Some(x), Some(y)) = (a.checked_mul(*d), c.checked_mul(*b)) {
                return x.cmp(&y);
            }
        }
        if let (Some(a), Some(b)) = (self.to_bigrat(), o.to_bigrat()) {
            return a.cmp_value(&b);
        }
        self.to_f64().partial_cmp(&o.to_f64()).unwrap_or(Ordering::Equal)
    }
}

impl std::fmt::Display for Num {
    /// `n`, `n/d` or the float in Rust's shortest form.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Num::Rat(n, 1) => write!(f, "{n}"),
            Num::Rat(n, d) => write!(f, "{n}/{d}"),
            Num::Big(r) if r.is_integer() => write!(f, "{}", r.num),
            Num::Big(r) => write!(f, "{}/{}", r.num, r.den),
            Num::Float(x) => write!(f, "{x}"),
        }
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
        assert_eq!(extract_power(&Num::int(72), 2), (Num::int(6), Num::int(2)));
    }

    #[test]
    fn overflow_goes_to_big_and_back() {
        let big = Num::int(i128::MAX / 2);
        let sq = big.mul(&big);
        assert!(sq.is_exact() && matches!(sq, Num::Big(_)));
        assert_eq!(sq.div(&big), big);
        assert_eq!(sq.sub(&sq), Num::ZERO);
        let x = Num::parse("170141183460469231731687303715884105727000").unwrap();
        assert_eq!(x.to_string(), "170141183460469231731687303715884105727000");
        assert_eq!(x.div(Num::int(1000)), Num::int(i128::MAX));
        let f = Num::rat(1, 3).powi(200);
        assert!(f.is_exact());
        assert_eq!(f.mul(Num::int(3).powi(200)), Num::ONE);
        assert_eq!(Num::int(2).powi(400).exact_root(4), Some(Num::int(2).powi(100)));
        assert_eq!(Num::int(i128::MIN).neg().add(Num::int(i128::MIN)), Num::ZERO);
        assert!(Num::int(2).powi(200).cmp_value(Num::int(3).powi(120)) == Ordering::Greater);
        assert_eq!(Num::int(2).powi(200).add(Num::ONE).mod_prime(7), Some(5));
        // Absurd sizes still fall back to floats.
        assert!(!Num::int(3).powi(1_000_000).is_exact());
    }

    #[test]
    fn content_of_coefficients() {
        let cs = [Num::rat(2, 3), Num::rat(4, 9), Num::int(6)];
        assert_eq!(content(&cs), Num::rat(2, 9));
        let big = [Num::int(6).powi(60), Num::int(4).powi(50)];
        assert_eq!(content(&big), Num::int(2).powi(60));
    }
}
