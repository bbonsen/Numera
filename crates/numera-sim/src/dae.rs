//! An implicit DAE solver: F(t, y, y') = 0 by variable-order (1–5), variable-step backward
//! differentiation formulas, as DASSL and MATLAB's `ode15i` do; and consistent initial
//! values (`decic`).
//!
//! The formulas are taken in their variable-coefficient form: at t₁ = tₙ + h the derivative
//! y'₁ is the derivative at t₁ of the polynomial through y₁ and the last k accepted points,
//! so y'₁ = c y₁ + β with c = Σ 1/(t₁ − tⱼ). Newton's method solves F(t₁, y₁, c y₁ + β) = 0
//! with the iteration matrix ∂F/∂y + c ∂F/∂y', kept (and its LU) while c changes little. The
//! predictor is the polynomial through the last k + 1 points; its difference from y₁ gives the
//! local error, (y₁ − y_pred) / (c (t₁ − t_{n−k})), and the same differences for orders k − 1
//! and k + 1 choose the next order and step. Index-1 problems (and stiff ODEs, and ODEs with a
//! singular mass matrix) are its domain.

#![allow(clippy::needless_range_loop)]

use faer::linalg::solvers::Solve;
use faer::Mat;

/// The residual F(t, y, y'); `false` when it cannot be evaluated there (a step that is retried
/// smaller).
pub trait Residual {
    fn res(&mut self, t: f64, y: &[f64], yp: &[f64], out: &mut [f64]) -> bool;
    /// ∂F/∂y and ∂F/∂y' (n × n, by rows), if the problem knows them; finite differences
    /// otherwise.
    fn jac(&mut self, _t: f64, _y: &[f64], _yp: &[f64]) -> Option<(Vec<f64>, Vec<f64>)> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct BdfOptions {
    pub rtol: f64,
    /// One value, or one per component.
    pub atol: Vec<f64>,
    pub h0: Option<f64>,
    pub hmax: f64,
    pub max_order: usize,
}

impl Default for BdfOptions {
    fn default() -> Self {
        BdfOptions { rtol: 1e-3, atol: vec![1e-6], h0: None, hmax: f64::INFINITY, max_order: 5 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BdfStats {
    pub steps: usize,
    pub failed: usize,
    pub residuals: usize,
    pub jacobians: usize,
    pub lus: usize,
}

/// The integrator's state between steps.
pub struct Bdf {
    o: BdfOptions,
    n: usize,
    dir: f64,
    /// Accepted points, the latest first (at most 7).
    ts: Vec<f64>,
    ys: Vec<Vec<f64>>,
    /// y' at the latest point.
    yp: Vec<f64>,
    k: usize,
    h: f64,
    /// Steps taken at the current order.
    at_order: usize,
    /// The iteration matrix's LU and the c it was made for; `fresh` while its Jacobian is from
    /// this step.
    lu: Option<(faer::linalg::solvers::PartialPivLu<f64>, f64)>,
    jac: Option<(Vec<f64>, f64)>,
    fresh: bool,
    pub stats: BdfStats,
}

/// Weights of the value and the derivative at `x` of the interpolating polynomial through the
/// nodes: p(x) = Σ wᵢ yᵢ, p'(x) = Σ dᵢ yᵢ.
fn lagrange(nodes: &[f64], x: f64) -> (Vec<f64>, Vec<f64>) {
    let m = nodes.len();
    let (mut w, mut d) = (vec![0.0; m], vec![0.0; m]);
    for i in 0..m {
        let mut li = 1.0;
        for j in 0..m {
            if j != i {
                li *= (x - nodes[j]) / (nodes[i] - nodes[j]);
            }
        }
        w[i] = li;
        // l_i'(x) = Σ_{j≠i} 1/(xᵢ − xⱼ) Π_{m≠i,j} (x − xₘ)/(xᵢ − xₘ)
        let mut s = 0.0;
        for j in 0..m {
            if j == i {
                continue;
            }
            let mut p = 1.0 / (nodes[i] - nodes[j]);
            for q in 0..m {
                if q != i && q != j {
                    p *= (x - nodes[q]) / (nodes[i] - nodes[q]);
                }
            }
            s += p;
        }
        d[i] = s;
    }
    (w, d)
}

impl Bdf {
    /// Start at (t0, y0, yp0), which must be consistent (see [`decic`]), towards `tf`.
    pub fn new(t0: f64, y0: &[f64], yp0: &[f64], tf: f64, o: BdfOptions) -> Bdf {
        let n = y0.len();
        let dir = if tf >= t0 { 1.0 } else { -1.0 };
        let span = (tf - t0).abs();
        let mut b = Bdf { o, n, dir, ts: vec![t0], ys: vec![y0.to_vec()], yp: yp0.to_vec(), k: 1, h: 0.0, at_order: 0, lu: None, jac: None, fresh: false, stats: BdfStats::default() };
        let mut h = b.o.h0.map(f64::abs).unwrap_or(1e-3 * span).min(b.o.hmax);
        let ypn = b.norm(yp0, y0);
        if ypn * h > 0.5 {
            h = 0.5 / ypn;
        }
        b.h = h.max(16.0 * f64::EPSILON * t0.abs().max(span));
        b
    }

    pub fn t(&self) -> f64 {
        self.ts[0]
    }
    pub fn y(&self) -> &[f64] {
        &self.ys[0]
    }
    pub fn yp(&self) -> &[f64] {
        &self.yp
    }
    pub fn order(&self) -> usize {
        self.k
    }
    pub fn step_size(&self) -> f64 {
        self.h
    }

    fn atol(&self, i: usize) -> f64 {
        if self.o.atol.len() == 1 {
            self.o.atol[0]
        } else {
            self.o.atol[i]
        }
    }

    /// Weighted RMS norm of `e` with the weights of `y`.
    fn norm(&self, e: &[f64], y: &[f64]) -> f64 {
        if e.is_empty() {
            return 0.0;
        }
        let s: f64 = (0..e.len()).map(|i| (e[i] / (self.o.rtol * y[i].abs() + self.atol(i))).powi(2)).sum();
        (s / e.len() as f64).sqrt()
    }

    /// The polynomial through the latest `m` accepted points, at `x`.
    fn extrapolate(&self, m: usize, x: f64) -> Vec<f64> {
        let (w, _) = lagrange(&self.ts[..m], x);
        (0..self.n).map(|i| (0..m).map(|j| w[j] * self.ys[j][i]).sum()).collect()
    }

    /// The predictor of order `k` at t₁: through k + 1 points, or y + h y' at the start.
    fn predict(&self, k: usize, t1: f64) -> Vec<f64> {
        if self.ts.len() > k {
            self.extrapolate(k + 1, t1)
        } else {
            let h = t1 - self.ts[0];
            (0..self.n).map(|i| self.ys[0][i] + h * self.yp[i]).collect()
        }
    }

    /// The iteration matrix ∂F/∂y + c ∂F/∂y' at (t, y, yp), by columns perturbing y and y'
    /// together (as y' = c y + β), or from the problem's Jacobian.
    fn iteration_matrix(&mut self, f: &mut dyn Residual, t: f64, y: &[f64], yp: &[f64], c: f64, r0: &[f64]) -> Option<Vec<f64>> {
        let n = self.n;
        self.stats.jacobians += 1;
        if let Some((dy, dyp)) = f.jac(t, y, yp) {
            return Some((0..n * n).map(|q| dy[q] + c * dyp[q]).collect());
        }
        let mut g = vec![0.0; n * n];
        let (mut yt, mut ypt, mut r) = (y.to_vec(), yp.to_vec(), vec![0.0; n]);
        let sq = f64::EPSILON.sqrt();
        for j in 0..n {
            let wj = self.o.rtol * y[j].abs() + self.atol(j);
            let mut d = sq * y[j].abs().max((self.h * yp[j]).abs()).max(wj);
            d = (y[j] + d) - y[j];
            yt[j] = y[j] + d;
            ypt[j] = yp[j] + c * d;
            self.stats.residuals += 1;
            if !f.res(t, &yt, &ypt, &mut r) {
                return None;
            }
            for i in 0..n {
                g[i * n + j] = (r[i] - r0[i]) / d;
            }
            yt[j] = y[j];
            ypt[j] = yp[j];
        }
        Some(g)
    }

    fn factor(&mut self, g: &[f64], c: f64) -> bool {
        let n = self.n;
        let m = Mat::<f64>::from_fn(n, n, |r, col| g[r * n + col]);
        if m.col_iter().flat_map(|c| c.iter().copied().collect::<Vec<_>>()).any(|x| !x.is_finite()) {
            return false;
        }
        let lu = m.partial_piv_lu();
        self.stats.lus += 1;
        // a zero pivot: the problem is singular here (or of higher index)
        let mut probe = Mat::<f64>::from_fn(n, 1, |_, _| 1.0);
        lu.solve_in_place(probe.as_mut());
        if (0..n).any(|i| !probe[(i, 0)].is_finite()) {
            return false;
        }
        self.lu = Some((lu, c));
        true
    }

    /// Take one step not past `tout` (in the direction of integration). `Err` when the step
    /// gets too small or the iteration matrix is singular.
    pub fn step(&mut self, f: &mut dyn Residual, tout: f64) -> Result<(), String> {
        let n = self.n;
        let mut fails = 0usize;
        loop {
            let t0 = self.ts[0];
            let hmin = 16.0 * f64::EPSILON * t0.abs().max(1e-300).max(self.h * 1e-3);
            let left = self.dir * (tout - t0);
            let mut h = self.h.min(self.o.hmax);
            let last = 1.1 * h >= left;
            if last {
                h = left;
            }
            let k = self.k.min(self.ts.len().max(1));
            let t1 = t0 + self.dir * h;
            if t1 == t0 {
                return Err(format!("the step size became too small at t = {t0}"));
            }
            // c and β of y'₁ = c y₁ + β: the derivative of the polynomial through t₁ and k points
            let mut nodes = vec![t1];
            nodes.extend_from_slice(&self.ts[..k]);
            let (_, d) = lagrange(&nodes, t1);
            let c = d[0];
            let beta: Vec<f64> = (0..n).map(|i| (1..=k).map(|j| d[j] * self.ys[j - 1][i]).sum()).collect();
            let ypred = self.predict(k, t1);
            let mut y1 = ypred.clone();
            let mut yp1: Vec<f64> = (0..n).map(|i| c * y1[i] + beta[i]).collect();

            // Newton
            let mut r = vec![0.0; n];
            let mut ok = false;
            let mut tried_fresh = false;
            'newton: for _attempt in 0..2 {
                y1.copy_from_slice(&ypred);
                for i in 0..n {
                    yp1[i] = c * y1[i] + beta[i];
                }
                self.stats.residuals += 1;
                if !f.res(t1, &y1, &yp1, &mut r) {
                    break;
                }
                let stale = match &self.lu {
                    Some((_, cj)) => (c / cj - 1.0).abs() > 0.3,
                    None => true,
                };
                if stale || tried_fresh {
                    let Some(g) = self.iteration_matrix(f, t1, &y1, &yp1, c, &r) else { break };
                    if !self.factor(&g, c) {
                        break;
                    }
                    self.jac = Some((g, c));
                    self.fresh = true;
                }
                let cj = self.lu.as_ref().map(|l| l.1).unwrap_or(c);
                // a matrix made for another c: scale the step as DASSL does
                let scale = 2.0 / (1.0 + c / cj);
                let mut d0 = 0.0;
                let mut rate = 0.0;
                for m in 0..4 {
                    let mut dx = Mat::<f64>::from_fn(n, 1, |i, _| -r[i]);
                    self.lu.as_ref().expect("lu").0.solve_in_place(dx.as_mut());
                    let dy: Vec<f64> = (0..n).map(|i| scale * dx[(i, 0)]).collect();
                    for i in 0..n {
                        y1[i] += dy[i];
                        yp1[i] = c * y1[i] + beta[i];
                    }
                    let dn = self.norm(&dy, &y1);
                    if !dn.is_finite() {
                        break;
                    }
                    if m == 0 {
                        d0 = dn;
                        if dn <= 100.0 * f64::EPSILON * self.norm(&y1, &y1).max(1.0) {
                            ok = true;
                            break 'newton;
                        }
                    } else {
                        rate = (dn / d0).powf(1.0 / m as f64);
                        if rate > 0.9 {
                            break;
                        }
                    }
                    let conv = if m == 0 { dn } else { rate / (1.0 - rate) * dn };
                    if conv <= 0.33 {
                        ok = true;
                        break 'newton;
                    }
                    self.stats.residuals += 1;
                    if !f.res(t1, &y1, &yp1, &mut r) {
                        break;
                    }
                }
                if self.fresh {
                    break;
                }
                tried_fresh = true;
            }
            self.fresh = false;
            if !ok {
                fails += 1;
                self.stats.failed += 1;
                self.h = 0.25 * h;
                if fails >= 3 {
                    self.k = 1;
                }
                self.lu = None;
                if self.h < hmin {
                    return Err(format!("the corrector does not converge at t = {t0} even with tiny steps (an inconsistent start, a singular problem, or one of index higher than 1)"));
                }
                continue;
            }

            // local error of order k, and of k − 1 and k + 1 for the next choice
            let err_of = |b: &Bdf, kk: usize| -> Option<f64> {
                if kk == 0 || b.ts.len() < kk + 1 && !(kk == 1 && b.ts.len() == 1) {
                    return None;
                }
                let yp_k = b.predict(kk, t1);
                let mut nodes = vec![t1];
                nodes.extend_from_slice(&b.ts[..kk]);
                let ck: f64 = nodes[1..].iter().map(|tj| 1.0 / (t1 - tj)).sum();
                let span = if b.ts.len() > kk { t1 - b.ts[kk] } else { t1 - b.ts[0] };
                let fac = 1.0 / (ck * span).abs();
                let e: Vec<f64> = (0..n).map(|i| fac * (y1[i] - yp_k[i])).collect();
                Some(b.norm(&e, &y1))
            };
            let err = err_of(self, k).unwrap_or(0.0);
            if err.is_nan() || err > 1.0 {
                fails += 1;
                self.stats.failed += 1;
                let fac = if err.is_finite() { (0.9 * err.powf(-1.0 / (k as f64 + 1.0))).clamp(0.25, 0.9) } else { 0.25 };
                self.h = fac * h;
                if fails >= 2 {
                    self.k = (self.k - 1).max(1);
                    self.at_order = 0;
                }
                if fails >= 4 {
                    self.k = 1;
                    self.h = 0.25 * h;
                }
                if self.h < hmin {
                    return Err(format!("the error test fails even with tiny steps at t = {t0}"));
                }
                continue;
            }

            // accept
            self.stats.steps += 1;
            let em1 = if k > 1 { err_of(self, k - 1) } else { None };
            let can_raise = k < self.o.max_order && self.at_order > k && self.ts.len() >= k + 2;
            self.ts.insert(0, t1);
            self.ys.insert(0, y1);
            self.ts.truncate(7);
            self.ys.truncate(7);
            self.yp = yp1;
            self.at_order += 1;
            let ep1 = if can_raise {
                // y₁ against the predictor of order k + 1, now that y₁ is in the history
                let nodes: Vec<f64> = self.ts[1..k + 3].to_vec();
                let (w, _) = lagrange(&nodes, t1);
                let pred: Vec<f64> = (0..n).map(|i| (0..k + 2).map(|j| w[j] * self.ys[j + 1][i]).sum()).collect();
                let ck: f64 = self.ts[1..k + 2].iter().map(|tj| 1.0 / (t1 - tj)).sum();
                let fac = 1.0 / (ck * (t1 - self.ts[k + 2])).abs();
                let e: Vec<f64> = (0..n).map(|i| fac * (self.ys[0][i] - pred[i])).collect();
                Some(self.norm(&e, &self.ys[0]))
            } else {
                None
            };
            let rf = |e: f64, kk: usize| if e <= 0.0 { 2.0 } else { 0.9 * e.powf(-1.0 / (kk as f64 + 1.0)) };
            let mut best = (rf(err, k), k);
            if let Some(e) = em1 {
                let r = rf(e, k - 1);
                if r >= best.0 {
                    best = (r, k - 1);
                }
            }
            if let Some(e) = ep1 {
                let r = rf(e, k + 1);
                if r > 1.1 * best.0 {
                    best = (r, k + 1);
                }
            }
            if best.1 != k {
                self.k = best.1;
                self.at_order = 0;
            }
            let ratio = best.0.min(2.0);
            self.h = if ratio >= 1.2 { h * ratio } else if ratio < 1.0 { h * ratio.max(0.5) } else { h };
            if last {
                // the step was shortened to reach tout: keep the size it would have had
                self.h = self.h.max(h);
            }
            return Ok(());
        }
    }

    /// y and y' at `t` within the last step, from the polynomial through the latest points.
    pub fn interpolate(&self, t: f64) -> (Vec<f64>, Vec<f64>) {
        let m = (self.k + 1).min(self.ts.len());
        if m < 2 {
            return (self.ys[0].clone(), self.yp.clone());
        }
        let (w, d) = lagrange(&self.ts[..m], t);
        let y = (0..self.n).map(|i| (0..m).map(|j| w[j] * self.ys[j][i]).sum()).collect();
        let yp = (0..self.n).map(|i| (0..m).map(|j| d[j] * self.ys[j][i]).sum()).collect();
        (y, yp)
    }
}

/// Consistent initial values: change the components of y0 and yp0 that are not fixed as
/// little as possible so that F(t0, y, yp) = 0, by Gauss–Newton steps of least norm. Returns
/// y, yp and the norm of the residual left.
pub fn decic(f: &mut dyn Residual, t0: f64, y0: &[f64], fixed_y: &[bool], yp0: &[f64], fixed_yp: &[bool], tol: f64) -> Result<(Vec<f64>, Vec<f64>, f64), String> {
    let n = y0.len();
    let free: Vec<(bool, usize)> = (0..n).filter(|&i| !fixed_y[i]).map(|i| (true, i)).chain((0..n).filter(|&i| !fixed_yp[i]).map(|i| (false, i))).collect();
    let (mut y, mut yp) = (y0.to_vec(), yp0.to_vec());
    let mut r = vec![0.0; n];
    let resn = |r: &[f64]| r.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    if !f.res(t0, &y, &yp, &mut r) {
        return Err(format!("the residual cannot be evaluated at t = {t0}"));
    }
    let scale = |y: &[f64]| 1.0 + y.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    for _ in 0..50 {
        if resn(&r) <= tol * scale(&y).max(scale(&yp)) {
            break;
        }
        if free.is_empty() {
            break;
        }
        // ∂F/∂(free variables) by forward differences
        let m = free.len();
        let mut jac = numera_core::Matrix::zeros(n, m);
        let mut rt = vec![0.0; n];
        for (c, &(is_y, i)) in free.iter().enumerate() {
            let v = if is_y { y[i] } else { yp[i] };
            let d = f64::EPSILON.sqrt() * v.abs().max(1.0);
            if is_y {
                y[i] = v + d;
            } else {
                yp[i] = v + d;
            }
            if !f.res(t0, &y, &yp, &mut rt) {
                return Err(format!("the residual cannot be evaluated near the start at t = {t0}"));
            }
            if is_y {
                y[i] = v;
            } else {
                yp[i] = v;
            }
            for q in 0..n {
                jac.set(q, c, (rt[q] - r[q]) / d);
            }
        }
        let pinv = jac.pinv().map_err(|e| e.to_string())?;
        let mut moved = 0.0f64;
        let base = resn(&r);
        let (ys, yps) = (y.clone(), yp.clone());
        let mut lambda = 1.0;
        loop {
            for (c, &(is_y, i)) in free.iter().enumerate() {
                let s: f64 = (0..n).map(|q| pinv.get(c, q) * r[q]).sum();
                let step = -lambda * s;
                moved = moved.max(step.abs());
                if is_y {
                    y[i] = ys[i] + step;
                } else {
                    yp[i] = yps[i] + step;
                }
            }
            if f.res(t0, &y, &yp, &mut rt) && resn(&rt) < base {
                r.copy_from_slice(&rt);
                break;
            }
            lambda *= 0.5;
            if lambda < 1e-6 {
                y.copy_from_slice(&ys);
                yp.copy_from_slice(&yps);
                return Ok((y, yp, base));
            }
        }
        if moved <= 1e-15 * scale(&y) {
            break;
        }
    }
    let rn = resn(&r);
    Ok((y, yp, rn))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fun<F: FnMut(f64, &[f64], &[f64], &mut [f64])>(F);
    impl<F: FnMut(f64, &[f64], &[f64], &mut [f64])> Residual for Fun<F> {
        fn res(&mut self, t: f64, y: &[f64], yp: &[f64], out: &mut [f64]) -> bool {
            (self.0)(t, y, yp, out);
            true
        }
    }

    fn run(f: &mut dyn Residual, t0: f64, y0: &[f64], yp0: &[f64], tf: f64, o: BdfOptions) -> Bdf {
        let mut b = Bdf::new(t0, y0, yp0, tf, o);
        while (tf - b.t()) * b.dir > 0.0 {
            b.step(f, tf).unwrap();
        }
        b
    }

    #[test]
    fn decay_reaches_the_exact_value_and_raises_the_order() {
        let mut f = Fun(|_, y: &[f64], yp: &[f64], r: &mut [f64]| r[0] = yp[0] + y[0]);
        let o = BdfOptions { rtol: 1e-8, atol: vec![1e-10], ..Default::default() };
        let b = run(&mut f, 0.0, &[1.0], &[-1.0], 5.0, o);
        assert!((b.y()[0] - (-5.0f64).exp()).abs() < 1e-7, "{}", b.y()[0]);
        assert!(b.stats.steps < 600, "{:?}", b.stats);
        assert!(b.order() >= 3, "order {}", b.order());
    }

    #[test]
    fn robertson_is_solved_as_a_dae() {
        // the stiff chemical kinetics problem with the conservation law as its third equation
        let mut f = Fun(|_, y: &[f64], yp: &[f64], r: &mut [f64]| {
            r[0] = yp[0] + 0.04 * y[0] - 1e4 * y[1] * y[2];
            r[1] = yp[1] - 0.04 * y[0] + 1e4 * y[1] * y[2] + 3e7 * y[1] * y[1];
            r[2] = y[0] + y[1] + y[2] - 1.0;
        });
        let o = BdfOptions { rtol: 1e-6, atol: vec![1e-8, 1e-12, 1e-8], ..Default::default() };
        let b = run(&mut f, 0.0, &[1.0, 0.0, 0.0], &[-0.04, 0.04, 0.0], 40.0, o);
        // reference values at t = 40 (Hairer & Wanner)
        let y = b.y();
        assert!((y[0] - 0.7158270687).abs() < 1e-5 && (y[1] - 9.185535e-6).abs() < 1e-9, "{y:?}");
        assert!(b.stats.steps < 400, "{:?}", b.stats);
    }

    #[test]
    fn decic_completes_an_algebraic_start() {
        // y1' = -y1, 0 = y2 - 2 y1: y2 and both slopes follow from y1 = 1
        let mut f = Fun(|_, y: &[f64], yp: &[f64], r: &mut [f64]| {
            r[0] = yp[0] + y[0];
            r[1] = y[1] - 2.0 * y[0];
        });
        let (y, yp, res) = decic(&mut f, 0.0, &[1.0, 0.0], &[true, false], &[0.0, 0.0], &[false, false], 1e-12).unwrap();
        assert!((y[0] - 1.0).abs() < 1e-14 && (y[1] - 2.0).abs() < 1e-10 && (yp[0] + 1.0).abs() < 1e-10 && res < 1e-10, "{y:?} {yp:?} {res}");
    }
}
