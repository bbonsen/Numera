//! Linearizing a block diagram around an operating point.
//!
//! An operating point holds the time, the continuous and discrete states, the inport values
//! and the outputs of the transport delays. It comes from the initial conditions, from a
//! simulation run up to a time ([`snapshot`]) or from a steady-state search ([`trim`]).
//!
//! [`linearize`] works block by block, like a control engineer would: each block gets a
//! linear model of its own, exact where the derivative is known (gains, sums, products,
//! state blocks, lookup tables in their current segment, saturations and switches at their
//! current branch, …) and by central finite differences elsewhere (script blocks and any
//! other block). Transport delays stay exact. The blocks are converted to one sample time
//! — continuous when every block is continuous, otherwise the slowest sample time unless one
//! is asked for — and then interconnected. Linearization points mark the inputs and outputs
//! of the result, and may open loops.

use crate::engine::{delayed, Compiled, RunState, Upd};
use crate::model::{BlockKind, LinKind, LinPoint, MinMaxFn, Model};
use numera_core::control::{la, lti, Lti};
use numera_core::matrix::Matrix;
use std::collections::{BTreeMap, VecDeque};

/// An operating point of a compiled model.
#[derive(Clone, Debug, PartialEq)]
pub struct OpPoint {
    pub t: f64,
    /// Continuous states, in the model's state order.
    pub x: Vec<f64>,
    /// Discrete states (and block memory).
    pub xd: Vec<f64>,
    /// Inport values by (flattened) block id.
    pub inputs: BTreeMap<String, Vec<f64>>,
    /// Output of each transport delay element, held constant (blocks in model order).
    pub delays: Vec<f64>,
    /// Size of the steady-state equations left over (0 for an exact steady state; NaN when
    /// the point was not computed by [`trim`]).
    pub residual: f64,
}

/// How discrete parts are converted to another sample time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Zoh,
    Tustin,
}

#[derive(Clone, Debug)]
pub struct LinOptions {
    /// Sample time of the result: None picks continuous for a continuous model and the
    /// slowest sample time otherwise; Some(0.0) asks for continuous time.
    pub ts: Option<f64>,
    pub method: Method,
    /// Drop the states that the inputs cannot reach or the outputs cannot see.
    pub reduce: bool,
}

impl Default for LinOptions {
    fn default() -> Self {
        LinOptions { ts: None, method: Method::Zoh, reduce: true }
    }
}

/// The linear model and what its states, inputs and outputs are.
#[derive(Clone, Debug)]
pub struct Linearization {
    pub sys: Lti,
    pub states: Vec<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// Remarks, e.g. blocks linearized by finite differences or treated as constant.
    pub notes: Vec<String>,
}

/// Transport-delay elements in model order: (block, element, delay).
fn delay_elems(c: &Compiled) -> Vec<(usize, usize, f64)> {
    let mut v = Vec::new();
    for (i, b) in c.model.blocks.iter().enumerate() {
        if let BlockKind::TransportDelay { delay, .. } | BlockKind::VariableDelay { max_delay: delay, .. } = b.kind {
            for k in 0..c.width(i) {
                v.push((i, k, delay));
            }
        }
    }
    v
}

fn inport_values(c: &Compiled) -> BTreeMap<String, Vec<f64>> {
    let mut m = BTreeMap::new();
    for (i, b) in c.model.blocks.iter().enumerate() {
        if let BlockKind::Inport { value } = &b.kind {
            m.insert(b.id.clone(), (0..c.width(i)).map(|k| value.get(k)).collect());
        }
    }
    m
}

/// The operating point at the initial conditions (t = 0).
pub fn initial_op(c: &Compiled) -> OpPoint {
    let delays = delay_elems(c)
        .iter()
        .map(|&(i, k, _)| match &c.model.blocks[i].kind {
            BlockKind::TransportDelay { initial, .. } | BlockKind::VariableDelay { initial, .. } => initial.get(k),
            _ => unreachable!(),
        })
        .collect();
    let mut x = c.initial_state();
    c.init_networks(&mut c.initial_run_state(), &mut x);
    OpPoint { t: 0.0, x, xd: c.initial_discrete_state(), inputs: inport_values(c), delays, residual: f64::NAN }
}

/// The state of a simulation at time t (the model is simulated from 0 to t).
pub fn snapshot(model: &Model, t: f64) -> Result<OpPoint, String> {
    if !(t >= 0.0 && t.is_finite()) {
        return Err("the snapshot time must be >= 0".into());
    }
    let m = Model { t_end: t, ..model.clone() };
    let c = Compiled::new(&m)?;
    let (_, x, rs) = crate::engine::simulate_final(&c)?;
    let delays = delay_elems(&c)
        .iter()
        .map(|&(i, k, d)| match &c.model.blocks[i].kind {
            BlockKind::TransportDelay { initial, .. } => delayed(&rs.delay_hist[&i][k], t - d, initial.get(k)),
            // a steady state: the delay holds its latest input
            BlockKind::VariableDelay { initial, .. } => rs.delay_hist[&i][k].back().map_or(initial.get(k), |p| p.1),
            _ => unreachable!(),
        })
        .collect();
    Ok(OpPoint { t, x, xd: rs.xd, inputs: inport_values(&c), delays, residual: f64::NAN })
}

/// Check that an operating point fits the compiled model.
pub fn check_op(c: &Compiled, op: &OpPoint) -> Result<(), String> {
    if op.x.len() != c.n_states {
        return Err(format!("the operating point has {} continuous states, the model {}", op.x.len(), c.n_states));
    }
    if op.xd.len() != c.n_dstates {
        return Err(format!("the operating point has {} discrete states, the model {}", op.xd.len(), c.n_dstates));
    }
    let nd = delay_elems(c).len();
    if op.delays.len() != nd {
        return Err(format!("the operating point has {} delay outputs, the model {nd}", op.delays.len()));
    }
    Ok(())
}

/// Run-time state at an operating point: discrete blocks sample at t (their outputs follow
/// from their states), charts keep the outputs of their committed state, delays hold.
fn op_state(c: &Compiled, op: &OpPoint) -> RunState {
    let mut rs = c.initial_run_state();
    rs.xd.clone_from(&op.xd);
    rs.inports = op.inputs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (j, &(i, k, _)) in delay_elems(c).iter().enumerate() {
        rs.delay_hist.get_mut(&i).unwrap()[k] = VecDeque::from([(f64::NEG_INFINITY, op.delays[j])]);
    }
    for (i, b) in c.model.blocks.iter().enumerate() {
        match &b.kind {
            BlockKind::Chart { .. } => {
                let info = &c.charts[&i];
                let od = c.dstate_offset[i];
                let v = info.port_values(&op.xd[od..od + info.size()]);
                let mut at = 0;
                for &s in &c.outs[i] {
                    rs.held[c.sig_off[s]..c.sig_off[s] + c.sig_w[s]].copy_from_slice(&v[at..at + c.sig_w[s]]);
                    at += c.sig_w[s];
                }
            }
            _ => rs.hit[i] = c.sample_time[i].is_some(),
        }
    }
    rs
}

/// Block outputs at an operating point (modes follow the signals).
fn op_outputs(c: &Compiled, op: &OpPoint, rs: &mut RunState) -> Result<Vec<f64>, String> {
    let mut y = vec![0.0; c.ny];
    c.outputs(op.t, &op.x, rs, Upd::ALL, &mut y);
    if let Some(e) = rs.error.take() {
        return Err(e);
    }
    Ok(y)
}

// ------------------------------------------------------------ steady state

/// What [`trim`] solves for: values that are given (fixed) and targets.
#[derive(Clone, Debug, Default)]
pub struct TrimSpec {
    pub t: f64,
    /// Inport values: a number fixes the element, NaN leaves it free. Inports not listed
    /// keep their value.
    pub inputs: BTreeMap<String, Vec<f64>>,
    /// Signals ("id" or "id:port") and the value each element must have.
    pub outputs: BTreeMap<String, Vec<f64>>,
    /// States of blocks (by id): a number fixes the element, NaN leaves it free (the
    /// default). The derivatives of fixed states are still required to be zero.
    pub states: BTreeMap<String, Vec<f64>>,
    /// Start from this point instead of the initial conditions.
    pub start: Option<OpPoint>,
}

enum Var {
    X(usize),
    Xd(usize),
    In(String, usize),
    Delay(usize),
}

