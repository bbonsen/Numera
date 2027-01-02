//! Arbitrary-precision decimal floating point for `vpa`.
//!
//! A value is `±m · 10^(9·e)` with the mantissa `m` in base-10⁹ limbs (little-endian) and a
//! precision in significant decimal digits. Addition, subtraction and multiplication are
//! schoolbook; division uses a Newton reciprocal; the elementary functions use argument
//! reduction and Taylor series, with a few guard digits. Results are rounded to the
//! precision of the operands (the larger one).

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::fmt;

const BASE: u64 = 1_000_000_000;

thread_local! {
    static DIGITS: Cell<u32> = const { Cell::new(32) };
    static PI_CACHE: RefCell<Option<BigFloat>> = const { RefCell::new(None) };
}

/// The default number of significant digits for `vpa` (`digits` in the language).
pub fn digits() -> u32 {
    DIGITS.with(|d| d.get())
}

pub fn set_digits(d: u32) {
    DIGITS.with(|c| c.set(d.clamp(1, 100_000)));
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct BigFloat {
    neg: bool,
    /// Base-10⁹ limbs, least significant first; empty for zero; no zero limb at either end.
    mant: Vec<u32>,
    /// Exponent in limbs.
    exp: i64,
    /// Significant decimal digits.
    prec: u32,
}

fn limbs_for(prec: u32) -> usize {
    prec as usize / 9 + 2
}

// ------------------------------------------------------------------ unsigned limb arithmetic

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| {
        for (x, y) in a.iter().rev().zip(b.iter().rev()) {
            match x.cmp(y) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        Ordering::Equal
    })
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let mut carry = 0u64;
    for i in 0..a.len().max(b.len()) {
        let s = *a.get(i).unwrap_or(&0) as u64 + *b.get(i).unwrap_or(&0) as u64 + carry;
        out.push((s % BASE) as u32);
        carry = s / BASE;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a − b` for `a ≥ b`.
#[allow(clippy::needless_range_loop)]
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let mut d = a[i] as i64 - *b.get(i).unwrap_or(&0) as i64 - borrow;
        borrow = 0;
        if d < 0 {
            d += BASE as i64;
            borrow = 1;
        }
        out.push(d as u32);
    }
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut acc = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = acc[i + j] + x as u64 * y as u64 + carry;
            acc[i + j] = t % BASE;
            carry = t / BASE;
        }
        let mut k = i + b.len();
        while carry > 0 {
            let t = acc[k] + carry;
            acc[k] = t % BASE;
            carry = t / BASE;
            k += 1;
        }
    }
    acc.into_iter().map(|v| v as u32).collect()
}

fn mul_small(a: &[u32], k: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for &x in a {
        let t = x as u64 * k as u64 + carry;
        out.push((t % BASE) as u32);
        carry = t / BASE;
    }
    while carry > 0 {
        out.push((carry % BASE) as u32);
        carry /= BASE;
    }
    out
}

impl BigFloat {
    pub fn zero(prec: u32) -> BigFloat {
        BigFloat { neg: false, mant: vec![], exp: 0, prec }
    }

    pub fn from_int(n: i128, prec: u32) -> BigFloat {
        let neg = n < 0;
        let mut m = n.unsigned_abs();
        let mut mant = Vec::new();
        while m > 0 {
            mant.push((m % BASE as u128) as u32);
            m /= BASE as u128;
        }
        BigFloat { neg, mant, exp: 0, prec }.norm()
    }

    pub fn prec(&self) -> u32 {
        self.prec
    }

    pub fn with_prec(&self, prec: u32) -> BigFloat {
        BigFloat { prec, ..self.clone() }.round()
    }

    /// The decimal exponent of the leading digit: 2 for 123, -3 for 0.00456. `None` for 0.
    pub fn exponent10(&self) -> Option<i64> {
        let top = self.mant.last()?;
        Some((self.exp + self.mant.len() as i64 - 1) * 9 + top.ilog10() as i64)
    }

    pub fn is_zero(&self) -> bool {
        self.mant.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg && !self.is_zero()
    }

    /// Strip zero limbs at both ends.
    fn norm(mut self) -> BigFloat {
        while self.mant.last() == Some(&0) {
            self.mant.pop();
        }
        let lead = self.mant.iter().take_while(|&&d| d == 0).count();
        if lead > 0 {
            self.mant.drain(..lead);
            self.exp += lead as i64;
        }
        if self.mant.is_empty() {
            self.neg = false;
            self.exp = 0;
        }
        self
    }

    /// Round to the precision (in whole limbs plus a decimal rounding of the last digit).
    fn round(self) -> BigFloat {
        let p = self.prec;
        self.round_to(p)
    }

    fn round_to(mut self, prec: u32) -> BigFloat {
        self = self.norm();
        if self.mant.is_empty() {
            return self;
        }
        // digits in the top limb
        let top = *self.mant.last().unwrap();
        let top_digits = top.to_string().len() as u32;
        let total = top_digits + 9 * (self.mant.len() as u32 - 1);
        if total <= prec {
            return self;
        }
        let drop = total - prec; // decimal digits to remove
        let drop_limbs = (drop / 9) as usize;
        let drop_digits = drop % 9;
        // round half up at digit position `drop`
        let mut m = self.mant.clone();
        let p = 10u64.pow(drop_digits);
        let half_at = |m: &Vec<u32>| -> bool {
            // the digit just below the cut
            if drop_digits > 0 {
                (m[drop_limbs] as u64 % p) * 2 >= p
            } else if drop_limbs > 0 {
                m[drop_limbs - 1] as u64 * 2 >= BASE
            } else {
                false
            }
        };
        let up = half_at(&m);
        m.drain(..drop_limbs);
        self.exp += drop_limbs as i64;
        if drop_digits > 0 {
            m[0] = ((m[0] as u64 / p) * p) as u32;
        }
        if up {
            let inc = if drop_digits > 0 { p as u32 } else { 1 };
            let mut one = vec![0u32; 1];
            one[0] = inc;
            m = add_mag(&m, &one);
        }
        self.mant = m;
        self.norm()
    }

    fn top_f64(&self) -> (f64, i64) {
        // leading limbs as f64 and the limb exponent of the lowest one used
        let n = self.mant.len();
        let k = n.min(3);
        let mut v = 0.0;
        for i in (n - k..n).rev() {
            v = v * BASE as f64 + self.mant[i] as f64;
        }
        (if self.neg { -v } else { v }, self.exp + (n - k) as i64)
    }

    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let s = self.sci_string(20);
        s.parse().unwrap_or(f64::NAN)
    }

    /// From an f64, through its shortest decimal representation (0.1 → 0.1).
    pub fn from_f64(x: f64, prec: u32) -> BigFloat {
        if x == 0.0 || !x.is_finite() {
            return BigFloat::zero(prec);
        }
        BigFloat::parse(&format!("{x:e}"), prec).unwrap_or_else(|| BigFloat::zero(prec))
    }

    /// Parse `[-]digits[.digits][e[+-]n]`.
    pub fn parse(s: &str, prec: u32) -> Option<BigFloat> {
        let s = s.trim();
        let (neg, s) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let (m, e) = match s.find(['e', 'E']) {
            Some(i) => (&s[..i], s[i + 1..].parse::<i64>().ok()?),
            None => (s, 0),
        };
        let (int, frac) = match m.find('.') {
            Some(i) => (&m[..i], &m[i + 1..]),
            None => (m, ""),
        };
        if !(int.chars().chain(frac.chars()).all(|c| c.is_ascii_digit())) || int.len() + frac.len() == 0 {
            return None;
        }
        let digits: String = format!("{int}{frac}");
        let dexp = e - frac.len() as i64; // value = digits · 10^dexp
        // align dexp to a multiple of 9 by appending zeros
        let r = dexp.rem_euclid(9);
        let digits = format!("{digits}{}", "0".repeat(r as usize));
        let lexp = (dexp - r) / 9;
        let mut mant = Vec::new();
        let b = digits.as_bytes();
        let mut end = b.len();
        while end > 0 {
            let start = end.saturating_sub(9);
            mant.push(std::str::from_utf8(&b[start..end]).ok()?.parse::<u32>().ok()?);
            end = start;
        }
        Some(BigFloat { neg, mant, exp: lexp, prec }.round())
    }

    /// The decimal digits of the mantissa and the decimal exponent of the last one.
    fn decimal(&self) -> (String, i64) {
        let mut s = String::new();
        for (i, d) in self.mant.iter().rev().enumerate() {
            if i == 0 {
                s.push_str(&d.to_string());
            } else {
                s.push_str(&format!("{d:09}"));
            }
        }
        (s, self.exp * 9)
    }

    fn sci_string(&self, sig: usize) -> String {
        let (d, e) = self.decimal();
        let k = d.len().min(sig);
        let lead_exp = e + d.len() as i64 - 1;
        format!("{}{}.{}e{}", if self.neg { "-" } else { "" }, &d[..1], if k > 1 { &d[1..k] } else { "0" }, lead_exp)
    }

    // ------------------------------------------------------------------ arithmetic

    fn work(&self, o: &BigFloat) -> u32 {
        self.prec.max(o.prec)
    }

    pub fn neg(&self) -> BigFloat {
        let mut r = self.clone();
        if !r.is_zero() {
            r.neg = !r.neg;
        }
        r
    }

    pub fn abs(&self) -> BigFloat {
        BigFloat { neg: false, ..self.clone() }
    }

    pub fn add(&self, o: &BigFloat) -> BigFloat {
        let prec = self.work(o);
        if self.is_zero() {
            return o.with_prec(prec);
        }
        if o.is_zero() {
            return self.with_prec(prec);
        }
        // align: shift the one with the larger exponent down to the smaller exponent
        let lim = limbs_for(prec) as i64 + 2;
        let top = |x: &BigFloat| x.exp + x.mant.len() as i64;
        if top(self) - top(o) > lim {
            return self.with_prec(prec);
        }
        if top(o) - top(self) > lim {
            return o.with_prec(prec);
        }
        let e = self.exp.min(o.exp);
        let shift = |x: &BigFloat| -> Vec<u32> {
            let mut v = vec![0u32; (x.exp - e) as usize];
            v.extend_from_slice(&x.mant);
            v
        };
        let (a, b) = (shift(self), shift(o));
        let r = if self.neg == o.neg {
            BigFloat { neg: self.neg, mant: add_mag(&a, &b), exp: e, prec }
        } else {
            match cmp_mag(&a, &b) {
                Ordering::Equal => return BigFloat::zero(prec),
                Ordering::Greater => BigFloat { neg: self.neg, mant: sub_mag(&a, &b), exp: e, prec },
                Ordering::Less => BigFloat { neg: o.neg, mant: sub_mag(&b, &a), exp: e, prec },
            }
        };
        r.round()
    }

    pub fn sub(&self, o: &BigFloat) -> BigFloat {
        self.add(&o.neg())
    }

    pub fn mul(&self, o: &BigFloat) -> BigFloat {
        let prec = self.work(o);
        BigFloat { neg: self.neg != o.neg, mant: mul_mag(&self.mant, &o.mant), exp: self.exp + o.exp, prec }.round()
    }

    pub fn mul_int(&self, k: u32) -> BigFloat {
        BigFloat { neg: self.neg, mant: mul_small(&self.mant, k), exp: self.exp, prec: self.prec }.round()
    }

    pub fn div_int(&self, k: u32) -> BigFloat {
        // long division by a small integer, with enough extra limbs
        let extra = limbs_for(self.prec) + 1;
        let mut m = vec![0u32; extra];
        m.extend_from_slice(&self.mant);
        let mut out = vec![0u32; m.len()];
        let mut rem = 0u64;
        for i in (0..m.len()).rev() {
            let cur = rem * BASE + m[i] as u64;
            out[i] = (cur / k as u64) as u32;
            rem = cur % k as u64;
        }
        BigFloat { neg: self.neg, mant: out, exp: self.exp - extra as i64, prec: self.prec }.round()
    }

    /// `1/self` by Newton's iteration `x ← x(2 − a x)`.
    pub fn recip(&self) -> Option<BigFloat> {
        if self.is_zero() {
            return None;
        }
        let prec = self.prec;
        let g = prec + 10;
        let a = self.with_prec(g);
        let (v, e) = a.top_f64();
        let mut x = BigFloat::from_f64(1.0 / v, g);
        x.exp -= e;
        let two = BigFloat::from_int(2, g);
        let mut good = 15u32;
        while good < g {
            x = x.mul(&two.sub(&a.mul(&x)));
            good *= 2;
        }
        x = x.mul(&two.sub(&a.mul(&x)));
        Some(x.with_prec(prec))
    }

    pub fn div(&self, o: &BigFloat) -> Option<BigFloat> {
        let prec = self.work(o);
        let r = o.with_prec(prec + 5).recip()?;
        Some(self.with_prec(prec + 5).mul(&r).with_prec(prec))
    }

    pub fn powi(&self, mut k: i64) -> Option<BigFloat> {
        let inv = k < 0;
        k = k.abs();
        let g = self.prec + 5;
        let mut base = self.with_prec(g);
        let mut acc = BigFloat::from_int(1, g);
        while k > 0 {
            if k & 1 == 1 {
                acc = acc.mul(&base);
            }
            base = base.mul(&base);
            k >>= 1;
        }
        let r = if inv { acc.recip()? } else { acc };
        Some(r.with_prec(self.prec))
    }

    pub fn sqrt(&self) -> Option<BigFloat> {
        if self.is_negative() {
            return None;
        }
        if self.is_zero() {
            return Some(self.clone());
        }
        let prec = self.prec;
        let g = prec + 10;
        let a = self.with_prec(g);
        // start from f64 with an even limb exponent
        let (v, e) = a.top_f64();
        let (v, e) = if e % 2 != 0 { (v * BASE as f64, e - 1) } else { (v, e) };
        let mut x = BigFloat::from_f64(v.sqrt(), g);
        x.exp += e / 2;
        let mut good = 15u32;
        while good < 2 * g {
            x = x.add(&a.div(&x)?).div_int(2);
            good *= 2;
        }
        Some(x.with_prec(prec))
    }

    pub fn cmp_value(&self, o: &BigFloat) -> Ordering {
        let d = self.sub(o);
        if d.is_zero() {
            Ordering::Equal
        } else if d.neg {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    }

    // ------------------------------------------------------------------ functions

    fn eps(prec: u32) -> BigFloat {
        BigFloat::parse(&format!("1e-{}", prec + 2), prec)
            .unwrap()
    }

    /// Σ terms until they drop below the precision; `next(term, n)` gives term n from term n−1.
    fn series(first: BigFloat, mut next: impl FnMut(&BigFloat, u32) -> BigFloat) -> BigFloat {
        let prec = first.prec;
        let eps = BigFloat::eps(prec);
        let mut sum = first.clone();
        let mut term = first;
        let mut n = 1;
        loop {
            term = next(&term, n);
            if term.abs().cmp_value(&eps.mul(&sum.abs().add(&BigFloat::from_int(1, prec)))) == Ordering::Less || n > 100_000 {
                break;
            }
            sum = sum.add(&term);
            n += 1;
        }
        sum
    }

    pub fn pi(prec: u32) -> BigFloat {
        if let Some(p) = PI_CACHE.with(|c| c.borrow().clone()).filter(|p| p.prec >= prec) {
            return p.with_prec(prec);
        }
        // Machin: π = 16 atan(1/5) − 4 atan(1/239)
        let g = prec + 10;
        let one = BigFloat::from_int(1, g);
        let a = BigFloat::atan_small(&one.div_int(5));
        let b = BigFloat::atan_small(&one.div_int(239));
        let p = a.mul_int(16).sub(&b.mul_int(4));
        PI_CACHE.with(|c| *c.borrow_mut() = Some(p.clone()));
        p.with_prec(prec)
    }

    /// atan by its Taylor series, for small |x|.
    fn atan_small(x: &BigFloat) -> BigFloat {
        let x2 = x.mul(x);
        let mut power = x.clone();
        BigFloat::series(x.clone(), |_, n| {
            power = power.mul(&x2).neg();
            power.div_int(2 * n + 1)
        })
    }

    pub fn atan(&self) -> BigFloat {
        let prec = self.prec;
        let g = prec + 10;
        let x = self.with_prec(g);
        let one = BigFloat::from_int(1, g);
        if x.abs().cmp_value(&one) == Ordering::Greater {
            // atan x = ±π/2 − atan(1/x)
            let half = BigFloat::pi(g).div_int(2);
            let r = x.recip().unwrap().atan();
            let v = if x.neg { half.neg().sub(&r) } else { half.sub(&r) };
            return v.with_prec(prec);
        }
        // two halvings: atan x = 2 atan(x / (1 + √(1 + x²)))
        let mut y = x;
        for _ in 0..2 {
            y = y.div(&one.add(&one.add(&y.mul(&y)).sqrt().unwrap())).unwrap();
        }
        BigFloat::atan_small(&y).mul_int(4).with_prec(prec)
    }

    pub fn exp(&self) -> BigFloat {
        let prec = self.prec;
        let mag = self.to_f64().abs();
        let k = if mag > 1e-3 { (mag / 1e-3).log2().ceil() as u32 } else { 0 };
        let g = prec + 10 + k / 3;
        let mut r = self.with_prec(g);
        for _ in 0..k {
            r = r.div_int(2);
        }
        let one = BigFloat::from_int(1, g);
        let mut s = BigFloat::series(one, |t, n| t.mul(&r).div_int(n));
        for _ in 0..k {
            s = s.mul(&s);
        }
        s.with_prec(prec)
    }

    pub fn log(&self) -> Option<BigFloat> {
        if self.is_negative() || self.is_zero() {
            return None;
        }
        let prec = self.prec;
        let g = prec + 10;
        let x = self.with_prec(g);
        let (v, e) = x.top_f64();
        let mut y = BigFloat::from_f64(v.ln() + e as f64 * (BASE as f64).ln(), g);
        // Halley: y ← y + 2(x − e^y)/(x + e^y)
        let mut good = 14u32;
        loop {
            let ey = y.exp();
            y = y.add(&x.sub(&ey).mul_int(2).div(&x.add(&ey))?);
            if good >= g {
                break;
            }
            good *= 3;
        }
        Some(y.with_prec(prec))
    }

    /// sin and cos together, after reducing the argument modulo 2π.
    pub fn sin_cos(&self) -> (BigFloat, BigFloat) {
        let prec = self.prec;
        let mag = self.to_f64().abs();
        let g = prec + 10 + (mag.max(1.0).log10() as u32);
        let x = self.with_prec(g);
        let two_pi = BigFloat::pi(g).mul_int(2);
        // the quotient from f64 is only near the true one for large arguments (1e20 / 2π is
        // off by thousands), so reduce again until |r| ≤ π
        let mut r = x;
        for _ in 0..8 {
            let k = (r.to_f64() / two_pi.to_f64()).round();
            if k == 0.0 {
                break;
            }
            r = r.sub(&two_pi.mul(&BigFloat::from_f64(k, g)));
        }
        let r2 = r.mul(&r);
        let s = BigFloat::series(r.clone(), |t, n| t.mul(&r2).neg().div_int(2 * n * (2 * n + 1)));
        let c = BigFloat::series(BigFloat::from_int(1, g), |t, n| t.mul(&r2).neg().div_int((2 * n - 1) * 2 * n));
        (s.with_prec(prec), c.with_prec(prec))
    }

    pub fn erf(&self) -> BigFloat {
        let prec = self.prec;
        let x = self.to_f64().abs();
        if x * x > prec as f64 * std::f64::consts::LN_10 + 10.0 {
            let one = BigFloat::from_int(1, prec);
            return if self.neg { one.neg() } else { one };
        }
        // erf x = 2/√π e^(−x²) Σ 2ⁿ x^(2n+1) / (1·3·…·(2n+1)), all terms positive
        let g = prec + 10 + (x * x / std::f64::consts::LN_10) as u32;
        let a = self.with_prec(g).abs();
        let a2 = a.mul(&a).mul_int(2);
        let s = BigFloat::series(a.clone(), |t, n| t.mul(&a2).div_int(2 * n + 1));
        let r = s.mul(&a.mul(&a).neg().exp()).mul_int(2).div(&BigFloat::pi(g).sqrt().unwrap()).unwrap();
        (if self.neg { r.neg() } else { r }).with_prec(prec)
    }

    /// `self^p` for a positive base, or an integer `p`.
    pub fn pow(&self, p: &BigFloat) -> Option<BigFloat> {
        let pf = p.to_f64();
        if pf.fract() == 0.0 && pf.abs() < 1e15 {
            return self.powi(pf as i64);
        }
        if self.is_negative() {
            return None;
        }
        if self.is_zero() {
            return (pf > 0.0).then(|| BigFloat::zero(self.prec));
        }
        Some(p.with_prec(self.work(p)).mul(&self.log()?).exp())
    }
}

impl fmt::Display for BigFloat {
    /// Fixed notation for moderate exponents, `d.ddde±n` otherwise; trailing zeros dropped.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return write!(f, "0.0");
        }
        let r = self.clone().round_to(self.prec);
        let (d, e) = r.decimal();
        let d = d.trim_end_matches('0');
        let e = e + (r.decimal().0.len() - d.len()) as i64; // exponent of the last kept digit
        let n = d.len() as i64;
        let lead = e + n - 1; // decimal exponent of the leading digit
        let sign = if r.neg { "-" } else { "" };
        if (-6..r.prec as i64 + 1).contains(&lead) {
            let s = if e >= 0 {
                format!("{d}{}.0", "0".repeat(e as usize))
            } else if lead >= 0 {
                let k = (lead + 1) as usize;
                format!("{}.{}", &d[..k], &d[k..])
            } else {
                format!("0.{}{d}", "0".repeat((-lead - 1) as usize))
            };
            write!(f, "{sign}{s}")
        } else {
            let frac = if n > 1 { &d[1..] } else { "0" };
            write!(f, "{sign}{}.{frac}e{}{}", &d[..1], if lead < 0 { "-" } else { "+" }, lead.abs())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_of_constants() {
        let p = BigFloat::pi(50);
        assert_eq!(p.to_string(), "3.1415926535897932384626433832795028841971693993751");
        let one = BigFloat::from_int(1, 40);
        assert_eq!(one.exp().to_string(), "2.718281828459045235360287471352662497757");
        assert_eq!(BigFloat::from_int(2, 40).sqrt().unwrap().to_string(), "1.41421356237309504880168872420969807857");
        assert_eq!(BigFloat::from_int(2, 30).log().unwrap().to_string(), "0.693147180559945309417232121458");
        assert_eq!(one.div_int(3).to_string(), "0.3333333333333333333333333333333333333333");
        let (s, c) = BigFloat::from_int(1, 30).sin_cos();
        assert_eq!(s.to_string(), "0.84147098480789650665250232163");
        assert_eq!(c.to_string(), "0.540302305868139717400936607443");
        assert_eq!(BigFloat::from_int(1, 30).atan().mul_int(4).to_string(), BigFloat::pi(30).to_string());
        assert_eq!(BigFloat::from_int(1, 25).erf().to_string(), "0.8427007929497148693412206");
        assert_eq!(BigFloat::parse("0.1", 20).unwrap().mul_int(3).to_string(), "0.3");
        assert_eq!(BigFloat::from_int(10, 20).powi(30).unwrap().to_string(), "1.0e+30");
        assert_eq!(BigFloat::from_int(4, 20).powi(-1).unwrap().to_string(), "0.25");
        assert!((BigFloat::pi(30).to_f64() - std::f64::consts::PI).abs() < 1e-15);
    }
}
