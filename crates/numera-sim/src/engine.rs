//! Compile a [`Model`] into an executable form and simulate it.
//!
//! Evaluation follows the usual block-diagram semantics:
//!
//! * **Continuous states** (integrators, transfer functions, state space, PID) are advanced by
//!   the solver. The fixed-step solvers (Euler, RK4) match the generated C code exactly; the
//!   adaptive ones (Dormand–Prince 4(5); Rosenbrock 2(3) and Rodas4 for stiff systems) control the local
//!   error to `rtol`/`atol`.
//! * **Discrete blocks** (unit delay, discrete integrator, zero-order hold, discrete transfer
//!   function) each have a sample time. At a sample hit the block computes its output from its
//!   state (and its input, if it has direct feedthrough), then updates its state; between hits
//!   it holds its output. Adaptive solvers stop exactly on every hit, so several rates and the
//!   continuous states mix correctly.
//! * **Discontinuous blocks** (saturation, switch, relay, sign, abs, step, integrator reset)
//!   keep a *mode* that is frozen while the adaptive solver takes a step. Each has a
//!   zero-crossing function; when one changes sign during a step the crossing is located by
//!   bisection on the solver's dense output, the step is cut there and the modes are updated,
//!   so the solver never integrates across a discontinuity. Fixed-step solvers evaluate these
//!   blocks directly instead (and relays and resets once per step), like the C code.

use crate::model::{flatten, tf_to_ss, BlockKind, Model, Reset, Solver, Ss};
use crate::ode::{self, Rhs};
use std::collections::{BTreeMap, HashMap};

/// Kinds of zero-crossing function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZcKind {
    /// Saturation input minus the lower limit.
    Lower,
    /// Saturation input minus the upper limit.
    Upper,
    /// The input itself (sign, abs).
    Input,
    /// Switch control input minus the threshold.
    Control,
    /// Relay input minus the switch-on point (when off) or switch-off point (when on).
    Relay,
    /// `t - time` for a step block.
    Time(f64),
    /// Integrator reset trigger.
    Reset(Reset),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zc {
    pub block: usize,
    pub kind: ZcKind,
}

/// A model checked, flattened, sorted and with its states laid out — shared by the
/// simulator and the code generator so both give the same results.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The model with subsystems flattened (ids `sub__block`).
    pub model: Model,
    /// For each block, the source block of each input port.
    pub inputs: Vec<Vec<usize>>,
    /// Blocks in evaluation order.
    pub order: Vec<usize>,
    /// For each block, the offset of its first continuous state.
    pub state_offset: Vec<usize>,
    pub n_states: usize,
    /// For each block, the offset of its first discrete state.
    pub dstate_offset: Vec<usize>,
    pub n_dstates: usize,
    /// Sample time of each discrete block.
    pub sample_time: Vec<Option<f64>>,
    /// State-space realisation of `transfer_fn` / `state_space` / `discrete_tf` blocks.
    pub ss: HashMap<usize, Ss>,
    /// Zero-crossing functions of the discontinuous blocks.
    pub zcs: Vec<Zc>,
}

/// Solver statistics.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimStats {
    pub steps: usize,
    pub rejected: usize,
    pub rhs_evals: usize,
    pub jacobians: usize,
    /// Stiff solvers: steps rejected only because the dense output (values between steps)
    /// would have been less accurate than the tolerance; each one lowers an automatic
    /// step-size cap.
    pub dense_rejected: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimResult {
    /// Output times. Adaptive solvers report the `dt` grid plus both sides of every event,
    /// so a time can appear twice (the value just before and just after a jump).
    pub t: Vec<f64>,
    /// Recorded signals by block id (scopes and outports; all blocks if there are none).
    pub signals: BTreeMap<String, Vec<f64>>,
    /// Times of located zero-crossing events (adaptive solvers only).
    pub events: Vec<f64>,
    pub stats: SimStats,
}

/// Run-time state that is not a continuous state.
#[derive(Debug, Clone)]
pub struct RunState {
    /// Discrete states.
    pub xd: Vec<f64>,
    /// Held output of each discrete block.
    pub held: Vec<f64>,
    /// Mode of each discontinuous block (relays: 1 = on).
    pub modes: Vec<i8>,
    /// Blocks with a sample hit in the current major evaluation.
    pub hit: Vec<bool>,
    /// Values for inports (default: the block's `value`).
    pub inports: HashMap<String, f64>,
}

/// Which modes an evaluation may update.
#[derive(Clone, Copy, Debug)]
pub struct Upd {
    /// Saturation, switch, sign, abs, step: recompute from the inputs.
    pub memoryless: bool,
    /// Relays: apply hysteresis switching.
    pub relay: bool,
}

