//! Single-step ODE integrators with error estimates and dense output, used by the
//! adaptive driver in [`crate::engine`]. They work on any `x' = f(t, x)` given by [`Rhs`].

use faer::linalg::solvers::Solve;
use faer::Mat;

/// Right-hand side of `x' = f(t, x)`.
pub trait Rhs {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]);
    /// Columns of ∂f/∂x that may be perturbed together, if the system knows its structure.
    fn groups(&self) -> Option<std::sync::Arc<Groups>> {
        None
    }
    /// Before [`Rhs::f_group`]: evaluate at the unperturbed point (t, x).
    fn group_base(&mut self, _t: f64, _x: &[f64]) {}
    /// The rows of group `g` of f at (t, x) (the others are left as they are).
    fn f_group(&mut self, t: f64, x: &[f64], _g: usize, dx: &mut [f64]) {
        self.f(t, x, dx)
    }
}

/// Groups of columns of a Jacobian that share no row (`cols`), and the rows of each column
/// (`rows`, sorted): a column's entries outside its rows are 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Groups {
    pub cols: Vec<Vec<usize>>,
    pub rows: Vec<Vec<usize>>,
}

/// Finite differences of f at (t, x) (f0 = f(t, x)), column by column or by groups of columns
/// ([`Rhs::groups`]); `set(r, c, v)` receives each entry that may be nonzero (the others are 0).
/// A column perturbed in a group gives the same numbers as alone: its rows depend on no other
/// column of the group.
fn fd_columns(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64], central: bool, rel: f64, set: &mut dyn FnMut(usize, usize, f64)) {
    let n = x.len();
    let mut xp = x.to_vec();
    let (mut fp, mut fm) = (vec![0.0; n], vec![0.0; n]);
    let step = |c: usize| rel * x[c].abs().max(1e-3);
    if let Some(g) = f.groups().filter(|g| g.rows.len() == n) {
        f.group_base(t, x);
        let mut dp = vec![0.0; n];
        for (k, cols) in g.cols.iter().enumerate() {
            for &c in cols {
                xp[c] = x[c] + step(c);
                dp[c] = xp[c] - x[c];
            }
            f.f_group(t, &xp, k, &mut fp);
            if central {
                for &c in cols {
                    xp[c] = x[c] - step(c);
                }
                f.f_group(t, &xp, k, &mut fm);
                for &c in cols {
                    let dm = x[c] - xp[c];
                    for &r in &g.rows[c] {
                        set(r, c, (fp[r] - fm[r]) / (dp[c] + dm));
                    }
                }
            } else {
                for &c in cols {
                    for &r in &g.rows[c] {
                        set(r, c, (fp[r] - f0[r]) / dp[c]);
                    }
                }
            }
            for &c in cols {
                xp[c] = x[c];
            }
        }
        return;
    }
    for c in 0..n {
        let d = step(c);
        xp[c] = x[c] + d;
        let dp = xp[c] - x[c];
        f.f(t, &xp, &mut fp);
        if central {
            xp[c] = x[c] - d;
            let dm = x[c] - xp[c];
            f.f(t, &xp, &mut fm);
            for r in 0..n {
                set(r, c, (fp[r] - fm[r]) / (dp + dm));
            }
        } else {
            for r in 0..n {
                set(r, c, (fp[r] - f0[r]) / dp);
            }
        }
        xp[c] = x[c];
    }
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
    /// Rodas4 3rd-order interpolant: x0 (1-s) + s (x1 + (1-s)(q1 + s q2)).
    Rodas { x0: Vec<f64>, x1: Vec<f64>, q1: Vec<f64>, q2: Vec<f64> },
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
            Dense::Rodas { x0, x1, q1, q2 } => {
                for i in 0..out.len() {
                    out[i] = (1.0 - s) * x0[i] + s * (x1[i] + (1.0 - s) * (q1[i] + s * q2[i]));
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

/// Estimated error of the dense output at the middle of a step, as a weighted norm like
/// [`Step::err`]: the difference between the method's interpolant and the cubic Hermite
/// interpolant through (x0, f0) and (x1, f1), which has its own, independent O(h⁴) error.
/// Used to keep steps short enough that values between steps (output grid points and
/// event locations) are as accurate as the steps themselves.
pub fn dense_error(step: &Step, x0: &[f64], f0: &[f64], h: f64, rtol: f64, atol: f64) -> f64 {
    let n = x0.len();
    let mut mid = vec![0.0; n];
    step.dense.eval(0.5, &mut mid);
    let diff: Vec<f64> = (0..n).map(|i| mid[i] - (0.5 * (x0[i] + step.x1[i]) + h / 8.0 * (f0[i] - step.f1[i]))).collect();
    err_norm(&diff, x0, &step.x1, rtol, atol)
}

/// Finite-difference Jacobian ∂f/∂x and time derivative ∂f/∂t at (t, x), with f0 = f(t, x).
/// Forward differences cost n + 1 evaluations; `central` differences cost 2n + 2 but are
/// accurate to ~1e-10 instead of ~1e-8, which Rodas4 needs to keep its order at tight
/// tolerances (it is not a W-method).
pub fn jacobian(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64], central: bool) -> (Mat<f64>, Vec<f64>) {
    let n = x.len();
    let rel = if central { f64::EPSILON.cbrt() } else { f64::EPSILON.sqrt() };
    let mut j = Mat::<f64>::zeros(n, n);
    fd_columns(f, t, x, f0, central, rel, &mut |r, c, v| j[(r, c)] = v);
    let (mut fp, mut fm) = (vec![0.0; n], vec![0.0; n]);
    let dt = rel * t.abs().max(1.0);
    f.f(t + dt, x, &mut fp);
    let ft = if central {
        f.f(t - dt, x, &mut fm);
        (0..n).map(|r| (fp[r] - fm[r]) / (2.0 * dt)).collect()
    } else {
        (0..n).map(|r| (fp[r] - f0[r]) / dt).collect()
    };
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

/// γ of ROS2: 1 + 1/√2.
pub const ROS2_GAMMA: f64 = 1.0 + std::f64::consts::FRAC_1_SQRT_2;

/// One step of ROS2 (Verwer, Spee, Blom & Hundsdorfer 1999), L-stable and of order 2 for
/// any Jacobian (a W-method): with W = I − γ h J,
/// W k1 = f(x),  W k2 = f(x + h k1) − 2 k1,  x₁ = x + h (3/2 k1 + 1/2 k2).
/// J is taken by forward differences at (t, x). Every operation is as in the generated C
/// (`codegen.rs`), so a fixed-step run and the firmware agree. `None` if W is singular.
pub fn ros2_step(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64], h: f64) -> Option<Vec<f64>> {
    let n = x.len();
    let eps = f64::EPSILON.sqrt();
    let mut jac = vec![0.0; n * n];
    fd_columns(f, t, x, f0, false, eps, &mut |r, c, v| jac[r * n + c] = v);
    let (mut xt, mut fp) = (x.to_vec(), vec![0.0; n]);
    let w: Vec<f64> = (0..n * n).map(|q| if q / n == q % n { 1.0 } else { 0.0 } - h * ROS2_GAMMA * jac[q]).collect();
    let solve = |mut r: Vec<f64>| -> Option<Vec<f64>> {
        let mut m = w.clone();
        lu_solve(n, &mut m, &mut r).then_some(r)
    };
    let k1 = solve(f0.to_vec())?;
    for i in 0..n {
        xt[i] = x[i] + h * k1[i];
    }
    f.f(t + h, &xt, &mut fp);
    let k2 = solve((0..n).map(|i| fp[i] - 2.0 * k1[i]).collect())?;
    Some((0..n).map(|i| x[i] + h * (1.5 * k1[i] + 0.5 * k2[i])).collect())
}

/// Solve `m x = r` in place (`m` n×n by rows) by Gaussian elimination with partial pivoting
/// (the last of equal pivots); false if singular. The generated C has the same (`nm_lu`).
pub fn lu_solve(n: usize, m: &mut [f64], r: &mut [f64]) -> bool {
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| m[i * n + c].abs().total_cmp(&m[j * n + c].abs())).unwrap();
        let piv = m[p * n + c];
        if piv == 0.0 || !piv.is_finite() {
            return false;
        }
        if p != c {
            for k in 0..n {
                m.swap(p * n + k, c * n + k);
            }
            r.swap(p, c);
        }
        for i in c + 1..n {
            let f = m[i * n + c] / piv;
            if f != 0.0 {
                for k in c..n {
                    m[i * n + k] -= f * m[c * n + k];
                }
                r[i] -= f * r[c];
            }
        }
    }
    for c in (0..n).rev() {
        let s: f64 = (c + 1..n).map(|k| m[c * n + k] * r[k]).sum();
        r[c] = (r[c] - s) / m[c * n + c];
    }
    true
}

