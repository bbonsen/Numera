//! PID tuning by loop shaping: place the gain crossover at a chosen frequency
//! with a target phase margin.

use super::analysis::{self, FreqResp};
use super::lti::{self, Lti, PidForm};
use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PidType {
    P,
    I,
    PI,
    PD,
    PDF,
    PID,
    PIDF,
}

impl PidType {
    pub fn parse(s: &str) -> Result<PidType> {
        Ok(match s.to_ascii_uppercase().as_str() {
            "P" => PidType::P,
            "I" => PidType::I,
            "PI" => PidType::PI,
            "PD" => PidType::PD,
            "PDF" => PidType::PDF,
            "PID" => PidType::PID,
            "PIDF" => PidType::PIDF,
            other => return Err(Error::msg(format!("unknown controller type \"{other}\"")).hint("use \"P\", \"I\", \"PI\", \"PD\", \"PDF\", \"PID\" or \"PIDF\"")),
        })
    }
}

/// Derivative filter: Tf = Td / N.
const N_FILTER: f64 = 10.0;

/// When pidtune picks the crossover itself, the controller may add at most this
/// much phase lead there (more makes derivative-dominated, noise-sensitive designs).
const AUTO_MAX_LEAD: f64 = 50.0;
/// ... and its integral corner Ki/Kp must lie no more than this factor below the crossover.
const AUTO_MIN_INTEGRAL: f64 = 5.0;

/// Gains (Kp, Ki, Kd, Tf) giving L(jwc) = 1∠(-180° + pm), if this structure can.
/// P and I controllers cannot set the phase; the caller checks the margin they reach.
/// Discrete controllers (sample time `ts`) are corrected the same way, against their exact
/// response at z = e^(j wc Ts).
fn gains_at(kind: PidType, fr: &FreqResp, wc: f64, pm: f64, ts: f64) -> Option<(f64, f64, f64, f64)> {
    let (mag, ph) = fr.at(wc);
    if !(mag.is_finite() && mag > 0.0) {
        return None;
    }
    let m = 1.0 / mag;
    let wrap = |x: f64| {
        let x = (x + 180.0).rem_euclid(360.0) - 180.0;
        if x == -180.0 { 180.0 } else { x }
    };
    // controller phase needed at wc
    let want = wrap(-180.0 + pm - ph);
    let mut target = want;
    let mut out = None;
    // the derivative filter adds phase lag: correct the target with a few fixed-point steps
    for _ in 0..30 {
        let phi = target.to_radians();
        let (kp, ki, kd) = match kind {
            PidType::P => (m, 0.0, 0.0),
            PidType::I => (0.0, m * wc, 0.0),
            PidType::PI => {
                if !(-90.0..=0.0).contains(&target) {
                    return None;
                }
                (m * phi.cos(), -wc * m * phi.sin(), 0.0)
            }
            PidType::PD | PidType::PDF => {
                if !(0.0..90.0).contains(&target) {
                    return None;
                }
                (m * phi.cos(), 0.0, m * phi.sin() / wc)
            }
            PidType::PID | PidType::PIDF => {
                if target.abs() >= 90.0 {
                    return None;
                }
                // Ti = 4 Td:  Td w - 1/(4 Td w) = tan φ
                let t = phi.tan();
                let x = (t + (t * t + 1.0).sqrt()) / 2.0;
                let td = x / wc;
                let kp = m * phi.cos();
                (kp, kp / (4.0 * td), kp * td)
            }
        };
        if kp < 0.0 || ki < 0.0 || kd < 0.0 {
            return None;
        }
        let mut tf = if matches!(kind, PidType::PDF | PidType::PIDF) && kp > 0.0 { kd / kp / N_FILTER } else { 0.0 };
        if ts > 0.0 && tf > 0.0 {
            tf = tf.max(ts); // the forward-Euler filter pole 1 - Ts/Tf stays inside the unit circle
        }
        if tf == 0.0 && ts == 0.0 {
            return Some((kp, ki, kd, 0.0));
        }
        let pt = if ts > 0.0 { super::poly::C::new(0.0, wc * ts).exp() } else { super::poly::C::new(0.0, wc) };
        let c = Lti::pid(kp, ki, kd, tf, PidForm::Parallel, ts).ok()?.eval(pt).ok()?;
        let s = m / c.abs(); // scaling all gains keeps the controller's phase
        let err = wrap(want - c.arg().to_degrees());
        // the caller checks the phase margin reached, so a small residual is fine
        out = (matches!(kind, PidType::P | PidType::I) || err.abs() < 1e-2).then_some((kp * s, ki * s, kd * s, tf));
        if matches!(kind, PidType::P | PidType::I) || err.abs() < 1e-9 {
            break;
        }
        target = wrap(target + err);
        // the corrected target must still be reachable by this structure
        let ok = match kind {
            PidType::PI => (-90.0..=0.0).contains(&target),
            PidType::PD | PidType::PDF => (0.0..90.0).contains(&target),
            _ => target.abs() < 90.0,
        };
        if !ok {
            return None;
        }
    }
    out
}

