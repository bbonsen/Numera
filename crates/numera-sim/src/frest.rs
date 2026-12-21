//! Frequency-response estimation by simulation (`frestimate`).
//!
//! For each frequency ω a sine `A·sin(ωt)` is added to the input signal (as an `input`
//! linearization point does), the model is simulated for `settle` seconds plus
//! `settle_periods + periods` periods, and the first Fourier coefficient of each output over
//! the last `periods` periods, minus that of the same run without the sine, is divided by
//! the coefficient of the sine actually injected. Nonlinear blocks, delays, charts and
//! discrete blocks are simulated as they are, so the result shows what the model does at
//! that amplitude, also where `linearize` has no exact rule.

use crate::engine::{simulate, Compiled};
use crate::model::{Block, BlockKind, LinKind, LinPoint, Model};
use numera_core::control::poly::C;

/// One simulation: the output times, each output, the injected sine.
type Run = (Vec<f64>, Vec<Vec<f64>>, Vec<f64>);

/// Settings of `frestimate`.
#[derive(Debug, Clone)]
pub struct FreOptions {
    pub amplitude: f64,
    /// Periods measured.
    pub periods: usize,
    /// Periods simulated (after `settle`) before the measurement starts.
    pub settle_periods: usize,
    /// Seconds simulated before the periods start (to reach the operating point).
    pub settle: f64,
}

impl Default for FreOptions {
    fn default() -> Self {
        FreOptions { amplitude: 1.0, periods: 4, settle_periods: 4, settle: 0.0 }
    }
}

/// The source end (`id` or `id:port`) of a signal named like a linearization point; a sink
/// stands for the signal it reads.
fn source_end(m: &Model, sig: &str) -> Result<(String, usize), String> {
    let (id, port) = match sig.split_once(':') {
        Some((id, p)) => (id, p.parse::<usize>().map_err(|_| format!("bad port in `{sig}`"))?),
        None => (sig, 1),
    };
    let b = m.blocks.iter().find(|b| b.id == id).ok_or_else(|| format!("no block `{id}` (blocks inside subsystems are `subsystem__block`)"))?;
    if b.kind.n_outputs() > 0 {
        if port == 0 || port > b.kind.n_outputs() {
            return Err(format!("`{id}` has no output port {port}"));
        }
        return Ok((id.to_string(), port));
    }
    let src = m
        .connections
        .iter()
        .find(|(_, t)| end(t).0 == id)
        .map(|(s, _)| s.clone())
        .ok_or_else(|| format!("`{id}` is not connected"))?;
    let (sid, sp) = end(&src);
    Ok((sid.to_string(), sp))
}

fn end(s: &str) -> (&str, usize) {
    match s.split_once(':') {
        Some((id, p)) => (id, p.parse().unwrap_or(1)),
        None => (s, 1),
    }
}

/// First Fourier coefficient of v(t) over [t0, t1] (trapezoids on the output times, cut at
/// the window's ends), up to a common factor.
fn phasor(t: &[f64], v: &[f64], w: f64, t0: f64, t1: f64) -> C {
    let f = |k: usize| C::new(0.0, -w * t[k]).exp() * C::new(v[k], 0.0);
    let mut s = C::new(0.0, 0.0);
    for k in 0..t.len().saturating_sub(1) {
        let (a, b) = (t[k], t[k + 1]);
        if b <= t0 || a >= t1 || b <= a {
            continue;
        }
        // the part of the segment inside the window, values interpolated
        let (fa, fb) = (f(k), f(k + 1));
        let at = |x: f64| fa + (fb - fa) * C::new((x - a) / (b - a), 0.0);
        let (lo, hi) = (a.max(t0), b.min(t1));
        s = s + (at(lo) + at(hi)) * C::new(0.5 * (hi - lo), 0.0);
    }
    s
}