// Rodas4 coefficients in the transformed form (stage increments k_i already include h).
const R4_GAMMA: f64 = 0.25;
const R4_C: [f64; 3] = [0.386, 0.21, 0.63];
const R4_D: [f64; 4] = [0.25, -0.1043, 0.1035, -0.0362];
const R4_A: [&[f64]; 4] = [
    &[1.544],
    &[0.946_678_528_081_582_6, 0.255_701_169_898_328_4],
    &[3.314_825_187_068_521, 2.896_124_015_972_201, 0.998_641_913_997_781_7],
    &[1.221_224_509_226_641, 6.019_134_481_288_629, 12.537_083_329_320_87, -0.687_886_036_105_895],
];
const R4_CC: [&[f64]; 5] = [
    &[-5.6688],
    &[-2.430_093_356_833_875, -0.206_359_915_709_191_5],
    &[-0.107_352_905_815_137_5, -9.594_562_251_023_355, -20.470_286_148_096_16],
    &[7.496_443_313_967_647, -10.246_804_314_643_52, -33.999_903_528_199_05, 11.708_908_932_061_6],
    &[8.083_246_795_921_522, -7.981_132_988_064_893, -31.521_594_328_743_71, 16.319_305_431_231_36, -6.058_818_238_834_054],
];
const R4_H1: [f64; 5] = [10.126_235_083_445_86, -7.487_995_877_610_167, -34.800_918_615_557_47, -7.992_771_707_568_823, 1.025_137_723_295_662];
const R4_H2: [f64; 5] = [-0.676_280_339_280_125_3, 6.087_714_651_680_015, 16.430_843_208_924_78, 24.767_225_114_183_86, -6.594_389_125_716_872];

