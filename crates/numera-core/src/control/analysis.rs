//! Time and frequency responses, stability margins and root locus.

use super::la::{self, mm};
use super::lti::{self, Lti};
use super::poly::{self, C};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

// ------------------------------------------------------------ time response

/// Round up to 1, 2, 2.5 or 5 times a power of ten.
fn nice_ceil(x: f64) -> f64 {
    let mag = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|v| *v >= x * (1.0 - 1e-12)).unwrap_or(10.0 * mag)
}

/// Poles mapped to continuous time (z = e^{sT} for discrete systems).
/// A rational stand-in for a system with internal delays (Padé), for picking time
/// spans and frequency ranges; the system itself otherwise.
fn rational(g: &Lti, n: usize) -> Result<std::borrow::Cow<'_, Lti>> {
    Ok(if g.lft_like() { std::borrow::Cow::Owned(lti::pade(g, n)?) } else { std::borrow::Cow::Borrowed(g) })
}

fn s_poles(g: &Lti) -> Result<Vec<C>> {
    let g = &*rational(g, 2)?;
    let p = g.poles()?;
    Ok(p.into_iter()
        .filter_map(|r| {
            let c = C::from(r);
            if g.is_discrete() {
                if c.abs() < 1e-12 { None } else { let l = c.ln(); Some(C::new(l.re / g.ts, l.im / g.ts)) }
            } else {
                Some(c)
            }
        })
        .collect())
}

/// True if every pole is in the open left half plane (inside the unit circle).
pub fn is_stable(g: &Lti) -> Result<bool> {
    let g = &*rational(g, 6)?;
    let p = g.poles()?;
    Ok(if g.is_discrete() {
        p.iter().all(|r| r.0.hypot(r.1) < 1.0 - 1e-12)
    } else {
        p.iter().all(|r| r.0 < -1e-12 * r.0.hypot(r.1).max(1e-300))
    })
}

/// A final time that shows the interesting part of the response.
pub fn default_tfinal(g: &Lti) -> Result<f64> {
    let poles = s_poles(g)?;
    let mut tf_stable = 0.0f64;
    let mut tf_unstable = f64::INFINITY;
    for p in &poles {
        if p.abs() < 1e-9 {
            continue; // integrator
        }
        if p.re < -1e-9 * p.abs() {
            tf_stable = tf_stable.max(6.0 / -p.re);
        } else if p.re > 1e-9 * p.abs() {
            tf_unstable = tf_unstable.min(5.0 / p.re);
        } else {
            tf_stable = tf_stable.max(5.0 * 2.0 * std::f64::consts::PI / p.im.abs());
        }
    }
    let tf = if tf_unstable.is_finite() {
        tf_unstable
    } else if tf_stable > 0.0 {
        tf_stable
    } else if poles.is_empty() {
        1.0
    } else {
        10.0
    };
    let delay = g.max_io_delay()
        + 3.0 * g.internal_delays().iter().fold(0.0f64, |a, b| a.max(*b));
    let tf = nice_ceil(tf + delay);
    Ok(if g.is_discrete() { (tf / g.ts).ceil().max(20.0) * g.ts } else { tf })
}

/// Time vector from an optional user spec: nothing, a final time, or a vector.
pub fn time_vector(g: &Lti, spec: Option<&Matrix>) -> Result<Vec<f64>> {
    if let Some(m) = spec.filter(|m| m.numel() > 1) {
        let t = m.data.clone();
        let dt = t[1] - t[0];
        if dt <= 0.0 || t.windows(2).any(|w| ((w[1] - w[0]) - dt).abs() > 1e-6 * dt.abs().max(1e-300) + 1e-12) {
            return Err(Error::msg("the time vector must be increasing and evenly spaced").hint("e.g. t = 0:0.01:5"));
        }
        if g.is_discrete() && (dt - g.ts).abs() > 1e-9 * g.ts {
            return Err(Error::msg(format!("the time step ({dt}) must equal the sample time ({})", g.ts)).hint("e.g. t = 0:Ts:5"));
        }
        return Ok(t.to_vec());
    }
    let tf = match spec {
        Some(m) => m.as_scalar().filter(|v| *v > 0.0).ok_or_else(|| Error::msg("the final time must be a positive number"))?,
        None => default_tfinal(g)?,
    };
    if g.is_discrete() {
        let n = ((tf / g.ts).floor() as usize).min(100_000);
        return Ok((0..=n).map(|k| k as f64 * g.ts).collect());
    }
    // resolve the fastest dynamics
    let fastest = s_poles(g)?.iter().map(|p| p.abs()).fold(0.0f64, f64::max);
    let n = ((tf * fastest * 20.0).ceil() as usize).clamp(500, 20_000);
    Ok((0..=n).map(|k| tf * k as f64 / n as f64).collect())
}