impl Upd {
    /// Major evaluation: every mode follows its inputs.
    pub const ALL: Upd = Upd { memoryless: true, relay: true };
    /// Fixed-step solver stages: memoryless blocks evaluated directly, relays held.
    pub const MINOR: Upd = Upd { memoryless: true, relay: false };
    /// Adaptive solver stages: every mode frozen.
    pub const FROZEN: Upd = Upd { memoryless: false, relay: false };
}

fn split_port(s: &str) -> Result<(&str, usize), String> {
    match s.split_once(':') {
        Some((d, p)) => Ok((d, p.parse::<usize>().map_err(|_| format!("bad port in `{s}`"))?)),
        None => Ok((s, 1)),
    }
}

/// Has a zero-crossing function gone from `g0` to `g` in direction `dir`?
/// Leaving exactly zero counts as a crossing.
pub fn crossed(g0: f64, g: f64, dir: Reset) -> bool {
    let up = (g0 < 0.0 && g >= 0.0) || (g0 == 0.0 && g > 0.0);
    let down = (g0 > 0.0 && g <= 0.0) || (g0 == 0.0 && g < 0.0);
    match dir {
        Reset::Rising => up,
        Reset::Falling => down,
        Reset::Either => up || down,
    }
}

impl ZcKind {
    fn fired(self, g0: f64, g: f64) -> bool {
        match self {
            // time only moves forward; a step that starts exactly at its time is no event
            ZcKind::Time(_) => g0 < 0.0 && g >= 0.0,
            ZcKind::Reset(d) => crossed(g0, g, d),
            _ => crossed(g0, g, Reset::Either),
        }
    }
}

impl Compiled {
    pub fn new(model: &Model) -> Result<Compiled, String> {
        if !(model.dt > 0.0 && model.dt.is_finite()) || !(model.t_end >= 0.0 && model.t_end.is_finite()) {
            return Err("dt must be > 0 and t_end >= 0".into());
        }
        let model = flatten(model)?;
        let mut index = HashMap::new();
        for (i, b) in model.blocks.iter().enumerate() {
            if b.id.is_empty()
                || !b.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || b.id.starts_with(|c: char| c.is_ascii_digit())
            {
                return Err(format!("block id `{}` must be a valid identifier (letters, digits, _)", b.id));
            }
            if index.insert(b.id.clone(), i).is_some() {
                return Err(format!("duplicate block id `{}`", b.id));
            }
        }
        let nb = model.blocks.len();
        let mut inputs: Vec<Vec<Option<usize>>> = model.blocks.iter().map(|b| vec![None; b.kind.n_inputs()]).collect();
        for (src, dst) in &model.connections {
            let (sname, sport) = split_port(src)?;
            let s = *index.get(sname).ok_or_else(|| format!("connection from unknown block `{sname}`"))?;
            if sport != 1 || model.blocks[s].kind.n_outputs() == 0 {
                return Err(format!("block `{sname}` ({}) has no output {sport}", model.blocks[s].kind.type_name()));
            }
            let (dname, port) = split_port(dst)?;
            let d = *index.get(dname).ok_or_else(|| format!("connection to unknown block `{dname}`"))?;
            let slots = &mut inputs[d];
            if port == 0 || port > slots.len() {
                return Err(format!(
                    "block `{dname}` ({}) has {} input(s); port {port} does not exist",
                    model.blocks[d].kind.type_name(),
                    slots.len()
                ));
            }
            if slots[port - 1].is_some() {
                return Err(format!("input {port} of `{dname}` is connected twice"));
            }
            slots[port - 1] = Some(s);
        }
        let mut inputs_ok = Vec::with_capacity(nb);
        for (i, slots) in inputs.into_iter().enumerate() {
            let mut v = Vec::new();
            for (p, s) in slots.into_iter().enumerate() {
                v.push(s.ok_or_else(|| format!("input {} of block `{}` is not connected", p + 1, model.blocks[i].id))?);
            }
            inputs_ok.push(v);
        }

        // State layout, realisations and sample times
        let mut ss = HashMap::new();
        let mut state_offset = vec![0; nb];
        let mut dstate_offset = vec![0; nb];
        let mut sample_time = vec![None; nb];
        let (mut n_states, mut n_dstates) = (0, 0);
        for (i, b) in model.blocks.iter().enumerate() {
            state_offset[i] = n_states;
            dstate_offset[i] = n_dstates;
            if let Some(ts) = b.kind.sample_time(model.dt) {
                if !(ts > 0.0 && ts.is_finite()) {
                    return Err(format!("{}: sample time must be > 0", b.id));
                }
                sample_time[i] = Some(ts);
            }
            n_states += match &b.kind {
                BlockKind::Integrator { .. } => 1,
                BlockKind::Pid { .. } => 2,
                BlockKind::TransferFn { num, den } => {
                    let r = tf_to_ss(num, den).map_err(|e| format!("{}: {e}", b.id))?;
                    let n = r.b.len();
                    ss.insert(i, r);
                    n
                }
                BlockKind::StateSpace { a, b: bb, c, d, x0 } => {
                    let n = bb.len();
                    if a.len() != n || a.iter().any(|r| r.len() != n) || c.len() != n {
                        return Err(format!("{}: A must be {n}×{n} and C must have {n} elements", b.id));
                    }
                    let x0 = if x0.is_empty() { vec![0.0; n] } else { x0.clone() };
                    if x0.len() != n {
                        return Err(format!("{}: x0 must have {n} elements", b.id));
                    }
                    ss.insert(i, Ss { a: a.clone(), b: bb.clone(), c: c.clone(), d: *d, x0 });
                    n
                }
                _ => 0,
            };
            n_dstates += match &b.kind {
                BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } => 1,
                BlockKind::DiscreteTf { num, den, .. } => {
                    let r = tf_to_ss(num, den).map_err(|e| format!("{}: {}", b.id, e.replace("transfer_fn", "discrete_tf")))?;
                    let n = r.b.len();
                    ss.insert(i, r);
                    n
                }
                _ => 0,
            };
        }

