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
    Ok(analysis::simulate(g, &Matrix::col_vec(u.to_vec()), &t, None)?.data.to_vec())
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
    let (g, fit) = arx_mimo(&[y.to_vec()], &[u.to_vec()], ts, &[vec![na]], &[vec![nb]], &[vec![nk]])?;
    Ok((g, fit[0]))
}

/// The MIMO ARX model A(q) y = B(q) u: output i is
/// y_i[k] + Σ_j Σ_{l=1..na_ij} a_ijl y_j[k-l] = Σ_j Σ_{l=0..nb_ij-1} b_ijl u_j[k-nk_ij-l],
/// each output fitted by least squares on its own. The model G = A⁻¹B is a transfer-function
/// matrix (with A diagonal, G_ij = B_ij / A_ii; otherwise through a state-space realization).
/// Returns the model and the simulation fit of each output.
pub fn arx_mimo(y: &[Vec<f64>], u: &[Vec<f64>], ts: f64, na: &[Vec<usize>], nb: &[Vec<usize>], nk: &[Vec<usize>]) -> Result<(Lti, Vec<f64>)> {
    let (ny, nu) = (y.len(), u.len());
    if nu == 0 {
        return Err(Error::msg("arx needs input data (a model with an input term)"));
    }
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("the sample time Ts must be a positive number"));
    }
    let n = y[0].len();
    for (i, row) in nb.iter().enumerate() {
        if row.iter().all(|&b| b == 0) {
            return Err(Error::msg(format!("output {} has no input terms: nb must be at least 1 somewhere in its row", i + 1)));
        }
    }
    // coefficients: a[i][j] (lags 1..na_ij), b[i][j] (lags nk_ij ..)
    let mut a = vec![vec![Vec::new(); ny]; ny];
    let mut b = vec![vec![Vec::new(); nu]; ny];
    for i in 0..ny {
        let npar: usize = na[i].iter().sum::<usize>() + nb[i].iter().sum::<usize>();
        let all: Vec<f64> = y.iter().chain(u).flatten().copied().collect();
        if all.iter().any(|v| !v.is_finite()) {
            return Err(Error::msg("the data contain NaN or Inf values"));
        }
        if n < 2 * npar + 4 {
            return Err(Error::msg(format!("too few samples ({n}) to estimate {npar} parameters")).hint("record a longer experiment"));
        }
        let start = na[i].iter().copied().chain((0..nu).map(|j| (nk[i][j] + nb[i][j]).saturating_sub(1))).max().unwrap_or(0);
        let rows = n - start;
        let mut phi = Matrix::zeros(rows, npar);
        let mut rhs = Matrix::zeros(rows, 1);
        for (r, k) in (start..n).enumerate() {
            let mut c = 0;
            for j in 0..ny {
                for l in 1..=na[i][j] {
                    phi.set(r, c, -y[j][k - l]);
                    c += 1;
                }
            }
            for j in 0..nu {
                for l in 0..nb[i][j] {
                    phi.set(r, c, u[j][k - nk[i][j] - l]);
                    c += 1;
                }
            }
            rhs.set(r, 0, y[i][k]);
        }
        let th = phi.solve(&rhs).map_err(|_| Error::msg("arx: the data do not excite the model (the regression is singular)").hint("use a richer input signal or lower orders"))?;
        let mut c = 0;
        for j in 0..ny {
            a[i][j] = th.data[c..c + na[i][j]].to_vec();
            c += na[i][j];
        }
        for j in 0..nu {
            b[i][j] = th.data[c..c + nb[i][j]].to_vec();
            c += nb[i][j];
        }
    }
    let diagonal = (0..ny).all(|i| (0..ny).all(|j| i == j || na[i][j] == 0));
    let g = if diagonal {
        let (mut nums, mut dens) = (Vec::new(), Vec::new());
        // column-major entries
        for j in 0..nu {
            for i in 0..ny {
                if nb[i][j] == 0 {
                    nums.push(vec![0.0]);
                    dens.push(vec![1.0]);
                    continue;
                }
                // positive powers of z: multiply through by z^m
                let m = na[i][i].max(nk[i][j] + nb[i][j] - 1);
                let mut den = vec![0.0; m + 1];
                den[0] = 1.0;
                den[1..=na[i][i]].copy_from_slice(&a[i][i]);
                let mut num = vec![0.0; m + 1];
                num[nk[i][j]..nk[i][j] + nb[i][j]].copy_from_slice(&b[i][j]);
                nums.push(num);
                dens.push(den);
            }
        }
        let mut g = Lti::tf_matrix(ny, nu, nums, dens, ts)?;
        // noise model H = A⁻¹ = diag(1/A_ii)
        let (mut hn, mut hd) = (Vec::new(), Vec::new());
        for j in 0..ny {
            for i in 0..ny {
                if i == j {
                    let mut num = vec![0.0; na[i][i] + 1];
                    num[0] = 1.0;
                    hn.push(num);
                    hd.push(std::iter::once(1.0).chain(a[i][i].iter().copied()).collect());
                } else {
                    hn.push(vec![0.0]);
                    hd.push(vec![1.0]);
                }
            }
        }
        if na.iter().enumerate().any(|(i, r)| r[i] > 0) {
            g.noise = Some(std::rc::Rc::new(Lti::tf_matrix(ny, ny, hn, hd, ts)?));
        }
        g
    } else {
        // realize [G H] together (H = A⁻¹: the noise enters like an input with B = I at lag 0)
        let be: Vec<Vec<Vec<f64>>> = b.iter().enumerate().map(|(i, row)| row.iter().cloned().chain((0..ny).map(|j| if i == j { vec![1.0] } else { Vec::new() })).collect()).collect();
        let nke: Vec<Vec<usize>> = nk.iter().map(|row| row.iter().copied().chain(std::iter::repeat_n(0, ny)).collect()).collect();
        let gh = arx_realize(&a, &be, &nke, ts)?;
        let rows: Vec<usize> = (0..ny).collect();
        let mut g = lti::minreal(&lti::index(&gh, &rows, &(0..nu).collect::<Vec<_>>())?, 1e-9)?.to_kind(lti::Kind::Tf)?;
        let h = lti::minreal(&lti::index(&gh, &rows, &(nu..nu + ny).collect::<Vec<_>>())?, 1e-9)?.to_kind(lti::Kind::Tf)?;
        g.noise = Some(std::rc::Rc::new(h));
        g
    };
    let yh = sim_mimo(&g, u, ts)?;
    Ok((g, (0..ny).map(|i| fit_percent(&y[i], &yh[i])).collect()))
}

