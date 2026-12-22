//! Arbitrary-size integers and rationals for exact coefficients.
//!
//! [`BigInt`] is a sign and a magnitude of 64-bit limbs (least significant first, no leading
//! zero limbs; zero has no limbs). It has what exact polynomial algebra needs: `+ − ×`,
//! division with remainder (Knuth's algorithm D), gcd, powers, integer roots, decimal text and
//! conversion to `f64`. [`BigRat`] is a reduced fraction of two of them.
//!
//! [`crate::Num`] keeps values that fit in `i128` in its fast `Rat` form and only uses these
//! types when a result does not fit, so ordinary arithmetic is not slowed down.

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u64>,
}

fn trim(v: &mut Vec<u64>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn cmp_mag(a: &[u64], b: &[u64]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

fn add_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut r = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let (s, c1) = x.overflowing_add(*b.get(i).unwrap_or(&0));
        let (s, c2) = s.overflowing_add(carry);
        r.push(s);
        carry = (c1 as u64) + (c2 as u64);
    }
    if carry > 0 {
        r.push(carry);
    }
    r
}

/// `a − b` for `|a| ≥ |b|`.
fn sub_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut r = Vec::with_capacity(a.len());
    let mut borrow = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let (s, b1) = x.overflowing_sub(*b.get(i).unwrap_or(&0));
        let (s, b2) = s.overflowing_sub(borrow);
        r.push(s);
        borrow = (b1 as u64) + (b2 as u64);
    }
    trim(&mut r);
    r
}

fn mul_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    if a.len() >= KARATSUBA && b.len() >= KARATSUBA {
        return karatsuba(a, b);
    }
    let mut r = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        if x == 0 {
            continue;
        }
        let mut carry = 0u128;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u128 * y as u128 + r[i + j] as u128 + carry;
            r[i + j] = t as u64;
            carry = t >> 64;
        }
        r[i + b.len()] = carry as u64;
    }
    trim(&mut r);
    r
}

const KARATSUBA: usize = 40;

fn karatsuba(a: &[u64], b: &[u64]) -> Vec<u64> {
    let m = a.len().max(b.len()) / 2;
    let split = |x: &[u64]| -> (Vec<u64>, Vec<u64>) {
        if x.len() <= m {
            (x.to_vec(), Vec::new())
        } else {
            let mut lo = x[..m].to_vec();
            trim(&mut lo);
            (lo, x[m..].to_vec())
        }
    };
    let (a0, a1) = split(a);
    let (b0, b1) = split(b);
    let z0 = mul_mag(&a0, &b0);
    let z2 = mul_mag(&a1, &b1);
    let z1 = mul_mag(&add_mag(&a0, &a1), &add_mag(&b0, &b1));
    let z1 = sub_mag(&sub_mag(&z1, &z0), &z2);
    let mut r = vec![0u64; a.len() + b.len() + 1];
    let mut acc = |v: &[u64], shift: usize| {
        let mut carry = 0u64;
        let mut i = 0;
        while i < v.len() || carry > 0 {
            let (s, c1) = r[i + shift].overflowing_add(*v.get(i).unwrap_or(&0));
            let (s, c2) = s.overflowing_add(carry);
            r[i + shift] = s;
            carry = (c1 as u64) + (c2 as u64);
            i += 1;
        }
    };
    acc(&z0, 0);
    acc(&z1, m);
    acc(&z2, 2 * m);
    trim(&mut r);
    r
}

/// Divide by one limb: quotient and remainder.
fn divrem_small(a: &[u64], d: u64) -> (Vec<u64>, u64) {
    let mut q = vec![0u64; a.len()];
    let mut rem = 0u128;
    for i in (0..a.len()).rev() {
        let cur = (rem << 64) | a[i] as u128;
        q[i] = (cur / d as u128) as u64;
        rem = cur % d as u128;
    }
    trim(&mut q);
    (q, rem as u64)
}

fn shl_mag(a: &[u64], s: u32) -> Vec<u64> {
    if s == 0 {
        return a.to_vec();
    }
    let mut r = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for &x in a {
        r.push((x << s) | carry);
        carry = x >> (64 - s);
    }
    r.push(carry);
    r
}

fn shr_mag(a: &[u64], s: u32) -> Vec<u64> {
    if s == 0 {
        let mut r = a.to_vec();
        trim(&mut r);
        return r;
    }
    let mut r = vec![0u64; a.len()];
    for i in 0..a.len() {
        r[i] = (a[i] >> s) | a.get(i + 1).map_or(0, |&h| h << (64 - s));
    }
    trim(&mut r);
    r
}

