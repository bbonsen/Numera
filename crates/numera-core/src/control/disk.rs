//! Disk margins: the largest disk of simultaneous gain and phase variations
//! f ∈ D(α, σ) = { (1 + (1-σ)/2 δ) / (1 - (1+σ)/2 δ) : |δ| < α } the loop tolerates.
//! For a loop L (negative feedback) α = 1/‖S + (σ-1)/2 I‖∞ with S = (I + L)⁻¹: per loop
//! (loop at a time, the diagonal of S) or for all loops at once (μ with diagonal complex δ).
//! `wcdiskmargin` takes the worst case over the uncertainty of an uncertain loop.

use super::analysis;
use super::lti::{self, Lti};
use super::mu::{self, Block, BlockKind, CMat};
use super::uncertain::Rand;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

pub struct Disk {
    pub alpha: f64,
    /// upper bound on α (equal to alpha for loop-at-a-time margins)
    pub upper: f64,
    pub freq: f64,
    pub gm: (f64, f64),
    pub pm: f64,
}

/// Gain interval and phase margin (degrees) of the disk D(α, σ).
pub fn gain_phase(alpha: f64, sigma: f64) -> ((f64, f64), f64) {
    let (a, b) = (alpha * (1.0 - sigma) / 2.0, alpha * (1.0 + sigma) / 2.0);
    let lo = ((1.0 - a) / (1.0 + b)).max(0.0);
    let hi = if b >= 1.0 { f64::INFINITY } else { (1.0 + a) / (1.0 - b) };
    // largest θ with e^{jθ} in the disk: |δ(e^{jθ})| < α, δ(f) = (f - 1)/((1-σ)/2 + (1+σ)/2 f)
    let delta = |th: f64| {
        let f = (th.cos(), th.sin());
        let num = (f.0 - 1.0, f.1);
        let den = ((1.0 - sigma) / 2.0 + (1.0 + sigma) / 2.0 * f.0, (1.0 + sigma) / 2.0 * f.1);
        num.0.hypot(num.1) / den.0.hypot(den.1).max(1e-300)
    };
    let pi = std::f64::consts::PI;
    let pm = if alpha <= 0.0 {
        0.0
    } else if delta(pi) < alpha {
        180.0
    } else {
        let (mut l, mut h) = (0.0, pi);
        for _ in 0..60 {
            let m = 0.5 * (l + h);
            if delta(m) < alpha { l = m } else { h = m }
        }
        l.to_degrees()
    };
    ((lo, hi), pm)
}

fn disk(alpha: f64, upper: f64, freq: f64, sigma: f64) -> Disk {
    let (gm, pm) = gain_phase(alpha, sigma);
    Disk { alpha, upper, freq, gm, pm }
}

/// Frequency grid for a loop (with the frd's own points for data).
fn grid(l: &Lti) -> Result<Vec<f64>> {
    let mut w = analysis::freq_grid(&[l], 60)?;
    if l.is_discrete() {
        let wn = std::f64::consts::PI / l.ts;
        w.retain(|x| *x < wn);
    }
    if super::frd::data(l).is_none() {
        w.insert(0, 0.0);
    }
    Ok(w)
}

/// S(jω) + (σ-1)/2 I
fn shifted_s(l: &Lti, w: f64, sigma: f64) -> Result<CMat> {
    let (re, im) = analysis::freq_matrix(l, w)?;
    let n = re.rows;
    if re.cols != n {
        return Err(Error::msg("diskmargin needs a square loop transfer L (as many inputs as outputs)"));
    }
    // S = (I + L)⁻¹ through the real embedding
    let ipl = super::la::blocks(&[&[&super::la::add(&super::la::eye(n), &re), &super::la::scale(&im, -1.0)], &[&im, &super::la::add(&super::la::eye(n), &re)]]);
    let s = match super::la::inv(&ipl) {
        Ok(s) => s,
        Err(_) => return Ok(CMat { re: Matrix::filled(n, n, f64::INFINITY), im: Matrix::zeros(n, n) }),
    };
    let mut sr = super::la::part(&s, 0, n, 0, n);
    let si = super::la::part(&s, n, 2 * n, 0, n);
    for i in 0..n {
        sr.set(i, i, sr.get(i, i) + (sigma - 1.0) / 2.0);
    }
    Ok(CMat { re: sr, im: si })
}

