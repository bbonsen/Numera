//! Complex numbers and real polynomials (coefficients highest power first),
//! the small toolkit the control functions are built on.

use crate::error::Result;
use crate::matrix::Matrix;
use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct C {
    pub re: f64,
    pub im: f64,
}

impl C {
    pub const fn new(re: f64, im: f64) -> C {
        C { re, im }
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    pub fn exp(self) -> C {
        let m = self.re.exp();
        C::new(m * self.im.cos(), m * self.im.sin())
    }
    pub fn ln(self) -> C {
        C::new(self.abs().ln(), self.arg())
    }
    pub fn conj(self) -> C {
        C::new(self.re, -self.im)
    }
}
impl From<(f64, f64)> for C {
    fn from((re, im): (f64, f64)) -> C {
        C { re, im }
    }
}
impl Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C::new(self.re + o.re, self.im + o.im)
    }
}
impl Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        C::new(self.re - o.re, self.im - o.im)
    }
}
impl Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}
impl Div for C {
    type Output = C;
    fn div(self, o: C) -> C {
        let d = o.re * o.re + o.im * o.im;
        C::new((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
    }
}
impl Neg for C {
    type Output = C;
    fn neg(self) -> C {
        C::new(-self.re, -self.im)
    }
}

/// Horner evaluation of a real polynomial at a complex point.
pub fn polyval(p: &[f64], z: C) -> C {
    p.iter().fold(C::new(0.0, 0.0), |acc, &c| acc * z + C::new(c, 0.0))
}

pub fn mul(p: &[f64], q: &[f64]) -> Vec<f64> {
    if p.is_empty() || q.is_empty() {
        return vec![0.0];
    }
    let mut out = vec![0.0; p.len() + q.len() - 1];
    for (i, a) in p.iter().enumerate() {
        for (j, b) in q.iter().enumerate() {
            out[i + j] += a * b;
        }
    }
    out
}

/// p + q, aligned at the constant term.
pub fn add(p: &[f64], q: &[f64]) -> Vec<f64> {
    let n = p.len().max(q.len());
    let mut out = vec![0.0; n];
    for (i, v) in p.iter().enumerate() {
        out[n - p.len() + i] += v;
    }
    for (i, v) in q.iter().enumerate() {
        out[n - q.len() + i] += v;
    }
    out
}

pub fn scale(p: &[f64], k: f64) -> Vec<f64> {
    p.iter().map(|v| v * k).collect()
}

/// Drop exact leading zeros (keeps at least one coefficient).
pub fn trim(p: &[f64]) -> Vec<f64> {
    let v: Vec<f64> = p.iter().copied().skip_while(|&c| c == 0.0).collect();
    if v.is_empty() { vec![0.0] } else { v }
}

/// Drop leading coefficients that are round-off relative to `scale`.
pub fn trim_tol(p: &[f64], scale: f64) -> Vec<f64> {
    let tol = 1e-10 * scale.max(f64::MIN_POSITIVE);
    let v: Vec<f64> = p.iter().copied().skip_while(|&c| c.abs() <= tol).collect();
    if v.is_empty() { vec![0.0] } else { v }
}

pub fn degree(p: &[f64]) -> usize {
    trim(p).len() - 1
}

pub fn is_zero(p: &[f64]) -> bool {
    p.iter().all(|&c| c == 0.0)
}

/// Roots of a polynomial (companion-matrix eigenvalues), as (re, im) pairs.
pub fn roots(p: &[f64]) -> Result<Vec<(f64, f64)>> {
    let p = trim(p);
    let nz = p.iter().rev().take_while(|&&c| c == 0.0).count();
    if nz == p.len() {
        return Ok(Vec::new());
    }
    let core = &p[..p.len() - nz];
    let n = core.len() - 1;
    let mut vals = Vec::new();
    if n > 0 {
        let mut comp = Matrix::zeros(n, n);
        for j in 0..n {
            comp.set(0, j, -core[j + 1] / core[0]);
        }
        for i in 1..n {
            comp.set(i, i - 1, 1.0);
        }
        vals = comp.eigenvalues()?;
    }
    vals.extend(std::iter::repeat_n((0.0, 0.0), nz));
    Ok(clean(vals))
}

/// Snap tiny imaginary parts to zero and order conjugate pairs (+ first).
pub fn clean(mut v: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    for r in v.iter_mut() {
        if r.1.abs() <= 1e-10 * r.0.abs().max(1.0) {
            r.1 = 0.0;
        }
    }
    v
}

pub fn all_real(v: &[(f64, f64)]) -> bool {
    v.iter().all(|r| r.1 == 0.0 || r.1.abs() <= 1e-10 * r.0.abs().max(1.0))
}

/// Real monic polynomial with the given roots; complex roots must come in
/// conjugate pairs (only the member with positive imaginary part is used).
pub fn from_roots(roots: &[(f64, f64)]) -> Vec<f64> {
    let mut p = vec![1.0];
    for &(re, im) in roots {
        if im.abs() <= 1e-10 * re.abs().max(1.0) {
            p = mul(&p, &[1.0, -re]);
        } else if im > 0.0 {
            p = mul(&p, &[1.0, -2.0 * re, re * re + im * im]);
        }
    }
    p
}

/// Check that complex values come in conjugate pairs.
pub fn conjugate_pairs(v: &[(f64, f64)]) -> bool {
    let tol = |a: f64| 1e-8 * a.abs().max(1.0);
    let pos = v.iter().filter(|r| r.1 > tol(r.0)).count();
    let neg = v.iter().filter(|r| r.1 < -tol(r.0)).count();
    pos == neg
        && v.iter()
            .filter(|r| r.1 > tol(r.0))
            .all(|r| v.iter().any(|q| (q.0 - r.0).abs() <= tol(r.0) && (q.1 + r.1).abs() <= tol(r.1)))
}

/// Evaluate p(A) for a square matrix (Horner).
pub fn polyvalm(p: &[f64], a: &Matrix) -> Result<Matrix> {
    let n = a.rows;
    let mut r = Matrix::zeros(n, n);
    for &c in p {
        r = r.matmul(a)?;
        for i in 0..n {
            r.set(i, i, r.get(i, i) + c);
        }
    }
    Ok(r)
}