/// Knuth's algorithm D: quotient and remainder of magnitudes, `b` nonzero.
fn divrem_mag(a: &[u64], b: &[u64]) -> (Vec<u64>, Vec<u64>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let (q, r) = divrem_small(a, b[0]);
        return (q, if r == 0 { Vec::new() } else { vec![r] });
    }
    let s = b[b.len() - 1].leading_zeros();
    let v = shr_trimless(shl_mag(b, s));
    let mut u = shl_mag(a, s);
    if u.len() == a.len() {
        u.push(0);
    }
    let n = v.len();
    let m = u.len() - n - 1;
    let mut q = vec![0u64; m + 1];
    let (vt, vs) = (v[n - 1] as u128, v[n - 2] as u128);
    for j in (0..=m).rev() {
        let num = ((u[j + n] as u128) << 64) | u[j + n - 1] as u128;
        let mut qhat = num / vt;
        let mut rhat = num % vt;
        while qhat > u64::MAX as u128 || qhat * vs > ((rhat << 64) | u[j + n - 2] as u128) {
            qhat -= 1;
            rhat += vt;
            if rhat > u64::MAX as u128 {
                break;
            }
        }
        let mut borrow = 0u64;
        let mut carry = 0u64;
        for i in 0..n {
            let p = qhat * v[i] as u128 + carry as u128;
            carry = (p >> 64) as u64;
            let (t, b1) = u[i + j].overflowing_sub(p as u64);
            let (t, b2) = t.overflowing_sub(borrow);
            u[i + j] = t;
            borrow = (b1 as u64) + (b2 as u64);
        }
        let (t, b1) = u[j + n].overflowing_sub(carry);
        let (t, b2) = t.overflowing_sub(borrow);
        u[j + n] = t;
        if b1 || b2 {
            qhat -= 1;
            let mut c = 0u128;
            for i in 0..n {
                let s = u[i + j] as u128 + v[i] as u128 + c;
                u[i + j] = s as u64;
                c = s >> 64;
            }
            u[j + n] = u[j + n].wrapping_add(c as u64);
        }
        q[j] = qhat as u64;
    }
    trim(&mut q);
    u.truncate(n);
    (q, shr_mag(&u, s))
}

fn shr_trimless(mut v: Vec<u64>) -> Vec<u64> {
    trim(&mut v);
    v
}

