//! Filtering and convolution: `filter`, `filtfilt`, `conv`, `deconv`, `xcorr`.

use super::{arg, dim_arg, first_dim, is_default, real_vec, split_opts, CMat, ZERO};
use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

/// `b` and `a` padded to one length and divided by `a[0]`.
pub(crate) fn normalize(b: &[f64], a: &[f64]) -> Result<(Vec<f64>, Vec<f64>)> {
    if b.is_empty() || a.is_empty() {
        return Err(Error::msg("the filter coefficients b and a must not be empty"));
    }
    let a0 = a[0];
    if a0 == 0.0 {
        return Err(Error::msg("the first denominator coefficient a(1) must not be zero"));
    }
    let n = a.len().max(b.len());
    let mut bb: Vec<f64> = b.iter().map(|v| v / a0).collect();
    let mut aa: Vec<f64> = a.iter().map(|v| v / a0).collect();
    bb.resize(n, 0.0);
    aa.resize(n, 0.0);
    Ok((bb, aa))
}

/// Direct form II transposed with state `z` (length n − 1), updated in place.
pub(crate) fn df2t(b: &[f64], a: &[f64], x: &[f64], z: &mut [f64]) -> Vec<f64> {
    let n = b.len();
    x.iter()
        .map(|&xi| {
            let y = b[0] * xi + z.first().copied().unwrap_or(0.0);
            for i in 0..n.saturating_sub(1) {
                let next = if i + 1 < n - 1 { z[i + 1] } else { 0.0 };
                z[i] = b[i + 1] * xi + next - a[i + 1] * y;
            }
            y
        })
        .collect()
}

/// `y = filter(b, a, x, zi, dim)` with final conditions.
fn filter(a: &[Value]) -> Result<(Value, Value)> {
    let b = real_vec(arg(a, 0)?, "b")?;
    let den = real_vec(arg(a, 1)?, "a")?;
    let (b, den) = normalize(&b, &den)?;
    let x = CMat::from_value(arg(a, 2)?)?;
    let dim = match a.get(4) {
        Some(d) => dim_arg(d)?,
        None => first_dim(x.rows, x.cols),
    };
    let (lanes, _) = x.lanes(dim);
    let ns = b.len() - 1;
    let zi = if is_default(a.get(3)) { None } else { Some(CMat::from_value(&a[3])?) };
    if let Some(z) = &zi {
        if z.data.len() != ns && (z.rows, z.cols) != (ns, lanes) {
            return Err(Error::msg(format!(
                "the initial conditions zi must have max(length(a), length(b)) - 1 = {ns} rows and one column per signal, got {}×{}",
                z.rows, z.cols
            )));
        }
    }
    let mut y = x.clone();
    let mut zf = vec![ZERO; ns * lanes];
    for l in 0..lanes {
        let lane = x.lane(dim, l);
        let init: Vec<C> = match &zi {
            None => vec![ZERO; ns],
            Some(z) if z.data.len() == ns => z.data.clone(),
            Some(z) => z.data[l * ns..(l + 1) * ns].to_vec(),
        };
        let mut zr: Vec<f64> = init.iter().map(|c| c.re).collect();
        let mut zim: Vec<f64> = init.iter().map(|c| c.im).collect();
        let yr = df2t(&b, &den, &lane.iter().map(|c| c.re).collect::<Vec<_>>(), &mut zr);
        let yi = df2t(&b, &den, &lane.iter().map(|c| c.im).collect::<Vec<_>>(), &mut zim);
        set_lane(&mut y, dim, l, yr.iter().zip(&yi).map(|(&r, &i)| C::new(r, i)));
        for k in 0..ns {
            zf[l * ns + k] = C::new(zr[k], zim[k]);
        }
    }
    Ok((y.into_value(), CMat::from_c(ns, lanes, zf).into_value()))
}

