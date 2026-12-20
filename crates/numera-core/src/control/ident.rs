//! System identification from sampled input/output data: ARX models by least squares,
//! and continuous transfer functions (`tfest`) by output-error fitting.

use super::analysis;
use super::lti::{self, Lti};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

fn check_data(y: &[f64], u: &[f64], ts: f64, nparam: usize) -> Result<()> {
    if y.len() != u.len() {
        return Err(Error::msg(format!("y and u must have the same length (got {} and {})", y.len(), u.len())));
    }
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("the sample time Ts must be a positive number"));
    }
    if y.len() < 2 * nparam + 4 {
        return Err(Error::msg(format!("too few samples ({}) to estimate {nparam} parameters", y.len())).hint("record a longer experiment"));
    }
    if y.iter().chain(u).any(|v| !v.is_finite()) {
        return Err(Error::msg("the data contain NaN or Inf values"));
    }
    Ok(())
}

/// Simulated output of `g` (SISO) for input `u` sampled every `ts`.
fn sim(g: &Lti, u: &[f64], ts: f64) -> Result<Vec<f64>> {
    let t: Vec<f64> = (0..u.len()).map(|k| k as f64 * ts).collect();
    Ok(analysis::simulate(g, &Matrix::col_vec(u.to_vec()), &t, None)?.data)
}

/// Fit in percent: 100 (1 - |y - ŷ| / |y - mean(y)|).
pub fn fit_percent(y: &[f64], yh: &[f64]) -> f64 {
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let e: f64 = y.iter().zip(yh).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt();
    let s: f64 = y.iter().map(|a| (a - mean) * (a - mean)).sum::<f64>().sqrt();
    if s == 0.0 { if e == 0.0 { 100.0 } else { f64::NEG_INFINITY } } else { 100.0 * (1.0 - e / s) }
}

/// ARX model y[k] + a1 y[k-1] + … + a_na y[k-na] = b1 u[k-nk] + … + b_nb u[k-nk-nb+1],
/// as a discrete transfer function, with its simulation fit.
pub fn arx(y: &[f64], u: &[f64], ts: f64, na: usize, nb: usize, nk: usize) -> Result<(Lti, f64)> {
    if nb == 0 {
        return Err(Error::msg("nb must be at least 1 (the model needs an input term)"));
    }
    check_data(y, u, ts, na + nb)?;
    let start = na.max(nk + nb - 1);
    let rows = y.len() - start;
    let mut phi = Matrix::zeros(rows, na + nb);
    let mut rhs = Matrix::zeros(rows, 1);
    for (r, k) in (start..y.len()).enumerate() {
        for i in 0..na {
            phi.set(r, i, -y[k - 1 - i]);
        }
        for i in 0..nb {
            phi.set(r, na + i, u[k - nk - i]);
        }
        rhs.set(r, 0, y[k]);
    }
    let th = phi.solve(&rhs).map_err(|_| Error::msg("arx: the data do not excite the model (the regression is singular)").hint("use a richer input signal or lower orders"))?;
    // positive powers of z: multiply through by z^n
    let n = na.max(nk + nb - 1);
    let mut den = vec![0.0; n + 1];
    den[0] = 1.0;
    den[1..=na].copy_from_slice(&th.data[..na]);
    let mut num = vec![0.0; n + 1];
    num[nk..nk + nb].copy_from_slice(&th.data[na..na + nb]);
    let g = Lti::tf(&num, &den, ts)?;
    let fit = fit_percent(y, &sim(&g, u, ts)?);
    Ok((g, fit))
}

fn cost(y: &[f64], u: &[f64], ts: f64, th: &[f64], np: usize) -> Option<(f64, Vec<f64>)> {
    let den: Vec<f64> = std::iter::once(1.0).chain(th[..np].iter().copied()).collect();
    let g = Lti::tf(&th[np..], &den, 0.0).ok()?;
    if !analysis::is_stable(&g).ok()? {
        return None;
    }
    let yh = sim(&g, u, ts).ok()?;
    let r: Vec<f64> = y.iter().zip(&yh).map(|(a, b)| a - b).collect();
    Some((r.iter().map(|v| v * v).sum(), r))
}