/// Simulate with a piecewise-constant input. `u` is N×m, rows matching `t`.
/// Returns the N×p output.
/// Shift each column of `y` later by `d[j]` seconds (linear interpolation; zero before).
fn delay_columns(y: &mut Matrix, t: &[f64], d: &[f64]) {
    for (j, &dj) in d.iter().enumerate() {
        if dj == 0.0 {
            continue;
        }
        let col: Vec<f64> = (0..y.rows).map(|r| y.get(r, j)).collect();
        for (k, &tk) in t.iter().enumerate() {
            let ts = tk - dj;
            let v = if ts < t[0] - 1e-12 * dj.max(1.0) {
                0.0
            } else {
                let pos = t.partition_point(|&x| x <= ts + 1e-12 * ts.abs().max(1.0)).max(1) - 1;
                if pos + 1 >= t.len() {
                    col[t.len() - 1]
                } else {
                    let f = ((ts - t[pos]) / (t[pos + 1] - t[pos])).clamp(0.0, 1.0);
                    col[pos] * (1.0 - f) + col[pos + 1] * f
                }
            };
            y.set(k, j, v);
        }
    }
}

/// `(e^{Ah}, ∫₀ʰ e^{Aσ} dσ · b)` for one input column.
pub(crate) fn zoh_parts(a: &Matrix, b: &Matrix, h: f64) -> Result<(Matrix, Matrix)> {
    let (n, m) = (a.rows, b.cols);
    if h == 0.0 {
        return Ok((la::eye(n), Matrix::zeros(n, m)));
    }
    let big = la::blocks(&[&[a, b], &[&Matrix::zeros(m, n), &Matrix::zeros(m, m)]]);
    let e = if n == 0 { big } else { crate::builtins::expm(&la::scale(&big, h))? };
    Ok((la::part(&e, 0, n, 0, n), la::part(&e, 0, n, n, n + m)))
}

/// Simulate with a piecewise-constant input. `u` is N×m, rows matching `t`.
/// Input delays are exact (also fractions of the time step); output delays
/// shift the output by interpolation. Returns the N×p output.
pub fn simulate(g: &Lti, u: &Matrix, t: &[f64], x0: Option<&[f64]>) -> Result<Matrix> {
    if g.lft_like() {
        return super::delay::simulate(g, u, t, x0);
    }
    let (a, b, c, d) = g.without_delays().ss_data()?;
    let (n, m, p) = (a.rows, b.cols, c.rows);
    let nt = t.len();
    if u.rows != nt || u.cols != m {
        return Err(Error::msg(format!("the input must have {nt} rows (one per time) and {m} columns (one per input), got {}×{}", u.rows, u.cols)));
    }
    let dt = if nt >= 2 { t[1] - t[0] } else if g.is_discrete() { g.ts } else { 1.0 };
    // per input: whole-step shift l, fractional part tau, and the two input matrices
    let in_d = g.in_delays();
    let mut shifts = Vec::with_capacity(m);
    let mut g0 = Matrix::zeros(n, m);
    let mut g1 = Matrix::zeros(n, m);
    let ad;
    if g.is_discrete() {
        ad = a.clone();
        for (j, dj) in in_d.iter().enumerate() {
            shifts.push(((dj / dt).round() as usize, 0.0));
            for r in 0..n {
                g0.set(r, j, b.get(r, j));
            }
        }
    } else {
        ad = zoh_parts(&a, &Matrix::zeros(n, 0), dt)?.0;
        for (j, &dj) in in_d.iter().enumerate() {
            let l = (dj / dt + 1e-9).floor();
            let tau = (dj - l * dt).max(0.0);
            let tau = if tau <= 1e-9 * dt { 0.0 } else { tau };
            let bj = la::part(&b, 0, n, j, j + 1);
            let (_, gam0) = zoh_parts(&a, &bj, dt - tau)?;
            let (e_rest, _) = zoh_parts(&a, &Matrix::zeros(n, 0), dt - tau)?;
            let gam1 = mm(&e_rest, &zoh_parts(&a, &bj, tau)?.1)?;
            for r in 0..n {
                g0.set(r, j, gam0.get(r, 0));
                g1.set(r, j, gam1.get(r, 0));
            }
            shifts.push((l as usize, tau));
        }
    }
    let uat = |k: isize, j: usize| if k < 0 || k as usize >= nt { 0.0 } else { u.get(k as usize, j) };
    let mut x = match x0 {
        Some(v) if v.len() != n => return Err(Error::msg(format!("the initial state must have {n} elements"))),
        Some(v) => Matrix::col_vec(v.to_vec()),
        None => Matrix::zeros(n, 1),
    };
    let mut y = Matrix::zeros(nt, p);
    for k in 0..nt {
        let ki = k as isize;
        // input value seen at t_k, and the two values acting over [t_k, t_k+1)
        let now = Matrix::col_vec((0..m).map(|j| { let (l, tau) = shifts[j]; uat(ki - l as isize - if tau > 0.0 { 1 } else { 0 }, j) }).collect());
        let u0 = Matrix::col_vec((0..m).map(|j| uat(ki - shifts[j].0 as isize, j)).collect());
        let u1 = Matrix::col_vec((0..m).map(|j| uat(ki - shifts[j].0 as isize - 1, j)).collect());
        let yk = la::add(&mm(&c, &x)?, &mm(&d, &now)?);
        for (j, v) in yk.data.iter().enumerate() {
            y.set(k, j, *v);
        }
        x = la::add(&la::add(&mm(&ad, &x)?, &mm(&g0, &u0)?), &mm(&g1, &u1)?);
    }
    delay_columns(&mut y, t, &g.out_delays());
    Ok(y)
}