fn closed_loop_stable(l: &Lti) -> Result<bool> {
    if super::frd::data(l).is_some() {
        return Ok(true); // data: stability cannot be checked; the margins assume it
    }
    let n = l.io().0;
    let rational = lti::pade(l, 6)?;
    let cl = lti::feedback(&rational, &Lti::gain_matrix(&Matrix::eye(n, n), l.ts), -1.0)?;
    analysis::is_stable(&cl)
}

/// Peak over the grid of f(ω), refined by golden-section search around the best point.
fn peak(w: &[f64], f: &dyn Fn(f64) -> Result<f64>) -> Result<(f64, f64)> {
    let vals: Vec<f64> = w.iter().map(|&x| f(x)).collect::<Result<_>>()?;
    let (mut k, mut best) = (0, f64::NEG_INFINITY);
    for (i, v) in vals.iter().enumerate() {
        let v = if v.is_nan() { f64::INFINITY } else { *v };
        if v > best {
            best = v;
            k = i;
        }
    }
    let mut wpk = w[k];
    if best.is_finite() && w.len() > 2 && k > 0 && k + 1 < w.len() && w[k - 1] > 0.0 {
        let (mut a, mut b) = (w[k - 1].ln(), w[k + 1].ln());
        let g = 0.5 * (5f64.sqrt() - 1.0);
        for _ in 0..30 {
            let (c, d) = (b - g * (b - a), a + g * (b - a));
            if f(c.exp())? > f(d.exp())? { b = d } else { a = c }
        }
        let wm = (0.5 * (a + b)).exp();
        let v = f(wm)?;
        if v > best {
            best = v;
            wpk = wm;
        }
    }
    Ok((best, wpk))
}

/// Loop-at-a-time disk margins (one per channel) and the multiloop margin.
pub fn diskmargin(l: &Lti, sigma: f64, rnd: &mut Rand) -> Result<(Vec<Disk>, Disk)> {
    let (p, m) = l.io();
    if p != m {
        return Err(Error::msg(format!("diskmargin needs a square loop transfer L, got {p}×{m}")).hint("for a plant and controller use diskmargin(P, C)"));
    }
    if !sigma.is_finite() {
        return Err(Error::msg("the skew σ must be a finite number (0 for balanced disks)"));
    }
    let w = grid(l)?;
    if !closed_loop_stable(l)? {
        let zero = disk(0.0, 0.0, f64::NAN, sigma);
        return Ok(((0..p).map(|_| disk(0.0, 0.0, f64::NAN, sigma)).collect(), zero));
    }
    let mut per = Vec::new();
    for i in 0..p {
        let (pk, wpk) = peak(&w, &|x| Ok({
            let s = shifted_s(l, x, sigma)?;
            s.re.get(i, i).hypot(s.im.get(i, i))
        }))?;
        let a = if pk > 0.0 { 1.0 / pk } else { f64::INFINITY };
        per.push(disk(a, a, wpk, sigma));
    }
    let multi = if p == 1 {
        disk(per[0].alpha, per[0].upper, per[0].freq, sigma)
    } else {
        let blocks: Vec<Block> = (0..p).map(|i| Block { kind: BlockKind::Full, w: vec![i], z: vec![i] }).collect();
        let (ub, wpk) = peak(&w, &|x| Ok(mu::mu_upper(&shifted_s(l, x, sigma)?, &blocks, None)?.0))?;
        let s = shifted_s(l, wpk, sigma)?;
        let (_, lb) = mu::mussv(&s, &blocks, rnd)?;
        disk(1.0 / ub, if lb > 0.0 { 1.0 / lb } else { f64::INFINITY }, wpk, sigma)
    };
    Ok((per, multi))
}