/// A steady state: continuous derivatives zero, discrete states unchanged by an update,
/// delays holding their input, and the requested outputs; solved by Levenberg–Marquardt on
/// finite-difference Jacobians. `residual` in the result tells how well it was met.
pub fn trim(c: &Compiled, spec: &TrimSpec) -> Result<OpPoint, String> {
    let mut op = spec.start.clone().unwrap_or_else(|| initial_op(c));
    check_op(c, &op)?;
    op.t = spec.t;
    // fixed values and free variables
    let mut vars: Vec<Var> = Vec::new();
    let mut fixed_x = vec![false; c.n_states];
    for (id, vals) in &spec.states {
        let at = state_indices(c, id)?;
        let n = at.len();
        if vals.len() != n && vals.len() != 1 {
            return Err(format!("trim: `{id}` has {n} states, {} values given", vals.len()));
        }
        for (k, &j) in at.iter().enumerate() {
            let v = if vals.len() == 1 { vals[0] } else { vals[k] };
            if !v.is_nan() {
                op.x[j] = v;
                fixed_x[j] = true;
            }
        }
    }
    vars.extend((0..c.n_states).filter(|&j| !fixed_x[j]).map(Var::X));
    for (i, b) in c.model.blocks.iter().enumerate() {
        let n = match &b.kind {
            BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::RateLimiter { .. } => c.width(i),
            BlockKind::DiscreteTf { .. } => c.ss[&i].n(),
            _ => 0,
        };
        vars.extend((0..n).map(|k| Var::Xd(c.dstate_offset[i] + k)));
    }
    for (id, vals) in &spec.inputs {
        let cur = op.inputs.get_mut(id).ok_or_else(|| format!("trim: no inport `{id}`"))?;
        if vals.len() != cur.len() && vals.len() != 1 {
            return Err(format!("trim: inport `{id}` has width {}, {} values given", cur.len(), vals.len()));
        }
        for k in 0..cur.len() {
            let v = if vals.len() == 1 { vals[0] } else { vals[k] };
            if v.is_nan() {
                vars.push(Var::In(id.clone(), k));
            } else {
                cur[k] = v;
            }
        }
    }
    let delays = delay_elems(c);
    vars.extend((0..delays.len()).map(Var::Delay));
    let targets: Vec<(usize, f64)> = spec
        .outputs
        .iter()
        .map(|(sig, vals)| {
            let (off, w) = signal_range(c, sig)?;
            if vals.len() != w && vals.len() != 1 {
                return Err(format!("trim: signal `{sig}` has width {w}, {} values given", vals.len()));
            }
            Ok((0..w).map(|k| (off + k, if vals.len() == 1 { vals[0] } else { vals[k] })).collect::<Vec<_>>())
        })
        .collect::<Result<Vec<_>, String>>()?
        .into_iter()
        .flatten()
        .collect();

    let get = |op: &OpPoint, v: &Var| match v {
        Var::X(j) => op.x[*j],
        Var::Xd(j) => op.xd[*j],
        Var::In(id, k) => op.inputs[id][*k],
        Var::Delay(j) => op.delays[*j],
    };
    let set = |op: &mut OpPoint, v: &Var, val: f64| match v {
        Var::X(j) => op.x[*j] = val,
        Var::Xd(j) => op.xd[*j] = val,
        Var::In(id, k) => op.inputs.get_mut(id).unwrap()[*k] = val,
        Var::Delay(j) => op.delays[*j] = val,
    };
    let xd_vars: Vec<usize> = vars.iter().filter_map(|v| if let Var::Xd(j) = v { Some(*j) } else { None }).collect();
    let residual = |op: &OpPoint| -> Result<Vec<f64>, String> {
        let mut rs = op_state(c, op);
        let y = op_outputs(c, op, &mut rs)?;
        let mut dx = vec![0.0; c.n_states];
        c.derivatives(&op.x, &y, &rs, &mut dx);
        let mut r = dx;
        if !xd_vars.is_empty() {
            let before = rs.xd.clone();
            c.discrete_update(&y, &mut rs);
            r.extend(xd_vars.iter().map(|&j| rs.xd[j] - before[j]));
        }
        for (j, &(i, k, _)) in delays.iter().enumerate() {
            r.push(op.delays[j] - y[c.in_idx(i, 0, k)]);
        }
        r.extend(targets.iter().map(|&(at, v)| y[at] - v));
        Ok(r)
    };
    // A free network state that nothing reads (the angle of a spinning shaft) cannot stand
    // still: it keeps its value and its derivative is not required to be zero.
    let r0 = residual(&op)?;
    let mut drop_rows = vec![false; r0.len()];
    let mut in_network = vec![false; c.n_states];
    for (i, b) in c.model.blocks.iter().enumerate() {
        if let BlockKind::PhysicalNetwork(net) = &b.kind {
            in_network[c.state_offset[i]..c.state_offset[i] + net.n_states()].fill(true);
        }
    }
    vars.retain(|v| {
        let Var::X(j) = *v else { return true };
        if !in_network[j] {
            return true;
        }
        let mut p = op.clone();
        p.x[j] += 1.0 + p.x[j].abs();
        let Ok(rp) = residual(&p) else { return true };
        if rp.len() == r0.len() && rp.iter().zip(&r0).all(|(a, b)| a == b || (a.is_nan() && b.is_nan())) {
            drop_rows[j] = true;
            false
        } else {
            true
        }
    });
    let residual = |op: &OpPoint| -> Result<Vec<f64>, String> {
        let r = residual(op)?;
        Ok(r.into_iter().zip(&drop_rows).filter(|(_, &d)| !d).map(|(v, _)| v).collect())
    };
    let norm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>().sqrt();
    let mut r = residual(&op)?;
    let mut lambda = 1e-3;
    let nv = vars.len();
    for _ in 0..200 {
        let nr = norm(&r);
        if nr <= 1e-12 || nv == 0 {
            break;
        }
        // Jacobian by central differences
        let mut jac = Matrix::zeros(r.len(), nv);
        for (q, v) in vars.iter().enumerate() {
            let z = get(&op, v);
            let h = 1e-6 * z.abs().max(1.0);
            let mut p = op.clone();
            set(&mut p, v, z + h);
            let rp = residual(&p)?;
            set(&mut p, v, z - h);
            let rm = residual(&p)?;
            for e in 0..r.len() {
                jac.set(e, q, (rp[e] - rm[e]) / (2.0 * h));
            }
        }
        let jt = jac.transpose();
        let jtj = la::mm(&jt, &jac).map_err(|e| e.message)?;
        let jtr = la::mm(&jt, &Matrix::col_vec(r.clone())).map_err(|e| e.message)?;
        let mut improved = false;
        for _ in 0..12 {
            let mut lhs = jtj.clone();
            for q in 0..nv {
                lhs.set(q, q, jtj.get(q, q) * (1.0 + lambda) + 1e-14);
            }
            let Ok(delta) = la::solve(&lhs, &jtr) else {
                lambda *= 10.0;
                continue;
            };
            let mut p = op.clone();
            for (q, v) in vars.iter().enumerate() {
                set(&mut p, v, get(&op, v) - delta.get(q, 0));
            }
            let rp = residual(&p)?;
            if norm(&rp) < nr && rp.iter().all(|v| v.is_finite()) {
                op = p;
                r = rp;
                lambda = (lambda / 10.0).max(1e-12);
                improved = true;
                break;
            }
            lambda *= 10.0;
        }
        if !improved {
            break;
        }
    }
    op.residual = norm(&r);
    Ok(op)
}

/// The continuous states of a block (by id), of a physical component (`J`: its states in
/// a network, in order) or one state of a network by name (`J.w`).
pub fn state_indices(c: &Compiled, id: &str) -> Result<Vec<usize>, String> {
    if let Some(i) = c.model.blocks.iter().position(|b| b.id == id) {
        let n = state_count(c, i);
        if n == 0 {
            return Err(format!("trim: `{id}` has no continuous states"));
        }
        return Ok((0..n).map(|k| c.state_offset[i] + k).collect());
    }
    let mut at = Vec::new();
    let mut members = false;
    for (i, b) in c.model.blocks.iter().enumerate() {
        if let BlockKind::PhysicalNetwork(net) = &b.kind {
            members |= net.members.iter().any(|m| m == id);
            for (k, name) in net.state_names.iter().enumerate() {
                if name == id || name.strip_prefix(id).is_some_and(|r| r.starts_with('.')) {
                    at.push(c.state_offset[i] + k);
                }
            }
        }
    }
    match (at.is_empty(), members) {
        (false, _) => Ok(at),
        (true, true) => Err(format!("trim: the component `{id}` has no states of its own (they may belong to a component it is joined to)")),
        (true, false) => Err(format!("trim: no block, component or state `{id}`")),
    }
}

fn state_count(c: &Compiled, i: usize) -> usize {
    let next = (i + 1..c.model.blocks.len()).map(|j| c.state_offset[j]).next().unwrap_or(c.n_states);
    next - c.state_offset[i]
}

/// Position in `y` and width of a signal named "id" or "id:port".
pub fn signal_range(c: &Compiled, sig: &str) -> Result<(usize, usize), String> {
    let sig = c.model.signal_alias.get(sig).map_or(sig, |s| s.as_str());
    let (id, port) = match sig.rsplit_once(':') {
        Some((id, p)) => (id, p.parse::<usize>().map_err(|_| format!("bad port in signal `{sig}`"))?),
        None => (sig, 1),
    };
    let i = c.model.blocks.iter().position(|b| b.id == id).ok_or_else(|| format!("no block `{id}` for signal `{sig}`"))?;
    // a sink (outport, scope) stands for the signal it reads
    let ports = if c.outs[i].is_empty() { &c.inputs[i] } else { &c.outs[i] };
    let s = *ports.get(port.wrapping_sub(1)).ok_or_else(|| format!("`{id}` has no port {port}"))?;
    Ok((c.sig_off[s], c.sig_w[s]))
}

// ------------------------------------------------------------ one block

/// The linear model of one block: local inputs and outputs are positions in `y`.
#[derive(Clone, Debug)]
struct Lin {
    ins: Vec<usize>,
    outs: Vec<usize>,
    a: Matrix,
    b: Matrix,
    c: Matrix,
    d: Matrix,
    /// 0 for continuous, else the sample time.
    ts: f64,
    /// A pure delay per element (`ins[k]` delayed to `outs[k]`).
    delay: Option<f64>,
    /// One sample of delay per element (a unit delay): exactly a delay of `ts` in
    /// continuous time.
    unit_delay: bool,
    states: Vec<String>,
}

/// Builds a [`Lin`] with inputs given by their position in `y`.
struct Builder {
    outs: Vec<usize>,
    n: usize,
    a: Vec<(usize, usize, f64)>,
    b: Vec<(usize, usize, f64)>,
    c: Vec<(usize, usize, f64)>,
    d: Vec<(usize, usize, f64)>,
}

impl Builder {
    fn new(outs: Vec<usize>, n: usize) -> Builder {
        Builder { outs, n, a: vec![], b: vec![], c: vec![], d: vec![] }
    }
    fn finish(self, ts: f64, names: Vec<String>) -> Lin {
        let mut ins: Vec<usize> = self.b.iter().chain(&self.d).map(|e| e.1).collect();
        ins.sort_unstable();
        ins.dedup();
        let col = |j: usize| ins.binary_search(&j).unwrap();
        let (n, p, m) = (self.n, self.outs.len(), ins.len());
        let mut a = Matrix::zeros(n, n);
        let mut b = Matrix::zeros(n, m);
        let mut c = Matrix::zeros(p, n);
        let mut d = Matrix::zeros(p, m);
        for &(r, q, v) in &self.a {
            a.set(r, q, a.get(r, q) + v);
        }
        for &(r, j, v) in &self.b {
            b.set(r, col(j), b.get(r, col(j)) + v);
        }
        for &(r, q, v) in &self.c {
            c.set(r, q, c.get(r, q) + v);
        }
        for &(r, j, v) in &self.d {
            d.set(r, col(j), d.get(r, col(j)) + v);
        }
        Lin { ins, outs: self.outs, a, b, c, d, ts, delay: None, unit_delay: false, states: names }
    }
}

fn state_names(id: &str, n: usize) -> Vec<String> {
    if n == 1 { vec![id.to_string()] } else { (1..=n).map(|k| format!("{id}({k})")).collect() }
}