fn single_input(g: &Lti, what: &str) -> Result<()> {
    if g.io().1 != 1 {
        return Err(Error::msg(format!("{what} needs a single-input system; this one has {} inputs", g.io().1))
            .hint("pick one input, e.g. ss(A, B(:, 1), C, D(:, 1))"));
    }
    Ok(())
}

pub fn step(g: &Lti, t: &[f64]) -> Result<Matrix> {
    single_input(g, "step")?;
    simulate(g, &Matrix::filled(t.len(), 1, 1.0), t, None)
}

/// Impulse response (the direct feedthrough's Dirac part is left out).
/// For a discrete system this is the response to a unit pulse at k = 0.
pub fn impulse(g: &Lti, t: &[f64]) -> Result<Matrix> {
    single_input(g, "impulse")?;
    if g.is_lft() {
        return Err(Error::msg("impulse is not available for a system with internal delays (its response can contain delayed impulses)")
            .hint("use step(sys), or impulse(pade(sys, 5))"));
    }
    if g.is_discrete() {
        let mut u = Matrix::zeros(t.len(), 1);
        if !t.is_empty() {
            u.set(0, 0, 1.0);
        }
        return simulate(g, &u, t, None);
    }
    // y(t) = C e^{A (t - d)} B for t >= d
    let (a, b, c, _) = g.without_delays().ss_data()?;
    let d = g.in_delays()[0];
    let nt = t.len();
    let mut y = Matrix::zeros(nt, c.rows);
    let Some(k0) = t.iter().position(|&tk| tk >= d - 1e-12 * d.max(1.0)) else { return Ok(y) };
    let dt = if nt >= 2 { t[1] - t[0] } else { 1.0 };
    let ad = zoh_parts(&a, &Matrix::zeros(a.rows, 0), dt)?.0;
    let mut x = mm(&zoh_parts(&a, &Matrix::zeros(a.rows, 0), (t[k0] - d).max(0.0))?.0, &b)?;
    for k in k0..nt {
        let yk = mm(&c, &x)?;
        for (j, v) in yk.data.iter().enumerate() {
            y.set(k, j, *v);
        }
        x = mm(&ad, &x)?;
    }
    delay_columns(&mut y, t, &g.out_delays());
    Ok(y)
}

/// The characteristics of a step response, as MATLAB's `stepinfo` gives them (times in the
/// units of `t`, Overshoot and Undershoot in percent of the step `yfinal - yinit`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepInfo {
    pub rise_time: f64,
    pub transient_time: f64,
    pub settling_time: f64,
    pub settling_min: f64,
    pub settling_max: f64,
    pub overshoot: f64,
    pub undershoot: f64,
    pub peak: f64,
    pub peak_time: f64,
}

impl StepInfo {
    /// What an unstable response gives: NaN, but an infinite peak at an infinite time.
    pub fn unstable() -> StepInfo {
        let n = f64::NAN;
        StepInfo { rise_time: n, transient_time: n, settling_time: n, settling_min: n, settling_max: n, overshoot: n, undershoot: n, peak: f64::INFINITY, peak_time: f64::INFINITY }
    }
}

/// The first time `t` after which `e` stays at or below `tol`: 0 if it always does, NaN if it
/// is still above at the end; between samples it is interpolated unless `staircase`.
fn settle_time(e: &[f64], t: &[f64], tol: f64, staircase: bool) -> f64 {
    match e.iter().rposition(|v| *v > tol) {
        None => t[0],
        Some(i) if i + 1 == e.len() => f64::NAN,
        Some(i) if staircase => t[i + 1],
        Some(i) => {
            let f = ((e[i] - tol) / (e[i] - e[i + 1])).clamp(0.0, 1.0);
            t[i] + f * (t[i + 1] - t[i])
        }
    }
}

