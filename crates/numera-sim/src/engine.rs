//! Compile a [`Model`] into an executable form and simulate it.

use crate::model::{tf_to_ss, BlockKind, Model, Solver, Ss};
use std::collections::{BTreeMap, HashMap};

/// A model checked, sorted and with its states laid out — shared by the simulator
/// and the code generator so both give the same results.
#[derive(Debug, Clone)]
pub struct Compiled {
    pub model: Model,
    /// For each block, the source block of each input port.
    pub inputs: Vec<Vec<usize>>,
    /// Blocks in evaluation order.
    pub order: Vec<usize>,
    /// For each block, the offset of its first state in the state vector.
    pub state_offset: Vec<usize>,
    pub n_states: usize,
    /// State-space realisation of `transfer_fn` / `state_space` blocks.
    pub ss: HashMap<usize, Ss>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimResult {
    pub t: Vec<f64>,
    /// Recorded signals by block id (scopes and outports; all blocks if there are none).
    pub signals: BTreeMap<String, Vec<f64>>,
}

fn n_inputs(k: &BlockKind) -> usize {
    match k {
        BlockKind::Constant { .. }
        | BlockKind::Step { .. }
        | BlockKind::Sine { .. }
        | BlockKind::Ramp { .. }
        | BlockKind::Inport { .. } => 0,
        BlockKind::Sum { signs } => signs.chars().filter(|c| matches!(c, '+' | '-')).count(),
        BlockKind::Product => 2,
        _ => 1,
    }
}

impl Compiled {
    pub fn new(model: &Model) -> Result<Compiled, String> {
        if model.dt <= 0.0 || model.t_end < 0.0 {
            return Err("dt must be > 0 and t_end >= 0".into());
        }
        let mut index = HashMap::new();
        for (i, b) in model.blocks.iter().enumerate() {
            if !b.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || b.id.starts_with(|c: char| c.is_ascii_digit()) {
                return Err(format!("block id `{}` must be a valid identifier (letters, digits, _)", b.id));
            }
            if index.insert(b.id.clone(), i).is_some() {
                return Err(format!("duplicate block id `{}`", b.id));
            }
        }
        let nb = model.blocks.len();
        let mut inputs: Vec<Vec<Option<usize>>> = model.blocks.iter().map(|b| vec![None; n_inputs(&b.kind)]).collect();
        for (src, dst) in &model.connections {
            let s = *index.get(src.as_str()).ok_or_else(|| format!("connection from unknown block `{src}`"))?;
            let (dname, port) = match dst.split_once(':') {
                Some((d, p)) => (d, p.parse::<usize>().map_err(|_| format!("bad port in `{dst}`"))?),
                None => (dst.as_str(), 1),
            };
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

        // State layout and realisations
        let mut ss = HashMap::new();
        let mut state_offset = vec![0; nb];
        let mut n_states = 0;
        for (i, b) in model.blocks.iter().enumerate() {
            state_offset[i] = n_states;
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
                    ss.insert(i, Ss { a: a.clone(), b: bb.clone(), c: c.clone(), d: *d, x0 });
                    n
                }
                _ => 0,
            };
        }

        // Evaluation order: a block must come after its sources only if it has direct feedthrough.
        let feedthrough = |i: usize| match &model.blocks[i].kind {
            BlockKind::Integrator { .. } => false,
            BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } => ss[&i].d != 0.0,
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
        Ok(Compiled { model: model.clone(), inputs: inputs_ok, order, state_offset, n_states, ss })
    }