/// One step of Rodas4 (Hairer & Wanner, *Solving ODEs II*, §VI.4): a 6-stage, 4th-order,
/// stiffly accurate, L-stable Rosenbrock method with a 3rd-order embedded error estimate and
/// a 3rd-order dense output. `jac` and `ft` are ∂f/∂x and ∂f/∂t at (t, x).
/// Returns `None` if the linear system is singular.
#[allow(clippy::too_many_arguments)]
pub fn rodas4_step(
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
    // (I/(hγ) - J) k_i = f(stage) + d_i h ∂f/∂t + Σ_j (C_ij / h) k_j
    let w = Mat::<f64>::from_fn(n, n, |r, c| if r == c { 1.0 / (h * R4_GAMMA) } else { 0.0 } - jac[(r, c)]);
    let lu = w.partial_piv_lu();
    let solve = |rhs: Vec<f64>| -> Option<Vec<f64>> {
        let mut b = Mat::<f64>::from_fn(n, 1, |r, _| rhs[r]);
        lu.solve_in_place(b.as_mut());
        let v: Vec<f64> = (0..n).map(|r| b[(r, 0)]).collect();
        v.iter().all(|v| v.is_finite()).then_some(v)
    };
    let mut k: Vec<Vec<f64>> = Vec::with_capacity(6);
    let mut fs = f0.to_vec();
    let mut xs = vec![0.0; n];
    for stage in 0..6 {
        if stage > 0 {
            // stage point: x + Σ a_ij k_j (stages 5 and 6 use the previous stage point + k)
            if stage <= 4 {
                let a = R4_A[stage - 1];
                for i in 0..n {
                    xs[i] = x[i] + a.iter().enumerate().map(|(j, a)| a * k[j][i]).sum::<f64>();
                }
            } else {
                for i in 0..n {
                    xs[i] += k[stage - 1][i];
                }
            }
            let ts = if stage <= 3 { t + R4_C[stage - 1] * h } else { t + h };
            f.f(ts, &xs, &mut fs);
        }
        let d = if stage < 4 { R4_D[stage] } else { 0.0 };
        let rhs: Vec<f64> = (0..n)
            .map(|i| {
                let mut v = fs[i] + d * h * ft[i];
                if stage > 0 {
                    v += R4_CC[stage - 1].iter().enumerate().map(|(j, c)| c / h * k[j][i]).sum::<f64>();
                }
                v
            })
            .collect();
        k.push(solve(rhs)?);
    }
    // xs is the embedded (3rd-order) solution after k5; the 4th-order one adds k6
    let x1: Vec<f64> = (0..n).map(|i| xs[i] + k[5][i]).collect();
    let err = err_norm(&k[5], x, &x1, rtol, atol);
    let mut f1 = vec![0.0; n];
    f.f(t + h, &x1, &mut f1);
    let comb = |hc: &[f64; 5]| -> Vec<f64> { (0..n).map(|i| (0..5).map(|j| hc[j] * k[j][i]).sum()).collect() };
    let dense = Dense::Rodas { x0: x.to_vec(), x1: x1.clone(), q1: comb(&R4_H1), q2: comb(&R4_H2) };
    Some(Step { x1, f1, err, dense })
}