/// Step-response characteristics of the samples `y` at times `t`, rising from `yinit` to
/// `yfinal`: the rise time between the fractions `rise` of the step, the settling time once
/// the error |y - yfinal| stays within `st` of the step and the transient time once it stays
/// within `st` of its own largest value. `staircase` (a discrete system) takes times at the
/// samples instead of interpolating between them.
pub fn step_info(y: &[f64], t: &[f64], yfinal: f64, yinit: f64, st: f64, rise: (f64, f64), staircase: bool) -> StepInfo {
    let nan = f64::NAN;
    let mut info = StepInfo { rise_time: nan, transient_time: nan, settling_time: nan, settling_min: nan, settling_max: nan, overshoot: nan, undershoot: nan, peak: nan, peak_time: nan };
    if y.is_empty() || !yfinal.is_finite() {
        return info;
    }
    let (mut k, mut peak) = (0, -1.0f64);
    for (i, v) in y.iter().enumerate() {
        if v.abs() > peak {
            (k, peak) = (i, v.abs());
        }
    }
    (info.peak, info.peak_time) = (peak, t[k]);
    if !staircase && k > 0 && k + 1 < y.len() {
        // between samples: the top of the parabola through the three around the peak
        let (a, b, c) = (y[k - 1].abs(), peak, y[k + 1].abs());
        let (h0, h1) = (t[k] - t[k - 1], t[k + 1] - t[k]);
        if (h0 - h1).abs() <= 1e-9 * h0 && a - 2.0 * b + c < 0.0 {
            let off = 0.5 * (a - c) / (a - 2.0 * b + c);
            info.peak_time = t[k] + off * h0;
            info.peak = b - 0.25 * (a - c) * off;
        }
    }
    let e: Vec<f64> = y.iter().map(|v| (v - yfinal).abs()).collect();
    let emax = e.iter().cloned().fold(0.0, f64::max);
    info.transient_time = settle_time(&e, t, st * emax, staircase);
    let d = yfinal - yinit;
    if d == 0.0 {
        return info;
    }
    info.settling_time = settle_time(&e, t, st * d.abs(), staircase);
    // the response as a fraction of the step: 0 at yinit, 1 at yfinal
    let z: Vec<f64> = y.iter().map(|v| (v - yinit) / d).collect();
    let zmax = z.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let zmin = z.iter().cloned().fold(f64::INFINITY, f64::min);
    info.overshoot = 100.0 * (zmax - 1.0).max(0.0);
    info.undershoot = 100.0 * (-zmin).max(0.0);
    let reach = |frac: f64| -> Option<(usize, f64)> {
        let i = z.iter().position(|v| *v >= frac)?;
        if i == 0 || staircase {
            return Some((i, t[i]));
        }
        let f = ((frac - z[i - 1]) / (z[i] - z[i - 1])).clamp(0.0, 1.0);
        Some((i, t[i - 1] + f * (t[i] - t[i - 1])))
    };
    if let (Some((_, lo)), Some((i, hi))) = (reach(rise.0), reach(rise.1)) {
        info.rise_time = hi - lo;
        // the smallest and largest value once the response has risen
        info.settling_min = y[i..].iter().cloned().fold(f64::INFINITY, f64::min);
        info.settling_max = y[i..].iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    }
    info
}

// ------------------------------------------------------------ frequency response

/// Characteristic frequencies of the poles and zeros (rad/s).
fn corner_freqs(g: &Lti) -> Result<Vec<f64>> {
    let g = &*rational(g, 1)?;
    let mut v = Vec::new();
    let mut add = |r: (f64, f64)| {
        let c = C::from(r);
        let w = if g.is_discrete() {
            if c.abs() < 1e-12 { return; }
            c.ln().abs() / g.ts
        } else {
            c.abs()
        };
        if w > 1e-12 && w.is_finite() {
            v.push(w);
        }
    };
    g.poles()?.into_iter().for_each(&mut add);
    if g.is_siso() {
        g.zeros()?.into_iter().for_each(&mut add);
    }
    Ok(v)
}

/// Log-spaced frequency grid covering every system's dynamics.
pub fn freq_grid(gs: &[&Lti], per_decade: usize) -> Result<Vec<f64>> {
    // frequency-response data fixes the grid: its own (positive) frequencies
    fn frd_of<'a>(g: &&'a Lti) -> Option<&'a super::frd::Frd> {
        match &g.model {
            lti::Model::Unc(u) => u.data.as_deref(),
            _ => super::frd::data(g),
        }
    }
    if let Some(f) = gs.iter().find_map(frd_of) {
        let w: Vec<f64> = f.w.iter().copied().filter(|x| *x > 0.0).collect();
        if w.is_empty() {
            return Err(Error::msg("the frd model has no positive frequencies to plot"));
        }
        return Ok(w);
    }
    let mut lo = f64::INFINITY;
    let mut hi = 0.0f64;
    let mut nyq = f64::INFINITY;
    for g in gs {
        for w in corner_freqs(g)? {
            lo = lo.min(w);
            hi = hi.max(w);
        }
        if g.is_discrete() {
            nyq = nyq.min(std::f64::consts::PI / g.ts);
        }
    }
    if !lo.is_finite() {
        lo = 1.0;
        hi = 1.0;
    }
    let mut e0 = lo.log10().floor() - 1.0;
    let mut e1 = hi.log10().ceil() + 1.0;
    if nyq.is_finite() {
        e1 = e1.min(nyq.log10());
        e0 = e0.min(e1 - 2.0);
    }
    Ok(logspace(e0, e1, ((e1 - e0) * per_decade as f64).ceil().max(200.0) as usize))
}