/// Worst-case disk margin of an uncertain loop, loop at a time: α ∈ [lower, upper] with
/// the worst uncertainty values, per channel.
pub fn wcdiskmargin(l: &Lti, sigma: f64, rnd: &mut Rand) -> Result<Vec<(Disk, mu::Margin, Lti)>> {
    let (p, m) = l.io();
    if p != m {
        return Err(Error::msg(format!("wcdiskmargin needs a square loop transfer L, got {p}×{m}")));
    }
    if !l.is_unc() {
        return Err(Error::msg("wcdiskmargin needs an uncertain loop").hint("for a fixed loop use diskmargin(L)"));
    }
    let lft = super::uncertain::as_lft(l)?;
    let eye = Lti::gain_matrix(&Matrix::eye(p, p), l.ts);
    let s = lti::feedback(&eye, &lft, -1.0)?;
    let mut out = Vec::new();
    for i in 0..p {
        let sii = lti::index(&s, &[i], &[i])?;
        let x = lti::parallel(&sii, &Lti::gain((sigma - 1.0) / 2.0, l.ts), 1.0)?;
        let wc = mu::wcgain(&x, rnd)?;
        let (lo, hi) = (if wc.upper > 0.0 { 1.0 / wc.upper } else { f64::INFINITY }, if wc.lower > 0.0 { 1.0 / wc.lower } else { f64::INFINITY });
        out.push((disk(lo, hi, wc.freq, sigma), wc, x));
    }
    Ok(out)
}

/// The name prefix of the disk variations added by `wcdiskmargin_mimo` (left out of reports).
pub const DISK_ATOM: &str = "DiskVariation_";