/// One Rodas4 step for M x' = f(t, x) with a constant diagonal mass matrix `mass`, which
/// may have zeros (index-1 differential-algebraic equations: Rodas4 is stiffly accurate,
/// so algebraic rows hold at the end of each step). `solve` solves
/// (M/(hγ) - J) k = r for the caller's factorization of that matrix, built with
/// [`rodas4_gamma`]; `ft` is ∂f/∂t. Returns `None` if a solve failed.
#[allow(clippy::too_many_arguments)]
pub fn rodas4_mass_step(
    f: &mut dyn Rhs,
    t: f64,
    x: &[f64],
    f0: &[f64],
    mass: &[f64],
    solve: &dyn Fn(&[f64]) -> Option<Vec<f64>>,
    ft: &[f64],
    h: f64,
    rtol: f64,
    atol: f64,
) -> Option<Step> {
    let mul = |v: &[f64]| -> Vec<f64> { v.iter().zip(mass).map(|(v, m)| if *m != 0.0 { m * v } else { 0.0 }).collect() };
    rodas4_matrix_mass_step(f, t, x, f0, &mul, solve, ft, h, rtol, atol)
}

/// One Rodas4 step for M x' = f(t, x) with a constant mass matrix given by its product
/// `mass(v)` = M v (sparse or full); `solve` solves (M/(hγ) - J) k = r. `f0` is f(t, x).
/// The returned `f1` is f(t + h, x1) (not x').
#[allow(clippy::too_many_arguments)]
pub fn rodas4_matrix_mass_step(
    f: &mut dyn Rhs,
    t: f64,
    x: &[f64],
    f0: &[f64],
    mass: &dyn Fn(&[f64]) -> Vec<f64>,
    solve: &dyn Fn(&[f64]) -> Option<Vec<f64>>,
    ft: &[f64],
    h: f64,
    rtol: f64,
    atol: f64,
) -> Option<Step> {
    let n = x.len();
    let mut k: Vec<Vec<f64>> = Vec::with_capacity(6);
    let mut fs = f0.to_vec();
    let mut xs = vec![0.0; n];
    for stage in 0..6 {
        if stage > 0 {
            if stage <= 4 {
                let a = R4_A[stage - 1];
                for i in 0..n {
                    xs[i] = x[i] + a.iter().enumerate().map(|(j, a)| a * k[j][i]).sum::<f64>();
                }
            } else {
                for i in 0..n {
                    xs[i] += k[stage - 1][i];
                }
            }
            let ts = if stage <= 3 { t + R4_C[stage - 1] * h } else { t + h };
            f.f(ts, &xs, &mut fs);
        }
        let d = if stage < 4 { R4_D[stage] } else { 0.0 };
        let mk = if stage > 0 {
            let comb: Vec<f64> = (0..n).map(|i| R4_CC[stage - 1].iter().enumerate().map(|(j, c)| c / h * k[j][i]).sum::<f64>()).collect();
            mass(&comb)
        } else {
            vec![0.0; n]
        };
        let rhs: Vec<f64> = (0..n).map(|i| fs[i] + d * h * ft[i] + mk[i]).collect();
        let ki = solve(&rhs)?;
        if ki.iter().any(|v| !v.is_finite()) {
            return None;
        }
        k.push(ki);
    }
    let x1: Vec<f64> = (0..n).map(|i| xs[i] + k[5][i]).collect();
    let err = err_norm(&k[5], x, &x1, rtol, atol);
    let mut f1 = vec![0.0; n];
    f.f(t + h, &x1, &mut f1);
    let comb = |hc: &[f64; 5]| -> Vec<f64> { (0..n).map(|i| (0..5).map(|j| hc[j] * k[j][i]).sum()).collect() };
    let dense = Dense::Rodas { x0: x.to_vec(), x1: x1.clone(), q1: comb(&R4_H1), q2: comb(&R4_H2) };
    Some(Step { x1, f1, err, dense })
}

