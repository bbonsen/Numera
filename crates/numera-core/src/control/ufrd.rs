//! Uncertain frequency-response data (`frd(usys, w)`): the response of the uncertain system's
//! LFT core P (inputs [w; u], outputs [z; y]) at a list of frequencies, closed through the
//! same uncertain blocks. Instances are computed frequency by frequency,
//! F(Δ) = P22 + P21 Δ (I − P11 Δ)⁻¹ P12, and the robust analyses (`robstab`, `wcgain`,
//! `robgain`) use μ at the data's frequencies only, as MATLAB does for ufrd models: nothing
//! between the frequencies is checked, and the nominal system is taken to be stable.

use super::frd::{self, cmul, csolve, Frd};
use super::la;
use super::lti::{Lti, Model};
use super::mu::{self, BlockKind, CMat, Margin};
use super::uncertain::{self, Rand, Unc, Val};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// `frd(usys, w)`: keep the uncertain blocks, replace the core by its response at w.
pub fn from_unc(g: &Lti, w: &[f64]) -> Result<Lti> {
    if g.has_delay() {
        return Err(Error::msg("uncertain systems with time delays are not supported").hint("approximate the delay with pade(sys, N) first"));
    }
    let g = uncertain::as_lft(g)?;
    let u = mu::unc_of(&g)?;
    let p = frd::from_sys(&u.plant(g.ts)?, w)?;
    let f = frd::data(&p).ok_or_else(|| Error::msg("internal: frd data missing"))?.clone();
    let (r, c) = (u.d.rows, u.d.cols);
    let out = Unc { a: Matrix::zeros(0, 0), b: Matrix::zeros(0, c), c: Matrix::zeros(r, 0), d: Matrix::zeros(r, c), occ: u.occ.clone(), atoms: u.atoms.clone(), data: Some(Box::new(f)) };
    Ok(Lti { model: Model::Unc(Box::new(out)), ts: g.ts, in_delay: Vec::new(), out_delay: Vec::new(), noise: None, io_delay: Vec::new() })
}

fn data(u: &Unc) -> &Frd {
    u.data.as_deref().expect("ufrd data")
}

fn at(f: &Frd, k: usize) -> CMat {
    CMat { re: f.re[k].clone(), im: f.im[k].clone() }
}

fn sub(m: &CMat, r0: usize, r1: usize, c0: usize, c1: usize) -> CMat {
    CMat { re: la::part(&m.re, r0, r1, c0, c1), im: la::part(&m.im, r0, r1, c0, c1) }
}

/// Δ(jw) for the given values scaled by t: block diagonal in occurrence order, nw × nz.
fn delta_at(u: &Unc, vals: &[Val], t: f64, w: f64) -> Result<CMat> {
    let (nw, nz) = u.nwz();
    let (mut re, mut im) = (Matrix::zeros(nw, nz), Matrix::zeros(nw, nz));
    let (mut wi, mut zi) = (0, 0);
    for &k in &u.occ {
        let (r, c) = u.atoms[k].size();
        match &vals[k] {
            Val::Real(d) => {
                for q in 0..r.min(c) {
                    re.set(wi + q, zi + q, d * t);
                }
            }
            Val::Dyn(g) => {
                let (gr, gi) = super::analysis::freq_matrix(g, w)?;
                for i in 0..r {
                    for j in 0..c {
                        re.set(wi + i, zi + j, gr.get(i, j) * t);
                        im.set(wi + i, zi + j, gi.get(i, j) * t);
                    }
                }
            }
        }
        wi += r;
        zi += c;
    }
    Ok(CMat { re, im })
}

/// The closed response at data point k: P22 + P21 Δ (I − P11 Δ)⁻¹ P12.
fn closed_at(u: &Unc, k: usize, vals: &[Val], t: f64) -> Result<CMat> {
    let f = data(u);
    let (nw, nz) = u.nwz();
    let (p, m) = u.io();
    let pm = at(f, k);
    let d = delta_at(u, vals, t, f.w[k])?;
    let pair = |c: &CMat| (c.re.clone(), c.im.clone());
    let (p11, p12, p21, p22) = (pair(&sub(&pm, 0, nz, 0, nw)), pair(&sub(&pm, 0, nz, nw, nw + m)), pair(&sub(&pm, nz, nz + p, 0, nw)), pair(&sub(&pm, nz, nz + p, nw, nw + m)));
    if nw == 0 {
        return Ok(CMat { re: p22.0, im: p22.1 });
    }
    let dd = pair(&d);
    let pd = cmul(&p11, &dd)?;
    let lhs = (la::sub(&la::eye(nz), &pd.0), la::scale(&pd.1, -1.0));
    let x = csolve(&lhs, &p12)?;
    if x.0.data.iter().any(|v| !v.is_finite()) {
        // the loop is singular here: an infinite response
        return Ok(CMat { re: Matrix::filled(p, m, f64::INFINITY), im: Matrix::zeros(p, m) });
    }
    let y = cmul(&p21, &cmul(&dd, &x)?)?;
    Ok(CMat { re: la::add(&p22.0, &y.0), im: la::add(&p22.1, &y.1) })
}