pub fn logspace(e0: f64, e1: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| 10f64.powf(e0 + (e1 - e0) * i as f64 / (n - 1).max(1) as f64)).collect()
}

/// Frequency response in factored form: magnitude and continuous phase (degrees).
pub struct FreqResp {
    z: Vec<C>,
    p: Vec<C>,
    k: f64,
    ts: f64,
    delay: f64,
    /// systems with internal delays are evaluated directly
    lft: Option<super::delay::Parts>,
    /// frequency-response data, interpolated between its points
    frd: Option<(super::frd::Frd, Vec<f64>)>,
    /// integrators minus differentiators: the low-frequency phase is near -90° times this
    n0: i32,
}

impl FreqResp {
    pub fn new(g: &Lti) -> Result<FreqResp> {
        g.require_siso("a frequency response")?;
        let at_origin = |r: &[(f64, f64)]| {
            r.iter().filter(|&&(re, im)| if g.is_discrete() { (re - 1.0).hypot(im) < 1e-9 } else { re.hypot(im) < 1e-12 }).count() as i32
        };
        if g.is_lft() {
            let (z, p, _) = lti::pade(g, 1)?.to_kind(super::Kind::Zpk)?.zpk_data()?;
            let n0 = at_origin(&p) - at_origin(&z);
            return Ok(FreqResp { z: vec![], p: vec![], k: 1.0, ts: g.ts, delay: 0.0, lft: Some(super::delay::parts(g)?), frd: None, n0 });
        }
        if let Some(f) = super::frd::data(g) {
            return Ok(FreqResp { z: vec![], p: vec![], k: 1.0, ts: g.ts, delay: 0.0, lft: None, frd: Some((f.clone(), f.phases(0, 0))), n0: 0 });
        }
        let (z, p, k) = g.without_delays().zpk_data()?;
        let n0 = at_origin(&p) - at_origin(&z);
        Ok(FreqResp { z: z.into_iter().map(C::from).collect(), p: p.into_iter().map(C::from).collect(), k, ts: g.ts, delay: g.siso_delay(), lft: None, frd: None, n0 })
    }
    fn point(&self, w: f64) -> C {
        if self.ts > 0.0 { C::new(0.0, w * self.ts).exp() } else { C::new(0.0, w) }
    }
    /// (magnitude, phase in degrees). The phase is the sum of the factor angles,
    /// so it is continuous in w without unwrapping.
    pub fn at(&self, w: f64) -> (f64, f64) {
        if let Some((f, ph)) = &self.frd {
            let (m, p) = f.mag_phase(ph, w);
            if !m.is_finite() {
                return (f64::NAN, f64::NAN);
            }
            return (m, p);
        }
        let s = self.point(w);
        if let Some(pt) = &self.lft {
            // phase in (-360, 0]: the branch cut stays away from the -180° crossings
            let h = super::delay::freq(pt, s)[0][0];
            let mut ph = h.arg().to_degrees();
            if ph > 0.0 {
                ph -= 360.0;
            }
            return (h.abs(), ph);
        }
        let mut mag = self.k.abs();
        let mut ph = if self.k < 0.0 { 180.0 } else { 0.0 } - (w * self.delay).to_degrees();
        for z in &self.z {
            let f = s - *z;
            mag *= f.abs();
            ph += f.arg().to_degrees();
        }
        for p in &self.p {
            let f = s - *p;
            mag /= f.abs();
            ph -= f.arg().to_degrees();
        }
        (mag, ph)
    }
    pub fn complex(&self, w: f64) -> C {
        let (m, ph) = self.at(w);
        C::new(m * ph.to_radians().cos(), m * ph.to_radians().sin())
    }
    /// Magnitudes and phases over a grid. The factor sum of [`FreqResp::at`] is already
    /// continuous in w, delay included, so only a system with internal delays (whose
    /// phase is an angle in (-360°, 0°]) is unwrapped along the grid.
    pub fn bode(&self, w: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let (mut mag, mut ph): (Vec<f64>, Vec<f64>) = w.iter().map(|&x| self.at(x)).unzip();
        if self.lft.is_some() {
            for i in 1..ph.len() {
                let d = ph[i] - ph[i - 1];
                if d.abs() > 180.0 {
                    let shift = (d / 360.0).round() * 360.0;
                    ph[i] -= shift;
                }
            }
        }
        // put the curve on the branch whose low-frequency end is the asymptote -90° n0 (a
        // negative gain and a right-half-plane zero each add 180° to the factor sum, which
        // together is 0°). The reference is a frequency far below every pole and zero, not the
        // first grid point, so a grid that starts high (bode(G, 10)) gets the same phase.
        if let (Some(&first), None) = (ph.iter().find(|v| v.is_finite()), &self.frd) {
            let reference = match (&self.lft, w.iter().copied().find(|v| *v > 0.0)) {
                (None, Some(w0)) => {
                    let low = self.z.iter().chain(&self.p).map(|r| r.abs()).filter(|m| *m > 0.0).fold(w0, f64::min);
                    let wl = (low * 1e-6).min(w0);
                    let at_low = self.at(wl).1;
                    let at_first = self.at(w0).1;
                    // keep the grid's offset (from the unwrapping) relative to the factor sum
                    at_low + (first - at_first)
                }
                _ => first,
            };
            let shift = 360.0 * ((-90.0 * self.n0 as f64 - reference) / 360.0).round();
            if shift != 0.0 {
                ph.iter_mut().for_each(|v| *v += shift);
            }
        }
        for m in mag.iter_mut() {
            if m.is_nan() {
                *m = f64::INFINITY;
            }
        }
        (mag, ph)
    }
}