/// Rodas4's γ: the iteration matrix of [`rodas4_mass_step`] is M/(hγ) - J.
pub fn rodas4_gamma() -> f64 {
    R4_GAMMA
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

    /// x' = -x + sin(5t) has a closed form; with fixed steps the global error of Rodas4 must
    /// fall like h^4 and the dense output must be 3rd-order accurate.
    #[test]
    fn rodas4_is_fourth_order() {
        let exact = |t: f64| {
            // x(0) = 1
            let p = ((5.0 * t).sin() - 5.0 * (5.0 * t).cos()) / 26.0;
            p + (1.0 + 5.0 / 26.0) * (-t).exp()
        };
        let mut f = |t: f64, x: &[f64], dx: &mut [f64]| dx[0] = -x[0] + (5.0 * t).sin();
        let run = |n: usize, f: &mut dyn Rhs| -> (f64, f64) {
            let h = 1.0 / n as f64;
            let (mut t, mut x) = (0.0, vec![1.0]);
            let mut dense_err: f64 = 0.0;
            for _ in 0..n {
                let mut f0 = [0.0];
                f.f(t, &x, &mut f0);
                // exact derivatives, so only the method's own error is measured
                let j = Mat::<f64>::from_fn(1, 1, |_, _| -1.0);
                let ft = [5.0 * (5.0 * t).cos()];
                let s = rodas4_step(f, t, &x, &f0, &j, &ft, h, 1e-6, 1e-8).unwrap();
                let mut mid = [0.0];
                s.dense.eval(0.5, &mut mid);
                dense_err = dense_err.max((mid[0] - exact(t + 0.5 * h)).abs());
                x = s.x1;
                t += h;
            }
            ((x[0] - exact(1.0)).abs(), dense_err)
        };
        let (e1, d1) = run(40, &mut f);
        let (e2, d2) = run(80, &mut f);
        let ratio = e1 / e2;
        assert!(ratio > 12.0 && ratio < 22.0, "order: error ratio {ratio} ({e1} → {e2})");
        assert!(d2 < d1 / 6.0 && d2 < 1e-5, "dense output {d1} → {d2}");
    }

    #[test]
    fn rosenbrock_dense_output_matches_endpoints() {
        let mut f = |_t: f64, x: &[f64], dx: &mut [f64]| dx[0] = -50.0 * x[0];
        let x = [1.0];
        let mut f0 = [0.0];
        f(0.0, &x, &mut f0);
        let (j, ft) = jacobian(&mut f, 0.0, &x, &f0, false);
        let s = rosenbrock_step(&mut f, 0.0, &x, &f0, &j, &ft, 0.01, 1e-6, 1e-8).unwrap();
        let mut out = [0.0];
        s.dense.eval(1.0, &mut out);
        assert!((out[0] - s.x1[0]).abs() < 1e-14);
        assert!((s.x1[0] - (-0.5f64).exp()).abs() < 1e-2);
    }
}