/// One instance of the uncertain frd model as an frd model.
pub fn instance(u: &Unc, ts: f64, vals: &[Val], t: f64) -> Result<Lti> {
    let f = data(u);
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for k in 0..f.w.len() {
        let c = closed_at(u, k, vals, t)?;
        re.push(c.re);
        im.push(c.im);
    }
    frd::new(f.w.clone(), re, im, ts)
}

/// Largest gain of an instance over the data's frequencies (Inf where I − P11 Δ is singular).
fn peak(u: &Unc, vals: &[Val], t: f64) -> Result<(f64, f64)> {
    let all: Vec<usize> = (0..data(u).w.len()).collect();
    peak_on(u, vals, t, &all)
}

/// As [`peak`], over the data points `ks` only.
fn peak_on(u: &Unc, vals: &[Val], t: f64, ks: &[usize]) -> Result<(f64, f64)> {
    let f = data(u);
    let mut best = (0.0f64, f.w[ks.first().copied().unwrap_or(0)]);
    for &k in ks {
        let c = closed_at(u, k, vals, t)?;
        let s = if c.re.data.iter().chain(c.im.data.iter()).all(|v| v.is_finite()) { c.top_sv()?.0 } else { f64::INFINITY };
        if s > best.0 {
            best = (s, f.w[k]);
        }
    }
    Ok(best)
}

fn mixed(u: &Unc) -> bool {
    mu::blocks_of(u).iter().any(|b| b.kind == BlockKind::Real)
}

/// Robust stability margin at the data's frequencies: 1/μ upper bound (guaranteed there) and
/// 1/μ lower bound, whose perturbation makes I − P11 Δ singular at the critical frequency.
pub fn robstab(g: &Lti, rnd: &mut Rand) -> Result<Margin> {
    let u = mu::unc_of(g)?;
    let f = data(u);
    let (nw, nz) = u.nwz();
    let blocks = mu::blocks_of(u);
    let real = mixed(u);
    // the complex bound everywhere (cheap), then the mixed one, largest first, only where the
    // complex bound is above the best mixed value so far (the mixed bound is never larger)
    let mut ubs = Vec::with_capacity(f.w.len());
    for k in 0..f.w.len() {
        ubs.push(mu::mu_upper(&sub(&at(f, k), 0, nz, 0, nw), &blocks, None)?.0);
    }
    let mut best = (0.0f64, 0usize);
    let mut order: Vec<(f64, usize)> = ubs.iter().copied().zip(0..).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    for &(cub, k) in &order {
        if cub <= best.0 {
            break;
        }
        let v = if real { mu::mu_upper_mixed(&sub(&at(f, k), 0, nz, 0, nw), &blocks)? } else { cub };
        ubs[k] = v;
        if v > best.0 {
            best = (v, k);
        }
    }
    let lower = if best.0 <= 0.0 { f64::INFINITY } else { 1.0 / best.0 };
    let wk = f.w[best.1];
    if !lower.is_finite() {
        return Ok(Margin { lower, upper: f64::INFINITY, freq: wk, worst: None });
    }
    // the destabilizing perturbation: the largest μ lower bound among the frequencies where
    // the upper bound is highest (the two peaks need not be at the same frequency)
    let mut order: Vec<(f64, usize)> = ubs.iter().copied().zip(0..).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut lb, mut d, mut wk) = (0.0f64, None, wk);
    for &(ub, k) in order.iter().take(12) {
        if ub <= lb {
            break;
        }
        let m11 = sub(&at(f, k), 0, nz, 0, nw);
        let (_, x) = mu::mu_upper(&m11, &blocks, None)?;
        let (l, dk) = mu::mu_lower(&m11, &blocks, &x, rnd)?;
        if l > lb {
            (lb, d, wk) = (l, Some(dk), f.w[k]);
        }
    }
    // with real parameters alone μ's lower bound is usually zero at any single frequency (they
    // make I − P11 Δ singular only between the data's frequencies): then nothing is found
    let Some(d) = d.filter(|_| lb > 1e-8 * best.0.max(1.0)) else {
        return Ok(Margin { lower, upper: f64::INFINITY, freq: wk, worst: None });
    };
    // d is a unit-size direction; scaled by t = 1/lb it makes I − P11 Δ singular at wk
    let vals = mu::vals_from_delta(u, &d, wk, g.ts)?;
    let upper = 1.0 / lb;
    Ok(Margin { lower: lower.min(upper), upper, freq: wk, worst: Some((vals, upper)) })
}