/// A state-space realization of y[k] = −Σ_l A_l y[k−l] + Σ_l B_l u[k−l], with the state
/// the past outputs and inputs, as a transfer-function matrix.
fn arx_realize(a: &[Vec<Vec<f64>>], b: &[Vec<Vec<f64>>], nk: &[Vec<usize>], ts: f64) -> Result<Lti> {
    let (ny, nu) = (a.len(), b[0].len());
    let p = a.iter().flatten().map(Vec::len).max().unwrap_or(0);
    let r = (0..ny).flat_map(|i| (0..nu).map(move |j| (i, j))).map(|(i, j)| if b[i][j].is_empty() { 0 } else { nk[i][j] + b[i][j].len() - 1 }).max().unwrap_or(0);
    // A_l (ny×ny, l = 1..p) and B_l (ny×nu, l = 0..r)
    let al = |l: usize, i: usize, j: usize| a[i][j].get(l - 1).copied().unwrap_or(0.0);
    let bl = |l: usize, i: usize, j: usize| if l >= nk[i][j] { b[i][j].get(l - nk[i][j]).copied().unwrap_or(0.0) } else { 0.0 };
    let nx = p * ny + r * nu;
    let mut am = Matrix::zeros(nx, nx);
    let mut bm = Matrix::zeros(nx, nu);
    let mut cm = Matrix::zeros(ny, nx);
    let mut dm = Matrix::zeros(ny, nu);
    for i in 0..ny {
        for l in 1..=p {
            for j in 0..ny {
                cm.set(i, (l - 1) * ny + j, -al(l, i, j));
            }
        }
        for l in 1..=r {
            for j in 0..nu {
                cm.set(i, p * ny + (l - 1) * nu + j, bl(l, i, j));
            }
        }
        for j in 0..nu {
            dm.set(i, j, bl(0, i, j));
        }
    }
    // the newest past output y[k] = C x + D u, older ones shift down
    if p > 0 {
        for i in 0..ny {
            for c in 0..nx {
                am.set(i, c, cm.get(i, c));
            }
            for j in 0..nu {
                bm.set(i, j, dm.get(i, j));
            }
        }
        for l in 1..p {
            for i in 0..ny {
                am.set(l * ny + i, (l - 1) * ny + i, 1.0);
            }
        }
    }
    if r > 0 {
        for j in 0..nu {
            bm.set(p * ny + j, j, 1.0);
        }
        for l in 1..r {
            for j in 0..nu {
                am.set(p * ny + l * nu + j, p * ny + (l - 1) * nu + j, 1.0);
            }
        }
    }
    let g = lti::minreal(&Lti::ss(am, bm, cm, dm, ts)?, 1e-9)?;
    g.to_kind(lti::Kind::Tf)
}