    pub fn initial_state(&self) -> Vec<f64> {
        let mut x = vec![0.0; self.n_states];
        for (i, b) in self.model.blocks.iter().enumerate() {
            let o = self.state_offset[i];
            match &b.kind {
                BlockKind::Integrator { x0 } => x[o] = *x0,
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

    /// Block outputs at time t for state x.
    pub fn outputs(&self, t: f64, x: &[f64], inport_values: &HashMap<String, f64>, y: &mut [f64]) {
        for &i in &self.order {
            let b = &self.model.blocks[i];
            let u = |p: usize| y[self.inputs[i][p]];
            let o = self.state_offset[i];
            let v = match &b.kind {
                BlockKind::Constant { value } => *value,
                BlockKind::Step { time, before, after } => if t >= *time { *after } else { *before },
                BlockKind::Sine { amplitude, frequency, phase, bias } => {
                    bias + amplitude * (2.0 * std::f64::consts::PI * frequency * t + phase).sin()
                }
                BlockKind::Ramp { slope, start } => if t >= *start { slope * (t - start) } else { 0.0 },
                BlockKind::Inport { value } => *inport_values.get(&b.id).unwrap_or(value),
                BlockKind::Gain { k } => k * u(0),
                BlockKind::Sum { signs } => signs
                    .chars()
                    .filter(|c| matches!(c, '+' | '-'))
                    .enumerate()
                    .map(|(p, s)| if s == '-' { -u(p) } else { u(p) })
                    .sum(),
                BlockKind::Product => u(0) * u(1),
                BlockKind::Saturation { lower, upper } => u(0).clamp(*lower, *upper),
                BlockKind::Integrator { .. } => x[o],
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } => {
                    let s = &self.ss[&i];
                    s.c.iter().enumerate().map(|(k, c)| c * x[o + k]).sum::<f64>() + if s.d != 0.0 { s.d * u(0) } else { 0.0 }
                }
                BlockKind::Pid { kp, ki, kd, n } => {
                    let e = u(0);
                    kp * e + ki * x[o] + kd * n * (e - x[o + 1])
                }
                BlockKind::Scope | BlockKind::Outport => u(0),
            };
            y[i] = v;
        }
    }

    /// State derivatives given outputs y.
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
}

/// Simulate a model with its fixed-step solver.
pub fn simulate(model: &Model) -> Result<SimResult, String> {
    let c = Compiled::new(model)?;
    let nb = model.blocks.len();
    let nx = c.n_states;
    let dt = model.dt;
    let rec = c.recorded();
    let inports = HashMap::new();
    let mut x = c.initial_state();
    let mut y = vec![0.0; nb];
    let mut out = SimResult { t: Vec::new(), signals: rec.iter().map(|&i| (model.blocks[i].id.clone(), Vec::new())).collect() };

    let deriv = |t: f64, x: &[f64], y: &mut [f64], dx: &mut [f64]| {
        c.outputs(t, x, &inports, y);
        c.derivatives(x, y, dx);
    };
    let (mut k1, mut k2, mut k3, mut k4, mut xt) = (vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx]);
    let steps = c.n_steps();
    for step in 0..=steps {
        let t = step as f64 * dt;
        c.outputs(t, &x, &inports, &mut y);
        out.t.push(t);
        for &i in &rec {
            out.signals.get_mut(&model.blocks[i].id).unwrap().push(y[i]);
        }
        if step == steps {
            break;
        }
        match model.solver {
            Solver::Euler => {
                c.derivatives(&x, &y, &mut k1);
                for i in 0..nx {
                    x[i] += dt * k1[i];
                }
            }
            Solver::Rk4 => {
                c.derivatives(&x, &y, &mut k1);
                for i in 0..nx {
                    xt[i] = x[i] + 0.5 * dt * k1[i];
                }
                deriv(t + 0.5 * dt, &xt, &mut y, &mut k2);
                for i in 0..nx {
                    xt[i] = x[i] + 0.5 * dt * k2[i];
                }
                deriv(t + 0.5 * dt, &xt, &mut y, &mut k3);
                for i in 0..nx {
                    xt[i] = x[i] + dt * k3[i];
                }
                deriv(t + dt, &xt, &mut y, &mut k4);
                for i in 0..nx {
                    x[i] += dt / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
                }
            }
        }
    }
    Ok(out)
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