/// The candidate perturbation with the largest peak gain over the data, and that gain.
pub fn worst_instance(g: &Lti, rnd: &mut Rand) -> Result<(Vec<Val>, f64)> {
    let u = mu::unc_of(g)?;
    let zero = vec![Val::Real(0.0); u.atoms.len()];
    let (nom, wn) = peak(u, &zero, 0.0)?;
    worst_near(g, (nom, zero), wn, nom, rnd)
}

/// Improves `best` with candidate perturbations built from the μ lower bound's direction at the
/// frequency `wk` (outputs scaled by 1/γ).
fn worst_near(g: &Lti, mut best: (f64, Vec<Val>), wk: f64, gamma: f64, rnd: &mut Rand) -> Result<(Vec<Val>, f64)> {
    let u = mu::unc_of(g)?;
    let f = data(u);
    let wn = wk;
    let kn = f.w.iter().position(|&x| x == wn).unwrap_or(0);
    let pblocks = mu::with_perf(&mu::blocks_of(u), u);
    let mm = mu::perf_scaled(&at(f, kn), u, 1.0, gamma.max(1e-12));
    let (_, x) = mu::mu_upper(&mm, &pblocks, None)?;
    let (_, d) = mu::mu_lower(&mm, &pblocks, &x, rnd)?;
    let (nw, nz) = u.nwz();
    let crit = Some((sub(&d, 0, nw, 0, nz), wn));
    for v in mu::candidates(u, g.ts, crit, rnd, 30)? {
        let v: Vec<Val> = v
            .into_iter()
            .zip(&u.atoms)
            .map(|(x, at)| match x {
                Val::Real(d) => {
                    let (lo, hi) = at.delta_range();
                    Val::Real(d.clamp(lo, hi))
                }
                other => other,
            })
            .collect();
        let gi = peak(u, &v, 1.0)?.0;
        if gi > best.0 {
            best = (gi, v);
        }
    }
    Ok((best.1, best.0))
}

/// Does the μ bound with a performance block stay below 1 at this point (uncertainty scaled by
/// α, outputs by 1/γ)?
fn perf_ok(u: &Unc, m: &CMat, alpha: f64, gamma: f64, real: bool) -> Result<bool> {
    let pblocks = mu::with_perf(&mu::blocks_of(u), u);
    let mm = mu::perf_scaled(m, u, alpha, gamma);
    if real { mu::mixed_below_one(&mm, &pblocks, None) } else { Ok(mu::mu_upper(&mm, &pblocks, None)?.0 < 1.0) }
}

/// Worst-case gain at the data's frequencies: lower bound from explicit perturbations, upper
/// bound from μ with a performance block at each frequency.
pub fn wcgain(g: &Lti, rnd: &mut Rand) -> Result<Margin> {
    let u = mu::unc_of(g)?;
    let f = data(u);
    let stab = robstab(g, rnd)?;
    if stab.lower <= 1.0 && stab.upper <= 1.0 {
        return Ok(Margin { lower: f64::INFINITY, upper: f64::INFINITY, freq: stab.freq, worst: stab.worst });
    }
    let (wv, lower) = worst_instance(g, rnd)?;
    let wpk0 = peak(u, &wv, 1.0)?.1;
    let real = mixed(u);
    // the smallest γ with μ < 1 at point k (None: γ = floor already passes), bisected
    let gamma_at = |m: &CMat, mixed: bool, floor: f64, cap: Option<f64>| -> Result<Option<f64>> {
        if perf_ok(u, m, 1.0, floor, mixed)? {
            return Ok(None);
        }
        let (mut lo, mut hi) = (floor, cap.unwrap_or(floor * 2.0));
        let mut tries = 0;
        while !perf_ok(u, m, 1.0, hi, mixed)? {
            lo = hi;
            hi *= 2.0;
            tries += 1;
            if tries > 40 {
                return Ok(Some(f64::INFINITY));
            }
        }
        for _ in 0..14 {
            let mid = 0.5 * (lo + hi);
            if perf_ok(u, m, 1.0, mid, mixed)? { hi = mid } else { lo = mid }
        }
        Ok(Some(hi))
    };
    // the complex bound everywhere, then the mixed bound, largest first, where it could still
    // raise the result
    let floor0 = lower.max(1e-12) * 1.001;
    let mut cb: Vec<(f64, usize)> = Vec::with_capacity(f.w.len());
    for k in 0..f.w.len() {
        cb.push((gamma_at(&at(f, k), false, floor0, None)?.unwrap_or(lower), k));
    }
    cb.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut upper, mut wpk) = (lower, wpk0);
    for (gc, k) in cb {
        if gc <= upper {
            break;
        }
        let gk = if real { gamma_at(&at(f, k), true, upper.max(1e-12) * 1.001, Some(gc * 1.0001))?.unwrap_or(upper) } else { gc };
        if !gk.is_finite() {
            return Ok(Margin { lower, upper: f64::INFINITY, freq: f.w[k], worst: Some((wv, 1.0)) });
        }
        if gk > upper {
            upper = gk;
            wpk = f.w[k];
        }
    }
    // a second search for the worst perturbation where the upper bound peaks
    let (wv, lower) = if upper > lower * 1.01 && wpk != wpk0 { worst_near(g, (lower, wv), wpk, upper, rnd)? } else { (wv, lower) };
    Ok(Margin { lower, upper: upper.max(lower), freq: wpk, worst: Some((wv, 1.0)) })
}