/// The frequency responses from the signal `input` to each of `outputs` at the frequencies
/// `w` (rad/s): `h[k][j]` for frequency k and output j.
pub fn frestimate(c: &Compiled, input: &str, outputs: &[String], w: &[f64], o: &FreOptions) -> Result<Vec<Vec<C>>, String> {
    if !(o.amplitude.is_finite() && o.amplitude != 0.0) || o.periods == 0 || o.settle.is_nan() || o.settle < 0.0 {
        return Err("the amplitude must be nonzero, periods at least 1 and settle ≥ 0".into());
    }
    let base: Model = c.model.clone();
    let (sid, sp) = source_end(&base, input)?;
    let src = if sp == 1 { sid.clone() } else { format!("{sid}:{sp}") };
    let outs: Vec<String> = outputs
        .iter()
        .map(|s| source_end(&base, s).map(|(id, p)| if p == 1 { id } else { format!("{id}:{p}") }))
        .collect::<Result<_, _>>()?;
    for (sig, name) in std::iter::once((&src, input)).chain(outs.iter().zip(outputs.iter().map(String::as_str))) {
        let (_, width) = crate::linearize::signal_range(c, sig)?;
        if width != 1 {
            return Err(format!("frestimate: `{name}` has {width} elements; use one element, such as a demux output"));
        }
    }
    let mut h = Vec::new();
    for &wk in w {
        if !(wk > 0.0 && wk.is_finite()) {
            return Err("frestimate: the frequencies must be > 0 (rad/s)".into());
        }
        let period = 2.0 * std::f64::consts::PI / wk;
        if period < 20.0 * base.dt {
            return Err(format!(
                "frestimate: {wk} rad/s is too fast for the output interval dt = {}: a period needs at least 20 output points (ω ≤ {:.4})",
                base.dt,
                2.0 * std::f64::consts::PI / (20.0 * base.dt)
            ));
        }
        let t1 = o.settle + (o.settle_periods + o.periods) as f64 * period;
        let t0 = t1 - o.periods as f64 * period;
        let run = |amp: f64| -> Result<Run, String> {
            let mut m = base.clone();
            m.t_end = t1;
            let sine = "nm__fre_sine";
            let sum = "nm__fre_sum";
            m.blocks.retain(|b| !matches!(b.kind, BlockKind::Outport | BlockKind::Scope));
            m.blocks.push(Block::new(sine, BlockKind::Sine { amplitude: amp, frequency: wk / (2.0 * std::f64::consts::PI), phase: 0.0, bias: 0.0 }));
            m.blocks.push(Block::new(sum, BlockKind::Sum { signs: "++".into() }));
            let ids: std::collections::HashSet<String> = m.blocks.iter().map(|b| b.id.clone()).collect();
            m.connections.retain(|(_, t)| ids.contains(end(t).0));
            for (s, _) in m.connections.iter_mut() {
                if end(s) == (sid.as_str(), sp) {
                    *s = sum.to_string();
                }
            }
            m.connections.push((src.clone(), format!("{sum}:1")));
            m.connections.push((sine.to_string(), format!("{sum}:2")));
            m.blocks.push(Block::new("nm__fre_u", BlockKind::Outport));
            m.connections.push((sine.to_string(), "nm__fre_u".into()));
            for (j, e) in outs.iter().enumerate() {
                let id = format!("nm__fre_y{j}");
                m.blocks.push(Block::new(&id, BlockKind::Outport));
                m.connections.push((e.clone(), id));
            }
            m.linearization.clear();
            let r = simulate(&m)?;
            let ys = (0..outs.len()).map(|j| r.signals[&format!("nm__fre_y{j}")].clone()).collect();
            Ok((r.t, ys, r.signals["nm__fre_u"].clone()))
        };
        let (t, ys, u) = run(o.amplitude)?;
        let (tb, yb, _) = run(0.0)?;
        let pu = phasor(&t, &u, wk, t0, t1);
        h.push(ys.iter().zip(&yb).map(|(y, y0)| (phasor(&t, y, wk, t0, t1) - phasor(&tb, y0, wk, t0, t1)) / pu).collect());
    }
    Ok(h)
}

/// The input and output signals of `frestimate` from linearization points.
pub fn io_from_points(points: &[LinPoint]) -> Result<(String, Vec<String>), String> {
    let ins: Vec<&LinPoint> = points.iter().filter(|p| matches!(p.kind, LinKind::Input | LinKind::OpenInput)).collect();
    let outs: Vec<String> = points.iter().filter(|p| matches!(p.kind, LinKind::Output | LinKind::OpenOutput)).map(|p| p.signal.clone()).collect();
    if points.iter().any(|p| p.kind == LinKind::Loop) {
        return Err("frestimate: loop points are not supported; use an input and an output point".into());
    }
    match (ins.as_slice(), outs.is_empty()) {
        ([one], false) => Ok((one.signal.clone(), outs)),
        ([], _) | (_, true) => Err("frestimate: mark one input and at least one output (linearization points, or name them)".into()),
        _ => Err("frestimate: one input at a time".into()),
    }
}