impl BigInt {
    pub fn zero() -> BigInt {
        BigInt::default()
    }
    pub fn one() -> BigInt {
        BigInt::from_i128(1)
    }
    fn make(neg: bool, mut mag: Vec<u64>) -> BigInt {
        trim(&mut mag);
        BigInt { neg: neg && !mag.is_empty(), mag }
    }
    pub fn from_u128(x: u128) -> BigInt {
        BigInt::make(false, vec![x as u64, (x >> 64) as u64])
    }
    pub fn from_i128(x: i128) -> BigInt {
        let mut b = BigInt::from_u128(x.unsigned_abs());
        b.neg = x < 0;
        b
    }
    /// The value as an `i128`, when it fits.
    pub fn to_i128(&self) -> Option<i128> {
        if self.mag.len() > 2 {
            return None;
        }
        let m = self.mag.first().copied().unwrap_or(0) as u128 | (self.mag.get(1).copied().unwrap_or(0) as u128) << 64;
        if self.neg {
            if m <= i128::MAX as u128 + 1 {
                Some((m as i128).wrapping_neg())
            } else {
                None
            }
        } else {
            i128::try_from(m).ok()
        }
    }
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }
    pub fn is_negative(&self) -> bool {
        self.neg
    }
    pub fn is_one(&self) -> bool {
        !self.neg && self.mag == [1]
    }
    pub fn is_odd(&self) -> bool {
        self.mag.first().is_some_and(|x| x & 1 == 1)
    }
    /// Number of bits of the magnitude.
    pub fn bits(&self) -> u64 {
        match self.mag.last() {
            None => 0,
            Some(t) => self.mag.len() as u64 * 64 - t.leading_zeros() as u64,
        }
    }
    pub fn neg(&self) -> BigInt {
        BigInt::make(!self.neg, self.mag.clone())
    }
    pub fn abs(&self) -> BigInt {
        BigInt::make(false, self.mag.clone())
    }
    pub fn signum(&self) -> i32 {
        if self.is_zero() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            return BigInt::make(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Equal => BigInt::zero(),
            Ordering::Greater => BigInt::make(self.neg, sub_mag(&self.mag, &o.mag)),
            Ordering::Less => BigInt::make(o.neg, sub_mag(&o.mag, &self.mag)),
        }
    }
    pub fn sub(&self, o: &BigInt) -> BigInt {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &BigInt) -> BigInt {
        BigInt::make(self.neg != o.neg, mul_mag(&self.mag, &o.mag))
    }
    /// Truncated division (quotient rounded towards zero, remainder with the sign of `self`).
    /// Panics on division by zero.
    pub fn divrem(&self, o: &BigInt) -> (BigInt, BigInt) {
        assert!(!o.is_zero(), "BigInt division by zero");
        let (q, r) = divrem_mag(&self.mag, &o.mag);
        (BigInt::make(self.neg != o.neg, q), BigInt::make(self.neg, r))
    }
    pub fn div(&self, o: &BigInt) -> BigInt {
        self.divrem(o).0
    }
    pub fn rem(&self, o: &BigInt) -> BigInt {
        self.divrem(o).1
    }
    /// Floor division.
    pub fn div_floor(&self, o: &BigInt) -> BigInt {
        let (q, r) = self.divrem(o);
        if !r.is_zero() && (r.neg != o.neg) {
            q.sub(&BigInt::one())
        } else {
            q
        }
    }
    /// The remainder modulo a small positive `m`, in `0..m`.
    pub fn rem_u64(&self, m: u64) -> u64 {
        let (_, r) = divrem_small(&self.mag, m);
        if self.neg && r != 0 {
            m - r
        } else {
            r
        }
    }
    /// The non-negative greatest common divisor.
    pub fn gcd(&self, o: &BigInt) -> BigInt {
        let (mut a, mut b) = (self.mag.clone(), o.mag.clone());
        loop {
            if b.is_empty() {
                return BigInt::make(false, a);
            }
            if a.len() <= 2 && b.len() <= 2 {
                let x = |v: &[u64]| v.first().copied().unwrap_or(0) as u128 | (v.get(1).copied().unwrap_or(0) as u128) << 64;
                let (mut x, mut y) = (x(&a), x(&b));
                while y != 0 {
                    (x, y) = (y, x % y);
                }
                return BigInt::from_u128(x);
            }
            let r = divrem_mag(&a, &b).1;
            a = b;
            b = r;
        }
    }
    pub fn pow(&self, mut e: u32) -> BigInt {
        let mut base = self.clone();
        let mut r = BigInt::one();
        while e > 0 {
            if e & 1 == 1 {
                r = r.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        r
    }
    pub fn shl(&self, s: u64) -> BigInt {
        let mut mag = vec![0u64; (s / 64) as usize];
        mag.extend(shl_mag(&self.mag, (s % 64) as u32));
        BigInt::make(self.neg, mag)
    }
    pub fn shr(&self, s: u64) -> BigInt {
        let w = (s / 64) as usize;
        if w >= self.mag.len() {
            return BigInt::zero();
        }
        BigInt::make(self.neg, shr_mag(&self.mag[w..], (s % 64) as u32))
    }
    /// The top (up to) 64 bits of the magnitude and the shift: `|self| ≈ m · 2^e`.
    fn top64(&self) -> (u64, i64) {
        let b = self.bits();
        if b <= 64 {
            return (self.mag.first().copied().unwrap_or(0), 0);
        }
        let s = b - 64;
        (self.shr(s).mag[0], s as i64)
    }
    pub fn to_f64(&self) -> f64 {
        let (m, e) = self.top64();
        let x = scale2(m as f64, e);
        if self.neg {
            -x
        } else {
            x
        }
    }
    /// `⌊|self|^(1/k)⌋` (Newton's method), with `k ≥ 1`.
    pub fn nth_root_floor(&self, k: u32) -> BigInt {
        let a = self.abs();
        if a.is_zero() || k == 1 {
            return a;
        }
        // Start above the root: 2^⌈bits/k⌉.
        let mut x = BigInt::one().shl(a.bits().div_ceil(k as u64));
        let kk = BigInt::from_i128(k as i128);
        let km1 = BigInt::from_i128(k as i128 - 1);
        loop {
            let y = km1.mul(&x).add(&a.div(&x.pow(k - 1))).div(&kk);
            if y.cmp(&x) != Ordering::Less {
                return x;
            }
            x = y;
        }
    }
    /// The exact `k`-th root, if `self ≥ 0` is a perfect `k`-th power.
    pub fn exact_root(&self, k: u32) -> Option<BigInt> {
        if self.neg {
            return None;
        }
        let r = self.nth_root_floor(k);
        (r.pow(k) == *self).then_some(r)
    }
    /// Parse a decimal integer (optional sign).
    pub fn parse(s: &str) -> Option<BigInt> {
        let (neg, digits) = match s.strip_prefix('-') {
            Some(d) => (true, d),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let mut mag: Vec<u64> = Vec::new();
        for chunk in digits.as_bytes().chunks(19) {
            let v: u64 = std::str::from_utf8(chunk).ok()?.parse().ok()?;
            let mul = 10u64.pow(chunk.len() as u32);
            let mut carry = v as u128;
            for x in mag.iter_mut() {
                let t = *x as u128 * mul as u128 + carry;
                *x = t as u64;
                carry = t >> 64;
            }
            if carry > 0 {
                mag.push(carry as u64);
            }
        }
        Some(BigInt::make(neg, mag))
    }
}

/// `x · 2^e` without overflowing in the intermediate steps.
pub(crate) fn scale2(x: f64, e: i64) -> f64 {
    if e > 2200 {
        return x * f64::INFINITY;
    }
    if e < -2200 {
        return x * 0.0;
    }
    let mut x = x;
    let mut e = e;
    while e > 1000 {
        x *= 2f64.powi(1000);
        e -= 1000;
    }
    while e < -1000 {
        x *= 2f64.powi(-1000);
        e += 1000;
    }
    x * 2f64.powi(e as i32)
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, o: &BigInt) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for BigInt {
    fn cmp(&self, o: &BigInt) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            (true, true) => cmp_mag(&o.mag, &self.mag),
        }
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.is_zero() {
            return f.write_str("0");
        }
        const CHUNK: u64 = 10_000_000_000_000_000_000;
        let mut parts = Vec::new();
        let mut m = self.mag.clone();
        while !m.is_empty() {
            let (q, r) = divrem_small(&m, CHUNK);
            parts.push(r);
            m = q;
        }
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        s.push_str(&parts.pop().unwrap().to_string());
        for p in parts.iter().rev() {
            s.push_str(&format!("{p:019}"));
        }
        f.write_str(&s)
    }
}

