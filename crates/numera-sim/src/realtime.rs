//! Real-time runs: a fixed-step model paced to the wall clock, for watching a model as it
//! would run on a board, for test benches and for tuning parameters while it runs.
//!
//! The point at time t is computed during the period that starts at t / speed on the wall
//! clock and is shown at its end, as a program on a board would do it. A step that ends after
//! its period is an *overrun*; the run then does not hurry to catch up but goes on from now.
//! Parameters change between two steps: the model is compiled again, and the run goes on with
//! its states if the layout of the model stayed the same.

use crate::engine::{run_fixed_from, Carry, Compiled, Segment, SimResult};
use crate::model::Model;
use std::time::{Duration, Instant};

/// How to run in real time.
#[derive(Clone, Debug)]
pub struct RealTime {
    /// Model seconds per wall-clock second: 1 is real time, 2 twice as fast.
    pub speed: f64,
    /// Model seconds to run; `None` for the model's `t_end`, infinity until stopped.
    pub duration: Option<f64>,
    /// Model seconds of results that are kept (older points are dropped).
    pub keep: f64,
}

impl Default for RealTime {
    fn default() -> Self {
        RealTime { speed: 1.0, duration: None, keep: 120.0 }
    }
}

/// How well the run kept up with the clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RtStats {
    /// Steps done.
    pub steps: u64,
    /// Steps that ended after their period.
    pub overruns: u64,
    /// The longest time that a step ended after its period, in seconds.
    pub max_late: f64,
    /// Computing time of a step relative to its period: on average and the most.
    pub load: f64,
    pub max_load: f64,
    /// Wall-clock seconds since the start.
    pub wall: f64,
    /// Changes of the model that were taken while running.
    pub updates: u32,
    /// Why the last change could not be taken while running.
    pub note: Option<String>,
}

/// What the run does after a step; see [`simulate_realtime`].
pub enum Control {
    Go,
    Stop,
    /// Go on with these parameters.
    Update(Box<Model>),
}

/// The points kept at most, whatever the time.
const MOST_POINTS: usize = 400_000;

/// Run a fixed-step model in real time. `control` is called after every point with the
/// results so far; it paces nothing itself and should return quickly. A run that is stopped
/// ends with the results so far (not with an error).
pub fn simulate_realtime(model: &Model, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control) -> Result<(SimResult, RtStats), String> {
    if !model.solver.is_fixed_step() {
        return Err(format!("real-time runs need a fixed-step solver (euler, rk4 or ros2), not {:?}", model.solver).to_lowercase());
    }
    if !(opts.speed > 0.0 && opts.speed.is_finite()) {
        return Err("the speed of a real-time run must be a number above 0".into());
    }
    let duration = opts.duration.unwrap_or(model.t_end);
    if duration.is_nan() || duration < 0.0 {
        return Err("the duration of a real-time run must be 0 or more (Inf: until stopped)".into());
    }
    let compile = |m: &Model| -> Result<Compiled, String> {
        let mut c = Compiled::new(m)?;
        c.model.t_end = duration; // may be infinite: Compiled::new wants a finite one
        Ok(c)
    };
    let mut c = compile(model)?;
    let dt = c.model.dt;
    let period = dt / opts.speed;
    let keep = ((opts.keep / dt).ceil() as usize).clamp(2, MOST_POINTS);
    let mut stats = RtStats::default();
    let start = Instant::now();
    // the end of the current step's period, in seconds since `start`
    let mut deadline = period;
    let mut began = 0.0; // when the current step began
    let mut carry: Option<Carry> = None;
    loop {
        let mut stop = false;
        let mut update: Option<Box<Model>> = None;
        let mut trim = false;
        let segment = {
            let mut observe = |r: &SimResult| -> bool {
                let now = start.elapsed().as_secs_f64();
                let used = (now - began) / period;
                stats.steps += 1;
                stats.load += (used - stats.load) / stats.steps.min(1000) as f64;
                stats.max_load = stats.max_load.max(used);
                if now > deadline {
                    stats.overruns += 1;
                    stats.max_late = stats.max_late.max(now - deadline);
                    deadline = now; // do not hurry to catch up
                } else {
                    sleep_until(start, deadline);
                }
                stats.wall = start.elapsed().as_secs_f64();
                began = stats.wall;
                deadline += period;
                match control(r, &stats) {
                    Control::Go => {}
                    Control::Stop => stop = true,
                    Control::Update(m) => update = Some(m),
                }
                trim = r.t.len() >= 2 * keep;
                !(stop || update.is_some() || trim)
            };
            run_fixed_from(&c, Some(&mut observe), carry.take())?
        };
        let mut k = match segment {
            Segment::Done((r, ..)) => return Ok((r, stats)),
            Segment::Paused(k) => k,
        };
        if stop {
            return Ok((k.out, stats));
        }
        if trim {
            drop_front(&mut k.out, keep);
        }
        if let Some(m) = update {
            match compile(&m).and_then(|new| same_layout(&c, &new).map(|_| new)) {
                Ok(new) => {
                    c = new;
                    stats.updates += 1;
                    stats.note = None;
                }
                Err(e) => stats.note = Some(e),
            }
        }
        carry = Some(k);
    }
}