/// Worst-case multiloop disk margin of an uncertain loop: the largest α such that the loop stays
/// stable for every modeled uncertainty together with simultaneous disk variations of size α in
/// all loops. With X = S + (σ−1)/2 I, it is the robust stability of X closed through
/// diag(δ₁ … δ_p), each δ_i a complex gain bounded by α (a skewed μ problem), found by bisection
/// on α with `robstab`: the lower bound is guaranteed, the upper bound has a destabilizing
/// perturbation (returned with the margin of the augmented system).
pub fn wcdiskmargin_mimo(l: &Lti, sigma: f64, rnd: &mut Rand) -> Result<(Disk, mu::Margin, Lti)> {
    let (p, m) = l.io();
    if p != m {
        return Err(Error::msg(format!("wcdiskmargin needs a square loop transfer L, got {p}×{m}")));
    }
    if !l.is_unc() {
        return Err(Error::msg("wcdiskmargin needs an uncertain loop").hint("for a fixed loop use diskmargin(L)"));
    }
    if !sigma.is_finite() {
        return Err(Error::msg("the skew σ must be a finite number (0 for balanced disks)"));
    }
    let ts = l.ts;
    let lft = super::uncertain::as_lft(l)?;
    let eye = Lti::gain_matrix(&Matrix::eye(p, p), ts);
    let s = lti::feedback(&eye, &lft, -1.0)?;
    let mut shift = Matrix::eye(p, p);
    for i in 0..p {
        shift.set(i, i, (sigma - 1.0) / 2.0);
    }
    let x = lti::parallel(&s, &Lti::gain_matrix(&shift, ts), 1.0)?;
    let build = |alpha: f64| -> Result<Lti> {
        let ds: Vec<Lti> = (0..p).map(|i| super::uncertain::ultidyn(&format!("{DISK_ATOM}{}", i + 1), 1, 1, alpha, ts)).collect::<Result<_>>()?;
        lti::feedback(&x, &lti::append(&ds)?, 1.0)
    };
    // the nominal loop's multiloop margin bounds the worst case from above
    let (_, nom) = diskmargin(&l.nominal()?, sigma, rnd)?;
    if nom.alpha <= 0.0 {
        let none = mu::Margin { lower: 0.0, upper: 0.0, freq: f64::NAN, worst: None };
        return Ok((disk(0.0, 0.0, f64::NAN, sigma), none, x));
    }
    // upper bound: instances of the uncertainty (corners and a grid of the real parameters,
    // random dynamic ones), each with its own multiloop margin; the smallest destabilizes
    let u = super::mu::unc_of(&lft)?;
    let mut best: (f64, f64, Vec<super::uncertain::Val>) = (nom.upper, nom.freq, (0..u.atoms.len()).map(|_| super::uncertain::Val::Real(0.0)).collect());
    let try_vals = |v: Vec<super::uncertain::Val>, rnd: &mut Rand, best: &mut (f64, f64, Vec<super::uncertain::Val>)| -> Result<()> {
        let g = super::uncertain::instance(u, ts, &v, 1.0)?;
        let (_, mm) = diskmargin(&g, sigma, rnd)?;
        if mm.upper < best.0 {
            *best = (mm.upper, mm.freq, v);
        }
        Ok(())
    };
    let reals: Vec<usize> = (0..u.atoms.len()).filter(|&k| matches!(u.atoms[k].kind, super::uncertain::AtomKind::Real { .. })).collect();
    let levels: &[f64] = match reals.len() {
        0 => &[],
        1 => &[0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0],
        2 => &[0.0, 0.25, 0.5, 0.75, 1.0],
        3 => &[0.0, 0.5, 1.0],
        _ => &[0.0, 1.0],
    };
    let combos = if reals.len() <= 6 { levels.len().pow(reals.len() as u32) } else { 0 };
    for c in 0..combos {
        let mut v = super::uncertain::random_vals(u, ts, rnd)?;
        let mut rest = c;
        for &k in &reals {
            let (lo, hi) = u.atoms[k].delta_range();
            v[k] = super::uncertain::Val::Real(lo + (hi - lo) * levels[rest % levels.len()]);
            rest /= levels.len();
        }
        try_vals(v, rnd, &mut best)?;
    }
    // random instances find the worst dynamic uncertainty; real parameters alone are covered by
    // the grid and the refinement below
    if reals.len() < u.atoms.len() || combos == 0 {
        for _ in 0..8 {
            let v = super::uncertain::random_vals(u, ts, rnd)?;
            try_vals(v, rnd, &mut best)?;
        }
    }
    // refine the real parameters of the worst instance, one at a time (golden-section search)
    for &k in &reals {
        let (lo, hi) = u.atoms[k].delta_range();
        let cur = match best.2[k] { super::uncertain::Val::Real(d) => d, _ => 0.0 };
        let step = (hi - lo) / (levels.len().max(2) - 1) as f64;
        let (mut a, mut b) = ((cur - step).max(lo), (cur + step).min(hi));
        let g = 0.5 * (5f64.sqrt() - 1.0);
        // the other parameters stay where the grid put them while k moves
        let base = best.2.clone();
        let eval = |t: f64, rnd: &mut Rand, best: &mut (f64, f64, Vec<super::uncertain::Val>)| -> Result<f64> {
            let mut v = base.clone();
            v[k] = super::uncertain::Val::Real(t);
            let inst = super::uncertain::instance(u, ts, &v, 1.0)?;
            let (_, mm) = diskmargin(&inst, sigma, rnd)?;
            if mm.upper < best.0 {
                *best = (mm.upper, mm.freq, v);
            }
            Ok(mm.upper)
        };
        // golden-section search: one new point per step, the other carried over
        let (mut c, mut d) = (b - g * (b - a), a + g * (b - a));
        let (mut fc, mut fd) = (eval(c, rnd, &mut best)?, eval(d, rnd, &mut best)?);
        for _ in 0..12 {
            if fc < fd {
                b = d;
                d = c;
                fd = fc;
                c = b - g * (b - a);
                fc = eval(c, rnd, &mut best)?;
            } else {
                a = c;
                c = d;
                fc = fd;
                d = a + g * (b - a);
                fd = eval(d, rnd, &mut best)?;
            }
        }
    }
    let upper = best.0;
    // lower bound: skewed μ on X closed through unit disk blocks, the disk blocks scaled by α
    let top = if upper.is_finite() { upper } else { 100.0 };
    let (a, _) = mu::skewed_lower(&build(1.0)?, &|name| name.starts_with(DISK_ATOM), top)?;
    let lower = a.min(upper);
    let margin = mu::Margin { lower, upper, freq: best.1, worst: Some((best.2, 1.0)) };
    Ok((disk(lower, upper, best.1, sigma), margin, lft))
}