/// Every output element of block i (all ports).
fn all_outs(c: &Compiled, i: usize) -> Vec<usize> {
    c.outs[i].iter().flat_map(|&s| c.sig_off[s]..c.sig_off[s] + c.sig_w[s]).collect()
}

/// Every input element of block i (all ports, without repeats).
fn all_ins(c: &Compiled, i: usize) -> Vec<usize> {
    let mut v: Vec<usize> = c.inputs[i].iter().flat_map(|&s| c.sig_off[s]..c.sig_off[s] + c.sig_w[s]).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Central finite differences of block i: outputs (and, with `states`, the pending next
/// values of its discrete states) against its inputs (and those states).
fn finite_diff(c: &Compiled, i: usize, op: &OpPoint, rs: &RunState, y: &[f64], states: usize) -> Result<Lin, String> {
    let outs = all_outs(c, i);
    let ins = all_ins(c, i);
    let od = c.dstate_offset[i];
    let ts = c.sample_time[i].unwrap_or(0.0);
    let eval = |yy: &[f64], xd: &[f64]| -> Result<Vec<f64>, String> {
        let mut r = rs.clone();
        let mut yy = yy.to_vec();
        r.xd[od..od + states].copy_from_slice(xd);
        r.hit[i] = c.sample_time[i].is_some();
        c.block_outputs(i, op.t, &op.x, &mut r, Upd::FROZEN, &mut yy);
        if let Some(e) = r.error {
            return Err(e);
        }
        let mut v: Vec<f64> = outs.iter().map(|&j| yy[j]).collect();
        v.extend((0..states).map(|k| r.xd[od + states + k]));
        Ok(v)
    };
    let xd0: Vec<f64> = rs.xd[od..od + states].to_vec();
    let nv = ins.len() + states;
    let mut jac = Matrix::zeros(outs.len() + states, nv);
    for q in 0..nv {
        let (mut yp, mut ym, mut xp, mut xm) = (y.to_vec(), y.to_vec(), xd0.clone(), xd0.clone());
        let z = if q < ins.len() { y[ins[q]] } else { xd0[q - ins.len()] };
        let h = 1e-6 * z.abs().max(1.0);
        if q < ins.len() {
            yp[ins[q]] += h;
            ym[ins[q]] -= h;
        } else {
            xp[q - ins.len()] += h;
            xm[q - ins.len()] -= h;
        }
        let (fp, fm) = (eval(&yp, &xp)?, eval(&ym, &xm)?);
        for e in 0..fp.len() {
            jac.set(e, q, (fp[e] - fm[e]) / (2.0 * h));
        }
    }
    let (p, m, n) = (outs.len(), ins.len(), states);
    Ok(Lin {
        ins,
        outs,
        a: la::part(&jac, p, p + n, m, m + n),
        b: la::part(&jac, p, p + n, 0, m),
        c: la::part(&jac, 0, p, m, m + n),
        d: la::part(&jac, 0, p, 0, m),
        ts: if n > 0 || c.sample_time[i].is_some() { ts } else { 0.0 },
        delay: None,
        unit_delay: false,
        states: state_names(&c.model.blocks[i].id, n),
    })
}

/// The linear model of block i at the operating point; None when its outputs do not depend
/// on any signal (sources, sinks, logic).
fn block_lin(c: &Compiled, i: usize, op: &OpPoint, rs: &RunState, y: &[f64], notes: &mut Vec<String>) -> Result<Option<Lin>, String> {
    let b = &c.model.blocks[i];
    let id = b.id.as_str();
    let w = c.width(i);
    let nin = c.inputs[i].len();
    let inp = |p: usize, k: usize| c.in_idx(i, p, k);
    let u = |p: usize, k: usize| y[c.in_idx(i, p, k)];
    let out = |k: usize| c.out_idx(i, k);
    let mode = |k: usize, d: usize| rs.modes[c.mode_offset[i] + k * c.modes_per_elem[i] + d];
    let ts = c.sample_time[i].unwrap_or(0.0);
    let elementwise = |f: &dyn Fn(&mut Builder, usize)| {
        let mut bl = Builder::new((0..w).map(out).collect(), 0);
        for k in 0..w {
            f(&mut bl, k);
        }
        bl.finish(0.0, vec![])
    };
    // a conditional subsystem that does not execute holds its outputs: constant
    if !c.runs(i, y) {
        return Ok(None);
    }
    let lin = match &b.kind {
        BlockKind::Condition { .. } | BlockKind::If { .. } | BlockKind::SwitchCase { .. } => return Ok(None),
        BlockKind::Merge { .. } => match c.merge_pick(i, y) {
            Some(p) => elementwise(&|bl, k| bl.d.push((k, inp(p, k), 1.0))),
            None => return Ok(None),
        },
        BlockKind::BusSelector { .. } => {
            let from = c.sig_off[c.inputs[i][0]];
            let mut bl = Builder::new(all_outs(c, i), 0);
            let mut r = 0;
            for (&os, &off) in c.outs[i].iter().zip(&c.bus_sel[&i]) {
                for k in 0..c.sig_w[os] {
                    bl.d.push((r, from + off + k, 1.0));
                    r += 1;
                }
            }
            bl.finish(0.0, vec![])
        }
        BlockKind::Constant { .. }
        | BlockKind::Step { .. }
        | BlockKind::Pulse { .. }
        | BlockKind::Sine { .. }
        | BlockKind::Ramp { .. }
        | BlockKind::Inport { .. }
        | BlockKind::FromWorkspace { .. }
        | BlockKind::FromFile { .. }
        | BlockKind::RandomNumber { .. }
        | BlockKind::SignalBuilder { .. }
        | BlockKind::Scope
        | BlockKind::XyScope
        | BlockKind::Terminator
        | BlockKind::ToWorkspace { .. }
        | BlockKind::ToFile { .. }
        | BlockKind::Display { .. }
        | BlockKind::Led { .. }
        | BlockKind::Outport
        | BlockKind::Sign
        | BlockKind::Relay { .. }
        | BlockKind::Relational { .. }
        | BlockKind::Logic { .. }
        | BlockKind::Quantizer { .. } => return Ok(None),
        BlockKind::Chart { .. } => {
            notes.push(format!("{id}: a state machine is constant between its transitions, so it linearizes to zero"));
            return Ok(None);
        }
        BlockKind::Gain { k: g } => elementwise(&|bl, k| bl.d.push((k, inp(0, k), g.get(k)))),
        BlockKind::Sum { signs } if nin == 1 => {
            let s = c.inputs[i][0];
            let sg = if signs.contains('-') { -1.0 } else { 1.0 };
            let mut bl = Builder::new(vec![out(0)], 0);
            for e in 0..c.sig_w[s] {
                bl.d.push((0, c.sig_off[s] + e, sg));
            }
            bl.finish(0.0, vec![])
        }
        BlockKind::Sum { signs } => {
            let sg: Vec<f64> = signs.chars().filter(|c| matches!(c, '+' | '-')).map(|c| if c == '-' { -1.0 } else { 1.0 }).collect();
            elementwise(&|bl, k| {
                for (p, s) in sg.iter().enumerate() {
                    bl.d.push((k, inp(p, k), *s));
                }
            })
        }
        BlockKind::Product => elementwise(&|bl, k| {
            bl.d.push((k, inp(0, k), u(1, k)));
            bl.d.push((k, inp(1, k), u(0, k)));
        }),
        BlockKind::MinMax { function, inputs: 1 } => {
            let s = c.inputs[i][0];
            let vals: Vec<f64> = (0..c.sig_w[s]).map(|e| y[c.sig_off[s] + e]).collect();
            let mut bl = Builder::new(vec![out(0)], 0);
            bl.d.push((0, c.sig_off[s] + pick(*function, &vals), 1.0));
            bl.finish(0.0, vec![])
        }
        BlockKind::MinMax { function, .. } => elementwise(&|bl, k| {
            let vals: Vec<f64> = (0..nin).map(|p| u(p, k)).collect();
            bl.d.push((k, inp(pick(*function, &vals), k), 1.0));
        }),
        BlockKind::Abs => elementwise(&|bl, k| bl.d.push((k, inp(0, k), if mode(k, 0) < 0 { -1.0 } else { 1.0 }))),
        BlockKind::Saturation { .. } => elementwise(&|bl, k| {
            if mode(k, 0) == 0 {
                bl.d.push((k, inp(0, k), 1.0));
            }
        }),
        BlockKind::DeadZone { .. } => elementwise(&|bl, k| {
            if mode(k, 0) != 0 {
                bl.d.push((k, inp(0, k), 1.0));
            }
        }),
        BlockKind::Switch { .. } => elementwise(&|bl, k| bl.d.push((k, inp(if mode(k, 0) == 1 { 0 } else { 2 }, k), 1.0))),
        BlockKind::Lookup1d { table, .. } => {
            let ax = &c.axes[&i][0];
            elementwise(&|bl, k| {
                let r = mode(k, 0) as usize;
                let f = |x: f64| ax.at(r, x, table);
                let x = u(0, k);
                let h = 1e-6 * x.abs().max(1.0);
                // piecewise linear: exact within the segment
                bl.d.push((k, inp(0, k), (f(x + h) - f(x - h)) / (2.0 * h)));
            })
        }
        BlockKind::Lookup2d { table, .. } => {
            let ax = &c.axes[&i];
            elementwise(&|bl, k| {
                let (rr, rc) = (mode(k, 0) as usize, mode(k, 1) as usize);
                let f = |xr: f64, xc: f64| crate::lookup::at2(&ax[0], &ax[1], rr, rc, xr, xc, table);
                let (xr, xc) = (u(0, k), u(1, k));
                let (hr, hc) = (1e-6 * xr.abs().max(1.0), 1e-6 * xc.abs().max(1.0));
                // bilinear: exact within the cell
                bl.d.push((k, inp(0, k), (f(xr + hr, xc) - f(xr - hr, xc)) / (2.0 * hr)));
                bl.d.push((k, inp(1, k), (f(xr, xc + hc) - f(xr, xc - hc)) / (2.0 * hc)));
            })
        }
        BlockKind::Backlash { width, .. } => {
            let od = c.dstate_offset[i];
            elementwise(&|bl, k| {
                let (m, x, h) = (rs.xd[od + k], u(0, k), 0.5 * width);
                let tol = 1e-9 * (1.0 + x.abs() + h);
                // engaged: the output follows the input
                if (m - (x - h)).abs() <= tol || (m - (x + h)).abs() <= tol {
                    bl.d.push((k, inp(0, k), 1.0));
                }
            })
        }
        BlockKind::Mux { .. } | BlockKind::BusCreator { .. } => {
            let mut bl = Builder::new(all_outs(c, i), 0);
            let mut r = 0;
            for &s in &c.inputs[i] {
                for e in 0..c.sig_w[s] {
                    // integer and boolean elements of a bus type are piecewise constant
                    let cast = c.bus_cast.get(&i).map(|d| d[r]);
                    if cast.is_none_or(|d| matches!(d, crate::model::DataType::Double | crate::model::DataType::Single)) {
                        bl.d.push((r, c.sig_off[s] + e, 1.0));
                    }
                    r += 1;
                }
            }
            bl.finish(0.0, vec![])
        }
        BlockKind::Demux { .. } => {
            let s = c.inputs[i][0];
            let mut bl = Builder::new(all_outs(c, i), 0);
            for e in 0..c.sig_w[s] {
                bl.d.push((e, c.sig_off[s] + e, 1.0));
            }
            bl.finish(0.0, vec![])
        }
        BlockKind::Integrator { .. } => {
            let mut bl = Builder::new((0..w).map(out).collect(), w);
            for k in 0..w {
                bl.b.push((k, inp(0, k), 1.0));
                bl.c.push((k, k, 1.0));
            }
            bl.finish(0.0, state_names(id, w))
        }
        BlockKind::Pid { kp, ki, kd, n } => {
            let mut bl = Builder::new((0..w).map(out).collect(), 2 * w);
            for k in 0..w {
                // x1' = e, x2' = n (e - x2), y = kp e + ki x1 + kd n (e - x2)
                bl.b.push((k, inp(0, k), 1.0));
                bl.b.push((w + k, inp(0, k), *n));
                bl.a.push((w + k, w + k, -n));
                bl.c.push((k, k, *ki));
                bl.c.push((k, w + k, -kd * n));
                bl.d.push((k, inp(0, k), kp + kd * n));
            }
            let mut names = state_names(&format!("{id}.integral"), w);
            names.extend(state_names(&format!("{id}.filter"), w));
            bl.finish(0.0, names)
        }
        BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::DiscreteTf { .. } | BlockKind::Heat1d { .. } => {
            let s = &c.ss[&i];
            let mut bl = Builder::new((0..s.p()).map(out).collect(), s.n());
            let sin = |q: usize| {
                let (p, k) = c.ss_port(i, q);
                inp(p, k)
            };
            for (r, (ar, br)) in s.a.iter().zip(&s.b).enumerate() {
                bl.a.extend(ar.iter().enumerate().map(|(q, v)| (r, q, *v)));
                bl.b.extend(br.iter().enumerate().map(|(q, v)| (r, sin(q), *v)));
            }
            for (r, (cr, dr)) in s.c.iter().zip(&s.d).enumerate() {
                bl.c.extend(cr.iter().enumerate().map(|(q, v)| (r, q, *v)));
                bl.d.extend(dr.iter().enumerate().map(|(q, v)| (r, sin(q), *v)));
            }
            bl.finish(if matches!(b.kind, BlockKind::DiscreteTf { .. }) { ts } else { 0.0 }, state_names(id, s.n()))
        }
        BlockKind::TransportDelay { delay, .. } => Lin {
            ins: (0..w).map(|k| inp(0, k)).collect(),
            outs: (0..w).map(out).collect(),
            a: Matrix::zeros(0, 0),
            b: Matrix::zeros(0, w),
            c: Matrix::zeros(w, 0),
            d: Matrix::zeros(w, w),
            ts: 0.0,
            delay: Some(*delay),
            unit_delay: false,
            states: vec![],
        },
        BlockKind::VariableDelay { max_delay, .. } => {
            let d = c.variable_delay(u(1, 0), *max_delay);
            notes.push(format!("{id}: linearized as a fixed delay of {d} (the value of its delay input)"));
            Lin {
                ins: (0..w).map(|k| inp(0, k)).collect(),
                outs: (0..w).map(out).collect(),
                a: Matrix::zeros(0, 0),
                b: Matrix::zeros(0, w),
                c: Matrix::zeros(w, 0),
                d: Matrix::zeros(w, w),
                ts: 0.0,
                delay: Some(d),
                unit_delay: false,
                states: vec![],
            }
        }
        BlockKind::Derivative { c: Some(tc) } => {
            // s / (c s + 1): x' = (u - x)/c, y = (u - x)/c
            let mut bl = Builder::new((0..w).map(out).collect(), w);
            for k in 0..w {
                bl.a.push((k, k, -1.0 / tc));
                bl.b.push((k, inp(0, k), 1.0 / tc));
                bl.c.push((k, k, -1.0 / tc));
                bl.d.push((k, inp(0, k), 1.0 / tc));
            }
            bl.finish(0.0, state_names(id, w))
        }
        BlockKind::Derivative { c: None } => {
            notes.push(format!("{id}: a derivative linearizes to zero unless c is set (then s/(c·s + 1))"));
            return Ok(None);
        }
        BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } => {
            let g = if let BlockKind::DiscreteIntegrator { k, .. } = b.kind { Some(k * ts) } else { None };
            let mut bl = Builder::new((0..w).map(out).collect(), w);
            for k in 0..w {
                bl.b.push((k, inp(0, k), g.unwrap_or(1.0)));
                bl.c.push((k, k, 1.0));
                if g.is_some() {
                    bl.a.push((k, k, 1.0));
                }
            }
            let mut l = bl.finish(ts, state_names(id, w));
            l.unit_delay = g.is_none();
            l
        }
        BlockKind::Zoh { .. } => elementwise(&|bl, k| bl.d.push((k, inp(0, k), 1.0))),
        BlockKind::RateLimiter { rising, falling, .. } => {
            let od = c.dstate_offset[i];
            let mut bl = Builder::new((0..w).map(out).collect(), 0);
            for k in 0..w {
                let (prev, x) = (rs.xd[od + k], u(0, k));
                let dd = x - prev;
                // not limiting: the output is the input; limiting: it ramps whatever the input
                if prev.is_nan() || (dd >= falling * ts && dd <= rising * ts) {
                    bl.d.push((k, inp(0, k), 1.0));
                }
            }
            bl.finish(0.0, vec![])
        }
        BlockKind::Script { state, ts: sts, .. } => {
            let n = if sts.is_some() { state.values().map(|v| v.len()).sum() } else { 0 };
            notes.push(format!("{id}: script block linearized by finite differences"));
            finite_diff(c, i, op, rs, y, n)?
        }
        BlockKind::Subsystem { .. } => unreachable!("subsystems are flattened"),
        BlockKind::PhysicalTap { .. } => return Ok(None), // its outputs are in its network's model
        BlockKind::PhysicalNetwork(net) => {
            let ns = net.n_states();
            let o = c.state_offset[i];
            let x0: Vec<f64> = op.x[o..o + ns].to_vec();
            let u0: Vec<f64> = (0..nin).map(|p| u(p, 0)).collect();
            let mo = c.mode_offset[i];
            let modes = &rs.modes[mo..mo + net.n_modes()];
            // the outputs of the network block, then those of its tap: (output, place in y)
            let tap = c.tap_of.iter().find(|(_, &j)| j == i).map(|(&t, _)| t);
            let mut rows: Vec<(usize, usize)> = net.main_outputs().iter().enumerate().map(|(q, &k)| (k, out(q))).collect();
            if let Some(t) = tap {
                rows.extend(net.tap_outputs().iter().enumerate().map(|(q, &k)| (k, c.out_idx(t, q))));
            }
            let no = rows.len();
            let mut bl = Builder::new(rows.iter().map(|r| r.1).collect(), ns);
            if let Some(l) = net.linearize(&u0, &x0, modes) {
                for r in 0..ns {
                    bl.a.extend((0..ns).map(|q| (r, q, l.a[r][q])));
                    bl.b.extend((0..nin).map(|q| (r, inp(q, 0), l.b[r][q])));
                }
                for (r, &(k, _)) in rows.iter().enumerate() {
                    bl.c.extend((0..ns).map(|q| (r, q, l.c[k][q])));
                    bl.d.extend((0..nin).map(|q| (r, inp(q, 0), l.d[k][q])));
                }
                return Ok(Some(bl.finish(0.0, net.state_names_at(modes).to_vec())));
            }
            // central differences of the network's own equations
            let f = |uu: &[f64], xx: &[f64]| {
                let (mut dx, mut ym, mut yt) = (vec![0.0; ns], vec![0.0; net.n_outputs()], vec![0.0; net.tap_outputs().len()]);
                net.derivatives_at(uu, xx, modes, &mut dx);
                net.outputs_at(uu, xx, modes, &mut ym);
                net.tap_outputs_at(uu, xx, modes, &mut yt);
                ym.extend(yt);
                (dx, ym)
            };
            for q in 0..ns + nin {
                let (mut up, mut um, mut xp, mut xm) = (u0.clone(), u0.clone(), x0.clone(), x0.clone());
                let z = if q < ns { x0[q] } else { u0[q - ns] };
                let h = 1e-6 * z.abs().max(1.0);
                if q < ns {
                    xp[q] += h;
                    xm[q] -= h;
                } else {
                    up[q - ns] += h;
                    um[q - ns] -= h;
                }
                let ((dp, yp), (dm, ym)) = (f(&up, &xp), f(&um, &xm));
                for r in 0..ns {
                    let v = (dp[r] - dm[r]) / (2.0 * h);
                    if q < ns { bl.a.push((r, q, v)) } else { bl.b.push((r, inp(q - ns, 0), v)) }
                }
                for r in 0..no {
                    let v = (yp[r] - ym[r]) / (2.0 * h);
                    if q < ns { bl.c.push((r, q, v)) } else { bl.d.push((r, inp(q - ns, 0), v)) }
                }
            }
            notes.push(format!("{id}: physical network ({}) linearized by finite differences (its equations are singular at this point)", net.members.join(", ")));
            bl.finish(0.0, net.state_names_at(modes).to_vec())
        }
        BlockKind::Fmu { .. } => return Err(format!("{id}: an FMU block cannot be linearized yet")),
        _ => {
            notes.push(format!("{id}: {} block linearized by finite differences", b.kind.type_name()));
            finite_diff(c, i, op, rs, y, 0)?
        }
    };
    Ok(Some(lin))
}

/// The argument a min/max block passes on (the first of equal ones; NaN is skipped).
fn pick(f: MinMaxFn, v: &[f64]) -> usize {
    let mut best = 0;
    for (p, &x) in v.iter().enumerate().skip(1) {
        let better = match f {
            MinMaxFn::Max => x > v[best] || v[best].is_nan(),
            MinMaxFn::Min => x < v[best] || v[best].is_nan(),
        };
        if better && !x.is_nan() {
            best = p;
        }
    }
    best
}

// ------------------------------------------------------------ sample-time conversion

fn err(e: numera_core::error::Error) -> String {
    e.message
}

fn method_name(m: Method) -> &'static str {
    match m {
        Method::Zoh => "zoh",
        Method::Tustin => "tustin",
    }
}