fn bisect(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    let (mut flo, _) = (f(lo), f(hi));
    for _ in 0..60 {
        let mid = (lo * hi).sqrt();
        let fm = f(mid);
        if (fm < 0.0) == (flo < 0.0) {
            lo = mid;
            flo = fm;
        } else {
            hi = mid;
        }
    }
    (lo * hi).sqrt()
}

/// Gain margin (absolute), phase margin (deg), and the two crossover frequencies.
pub struct Margins {
    pub gm: f64,
    pub pm: f64,
    pub wcg: f64,
    pub wcp: f64,
}

/// Every crossing of the loop `g`: (gain margins with their phase-crossover
/// frequencies, phase margins in degrees with their gain-crossover frequencies),
/// both sorted by frequency.
pub type Crossings = (Vec<(f64, f64)>, Vec<(f64, f64)>);

pub fn all_margins(g: &Lti) -> Result<Crossings> {
    let fr = FreqResp::new(g)?;
    let base = freq_grid(&[g], 50)?;
    if super::frd::data(g).is_some() {
        return crossings(&fr, &base, 0.0);
    }
    let (e0, mut e1) = (base[0].log10() - 2.0, base[base.len() - 1].log10() + 2.0);
    if g.is_discrete() {
        e1 = e1.min((std::f64::consts::PI / g.ts).log10());
    }
    let d: f64 = g.in_delays().iter().chain(&g.out_delays()).chain(&g.internal_delays()).sum::<f64>() + g.io_delays().iter().fold(0.0, |a: f64, b| a.max(*b));
    if d > 0.0 {
        // a delay's phase turns ever faster: stop while the grid still follows it
        e1 = e1.min((50.0 / d).log10()).max(e0 + 1.0);
    }
    let w = logspace(e0, e1, ((e1 - e0) * 200.0) as usize);
    let (mut gms, pms) = crossings(&fr, &w, d)?;
    // the ends of the frequency axis, where G is real: a negative value at 0 rad/s (an
    // unstable pole or a negative gain) or at the Nyquist frequency is a phase crossover
    // that no grid interval brackets
    let mut ends = vec![0.0];
    if g.is_discrete() {
        ends.push(std::f64::consts::PI / g.ts);
    }
    for wc in ends {
        let (m, ph) = fr.at(wc);
        let off = (ph + 180.0) / 360.0;
        if m > 0.0 && m.is_finite() && (off - off.round()).abs() < 1e-9 && !gms.iter().any(|x| (x.1 - wc).abs() <= 1e-9 * wc.max(1e-300)) {
            gms.push((1.0 / m, wc));
        }
    }
    gms.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok((gms, pms))
}

/// Whether the unity negative-feedback loop around `g` is stable (delays through a
/// 6th-order Padé approximation), from the closed-loop poles.
pub fn closed_loop_stable(g: &Lti) -> bool {
    let Ok(rational) = lti::pade(g, 6) else { return false };
    let eye = Lti::gain_matrix(&Matrix::eye(g.io().1, g.io().0), g.ts);
    lti::feedback(&rational, &eye, -1.0).and_then(|cl| is_stable(&cl)).unwrap_or(false)
}