        // Evaluation order: a block must come after its sources only if it has direct feedthrough.
        let feedthrough = |i: usize| match &model.blocks[i].kind {
            BlockKind::Integrator { .. } | BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } => false,
            BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::DiscreteTf { .. } => ss[&i].d != 0.0,
            _ => true,
        };
        let mut indeg = vec![0usize; nb];
        let mut succ: Vec<Vec<usize>> = vec![vec![]; nb];
        for d in 0..nb {
            if feedthrough(d) {
                for &s in &inputs_ok[d] {
                    succ[s].push(d);
                    indeg[d] += 1;
                }
            }
        }
        let mut ready: Vec<usize> = (0..nb).filter(|&i| indeg[i] == 0).rev().collect();
        let mut order = Vec::with_capacity(nb);
        while let Some(i) = ready.pop() {
            order.push(i);
            for &d in &succ[i] {
                indeg[d] -= 1;
                if indeg[d] == 0 {
                    ready.push(d);
                }
            }
        }
        if order.len() != nb {
            let stuck: Vec<&str> = (0..nb).filter(|&i| indeg[i] > 0).map(|i| model.blocks[i].id.as_str()).collect();
            return Err(format!(
                "algebraic loop through blocks: {} — insert an integrator, a strictly proper transfer function or a delay in the loop",
                stuck.join(", ")
            ));
        }

        let mut zcs = Vec::new();
        for (i, b) in model.blocks.iter().enumerate() {
            let mut add = |kind| zcs.push(Zc { block: i, kind });
            match &b.kind {
                BlockKind::Saturation { lower, upper } => {
                    if lower > upper {
                        return Err(format!("{}: lower limit is above the upper limit", b.id));
                    }
                    add(ZcKind::Lower);
                    add(ZcKind::Upper);
                }
                BlockKind::Abs | BlockKind::Sign => add(ZcKind::Input),
                BlockKind::Switch { .. } => add(ZcKind::Control),
                BlockKind::Relay { on_point, off_point, .. } => {
                    if off_point > on_point {
                        return Err(format!("{}: the switch-off point must not be above the switch-on point", b.id));
                    }
                    add(ZcKind::Relay)
                }
                BlockKind::Step { time, .. } => add(ZcKind::Time(*time)),
                BlockKind::Integrator { reset: Some(r), .. } => add(ZcKind::Reset(*r)),
                _ => {}
            }
        }
        Ok(Compiled {
            model,
            inputs: inputs_ok,
            order,
            state_offset,
            n_states,
            dstate_offset,
            n_dstates,
            sample_time,
            ss,
            zcs,
        })
    }

    pub fn initial_state(&self) -> Vec<f64> {
        let mut x = vec![0.0; self.n_states];
        for (i, b) in self.model.blocks.iter().enumerate() {
            let o = self.state_offset[i];
            match &b.kind {
                BlockKind::Integrator { x0, .. } => x[o] = *x0,
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } => {
                    for (k, v) in self.ss[&i].x0.iter().enumerate() {
                        x[o + k] = *v;
                    }
                }
                _ => {}
            }
        }
        x
    }

    pub fn initial_discrete_state(&self) -> Vec<f64> {
        let mut xd = vec![0.0; self.n_dstates];
        for (i, b) in self.model.blocks.iter().enumerate() {
            match &b.kind {
                BlockKind::UnitDelay { x0, .. } | BlockKind::DiscreteIntegrator { x0, .. } => xd[self.dstate_offset[i]] = *x0,
                _ => {}
            }
        }
        xd
    }

    pub fn initial_run_state(&self) -> RunState {
        let nb = self.model.blocks.len();
        RunState {
            xd: self.initial_discrete_state(),
            held: vec![0.0; nb],
            modes: vec![0; nb],
            hit: vec![false; nb],
            inports: HashMap::new(),
        }
    }

    /// Block outputs at time t for continuous state x.
    pub fn outputs(&self, t: f64, x: &[f64], rs: &mut RunState, upd: Upd, y: &mut [f64]) {
        for &i in &self.order {
            let b = &self.model.blocks[i];
            let u = |p: usize| y[self.inputs[i][p]];
            let o = self.state_offset[i];
            let mode = &mut rs.modes[i];
            let v = match &b.kind {
                BlockKind::Constant { value } => *value,
                BlockKind::Step { time, before, after } => {
                    if upd.memoryless {
                        *mode = (t >= *time) as i8;
                    }
                    if *mode == 1 { *after } else { *before }
                }
                BlockKind::Sine { amplitude, frequency, phase, bias } => {
                    bias + amplitude * (2.0 * std::f64::consts::PI * frequency * t + phase).sin()
                }
                BlockKind::Ramp { slope, start } => if t >= *start { slope * (t - start) } else { 0.0 },
                BlockKind::Inport { value } => *rs.inports.get(&b.id).unwrap_or(value),
                BlockKind::Gain { k } => k * u(0),
                BlockKind::Sum { signs } => signs
                    .chars()
                    .filter(|c| matches!(c, '+' | '-'))
                    .enumerate()
                    .map(|(p, s)| if s == '-' { -u(p) } else { u(p) })
                    .sum(),
                BlockKind::Product => u(0) * u(1),
                BlockKind::Abs => {
                    if upd.memoryless {
                        *mode = if u(0) < 0.0 { -1 } else { 1 };
                    }
                    if *mode < 0 { -u(0) } else { u(0) }
                }
                BlockKind::Sign => {
                    if upd.memoryless {
                        let v = u(0);
                        *mode = if v > 0.0 { 1 } else if v < 0.0 { -1 } else { 0 };
                    }
                    *mode as f64
                }
                BlockKind::Saturation { lower, upper } => {
                    if upd.memoryless {
                        let v = u(0);
                        *mode = if v < *lower { -1 } else if v > *upper { 1 } else { 0 };
                    }
                    match *mode {
                        -1 => *lower,
                        1 => *upper,
                        _ => u(0),
                    }
                }
                BlockKind::Switch { threshold } => {
                    if upd.memoryless {
                        *mode = (u(1) >= *threshold) as i8;
                    }
                    if *mode == 1 { u(0) } else { u(2) }
                }
                BlockKind::Relay { on_point, off_point, on_value, off_value } => {
                    if upd.relay {
                        if *mode == 0 && u(0) >= *on_point {
                            *mode = 1;
                        } else if *mode == 1 && u(0) <= *off_point {
                            *mode = 0;
                        }
                    }
                    if *mode == 1 { *on_value } else { *off_value }
                }
                BlockKind::Integrator { .. } => x[o],
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } => {
                    let s = &self.ss[&i];
                    s.c.iter().enumerate().map(|(k, c)| c * x[o + k]).sum::<f64>() + if s.d != 0.0 { s.d * u(0) } else { 0.0 }
                }
                BlockKind::Pid { kp, ki, kd, n } => {
                    let e = u(0);
                    kp * e + ki * x[o] + kd * n * (e - x[o + 1])
                }
                BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::Zoh { .. } | BlockKind::DiscreteTf { .. } => {
                    if rs.hit[i] {
                        let od = self.dstate_offset[i];
                        let v = match &b.kind {
                            BlockKind::Zoh { .. } => u(0),
                            BlockKind::DiscreteTf { .. } => {
                                let s = &self.ss[&i];
                                s.c.iter().enumerate().map(|(k, c)| c * rs.xd[od + k]).sum::<f64>()
                                    + if s.d != 0.0 { s.d * u(0) } else { 0.0 }
                            }
                            _ => rs.xd[od],
                        };
                        rs.held[i] = v;
                        v
                    } else {
                        rs.held[i]
                    }
                }
                BlockKind::Scope | BlockKind::Outport => u(0),
                BlockKind::Subsystem { .. } => unreachable!("subsystems are flattened"),
            };
            y[i] = v;
        }
    }

    /// Continuous state derivatives given outputs y.
    pub fn derivatives(&self, x: &[f64], y: &[f64], dx: &mut [f64]) {
        for (i, b) in self.model.blocks.iter().enumerate() {
            let o = self.state_offset[i];
            match &b.kind {
                BlockKind::Integrator { .. } => dx[o] = y[self.inputs[i][0]],
                BlockKind::Pid { n, .. } => {
                    let e = y[self.inputs[i][0]];
                    dx[o] = e;
                    dx[o + 1] = n * (e - x[o + 1]);
                }
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } => {
                    let s = &self.ss[&i];
                    let u = y[self.inputs[i][0]];
                    for r in 0..s.b.len() {
                        dx[o + r] = s.a[r].iter().enumerate().map(|(k, a)| a * x[o + k]).sum::<f64>() + s.b[r] * u;
                    }
                }
                _ => {}
            }
        }
    }

    /// Update the discrete states of the blocks with a sample hit, then clear the hits.
    pub fn discrete_update(&self, y: &[f64], rs: &mut RunState) {
        for (i, b) in self.model.blocks.iter().enumerate() {
            if !rs.hit[i] {
                continue;
            }
            rs.hit[i] = false;
            let od = self.dstate_offset[i];
            let u = || y[self.inputs[i][0]];
            match &b.kind {
                BlockKind::UnitDelay { .. } => rs.xd[od] = u(),
                BlockKind::DiscreteIntegrator { k, .. } => rs.xd[od] += k * self.sample_time[i].unwrap_or(0.0) * u(),
                BlockKind::DiscreteTf { .. } => {
                    let s = &self.ss[&i];
                    let n = s.b.len();
                    let next: Vec<f64> =
                        (0..n).map(|r| s.a[r].iter().enumerate().map(|(k, a)| a * rs.xd[od + k]).sum::<f64>() + s.b[r] * u()).collect();
                    rs.xd[od..od + n].copy_from_slice(&next);
                }
                _ => {}
            }
        }
    }

    /// Values of the zero-crossing functions for outputs y.
    pub fn zc_values(&self, t: f64, y: &[f64], rs: &RunState, g: &mut Vec<f64>) {
        g.clear();
        for z in &self.zcs {
            let i = z.block;
            let u = |p: usize| y[self.inputs[i][p]];
            g.push(match (z.kind, &self.model.blocks[i].kind) {
                (ZcKind::Lower, BlockKind::Saturation { lower, .. }) => u(0) - lower,
                (ZcKind::Upper, BlockKind::Saturation { upper, .. }) => u(0) - upper,
                (ZcKind::Input, _) => u(0),
                (ZcKind::Control, BlockKind::Switch { threshold }) => u(1) - threshold,
                (ZcKind::Relay, BlockKind::Relay { on_point, off_point, .. }) => {
                    if rs.modes[i] == 1 { u(0) - off_point } else { u(0) - on_point }
                }
                (ZcKind::Time(time), _) => t - time,
                (ZcKind::Reset(_), _) => u(1),
                _ => unreachable!(),
            });
        }
    }

    /// Integrators with a reset input whose trigger fired between `g0` and `g` (zero-crossing
    /// values) get the value of their third input. Returns whether any state changed.
    fn apply_resets(&self, g0: &[f64], g: &[f64], y: &[f64], x: &mut [f64]) -> bool {
        let mut any = false;
        for (j, z) in self.zcs.iter().enumerate() {
            if let ZcKind::Reset(_) = z.kind {
                if z.kind.fired(g0[j], g[j]) {
                    x[self.state_offset[z.block]] = y[self.inputs[z.block][2]];
                    any = true;
                }
            }
        }
        any
    }

    /// Which blocks get recorded.
    pub fn recorded(&self) -> Vec<usize> {
        let r: Vec<usize> = self
            .model
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b.kind, BlockKind::Scope | BlockKind::Outport))
            .map(|(i, _)| i)
            .collect();
        if r.is_empty() { (0..self.model.blocks.len()).collect() } else { r }
    }

    pub fn n_steps(&self) -> usize {
        (self.model.t_end / self.model.dt).round() as usize
    }

    /// For fixed-step execution: each discrete block's sample time as a whole number of
    /// base steps `dt` (0 for other blocks).
    pub fn step_divisors(&self) -> Result<Vec<u64>, String> {
        let dt = self.model.dt;
        self.sample_time
            .iter()
            .enumerate()
            .map(|(i, ts)| match ts {
                None => Ok(0),
                Some(ts) => {
                    let n = (ts / dt).round();
                    if n < 1.0 || (n * dt - ts).abs() > 1e-9 * ts {
                        Err(format!(
                            "{}: sample time {ts} must be a whole multiple of the step dt = {dt} for fixed-step solvers and code generation",
                            self.model.blocks[i].id
                        ))
                    } else {
                        Ok(n as u64)
                    }
                }
            })
            .collect()
    }
}

