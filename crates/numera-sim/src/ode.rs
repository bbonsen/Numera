//! Single-step ODE integrators with error estimates and dense output, used by the
//! adaptive driver in [`crate::engine`]. They work on any `x' = f(t, x)` given by [`Rhs`].

use faer::linalg::solvers::Solve;
use faer::Mat;

/// Right-hand side of `x' = f(t, x)`.
pub trait Rhs {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]);
}

impl<F: FnMut(f64, &[f64], &mut [f64])> Rhs for F {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]) {
        self(t, x, dx)
    }
}

/// Weighted RMS norm of `e` with scale `atol + rtol·max(|a|, |b|)`.
pub fn err_norm(e: &[f64], a: &[f64], b: &[f64], rtol: f64, atol: f64) -> f64 {
    if e.is_empty() {
        return 0.0;
    }
    let s: f64 = e
        .iter()
        .zip(a.iter().zip(b))
        .map(|(e, (a, b))| {
            let sc = atol + rtol * a.abs().max(b.abs());
            (e / sc).powi(2)
        })
        .sum();
    (s / e.len() as f64).sqrt()
}

/// Initial step guess (Hairer, Nørsett & Wanner, simplified).
pub fn initial_step(x: &[f64], f0: &[f64], rtol: f64, atol: f64) -> f64 {
    if x.is_empty() {
        return f64::INFINITY;
    }
    let zero = vec![0.0; x.len()];
    let d0 = err_norm(x, x, &zero, rtol, atol);
    let d1 = err_norm(f0, x, &zero, rtol, atol);
    if d0 < 1e-5 || d1 < 1e-5 {
        1e-6
    } else {
        0.01 * d0 / d1
    }
}

/// Dense output of the last step: `x(t0 + s·h)` for s in [0, 1].
#[derive(Clone, Debug, Default)]
pub enum Dense {
    #[default]
    None,
    /// Dormand–Prince 4th-order interpolant (stages k1..k7).
    Dopri { x0: Vec<f64>, h: f64, k: Vec<Vec<f64>> },
    /// Shampine–Reichelt ode23s interpolant.
    Ros { x0: Vec<f64>, h: f64, k1: Vec<f64>, k2: Vec<f64> },
}

const D_ROS: f64 = 0.292_893_218_813_452_5; // 1 / (2 + sqrt 2)

impl Dense {
    pub fn eval(&self, s: f64, out: &mut [f64]) {
        match self {
            Dense::None => {}
            Dense::Dopri { x0, h, k } => {
                // MATLAB ntrp45 / Hairer's coefficients
                let (s2, s3, s4) = (s * s, s * s * s, s * s * s * s);
                let b1 = s - 183.0 / 64.0 * s2 + 37.0 / 12.0 * s3 - 145.0 / 128.0 * s4;
                let b3 = 1500.0 / 371.0 * s2 - 1000.0 / 159.0 * s3 + 1000.0 / 371.0 * s4;
                let b4 = -125.0 / 32.0 * s2 + 125.0 / 12.0 * s3 - 375.0 / 64.0 * s4;
                let b5 = 9477.0 / 3392.0 * s2 - 729.0 / 106.0 * s3 + 25515.0 / 6784.0 * s4;
                let b6 = -11.0 / 7.0 * s2 + 11.0 / 3.0 * s3 - 55.0 / 28.0 * s4;
                let b7 = 1.5 * s2 - 4.0 * s3 + 2.5 * s4;
                for i in 0..out.len() {
                    out[i] = x0[i] + h * (b1 * k[0][i] + b3 * k[2][i] + b4 * k[3][i] + b5 * k[4][i] + b6 * k[5][i] + b7 * k[6][i]);
                }
            }
            Dense::Ros { x0, h, k1, k2 } => {
                let w1 = s * (1.0 - s) / (1.0 - 2.0 * D_ROS);
                let w2 = s * (s - 2.0 * D_ROS) / (1.0 - 2.0 * D_ROS);
                for i in 0..out.len() {
                    out[i] = x0[i] + h * (w1 * k1[i] + w2 * k2[i]);
                }
            }
        }
    }
}