/// A fraction `num/den` in lowest terms with `den > 0`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BigRat {
    pub num: BigInt,
    pub den: BigInt,
}

impl BigRat {
    pub fn from_i128(n: i128, d: i128) -> BigRat {
        BigRat { num: BigInt::from_i128(n), den: BigInt::from_i128(d) }
    }
    /// `n/d` reduced, `d` nonzero.
    pub fn new(n: BigInt, d: BigInt) -> BigRat {
        let g = n.gcd(&d);
        let (mut n, mut d) = if g.is_one() { (n, d) } else { (n.div(&g), d.div(&g)) };
        if d.is_negative() {
            n = n.neg();
            d = d.neg();
        }
        BigRat { num: n, den: d }
    }
    pub fn is_integer(&self) -> bool {
        self.den.is_one()
    }
    pub fn add(&self, o: &BigRat) -> BigRat {
        if self.den == o.den {
            return BigRat::new(self.num.add(&o.num), self.den.clone());
        }
        let g = self.den.gcd(&o.den);
        if g.is_one() {
            let n = self.num.mul(&o.den).add(&o.num.mul(&self.den));
            return BigRat { num: n, den: self.den.mul(&o.den) };
        }
        let (bg, dg) = (self.den.div(&g), o.den.div(&g));
        let n = self.num.mul(&dg).add(&o.num.mul(&bg));
        let g2 = n.gcd(&g);
        if g2.is_one() {
            BigRat { num: n, den: bg.mul(&o.den) }
        } else {
            BigRat { num: n.div(&g2), den: bg.mul(&o.den.div(&g2)) }
        }
    }
    pub fn neg(&self) -> BigRat {
        BigRat { num: self.num.neg(), den: self.den.clone() }
    }
    pub fn mul(&self, o: &BigRat) -> BigRat {
        let g1 = self.num.gcd(&o.den);
        let g2 = o.num.gcd(&self.den);
        let d = |a: &BigInt, g: &BigInt| if g.is_one() { a.clone() } else { a.div(g) };
        let n = d(&self.num, &g1).mul(&d(&o.num, &g2));
        let m = d(&self.den, &g2).mul(&d(&o.den, &g1));
        if m.is_negative() {
            BigRat { num: n.neg(), den: m.neg() }
        } else {
            BigRat { num: n, den: m }
        }
    }
    /// `1/self`, for a nonzero value.
    pub fn recip(&self) -> BigRat {
        if self.num.is_negative() {
            BigRat { num: self.den.neg(), den: self.num.neg() }
        } else {
            BigRat { num: self.den.clone(), den: self.num.clone() }
        }
    }
    pub fn to_f64(&self) -> f64 {
        let (a, ea) = self.num.top64();
        let (b, eb) = self.den.top64();
        let x = scale2(a as f64 / b as f64, ea - eb);
        if self.num.is_negative() {
            -x
        } else {
            x
        }
    }
    pub fn cmp_value(&self, o: &BigRat) -> Ordering {
        self.num.mul(&o.den).cmp(&o.num.mul(&self.den))
    }
    /// Bits needed to store it (numerator plus denominator).
    pub fn bits(&self) -> u64 {
        self.num.bits() + self.den.bits()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> BigInt {
        BigInt::parse(s).unwrap()
    }

    #[test]
    fn decimal_roundtrip_and_arithmetic() {
        let x = b("123456789012345678901234567890123456789012345678901234567890");
        assert_eq!(x.to_string(), "123456789012345678901234567890123456789012345678901234567890");
        assert_eq!(b("-42").to_string(), "-42");
        let y = b("987654321098765432109876543210");
        assert_eq!(x.add(&y).sub(&y), x);
        let p = x.mul(&y);
        assert_eq!(p.to_string(), "121932631137021795226185032733744855963374485596337448559633622923332237463801111263526900");
        let (q, r) = p.add(&b("17")).divrem(&y);
        assert_eq!(q, x);
        assert_eq!(r, b("17"));
        assert_eq!(b("-7").divrem(&b("2")), (b("-3"), b("-1")));
        assert_eq!(b("-7").div_floor(&b("2")), b("-4"));
    }

    #[test]
    fn division_by_multi_limb_numbers() {
        // Exercise the add-back step of algorithm D with numbers near limb boundaries.
        let two64 = BigInt::one().shl(64);
        let d = two64.mul(&two64).sub(&BigInt::one()); // 2^128 − 1
        for k in 1..6u32 {
            let n = d.pow(k).add(&BigInt::from_i128(12345));
            let (q, r) = n.divrem(&d);
            assert_eq!(q.mul(&d).add(&r), n);
            assert!(r.abs() < d.abs());
        }
        let a = b("340282366920938463463374607431768211455000000000000000000000000000000000001");
        let c = b("18446744073709551617000000000000000001");
        let (q, r) = a.divrem(&c);
        assert_eq!(q.mul(&c).add(&r), a);
    }

    #[test]
    fn gcd_pow_roots_and_floats() {
        let x = b("2").pow(200);
        let y = b("6").pow(100);
        assert_eq!(x.gcd(&y), b("2").pow(100));
        assert_eq!(b("3").pow(150).exact_root(3), Some(b("3").pow(50)));
        assert_eq!(b("3").pow(150).add(&BigInt::one()).exact_root(3), None);
        assert!((b("2").pow(100).to_f64() - 2f64.powi(100)).abs() < 1e15);
        let r = BigRat::new(b("1"), b("3").pow(80));
        assert!((r.to_f64() - 3f64.powi(-80)).abs() < 1e-50);
        assert_eq!(BigInt::from_i128(i128::MIN).to_i128(), Some(i128::MIN));
        assert_eq!(BigInt::from_i128(i128::MIN).neg().to_i128(), None);
        assert_eq!(b("12345678901234567890123").rem_u64(1_000_003), 963201);
        assert_eq!(b("-5").rem_u64(3), 1);
    }

    #[test]
    fn karatsuba_matches_schoolbook() {
        let x = b("7").pow(3000).add(&b("12345"));
        let y = b("11").pow(2800).sub(&b("999"));
        let fast = x.mul(&y);
        // Schoolbook through a split that keeps the operands below the threshold.
        let (q, r) = fast.divrem(&y);
        assert_eq!(q, x);
        assert!(r.is_zero());
        let half = fast.divrem(&x).0;
        assert_eq!(half, y);
    }
}
