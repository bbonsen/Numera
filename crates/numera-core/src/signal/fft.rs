//! Fast Fourier transforms of any length.
//!
//! Lengths whose prime factors are all small use a recursive mixed-radix Cooley–Tukey
//! transform (radix 2 butterflies, a direct DFT for the other factors). A length with a
//! prime factor above [`MAX_RADIX`] goes through Bluestein's chirp-z algorithm, which
//! turns it into a convolution done with power-of-two transforms, so every length costs
//! O(n log n).

use super::{arg, dim_arg, first_dim, is_default, resize, scale, CMat, ZERO};
use crate::complex::parts;
use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::f64::consts::PI;

/// Largest prime factor done by a direct DFT inside the mixed-radix transform.
const MAX_RADIX: usize = 61;

/// The discrete Fourier transform `X[k] = Σ x[j] e^{∓2πi jk/n}` (minus for the forward
/// transform). The inverse is not scaled by 1/n.
pub fn transform(x: &[C], inverse: bool) -> Vec<C> {
    let n = x.len();
    if n <= 1 {
        return x.to_vec();
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let factors = factorize(n);
    if factors.last().is_some_and(|&p| p > MAX_RADIX) {
        return bluestein(x, sign);
    }
    let tw: Vec<C> = (0..n).map(|j| cis(sign * 2.0 * PI * j as f64 / n as f64)).collect();
    let mut out = vec![ZERO; n];
    cooley_tukey(x, 1, n, &factors, &tw, &mut out);
    out
}

/// The inverse transform, scaled by 1/n.
pub fn inverse(x: &[C]) -> Vec<C> {
    let k = 1.0 / x.len().max(1) as f64;
    transform(x, true).into_iter().map(|z| scale(z, k)).collect()
}

fn cis(t: f64) -> C {
    C::new(t.cos(), t.sin())
}

/// Prime factors in ascending order.
fn factorize(mut n: usize) -> Vec<usize> {
    let mut f = Vec::new();
    let mut p = 2;
    while p * p <= n {
        while n.is_multiple_of(p) {
            f.push(p);
            n /= p;
        }
        p += 1;
    }
    if n > 1 {
        f.push(n);
    }
    f
}

/// Decimation in time: `x[i * stride]` for `i < n` into `out[..n]`. `tw` holds the
/// twiddle factors of the full length.
fn cooley_tukey(x: &[C], stride: usize, n: usize, factors: &[usize], tw: &[C], out: &mut [C]) {
    if n == 1 {
        out[0] = x[0];
        return;
    }
    let p = factors[0];
    let m = n / p;
    for q in 0..p {
        cooley_tukey(&x[q * stride..], stride * p, m, &factors[1..], tw, &mut out[q * m..(q + 1) * m]);
    }
    let big = tw.len();
    let (s, sp) = (big / n, big / p);
    let mut t = vec![ZERO; p];
    let mut y = vec![ZERO; p];
    for k in 0..m {
        for (q, tq) in t.iter_mut().enumerate() {
            *tq = out[q * m + k] * tw[q * k * s];
        }
        if p == 2 {
            y[0] = t[0] + t[1];
            y[1] = t[0] - t[1];
        } else {
            for (r, yr) in y.iter_mut().enumerate() {
                *yr = t.iter().enumerate().fold(ZERO, |acc, (q, &tq)| acc + tq * tw[(q * r % p) * sp]);
            }
        }
        for (r, &yr) in y.iter().enumerate() {
            out[k + r * m] = yr;
        }
    }
}

/// Bluestein: `jk = (j² + k² − (k−j)²)/2` makes the DFT a convolution with a chirp.
fn bluestein(x: &[C], sign: f64) -> Vec<C> {
    let n = x.len();
    let m = (2 * n - 1).next_power_of_two();
    let chirp: Vec<C> = (0..n)
        .map(|j| {
            // j² mod 2n keeps the angle small and exact
            let j2 = ((j as u128 * j as u128) % (2 * n as u128)) as f64;
            cis(sign * PI * j2 / n as f64)
        })
        .collect();
    let mut a = vec![ZERO; m];
    let mut b = vec![ZERO; m];
    for j in 0..n {
        a[j] = x[j] * chirp[j];
        b[j] = chirp[j].conj();
        if j > 0 {
            b[m - j] = chirp[j].conj();
        }
    }
    let (fa, fb) = (transform(&a, false), transform(&b, false));
    let prod: Vec<C> = fa.iter().zip(&fb).map(|(&p, &q)| p * q).collect();
    let conv = inverse(&prod);
    (0..n).map(|k| conv[k] * chirp[k]).collect()
}

/// True if `x[k] = conj(x[n−k])` (up to rounding): the inverse transform is then real.
fn conj_symmetric(x: &[C]) -> bool {
    let n = x.len();
    let big = x.iter().fold(0.0f64, |m, z| m.max(z.abs()));
    let tol = 64.0 * f64::EPSILON * big;
    (0..n).all(|k| {
        let o = x[(n - k) % n];
        (x[k].re - o.re).abs() <= tol && (x[k].im + o.im).abs() <= tol
    })
}

/// `fft(x)`, `fft(x, n)`, `fft(x, n, dim)` and the inverse.
fn fft_call(a: &[Value], inv: bool) -> Result<Value> {
    let name = if inv { "ifft" } else { "fft" };
    let mut a = a.to_vec();
    let mut symmetric = None;
    if let Some(s) = a.last().and_then(Value::text) {
        symmetric = Some(match s.to_lowercase().as_str() {
            "symmetric" if inv => true,
            "nonsymmetric" if inv => false,
            other => return Err(Error::msg(format!("{name}: unknown option \"{other}\"")).hint(if inv { "the options are \"symmetric\" and \"nonsymmetric\"" } else { "fft takes no text options" })),
        });
        a.pop();
    }
    crate::arity::at_most(name, 3, a.len())?;
    let x = CMat::from_value(arg(&a, 0)?)?;
    let dim = match a.get(2) {
        Some(d) => dim_arg(d)?,
        None => first_dim(x.rows, x.cols),
    };
    let (_, len) = x.lanes(dim);
    let n = if is_default(a.get(1)) { len } else { super::count(&a[1], "the transform length n")? };
    if x.data.is_empty() && n == len {
        return Ok(x.into_value());
    }
    let mut real_out = symmetric.unwrap_or(false);
    let auto = symmetric.is_none() && inv;
    let mut all_sym = true;
    let out = x.map_lanes(dim, |lane| {
        let lane = resize(lane, n);
        if inv {
            if auto && all_sym && !conj_symmetric(&lane) {
                all_sym = false;
            }
            Ok(inverse(&lane))
        } else {
            Ok(transform(&lane, false))
        }
    })?;
    if auto && all_sym {
        real_out = true;
    }
    let mut out = out;
    if real_out {
        out.data.iter_mut().for_each(|z| z.im = 0.0);
    }
    Ok(out.into_value())
}

/// `fft2(X)`, `fft2(X, m, n)` and the inverse.
fn fft2_call(a: &[Value], inv: bool) -> Result<Value> {
    let name = if inv { "ifft2" } else { "fft2" };
    let mut a = a.to_vec();
    let mut opt = None;
    if a.last().and_then(Value::text).is_some() {
        opt = a.pop();
    }
    crate::arity::at_most(name, 3, a.len())?;
    let x = arg(&a, 0)?.clone();
    let (rows, cols) = x.size();
    let (m, n) = match (a.get(1), a.get(2)) {
        (None, _) => (rows, cols),
        (Some(m), Some(n)) => (super::count(m, "m")?, super::count(n, "n")?),
        (Some(_), None) => return Err(Error::msg(format!("{name}(X, m, n) needs both sizes"))),
    };
    let mut first = vec![x, Value::scalar(m as f64), Value::scalar(1.0)];
    let mut second = vec![Value::Num(Matrix::empty()), Value::scalar(n as f64), Value::scalar(2.0)];
    if let Some(o) = opt {
        first.push(o.clone());
        second.push(o);
    }
    let y = fft_call(&first, inv)?;
    second[0] = y;
    fft_call(&second, inv)
}

/// Circularly shift a matrix by `k` along `dim`.
fn circshift(m: &Matrix, dim: usize, k: usize) -> Matrix {
    let mut out = m.clone();
    let (r, c) = (m.rows, m.cols);
    for j in 0..c {
        for i in 0..r {
            let (ti, tj) = if dim == 1 { ((i + k) % r, j) } else { (i, (j + k) % c) };
            out.data[tj * r + ti] = m.data[j * r + i];
        }
    }
    out
}

fn shift_call(a: &[Value], inv: bool) -> Result<Value> {
    let x = arg(a, 0)?;
    let (rows, cols) = x.size();
    let dims: Vec<usize> = match a.get(1) {
        Some(d) => vec![dim_arg(d)?],
        None => vec![1, 2],
    };
    let shift = |m: &Matrix| {
        let mut m = m.clone();
        for &d in &dims {
            let n = if d == 1 { rows } else { cols };
            if n > 0 {
                let k = if inv { n.div_ceil(2) } else { n / 2 };
                m = circshift(&m, d, k);
            }
        }
        m
    };
    Ok(match x {
        Value::Bool(m) => Value::Bool(shift(m)),
        v => {
            let (re, im) = parts(v)?;
            crate::complex::complex_val(shift(&re), shift(&im))
        }
    })
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "fft",
        "fft(x) — discrete Fourier transform, any length (fast for every length).\n  fft(x, n) pads with zeros or truncates to n points; fft(x, n, dim) works along dimension dim\n  (default: columns of a matrix, or along a vector).",
        |_, a, _| Ok(vec![fft_call(&a, false)?]),
    );
    it.register(
        "ifft",
        "ifft(X) — inverse discrete Fourier transform; real when X is conjugate symmetric.\n  ifft(X, n), ifft(X, n, dim) as for fft; ifft(..., \"symmetric\") always returns a real result.",
        |_, a, _| Ok(vec![fft_call(&a, true)?]),
    );
    it.register("fft2", "fft2(X) — two-dimensional Fourier transform; fft2(X, m, n) pads or truncates to m×n first", |_, a, _| Ok(vec![fft2_call(&a, false)?]));
    it.register("ifft2", "ifft2(X) — inverse two-dimensional Fourier transform; ifft2(X, m, n), ifft2(..., \"symmetric\")", |_, a, _| Ok(vec![fft2_call(&a, true)?]));
    it.register(
        "fftshift",
        "fftshift(X) — move the zero-frequency term to the middle (swap halves along each dimension);\n  fftshift(X, dim) along one dimension only",
        |_, a, _| Ok(vec![shift_call(&a, false)?]),
    );
    it.register("ifftshift", "ifftshift(X) — undo fftshift (differs from fftshift for odd lengths); ifftshift(X, dim)", |_, a, _| Ok(vec![shift_call(&a, true)?]));
    it.register("nextpow2", "nextpow2(n) — smallest p with 2^p >= |n| (element-wise); nextpow2(0) is 0", |_, a, _| {
        let m = arg(&a, 0)?.to_matrix()?;
        Ok(vec![Value::Num(m.map(nextpow2))])
    });
}

