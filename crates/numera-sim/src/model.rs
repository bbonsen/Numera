//! The block-diagram model, stored as `.nmodel.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn one() -> f64 {
    1.0
}
fn hundred() -> f64 {
    100.0
}
fn default_dt() -> f64 {
    0.001
}
fn default_solver() -> Solver {
    Solver::Rk4
}

/// Integration method.
///
/// * `euler`, `rk4` — fixed step `dt`; these are the methods the C code generator supports.
/// * `dopri45` (alias `ode45`) — adaptive Dormand–Prince 4(5) with error control.
/// * `rosenbrock` (alias `ode23s`) — adaptive, linearly implicit Rosenbrock 2(3) method
///   (Shampine–Reichelt) for stiff systems at loose tolerances.
/// * `rodas4` (alias `rodas`) — adaptive 4th-order Rosenbrock method (Hairer–Wanner) for stiff
///   systems at tight tolerances.
///
/// The adaptive methods locate zero crossings of discontinuous blocks and land exactly on
/// discrete sample hits.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solver {
    Euler,
    Rk4,
    #[serde(alias = "ode45")]
    Dopri45,
    #[serde(alias = "ode23s")]
    Rosenbrock,
    #[serde(alias = "rodas")]
    Rodas4,
}

impl Solver {
    pub fn is_fixed_step(self) -> bool {
        matches!(self, Solver::Euler | Solver::Rk4)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Model {
    pub name: String,
    /// Fixed-step solvers: the step size (and the firmware sample time).
    /// Adaptive solvers: the output interval. Also the default sample time of discrete blocks.
    #[serde(default = "default_dt")]
    pub dt: f64,
    pub t_end: f64,
    #[serde(default = "default_solver")]
    pub solver: Solver,
    /// Relative tolerance of the adaptive solvers (default 1e-6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtol: Option<f64>,
    /// Absolute tolerance of the adaptive solvers (default 1e-8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atol: Option<f64>,
    /// Largest step of the adaptive solvers (default t_end / 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_step: Option<f64>,
    pub blocks: Vec<Block>,
    /// `["source", "target:port"]`; ports are 1-based and default to 1. A subsystem with
    /// several outputs is a source as `"sub:2"`.
    pub connections: Vec<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Block {
    pub id: String,
    /// Position in the graphical editor (ignored by the simulator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 2]>,
    #[serde(flatten)]
    pub kind: BlockKind,
}

impl Block {
    pub fn new(id: &str, kind: BlockKind) -> Block {
        Block { id: id.to_string(), pos: None, kind }
    }
}

/// Which zero crossings of an integrator's reset input reset its state.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reset {
    Rising,
    Falling,
    Either,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    // sources
    Constant { value: f64 },
    Step { #[serde(default)] time: f64, #[serde(default)] before: f64, #[serde(default = "one")] after: f64 },
    Sine { #[serde(default = "one")] amplitude: f64, #[serde(default = "one")] frequency: f64, #[serde(default)] phase: f64, #[serde(default)] bias: f64 },
    Ramp { #[serde(default = "one")] slope: f64, #[serde(default)] start: f64 },
    /// External input. In simulation it holds `value`; in firmware it is `model_U.<id>`.
    /// Inside a subsystem it is the subsystem's next input port.
    Inport { #[serde(default)] value: f64 },
    // math
    Gain { k: f64 },
    Sum { signs: String },
    Product,
    Abs,
    Sign,
    // discontinuities (zero-crossing aware with the adaptive solvers)
    Saturation { lower: f64, upper: f64 },
    /// Output input 1 if input 2 >= threshold, else input 3.
    Switch { #[serde(default)] threshold: f64 },
    /// Hysteresis: switches on when the input reaches `on_point`, off when it falls to `off_point`.
    Relay {
        #[serde(default)]
        on_point: f64,
        #[serde(default)]
        off_point: f64,
        #[serde(default = "one")]
        on_value: f64,
        #[serde(default)]
        off_value: f64,
    },
    // continuous dynamics
    /// With `reset`, the integrator has three inputs: the derivative, a reset trigger and the
    /// value the state is set to when the trigger crosses zero in the given direction.
    Integrator {
        #[serde(default)]
        x0: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<Reset>,
    },
    TransferFn { num: Vec<f64>, den: Vec<f64> },
    StateSpace { a: Vec<Vec<f64>>, b: Vec<f64>, c: Vec<f64>, #[serde(default)] d: f64, #[serde(default)] x0: Vec<f64> },
    Pid { #[serde(default)] kp: f64, #[serde(default)] ki: f64, #[serde(default)] kd: f64, /// derivative filter coefficient
        #[serde(default = "hundred")] n: f64 },
    // discrete dynamics; `ts` is the sample time and defaults to the model's `dt`
    /// y[k] = x[k], x[k+1] = u[k].
    UnitDelay { #[serde(default)] x0: f64, #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    /// Forward Euler: y[k] = x[k], x[k+1] = x[k] + k·ts·u[k].
    DiscreteIntegrator {
        #[serde(default = "one")]
        k: f64,
        #[serde(default)]
        x0: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<f64>,
    },
    /// Zero-order hold: samples its input every `ts` and holds it.
    Zoh { #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    /// num(z)/den(z), coefficients highest power of z first.
    DiscreteTf { num: Vec<f64>, den: Vec<f64>, #[serde(default, skip_serializing_if = "Option::is_none")] ts: Option<f64> },
    // hierarchy
    /// A nested diagram. Its `inport` blocks are its inputs and its `outport` blocks its
    /// outputs, numbered in the order they appear. Flattened when the model is compiled.
    Subsystem {
        blocks: Vec<Block>,
        #[serde(default)]
        connections: Vec<(String, String)>,
    },
    // sinks
    Scope,
    /// External output. In firmware it is `model_Y.<id>`.
    Outport,
}

impl BlockKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            BlockKind::Constant { .. } => "constant",
            BlockKind::Step { .. } => "step",
            BlockKind::Sine { .. } => "sine",
            BlockKind::Ramp { .. } => "ramp",
            BlockKind::Inport { .. } => "inport",
            BlockKind::Gain { .. } => "gain",
            BlockKind::Sum { .. } => "sum",
            BlockKind::Product => "product",
            BlockKind::Abs => "abs",
            BlockKind::Sign => "sign",
            BlockKind::Saturation { .. } => "saturation",
            BlockKind::Switch { .. } => "switch",
            BlockKind::Relay { .. } => "relay",
            BlockKind::Integrator { .. } => "integrator",
            BlockKind::TransferFn { .. } => "transfer_fn",
            BlockKind::StateSpace { .. } => "state_space",
            BlockKind::Pid { .. } => "pid",
            BlockKind::UnitDelay { .. } => "unit_delay",
            BlockKind::DiscreteIntegrator { .. } => "discrete_integrator",
            BlockKind::Zoh { .. } => "zoh",
            BlockKind::DiscreteTf { .. } => "discrete_tf",
            BlockKind::Subsystem { .. } => "subsystem",
            BlockKind::Scope => "scope",
            BlockKind::Outport => "outport",
        }
    }

    /// Number of input ports.
    pub fn n_inputs(&self) -> usize {
        match self {
            BlockKind::Constant { .. }
            | BlockKind::Step { .. }
            | BlockKind::Sine { .. }
            | BlockKind::Ramp { .. }
            | BlockKind::Inport { .. } => 0,
            BlockKind::Sum { signs } => signs.chars().filter(|c| matches!(c, '+' | '-')).count(),
            BlockKind::Product => 2,
            BlockKind::Switch { .. } => 3,
            BlockKind::Integrator { reset: Some(_), .. } => 3,
            BlockKind::Subsystem { blocks, .. } => blocks.iter().filter(|b| matches!(b.kind, BlockKind::Inport { .. })).count(),
            _ => 1,
        }
    }

    /// Number of output ports.
    pub fn n_outputs(&self) -> usize {
        match self {
            BlockKind::Scope | BlockKind::Outport => 0,
            BlockKind::Subsystem { blocks, .. } => blocks.iter().filter(|b| matches!(b.kind, BlockKind::Outport)).count(),
            _ => 1,
        }
    }

    /// Sample time of a discrete block (None for continuous / memoryless blocks).
    pub fn sample_time(&self, default_dt: f64) -> Option<f64> {
        match self {
            BlockKind::UnitDelay { ts, .. }
            | BlockKind::DiscreteIntegrator { ts, .. }
            | BlockKind::Zoh { ts }
            | BlockKind::DiscreteTf { ts, .. } => Some(ts.unwrap_or(default_dt)),
            _ => None,
        }
    }
}

/// SISO state-space realisation used for `transfer_fn`, `state_space` and `discrete_tf` blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Ss {
    pub a: Vec<Vec<f64>>,
    pub b: Vec<f64>,
    pub c: Vec<f64>,
    pub d: f64,
    pub x0: Vec<f64>,
}

/// Controllable canonical form of num/den (coefficients highest power first). Works the
/// same for s (continuous) and z (discrete) transfer functions.
pub fn tf_to_ss(num: &[f64], den: &[f64]) -> Result<Ss, String> {
    let den: Vec<f64> = den.iter().copied().skip_while(|&v| v == 0.0).collect();
    if den.is_empty() {
        return Err("transfer_fn: denominator is zero".into());
    }
    let num: Vec<f64> = num.iter().copied().skip_while(|&v| v == 0.0).collect();
    let n = den.len() - 1;
    if num.len() > den.len() {
        return Err("transfer_fn: numerator degree exceeds denominator degree (improper)".into());
    }
    let a0 = den[0];
    let a: Vec<f64> = den.iter().map(|v| v / a0).collect(); // a[0] = 1
    let mut b = vec![0.0; n + 1 - num.len()];
    b.extend(num.iter().map(|v| v / a0));
    let b0 = b[0];
    let mut am = vec![vec![0.0; n]; n];
    for i in 0..n.saturating_sub(1) {
        am[i][i + 1] = 1.0;
    }
    if n > 0 {
        for j in 0..n {
            am[n - 1][j] = -a[n - j];
        }
    }
    let mut bv = vec![0.0; n];
    if n > 0 {
        bv[n - 1] = 1.0;
    }
    let c: Vec<f64> = (0..n).map(|j| b[n - j] - a[n - j] * b0).collect();
    Ok(Ss { a: am, b: bv, c, d: b0, x0: vec![0.0; n] })
}

/// Separator between a subsystem id and an inner block id in a flattened model.
pub const PATH_SEP: &str = "__";

fn split_port(s: &str) -> Result<(&str, usize), String> {
    match s.split_once(':') {
        Some((d, p)) => Ok((d, p.parse::<usize>().map_err(|_| format!("bad port in `{s}`"))?)),
        None => Ok((s, 1)),
    }
}

/// Replace every subsystem by its contents, recursively. Inner blocks get ids
/// `<subsystem>__<block>`; a subsystem's inports and outports become unit gains so that
/// signals keep their names. The result has single-output blocks only.
pub fn flatten(model: &Model) -> Result<Model, String> {
    if !model.blocks.iter().any(|b| matches!(b.kind, BlockKind::Subsystem { .. })) {
        return Ok(model.clone());
    }
    let mut blocks = Vec::new();
    let mut connections = Vec::new();
    // subsystem id -> flattened ids of its input / output pass-throughs
    let mut ins: HashMap<&str, Vec<String>> = HashMap::new();
    let mut outs: HashMap<&str, Vec<String>> = HashMap::new();
    for b in &model.blocks {
        let BlockKind::Subsystem { blocks: sb, connections: sc, .. } = &b.kind else {
            blocks.push(b.clone());
            continue;
        };
        let inner = flatten(&Model { name: b.id.clone(), blocks: sb.clone(), connections: sc.clone(), ..model.clone() })
            .map_err(|e| format!("in subsystem `{}`: {e}", b.id))?;
        let pre = |id: &str| format!("{}{PATH_SEP}{id}", b.id);
        let (mut i_ids, mut o_ids) = (Vec::new(), Vec::new());
        for ib in inner.blocks {
            let id = pre(&ib.id);
            let kind = match ib.kind {
                BlockKind::Inport { .. } => {
                    i_ids.push(id.clone());
                    BlockKind::Gain { k: 1.0 }
                }
                BlockKind::Outport => {
                    o_ids.push(id.clone());
                    BlockKind::Gain { k: 1.0 }
                }
                k => k,
            };
            blocks.push(Block { id, pos: None, kind });
        }
        for (s, d) in inner.connections {
            connections.push((pre(&s), pre(&d)));
        }
        ins.insert(&b.id, i_ids);
        outs.insert(&b.id, o_ids);
    }
    for (src, dst) in &model.connections {
        let (s, sp) = split_port(src)?;
        let s = match outs.get(s) {
            Some(o) => o.get(sp.wrapping_sub(1)).cloned().ok_or_else(|| format!("subsystem `{s}` has {} output(s); port {sp} does not exist", o.len()))?,
            None if sp == 1 => s.to_string(),
            None => return Err(format!("block `{s}` has one output; `{src}` does not exist")),
        };
        let (d, dp) = split_port(dst)?;
        let d = match ins.get(d) {
            Some(i) => i.get(dp.wrapping_sub(1)).cloned().ok_or_else(|| format!("subsystem `{d}` has {} input(s); port {dp} does not exist", i.len()))?,
            None => dst.to_string(),
        };
        connections.push((s, d));
    }
    Ok(Model { blocks, connections, ..model.clone() })
}