/// Result of one step attempt.
pub struct Step {
    pub x1: Vec<f64>,
    /// f(t + h, x1), reusable as the next step's first stage.
    pub f1: Vec<f64>,
    /// Weighted error norm; the step is acceptable when <= 1.
    pub err: f64,
    pub dense: Dense,
}

/// One Dormand–Prince 4(5) step from (t, x) with f0 = f(t, x).
pub fn dopri_step(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64], h: f64, rtol: f64, atol: f64) -> Step {
    const C: [f64; 6] = [1.0 / 5.0, 3.0 / 10.0, 4.0 / 5.0, 8.0 / 9.0, 1.0, 1.0];
    const A: [&[f64]; 6] = [
        &[1.0 / 5.0],
        &[3.0 / 40.0, 9.0 / 40.0],
        &[44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0],
        &[19372.0 / 6561.0, -25360.0 / 2187.0, 64448.0 / 6561.0, -212.0 / 729.0],
        &[9017.0 / 3168.0, -355.0 / 33.0, 46732.0 / 5247.0, 49.0 / 176.0, -5103.0 / 18656.0],
        &[35.0 / 384.0, 0.0, 500.0 / 1113.0, 125.0 / 192.0, -2187.0 / 6784.0, 11.0 / 84.0],
    ];
    const E: [f64; 7] = [71.0 / 57600.0, 0.0, -71.0 / 16695.0, 71.0 / 1920.0, -17253.0 / 339200.0, 22.0 / 525.0, -1.0 / 40.0];
    let n = x.len();
    let mut k: Vec<Vec<f64>> = Vec::with_capacity(7);
    k.push(f0.to_vec());
    let mut xt = vec![0.0; n];
    for (s, a) in A.iter().enumerate() {
        for i in 0..n {
            xt[i] = x[i] + h * a.iter().enumerate().map(|(j, a)| a * k[j][i]).sum::<f64>();
        }
        let mut ks = vec![0.0; n];
        f.f(t + C[s] * h, &xt, &mut ks);
        k.push(ks);
    }
    // the last stage was evaluated at x1 (FSAL)
    let x1 = xt;
    let e: Vec<f64> = (0..n).map(|i| h * E.iter().enumerate().map(|(j, c)| c * k[j][i]).sum::<f64>()).collect();
    let err = err_norm(&e, x, &x1, rtol, atol);
    Step { f1: k[6].clone(), dense: Dense::Dopri { x0: x.to_vec(), h, k }, x1, err }
}

/// Forward-difference Jacobian ∂f/∂x and ∂f/∂t at (t, x), with f0 = f(t, x).
pub fn jacobian(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64]) -> (Mat<f64>, Vec<f64>) {
    let n = x.len();
    let sq = f64::EPSILON.sqrt();
    let mut j = Mat::<f64>::zeros(n, n);
    let mut xp = x.to_vec();
    let mut fp = vec![0.0; n];
    for c in 0..n {
        let d = sq * x[c].abs().max(1e-3);
        xp[c] = x[c] + d;
        let d = xp[c] - x[c];
        f.f(t, &xp, &mut fp);
        for r in 0..n {
            j[(r, c)] = (fp[r] - f0[r]) / d;
        }
        xp[c] = x[c];
    }
    let dt = sq * t.abs().max(1.0);
    f.f(t + dt, x, &mut fp);
    let ft = (0..n).map(|r| (fp[r] - f0[r]) / dt).collect();
    (j, ft)
}