/// Robust gain margin at the data's frequencies for the bound γ.
pub fn robgain(g: &Lti, gamma: f64, rnd: &mut Rand) -> Result<Margin> {
    let u = mu::unc_of(g)?;
    let f = data(u);
    if gamma.is_nan() || gamma <= 0.0 {
        return Err(Error::msg("the gain bound must be positive"));
    }
    let zero = vec![Val::Real(0.0); u.atoms.len()];
    if peak(u, &zero, 0.0)?.0 >= gamma {
        return Ok(Margin { lower: 0.0, upper: 0.0, freq: f64::NAN, worst: Some((zero, 0.0)) });
    }
    let stab = robstab(g, rnd)?;
    let real = mixed(u);
    let cap = if stab.lower.is_finite() { stab.lower } else { 1e4 };
    // the largest α ≤ cap with μ < 1 at point k (None: cap passes), bisected
    let alpha_at = |m: &CMat, mixed: bool, cap: f64| -> Result<Option<f64>> {
        if perf_ok(u, m, cap, gamma, mixed)? {
            return Ok(None);
        }
        let (mut lo, mut hi) = (0.0, cap);
        for _ in 0..14 {
            let mid = 0.5 * (lo + hi);
            if perf_ok(u, m, mid, gamma, mixed)? { lo = mid } else { hi = mid }
        }
        Ok(Some(lo))
    };
    // the complex bound everywhere, then the mixed bound, smallest first, where it could lower the result
    let mut cb: Vec<(f64, usize)> = Vec::with_capacity(f.w.len());
    for k in 0..f.w.len() {
        cb.push((alpha_at(&at(f, k), false, cap)?.unwrap_or(cap), k));
    }
    cb.sort_by(|a, b| a.0.total_cmp(&b.0));
    // the perturbation search below looks where μ says γ is closest: any perturbation it finds
    // reaches γ there, so its size is still an upper bound
    let near: Vec<usize> = cb.iter().take(16).map(|c| c.1).collect();
    let (mut lower, mut wpk) = (cap, stab.freq);
    for (ac, k) in cb {
        if ac >= lower {
            break;
        }
        let ak = if real { alpha_at(&at(f, k), true, lower)?.unwrap_or(lower) } else { ac };
        if ak < lower {
            lower = ak;
            wpk = f.w[k];
        }
    }
    // perturbations that reach γ (or make the loop singular)
    let tmax = if stab.upper.is_finite() { stab.upper } else { (4.0 * lower).clamp(2.0, 1e4) };
    let mut best: Option<(Vec<Val>, f64)> = stab.worst.clone().filter(|w| w.1 <= tmax);
    for v in mu::candidates(u, g.ts, None, rnd, 10)? {
        let lim = best.as_ref().map_or(tmax, |b| b.1);
        let mut ok = |t: f64| -> Result<bool> { Ok(peak_on(u, &v, t, &near)?.0 < gamma) };
        if let Some(t) = mu::first_failure(&mut ok, lim)? {
            if best.as_ref().is_none_or(|b| t < b.1) {
                best = Some((v, t));
            }
        }
    }
    let upper = best.as_ref().map_or(f64::INFINITY, |b| b.1);
    Ok(Margin { lower: lower.min(upper), upper, freq: wpk, worst: best })
}