/// Simulation context: the compiled model plus everything that changes while it runs.
struct Sim<'a> {
    c: &'a Compiled,
    rs: RunState,
    y: Vec<f64>,
    /// Mode handling during solver stages.
    stage: Upd,
    rec: Vec<usize>,
    out: SimResult,
}

impl Rhs for Sim<'_> {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]) {
        self.out.stats.rhs_evals += 1;
        self.c.outputs(t, x, &mut self.rs, self.stage, &mut self.y);
        self.c.derivatives(x, &self.y, dx);
    }
}

impl<'a> Sim<'a> {
    fn new(c: &'a Compiled, stage: Upd) -> Sim<'a> {
        let rec = c.recorded();
        let out = SimResult {
            t: Vec::new(),
            signals: rec.iter().map(|&i| (c.model.blocks[i].id.clone(), Vec::new())).collect(),
            events: Vec::new(),
            stats: SimStats::default(),
        };
        Sim { c, rs: c.initial_run_state(), y: vec![0.0; c.model.blocks.len()], stage, rec, out }
    }

    fn eval(&mut self, t: f64, x: &[f64], upd: Upd) {
        self.c.outputs(t, x, &mut self.rs, upd, &mut self.y);
    }

    /// Record the current outputs `y` at time t.
    fn record(&mut self, t: f64) {
        self.out.t.push(t);
        for &i in &self.rec {
            self.out.signals.get_mut(&self.c.model.blocks[i].id).unwrap().push(self.y[i]);
        }
    }

    fn zc(&mut self, t: f64, x: &[f64], g: &mut Vec<f64>) {
        self.eval(t, x, Upd::FROZEN);
        self.c.zc_values(t, &self.y, &self.rs, g);
    }
}

/// Simulate a model with its solver.
pub fn simulate(model: &Model) -> Result<SimResult, String> {
    let c = Compiled::new(model)?;
    match c.model.solver {
        Solver::Euler | Solver::Rk4 => run_fixed(&c),
        Solver::Dopri45 | Solver::Rosenbrock | Solver::Rodas4 => run_adaptive(&c),
    }
}

fn run_fixed(c: &Compiled) -> Result<SimResult, String> {
    let div = c.step_divisors()?;
    let nx = c.n_states;
    let dt = c.model.dt;
    let mut sim = Sim::new(c, Upd::MINOR);
    let mut x = c.initial_state();
    let resets: Vec<usize> = (0..c.zcs.len()).filter(|&j| matches!(c.zcs[j].kind, ZcKind::Reset(_))).collect();
    // previous trigger values (NaN: no crossing on the first step)
    let mut zprev = vec![f64::NAN; c.zcs.len()];
    let mut znow = zprev.clone();
    let (mut k1, mut k2, mut k3, mut k4, mut xt) = (vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx]);
    let steps = c.n_steps();
    for step in 0..=steps {
        let t = step as f64 * dt;
        for (i, d) in div.iter().enumerate() {
            sim.rs.hit[i] = *d > 0 && (step as u64).is_multiple_of(*d);
        }
        sim.eval(t, &x, Upd::ALL);
        if !resets.is_empty() {
            for &j in &resets {
                znow[j] = sim.y[c.inputs[c.zcs[j].block][1]];
            }
            if c.apply_resets(&zprev, &znow, &sim.y, &mut x) {
                sim.eval(t, &x, Upd::ALL);
            }
            std::mem::swap(&mut zprev, &mut znow);
        }
        sim.record(t);
        if step == steps {
            break;
        }
        c.discrete_update(&sim.y, &mut sim.rs);
        sim.out.stats.steps += 1;
        // the first stage reuses the major-step evaluation of the outputs above
        sim.out.stats.rhs_evals += 1;
        match c.model.solver {
            Solver::Euler => {
                c.derivatives(&x, &sim.y, &mut k1);
                for i in 0..nx {
                    x[i] += dt * k1[i];
                }
            }
            _ => {
                c.derivatives(&x, &sim.y, &mut k1);
                for i in 0..nx {
                    xt[i] = x[i] + 0.5 * dt * k1[i];
                }
                sim.f(t + 0.5 * dt, &xt, &mut k2);
                for i in 0..nx {
                    xt[i] = x[i] + 0.5 * dt * k2[i];
                }
                sim.f(t + 0.5 * dt, &xt, &mut k3);
                for i in 0..nx {
                    xt[i] = x[i] + dt * k3[i];
                }
                sim.f(t + dt, &xt, &mut k4);
                for i in 0..nx {
                    x[i] += dt / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
                }
            }
        }
    }
    Ok(sim.out)
}