pub(crate) fn nextpow2(x: f64) -> f64 {
    let x = x.abs();
    if x == 0.0 {
        return 0.0;
    }
    if !x.is_finite() {
        return x;
    }
    let mut p = x.log2().ceil();
    // guard against log2 rounding just above or below a power of two
    if 2f64.powf(p - 1.0) >= x {
        p -= 1.0;
    } else if 2f64.powf(p) < x {
        p += 1.0;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dft(x: &[C]) -> Vec<C> {
        let n = x.len();
        (0..n)
            .map(|k| x.iter().enumerate().fold(ZERO, |acc, (j, &v)| acc + v * cis(-2.0 * PI * ((j * k) % n) as f64 / n as f64)))
            .collect()
    }

    #[test]
    fn matches_direct_dft_for_many_lengths() {
        for n in [1usize, 2, 3, 4, 5, 6, 7, 8, 12, 15, 16, 17, 30, 64, 67, 97, 100, 127, 128, 131, 210, 251, 360, 1000, 1021] {
            let x: Vec<C> = (0..n).map(|j| C::new((j as f64 * 0.37).sin() + 0.1 * j as f64, (j as f64 * 1.3).cos())).collect();
            let (a, b) = (transform(&x, false), dft(&x));
            let err = a.iter().zip(&b).fold(0.0f64, |m, (p, q)| m.max((*p - *q).abs()));
            assert!(err < 1e-9 * n as f64, "n = {n}: error {err}");
            let back = inverse(&a);
            let err = back.iter().zip(&x).fold(0.0f64, |m, (p, q)| m.max((*p - *q).abs()));
            assert!(err < 1e-12 * n as f64, "n = {n}: round trip error {err}");
        }
    }

    #[test]
    fn nextpow2_values() {
        assert_eq!(nextpow2(1.0), 0.0);
        assert_eq!(nextpow2(1024.0), 10.0);
        assert_eq!(nextpow2(1025.0), 11.0);
        assert_eq!(nextpow2(-5.0), 3.0);
        assert_eq!(nextpow2(0.3), -1.0);
    }
}
