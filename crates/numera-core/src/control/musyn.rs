//! μ-synthesis by D–K iteration: alternate an H∞ synthesis on the plant scaled by D(s)
//! (K step) with a μ analysis of the closed loop whose optimal scalings d(ω) are fitted by
//! stable minimum-phase transfer functions (D step). Real parameters are treated as
//! complex in the synthesis (complex μ-synthesis); the final robust performance is
//! reported with the mixed real/complex bound.

#![allow(clippy::needless_range_loop)]

use super::lti::{self, Lti};
use super::mu::{self, Block, BlockKind, CMat};
use super::robust;
use super::uncertain::Rand;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

pub struct Iteration {
    pub gamma: f64,
    pub mu_peak: f64,
    pub order: usize,
}

pub struct Musyn {
    pub k: Lti,
    pub cl: Lti,
    /// robust performance: μ peak of the final closed loop (mixed bound if real blocks)
    pub perf: f64,
    pub history: Vec<Iteration>,
}

/// A stable minimum-phase scaling d(s) = c Π (s + z_i)/(s + p_i) fitted to |d(jω)| = e^{g(ω)}.
fn fit_scaling(w: &[f64], g: &[f64], ts: f64) -> Result<Lti> {
    // continuous fit at the (Tustin-warped) frequencies
    let wc: Vec<f64> = if ts > 0.0 { w.iter().map(|x| 2.0 / ts * (x * ts / 2.0).min(1.5).tan()).collect() } else { w.to_vec() };
    let pts: Vec<(f64, f64)> = wc.iter().zip(g).filter(|(x, y)| **x > 0.0 && y.is_finite()).map(|(x, y)| (*x, *y)).collect();
    let mean = pts.iter().map(|p| p.1).sum::<f64>() / pts.len().max(1) as f64;
    let model = |th: &[f64], x: f64| -> f64 {
        let n = (th.len() - 1) / 2;
        let mut v = th[0];
        for i in 0..n {
            let (z, p) = (th[1 + 2 * i].exp(), th[2 + 2 * i].exp());
            v += 0.5 * ((x * x + z * z).ln() - (x * x + p * p).ln());
        }
        v
    };
    let cost = |th: &[f64]| pts.iter().map(|&(x, y)| (model(th, x) - y).powi(2)).sum::<f64>();
    let lm = |mut th: Vec<f64>| -> Vec<f64> {
        let np = th.len();
        let mut c = cost(&th);
        let mut lam = 1e-2;
        for _ in 0..80 {
            let r: Vec<f64> = pts.iter().map(|&(x, y)| model(&th, x) - y).collect();
            let mut jac = vec![vec![0.0; np]; pts.len()];
            for j in 0..np {
                let mut t2 = th.clone();
                t2[j] += 1e-6;
                for (i, &(x, _)) in pts.iter().enumerate() {
                    jac[i][j] = (model(&t2, x) - model(&th, x)) / 1e-6;
                }
            }
            let mut a = Matrix::zeros(np, np);
            let mut b = Matrix::zeros(np, 1);
            for i in 0..pts.len() {
                for p in 0..np {
                    b.set(p, 0, b.get(p, 0) - jac[i][p] * r[i]);
                    for q in 0..np {
                        a.set(p, q, a.get(p, q) + jac[i][p] * jac[i][q]);
                    }
                }
            }
            let mut moved = false;
            for _ in 0..10 {
                let mut m = a.clone();
                for p in 0..np {
                    m.set(p, p, m.get(p, p) * (1.0 + lam) + 1e-12);
                }
                if let Ok(step) = super::la::solve(&m, &b) {
                    let t2: Vec<f64> = th.iter().zip(&step.data).map(|(x, d)| (x + d).clamp(-40.0, 40.0)).collect();
                    let c2 = cost(&t2);
                    if c2 < c {
                        moved = (c - c2) > 1e-12 * c.max(1e-300);
                        th = t2;
                        c = c2;
                        lam = (lam / 3.0).max(1e-9);
                        break;
                    }
                }
                lam *= 10.0;
            }
            if !moved {
                break;
            }
        }
        th
    };
    let (lo, hi) = (pts.first().map_or(1.0, |p| p.0).ln(), pts.last().map_or(1.0, |p| p.0).ln());
    let rms = |th: &[f64]| (cost(th) / pts.len().max(1) as f64).sqrt();
    let mut best = vec![mean];
    if pts.len() >= 4 && rms(&best) > 0.05 {
        // first order: coarse search over (z, p), then refine
        let cands: Vec<f64> = (0..7).map(|i| lo + (hi - lo) * i as f64 / 6.0).collect();
        let mut b1 = (f64::INFINITY, vec![]);
        for &z in &cands {
            for &p in &cands {
                if z == p {
                    continue;
                }
                let mut th = vec![0.0, z, p];
                th[0] = mean - pts.iter().map(|&(x, _)| model(&th, x)).sum::<f64>() / pts.len() as f64;
                let c = cost(&th);
                if c < b1.0 {
                    b1 = (c, th);
                }
            }
        }
        let t1 = lm(b1.1);
        if rms(&t1) < rms(&best) {
            best = t1;
        }
        if rms(&best) > 0.05 && pts.len() >= 6 {
            let mut b2 = (f64::INFINITY, vec![]);
            for &z in &cands {
                for &p in &cands {
                    if z == p {
                        continue;
                    }
                    let mut th = best.clone();
                    if th.len() == 1 {
                        th.extend([lo, lo]);
                    }
                    th.extend([z, p]);
                    th[0] = 0.0;
                    th[0] = mean - pts.iter().map(|&(x, _)| model(&th, x)).sum::<f64>() / pts.len() as f64;
                    let c = cost(&th);
                    if c < b2.0 {
                        b2 = (c, th);
                    }
                }
            }
            let t2 = lm(b2.1);
            if rms(&t2) < 0.8 * rms(&best) {
                best = t2;
            }
        }
    }
    let n = (best.len() - 1) / 2;
    let mut num = vec![best[0].exp()];
    let mut den = vec![1.0];
    for i in 0..n {
        num = super::poly::mul(&num, &[1.0, best[1 + 2 * i].exp()]);
        den = super::poly::mul(&den, &[1.0, best[2 + 2 * i].exp()]);
    }
    let d = Lti::tf(&num, &den, 0.0)?;
    if ts > 0.0 { lti::c2d(&d, ts, "tustin") } else { Ok(d) }
}