/// Convert a block's model to sample time `ts` (0: continuous).
fn convert(mut l: Lin, ts: f64, method: Method, id: &str, notes: &mut Vec<String>) -> Result<Lin, String> {
    if let Some(d) = l.delay {
        if ts == 0.0 {
            return Ok(l);
        }
        // a whole number of samples: a shift register per element
        let nf = d / ts;
        let n = nf.round();
        if (nf - n).abs() > 1e-9 * nf.max(1.0) || n < 1.0 {
            return Err(format!(
                "{id}: the delay {d} is not a whole number of samples of {ts}; pick a sample time that divides it (option ts)"
            ));
        }
        let (n, w) = (n as usize, l.ins.len());
        let mut a = Matrix::zeros(n * w, n * w);
        let mut b = Matrix::zeros(n * w, w);
        let mut c = Matrix::zeros(w, n * w);
        for k in 0..w {
            b.set(k * n, k, 1.0);
            for j in 1..n {
                a.set(k * n + j, k * n + j - 1, 1.0);
            }
            c.set(k, k * n + n - 1, 1.0);
        }
        l.a = a;
        l.b = b;
        l.c = c;
        l.d = Matrix::zeros(w, w);
        l.delay = None;
        l.ts = ts;
        l.states = (0..w).flat_map(|k| (1..=n).map(move |j| format!("{id}{}.z{j}", if w > 1 { format!("({})", k + 1) } else { String::new() }))).collect();
        return Ok(l);
    }
    let n = l.a.rows;
    if l.ts == ts || n == 0 {
        l.ts = if n == 0 { 0.0 } else { ts };
        return Ok(l);
    }
    if ts == 0.0 && l.unit_delay {
        // one sample of delay is exactly a delay of ts
        let w = l.ins.len();
        return Ok(Lin {
            a: Matrix::zeros(0, 0),
            b: Matrix::zeros(0, w),
            c: Matrix::zeros(w, 0),
            d: Matrix::zeros(w, w),
            delay: Some(l.ts),
            ts: 0.0,
            unit_delay: false,
            states: vec![],
            ..l
        });
    }
    let sys = Lti::ss(l.a.clone(), l.b.clone(), l.c.clone(), l.d.clone(), l.ts).map_err(err)?;
    let conv = |g: &Lti, m: Method| -> Result<Lti, String> {
        if ts == 0.0 {
            lti::d2c(g, method_name(m)).map_err(err)
        } else if g.ts == 0.0 {
            lti::c2d(g, ts, method_name(m)).map_err(err)
        } else {
            let r = ts / g.ts;
            if (r - r.round()).abs() < 1e-9 * r && r.round() >= 1.0 {
                // held input over r fast samples: A^r and (I + A + … + A^(r-1)) B
                let (a, b, c, d) = g.ss_data().map_err(err)?;
                let mut ar = la::eye(a.rows);
                let mut sum = Matrix::zeros(a.rows, a.rows);
                for _ in 0..r.round() as usize {
                    sum = la::add(&sum, &ar);
                    ar = la::mm(&ar, &a).map_err(err)?;
                }
                Lti::ss(ar, la::mm(&sum, &b).map_err(err)?, c, d, ts).map_err(err)
            } else {
                let gc = lti::d2c(g, method_name(m)).map_err(err)?;
                lti::c2d(&gc, ts, method_name(m)).map_err(err)
            }
        }
    };
    let g = match conv(&sys, method) {
        Ok(g) => g,
        Err(e) if method == Method::Zoh => {
            notes.push(format!("{id}: zoh conversion failed ({e}); used tustin"));
            conv(&sys, Method::Tustin)?
        }
        Err(e) => return Err(format!("{id}: {e}")),
    };
    let (a, b, c, d) = g.ss_data().map_err(err)?;
    Ok(Lin { a, b, c, d, ts, ..l })
}