/// Numerator coefficients (degree nz) that best fit the data for a fixed denominator.
fn fit_numerator(y: &[f64], u: &[f64], ts: f64, den: &[f64], nz: usize) -> Result<Vec<f64>> {
    let mut phi = Matrix::zeros(y.len(), nz + 1);
    for i in 0..=nz {
        let mut num = vec![0.0; nz + 1 - i];
        num[0] = 1.0; // s^(nz - i)
        let col = sim(&Lti::tf(&num, den, 0.0)?, u, ts)?;
        for (r, v) in col.into_iter().enumerate() {
            phi.set(r, i, v);
        }
    }
    Ok(phi.solve(&Matrix::col_vec(y.to_vec()))?.data)
}

/// A continuous transfer function with `np` poles and `nz` zeros fitted to sampled data
/// (zero-order-hold input), by output-error Levenberg–Marquardt from an ARX start.
pub fn tfest(y: &[f64], u: &[f64], ts: f64, np: usize, nz: usize) -> Result<(Lti, f64)> {
    if np == 0 {
        return Err(Error::msg("the number of poles must be at least 1"));
    }
    if nz > np {
        return Err(Error::msg("tfest estimates proper models: use at most as many zeros as poles"));
    }
    check_data(y, u, ts, np + nz + 1)?;
    // starting denominators: ARX converted to continuous time, and a spread of real poles
    let mut starts: Vec<Vec<f64>> = Vec::new();
    if let Ok((gd, _)) = arx(y, u, ts, np, np, 1) {
        if let Ok(gc) = lti::d2c(&gd, "zoh") {
            if let Ok((_, den)) = gc.tf_data() {
                if den.len() == np + 1 && den.iter().all(|v| v.is_finite()) {
                    starts.push(den);
                }
            }
        }
    }
    let span = y.len() as f64 * ts;
    let (wlo, whi) = (2.0 * std::f64::consts::PI / span, std::f64::consts::PI / ts);
    for frac in [0.25, 0.5, 0.75] {
        let w0 = (wlo.ln() + frac * (whi.ln() - wlo.ln())).exp();
        let mut den = vec![1.0];
        for _ in 0..np {
            den = super::poly::mul(&den, &[1.0, w0]);
        }
        starts.push(den);
    }
    let mut best: Option<(f64, Vec<f64>)> = None;
    for den in starts {
        let Ok(num) = fit_numerator(y, u, ts, &den, nz) else { continue };
        let th: Vec<f64> = den[1..].iter().copied().chain(num).collect();
        if let Some((c, _)) = cost(y, u, ts, &th, np) {
            if best.as_ref().is_none_or(|b| c < b.0) {
                best = Some((c, th));
            }
        }
    }
    let (mut c0, mut th) = best.ok_or_else(|| Error::msg("tfest could not find a stable starting model").hint("check the data, or try fewer poles"))?;
    // Levenberg–Marquardt on the simulation error
    let npar = th.len();
    let mut lambda = 1e-3;
    for _ in 0..200 {
        let Some((_, r)) = cost(y, u, ts, &th, np) else { break };
        let mut jac = Matrix::zeros(y.len(), npar);
        for i in 0..npar {
            let h = 1e-6 * th[i].abs().max(1e-3);
            let mut tp = th.clone();
            tp[i] += h;
            let Some((_, rp)) = cost(y, u, ts, &tp, np) else { continue };
            for k in 0..y.len() {
                jac.set(k, i, (r[k] - rp[k]) / h); // d ŷ / dθ
            }
        }
        let jt = jac.transpose();
        let jtj = jt.matmul(&jac)?;
        let jtr = jt.matmul(&Matrix::col_vec(r.clone()))?;
        let mut improved = false;
        for _ in 0..12 {
            let mut m = jtj.clone();
            for i in 0..npar {
                m.set(i, i, jtj.get(i, i) * (1.0 + lambda) + 1e-12);
            }
            let Ok(step) = m.solve(&jtr) else {
                lambda *= 10.0;
                continue;
            };
            let tn: Vec<f64> = th.iter().zip(&step.data).map(|(a, b)| a + b).collect();
            match cost(y, u, ts, &tn, np) {
                Some((c, _)) if c < c0 => {
                    let rel = (c0 - c) / c0.max(1e-300);
                    th = tn;
                    c0 = c;
                    lambda = (lambda / 3.0).max(1e-12);
                    improved = rel > 1e-12;
                    break;
                }
                _ => lambda *= 4.0,
            }
        }
        if !improved || c0 < 1e-28 {
            break;
        }
    }
    let den: Vec<f64> = std::iter::once(1.0).chain(th[..np].iter().copied()).collect();
    let g = Lti::tf(&th[np..], &den, 0.0)?;
    let fit = fit_percent(y, &sim(&g, u, ts)?);
    Ok((g, fit))
}