pub(crate) fn set_lane(m: &mut CMat, dim: usize, l: usize, v: impl Iterator<Item = C>) {
    let rows = m.rows;
    for (k, z) in v.enumerate() {
        let i = if dim == 1 { l * rows + k } else { k * rows + l };
        m.data[i] = z;
    }
}

/// Steady-state initial conditions of `filter` for a unit step (as scipy's `lfilter_zi`).
fn steady_state(b: &[f64], a: &[f64]) -> Result<Vec<f64>> {
    let n = b.len() - 1;
    if n == 0 {
        return Ok(Vec::new());
    }
    let mut m = Matrix::eye(n, n);
    let mut rhs = Matrix::zeros(n, 1);
    for i in 0..n {
        m.set(i, 0, m.get(i, 0) + a[i + 1]);
        if i + 1 < n {
            m.set(i, i + 1, m.get(i, i + 1) - 1.0);
        }
        rhs.set(i, 0, b[i + 1] - a[i + 1] * b[0]);
    }
    Ok(m.solve(&rhs)?.data)
}

/// Zero-phase filtering of one real signal: reflected ends, steady-state start, forward
/// then backward.
pub(crate) fn filtfilt_real(b: &[f64], a: &[f64], x: &[f64]) -> Result<Vec<f64>> {
    let ns = b.len() - 1;
    let nfact = 3 * ns;
    if x.len() <= nfact {
        return Err(Error::msg(format!(
            "filtfilt needs more than 3 × the filter order = {nfact} samples, got {}",
            x.len()
        )));
    }
    let zi = steady_state(b, a)?;
    let n = x.len();
    let mut ext = Vec::with_capacity(n + 2 * nfact);
    ext.extend((1..=nfact).rev().map(|i| 2.0 * x[0] - x[i]));
    ext.extend_from_slice(x);
    ext.extend((1..=nfact).map(|i| 2.0 * x[n - 1] - x[n - 1 - i]));
    let mut z: Vec<f64> = zi.iter().map(|v| v * ext[0]).collect();
    let mut y = df2t(b, a, &ext, &mut z);
    y.reverse();
    let mut z: Vec<f64> = zi.iter().map(|v| v * y[0]).collect();
    let mut y = df2t(b, a, &y, &mut z);
    y.reverse();
    Ok(y[nfact..nfact + n].to_vec())
}

fn filtfilt(a: &[Value]) -> Result<Value> {
    let b = real_vec(arg(a, 0)?, "b")?;
    let den = real_vec(arg(a, 1)?, "a")?;
    let (b, den) = normalize(&b, &den)?;
    let x = CMat::from_value(arg(a, 2)?)?;
    let dim = first_dim(x.rows, x.cols);
    let real = x.is_real();
    let y = x.map_lanes(dim, |lane| {
        let re = filtfilt_real(&b, &den, &lane.iter().map(|c| c.re).collect::<Vec<_>>())?;
        let im = if real { vec![0.0; re.len()] } else { filtfilt_real(&b, &den, &lane.iter().map(|c| c.im).collect::<Vec<_>>())? };
        Ok(re.into_iter().zip(im).map(|(r, i)| C::new(r, i)).collect())
    })?;
    Ok(y.into_value())
}

fn vector(v: &Value, what: &str) -> Result<CMat> {
    let m = CMat::from_value(v)?;
    if m.rows != 1 && m.cols != 1 && !m.data.is_empty() {
        return Err(Error::msg(format!("{what} must be a vector, got a {}×{} matrix", m.rows, m.cols)));
    }
    Ok(m)
}

fn is_col(m: &CMat) -> bool {
    m.cols == 1 && m.rows > 1
}

fn full_conv(x: &[C], y: &[C]) -> Vec<C> {
    if x.is_empty() || y.is_empty() {
        return Vec::new();
    }
    let mut out = vec![ZERO; x.len() + y.len() - 1];
    for (i, &p) in x.iter().enumerate() {
        for (j, &q) in y.iter().enumerate() {
            out[i + j] = out[i + j] + p * q;
        }
    }
    out
}