// ------------------------------------------------------------ the whole diagram

struct Channel {
    at: usize,
    name: String,
}

/// Linearize the compiled model at `op` between the given linearization points.
pub fn linearize(c: &Compiled, points: &[LinPoint], op: &OpPoint, opts: &LinOptions) -> Result<Linearization, String> {
    check_op(c, op)?;
    let mut notes = Vec::new();
    let mut rs = op_state(c, op);
    let y = op_outputs(c, op, &mut rs)?;

    // inputs, outputs and loop openings
    let ny = c.ny;
    let mut ins: Vec<Channel> = Vec::new();
    let mut outs: Vec<(Channel, bool)> = Vec::new();
    let mut open = vec![false; ny];
    for p in points {
        let (off, w) = signal_range(c, &p.signal)?;
        for k in 0..w {
            let name = if w == 1 { p.signal.clone() } else { format!("{}[{}]", p.signal, k + 1) };
            let at = off + k;
            match p.kind {
                LinKind::Input => ins.push(Channel { at, name }),
                LinKind::Output => outs.push((Channel { at, name }, false)),
                LinKind::OpenInput => {
                    open[at] = true;
                    ins.push(Channel { at, name });
                }
                LinKind::OpenOutput => {
                    open[at] = true;
                    outs.push((Channel { at, name }, false));
                }
                LinKind::Loop => {
                    open[at] = true;
                    ins.push(Channel { at, name: name.clone() });
                    outs.push((Channel { at, name }, true));
                }
            }
        }
    }
    if ins.is_empty() || outs.is_empty() {
        return Err("linearize needs at least one input and one output: mark linearization points on signals, or name them".into());
    }

    // every block's own model
    let mut lins: Vec<(String, Lin)> = Vec::new();
    for i in 0..c.model.blocks.len() {
        if let Some(l) = block_lin(c, i, op, &rs, &y, &mut notes)? {
            lins.push((c.model.blocks[i].id.clone(), l));
        }
    }
    // one sample time for all
    let ts = match opts.ts {
        Some(t) if t < 0.0 || !t.is_finite() => return Err("the sample time must be >= 0".into()),
        Some(t) => t,
        None => lins.iter().filter(|(_, l)| l.a.rows > 0 || l.unit_delay).map(|(_, l)| l.ts).fold(0.0, f64::max),
    };
    let lins: Vec<(String, Lin)> =
        lins.into_iter().map(|(id, l)| convert(l, ts, opts.method, &id, &mut notes).map(|l| (id, l))).collect::<Result<_, _>>()?;

    // assemble: x' = A x + B yc, y = C x + D yc + F w, z = Z yc, yc = S y + E u
    let n: usize = lins.iter().map(|(_, l)| l.a.rows).sum();
    let q: usize = lins.iter().filter(|(_, l)| l.delay.is_some()).map(|(_, l)| l.ins.len()).sum();
    let (m, p) = (ins.len(), outs.len());
    let mut a = Matrix::zeros(n, n);
    let mut bb = Matrix::zeros(n, ny);
    let mut cc = Matrix::zeros(ny, n);
    let mut dd = Matrix::zeros(ny, ny);
    let mut f = Matrix::zeros(ny, q);
    let mut z = Matrix::zeros(q, ny);
    let mut tau = Vec::new();
    let mut states = Vec::new();
    let (mut so, mut sq) = (0, 0);
    for (_, l) in &lins {
        if let Some(d) = l.delay {
            for k in 0..l.ins.len() {
                f.set(l.outs[k], sq, 1.0);
                z.set(sq, l.ins[k], 1.0);
                tau.push(d);
                sq += 1;
            }
            continue;
        }
        let nl = l.a.rows;
        for r in 0..nl {
            for j in 0..nl {
                a.set(so + r, so + j, l.a.get(r, j));
            }
            for (col, &g) in l.ins.iter().enumerate() {
                bb.set(so + r, g, bb.get(so + r, g) + l.b.get(r, col));
            }
        }
        for (row, &o) in l.outs.iter().enumerate() {
            for j in 0..nl {
                cc.set(o, so + j, l.c.get(row, j));
            }
            for (col, &g) in l.ins.iter().enumerate() {
                dd.set(o, g, dd.get(o, g) + l.d.get(row, col));
            }
        }
        states.extend(l.states.iter().cloned());
        so += nl;
    }
    let mut s = la::eye(ny);
    for (j, &o) in open.iter().enumerate() {
        if o {
            s.set(j, j, 0.0);
        }
    }
    let mut e = Matrix::zeros(ny, m);
    for (k, ch) in ins.iter().enumerate() {
        e.set(ch.at, k, 1.0);
    }
    let mm = |x: &Matrix, y: &Matrix| la::mm(x, y).map_err(err);
    let lhs = la::sub(&la::eye(ny), &mm(&dd, &s)?);
    let rhs = la::blocks(&[&[&cc, &mm(&dd, &e)?, &f]]);
    let sol = la::solve(&lhs, &rhs).map_err(|_| "the linearized diagram has an algebraic loop without dynamics (it is ill-posed)".to_string())?;
    let (yx, yu, yw) = (la::part(&sol, 0, ny, 0, n), la::part(&sol, 0, ny, n, n + m), la::part(&sol, 0, ny, n + m, n + m + q));
    let ycx = mm(&s, &yx)?;
    let ycu = la::add(&mm(&s, &yu)?, &e);
    let ycw = mm(&s, &yw)?;
    let mut o = Matrix::zeros(p, ny);
    for (k, (ch, neg)) in outs.iter().enumerate() {
        o.set(k, ch.at, if *neg { -1.0 } else { 1.0 });
    }
    let ac = la::add(&a, &mm(&bb, &ycx)?);
    let bu = mm(&bb, &ycu)?;
    let bw = mm(&bb, &ycw)?;
    let (cy, dyu, dyw) = (mm(&o, &yx)?, mm(&o, &yu)?, mm(&o, &yw)?);
    let (cz, dzu, dzw) = (mm(&z, &ycx)?, mm(&z, &ycu)?, mm(&z, &ycw)?);

    // keep the states (and delay channels) the inputs reach and the outputs see
    let (keep_x, keep_w) = if opts.reduce { reachable(&ac, &bu, &bw, &cy, &dyw, &cz, &dzu, &dzw) } else { (vec![true; n], vec![true; q]) };
    let kx: Vec<usize> = (0..n).filter(|&j| keep_x[j]).collect();
    let kw: Vec<usize> = (0..q).filter(|&j| keep_w[j]).collect();
    let all_m: Vec<usize> = (0..m).collect();
    let all_p: Vec<usize> = (0..p).collect();
    let pick_m = |x: &Matrix, r: &[usize], c: &[usize]| {
        let mut out = Matrix::zeros(r.len(), c.len());
        for (i, &ri) in r.iter().enumerate() {
            for (j, &cj) in c.iter().enumerate() {
                out.set(i, j, x.get(ri, cj));
            }
        }
        out
    };
    let a = pick_m(&ac, &kx, &kx);
    let bu = pick_m(&bu, &kx, &all_m);
    let cy = pick_m(&cy, &all_p, &kx);
    let sys = if kw.is_empty() {
        Lti::ss(a, bu, cy, dyu, ts).map_err(err)?
    } else {
        let b = la::blocks(&[&[&bu, &pick_m(&bw, &kx, &kw)]]);
        let cmat = la::blocks(&[&[&cy], &[&pick_m(&cz, &kw, &kx)]]);
        let d = la::blocks(&[&[&dyu, &pick_m(&dyw, &all_p, &kw)], &[&pick_m(&dzu, &kw, &all_m), &pick_m(&dzw, &kw, &kw)]]);
        Lti::lft(a, b, cmat, d, kw.iter().map(|&j| tau[j]).collect(), 0.0)
    };
    notes.sort();
    notes.dedup();
    Ok(Linearization {
        sys,
        states: kx.iter().map(|&j| states[j].clone()).collect(),
        inputs: ins.into_iter().map(|c| c.name).collect(),
        outputs: outs.into_iter().map(|(c, _)| c.name).collect(),
        notes,
    })
}

