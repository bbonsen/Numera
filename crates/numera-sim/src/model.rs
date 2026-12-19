//! The block-diagram model, stored as `.nmodel.json`.

use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solver {
    Euler,
    Rk4,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Model {
    pub name: String,
    /// Fixed step size in seconds (also the firmware sample time).
    #[serde(default = "default_dt")]
    pub dt: f64,
    pub t_end: f64,
    #[serde(default = "default_solver")]
    pub solver: Solver,
    pub blocks: Vec<Block>,
    /// `["source", "target:port"]`; the port is 1-based and defaults to 1.
    pub connections: Vec<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Block {
    pub id: String,
    #[serde(flatten)]
    pub kind: BlockKind,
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
    Inport { #[serde(default)] value: f64 },
    // math
    Gain { k: f64 },
    Sum { signs: String },
    Product,
    Saturation { lower: f64, upper: f64 },
    // continuous dynamics
    Integrator { #[serde(default)] x0: f64 },
    TransferFn { num: Vec<f64>, den: Vec<f64> },
    StateSpace { a: Vec<Vec<f64>>, b: Vec<f64>, c: Vec<f64>, #[serde(default)] d: f64, #[serde(default)] x0: Vec<f64> },
    Pid { #[serde(default)] kp: f64, #[serde(default)] ki: f64, #[serde(default)] kd: f64, /// derivative filter coefficient
        #[serde(default = "hundred")] n: f64 },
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
            BlockKind::Saturation { .. } => "saturation",
            BlockKind::Integrator { .. } => "integrator",
            BlockKind::TransferFn { .. } => "transfer_fn",
            BlockKind::StateSpace { .. } => "state_space",
            BlockKind::Pid { .. } => "pid",
            BlockKind::Scope => "scope",
            BlockKind::Outport => "outport",
        }
    }
}

/// SISO state-space realisation used for `transfer_fn` and `state_space` blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Ss {
    pub a: Vec<Vec<f64>>,
    pub b: Vec<f64>,
    pub c: Vec<f64>,
    pub d: f64,
    pub x0: Vec<f64>,
}

/// Controllable canonical form of num(s)/den(s) (coefficients highest power first).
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