/// Gain and phase crossings of a SISO loop on the grid w, refined by bisection.
fn crossings(fr: &FreqResp, w: &[f64], d: f64) -> Result<Crossings> {
    let (mag, ph) = fr.bode(w);
    let lm = |x: f64| fr.at(x).0.ln();
    // gain crossovers: |G| = 1
    let mut pms = Vec::new();
    for i in 1..w.len() {
        let (a, b) = (mag[i - 1].ln(), mag[i].ln());
        if a.is_finite() && b.is_finite() && (a == 0.0 || (a < 0.0) != (b < 0.0)) {
            let wc = if a == 0.0 { w[i - 1] } else { bisect(w[i - 1], w[i], lm) };
            let mut pm = fr.at(wc).1 + 180.0;
            pm -= 360.0 * ((pm + 180.0) / 360.0).floor();
            if pm > 180.0 {
                pm -= 360.0;
            }
            pms.push((pm, wc));
        }
    }
    // phase crossovers: phase = -180 (mod 360)
    let mut gms = Vec::new();
    for i in 1..w.len() {
        let (a, b) = (ph[i - 1], ph[i]);
        let ka = ((a + 180.0) / 360.0).floor();
        let kb = ((b + 180.0) / 360.0).floor();
        if ka != kb && (a - b).abs() < 180.0 {
            let target = 360.0 * ka.max(kb) - 180.0;
            let (wl, wh) = (w[i - 1], w[i]);
            // phase at the refined point, continued from the grid point
            let off = a - fr.at(wl).1;
            let wc = bisect(wl, wh, |x| fr.at(x).1 + off - target);
            let m = fr.at(wc).0;
            // a delay adds endless crossings at ever lower gain: report those within 60 dB
            if m > 0.0 && m.is_finite() && (d == 0.0 || m > 1e-3) {
                gms.push((1.0 / m, wc));
            }
        }
    }
    Ok((gms, pms))
}

/// The smallest margins (closest to instability), as `margin` reports them.
pub fn margins(g: &Lti) -> Result<Margins> {
    let (gms, pms) = all_margins(g)?;
    let best_gm = gms.into_iter().min_by(|a, b| a.0.ln().abs().total_cmp(&b.0.ln().abs()));
    let best_pm = pms.into_iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    let (gm, wcg) = best_gm.unwrap_or((f64::INFINITY, f64::NAN));
    let (pm, wcp) = best_pm.unwrap_or((f64::INFINITY, f64::NAN));
    Ok(Margins { gm, pm, wcg, wcp })
}

/// Delay margin of a phase margin `pm` (deg) at `w`: the extra delay that makes the
/// loop marginally stable, in seconds (in samples for a discrete loop).
pub fn delay_margin(pm: f64, w: f64, ts: f64) -> f64 {
    let pm = if pm < 0.0 { pm + 360.0 } else { pm };
    let d = pm.to_radians() / w;
    if ts > 0.0 { d / ts } else { d }
}

// ------------------------------------------------------------ root locus