/// `conv(u, v, shape)`.
fn conv(a: &[Value]) -> Result<Value> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("conv", 2, nums.len())?;
    let u = vector(arg(&nums, 0)?, "u")?;
    let v = vector(arg(&nums, 1)?, "v")?;
    let shape = opts.first().map(String::as_str).unwrap_or("full");
    let full = full_conv(&u.data, &v.data);
    let (nu, nv) = (u.data.len(), v.data.len());
    let out: Vec<C> = match shape {
        "full" => full,
        "same" => {
            let start = nv / 2;
            (0..nu).map(|i| full.get(start + i).copied().unwrap_or(ZERO)).collect()
        }
        "valid" => {
            if nu >= nv && nv > 0 { full[nv - 1..nu].to_vec() } else { Vec::new() }
        }
        other => return Err(Error::msg(format!("conv: unknown shape \"{other}\"")).hint("use \"full\", \"same\" or \"valid\"")),
    };
    // a column when u is a column ("same") or both are columns
    let column = if shape == "same" { is_col(&u) } else { (is_col(&u) && (is_col(&v) || nv == 1)) || (nu == 1 && is_col(&v)) };
    let n = out.len();
    Ok(if column { CMat::from_c(n, 1, out) } else { CMat::from_c(1, n, out) }.into_value())
}

/// `[q, r] = deconv(y, a)`: polynomial division, `y = conv(a, q) + r`.
fn deconv(a: &[Value]) -> Result<(Value, Value)> {
    let y = vector(arg(a, 0)?, "y")?;
    let d = vector(arg(a, 1)?, "a")?;
    let (ny, na) = (y.data.len(), d.data.len());
    if na == 0 || d.data[0].abs() == 0.0 {
        return Err(Error::msg("deconv: the first coefficient of the divisor must not be zero"));
    }
    let shape = |n: usize, col: bool, data: Vec<C>| if col { CMat::from_c(n, 1, data) } else { CMat::from_c(1, n, data) };
    let col = is_col(&y);
    if ny < na {
        return Ok((Value::scalar(0.0), y.into_value()));
    }
    let nq = ny - na + 1;
    let mut rem = y.data.clone();
    let mut q = vec![ZERO; nq];
    let d0 = d.data[0];
    for i in 0..nq {
        q[i] = rem[i] / d0;
        for j in 0..na {
            rem[i + j] = rem[i + j] - q[i] * d.data[j];
        }
        rem[i] = ZERO;
    }
    Ok((shape(nq, col, q).into_value(), shape(ny, col, rem).into_value()))
}