/// Simulated outputs (one vector per output) of g for inputs u (one vector per input).
pub(crate) fn sim_mimo(g: &Lti, u: &[Vec<f64>], ts: f64) -> Result<Vec<Vec<f64>>> {
    let n = u[0].len();
    let t: Vec<f64> = (0..n).map(|k| k as f64 * ts).collect();
    let m = Matrix::new(n, u.len(), u.concat());
    let out = analysis::simulate(g, &m, &t, None)?;
    Ok((0..out.cols).map(|c| out.data[c * n..(c + 1) * n].to_vec()).collect())
}

/// The parameters θ of a multi-input model, per input j: the denominator after its leading
/// 1 (np_j values), then the numerator (nz_j + 1 values).
fn split<'a>(th: &'a [f64], np: &[usize], nz: &[usize]) -> Vec<(Vec<f64>, &'a [f64])> {
    let mut at = 0;
    np.iter()
        .zip(nz)
        .map(|(&p, &z)| {
            let den: Vec<f64> = std::iter::once(1.0).chain(th[at..at + p].iter().copied()).collect();
            let num = &th[at + p..at + p + z + 1];
            at += p + z + 1;
            (den, num)
        })
        .collect()
}

/// G = num/den with an input delay of `tau` seconds.
fn delayed(num: &[f64], den: &[f64], tau: f64) -> Result<Lti> {
    let g = Lti::tf(num, den, 0.0)?;
    if tau > 0.0 { g.with_delays(vec![tau], vec![]) } else { Ok(g) }
}

/// The squared simulation error of y = Σ_j G_j u_j and the residuals (None if a G_j is unstable).
fn cost(y: &[f64], u: &[Vec<f64>], ts: f64, th: &[f64], np: &[usize], nz: &[usize], tau: &[f64]) -> Option<(f64, Vec<f64>)> {
    let mut r = y.to_vec();
    for (((den, num), uj), &dj) in split(th, np, nz).into_iter().zip(u).zip(tau) {
        let g = delayed(num, &den, dj).ok()?;
        if !analysis::is_stable(&g).ok()? {
            return None;
        }
        for (rk, v) in r.iter_mut().zip(sim(&g, uj, ts).ok()?) {
            *rk -= v;
        }
    }
    Some((r.iter().map(|v| v * v).sum(), r))
}

/// Numerator coefficients (degree nz_j for input j) that best fit the data for fixed denominators.
fn fit_numerator(y: &[f64], u: &[Vec<f64>], ts: f64, dens: &[Vec<f64>], nz: &[usize], tau: &[f64]) -> Result<Vec<Vec<f64>>> {
    let ncol: usize = nz.iter().map(|z| z + 1).sum();
    let mut phi = Matrix::zeros(y.len(), ncol);
    let mut c = 0;
    for (((den, &z), uj), &dj) in dens.iter().zip(nz).zip(u).zip(tau) {
        for i in 0..=z {
            let mut num = vec![0.0; z + 1 - i];
            num[0] = 1.0; // s^(z - i)
            for (r, v) in sim(&delayed(&num, den, dj)?, uj, ts)?.into_iter().enumerate() {
                phi.set(r, c, v);
            }
            c += 1;
        }
    }
    let th = phi.solve(&Matrix::col_vec(y.to_vec()))?.data;
    let mut at = 0;
    Ok(nz.iter().map(|&z| {
        let v = th[at..at + z + 1].to_vec();
        at += z + 1;
        v
    }).collect())
}

/// A continuous transfer function with `np` poles and `nz` zeros fitted to sampled data
/// (zero-order-hold input), by output-error Levenberg–Marquardt from an ARX start.
pub fn tfest(y: &[f64], u: &[f64], ts: f64, np: usize, nz: usize) -> Result<(Lti, f64)> {
    check_data(y, u, ts, np + nz + 1)?;
    let (g, fit) = tfest_miso(y, &[u.to_vec()], ts, &[np], &[nz], &[0.0])?;
    Ok((g.into_iter().next().unwrap_or_else(|| Lti::gain(0.0, 0.0)), fit))
}

