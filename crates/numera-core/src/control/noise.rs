//! Seeded noise: white Gaussian noise with a given power (`wgn`), noise at a signal-to-noise
//! ratio (`awgn`), coloured noise (`colorednoise`), correlated Gaussian samples (`mvnrnd`).
//! All draws use the interpreter's generator, so `rng(seed)` makes them repeatable.

#![allow(clippy::needless_range_loop)]

use super::la;
use super::uncertain::Rand;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

pub fn white(rows: usize, cols: usize, rnd: &mut Rand) -> Matrix {
    let mut m = Matrix::zeros(rows, cols);
    for v in m.data.iter_mut() {
        *v = rnd.normal();
    }
    m
}

/// Unit-variance coloured noise, one column per channel, with power spectral density
/// ∝ 1/f^α: white (0), pink (1), brown (2), blue (-1), violet (-2).
pub fn colored(n: usize, cols: usize, alpha: f64, rnd: &mut Rand) -> Result<Matrix> {
    let mut out = Matrix::zeros(n, cols);
    for c in 0..cols {
        let w: Vec<f64> = (0..n + 1).map(|_| rnd.normal()).collect();
        let pink = |w: &[f64]| -> Vec<f64> {
            // Paul Kellet's refined filter: within ±0.05 dB of 1/f above 0.0009 fs
            let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            w.iter()
                .map(|&x| {
                    b0 = 0.99886 * b0 + x * 0.0555179;
                    b1 = 0.99332 * b1 + x * 0.0750759;
                    b2 = 0.96900 * b2 + x * 0.1538520;
                    b3 = 0.86650 * b3 + x * 0.3104856;
                    b4 = 0.55000 * b4 + x * 0.5329522;
                    b5 = -0.7616 * b5 - x * 0.0168980;
                    let y = b0 + b1 + b2 + b3 + b4 + b5 + b6 + x * 0.5362;
                    b6 = x * 0.115926;
                    y
                })
                .collect()
        };
        let diff = |v: &[f64]| -> Vec<f64> { v.windows(2).map(|p| p[1] - p[0]).collect() };
        let leaky = |v: &[f64]| -> Vec<f64> {
            let mut acc = 0.0;
            v.iter().map(|&x| { acc = 0.998 * acc + x; acc }).collect()
        };
        let y: Vec<f64> = if alpha == 0.0 {
            w[..n].to_vec()
        } else if alpha == 1.0 {
            pink(&w)[..n].to_vec()
        } else if alpha == 2.0 {
            leaky(&w)[..n].to_vec()
        } else if alpha == -1.0 {
            diff(&pink(&w))
        } else if alpha == -2.0 {
            diff(&w)
        } else {
            return Err(Error::msg("the colour must be white, pink, brown, blue or violet (exponent 0, 1, 2, -1, -2)"));
        };
        // skip the filters' start-up, then normalize to unit variance and zero mean
        let mean = y.iter().sum::<f64>() / n as f64;
        let sd = (y.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n.max(2) - 1) as f64).sqrt().max(1e-300);
        for (r, v) in y.iter().enumerate() {
            out.set(r, c, (v - mean) / sd);
        }
    }
    Ok(out)
}

/// n samples (rows) of a Gaussian with mean `mu` (a row) and covariance `sigma`.
pub fn mvn(mu: &[f64], sigma: &Matrix, n: usize, rnd: &mut Rand) -> Result<Matrix> {
    let d = mu.len();
    if d == 0 {
        return Err(Error::msg("the mean mu must have at least one element"));
    }
    if sigma.rows != d || sigma.cols != d {
        return Err(Error::msg(format!("the covariance must be {d}×{d} to match the mean")));
    }
    if !sigma.is_symmetric() {
        return Err(Error::msg("the covariance must be symmetric"));
    }
    // a square root that also works for semidefinite covariances
    let (v, l) = sigma.eig_symmetric_vectors()?;
    if l.iter().any(|x| *x < -1e-10 * l.iter().fold(0.0f64, |m, y| m.max(y.abs())).max(1.0)) {
        return Err(Error::msg("the covariance must be positive semidefinite"));
    }
    let mut root = Matrix::zeros(d, d); // V sqrt(Λ)
    for j in 0..d {
        let s = l[j].max(0.0).sqrt();
        for i in 0..d {
            root.set(i, j, v.get(i, j) * s);
        }
    }
    let z = white(n, d, rnd);
    let x = la::mm(&z, &root.transpose())?;
    let mut out = x;
    for r in 0..n {
        for c in 0..d {
            out.set(r, c, out.get(r, c) + mu[c]);
        }
    }
    Ok(out)
}