/// Achieved margins and closed-loop stability of the loop C·G.
fn check(c: &Lti, g: &Lti) -> Result<(bool, analysis::Margins)> {
    let l = lti::series(c, g)?;
    let m = analysis::margins(&l)?;
    let rational = lti::pade(&l, 4)?;
    let cl = lti::feedback(&rational, &Lti::gain(1.0, g.ts), -1.0)?;
    Ok((analysis::is_stable(&cl)?, m))
}

/// Tune a PID controller for plant `g`. `wc`: crossover frequency (None = pick
/// the fastest one that keeps a 6 dB gain margin); `pm`: phase margin in degrees.
/// Returns (controller, crossover, achieved phase margin).
pub fn pidtune(g: &Lti, kind: PidType, wc: Option<f64>, pm: f64) -> Result<(Lti, f64, f64)> {
    g.require_siso("pidtune")?;
    let fr = FreqResp::new(g)?;
    let ts = g.ts;
    // controller phase needed at w, wrapped to [-180, 180)
    let lead = |w: f64| (pm - fr.at(w).1).rem_euclid(360.0) - 180.0;
    let build = |w: f64| -> Option<Lti> {
        let (kp, ki, kd, tf) = gains_at(kind, &fr, w, pm, ts)?;
        Lti::pid(kp, ki, kd, tf, PidForm::Parallel, g.ts).ok()
    };
    if let Some(w) = wc {
        if w <= 0.0 || !w.is_finite() {
            return Err(Error::msg("the crossover frequency must be a positive number (rad/s)"));
        }
        if ts > 0.0 && w >= std::f64::consts::PI / ts {
            return Err(Error::msg(format!("the crossover frequency must be below the Nyquist frequency π/Ts = {} rad/s", lti::fmt_c(std::f64::consts::PI / ts))));
        }
        let c = build(w).ok_or_else(|| {
            Error::msg(format!("a {kind:?} controller cannot give a {pm}° phase margin at {} rad/s", lti::fmt_c(w)))
                .hint("try a lower crossover frequency or a controller with more terms (e.g. \"PID\")")
        })?;
        let (stable, m) = check(&c, g)?;
        if !stable {
            return Err(Error::msg("the tuned loop is unstable at this crossover frequency").hint("try a lower crossover frequency"));
        }
        return Ok((c, w, m.pm));
    }
    let base = analysis::freq_grid(&[g], 40)?;
    let (lo, mut hi) = (base[0].log10() - 1.0, base[base.len() - 1].log10() + 1.0);
    if ts > 0.0 {
        hi = hi.min((0.9 * std::f64::consts::PI / ts).log10());
    }
    // a plant whose gain margin never limits the crossover (a first-order lag, an
    // integrator chain, an unstable first-order pole) would get the top of the grid and
    // huge gains: stay within a decade of its fastest pole or zero (1 rad/s when all are
    // at the origin)
    let (z, p, _) = g.without_delays().zpk_data().unwrap_or_default();
    let corner = z.iter().chain(&p).map(|r| r.0.hypot(r.1)).filter(|m| *m > 0.0).fold(0.0f64, f64::max);
    let cap = if g.is_discrete() { hi } else if corner > 0.0 { (10.0 * corner).log10() } else { 0.0 };
    let hi = hi.min(cap).max(lo + 0.5);
    let grid = analysis::logspace(lo, hi, ((hi - lo) * 40.0) as usize);
    let search = |grid: &[f64], max_lead: f64| search_grid(grid, max_lead, g, pm, &lead, &build);
    // first only crossovers that need modest phase lead; when none works (a double
    // integrator needs the full phase margin as lead), any lead the structure can give
    for max_lead in [AUTO_MAX_LEAD, 89.0] {
        if let Some(found) = search(&grid, max_lead) {
            return Ok(found);
        }
    }
    Err(Error::msg(format!("no {kind:?} controller reaches a {pm}° phase margin with a stable loop"))
        .hint("try another controller type, a smaller phase margin, or give the crossover frequency: pidtune(G, \"PID\", wc)"))
}

/// The fastest crossover on `grid` whose controller gives a stable loop with the phase margin
/// asked for and at least 6 dB of gain margin either way (an unstable plant has a lower
/// gain limit: its gain margin is below 1).
#[allow(clippy::too_many_arguments)]
fn search_grid(grid: &[f64], max_lead: f64, g: &Lti, pm: f64, lead: &dyn Fn(f64) -> f64, build: &dyn Fn(f64) -> Option<Lti>) -> Option<(Lti, f64, f64)> {
    let mut best: Option<(Lti, f64, f64)> = None;
    for &w in grid {
        if lead(w) > max_lead {
            continue;
        }
        let Some(c) = build(w) else { continue };
        // keep real integral action: the integral corner Ki/Kp within a factor 5 below wc
        if let super::Model::Pid { kp, ki, .. } = c.model {
            if kp > 0.0 && ki > 0.0 && ki / kp < w / AUTO_MIN_INTEGRAL {
                continue;
            }
        }
        let Ok((stable, m)) = check(&c, g) else { continue };
        let ok = stable && (m.pm - pm).abs() < 1.0 && (m.wcp / w - 1.0).abs() < 0.02 && (m.gm.ln().abs() >= 2f64.ln() || m.gm.is_infinite());
        if ok {
            best = Some((c, w, m.pm));
        }
    }
    best
}