/// Structural reachability: states and delay channels that the inputs reach, intersected
/// with those that reach the outputs.
#[allow(clippy::too_many_arguments)]
fn reachable(a: &Matrix, bu: &Matrix, bw: &Matrix, cy: &Matrix, dyw: &Matrix, cz: &Matrix, dzu: &Matrix, dzw: &Matrix) -> (Vec<bool>, Vec<bool>) {
    let (n, q, m, p) = (a.rows, cz.rows, bu.cols, cy.rows);
    // nodes: states 0..n, channels n..n+q
    let nz = |x: f64| x != 0.0;
    // edge from -> to
    let edge = |from: usize, to: usize| -> bool {
        match (from < n, to < n) {
            (true, true) => nz(a.get(to, from)),
            (false, true) => nz(bw.get(to, from - n)),
            (true, false) => nz(cz.get(to - n, from)),
            (false, false) => nz(dzw.get(to - n, from - n)),
        }
    };
    let total = n + q;
    let flood = |mut seen: Vec<bool>, forward: bool| {
        let mut stack: Vec<usize> = (0..total).filter(|&j| seen[j]).collect();
        while let Some(j) = stack.pop() {
            let next: Vec<usize> = (0..total).filter(|&k| !seen[k] && if forward { edge(j, k) } else { edge(k, j) }).collect();
            for k in next {
                seen[k] = true;
                stack.push(k);
            }
        }
        seen
    };
    let from_inputs: Vec<bool> =
        (0..total).map(|j| (0..m).any(|u| if j < n { nz(bu.get(j, u)) } else { nz(dzu.get(j - n, u)) })).collect();
    let to_outputs: Vec<bool> = (0..total).map(|j| (0..p).any(|o| if j < n { nz(cy.get(o, j)) } else { nz(dyw.get(o, j - n)) })).collect();
    let fwd = flood(from_inputs, true);
    let bwd = flood(to_outputs, false);
    let keep: Vec<bool> = (0..total).map(|j| fwd[j] && bwd[j]).collect();
    (keep[..n].to_vec(), keep[n..].to_vec())
}

// ------------------------------------------------------------ the language functions

use numera_core::containers::StructArray;
use numera_core::error::{Error, Result as NResult};
use numera_core::interp::Interpreter;
use numera_core::strings::StrArray;
use numera_core::value::Value;
use std::rc::Rc;

fn texts(v: &Value, what: &str) -> NResult<Vec<String>> {
    Ok(match v {
        Value::Str(s) | Value::Char(s) => vec![s.clone()],
        Value::Strs(a) => a.data.clone(),
        Value::Cell(c) => c.data.iter().map(|x| x.as_str().map(String::from)).collect::<NResult<_>>()?,
        Value::Num(m) if m.is_empty() => vec![],
        _ => return Err(Error::msg(format!("{what}: expected signal names (text), got {}", v.type_name()))),
    })
}

fn strs(v: Vec<String>) -> Value {
    let n = v.len();
    Value::Strs(Rc::new(StrArray { rows: 1, cols: n, data: v }))
}

fn col(v: &[f64]) -> Value {
    Value::Num(Matrix::col_vec(v.to_vec()))
}

fn values(v: &Value, what: &str) -> NResult<Vec<f64>> {
    let m = v.to_matrix().map_err(|_| Error::msg(format!("{what}: expected numbers, got {}", v.type_name())))?;
    Ok(m.data.to_vec())
}

fn field_map(v: &Value, what: &str) -> NResult<BTreeMap<String, Vec<f64>>> {
    let Value::Struct(s) = v else { return Err(Error::msg(format!("{what}: expected a struct of name = value"))) };
    if s.numel() != 1 {
        return Err(Error::msg(format!("{what}: expected a 1×1 struct")));
    }
    s.fields.iter().zip(&s.elems[0]).map(|(k, x)| Ok((k.clone(), values(x, &format!("{what}.{k}"))?))).collect()
}

/// An operating point as a struct: t, x, xd, inputs (struct), delays, residual.
pub fn op_value(op: &OpPoint) -> Value {
    let inputs = StructArray::scalar(op.inputs.iter().map(|(k, v)| (k.clone(), Value::Num(Matrix::row_vec(v.clone())))).collect());
    Value::Struct(Rc::new(StructArray::scalar(vec![
        ("t".into(), Value::scalar(op.t)),
        ("x".into(), col(&op.x)),
        ("xd".into(), col(&op.xd)),
        ("inputs".into(), Value::Struct(Rc::new(inputs))),
        ("delays".into(), col(&op.delays)),
        ("residual".into(), Value::scalar(op.residual)),
    ])))
}

/// Read an operating point struct (missing fields come from the initial conditions).
pub fn op_from_value(c: &Compiled, v: &Value) -> NResult<OpPoint> {
    let Value::Struct(s) = v else { return Err(Error::msg("expected an operating point struct (from findop)")) };
    let mut op = initial_op(c);
    let get = |k: &str| s.get(0, k);
    if let Some(t) = get("t") {
        op.t = t.as_scalar()?;
    }
    if let Some(x) = get("x") {
        op.x = values(x, "op.x")?;
    }
    if let Some(x) = get("xd") {
        op.xd = values(x, "op.xd")?;
    }
    if let Some(x) = get("delays") {
        op.delays = values(x, "op.delays")?;
    }
    if let Some(x) = get("inputs") {
        for (k, v) in field_map(x, "op.inputs")? {
            op.inputs.insert(k, v);
        }
    }
    check_op(c, &op).map_err(Error::msg)?;
    Ok(op)
}

fn trim_spec(c: &Compiled, v: Option<&Value>) -> NResult<TrimSpec> {
    let mut spec = TrimSpec::default();
    let Some(v) = v else { return Ok(spec) };
    let Value::Struct(s) = v else { return Err(Error::msg("findop: the specification must be a struct (fields t, inputs, outputs, states, start)")) };
    for (k, x) in s.fields.iter().zip(&s.elems[0]) {
        match k.as_str() {
            "t" => spec.t = x.as_scalar()?,
            "inputs" => spec.inputs = field_map(x, "inputs")?,
            "outputs" => spec.outputs = field_map(x, "outputs")?,
            "states" => spec.states = field_map(x, "states")?,
            "start" => spec.start = Some(op_from_value(c, x)?),
            other => return Err(Error::msg(format!("findop: unknown field `{other}`")).hint("use t, inputs, outputs, states and start")),
        }
    }
    Ok(spec)
}

fn compiled(it: &mut Interpreter, v: &Value) -> NResult<Compiled> {
    let src = v.as_str().map_err(|_| Error::msg("the first argument is the model: a file name or its JSON text"))?.to_string();
    let model = crate::load_model_with(&src, Some(it)).map_err(Error::msg)?;
    Compiled::new(&model).map_err(Error::msg)
}

fn findop_impl(it: &mut Interpreter, a: Vec<Value>, nargout: usize, name: &str) -> NResult<Vec<Value>> {
    let c = compiled(it, a.first().ok_or_else(|| Error::msg(format!("{name}: missing model")))?)?;
    let op = match a.get(1) {
        Some(Value::Num(m)) if name == "findop" && m.is_scalar() => snapshot(&c.model, m.data[0]).map_err(Error::msg)?,
        other => {
            let spec = trim_spec(&c, other)?;
            let op = trim(&c, &spec).map_err(Error::msg)?;
            if (op.residual.is_nan() || op.residual > 1e-6) && nargout < 2 {
                return Err(Error::msg(format!("{name}: no steady state found (the equations are left at {:.3e})", op.residual))
                    .hint("free more inputs or states, give a better start, or ask for [op, report] to get the closest point"));
            }
            op
        }
    };
    let mut out = vec![op_value(&op)];
    if nargout >= 2 {
        out.push(Value::Struct(Rc::new(StructArray::scalar(vec![
            ("residual".into(), Value::scalar(op.residual)),
            ("converged".into(), Value::boolean(op.residual <= 1e-6 || op.residual.is_nan())),
        ]))));
    }
    Ok(out)
}

/// What `linearize` returns a set of models for.
enum Sweep {
    None,
    /// A grid of workspace parameters.
    Params(Vec<(String, Vec<f64>)>),
    /// Each combination of active chart states of a simulation.
    Charts,
}