fn run_adaptive(c: &Compiled) -> Result<SimResult, String> {
    let m = &c.model;
    let rtol = m.rtol.unwrap_or(1e-6);
    let atol = m.atol.unwrap_or(1e-8);
    if !(rtol > 0.0 && atol > 0.0) {
        return Err("rtol and atol must be > 0".into());
    }
    // implicit methods need states; a model without any integrates trivially with dopri
    let method = if c.n_states == 0 { Solver::Dopri45 } else { m.solver };
    let stiff = method != Solver::Dopri45;
    // exponent of the step-size controller: (order of the error estimate) + 1
    let order = match method {
        Solver::Rosenbrock => 3.0,
        Solver::Rodas4 => 4.0,
        _ => 5.0,
    };
    let t_end = m.t_end;
    let dt = m.dt;
    let hmax = match m.max_step {
        Some(h) if h > 0.0 => h,
        Some(_) => return Err("max_step must be > 0".into()),
        None => (t_end / 10.0).max(f64::MIN_POSITIVE),
    };
    let gtol = 1e-9 * dt; // grid matching tolerance

    // distinct sample rates and, per rate, the index of its next hit
    let mut rates: Vec<f64> = Vec::new();
    let mut rate_of = vec![usize::MAX; m.blocks.len()];
    for (i, ts) in c.sample_time.iter().enumerate() {
        if let Some(ts) = ts {
            let r = rates.iter().position(|r| (r - ts).abs() <= 1e-12 * ts).unwrap_or_else(|| {
                rates.push(*ts);
                rates.len() - 1
            });
            rate_of[i] = r;
        }
    }
    let mut rate_k = vec![0u64; rates.len()];

    let mut sim = Sim::new(c, Upd::FROZEN);
    let mut x = c.initial_state();
    let n = x.len();
    let mut t = 0.0;
    let mut grid_k: u64 = 0;
    let (mut g0, mut g1, mut gm) = (Vec::new(), Vec::new(), Vec::new());
    let mut f0 = vec![0.0; n];
    let mut h = f64::NAN;
    let mut zeno = 0usize;
    let mut xm = vec![0.0; n];
    let mut first = true;
    // f(t, x) from the last stage of the previous step, when nothing changed since
    let mut fsal: Option<Vec<f64>> = None;
    // automatic step-size cap from the dense-output accuracy (stiff solvers)
    let mut h_dense = f64::INFINITY;

    loop {
        // ---- major time point: sample hits and mode updates at t ----
        let mut any_hit = false;
        for (r, ts) in rates.iter().enumerate() {
            if (rate_k[r] as f64 * ts - t).abs() <= 1e-9 * ts {
                any_hit = true;
                rate_k[r] += 1;
                for (i, &ri) in rate_of.iter().enumerate() {
                    if ri == r {
                        sim.rs.hit[i] = true;
                    }
                }
            }
        }
        if any_hit || first {
            sim.eval(t, &x, Upd::ALL);
            c.discrete_update(&sim.y, &mut sim.rs);
        }
        match fsal.take() {
            Some(f) if !any_hit => f0 = f,
            _ => sim.f(t, &x, &mut f0),
        }
        sim.zc(t, &x, &mut g0);
        if first {
            h = ode::initial_step(&x, &f0, rtol, atol).min(hmax).min(dt);
            first = false;
        }
        if (grid_k as f64 * dt - t).abs() <= gtol {
            sim.record(t);
            grid_k += 1;
        }
        if t >= t_end - 1e-12 * t_end.max(1.0) {
            break;
        }

        // ---- one accepted solver step (or a cut at an event) ----
        let stop = rates
            .iter()
            .enumerate()
            .map(|(r, ts)| rate_k[r] as f64 * ts)
            .fold(t_end, f64::min);
        let mut jac = None;
        let (t1, step, hh) = loop {
            let mut hh = h.min(hmax).min(h_dense);
            let land = 1.1 * hh >= stop - t;
            if land {
                hh = stop - t;
            }
            if hh <= 16.0 * f64::EPSILON * t.abs().max(1.0) {
                return Err(format!(
                    "step size became too small at t = {t}{}",
                    if stiff { "" } else { " — the system may be stiff: try solver \"rodas4\" or \"rosenbrock\"" }
                ));
            }
            let step = if stiff {
                if jac.is_none() {
                    jac = Some(ode::jacobian(&mut sim, t, &x, &f0, method == Solver::Rodas4));
                    sim.out.stats.jacobians += 1;
                }
                let (j, ft) = jac.as_ref().unwrap();
                if method == Solver::Rodas4 {
                    ode::rodas4_step(&mut sim, t, &x, &f0, j, ft, hh, rtol, atol)
                } else {
                    ode::rosenbrock_step(&mut sim, t, &x, &f0, j, ft, hh, rtol, atol)
                }
            } else {
                Some(ode::dopri_step(&mut sim, t, &x, &f0, hh, rtol, atol))
            };
            // The Rosenbrock interpolants are of lower order than the steps (2 and 3), so long
            // steps would make the output grid and event times between them inaccurate. Their
            // estimated error therefore sets an automatic step-size cap `h_dense`: lowered
            // when it rejects a step, relaxed slowly while the interpolation is comfortably
            // accurate. (Dormand–Prince's interpolant has the method's own 4th order.)
            let de = match &step {
                Some(s) if stiff && s.err <= 1.0 => ode::dense_error(s, &x, &f0, hh, rtol, atol),
                _ => 0.0,
            };
            match step {
                Some(s) if s.err <= 1.0 && de <= 1.0 && s.x1.iter().all(|v| v.is_finite()) => {
                    let grow = if s.err == 0.0 { 5.0 } else { (0.9 * s.err.powf(-1.0 / order)).clamp(0.2, 5.0) };
                    h = hh * grow;
                    if de < 0.3 && hh >= 0.5 * h_dense {
                        h_dense *= 1.2;
                    }
                    break (if land { stop } else { t + hh }, s, hh);
                }
                Some(s) if s.err <= 1.0 && de > 1.0 && s.x1.iter().all(|v| v.is_finite()) => {
                    sim.out.stats.rejected += 1;
                    sim.out.stats.dense_rejected += 1;
                    h_dense = hh * (0.9 * de.powf(-1.0 / order)).clamp(0.1, 0.5);
                    h = h.min(h_dense);
                }
                s => {
                    sim.out.stats.rejected += 1;
                    let e = s.map(|s| s.err).filter(|e| e.is_finite()).unwrap_or(1e6);
                    h = hh * (0.9 * e.powf(-1.0 / order)).clamp(0.1, 0.5);
                }
            }
        };
        sim.out.stats.steps += 1;
        if sim.out.stats.steps > 50_000_000 {
            return Err(format!("too many steps (stopped at t = {t})"));
        }

        // ---- zero crossings in (t, t1] ----
        sim.zc(t1, &step.x1, &mut g1);
        let fired: Vec<usize> = (0..g1.len()).filter(|&j| c.zcs[j].kind.fired(g0[j], g1[j])).collect();
        let (tn, event) = if fired.is_empty() {
            (t1, false)
        } else {
            // bisection for the first time any of them has fired
            let (mut lo, mut hi) = (t, t1);
            for _ in 0..200 {
                if hi - lo <= 4.0 * f64::EPSILON * hi.abs().max(1e-300) + 1e-15 * dt {
                    break;
                }
                let mid = 0.5 * (lo + hi);
                step.dense.eval((mid - t) / hh, &mut xm);
                sim.zc(mid, &xm, &mut gm);
                if fired.iter().any(|&j| c.zcs[j].kind.fired(g0[j], gm[j])) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            (hi, true)
        };
        // grid points inside the step
        while (grid_k as f64) * dt < tn - gtol {
            let tg = grid_k as f64 * dt;
            step.dense.eval((tg - t) / hh, &mut xm);
            sim.eval(tg, &xm, Upd::FROZEN);
            sim.record(tg);
            grid_k += 1;
        }
        if event {
            if tn == t1 { x.copy_from_slice(&step.x1) } else { step.dense.eval((tn - t) / hh, &mut x) };
            // the value just before the event
            sim.zc(tn, &x, &mut g1);
            sim.record(tn);
            sim.eval(tn, &x, Upd::ALL);
            if c.apply_resets(&g0, &g1, &sim.y, &mut x) {
                sim.eval(tn, &x, Upd::ALL);
            }
            if (grid_k as f64 * dt - tn).abs() > gtol {
                sim.record(tn); // just after (a grid point here is recorded below)
            }
            sim.out.events.push(tn);
            zeno = if tn - t <= 1e-12 * tn.abs().max(1.0) { zeno + 1 } else { 0 };
            if zeno > 1000 {
                return Err(format!("too many events at t = {tn} (chattering / Zeno behaviour)"));
            }
        } else {
            x.copy_from_slice(&step.x1);
            // refresh the modes (corrects any crossing too fast to be seen)
            let before = sim.rs.modes.clone();
            sim.eval(tn, &x, Upd::ALL);
            if sim.rs.modes == before {
                fsal = Some(step.f1);
            }
        }
        t = tn;
    }
    if sim.out.t.last().is_none_or(|&tl| tl < t_end - gtol) {
        sim.eval(t, &x, Upd::FROZEN);
        sim.record(t);
    }
    Ok(sim.out)
}

impl SimResult {
    pub fn to_csv(&self) -> String {
        let mut s = String::from("t");
        for k in self.signals.keys() {
            s.push(',');
            s.push_str(k);
        }
        s.push('\n');
        for (r, t) in self.t.iter().enumerate() {
            s.push_str(&format!("{t}"));
            for v in self.signals.values() {
                s.push_str(&format!(",{}", v[r]));
            }
            s.push('\n');
        }
        s
    }
}