/// Closed-loop poles of den + k·num for each gain, matched into branches.
/// Returns (real parts, imaginary parts) as n×len(k) matrices.
pub fn rlocus(g: &Lti, ks: &[f64]) -> Result<(Matrix, Matrix)> {
    g.require_siso("rlocus")?;
    if g.has_delay() {
        return Err(Error::msg("rlocus needs a rational system, and this one has a time delay").hint("use rlocus(pade(G, 3))"));
    }
    let (num, den) = g.tf_data()?;
    let n = den.len() - 1;
    if poly::degree(&num) > n {
        return Err(Error::msg("rlocus needs a proper system (no more zeros than poles)"));
    }
    let mut re = Matrix::zeros(n, ks.len());
    let mut im = Matrix::zeros(n, ks.len());
    let mut prev: Vec<C> = Vec::new();
    for (j, &k) in ks.iter().enumerate() {
        let cl = poly::add(&den, &poly::scale(&num, k));
        let mut r: Vec<C> = poly::roots(&cl)?.into_iter().map(C::from).collect();
        // roots that went to infinity (leading coefficient cancelled) stay far away
        while r.len() < n {
            r.push(C::new(f64::NAN, f64::NAN));
        }
        if !prev.is_empty() {
            // greedy nearest-neighbour matching to the previous gain's roots
            let mut out = vec![C::new(f64::NAN, f64::NAN); n];
            let mut used = vec![false; n];
            for (i, p) in prev.iter().enumerate() {
                let best = (0..n)
                    .filter(|&q| !used[q])
                    .min_by(|&a, &b| {
                        let da = (r[a] - *p).abs();
                        let db = (r[b] - *p).abs();
                        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap_or(i);
                used[best] = true;
                out[i] = r[best];
            }
            r = out;
        }
        for (i, c) in r.iter().enumerate() {
            re.set(i, j, c.re);
            im.set(i, j, c.im);
        }
        prev = r.iter().map(|c| if c.re.is_nan() { C::new(1e300, 0.0) } else { *c }).collect();
    }
    Ok((re, im))
}

/// A default gain grid: 0, then log-spaced up to a gain where the branches
/// have reached their zeros or run well past the pole/zero pattern.
pub fn rlocus_gains(g: &Lti) -> Result<Vec<f64>> {
    let (num, den) = g.tf_data()?;
    let num = poly::trim(&num);
    let nl = num.iter().rev().find(|v| **v != 0.0).copied().unwrap_or(1.0);
    let dl = den.iter().rev().find(|v| **v != 0.0).copied().unwrap_or(1.0);
    let k0 = (dl / nl).abs().max(1e-12);
    let radius = g.poles()?.iter().chain(&g.zeros()?).map(|r| r.0.hypot(r.1)).fold(1.0f64, f64::max);
    let mut kmax = k0;
    if num.len() < den.len() {
        for _ in 0..80 {
            let r = poly::roots(&poly::add(&den, &poly::scale(&num, kmax)))?;
            if r.iter().any(|r| r.0.hypot(r.1) > 4.0 * radius) {
                break;
            }
            kmax *= 1.5;
        }
    } else {
        kmax = k0 * 1e3;
    }
    let mut ks = vec![0.0];
    ks.extend(logspace((kmax * 1e-4).log10(), kmax.log10(), 400));
    Ok(ks)
}

// ------------------------------------------------------------ MIMO frequency response

/// G(jw) (or G(e^{jwT})) as (real part, imaginary part), each p×m, delays included.
pub fn freq_matrix(g: &Lti, w: f64) -> Result<(Matrix, Matrix)> {
    let (p, m) = g.io();
    let (mut re, mut im) = (Matrix::zeros(p, m), Matrix::zeros(p, m));
    if let Some(f) = super::frd::data(g) {
        return Ok(f.matrix_at(w));
    }
    let pt = if g.is_discrete() { C::new(0.0, w * g.ts).exp() } else { C::new(0.0, w) };
    if g.lft_like() {
        let h = super::delay::freq(&super::delay::parts(g)?, pt);
        for (i, row) in h.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                re.set(i, j, v.re);
                im.set(i, j, v.im);
            }
        }
        return Ok((re, im));
    }
    if g.kind() == super::Kind::Ss {
        // (pt I - A) X = B in real form: [[σ - A, -ω], [ω, σ - A]] [Xr; Xi] = [B; 0]
        let (a, b, c, d) = g.without_delays().ss_data()?;
        let n = a.rows;
        let sig = la::sub(&la::scale(&la::eye(n), pt.re), &a);
        let om = la::scale(&la::eye(n), pt.im);
        let big = la::blocks(&[&[&sig, &la::scale(&om, -1.0)], &[&om, &sig]]);
        let rhs = la::blocks(&[&[&b], &[&Matrix::zeros(n, m)]]);
        let x = la::solve(&big, &rhs).unwrap_or_else(|_| Matrix::filled(2 * n, m, f64::INFINITY));
        re = la::add(&d, &mm(&c, &la::part(&x, 0, n, 0, m))?);
        im = mm(&c, &la::part(&x, n, 2 * n, 0, m))?;
    } else {
        for i in 0..p {
            for j in 0..m {
                let (num, den) = g.without_delays().tf_entry(i, j)?;
                let v = poly::polyval(&num, pt) / poly::polyval(&den, pt);
                re.set(i, j, v.re);
                im.set(i, j, v.im);
            }
        }
    }
    let (ind, outd) = (g.in_delays(), g.out_delays());
    for (i, od) in outd.iter().enumerate() {
        for (j, id) in ind.iter().enumerate() {
            let ph = -w * (id + od);
            if ph != 0.0 {
                let v = C::new(re.get(i, j), im.get(i, j)) * C::new(ph.cos(), ph.sin());
                re.set(i, j, v.re);
                im.set(i, j, v.im);
            }
        }
    }
    Ok((re, im))
}

/// Singular values of G(jw) at each frequency: a min(p, m) × len(w) matrix.
pub fn sigma(g: &Lti, w: &[f64]) -> Result<Matrix> {
    let (p, m) = g.io();
    let k = p.min(m);
    let mut out = Matrix::zeros(k, w.len());
    for (col, &wi) in w.iter().enumerate() {
        let (re, im) = freq_matrix(g, wi)?;
        if re.data.iter().chain(&im.data).any(|v| !v.is_finite()) {
            for r in 0..k {
                out.set(r, col, f64::INFINITY);
            }
            continue;
        }
        // singular values of X + jY are those of [[X, -Y], [Y, X]], each twice
        let big = la::blocks(&[&[&re, &la::scale(&im, -1.0)], &[&im, &re]]);
        let s = big.singular_values()?;
        for r in 0..k {
            out.set(r, col, s[2 * r]);
        }
    }
    Ok(out)
}