/// Take the sweep options out of `linearize`'s arguments: `"params", struct("Kp", [1 2 3])`
/// or `"charts"`.
fn sweep_args(args: &[Value]) -> NResult<(Sweep, Vec<Value>)> {
    let mut sweep = Sweep::None;
    let mut rest = Vec::new();
    let mut k = 0;
    while k < args.len() {
        let word = args[k].as_str().ok().map(str::to_ascii_lowercase);
        match word.as_deref() {
            Some("params" | "parameters") => {
                let Some(Value::Struct(s)) = args.get(k + 1) else {
                    return Err(Error::msg("linearize: \"params\" is followed by a struct of parameter values").hint("e.g. linearize(model, io, \"params\", struct(\"Kp\", [1 2 4]))"));
                };
                let mut params = Vec::new();
                for (name, v) in s.fields.iter().zip(&s.elems[0]) {
                    let vals = v.to_matrix().map_err(|_| Error::msg(format!("linearize: the values of parameter `{name}` must be numbers")))?.data.to_vec();
                    if vals.is_empty() {
                        return Err(Error::msg(format!("linearize: parameter `{name}` has no values")));
                    }
                    params.push((name.clone(), vals));
                }
                if params.is_empty() {
                    return Err(Error::msg("linearize: the struct of parameter values has no fields"));
                }
                if matches!(sweep, Sweep::Charts) {
                    return Err(Error::msg("linearize: sweep either parameters or chart states, not both"));
                }
                sweep = Sweep::Params(params);
                k += 2;
            }
            Some("charts" | "chart_states") => {
                if matches!(sweep, Sweep::Params(_)) {
                    return Err(Error::msg("linearize: sweep either parameters or chart states, not both"));
                }
                sweep = Sweep::Charts;
                k += 1;
            }
            _ => {
                rest.push(args[k].clone());
                k += 1;
            }
        }
    }
    Ok((sweep, rest))
}

/// Read the optional arguments of `linearize` after the model.
fn lin_args(c: &Compiled, args: &[Value]) -> NResult<(Vec<LinPoint>, OpPoint, LinOptions)> {
    let mut points: Option<Vec<LinPoint>> = None;
    let mut op = None;
    let mut opts = LinOptions::default();
    let mut names: Vec<Vec<String>> = Vec::new();
    for v in args {
        match v {
            Value::Struct(s) if s.field_index("x").is_some() || s.field_index("xd").is_some() => op = Some(op_from_value(c, v)?),
            // the state of a simulation at time t
            Value::Num(m) if m.is_scalar() => op = Some(snapshot(&c.model, m.data[0]).map_err(Error::msg)?),
            Value::Struct(s) => {
                let mut pts = Vec::new();
                for (k, x) in s.fields.iter().zip(&s.elems[0]) {
                    let kind = match k.as_str() {
                        "inputs" => Some(LinKind::Input),
                        "outputs" => Some(LinKind::Output),
                        "loops" => Some(LinKind::Loop),
                        "open_inputs" => Some(LinKind::OpenInput),
                        "open_outputs" => Some(LinKind::OpenOutput),
                        "ts" => {
                            opts.ts = Some(x.as_scalar()?);
                            None
                        }
                        "method" => {
                            opts.method = match x.as_str()? {
                                "zoh" => Method::Zoh,
                                "tustin" => Method::Tustin,
                                m => return Err(Error::msg(format!("linearize: unknown method \"{m}\"")).hint("use \"zoh\" or \"tustin\"")),
                            };
                            None
                        }
                        "reduce" => {
                            opts.reduce = x.is_true();
                            None
                        }
                        other => {
                            return Err(Error::msg(format!("linearize: unknown option `{other}`"))
                                .hint("use inputs, outputs, loops, open_inputs, open_outputs, ts, method and reduce"))
                        }
                    };
                    if let Some(kind) = kind {
                        pts.extend(texts(x, k)?.into_iter().map(|signal| LinPoint { signal, kind }));
                    }
                }
                if !pts.is_empty() {
                    points = Some(pts);
                }
            }
            _ => names.push(texts(v, "linearize")?),
        }
    }
    match names.len() {
        0 => {}
        2 => {
            let mut pts: Vec<LinPoint> = names[0].iter().map(|s| LinPoint { signal: s.clone(), kind: LinKind::Input }).collect();
            pts.extend(names[1].iter().map(|s| LinPoint { signal: s.clone(), kind: LinKind::Output }));
            points = Some(pts);
        }
        _ => return Err(Error::msg("linearize: give the input signals and the output signals as two lists of names").hint("e.g. linearize(\"m.nsim\", \"u\", \"plant\")")),
    }
    let points = points.unwrap_or_else(|| c.model.linearization.clone());
    Ok((points, op.unwrap_or_else(|| initial_op(c)), opts))
}

/// Every combination of the values of the parameters (a full grid, the first parameter
/// changing fastest).
pub fn param_grid(params: &[(String, Vec<f64>)]) -> Vec<Vec<(String, f64)>> {
    let n: usize = params.iter().map(|p| p.1.len()).product();
    (0..n)
        .map(|mut k| {
            params
                .iter()
                .map(|(name, vals)| {
                    let v = vals[k % vals.len()];
                    k /= vals.len();
                    (name.clone(), v)
                })
                .collect()
        })
        .collect()
}

/// A combination of active chart states that a simulation went through: when it was first
/// entered, the time halfway through that first stay (where its model is linearized), and the
/// active states (`chart.state`).
#[derive(Clone, Debug, PartialEq)]
pub struct ChartConfig {
    pub entered: f64,
    pub at: f64,
    pub active: Vec<String>,
}

/// The combinations of active chart states of a simulation of the model, in the order they
/// were first entered.
pub fn chart_configs(model: &Model) -> Result<Vec<ChartConfig>, String> {
    let r = crate::engine::simulate(model)?;
    if r.charts.is_empty() {
        return Err("the model has no charts".into());
    }
    // the times any chart changed, and the combination after each
    let mut times: Vec<f64> = r.charts.values().flat_map(|c| c.t.iter().copied()).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    let at = |t: f64| -> Vec<String> {
        let mut v = Vec::new();
        for (id, c) in &r.charts {
            if let Some(k) = c.t.iter().rposition(|&x| x <= t) {
                v.extend(c.active[k].iter().map(|&j| format!("{}.{}", id.replace(crate::model::PATH_SEP, "/"), c.states[j])));
            }
        }
        v
    };
    let mut out: Vec<ChartConfig> = Vec::new();
    let mut open: Option<usize> = None;
    for &t in &times {
        let active = at(t);
        if open.is_some_and(|o| out[o].active == active) {
            continue;
        }
        // the stay just ended: halfway through it
        if let Some(o) = open.take() {
            if out[o].at.is_nan() {
                out[o].at = 0.5 * (out[o].entered + t);
            }
        }
        match out.iter().position(|c| c.active == active) {
            Some(o) => open = Some(o),
            None => {
                out.push(ChartConfig { entered: t, at: f64::NAN, active });
                open = Some(out.len() - 1);
            }
        }
    }
    let t_end = r.t.last().copied().unwrap_or(model.t_end);
    for c in &mut out {
        if c.at.is_nan() {
            c.at = 0.5 * (c.entered + t_end);
        }
    }
    Ok(out)
}

