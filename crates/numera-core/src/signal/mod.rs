//! Signal processing: FFTs, filtering, filter design and spectral estimates.
//!
//! - [`fft`]: `fft`/`ifft` of any length (mixed radix, Bluestein for large prime factors),
//!   `fft2`/`ifft2`, `fftshift`/`ifftshift`, `nextpow2`.
//! - [`filter`]: `filter` (direct form II transposed), `filtfilt`, `conv`, `deconv`, `xcorr`.
//! - [`design`]: `butter`, `cheby1`, `cheby2`, `ellip`, `bilinear`, `fir1`, `freqz`, `freqs`.
//! - [`spectral`]: windows, `periodogram`, `pwelch`, `spectrogram`.
//!
//! Complex arithmetic uses the control toolbox's [`C`](crate::control::poly::C).

pub mod design;
pub mod fft;
pub mod filter;
pub mod spectral;

use crate::complex::complex_val;
use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub fn register(it: &mut Interpreter) {
    fft::register(it);
    filter::register(it);
    design::register(it);
    spectral::register(it);
}

pub(crate) const ZERO: C = C::new(0.0, 0.0);

pub(crate) fn scale(z: C, k: f64) -> C {
    C::new(z.re * k, z.im * k)
}

pub(crate) fn csqrt(z: C) -> C {
    let r = z.abs();
    if r == 0.0 {
        return ZERO;
    }
    let re = ((r + z.re) / 2.0).max(0.0).sqrt();
    let im = ((r - z.re) / 2.0).max(0.0).sqrt();
    C::new(re, if z.im < 0.0 { -im } else { im })
}

pub(crate) fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

/// True for `[]` (an argument left at its default).
pub(crate) fn is_default(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Num(m)) => m.is_empty(),
        _ => false,
    }
}

/// A real vector argument.
pub(crate) fn real_vec(v: &Value, what: &str) -> Result<Vec<f64>> {
    match v {
        Value::Complex(_) => Err(Error::msg(format!("{what} must be real"))),
        v => {
            let m = v.to_matrix()?;
            if !m.is_vector() && !m.is_empty() {
                return Err(Error::msg(format!("{what} must be a vector, got a {}×{} matrix", m.rows, m.cols)));
            }
            Ok(m.data.to_vec())
        }
    }
}

/// A positive whole number argument.
pub(crate) fn count(v: &Value, what: &str) -> Result<usize> {
    let x = v.as_scalar()?;
    if x < 0.0 || x.fract() != 0.0 || !x.is_finite() {
        return Err(Error::msg(format!("{what} must be a non-negative whole number, got {x}")));
    }
    // a count is the length of something made (a window, a transform, a segment)
    crate::alloc::numel(&[x.min(1e19) as usize]).map_err(|e| Error { message: format!("{what} is too large: {}", e.message), ..e })?;
    Ok(x as usize)
}

/// Split trailing text options (lower-cased) from the numeric arguments.
pub(crate) fn split_opts(a: &[Value]) -> (Vec<Value>, Vec<String>) {
    let mut nums = Vec::new();
    let mut opts = Vec::new();
    for v in a {
        match v.text() {
            Some(s) => opts.push(s.to_lowercase()),
            None => nums.push(v.clone()),
        }
    }
    (nums, opts)
}

pub(crate) fn col(v: Vec<f64>) -> Value {
    Value::Num(Matrix::col_vec(v))
}
pub(crate) fn row(v: Vec<f64>) -> Value {
    Value::Num(Matrix::row_vec(v))
}

/// A complex matrix, column-major.
#[derive(Clone, Debug)]
pub(crate) struct CMat {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<C>,
}

impl CMat {
    pub fn from_value(v: &Value) -> Result<CMat> {
        let (re, im) = crate::complex::parts(v)?;
        Ok(CMat { rows: re.rows, cols: re.cols, data: re.data.iter().zip(&im.data).map(|(&r, &i)| C::new(r, i)).collect() })
    }
    pub fn from_c(rows: usize, cols: usize, data: Vec<C>) -> CMat {
        CMat { rows, cols, data }
    }
    pub fn is_real(&self) -> bool {
        self.data.iter().all(|z| z.im == 0.0)
    }
    pub fn into_value(self) -> Value {
        let re = Matrix::new(self.rows, self.cols, self.data.iter().map(|z| z.re).collect());
        let im = Matrix::new(self.rows, self.cols, self.data.iter().map(|z| z.im).collect());
        complex_val(re, im)
    }
    /// Number of lanes along `dim` (1 = columns, 2 = rows) and their length.
    pub fn lanes(&self, dim: usize) -> (usize, usize) {
        if dim == 1 { (self.cols, self.rows) } else { (self.rows, self.cols) }
    }
    pub fn lane(&self, dim: usize, l: usize) -> Vec<C> {
        if dim == 1 {
            self.data[l * self.rows..(l + 1) * self.rows].to_vec()
        } else {
            (0..self.cols).map(|c| self.data[c * self.rows + l]).collect()
        }
    }
    /// Replace every lane along `dim` with `f(lane)`; all results must share one length.
    pub fn map_lanes(&self, dim: usize, mut f: impl FnMut(Vec<C>) -> Result<Vec<C>>) -> Result<CMat> {
        let (n, _) = self.lanes(dim);
        let outs: Vec<Vec<C>> = (0..n).map(|l| f(self.lane(dim, l))).collect::<Result<_>>()?;
        let m = outs.first().map_or(if dim == 1 { self.rows } else { self.cols }, Vec::len);
        Ok(if dim == 1 {
            CMat::from_c(m, n, outs.into_iter().flatten().collect())
        } else {
            let mut data = vec![ZERO; m * n];
            for (r, lane) in outs.iter().enumerate() {
                for (c, z) in lane.iter().enumerate() {
                    data[c * n + r] = *z;
                }
            }
            CMat::from_c(n, m, data)
        })
    }
}

/// MATLAB's default dimension: the first one whose size is not 1.
pub(crate) fn first_dim(rows: usize, cols: usize) -> usize {
    if rows == 1 && cols != 1 { 2 } else { 1 }
}

pub(crate) fn dim_arg(v: &Value) -> Result<usize> {
    let d = v.as_scalar()?;
    if d == 1.0 || d == 2.0 {
        Ok(d as usize)
    } else if d >= 3.0 && d.fract() == 0.0 {
        Err(Error::msg("arrays with more than two dimensions are not supported yet"))
    } else {
        Err(Error::msg(format!("dimension must be 1 or 2, got {d}")))
    }
}

/// Pad with zeros or truncate to length `n`.
pub(crate) fn resize(mut v: Vec<C>, n: usize) -> Vec<C> {
    v.resize(n, ZERO);
    v
}

/// The monic polynomial (highest power first) with these complex roots.
pub(crate) fn cpoly(roots: &[C]) -> Vec<C> {
    let mut p = vec![C::new(1.0, 0.0)];
    for &r in roots {
        let mut q = vec![ZERO; p.len() + 1];
        for (i, &c) in p.iter().enumerate() {
            q[i] = q[i] + c;
            q[i + 1] = q[i + 1] - c * r;
        }
        p = q;
    }
    p
}