/// `[r, lags] = xcorr(x, y, maxlag, scaleopt)`.
fn xcorr(a: &[Value]) -> Result<(Value, Value)> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("xcorr", 3, nums.len())?;
    let x = vector(arg(&nums, 0)?, "x")?;
    // xcorr(x, maxlag): a lone scalar after x is the lag limit
    let (y, maxlag) = match (nums.get(1), nums.get(2)) {
        (Some(v), None) if v.size() == (1, 1) && x.data.len() > 1 => (None, Some(v)),
        (Some(v), m) if !is_default(Some(v)) => (Some(vector(v, "y")?), m),
        (_, m) => (None, m),
    };
    let auto = y.is_none();
    let n = x.data.len().max(y.as_ref().map_or(0, |y| y.data.len()));
    let mut xs = x.data.clone();
    xs.resize(n, ZERO);
    let mut ys = y.as_ref().map_or_else(|| xs.clone(), |y| y.data.clone());
    ys.resize(n, ZERO);
    let maxlag = match maxlag {
        Some(m) if !is_default(Some(m)) => super::count(m, "maxlag")?,
        _ => n.saturating_sub(1),
    };
    let opt = opts.first().map(String::as_str).unwrap_or("none");
    let mut r: Vec<C> = Vec::with_capacity(2 * maxlag + 1);
    let lags: Vec<f64> = (-(maxlag as i64)..=maxlag as i64).map(|l| l as f64).collect();
    for &l in &lags {
        let l = l as i64;
        let mut acc = ZERO;
        for k in 0..n as i64 {
            let i = k + l;
            if i >= 0 && i < n as i64 {
                acc = acc + xs[i as usize] * ys[k as usize].conj();
            }
        }
        r.push(acc);
    }
    let r0 = |v: &[C]| v.iter().map(|z| z.re * z.re + z.im * z.im).sum::<f64>();
    match opt {
        "none" => {}
        "biased" => r.iter_mut().for_each(|z| *z = super::scale(*z, 1.0 / n as f64)),
        "unbiased" => {
            for (z, &l) in r.iter_mut().zip(&lags) {
                let d = n as f64 - l.abs();
                *z = super::scale(*z, if d > 0.0 { 1.0 / d } else { 0.0 });
            }
        }
        "normalized" | "coeff" => {
            if !auto && x.data.len() != y.as_ref().map_or(0, |y| y.data.len()) {
                return Err(Error::msg("xcorr: \"normalized\" needs x and y of the same length"));
            }
            let s = (r0(&xs) * r0(&ys)).sqrt();
            r.iter_mut().for_each(|z| *z = super::scale(*z, if s > 0.0 { 1.0 / s } else { 0.0 }));
        }
        other => return Err(Error::msg(format!("xcorr: unknown scaling \"{other}\"")).hint("use \"none\", \"biased\", \"unbiased\" or \"normalized\"")),
    }
    let m = r.len();
    let out = if is_col(&x) { CMat::from_c(m, 1, r) } else { CMat::from_c(1, m, r) };
    Ok((out.into_value(), Value::Num(Matrix::row_vec(lags))))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "filter",
        "y = filter(b, a, x) — filter x with the rational transfer function B(z)/A(z) (direct form II transposed).\n  [y, zf] = filter(b, a, x, zi) starts from the initial conditions zi and returns the final ones;\n  filter(b, a, x, zi, dim) works along dimension dim (default: columns, or along a vector).",
        |_, a, nargout| {
            let (y, zf) = filter(&a)?;
            Ok(if nargout > 1 { vec![y, zf] } else { vec![y] })
        },
    );
    it.register(
        "filtfilt",
        "y = filtfilt(b, a, x) — zero-phase filtering: forwards, then backwards (twice the order, no delay).\n  The ends are extended by reflection so the output starts and ends without transients.",
        |_, a, _| Ok(vec![filtfilt(&a)?]),
    );
    it.register(
        "conv",
        "conv(u, v) — convolution / polynomial multiplication.\n  conv(u, v, \"same\") keeps the central part, as long as u; conv(u, v, \"valid\") only the parts without zero padding.",
        |_, a, _| Ok(vec![conv(&a)?]),
    );
    it.register("deconv", "[q, r] = deconv(y, a) — polynomial division (deconvolution): y = conv(a, q) + r", |_, a, _| {
        let (q, r) = deconv(&a)?;
        Ok(vec![q, r])
    });
    it.register(
        "xcorr",
        "[r, lags] = xcorr(x, y) — cross-correlation r(m) = Σ x(n+m)·conj(y(n)) at lags -(N-1)…N-1; xcorr(x) autocorrelation.\n  xcorr(x, y, maxlag) limits the lags; a last option \"biased\", \"unbiased\" or \"normalized\" scales r.",
        |_, a, _| {
            let (r, lags) = xcorr(&a)?;
            Ok(vec![r, lags])
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_state_start_has_no_transient() {
        let (b, a) = normalize(&[0.2929, 0.5858, 0.2929], &[1.0, 0.0, 0.1716]).unwrap();
        let zi = steady_state(&b, &a).unwrap();
        let gain: f64 = b.iter().sum::<f64>() / a.iter().sum::<f64>();
        let mut z = zi.clone();
        let y = df2t(&b, &a, &[1.0; 5], &mut z);
        for v in y {
            assert!((v - gain).abs() < 1e-12);
        }
    }
}