/// One step of the Rosenbrock 2(3) W-method of Shampine & Reichelt (MATLAB's ode23s),
/// L-stable, with the Jacobian `jac` and time derivative `ft` taken at (t, x).
/// Returns `None` if the linear system is singular.
#[allow(clippy::too_many_arguments)]
pub fn rosenbrock_step(
    f: &mut dyn Rhs,
    t: f64,
    x: &[f64],
    f0: &[f64],
    jac: &Mat<f64>,
    ft: &[f64],
    h: f64,
    rtol: f64,
    atol: f64,
) -> Option<Step> {
    let n = x.len();
    let d = D_ROS;
    let e32 = 6.0 + std::f64::consts::SQRT_2;
    let w = Mat::<f64>::from_fn(n, n, |r, c| if r == c { 1.0 } else { 0.0 } - h * d * jac[(r, c)]);
    let lu = w.partial_piv_lu();
    let solve = |rhs: Vec<f64>| -> Option<Vec<f64>> {
        let mut b = Mat::<f64>::from_fn(n, 1, |r, _| rhs[r]);
        lu.solve_in_place(b.as_mut());
        let v: Vec<f64> = (0..n).map(|r| b[(r, 0)]).collect();
        v.iter().all(|v| v.is_finite()).then_some(v)
    };
    let k1 = solve((0..n).map(|i| f0[i] + h * d * ft[i]).collect())?;
    let xt: Vec<f64> = (0..n).map(|i| x[i] + 0.5 * h * k1[i]).collect();
    let mut f1 = vec![0.0; n];
    f.f(t + 0.5 * h, &xt, &mut f1);
    let mut k2 = solve((0..n).map(|i| f1[i] - k1[i]).collect())?;
    for i in 0..n {
        k2[i] += k1[i];
    }
    let x1: Vec<f64> = (0..n).map(|i| x[i] + h * k2[i]).collect();
    let mut f2 = vec![0.0; n];
    f.f(t + h, &x1, &mut f2);
    let k3 = solve((0..n).map(|i| f2[i] - e32 * (k2[i] - f1[i]) - 2.0 * (k1[i] - f0[i]) + h * d * ft[i]).collect())?;
    let e: Vec<f64> = (0..n).map(|i| h / 6.0 * (k1[i] - 2.0 * k2[i] + k3[i])).collect();
    let err = err_norm(&e, x, &x1, rtol, atol);
    Some(Step { x1, f1: f2, err, dense: Dense::Ros { x0: x.to_vec(), h, k1, k2 } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dopri_dense_output_matches_endpoints() {
        let mut f = |t: f64, x: &[f64], dx: &mut [f64]| {
            dx[0] = x[1];
            dx[1] = -x[0] + t.sin();
        };
        let x = [1.0, 0.5];
        let mut f0 = [0.0; 2];
        f(0.0, &x, &mut f0);
        let s = dopri_step(&mut f, 0.0, &x, &f0, 0.3, 1e-6, 1e-8);
        let mut out = [0.0; 2];
        s.dense.eval(1.0, &mut out);
        assert!((out[0] - s.x1[0]).abs() < 1e-14 && (out[1] - s.x1[1]).abs() < 1e-14);
        s.dense.eval(0.0, &mut out);
        assert!((out[0] - 1.0).abs() < 1e-15);
    }

    #[test]
    fn rosenbrock_dense_output_matches_endpoints() {
        let mut f = |_t: f64, x: &[f64], dx: &mut [f64]| dx[0] = -50.0 * x[0];
        let x = [1.0];
        let mut f0 = [0.0];
        f(0.0, &x, &mut f0);
        let (j, ft) = jacobian(&mut f, 0.0, &x, &f0);
        let s = rosenbrock_step(&mut f, 0.0, &x, &f0, &j, &ft, 0.01, 1e-6, 1e-8).unwrap();
        let mut out = [0.0];
        s.dense.eval(1.0, &mut out);
        assert!((out[0] - s.x1[0]).abs() < 1e-14);
        assert!((s.x1[0] - (-0.5f64).exp()).abs() < 1e-2);
    }
}