/// Register `findop`, `trim`, `linearize` and `frestimate`.
pub fn register(it: &mut Interpreter) {
    it.register(
        "frestimate",
        "H = frestimate(model, w, io) — the frequency response of a block diagram, estimated by simulation.\n  A sine is added to the input signal at each frequency w (rad/s) and the first harmonic of each\n  output is compared with it: H(k, j) for frequency k and output j (complex). io names the input\n  and outputs (frestimate(model, w, input, outputs)) or is a struct with fields inputs, outputs and\n  options amplitude (1), periods (4 measured), settle_periods (4) and settle (seconds before them).\n  Without io the model's input and output linearization points are used.",
        |it, a, _| {
            let c = compiled(it, a.first().ok_or_else(|| Error::msg("frestimate: missing model"))?)?;
            let w = a.get(1).ok_or_else(|| Error::msg("frestimate: missing the frequencies (rad/s)"))?.to_matrix()?.data.clone();
            let mut opts = crate::frest::FreOptions::default();
            let mut io: Option<(String, Vec<String>)> = None;
            let mut names: Vec<Vec<String>> = Vec::new();
            for v in &a[2..] {
                match v {
                    Value::Struct(s) => {
                        let (mut ins, mut outs) = (Vec::new(), Vec::new());
                        for (k, x) in s.fields.iter().zip(&s.elems[0]) {
                            match k.as_str() {
                                "inputs" | "input" => ins = texts(x, k)?,
                                "outputs" | "output" => outs = texts(x, k)?,
                                "amplitude" => opts.amplitude = x.as_scalar()?,
                                "periods" => opts.periods = x.as_scalar()?.max(0.0) as usize,
                                "settle_periods" => opts.settle_periods = x.as_scalar()?.max(0.0) as usize,
                                "settle" => opts.settle = x.as_scalar()?,
                                other => {
                                    return Err(Error::msg(format!("frestimate: unknown option `{other}`"))
                                        .hint("use inputs, outputs, amplitude, periods, settle_periods and settle"))
                                }
                            }
                        }
                        if !ins.is_empty() || !outs.is_empty() {
                            let pts: Vec<LinPoint> = ins
                                .into_iter()
                                .map(|signal| LinPoint { signal, kind: LinKind::Input })
                                .chain(outs.into_iter().map(|signal| LinPoint { signal, kind: LinKind::Output }))
                                .collect();
                            io = Some(crate::frest::io_from_points(&pts).map_err(Error::msg)?);
                        }
                    }
                    _ => names.push(texts(v, "frestimate")?),
                }
            }
            if let [i, o] = names.as_slice() {
                let pts: Vec<LinPoint> = i
                    .iter()
                    .map(|s| LinPoint { signal: s.clone(), kind: LinKind::Input })
                    .chain(o.iter().map(|s| LinPoint { signal: s.clone(), kind: LinKind::Output }))
                    .collect();
                io = Some(crate::frest::io_from_points(&pts).map_err(Error::msg)?);
            } else if !names.is_empty() {
                return Err(Error::msg("frestimate: give the input signal and the output signals as two names or lists"));
            }
            let (input, outputs) = match io {
                Some(io) => io,
                None => crate::frest::io_from_points(&c.model.linearization).map_err(Error::msg)?,
            };
            let h = crate::frest::frestimate(&c, &input, &outputs, &w, &opts).map_err(Error::msg)?;
            let (n, p) = (h.len(), outputs.len());
            let mut re = numera_core::Matrix::zeros(n, p);
            let mut im = numera_core::Matrix::zeros(n, p);
            for (k, row) in h.iter().enumerate() {
                for (j, z) in row.iter().enumerate() {
                    re.set(k, j, z.re);
                    im.set(k, j, z.im);
                }
            }
            Ok(vec![numera_core::complex::complex_val(re, im)])
        },
    );
    it.register(
        "findop",
        "op = findop(model) — a steady state of a block diagram (an operating point).\n  findop(model, t) is the state of a simulation at time t; findop(model, spec) a steady state\n  with spec fields t, inputs (NaN = free), outputs (targets), states (NaN = free) and start.\n  [op, report] = ... returns the closest point instead of failing.",
        |it, a, nargout| findop_impl(it, a, nargout, "findop"),
    );
    it.register(
        "trim",
        "op = trim(model, spec) — the steady state of a block diagram that meets spec (see findop).",
        |it, a, nargout| findop_impl(it, a, nargout, "trim"),
    );
    it.register(
        "linearize",
        "sys = linearize(model, io, op) — the linear model of a block diagram around an operating point.\n  io names the input and output signals (\"block\" or \"block:port\"): linearize(model, inputs, outputs)\n  or a struct with fields inputs, outputs, loops, open_inputs, open_outputs, and options ts, method\n  (\"zoh\" or \"tustin\") and reduce. Without io the model's linearization points are used; without op\n  the initial conditions; a number t as op is the state of a simulation at time t.\n  [sys, info] = ... also gives the state, input and output names and notes.\n  Sets of models (a cell array, info.models has one info per model):\n  linearize(model, io, op, \"params\", struct(\"Kp\", [1 2 4], \"tau\", [0.1 0.2])) — one model per\n  combination of workspace values (set after the model's init code; the first parameter changes\n  fastest; info.names and info.values give them); linearize(model, io, \"charts\") — one model per\n  combination of active chart states that a simulation goes through, at the middle of its first\n  stay (info.active, info.entered, info.t).",
        |it, a, nargout| {
            let model = a.first().ok_or_else(|| Error::msg("linearize: missing model"))?;
            let (sweep, rest) = sweep_args(&a[1..])?;
            let info = |r: Linearization, op: &OpPoint| {
                Value::Struct(Rc::new(StructArray::scalar(vec![
                    ("states".into(), strs(r.states)),
                    ("inputs".into(), strs(r.inputs)),
                    ("outputs".into(), strs(r.outputs)),
                    ("ts".into(), Value::scalar(r.sys.ts)),
                    ("notes".into(), strs(r.notes)),
                    ("op".into(), op_value(op)),
                ])))
            };
            let one = |c: &Compiled, rest: &[Value]| -> NResult<(Linearization, OpPoint)> {
                let (points, op, opts) = lin_args(c, rest)?;
                let r = linearize(c, &points, &op, &opts).map_err(Error::msg)?;
                Ok((r, op))
            };
            use numera_core::containers::{cell_val, CellArray};
            match sweep {
                Sweep::None => {
                    let c = compiled(it, model)?;
                    let (r, op) = one(&c, &rest)?;
                    let mut out = vec![Value::Sys(Rc::new(r.sys.clone()))];
                    if nargout >= 2 {
                        out.push(info(r, &op));
                    }
                    Ok(out)
                }
                Sweep::Params(params) => {
                    let src = model.as_str().map_err(|_| Error::msg("the first argument is the model: a file name or its JSON text"))?.to_string();
                    let grid = param_grid(&params);
                    let (mut systems, mut infos) = (Vec::new(), Vec::new());
                    let mut values = Matrix::zeros(grid.len(), params.len());
                    for (k, point) in grid.iter().enumerate() {
                        let shown: Vec<String> = point.iter().map(|(n, v)| format!("{n} = {v}")).collect();
                        let m = crate::load_model_setting(&src, it, point).map_err(|e| Error::msg(format!("linearize at {}: {e}", shown.join(", "))))?;
                        let c = Compiled::new(&m).map_err(|e| Error::msg(format!("linearize at {}: {e}", shown.join(", "))))?;
                        let (r, op) = one(&c, &rest).map_err(|e| Error::msg(format!("linearize at {}: {}", shown.join(", "), e.message)))?;
                        systems.push(Value::Sys(Rc::new(r.sys.clone())));
                        infos.push(info(r, &op));
                        for (j, (_, v)) in point.iter().enumerate() {
                            values.set(k, j, *v);
                        }
                    }
                    let mut out = vec![cell_val(CellArray::column(systems))];
                    if nargout >= 2 {
                        out.push(Value::Struct(Rc::new(StructArray::scalar(vec![
                            ("names".into(), strs(params.iter().map(|p| p.0.clone()).collect())),
                            ("values".into(), Value::Num(values)),
                            ("models".into(), cell_val(CellArray::column(infos))),
                        ]))));
                    }
                    Ok(out)
                }
                Sweep::Charts => {
                    let c = compiled(it, model)?;
                    let configs = chart_configs(&c.model).map_err(|e| Error::msg(format!("linearize: {e}")))?;
                    let (mut systems, mut infos, mut actives) = (Vec::new(), Vec::new(), Vec::new());
                    let (mut entered, mut at) = (Vec::new(), Vec::new());
                    for cfg in &configs {
                        let op = snapshot(&c.model, cfg.at).map_err(Error::msg)?;
                        let mut rest = rest.clone();
                        rest.push(op_value(&op));
                        let (r, op) = one(&c, &rest).map_err(|e| Error::msg(format!("linearize in {}: {}", cfg.active.join(", "), e.message)))?;
                        systems.push(Value::Sys(Rc::new(r.sys.clone())));
                        infos.push(info(r, &op));
                        actives.push(strs(cfg.active.clone()));
                        entered.push(cfg.entered);
                        at.push(cfg.at);
                    }
                    let mut out = vec![cell_val(CellArray::column(systems))];
                    if nargout >= 2 {
                        out.push(Value::Struct(Rc::new(StructArray::scalar(vec![
                            ("active".into(), cell_val(CellArray::column(actives))),
                            ("entered".into(), col(&entered)),
                            ("t".into(), col(&at)),
                            ("models".into(), cell_val(CellArray::column(infos))),
                        ]))));
                    }
                    Ok(out)
                }
            }
        },
    );
}

/// The Bode plots of several systems in one figure (a parameter sweep): each curve named by
/// its system's label.
pub fn bode_overlay(systems: &[(String, &Lti)], inputs: &[String], outputs: &[String]) -> numera_core::plot::Figure {
    let mut fig = numera_core::plot::Figure::default();
    for (label, sys) in systems {
        let f = bode_figure(sys, inputs, outputs);
        if fig.panels.is_empty() {
            fig = f.clone();
            for p in &mut fig.panels {
                p.series.clear();
            }
        }
        // the same colours in both panels (series order); the legend in the first one
        for (pi, p) in f.panels.into_iter().enumerate() {
            for mut sr in p.series {
                sr.label = (pi == 0).then(|| match sr.label {
                    Some(pair) => format!("{label}: {pair}"),
                    None => label.clone(),
                });
                fig.panels[pi].series.push(sr);
            }
        }
    }
    fig
}

/// A Bode plot of every input-output pair: magnitude in dB and phase in degrees, over the
/// decades around the poles (up to the Nyquist frequency for a discrete system).
pub fn bode_figure(sys: &Lti, inputs: &[String], outputs: &[String]) -> numera_core::plot::Figure {
    use numera_core::control::poly::C;
    use numera_core::plot::{Figure, PlotKind, Series};
    let poles: Vec<f64> = if sys.is_lft() {
        numera_core::control::delay::zero_delay(sys).and_then(|g| g.poles()).unwrap_or_default()
    } else {
        sys.poles().unwrap_or_default()
    }
    .iter()
    .map(|&(re, im)| {
        let z = C::new(re, im);
        // a discrete pole z maps to |ln z| / ts
        if sys.ts > 0.0 { z.ln().abs() / sys.ts } else { z.abs() }
    })
    .filter(|w| *w > 1e-9 && w.is_finite())
    .collect();
    let lo = poles.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = poles.iter().copied().fold(0.0, f64::max);
    let (mut w0, mut w1) = if poles.is_empty() { (-2.0, 2.0) } else { (lo.log10().floor() - 1.0, hi.log10().ceil() + 1.0) };
    if sys.ts > 0.0 {
        w1 = w1.min((std::f64::consts::PI / sys.ts).log10());
        w0 = w0.min(w1 - 2.0);
    }
    let n = 400;
    let w: Vec<f64> = (0..n).map(|k| 10f64.powf(w0 + (w1 - w0) * k as f64 / (n - 1) as f64)).collect();
    let (p, m) = sys.io();
    let (mut mag, mut ph) = (Vec::new(), Vec::new());
    for (o, oname) in outputs.iter().enumerate().take(p) {
        for (i, iname) in inputs.iter().enumerate().take(m) {
            let Ok(g) = lti::index(sys, &[o], &[i]) else { continue };
            let h: Vec<C> = w
                .iter()
                .map(|&x| {
                    let s = if sys.ts > 0.0 { C::new(0.0, x * sys.ts).exp() } else { C::new(0.0, x) };
                    g.eval(s).unwrap_or(C::new(f64::NAN, f64::NAN))
                })
                .collect();
            let mut phase: Vec<f64> = h.iter().map(|z| z.arg().to_degrees()).collect();
            for k in 1..phase.len() {
                let d = phase[k] - phase[k - 1];
                phase[k] -= 360.0 * (d / 360.0).round();
            }
            let label = if p * m > 1 { Some(format!("{iname} → {oname}")) } else { None };
            mag.push(Series { x: w.clone(), y: h.iter().map(|z| 20.0 * z.abs().log10()).collect(), label: label.clone(), kind: PlotKind::Line });
            ph.push(Series { x: w.clone(), y: phase, label, kind: PlotKind::Line });
        }
    }
    let panel = |series: Vec<Series>, ylabel: &str, xlabel: Option<String>| Figure {
        series,
        ylabel: Some(ylabel.into()),
        xlabel,
        xlog: true,
        grid: true,
        ..Default::default()
    };
    Figure {
        title: Some("Bode diagram".into()),
        panels: vec![panel(mag, "magnitude [dB]", None), panel(ph, "phase [deg]", Some("frequency [rad/s]".into()))],
        ..Default::default()
    }
}