/// diag(d_1, …) as one system with a channel per entry.
fn diag(ds: &[Lti], ts: f64) -> Result<Lti> {
    if ds.is_empty() {
        return Ok(Lti::gain_matrix(&Matrix::zeros(0, 0), ts));
    }
    lti::append(ds)
}

pub fn musyn(p: &Lti, ny: usize, nu: usize, max_iter: usize, rnd: &mut Rand) -> Result<Musyn> {
    let u = mu::unc_of(p)?;
    let ts = p.ts;
    let full = u.plant(ts)?; // inputs [w; d; u], outputs [z; e; y]
    let (nw, nz) = u.nwz();
    let (pout, pin) = u.io();
    if ny == 0 || nu == 0 || ny >= pout || nu >= pin {
        return Err(Error::msg(format!("musyn: the plant has {pout} outputs and {pin} inputs; the last {ny} outputs (measurements) and {nu} inputs (controls) must leave at least one of each for performance")));
    }
    let (ne, nd) = (pout - ny, pin - nu);
    let mut blocks: Vec<Block> = mu::blocks_of(u)
        .into_iter()
        .map(|b| if b.kind == BlockKind::Real { Block { kind: BlockKind::Scalar, ..b } } else { b })
        .collect();
    blocks.push(Block { kind: BlockKind::Full, w: (nw..nw + nd).collect(), z: (nz..nz + ne).collect() });
    let prm = mu::params(&blocks);
    let perf_idx = prm.len() - 1;
    let mut wgrid = mu::grid(&full)?;
    if ts > 0.0 {
        let wn = std::f64::consts::PI / ts;
        wgrid.retain(|x| *x < 0.98 * wn);
    }
    let mut scalings: Vec<Lti> = vec![Lti::gain(1.0, ts); prm.len()];
    let mut history = Vec::new();
    let mut best: Option<(f64, Lti, Lti)> = None;
    let mut warm: Vec<Option<Vec<f64>>> = vec![None; wgrid.len()];
    let mut stalls = 0;
    for _ in 0..max_iter.max(1) {
        // K step: H∞ synthesis on diag(D, I) P diag(D⁻¹, I)
        let mut left = vec![Lti::gain(1.0, ts); nz + ne + ny];
        let mut right = vec![Lti::gain(1.0, ts); nw + nd + nu];
        for (k, (zs, ws)) in prm.iter().enumerate() {
            if k == perf_idx {
                continue;
            }
            for &i in zs {
                left[i] = scalings[k].clone();
            }
            for &j in ws {
                right[j] = lti::inverse(&scalings[k])?;
            }
        }
        let pd = lti::series(&lti::series(&diag(&right, ts)?, &full)?, &diag(&left, ts)?)?;
        let pd = lti::minreal(&pd.to_kind(lti::Kind::Ss)?, 1e-9)?;
        let (k, _, gamma) = match robust::hinfsyn(&pd, ny, nu, None) {
            Ok(r) => r,
            Err(e) if best.is_some() => {
                let _ = e;
                break;
            }
            Err(e) => return Err(e),
        };
        // D step: μ of the unscaled closed loop, with its optimal scalings
        let cl = robust::lft(&full, &k)?;
        let mut peak = 0.0f64;
        let mut logs: Vec<Vec<f64>> = vec![Vec::new(); prm.len()];
        for (i, &wi) in wgrid.iter().enumerate() {
            let m = mu::cmat_at(&cl, wi)?;
            let (ub, x) = mu::mu_upper(&m, &blocks, warm[i].as_deref())?;
            warm[i] = Some(x.clone());
            peak = peak.max(ub);
            for kk in 0..prm.len() {
                logs[kk].push(x[kk] - x[perf_idx]);
            }
        }
        let order = k.ss_data().map(|d| d.0.rows).unwrap_or(0);
        history.push(Iteration { gamma, mu_peak: peak, order });
        let improved = best.as_ref().is_none_or(|b| peak < 0.99 * b.0);
        if best.as_ref().is_none_or(|b| peak < b.0) {
            best = Some((peak, k, cl));
        }
        if improved {
            stalls = 0;
        } else {
            stalls += 1;
            if stalls >= 2 {
                break;
            }
        }
        for kk in 0..prm.len() {
            if kk != perf_idx {
                scalings[kk] = fit_scaling(&wgrid, &logs[kk], ts)?;
            }
        }
    }
    let (_, k, cl) = best.ok_or_else(|| Error::msg("musyn found no controller"))?;
    // robust performance of the final loop with the true (mixed) structure
    let true_blocks = {
        let mut b = mu::blocks_of(u);
        b.push(Block { kind: BlockKind::Full, w: (nw..nw + nd).collect(), z: (nz..nz + ne).collect() });
        b
    };
    let mut perf = 0.0f64;
    let real = true_blocks.iter().any(|b| b.kind == BlockKind::Real);
    for &wi in &wgrid {
        let m: CMat = mu::cmat_at(&cl, wi)?;
        let v = if real { mu::mu_upper_mixed(&m, &true_blocks)? } else { mu::mu_upper(&m, &true_blocks, None)?.0 };
        perf = perf.max(v);
    }
    let _ = rnd;
    let ucl = robust::lft(p, &k)?;
    Ok(Musyn { k, cl: ucl, perf, history })
}