/// Wait until `at` seconds after `start`: sleep most of it, and spin the last bit, which the
/// system's sleep is not exact enough for.
fn sleep_until(start: Instant, at: f64) {
    let target = start + Duration::from_secs_f64(at);
    loop {
        let now = Instant::now();
        if now >= target {
            return;
        }
        let left = target - now;
        if left > Duration::from_micros(500) {
            std::thread::sleep(left - Duration::from_micros(300));
        } else {
            std::hint::spin_loop();
        }
    }
}

/// Keep the last `keep` points.
fn drop_front(r: &mut SimResult, keep: usize) {
    let n = r.t.len().saturating_sub(keep);
    if n == 0 {
        return;
    }
    let t0 = r.t[n];
    r.t.drain(..n);
    for v in r.signals.values_mut() {
        v.drain(..n.min(v.len()));
    }
    for tr in r.charts.values_mut() {
        // the states active at t0 stay
        let m = tr.t.iter().rposition(|&t| t <= t0).unwrap_or(0);
        tr.t.drain(..m);
        tr.active.drain(..m);
    }
}

/// Can a run of `old` go on with the states it has as a run of `new`? Only numbers may differ.
fn same_layout(old: &Compiled, new: &Compiled) -> Result<(), String> {
    let restart = |what: &str| Err(format!("{what}; stop and simulate again to use the change"));
    if old.model.dt != new.model.dt || old.model.solver != new.model.solver {
        return restart("the step or the solver changed");
    }
    if (old.ny, old.n_states, old.n_dstates, old.n_modes) != (new.ny, new.n_states, new.n_dstates, new.n_modes)
        || old.sig_off != new.sig_off
        || old.order != new.order
    {
        return restart("the change alters the structure of the model");
    }
    let shape = |c: &Compiled| -> serde_json::Value {
        // a network is not written out: its structure is its members, states, outputs and modes
        let blocks: Vec<serde_json::Value> = c
            .model
            .blocks
            .iter()
            .map(|b| match &b.kind {
                crate::model::BlockKind::PhysicalNetwork(n) => serde_json::json!({"id": b.id, "network": n.members, "states": n.state_names, "outputs": n.output_names, "modes": n.n_modes()}),
                crate::model::BlockKind::PhysicalTap { of, .. } => serde_json::json!({"id": b.id, "tap": of}),
                _ => serde_json::to_value(b).unwrap_or_default(),
            })
            .collect();
        let mut v = serde_json::Value::Array(blocks);
        mask_numbers(&mut v);
        serde_json::json!([v, c.model.connections])
    };
    if shape(old) != shape(new) {
        return restart("blocks, wires or settings other than numbers changed");
    }
    Ok(())
}

fn mask_numbers(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Number(_) => *v = serde_json::Value::Null,
        serde_json::Value::Array(a) => a.iter_mut().for_each(mask_numbers),
        serde_json::Value::Object(o) => {
            o.remove("pos"); // where a block is drawn
            o.values_mut().for_each(mask_numbers)
        }
        _ => {}
    }
}