/// One output of a MIMO model: G_j (np_j poles, nz_j zeros) for each input, fitted together
/// to y = Σ_j G_j u_j by output-error Levenberg–Marquardt, from ARX and real-pole starts.
/// `tau` holds each input's known delay in seconds (G_j e^{−s τ_j}; the returned G_j carry it).
pub fn tfest_miso(y: &[f64], u: &[Vec<f64>], ts: f64, np: &[usize], nz: &[usize], tau: &[f64]) -> Result<(Vec<Lti>, f64)> {
    if np.contains(&0) {
        return Err(Error::msg("the number of poles must be at least 1"));
    }
    if np.iter().zip(nz).any(|(p, z)| z > p) {
        return Err(Error::msg("tfest estimates proper models: use at most as many zeros as poles"));
    }
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("the sample time Ts must be a positive number"));
    }
    let npar: usize = np.iter().zip(nz).map(|(p, z)| p + z + 1).sum();
    if y.len() < 2 * npar + 4 {
        return Err(Error::msg(format!("too few samples ({}) to estimate {npar} parameters", y.len())).hint("record a longer experiment"));
    }
    if y.iter().chain(u.iter().flatten()).any(|v| !v.is_finite()) {
        return Err(Error::msg("the data contain NaN or Inf values"));
    }
    let nu = u.len();
    // starting denominators: ARX converted to continuous time, and spreads of real poles
    let mut starts: Vec<Vec<Vec<f64>>> = Vec::new();
    if np.iter().all(|&p| p == np[0]) {
        let p = np[0];
        // the inputs shifted by the whole samples of their delays, so that the start has no delay
        let ush: Vec<Vec<f64>> = u
            .iter()
            .zip(tau)
            .map(|(uj, d)| {
                let sh = (d / ts + 1e-9).floor() as usize;
                (0..uj.len()).map(|k| if k >= sh { uj[k - sh] } else { 0.0 }).collect()
            })
            .collect();
        if let Ok((gd, _)) = arx_mimo(&[y.to_vec()], &ush, ts, &[vec![p]], &[vec![p; nu]], &[vec![1; nu]]) {
            let dens: Vec<Vec<f64>> = (0..nu)
                .filter_map(|j| {
                    let (num, den) = gd.tf_entry(0, j).ok()?;
                    let gc = lti::d2c(&Lti::tf(&num, &den, ts).ok()?, "zoh").ok()?;
                    let (_, den) = gc.tf_data().ok()?;
                    (den.len() == p + 1 && den.iter().all(|v| v.is_finite())).then_some(den)
                })
                .collect();
            if dens.len() == nu {
                starts.push(dens);
            }
        }
    }
    let span = y.len() as f64 * ts;
    let (wlo, whi) = (2.0 * std::f64::consts::PI / span, std::f64::consts::PI / ts);
    for frac in [0.25, 0.5, 0.75] {
        let w0 = (wlo.ln() + frac * (whi.ln() - wlo.ln())).exp();
        starts.push(
            np.iter()
                .map(|&p| {
                    let mut den = vec![1.0];
                    for _ in 0..p {
                        den = super::poly::mul(&den, &[1.0, w0]);
                    }
                    den
                })
                .collect(),
        );
    }
    let mut best: Option<(f64, Vec<f64>)> = None;
    for dens in starts {
        let Ok(nums) = fit_numerator(y, u, ts, &dens, nz, tau) else { continue };
        let th: Vec<f64> = dens.iter().zip(nums).flat_map(|(d, n)| d[1..].iter().copied().chain(n).collect::<Vec<_>>()).collect();
        if let Some((c, _)) = cost(y, u, ts, &th, np, nz, tau) {
            if best.as_ref().is_none_or(|b| c < b.0) {
                best = Some((c, th));
            }
        }
    }
    let (mut c0, mut th) = best.ok_or_else(|| Error::msg("tfest could not find a stable starting model").hint("check the data, or try fewer poles"))?;
    // Levenberg–Marquardt on the simulation error
    let mut lambda = 1e-3;
    for _ in 0..200 {
        let Some((_, r)) = cost(y, u, ts, &th, np, nz, tau) else { break };
        let mut jac = Matrix::zeros(y.len(), npar);
        for i in 0..npar {
            let h = 1e-6 * th[i].abs().max(1e-3);
            let mut tp = th.clone();
            tp[i] += h;
            let Some((_, rp)) = cost(y, u, ts, &tp, np, nz, tau) else { continue };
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
            match cost(y, u, ts, &tn, np, nz, tau) {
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
    let gs: Vec<Lti> = split(&th, np, nz).into_iter().zip(tau).map(|((den, num), &dj)| delayed(num, &den, dj)).collect::<Result<_>>()?;
    let mut yh = vec![0.0; y.len()];
    for (g, uj) in gs.iter().zip(u) {
        for (a, b) in yh.iter_mut().zip(sim(g, uj, ts)?) {
            *a += b;
        }
    }
    Ok((gs, fit_percent(y, &yh)))
}
