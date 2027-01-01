//! Compile a [`Model`] into an executable form and simulate it.
//!
//! Evaluation follows the usual block-diagram semantics:
//!
//! * **Signals** are vectors: every output port carries a signal of some width (1 for a
//!   scalar), inferred when the model is compiled. Element-wise blocks apply to every
//!   element, a scalar input or parameter applying to all of them; `mux` and `demux` build
//!   and split vectors, and a `state_space` block can be MIMO.
//! * **Continuous states** (integrators, transfer functions, state space, PID) are advanced by
//!   the solver. The fixed-step solvers (Euler, RK4) match the generated C code exactly; the
//!   adaptive ones (Dormand–Prince 4(5); Rosenbrock 2(3) and Rodas4 for stiff systems) control
//!   the local error to `rtol`/`atol`.
//! * **Discrete blocks** (unit delay, discrete integrator, zero-order hold, discrete transfer
//!   function, rate limiter) each have a sample time. At a sample hit the block computes its
//!   output from its state (and its input, if it has direct feedthrough), then updates its
//!   state; between hits it holds its output. Adaptive solvers stop exactly on every hit, so
//!   several rates and the continuous states mix correctly.
//! * **Discontinuous blocks** (saturation, dead zone, switch, relay, sign, abs, quantizer,
//!   lookup tables, relational and logic operators, step, pulse, integrator reset) keep a
//!   *mode* per element that is frozen while the adaptive solver takes a step. Each has
//!   zero-crossing functions; when one changes sign during a step the crossing is located by
//!   bisection on the solver's dense output, the step is cut there and the modes are updated,
//!   so the solver never integrates across a discontinuity (or a lookup table's kink).
//!   Fixed-step solvers evaluate these blocks directly instead (and relays, backlash and
//!   resets once per step), like the C code.

use crate::chart::{ChartFns, ChartInfo};
use crate::cond::Expr;
use crate::model::{flatten, tf_to_ss, BlockKind, DataType, MinMaxFn, Model, Reset, Solver, Ss, Vals};
use crate::ode::{self, Rhs};
use crate::script::{self, Host};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

/// Kinds of zero-crossing function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZcKind {
    /// Saturation / dead zone input minus the lower limit (start).
    Lower,
    /// Saturation / dead zone input minus the upper limit (end).
    Upper,
    /// The input itself (sign, abs).
    Input,
    /// Switch control input minus the threshold.
    Control,
    /// Relay input minus the switch-on point (when off) or switch-off point (when on).
    Relay,
    /// `t - time` for a step block.
    Time(f64),
    /// `t` minus the time of the next edge of a pulse generator.
    Pulse,
    /// Integrator reset trigger.
    Reset(Reset),
    /// Input minus the lower / upper bound of the current region of a lookup table axis
    /// (0 or 1) or a quantizer.
    SegLo(u8),
    SegHi(u8),
    /// Relational operator: input 1 minus input 2.
    Compare,
    /// Logic operator: input p.
    LogicIn(usize),
    /// Trigger n of an exact chart, with its rule (an edge direction, or `None` for a time).
    Chart(usize, Option<Reset>),
    /// Enable (or action) input of a conditional subsystem.
    Enable,
    /// Trigger input of a triggered subsystem.
    Trigger(Reset),
    /// Zero-crossing function n of an `if` block's conditions.
    IfCmp(usize),
    /// `switch_case`: the input minus a bound where its truncated value changes.
    CaseBound(f64),
    /// Crossing function n of a physical network (a relation in a mode's rule).
    Network(usize),
    /// Event indicator n of an FMU (Model Exchange), or its next time event (`None`).
    Fmu(Option<usize>),
}

/// One element of a bus: a named signal of some width, or a nested bus.
#[derive(Debug, Clone, PartialEq)]
pub struct BusElem {
    pub name: String,
    pub width: usize,
    pub bus: Option<Arc<Bus>>,
    /// The data type of its values (bus types only; `double` otherwise).
    pub dtype: DataType,
}

/// The structure of a bus signal: its elements, laid out one after the other in the signal;
/// the bus type it was made as, and whether it is nonvirtual.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bus {
    pub elems: Vec<BusElem>,
    pub type_name: Option<String>,
    pub nonvirtual: bool,
}

impl std::ops::Deref for Bus {
    type Target = [BusElem];
    fn deref(&self) -> &[BusElem] {
        &self.elems
    }
}

impl<'a> IntoIterator for &'a Bus {
    type Item = &'a BusElem;
    type IntoIter = std::slice::Iter<'a, BusElem>;
    fn into_iter(self) -> Self::IntoIter {
        self.elems.iter()
    }
}

impl Bus {
    /// Number of values (the signal's width).
    pub fn width(&self) -> usize {
        self.elems.iter().map(|e| e.width).sum()
    }
    /// The data type of each value, in order.
    pub fn dtypes(&self, out: &mut Vec<DataType>) {
        for e in &self.elems {
            match &e.bus {
                Some(sub) => sub.dtypes(out),
                None => out.extend(std::iter::repeat_n(e.dtype, e.width)),
            }
        }
    }
    /// What the bus is called in messages: its type, or "an untyped bus".
    pub fn describe(&self) -> String {
        match &self.type_name {
            Some(t) => format!("a bus of type {t}"),
            None => "an untyped bus".into(),
        }
    }
}

/// The bus types of a model, resolved (nested types included).
pub fn bus_types(model: &Model) -> Result<HashMap<String, Arc<Bus>>, String> {
    fn resolve(name: &str, model: &Model, done: &mut HashMap<String, Arc<Bus>>, path: &mut Vec<String>) -> Result<Arc<Bus>, String> {
        if let Some(b) = done.get(name) {
            return Ok(b.clone());
        }
        if path.iter().any(|p| p == name) {
            return Err(format!("bus type {name} contains itself ({} → {name})", path.join(" → ")));
        }
        let elems = model.bus_types.get(name).ok_or_else(|| {
            let known: Vec<&str> = model.bus_types.keys().map(String::as_str).collect();
            format!("there is no bus type `{name}` (the model has {})", if known.is_empty() { "none".into() } else { known.join(", ") })
        })?;
        if elems.is_empty() {
            return Err(format!("bus type {name} has no elements"));
        }
        path.push(name.to_string());
        let mut out = Vec::new();
        for e in elems {
            if e.name.is_empty() || !e.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || e.name.starts_with(|c: char| c.is_ascii_digit()) {
                return Err(format!("bus type {name}: `{}` is not a valid element name (letters, digits, _)", e.name));
            }
            if out.iter().any(|o: &BusElem| o.name == e.name) {
                return Err(format!("bus type {name}: two elements are named `{}`", e.name));
            }
            let sub = match &e.bus {
                Some(t) => Some(resolve(t, model, done, path).map_err(|m| if m.starts_with("there is no") { format!("bus type {name}, element {}: {m}", e.name) } else { m })?),
                None => None,
            };
            if sub.is_none() && e.width == 0 {
                return Err(format!("bus type {name}: element `{}` has width 0", e.name));
            }
            let width = sub.as_ref().map_or(e.width, |b| b.width());
            out.push(BusElem { name: e.name.clone(), width, bus: sub, dtype: e.dtype });
        }
        path.pop();
        let b = Arc::new(Bus { elems: out, type_name: Some(name.to_string()), nonvirtual: false });
        done.insert(name.to_string(), b.clone());
        Ok(b)
    }
    let mut done = HashMap::new();
    for name in model.bus_types.keys() {
        resolve(name, model, &mut done, &mut Vec::new())?;
    }
    Ok(done)
}

/// The bus type `name` of block `id`.
fn bus_type_of(types: &HashMap<String, Arc<Bus>>, id: &str, name: &str) -> Result<Arc<Bus>, String> {
    types.get(name).cloned().ok_or_else(|| {
        let mut known: Vec<&str> = types.keys().map(String::as_str).collect();
        known.sort_unstable();
        format!("{id}: there is no bus type `{name}` (the model has {})", if known.is_empty() { "none — define it in bus_types".into() } else { known.join(", ") })
    })
}

/// Offset, width and (nested) structure of the element `path` (`a` or `a.b`) of a bus.
pub fn bus_find(bus: &Bus, path: &str) -> Result<(usize, usize, Option<Arc<Bus>>), String> {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    let mut off = 0;
    for e in bus {
        if e.name == head {
            return match (rest, &e.bus) {
                (None, _) => Ok((off, e.width, e.bus.clone())),
                (Some(r), Some(sub)) => bus_find(sub, r).map(|(o, w, b)| (off + o, w, b)),
                (Some(_), None) => Err(format!("`{head}` is not a bus, so `{path}` does not exist")),
            };
        }
        off += e.width;
    }
    let names: Vec<&str> = bus.iter().map(|e| e.name.as_str()).collect();
    Err(format!("the bus has no element `{head}` (it has {})", names.join(", ")))
}

/// The paths of all elements of a bus, nested ones included: `a`, `b`, `b.c`.
pub fn bus_paths(bus: &Bus, prefix: &str, out: &mut Vec<String>) {
    for e in bus {
        let name = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}.{}", e.name) };
        out.push(name.clone());
        if let Some(sub) = &e.bus {
            bus_paths(sub, &name, out);
        }
    }
}

/// Names of the scalar elements of a bus, `prefix.a`, `prefix.b.c`, `prefix.v[2]`, in order.
pub fn bus_leaves(bus: &Bus, prefix: &str, out: &mut Vec<String>) {
    for e in bus {
        let name = format!("{prefix}.{}", e.name);
        match &e.bus {
            Some(sub) => bus_leaves(sub, &name, out),
            None if e.width == 1 => out.push(name),
            None => out.extend((1..=e.width).map(|k| format!("{name}[{k}]"))),
        }
    }
}

/// A zero-crossing function: element `k` of block `block`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zc {
    pub block: usize,
    pub kind: ZcKind,
    pub k: usize,
}

pub use crate::lookup::{Axis, AxisKind};

/// A model checked, flattened, sorted and with its signals and states laid out — shared by
/// the simulator and the code generator so both give the same results.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The model with subsystems flattened (ids `sub__block`).
    pub model: Model,
    /// For each block, the signal connected to each input port.
    pub inputs: Vec<Vec<usize>>,
    /// For each block, the signal of each output port.
    pub outs: Vec<Vec<usize>>,
    /// Offset of each signal in the value vector `y`, and its width.
    pub sig_off: Vec<usize>,
    pub sig_w: Vec<usize>,
    /// Length of `y`.
    pub ny: usize,
    /// Blocks in evaluation order.
    pub order: Vec<usize>,
    /// For each block, the offset of its first continuous state.
    pub state_offset: Vec<usize>,
    pub n_states: usize,
    /// For each block, the offset of its first discrete state.
    pub dstate_offset: Vec<usize>,
    pub n_dstates: usize,
    /// For each block, the offset of its first mode and the number of modes per element.
    pub mode_offset: Vec<usize>,
    pub modes_per_elem: Vec<usize>,
    pub n_modes: usize,
    /// For each physical tap, the network block whose states and modes it reads.
    pub tap_of: BlockMap<usize>,
    /// Sample time of each discrete block.
    pub sample_time: Vec<Option<f64>>,
    /// The offset of each discrete block's sample hits (0 for the others).
    pub sample_offset: Vec<f64>,
    /// State-space realisation of `transfer_fn` / `state_space` / `discrete_tf` blocks.
    pub ss: BlockMap<Ss>,
    /// Axes of the lookup tables (and the time axis of `from_workspace` / `from_file`).
    pub axes: BlockMap<Vec<Axis>>,
    /// Data columns (without the time) of `from_workspace` / `from_file` blocks.
    pub data_cols: BlockMap<Vec<Vec<f64>>>,
    /// State machines.
    pub charts: HashMap<usize, ChartInfo>,
    /// Zero-crossing functions of the discontinuous blocks.
    pub zcs: Vec<Zc>,
    /// For each block in a conditional subsystem, its [`BlockKind::Condition`] block.
    pub cond: Vec<Option<usize>>,
    /// For each condition block, every block it controls (nested ones included).
    pub members: BlockMap<Vec<usize>>,
    /// Outputs of conditional subsystems (their outport pass-throughs): the initial value
    /// and whether they go back to it while the subsystem does not execute.
    pub cond_outs: BlockMap<(f64, bool)>,
    /// `if` blocks: the conditions and the zero-crossing functions.
    pub if_exprs: BlockMap<(Vec<Expr>, Vec<Expr>)>,
    /// `merge` blocks: the condition block of the subsystem each input comes from.
    pub merge_src: BlockMap<Vec<Option<usize>>>,
    /// The structure of each bus signal (None: not a bus).
    pub bus: Vec<Option<Arc<Bus>>>,
    /// `bus_selector` blocks: the offset of each selected element in the input.
    pub bus_sel: BlockMap<Vec<usize>>,
    /// Bus creators and top-level inports of a bus type with elements that are not
    /// `double`: the data type of each value they output.
    pub bus_cast: BlockMap<Vec<DataType>>,
    /// The structure of ∂f/∂x for the stiff solvers' finite differences (None: column by column).
    pub jac: Option<Arc<crate::jacplan::JacPlan>>,
}

/// The hasher of maps keyed by block index: hashing an index with SipHash cost as much as
/// evaluating a simple block, and these maps are read in every evaluation.
#[derive(Default, Clone, Copy)]
pub struct BlockHasher(u64);

impl std::hash::Hasher for BlockHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (self.0 ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// A map keyed by block index (see [`BlockHasher`]).
pub type BlockMap<V> = HashMap<usize, V, std::hash::BuildHasherDefault<BlockHasher>>;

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
    /// Recorded signals by name: the block id for a scalar, `id[k]` (1-based) for element k
    /// of a vector. Scopes and outports record their input; without any, every block output
    /// is recorded (`id:p` for port p of a block with several outputs).
    pub signals: BTreeMap<String, Vec<f64>>,
    /// The recorded blocks in model order, each with its signal names in element order.
    pub groups: Vec<(String, Vec<String>)>,
    /// Times of located zero-crossing events (adaptive solvers only).
    pub events: Vec<f64>,
    pub stats: SimStats,
    /// The active states of each chart over time (for animation), by chart id.
    pub charts: BTreeMap<String, ChartTrace>,
}

/// The active states of a chart: a new entry at every recorded time they changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartTrace {
    pub states: Vec<String>,
    pub t: Vec<f64>,
    /// Indices in `states` of the active states.
    pub active: Vec<Vec<usize>>,
}

/// Run-time state that is not a continuous state.
#[derive(Debug, Clone)]
pub struct RunState {
    /// Discrete states (and the memory of backlash blocks).
    pub xd: Vec<f64>,
    /// Held output of discrete blocks, by position in `y`.
    pub held: Vec<f64>,
    /// Modes of the discontinuous blocks (relays: 1 = on; lookup tables: the region).
    pub modes: Vec<i64>,
    /// Blocks with a sample hit in the current major evaluation.
    pub hit: Vec<bool>,
    /// Values for inports (default: the block's `value`).
    pub inports: HashMap<String, Vec<f64>>,
    /// The interpreter running script blocks and chart actions (shared by clones).
    pub rt: Option<Rc<RefCell<Runtime>>>,
    /// The first error of user code; it stops the simulation.
    pub error: Option<String>,
    /// Input history of the transport delays, per block and element: (time, value) at major
    /// time points, oldest first.
    pub delay_hist: HashMap<usize, Vec<VecDeque<(f64, f64)>>>,
    /// The step of a fixed-step run: its delays read their history as the generated C reads
    /// its buffers ([`crate::timing::grid_delay`]).
    pub delay_dt: Option<f64>,
    /// Exact charts: the input events located at the current instant, by chart.
    pub chart_fired: HashMap<usize, Vec<bool>>,
    /// Outputs of the blocks of conditional subsystems, kept while they do not execute.
    pub ghold: Vec<f64>,
    /// Condition blocks whose subsystem was enabled with `reset_states`: its continuous
    /// states are reset by [`Compiled::major_resets`].
    pub pending_resets: Vec<usize>,
    /// Integrator reset triggers at the previous major time point, by zero-crossing index.
    pub zprev: Vec<f64>,
    /// Set when a triggered subsystem executed (the outputs changed at a major point).
    pub executed: bool,
}

/// User code of a model, defined as functions of a Numera interpreter.
#[derive(Debug)]
pub struct Runtime {
    pub host: Host,
    pub scripts: HashMap<usize, String>,
    pub charts: HashMap<usize, ChartFns>,
    /// The instances of the FMU blocks.
    pub fmus: HashMap<usize, crate::fmu::Instance>,
}

/// The FMU of an FMU block and whether it runs as Model Exchange.
fn fmu_of(kind: &BlockKind) -> Option<(std::sync::Arc<crate::fmu::Fmu>, bool)> {
    let BlockKind::Fmu { file, interface, .. } = kind else { return None };
    let f = crate::fmu::get(std::path::Path::new(file)).ok()?;
    let me = f.model_exchange(interface.as_deref()).ok()?;
    Some((f, me))
}

/// Read the data of `from_file` blocks that have not been loaded yet.
pub fn load_data_files(blocks: &mut [crate::model::Block]) -> Result<(), String> {
    for b in blocks {
        match &mut b.kind {
            BlockKind::FromFile { file, data, .. } if data.is_empty() => {
                let text = std::fs::read_to_string(&*file).map_err(|e| format!("{}: cannot read `{file}`: {e}", b.id))?;
                let t = numera_core::data::csv::parse(&text, None).map_err(|e| format!("{}: `{file}`: {}", b.id, e.message))?;
                let m = t.to_matrix().map_err(|e| format!("{}: `{file}`: {}", b.id, e.message))?;
                *data = (0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c)).collect()).collect();
            }
            BlockKind::Fmu { file, interface, params, .. } => {
                let f = crate::fmu::get(std::path::Path::new(file.as_str())).map_err(|e| format!("{}: {e}", b.id))?;
                let me = f.model_exchange(interface.as_deref()).map_err(|e| format!("{}: {e}", b.id))?;
                let _ = me;
                for n in params.keys() {
                    f.param_vr(n).map_err(|e| format!("{}: {e}", b.id))?;
                }
            }
            BlockKind::Subsystem { blocks, .. } => load_data_files(blocks)?,
            _ => {}
        }
    }
    Ok(())
}

/// Which modes an evaluation may update.
#[derive(Clone, Copy, Debug)]
pub struct Upd {
    /// Memoryless discontinuities (saturation, switch, lookup tables, …): recompute from the
    /// inputs.
    pub memoryless: bool,
    /// Blocks with memory (relays, backlash): update once per major step.
    pub relay: bool,
    /// Keep the outputs of conditional subsystems that execute (as at a major step), for
    /// when they stop executing.
    pub hold: bool,
}

impl Upd {
    /// Major evaluation: every mode follows its inputs.
    pub const ALL: Upd = Upd { memoryless: true, relay: true, hold: true };
    /// Fixed-step solver stages: memoryless blocks evaluated directly, relays held.
    pub const MINOR: Upd = Upd { memoryless: true, relay: false, hold: false };
    /// Adaptive solver stages: every mode frozen.
    pub const FROZEN: Upd = Upd { memoryless: false, relay: false, hold: false };
    /// Adaptive solvers just before an event: modes frozen, outputs of conditional
    /// subsystems kept.
    pub const BEFORE_EVENT: Upd = Upd { memoryless: false, relay: false, hold: true };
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
            ZcKind::Time(_) | ZcKind::Pulse | ZcKind::Fmu(None) => g0 < 0.0 && g >= 0.0,
            ZcKind::Reset(d) | ZcKind::Chart(_, Some(d)) | ZcKind::Trigger(d) => crossed(g0, g, d),
            ZcKind::Chart(_, None) => g0 < 0.0 && g >= 0.0,
            _ => crossed(g0, g, Reset::Either),
        }
    }
}

pub use crate::sources::{pulse_edge_time, pulse_edges};

/// Element-wise broadcast of several widths: all equal, or 1.
fn broadcast(ws: &[usize]) -> Option<usize> {
    let w = ws.iter().copied().max().unwrap_or(1);
    ws.iter().all(|&v| v == 1 || v == w).then_some(w)
}

impl Compiled {
    /// The position of block `id` in the compiled (flattened) model.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.model.blocks.iter().position(|b| b.id == id)
    }

    /// Where the signal into the first input of block `id` is in `y`: (offset, width).
    pub fn input_slot(&self, id: &str) -> Option<(usize, usize)> {
        let s = *self.inputs.get(self.index_of(id)?)?.first()?;
        Some((self.sig_off[s], self.sig_w[s]))
    }

    /// The width of the signal into the first input of block `id`.
    pub fn width_into(&self, id: &str) -> Option<usize> {
        self.input_slot(id).map(|(_, w)| w)
    }

    pub fn new(model: &Model) -> Result<Compiled, String> {
        if !(model.dt > 0.0 && model.dt.is_finite()) || !(model.t_end >= 0.0 && model.t_end.is_finite()) {
            return Err("dt must be > 0 and t_end >= 0".into());
        }
        let flat = flatten(model)?;
        crate::units::check(&flat)?;
        let flat = crate::live::lower(&flat, &Default::default())?;
        let mut model = crate::firmware::lower_for_simulation(&crate::physical::lower(&flat)?)?;
        load_data_files(&mut model.blocks)?;
        lower_signal_builders(&mut model.blocks)?;
        crate::truth_table::lower(&mut model.blocks)?;
        crate::state_table::lower(&mut model.blocks)?;
        check_new_blocks(&model)?;
        // bus types: a typed top-level inport gets one value per element, converted to its type
        let types = bus_types(&model)?;
        let mut bus_cast: HashMap<usize, Vec<DataType>> = HashMap::new();
        for (i, b) in model.blocks.iter_mut().enumerate() {
            let Some(t) = &b.bus_type else { continue };
            let shown = b.id.replace(crate::model::PATH_SEP, "/");
            let ty = bus_type_of(&types, &shown, t)?;
            let mut dts = Vec::new();
            ty.dtypes(&mut dts);
            match &mut b.kind {
                BlockKind::Inport { value } => {
                    let w = ty.width();
                    let vals: Vec<f64> = match value {
                        Vals::One(v) => vec![*v; w],
                        Vals::Many(v) if v.len() == 1 => vec![v[0]; w],
                        Vals::Many(v) if v.len() == w => v.clone(),
                        Vals::Many(v) => return Err(format!("{shown}: bus type {t} has {w} values, but the inport's value has {}", v.len())),
                    };
                    *value = Vals::Many(vals.iter().zip(&dts).map(|(v, d)| d.cast(*v)).collect());
                }
                BlockKind::BusCreator { .. } | BlockKind::Mux { inputs: 1 } | BlockKind::Outport => {}
                _ => return Err(format!("{shown}: a bus_type is for bus creators, inports and outports, not a {} block", b.kind.type_name())),
            }
            if matches!(b.kind, BlockKind::Inport { .. } | BlockKind::BusCreator { .. }) && dts.iter().any(|d| !d.is_double()) {
                bus_cast.insert(i, dts);
            }
        }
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
        let cond: Vec<Option<usize>> = model
            .blocks
            .iter()
            .map(|b| b.cond.as_ref().map(|c| index.get(c).copied().ok_or_else(|| format!("{}: unknown condition block `{c}`", b.id))).transpose())
            .collect::<Result<_, _>>()?;
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..nb {
            let mut g = cond[i];
            while let Some(c) = g {
                members.entry(c).or_default().push(i);
                g = cond[c];
            }
        }
        let triggered = |i: usize| {
            let mut g = cond[i];
            while let Some(c) = g {
                if matches!(model.blocks[c].kind, BlockKind::Condition { control, .. } if control.has_trigger()) {
                    return true;
                }
                g = cond[c];
            }
            false
        };
        for (i, b) in model.blocks.iter().enumerate() {
            if cond[i].is_none() {
                continue;
            }
            let shown = b.id.replace(crate::model::PATH_SEP, "/");
            // a triggered subsystem's blocks run only at its trigger: a chart that also runs at
            // its own triggers in between would break that. (A Model Exchange FMU or a
            // physical network is a continuous state: it integrates between triggers like an
            // integrator, with its inputs held and its own events, and its outputs are taken at
            // the triggers.)
            if triggered(i) && matches!(b.kind, BlockKind::Chart { exact: true, .. }) {
                return Err(format!(
                    "{shown}: a chart with exact triggers cannot be inside a triggered subsystem (they would run it between \
                     triggers); turn off exact triggers, or use an enabled subsystem"
                ));
            }
            if triggered(i) && matches!(b.kind, BlockKind::RandomNumber { .. }) {
                return Err(format!("{shown}: a random number block cannot be inside a triggered subsystem"));
            }
        }
        // signals: one per output port
        let mut outs = Vec::with_capacity(nb);
        let mut sig_block = Vec::new();
        for (i, b) in model.blocks.iter().enumerate() {
            outs.push((0..b.kind.n_outputs()).map(|_| {
                sig_block.push(i);
                sig_block.len() - 1
            }).collect::<Vec<_>>());
        }
        let nsig = sig_block.len();
        let mut inputs: Vec<Vec<Option<usize>>> = model.blocks.iter().map(|b| vec![None; b.kind.n_inputs()]).collect();
        for (src, dst) in &model.connections {
            let (sname, sport) = split_port(src)?;
            let s = *index.get(sname).ok_or_else(|| format!("connection from unknown block `{sname}`"))?;
            let n_out = model.blocks[s].kind.n_outputs();
            if sport == 0 || sport > n_out {
                return Err(if n_out == 0 {
                    format!("block `{sname}` ({}) has no output", model.blocks[s].kind.type_name())
                } else {
                    format!("block `{sname}` ({}) has {n_out} output(s); `{src}` does not exist", model.blocks[s].kind.type_name())
                });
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
            slots[port - 1] = Some(outs[s][sport - 1]);
        }
        let mut inputs_ok = Vec::with_capacity(nb);
        for (i, slots) in inputs.into_iter().enumerate() {
            let mut v = Vec::new();
            for (p, s) in slots.into_iter().enumerate() {
                v.push(s.ok_or_else(|| format!("input {} of block `{}` is not connected", p + 1, model.blocks[i].id))?);
            }
            inputs_ok.push(v);
        }

        // realisations and lookup axes
        let mut ss = HashMap::new();
        let mut axes = HashMap::new();
        let mut data_cols = HashMap::new();
        let mut charts = HashMap::new();
        let mut if_exprs = HashMap::new();
        for (i, b) in model.blocks.iter().enumerate() {
            let id = &b.id;
            match &b.kind {
                BlockKind::FromWorkspace { data, interp, extrap } | BlockKind::FromFile { data, interp, extrap, .. } => {
                    let nc = data.first().map_or(0, Vec::len);
                    if data.is_empty() || nc < 2 || data.iter().any(|r| r.len() != nc) {
                        return Err(format!("{id}: the data must be rows [t, u1, u2, …] with a time and at least one value each"));
                    }
                    let t: Vec<f64> = data.iter().map(|r| r[0]).collect();
                    axes.insert(i, vec![Axis::new(&t, *interp, *extrap, "data times").map_err(|e| format!("{id}: {e}"))?]);
                    data_cols.insert(i, (1..nc).map(|c| data.iter().map(|r| r[c]).collect()).collect::<Vec<Vec<f64>>>());
                }
                BlockKind::Script { inputs, outputs, code, params, state, output_widths, ts } => {
                    script::check_names(&[
                        ("input", inputs.iter().map(String::as_str).collect()),
                        ("output", outputs.iter().map(String::as_str).collect()),
                        ("state variable", state.keys().map(String::as_str).collect()),
                        ("parameter", params.keys().map(String::as_str).collect()),
                    ])
                    .map_err(|e| format!("{id}: {e}"))?;
                    if outputs.is_empty() {
                        return Err(format!("{id}: a script block needs at least one output"));
                    }
                    if !state.is_empty() && ts.is_none() {
                        return Err(format!("{id}: a script block with state variables needs a sample time `ts`"));
                    }
                    if !output_widths.is_empty() && (output_widths.len() != outputs.len() || output_widths.contains(&0)) {
                        return Err(format!("{id}: output_widths needs one width (≥ 1) per output"));
                    }
                    if let Some((n, _)) = params.iter().chain(state.iter()).find(|(_, v)| v.is_empty()) {
                        return Err(format!("{id}: `{n}` must not be empty"));
                    }
                    script::parse(code, "code").map_err(|e| format!("{id}: {e}"))?;
                }
                BlockKind::Chart { .. } => {
                    charts.insert(i, ChartInfo::from_block(id, &b.kind)?);
                }
                BlockKind::If { inputs, conditions, .. } => {
                    if conditions.is_empty() {
                        return Err(format!("{id}: an if block needs at least one condition"));
                    }
                    let mut zs = Vec::new();
                    let mut es = Vec::new();
                    for (n, src) in conditions.iter().enumerate() {
                        let e = crate::cond::parse(src, *inputs).map_err(|e| format!("{id}: condition {}: {e}", n + 1))?;
                        e.crossings(&mut zs);
                        es.push(e);
                    }
                    if_exprs.insert(i, (es, zs));
                }
                BlockKind::SwitchCase { cases, .. } => {
                    if cases.is_empty() || cases.iter().any(|c| c.is_empty()) {
                        return Err(format!("{id}: a switch case block needs at least one case, each with a value"));
                    }
                    if let Some(v) = cases.iter().flat_map(|c| c.as_slice()).find(|v| v.fract() != 0.0 || !v.is_finite()) {
                        return Err(format!("{id}: case values must be whole numbers (got {v})"));
                    }
                }
                BlockKind::BusSelector { select } if select.is_empty() => {
                    return Err(format!("{id}: select at least one element of the bus"));
                }
                BlockKind::TransferFn { num, den } => {
                    ss.insert(i, tf_to_ss(num, den).map_err(|e| format!("{id}: {e}"))?);
                }
                BlockKind::DiscreteTf { num, den, .. } => {
                    ss.insert(i, tf_to_ss(num, den).map_err(|e| format!("{id}: {}", e.replace("transfer_fn", "discrete_tf")))?);
                }
                BlockKind::StateSpace { a, b: bm, c, d, x0 } => {
                    ss.insert(i, Ss::from_params(a, bm, c, d, x0).map_err(|e| format!("{id}: {e}"))?);
                    crate::heat::check_ss_step(model.solver, model.dt, a).map_err(|e| format!("{id}: {e}"))?;
                }
                BlockKind::Heat1d { length, nodes, k, rho, cp, left, right, t0, source, points } => {
                    ss.insert(i, crate::heat::heat_ss(*length, *nodes, *k, *rho, *cp, *left, *right, t0, *source, points).map_err(|e| format!("{id}: {e}"))?);
                    crate::heat::check_step(model.solver, model.dt, *length, *nodes, *k, *rho, *cp).map_err(|e| format!("{id}: {e}"))?;
                }
                BlockKind::Lookup1d { breakpoints, table, interp, extrap } => {
                    if table.len() != breakpoints.len() {
                        return Err(format!("{id}: the table needs one value per breakpoint ({})", breakpoints.len()));
                    }
                    axes.insert(i, vec![Axis::new(breakpoints, *interp, *extrap, "breakpoints").map_err(|e| format!("{id}: {e}"))?]);
                }
                BlockKind::Lookup2d { row_breakpoints, col_breakpoints, table, interp, extrap } => {
                    if table.len() != row_breakpoints.len() || table.iter().any(|r| r.len() != col_breakpoints.len()) {
                        return Err(format!(
                            "{id}: the table must be {}×{} (rows × columns breakpoints)",
                            row_breakpoints.len(),
                            col_breakpoints.len()
                        ));
                    }
                    axes.insert(
                        i,
                        vec![
                            Axis::new(row_breakpoints, *interp, *extrap, "row breakpoints").map_err(|e| format!("{id}: {e}"))?,
                            Axis::new(col_breakpoints, *interp, *extrap, "column breakpoints").map_err(|e| format!("{id}: {e}"))?,
                        ],
                    );
                }
                _ => {}
            }
        }

        let (sig_w, bus) = infer_widths(&model, &inputs_ok, &outs, nsig, &ss, &types)?;
        let mut bus_sel = HashMap::new();
        for (i, b) in model.blocks.iter().enumerate() {
            if let (BlockKind::Outport, Some(t)) = (&b.kind, &b.bus_type) {
                let got = bus[inputs_ok[i][0]].as_deref();
                if got.and_then(|g| g.type_name.as_deref()) != Some(t.as_str()) {
                    return Err(format!(
                        "{}: the outport expects a bus of type {t}, but gets {}",
                        b.id.replace(crate::model::PATH_SEP, "/"),
                        got.map_or("a signal that is not a bus".into(), Bus::describe)
                    ));
                }
            }
            if let BlockKind::BusSelector { select } = &b.kind {
                let ib = bus[inputs_ok[i][0]].as_ref().ok_or_else(|| format!("{}: its input is not a bus", b.id))?;
                bus_sel.insert(i, select.iter().map(|p| bus_find(ib, p).map(|r| r.0)).collect::<Result<Vec<_>, _>>().map_err(|e| format!("{}: {e}", b.id))?);
            }
            if let BlockKind::If { .. } = &b.kind {
                if let Some(&s) = inputs_ok[i].iter().find(|&&s| sig_w[s] != 1) {
                    return Err(format!("{}: the inputs of an if block are scalar (got width {})", b.id, sig_w[s]));
                }
            }
            if matches!(b.kind, BlockKind::SwitchCase { .. } | BlockKind::Condition { .. }) {
                if let Some(&s) = inputs_ok[i].iter().find(|&&s| sig_w[s] != 1) {
                    let what = if matches!(b.kind, BlockKind::Condition { .. }) { "control inputs of a conditional subsystem" } else { "input of a switch case block" };
                    return Err(format!("{}: the {what} must be scalar (got width {})", b.id.replace(crate::model::PATH_SEP, "/"), sig_w[s]));
                }
            }
        }
        let mut sig_off = Vec::with_capacity(nsig);
        let mut ny = 0;
        for w in &sig_w {
            sig_off.push(ny);
            ny += w;
        }
        // element count of each block: its first output, or its input for sinks
        let width = |i: usize| match (outs[i].first(), inputs_ok[i].first()) {
            (Some(&s), _) | (None, Some(&s)) => sig_w[s],
            _ => 1,
        };

        // state layout, modes and sample times
        let mut state_offset = vec![0; nb];
        let mut dstate_offset = vec![0; nb];
        let mut mode_offset = vec![0; nb];
        let mut modes_per_elem = vec![0; nb];
        let mut sample_time = vec![None; nb];
        let mut sample_offset = vec![0.0; nb];
        let (mut n_states, mut n_dstates, mut n_modes) = (0, 0, 0);
        for (i, b) in model.blocks.iter().enumerate() {
            let w = width(i);
            state_offset[i] = n_states;
            dstate_offset[i] = n_dstates;
            mode_offset[i] = n_modes;
            if let Some(ts) = b.kind.sample_time(model.dt) {
                if !(ts > 0.0 && ts.is_finite()) {
                    return Err(format!("{}: sample time must be > 0", b.id));
                }
                sample_time[i] = Some(ts);
            }
            if let Some(off) = b.ts_offset {
                match sample_time[i] {
                    None => return Err(format!("{}: a sample-time offset (ts_offset) needs a discrete block with a sample time", b.id)),
                    Some(ts) if !(0.0..ts).contains(&off) => return Err(format!("{}: the sample-time offset {off} must be at least 0 and less than the sample time {ts}", b.id)),
                    Some(_) => sample_offset[i] = off,
                }
            }
            n_states += match &b.kind {
                BlockKind::Integrator { .. } => w,
                BlockKind::Pid { .. } => 2 * w,
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::Heat1d { .. } => ss[&i].n(),
                BlockKind::PhysicalNetwork(n) => n.n_states(),
                BlockKind::Fmu { .. } => fmu_of(&b.kind).map_or(0, |(f, me)| if me { f.n_states() } else { 0 }),
                _ => 0,
            };
            n_dstates += match &b.kind {
                BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::RateLimiter { .. } | BlockKind::Backlash { .. } => w,
                BlockKind::DiscreteTf { .. } => ss[&i].n(),
                // the input and time at the last time point, and the derivative there
                BlockKind::Derivative { .. } => 3 * w,
                // committed and pending copies
                BlockKind::Script { state, .. } => 2 * state.values().map(|v| v.len()).sum::<usize>(),
                BlockKind::Chart { .. } => 2 * charts[&i].size(),
                // the trigger input at the previous major time point
                BlockKind::Condition { control, .. } if control.has_trigger() => 1,
                _ => 0,
            };
            modes_per_elem[i] = match &b.kind {
                BlockKind::Step { .. }
                | BlockKind::Pulse { .. }
                | BlockKind::Abs
                | BlockKind::Sign
                | BlockKind::Saturation { .. }
                | BlockKind::DeadZone { .. }
                | BlockKind::Switch { .. }
                | BlockKind::MultiportSwitch { .. }
                | BlockKind::Relay { .. }
                | BlockKind::Quantizer { .. }
                | BlockKind::Relational { .. }
                | BlockKind::Logic { .. }
                | BlockKind::Lookup1d { .. } => 1,
                BlockKind::Lookup2d { .. } => 2,
                BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } => 1,
                // the chosen output
                BlockKind::If { .. } | BlockKind::SwitchCase { .. } => 1,
                // enable input > 0, and enabled at the previous major evaluation
                BlockKind::Condition { .. } => 2,
                _ => 0,
            };
            // data blocks: one time region for all elements
            n_modes += match &b.kind {
                BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } => 1,
                // the network's modes, all together
                BlockKind::PhysicalNetwork(n) => n.n_modes(),
                _ => modes_per_elem[i] * w,
            };
        }

        // Evaluation order: a block must come after its sources only if it has direct feedthrough.
        // (per input port: a variable delay passes its delay input straight through, not its signal)
        let feedthrough = |i: usize, p: usize| match &model.blocks[i].kind {
            BlockKind::Integrator { .. } | BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::TransportDelay { .. } => false,
            BlockKind::VariableDelay { .. } => p == 1,
            BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::DiscreteTf { .. } | BlockKind::Heat1d { .. } => ss[&i].has_feedthrough(),
            BlockKind::PhysicalNetwork(n) => n.feedthrough(p),
            BlockKind::PhysicalTap { net, .. } => net.tap_feedthrough(p),
            // a co-simulation's outputs come from its last step
            BlockKind::Fmu { .. } => fmu_of(&model.blocks[i].kind).is_none_or(|(f, me)| me && (0..f.outputs.len()).any(|k| f.feedthrough(k, p))),
            _ => true,
        };
        let ft_ports: Vec<Vec<bool>> = (0..nb).map(|d| (0..inputs_ok[d].len()).map(|p| feedthrough(d, p)).collect()).collect();
        let tap_of: HashMap<usize, usize> = (0..nb)
            .filter_map(|i| match &model.blocks[i].kind {
                BlockKind::PhysicalTap { of, .. } => model.blocks.iter().position(|b| &b.id == of).map(|j| (i, j)),
                _ => None,
            })
            .collect();
        let mut indeg = vec![0usize; nb];
        let mut succ: Vec<Vec<usize>> = vec![vec![]; nb];
        for d in 0..nb {
            for (p, &s) in inputs_ok[d].iter().enumerate() {
                if feedthrough(d, p) {
                    succ[sig_block[s]].push(d);
                    indeg[d] += 1;
                }
            }
        }
        // a conditional subsystem's blocks come after its condition
        for (i, &g) in cond.iter().enumerate() {
            if let Some(g) = g {
                succ[g].push(i);
                indeg[i] += 1;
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
            let stuck: Vec<&str> = (0..nb).filter(|&i| indeg[i] > 0 && !matches!(model.blocks[i].kind, BlockKind::Condition { .. })).map(|i| model.blocks[i].id.as_str()).collect();
            return Err(format!(
                "algebraic loop through blocks: {} — insert an integrator, a strictly proper transfer function or a delay in the loop",
                stuck.join(", ")
            ));
        }

        let mut zcs = Vec::new();
        for (i, b) in model.blocks.iter().enumerate() {
            let w = width(i);
            let kinds: Vec<ZcKind> = match &b.kind {
                BlockKind::Saturation { lower, upper } => {
                    if lower > upper {
                        return Err(format!("{}: lower limit is above the upper limit", b.id));
                    }
                    vec![ZcKind::Lower, ZcKind::Upper]
                }
                BlockKind::DeadZone { start, end } => {
                    if start > end {
                        return Err(format!("{}: the start of the dead zone is above its end", b.id));
                    }
                    vec![ZcKind::Lower, ZcKind::Upper]
                }
                BlockKind::Abs | BlockKind::Sign => vec![ZcKind::Input],
                BlockKind::Switch { .. } => vec![ZcKind::Control],
                BlockKind::Relay { on_point, off_point, .. } => {
                    if off_point > on_point {
                        return Err(format!("{}: the switch-off point must not be above the switch-on point", b.id));
                    }
                    vec![ZcKind::Relay]
                }
                BlockKind::Step { time, .. } => vec![ZcKind::Time(*time)],
                BlockKind::PhysicalNetwork(n) => (0..n.n_crossings()).map(ZcKind::Network).collect(),
                // a Model Exchange FMU: its event indicators and its time events
                BlockKind::Fmu { .. } => match fmu_of(&b.kind) {
                    Some((f, true)) => (0..f.desc.n_event_indicators).map(Some).chain([None]).map(ZcKind::Fmu).collect(),
                    _ => vec![],
                },
                BlockKind::Pulse { period, duty, .. } => {
                    if !(*period > 0.0 && period.is_finite()) || !(0.0..=1.0).contains(duty) {
                        return Err(format!("{}: the period must be > 0 and the duty cycle between 0 and 1", b.id));
                    }
                    vec![ZcKind::Pulse]
                }
                BlockKind::Integrator { reset: Some(r), .. } => vec![ZcKind::Reset(*r)],
                BlockKind::Quantizer { interval } => {
                    if !(*interval > 0.0 && interval.is_finite()) {
                        return Err(format!("{}: the quantization interval must be > 0", b.id));
                    }
                    vec![ZcKind::SegLo(0), ZcKind::SegHi(0)]
                }
                BlockKind::Lookup1d { .. } | BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } => vec![ZcKind::SegLo(0), ZcKind::SegHi(0)],
                BlockKind::Lookup2d { .. } => vec![ZcKind::SegLo(0), ZcKind::SegHi(0), ZcKind::SegLo(1), ZcKind::SegHi(1)],
                BlockKind::Relational { .. } => vec![ZcKind::Compare],
                BlockKind::Logic { .. } => (0..b.kind.n_inputs()).map(ZcKind::LogicIn).collect(),
                BlockKind::Chart { exact: true, .. } => {
                    let info = &charts[&i];
                    (0..info.triggers.len()).map(|n| ZcKind::Chart(n, info.trigger_rule(n))).collect()
                }
                BlockKind::Condition { control, trigger, .. } => {
                    let mut v = Vec::new();
                    if control.has_enable() {
                        v.push(ZcKind::Enable);
                    }
                    if let Some(d) = trigger.edge().filter(|_| control.has_trigger()) {
                        v.push(ZcKind::Trigger(d));
                    }
                    v
                }
                BlockKind::If { .. } => (0..if_exprs[&i].1.len()).map(ZcKind::IfCmp).collect(),
                BlockKind::SwitchCase { cases, .. } => {
                    let mut bounds: Vec<f64> = cases
                        .iter()
                        .flat_map(|c| c.as_slice())
                        .flat_map(|&v| if v >= 1.0 { [v, v + 1.0] } else if v <= -1.0 { [v - 1.0, v] } else { [-1.0, 1.0] })
                        .collect();
                    bounds.sort_by(f64::total_cmp);
                    bounds.dedup();
                    bounds.into_iter().map(ZcKind::CaseBound).collect()
                }
                BlockKind::Backlash { width, .. } if !(*width >= 0.0 && width.is_finite()) => {
                    return Err(format!("{}: the backlash width must be >= 0", b.id));
                }
                BlockKind::RateLimiter { rising, falling, .. } if !(*rising >= 0.0 && *falling <= 0.0) => {
                    return Err(format!("{}: the rising rate must be >= 0 and the falling rate <= 0", b.id));
                }
                BlockKind::TransportDelay { delay, .. } if !(*delay > 0.0 && delay.is_finite()) => {
                    return Err(format!("{}: the delay must be > 0", b.id));
                }
                BlockKind::TransportDelay { delay, .. } if model.solver.is_fixed_step() && *delay < model.dt * (1.0 - 1e-9) => {
                    return Err(format!(
                        "{}: with a fixed-step solver the delay ({delay}) must be at least the step size dt = {}",
                        b.id, model.dt
                    ));
                }
                _ => vec![],
            };
            let w = if matches!(
                b.kind,
                BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } | BlockKind::Chart { .. } | BlockKind::Condition { .. } | BlockKind::If { .. } | BlockKind::SwitchCase { .. } | BlockKind::PhysicalNetwork(_)
            ) {
                1
            } else {
                w
            };
            for k in 0..w {
                for &kind in &kinds {
                    zcs.push(Zc { block: i, kind, k });
                }
            }
        }
        // outputs of conditional subsystems, and where the inputs of merge blocks come from
        let mut cond_outs = HashMap::new();
        for b in &model.blocks {
            if let BlockKind::Condition { outports, reset_outputs, .. } = &b.kind {
                for (id, y0) in outports {
                    cond_outs.insert(index[id], (*y0, *reset_outputs));
                }
            }
        }
        let mut merge_src = HashMap::new();
        for (i, b) in model.blocks.iter().enumerate() {
            if let BlockKind::Merge { .. } = b.kind {
                let src = inputs_ok[i]
                    .iter()
                    .map(|&s| {
                        // back through the pass-throughs of subsystem ports
                        let mut j = sig_block[s];
                        loop {
                            if let Some(g) = cond[j] {
                                return Some(g);
                            }
                            match model.blocks[j].kind {
                                BlockKind::Mux { inputs: 1 } => j = sig_block[inputs_ok[j][0]],
                                _ => return None,
                            }
                        }
                    })
                    .collect::<Vec<_>>();
                merge_src.insert(i, src);
            }
        }
        let mut c = Compiled {
            jac: None,
            model,
            cond,
            members: members.into_iter().collect(),
            cond_outs: cond_outs.into_iter().collect(),
            if_exprs: if_exprs.into_iter().collect(),
            merge_src: merge_src.into_iter().collect(),
            bus,
            bus_sel: bus_sel.into_iter().collect(),
            bus_cast: bus_cast.into_iter().collect(),
            inputs: inputs_ok,
            outs,
            sig_off,
            sig_w,
            ny,
            order,
            state_offset,
            n_states,
            dstate_offset,
            n_dstates,
            mode_offset,
            modes_per_elem,
            n_modes,
            tap_of: tap_of.into_iter().collect(),
            sample_time,
            sample_offset,
            ss: ss.into_iter().collect(),
            axes: axes.into_iter().collect(),
            data_cols: data_cols.into_iter().collect(),
            charts,
            zcs,
        };
        c.jac = crate::jacplan::plan(&c, &ft_ports, &sig_block).map(Arc::new);
        Ok(c)
    }

    /// Number of elements of block i: the width of its (first) output, or of its input for
    /// scopes and outports.
    pub fn width(&self, i: usize) -> usize {
        match (self.outs[i].first(), self.inputs[i].first()) {
            (Some(&s), _) | (None, Some(&s)) => self.sig_w[s],
            _ => 1,
        }
    }

    /// Position in `y` of element k of input p of block i (a scalar input applies to every
    /// element).
    pub fn in_idx(&self, i: usize, p: usize, k: usize) -> usize {
        let s = self.inputs[i][p];
        self.sig_off[s] + if self.sig_w[s] == 1 { 0 } else { k }
    }

    /// The (port, element) of input `q` of the state-space realisation of block i: element q
    /// of its one input, or for a `heat1d` block its port q.
    pub fn ss_port(&self, i: usize, q: usize) -> (usize, usize) {
        match self.model.blocks[i].kind {
            BlockKind::Heat1d { .. } => crate::heat::input_port(q),
            _ => (0, q),
        }
    }

    /// Position in `y` of input `q` of the state-space realisation of block i ([`Self::ss_port`]).
    pub fn ss_in(&self, i: usize, q: usize) -> usize {
        let (p, k) = self.ss_port(i, q);
        self.in_idx(i, p, k)
    }

    /// Position in `y` of element k of block i's first output.
    pub fn out_idx(&self, i: usize, k: usize) -> usize {
        self.sig_off[self.outs[i][0]] + k
    }

    pub fn initial_state(&self) -> Vec<f64> {
        let mut x = vec![0.0; self.n_states];
        for (i, b) in self.model.blocks.iter().enumerate() {
            let o = self.state_offset[i];
            match &b.kind {
                BlockKind::Integrator { x0, lower, upper, .. } => {
                    for k in 0..self.width(i) {
                        x[o + k] = limit(x0.get(k), *lower, *upper);
                    }
                }
                BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::Heat1d { .. } => {
                    for (k, v) in self.ss[&i].x0.iter().enumerate() {
                        x[o + k] = *v;
                    }
                }
                BlockKind::PhysicalNetwork(n) => x[o..o + n.n_states()].copy_from_slice(&n.x0),
                _ => {}
            }
        }
        x
    }

    /// Physical networks driven by signals: solve their initial states again with the values
    /// their inputs have at the start ([`Compiled::initial_state`] assumes zero inputs).
    /// Twice, for networks whose inputs depend on other networks.
    pub fn init_networks(&self, rs: &mut RunState, x: &mut [f64]) {
        // every run starts its networks' Newton iterations from the same guesses, whatever the
        // runs before left behind (a run must not depend on them)
        for b in &self.model.blocks {
            if let BlockKind::PhysicalNetwork(n) = &b.kind {
                n.reset();
            }
        }
        // FMUs for Model Exchange: their states after initialization
        if let Some(rt) = rs.rt.clone() {
            for (&i, inst) in rt.borrow_mut().fmus.iter_mut() {
                if inst.me {
                    let o = self.state_offset[i];
                    match inst.states() {
                        Ok(x0) => x[o..o + x0.len()].copy_from_slice(&x0),
                        Err(e) => {
                            rs.error.get_or_insert_with(|| format!("{}: {e}", self.model.blocks[i].id));
                        }
                    }
                }
            }
        }
        let nets: Vec<usize> = (0..self.model.blocks.len()).filter(|&i| matches!(&self.model.blocks[i].kind, BlockKind::PhysicalNetwork(n) if n.n_inputs() > 0)).collect();
        if nets.is_empty() {
            return;
        }
        let mut y = vec![0.0; self.ny];
        for _ in 0..2 {
            let mut r = rs.clone();
            self.outputs(0.0, x, &mut r, Upd::ALL, &mut y);
            for &i in &nets {
                let BlockKind::PhysicalNetwork(n) = &self.model.blocks[i].kind else { unreachable!() };
                let u: Vec<f64> = (0..n.n_inputs()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let mo = self.mode_offset[i];
                let mut m = rs.modes[mo..mo + n.n_modes()].to_vec();
                if let Some(x0) = n.initial(&u, &mut m) {
                    let o = self.state_offset[i];
                    x[o..o + x0.len()].copy_from_slice(&x0);
                    rs.modes[mo..mo + m.len()].copy_from_slice(&m);
                }
            }
        }
    }

    pub fn initial_discrete_state(&self) -> Vec<f64> {
        let mut xd = vec![0.0; self.n_dstates];
        for (i, b) in self.model.blocks.iter().enumerate() {
            let od = self.dstate_offset[i];
            for k in 0..self.width(i) {
                match &b.kind {
                    BlockKind::UnitDelay { x0, .. } | BlockKind::DiscreteIntegrator { x0, .. } | BlockKind::Backlash { x0, .. } => {
                        xd[od + k] = x0.get(k)
                    }
                    BlockKind::RateLimiter { x0, .. } => xd[od + k] = x0.unwrap_or(f64::NAN),
                    // no time point yet
                    BlockKind::Derivative { .. } => xd[od + 3 * k + 1] = f64::NAN,
                    _ => {}
                }
            }
            match &b.kind {
                BlockKind::Script { state, .. } => {
                    let init: Vec<f64> = state.values().flat_map(|v| v.as_slice().to_vec()).collect();
                    xd[od..od + init.len()].copy_from_slice(&init);
                    xd[od + init.len()..od + 2 * init.len()].copy_from_slice(&init);
                }
                BlockKind::Chart { .. } => {
                    let init = self.charts[&i].initial_xd();
                    xd[od..od + init.len()].copy_from_slice(&init);
                }
                // no trigger value yet
                BlockKind::Condition { control, .. } if control.has_trigger() => xd[od] = f64::NAN,
                _ => {}
            }
        }
        xd
    }

    pub fn initial_run_state(&self) -> RunState {
        let mut rs = RunState {
            xd: self.initial_discrete_state(),
            held: vec![0.0; self.ny],
            modes: vec![0; self.n_modes],
            hit: vec![false; self.model.blocks.len()],
            inports: HashMap::new(),
            rt: None,
            error: None,
            delay_hist: (0..self.model.blocks.len())
                .filter(|&i| matches!(self.model.blocks[i].kind, BlockKind::TransportDelay { .. } | BlockKind::VariableDelay { .. }))
                .map(|i| (i, vec![VecDeque::new(); self.width(i)]))
                .collect(),
            delay_dt: None,
            chart_fired: HashMap::new(),
            ghold: vec![0.0; self.ny],
            pending_resets: Vec::new(),
            zprev: vec![f64::NAN; self.zcs.len()],
            executed: false,
        };
        for (i, b) in self.model.blocks.iter().enumerate() {
            if let BlockKind::PhysicalNetwork(n) = &b.kind {
                let o = self.mode_offset[i];
                rs.modes[o..o + n.n_modes()].copy_from_slice(&n.m0);
            }
        }
        for (&i, &(y0, _)) in &self.cond_outs {
            let s = self.outs[i][0];
            rs.ghold[self.sig_off[s]..self.sig_off[s] + self.sig_w[s]].fill(y0);
        }
        rs.held = self.initial_held();
        let user = self.model.blocks.iter().any(|b| matches!(b.kind, BlockKind::Script { .. } | BlockKind::Chart { .. } | BlockKind::Fmu { .. }));
        if user {
            match self.runtime() {
                Ok(rt) => rs.rt = Some(Rc::new(RefCell::new(rt))),
                Err(e) => rs.error = Some(e),
            }
        }
        rs
    }

    /// Define the script blocks' code and the charts' actions in a new interpreter.
    fn runtime(&self) -> Result<Runtime, String> {
        let mut rt = Runtime { host: Host::new(), scripts: HashMap::new(), charts: HashMap::new(), fmus: HashMap::new() };
        for (i, b) in self.model.blocks.iter().enumerate() {
            match &b.kind {
                BlockKind::Script { inputs, outputs, code, params, state, .. } => {
                    let args: Vec<&str> =
                        inputs.iter().chain(state.keys()).chain(params.keys()).map(String::as_str).chain(["t"]).collect();
                    let outs: Vec<&str> = outputs.iter().chain(state.keys()).map(String::as_str).collect();
                    let name = rt.host.define(&args, &outs, code).map_err(|e| format!("{}: {e}", b.id))?;
                    rt.scripts.insert(i, name);
                }
                BlockKind::Chart { .. } => {
                    let fns = ChartFns::define(&self.charts[&i], &mut rt.host).map_err(|e| format!("{}: {e}", b.id))?;
                    rt.charts.insert(i, fns);
                }
                BlockKind::Fmu { params, interface, .. } => {
                    let (f, _) = fmu_of(&b.kind).ok_or_else(|| format!("{}: the FMU is not available", b.id))?;
                    let iface = f.iface(interface.as_deref()).map_err(|e| format!("{}: {e}", b.id))?;
                    let ps = params.iter().map(|(n, v)| f.param_vr(n).map(|(k, vr)| (k, vr, *v))).collect::<Result<Vec<_>, _>>().map_err(|e| format!("{}: {e}", b.id))?;
                    let inst = crate::fmu::Instance::start(&f, iface, 0.0, &ps, &vec![0.0; f.inputs.len()]).map_err(|e| format!("{}: {e}", b.id))?;
                    rt.fmus.insert(i, inst);
                }
                _ => {}
            }
        }
        Ok(rt)
    }

    /// Evaluate a script block: its outputs into `y` (and the held outputs and pending
    /// state of a sampled one).
    fn run_script(&self, i: usize, t: f64, y: &mut [f64], rs: &mut RunState) -> Result<(), String> {
        let BlockKind::Script { inputs, outputs, params, state, .. } = &self.model.blocks[i].kind else { unreachable!() };
        let rt = rs.rt.clone().ok_or("the script interpreter is not available")?;
        let mut rt = rt.borrow_mut();
        let name = rt.scripts[&i].clone();
        let mut args: Vec<numera_core::Value> = (0..inputs.len())
            .map(|p| {
                let s = self.inputs[i][p];
                script::value_of(&y[self.sig_off[s]..self.sig_off[s] + self.sig_w[s]])
            })
            .collect();
        let od = self.dstate_offset[i];
        let n_state: usize = state.values().map(|v| v.len()).sum();
        let mut at = od;
        for v in state.values() {
            args.push(script::value_of(&rs.xd[at..at + v.len()]));
            at += v.len();
        }
        args.extend(params.values().map(|v| script::value_of(v.as_slice())));
        args.push(numera_core::Value::scalar(t));
        let out = rt.host.call(&name, args, outputs.len() + state.len())?;
        if out.len() < outputs.len() + state.len() {
            return Err("the code must set every output and state variable".into());
        }
        for (p, oname) in outputs.iter().enumerate() {
            let s = self.outs[i][p];
            let v = script::elements(&out[p], self.sig_w[s], &format!("output `{oname}`"))?;
            y[self.sig_off[s]..self.sig_off[s] + v.len()].copy_from_slice(&v);
            if self.sample_time[i].is_some() {
                rs.held[self.sig_off[s]..self.sig_off[s] + v.len()].copy_from_slice(&v);
            }
        }
        let mut at = od + n_state;
        for (j, (sname, v0)) in state.iter().enumerate() {
            let v = script::elements(&out[outputs.len() + j], v0.len(), &format!("state variable `{sname}`"))?;
            rs.xd[at..at + v.len()].copy_from_slice(&v);
            at += v.len();
        }
        Ok(())
    }

    /// The outputs of an FMU block: a co-simulation steps to `t` at its sample hits and
    /// holds its outputs; Model Exchange evaluates the FMU at `t` and `x`.
    fn fmu_outputs(&self, i: usize, t: f64, x: &[f64], y: &mut [f64], rs: &mut RunState) -> Result<(), String> {
        let rt = rs.rt.clone().ok_or("the FMU is not available")?;
        let mut rt = rt.borrow_mut();
        let inst = rt.fmus.get_mut(&i).ok_or("the FMU is not available")?;
        if inst.me {
            let o = self.state_offset[i];
            let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
            inst.set_point(t, &x[o..o + self.block_states(i)], &u)?;
            for (k, v) in inst.outputs()?.into_iter().enumerate() {
                y[self.sig_off[self.outs[i][k]]] = v;
            }
            return Ok(());
        }
        if rs.hit[i] {
            if t < inst.time - 1e-9 * t.abs().max(1.0) {
                return Err(format!("a co-simulation cannot go back in time (from t = {} to {t})", inst.time));
            }
            inst.step_to(t)?;
            for (k, v) in inst.outputs()?.into_iter().enumerate() {
                rs.held[self.sig_off[self.outs[i][k]]] = v;
            }
        }
        for &s in &self.outs[i] {
            y[self.sig_off[s]] = rs.held[self.sig_off[s]];
        }
        Ok(())
    }

    /// Block outputs at time t for continuous state x.
    pub fn outputs(&self, t: f64, x: &[f64], rs: &mut RunState, upd: Upd, y: &mut [f64]) {
        for &i in &self.order {
            let Some(g) = self.cond[i] else {
                self.block_outputs(i, t, x, rs, upd, y);
                continue;
            };
            if self.active(g, y) || matches!(self.model.blocks[i].kind, BlockKind::Condition { .. }) {
                self.block_outputs(i, t, x, rs, upd, y);
                if upd.hold {
                    for &s in &self.outs[i] {
                        let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                        rs.ghold[r.clone()].copy_from_slice(&y[r]);
                    }
                }
            } else {
                for &s in &self.outs[i] {
                    let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                    match self.cond_outs.get(&i) {
                        Some(&(y0, true)) => y[r].fill(y0),
                        _ => y[r.clone()].copy_from_slice(&rs.ghold[r]),
                    }
                }
                // a Model Exchange FMU that keeps integrating between the triggers of its
                // subsystem: its time and states follow, with the inputs held
                if self.block_states(i) > 0 && matches!(self.model.blocks[i].kind, BlockKind::Fmu { .. }) && self.integrates(i, y, rs) {
                    let o = self.state_offset[i];
                    let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                    let r = rs.rt.as_ref().and_then(|rt| rt.borrow_mut().fmus.get_mut(&i).map(|inst| inst.set_point(t, &x[o..o + self.block_states(i)], &u)));
                    if let Some(Err(e)) = r {
                        rs.error.get_or_insert_with(|| format!("{}: {e}", self.model.blocks[i].id));
                    }
                }
            }
        }
    }

    /// The condition block of the nearest triggered subsystem around block i: its blocks
    /// sample at its trigger events.
    pub fn trigger_of(&self, i: usize) -> Option<usize> {
        let mut g = self.cond[i];
        while let Some(c) = g {
            if matches!(self.model.blocks[c].kind, BlockKind::Condition { control, .. } if control.has_trigger()) {
                return Some(c);
            }
            g = self.cond[c];
        }
        None
    }

    /// Whether the conditional subsystem of condition block g executes in this evaluation.
    pub fn active(&self, g: usize, y: &[f64]) -> bool {
        y[self.out_idx(g, 0)] != 0.0
    }

    /// Whether the continuous states of block i advance. In an enabled (or action) subsystem
    /// they advance while it executes. In a triggered subsystem they advance all the time
    /// (while its enable input, if any, and those of the subsystems around it hold), with
    /// the inputs held from the latest trigger event: its blocks are continuous systems
    /// sampled at the trigger events, the exact zero-order-hold discretization over the
    /// time between two events.
    pub fn integrates(&self, i: usize, y: &[f64], rs: &RunState) -> bool {
        if self.trigger_of(i).is_none() {
            return self.runs(i, y);
        }
        let mut g = self.cond[i];
        while let Some(c) = g {
            if let BlockKind::Condition { control, .. } = self.model.blocks[c].kind {
                if control.has_enable() && rs.modes[self.mode_offset[c]] != 1 {
                    return false;
                }
            }
            g = self.cond[c];
        }
        true
    }

    /// Whether block i executes (it is in no conditional subsystem, or in one that does).
    pub fn runs(&self, i: usize, y: &[f64]) -> bool {
        self.cond[i].is_none_or(|g| self.active(g, y))
    }

    /// The input a merge block passes on: the last one whose subsystem executes now.
    pub fn merge_pick(&self, i: usize, y: &[f64]) -> Option<usize> {
        self.merge_src[&i].iter().rposition(|g| g.is_none_or(|g| self.active(g, y)))
    }

    /// Number of continuous states of block i.
    /// The block whose continuous state number `j` is (its path, with `/` between levels).
    pub fn state_owner(&self, j: usize) -> String {
        let i = (0..self.model.blocks.len()).rev().find(|&i| self.state_offset[i] <= j && self.block_states(i) > 0).unwrap_or(0);
        self.model.blocks.get(i).map_or_else(String::new, |b| b.id.replace(crate::model::PATH_SEP, "/"))
    }

    /// The error of a fixed-step run whose state `j` became `v` (NaN or infinite) at t.
    pub fn not_finite(&self, j: usize, v: f64, t: f64) -> String {
        format!(
            "the state of block `{}` became {} at t = {t}: the step dt = {} is probably too large for this model \
             (the solver became unstable); try a smaller dt or the stiff solver \"ros2\" or \"rodas4\"",
            self.state_owner(j),
            if v.is_nan() { "NaN" } else { "infinite" },
            self.model.dt
        )
    }

    pub fn block_states(&self, i: usize) -> usize {
        self.state_offset.get(i + 1).copied().unwrap_or(self.n_states) - self.state_offset[i]
    }

    /// A conditional subsystem with `reset_states` is enabled again: its blocks' discrete
    /// states, memories and held outputs start again; its continuous states are reset by
    /// [`Compiled::major_resets`].
    fn reset_group(&self, g: usize, rs: &mut RunState) {
        let xd0 = self.initial_discrete_state();
        let rs0 = self.initial_run_state_plain();
        for &j in &self.members[&g] {
            let od = self.dstate_offset[j];
            let nd = self.dstate_offset.get(j + 1).copied().unwrap_or(self.n_dstates) - od;
            rs.xd[od..od + nd].copy_from_slice(&xd0[od..od + nd]);
            let mo = self.mode_offset[j];
            let nm = self.mode_offset.get(j + 1).copied().unwrap_or(self.n_modes) - mo;
            rs.modes[mo..mo + nm].fill(0);
            for &s in &self.outs[j] {
                let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                rs.held[r.clone()].copy_from_slice(&rs0.held[r.clone()]);
                match self.cond_outs.get(&j) {
                    Some(&(y0, _)) => rs.ghold[r].fill(y0),
                    None => rs.ghold[r].fill(0.0),
                }
            }
            for (zj, z) in self.zcs.iter().enumerate() {
                if z.block == j {
                    rs.zprev[zj] = f64::NAN;
                }
            }
            // a transport delay starts again: its initial output until `delay` has passed
            if let Some(h) = rs.delay_hist.get_mut(&j) {
                h.iter_mut().for_each(VecDeque::clear);
            }
        }
        rs.pending_resets.push(g);
    }

    /// The held outputs at the start: a merge's initial output, and the initial state of a
    /// unit delay, discrete integrator or rate limiter, which it puts out until its first
    /// sample hit (later than 0 with a sample-time offset, or in a triggered subsystem).
    pub fn initial_held(&self) -> Vec<f64> {
        let mut held = vec![0.0; self.ny];
        let xd0 = self.initial_discrete_state();
        for (i, b) in self.model.blocks.iter().enumerate() {
            match &b.kind {
                BlockKind::Merge { y0, .. } => {
                    for k in 0..self.width(i) {
                        held[self.out_idx(i, k)] = y0.get(k);
                    }
                }
                BlockKind::UnitDelay { .. } | BlockKind::DiscreteIntegrator { .. } | BlockKind::RateLimiter { .. } => {
                    for k in 0..self.width(i) {
                        held[self.out_idx(i, k)] = xd0[self.dstate_offset[i] + k];
                    }
                }
                _ => {}
            }
        }
        held
    }

    /// The run-time state at the start, without the interpreter of user code.
    fn initial_run_state_plain(&self) -> RunState {
        let held = self.initial_held();
        RunState {
            xd: Vec::new(),
            held,
            modes: Vec::new(),
            hit: Vec::new(),
            inports: HashMap::new(),
            rt: None,
            error: None,
            delay_hist: HashMap::new(),
            delay_dt: None,
            chart_fired: HashMap::new(),
            ghold: Vec::new(),
            pending_resets: Vec::new(),
            zprev: Vec::new(),
            executed: false,
        }
    }

    /// After an evaluation at a major time point (`Upd::ALL`): integrators whose reset
    /// trigger fired since the previous major time point get the value of their reset input,
    /// and re-enabled conditional subsystems with `reset_states` their initial continuous
    /// states. Returns whether a state changed (then evaluate the outputs again).
    pub fn major_resets(&self, y: &[f64], rs: &mut RunState, x: &mut [f64]) -> bool {
        let mut any = false;
        let x0 = if rs.pending_resets.is_empty() { Vec::new() } else { self.initial_state() };
        for g in std::mem::take(&mut rs.pending_resets) {
            for &j in &self.members[&g] {
                let (o, n) = (self.state_offset[j], self.block_states(j));
                if n > 0 {
                    x[o..o + n].copy_from_slice(&x0[o..o + n]);
                    any = true;
                }
            }
        }
        // physical networks: their modes at this point (event iteration)
        for (i, b) in self.model.blocks.iter().enumerate() {
            if let BlockKind::PhysicalNetwork(n) = &b.kind {
                if n.n_modes() == 0 {
                    continue;
                }
                let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let (o, mo) = (self.state_offset[i], self.mode_offset[i]);
                match n.update_modes(&u, &mut x[o..o + n.n_states()], &mut rs.modes[mo..mo + n.n_modes()]) {
                    Ok(changed) => any |= changed,
                    Err(e) => {
                        rs.error.get_or_insert(format!("{}: {e}", b.id));
                    }
                }
            }
        }
        // FMUs for Model Exchange: their events (indicators, time events, discrete inputs)
        if let Some(rt) = rs.rt.clone() {
            for (&i, inst) in rt.borrow_mut().fmus.iter_mut() {
                // in a subsystem that is off, its events wait until it runs again
                if !inst.me || !self.integrates(i, y, rs) {
                    continue;
                }
                let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let (o, n) = (self.state_offset[i], self.block_states(i));
                match inst.major_point(&mut x[o..o + n], &u) {
                    Ok(changed) => any |= changed,
                    Err(e) => {
                        rs.error.get_or_insert(format!("{}: {e}", self.model.blocks[i].id));
                    }
                }
            }
        }
        for (j, z) in self.zcs.iter().enumerate() {
            if let ZcKind::Reset(_) = z.kind {
                let now = y[self.in_idx(z.block, 1, z.k)];
                if z.kind.fired(rs.zprev[j], now) && self.runs(z.block, y) {
                    x[self.state_offset[z.block] + z.k] = y[self.in_idx(z.block, 2, z.k)];
                    any = true;
                }
                rs.zprev[j] = now;
            }
        }
        if any {
            self.clamp_states(x);
        }
        any
    }

    /// At the end of a major time point: remember the trigger inputs of the triggered
    /// subsystems, to find the next trigger events.
    pub fn commit_triggers(&self, y: &[f64], rs: &mut RunState) {
        for (i, b) in self.model.blocks.iter().enumerate() {
            if let BlockKind::Condition { control, .. } = b.kind {
                if control.has_trigger() {
                    rs.xd[self.dstate_offset[i]] = y[self.in_idx(i, control.has_enable() as usize, 0)];
                }
            }
        }
    }

    /// The outputs of block i (into `y`), from the values of its inputs already in `y`.
    pub fn block_outputs(&self, i: usize, t: f64, x: &[f64], rs: &mut RunState, upd: Upd, y: &mut [f64]) {
        let b = &self.model.blocks[i];
        let o = self.state_offset[i];
        let od = self.dstate_offset[i];
        let w = self.width(i);
        let nin = self.inputs[i].len();
        match &b.kind {
            BlockKind::Scope
            | BlockKind::XyScope
            | BlockKind::Terminator
            | BlockKind::ToWorkspace { .. }
            | BlockKind::ToFile { .. }
            | BlockKind::Display { .. }
            | BlockKind::Led { .. }
            | BlockKind::Outport => return,
            BlockKind::Subsystem { .. } => unreachable!("subsystems are flattened"),
            BlockKind::SignalBuilder { .. } => unreachable!("signal builders become from_workspace blocks"),
            BlockKind::Physical { .. } => unreachable!("physical components become networks"),
            BlockKind::Probe { .. } => unreachable!("probes become network outputs"),
            BlockKind::PhysicalNetwork(n) => {
                let u: Vec<f64> = (0..nin).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let mut out = vec![0.0; n.n_outputs()];
                let mo = self.mode_offset[i];
                n.outputs_at(&u, &x[o..o + n.n_states()], &rs.modes[mo..mo + n.n_modes()], &mut out);
                // at a major step a value that is not finite means the network could not be
                // solved (its Newton iteration failed, or an input is NaN): an error, not NaN
                if upd.relay && rs.error.is_none() && out.iter().any(|v| !v.is_finite()) && x[o..o + n.n_states()].iter().all(|v| v.is_finite()) {
                    let bad_in = u.iter().any(|v| !v.is_finite());
                    let why = if bad_in { " because an input signal is NaN or infinite".to_string() } else { format!(": {}", n.why_unsolved(&u, &x[o..o + n.n_states()], &rs.modes[mo..mo + n.n_modes()])) };
                    rs.error = Some(format!("physical network `{}` of {}: the equations could not be solved at t = {t}{why}", b.id.replace(crate::model::PATH_SEP, "/"), n.members.join(", ").replace(crate::model::PATH_SEP, "/")));
                }
                for (k, v) in out.into_iter().enumerate() {
                    y[self.out_idx(i, k)] = v;
                }
                return;
            }
            BlockKind::PhysicalTap { net: n, .. } => {
                let j = self.tap_of[&i];
                let u: Vec<f64> = (0..nin).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let mut out = vec![0.0; n.tap_outputs().len()];
                let (o, mo) = (self.state_offset[j], self.mode_offset[j]);
                n.tap_outputs_at(&u, &x[o..o + n.n_states()], &rs.modes[mo..mo + n.n_modes()], &mut out);
                for (k, v) in out.into_iter().enumerate() {
                    y[self.out_idx(i, k)] = v;
                }
                return;
            }
            BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. } => {
                let ax = &self.axes[&i][0];
                let mi = self.mode_offset[i];
                if upd.memoryless {
                    rs.modes[mi] = ax.region(t) as i64;
                }
                let r = rs.modes[mi] as usize;
                for (k, col) in self.data_cols[&i].iter().enumerate() {
                    y[self.out_idx(i, k)] = ax.at(r, t, col);
                }
                return;
            }
            BlockKind::Fmu { .. } => {
                if let Err(e) = self.fmu_outputs(i, t, x, y, rs) {
                    rs.error.get_or_insert_with(|| format!("{}: {e}", b.id));
                }
                return;
            }
            BlockKind::Script { .. } => {
                if self.sample_time[i].is_none() || rs.hit[i] {
                    if let Err(e) = self.run_script(i, t, y, rs) {
                        rs.error.get_or_insert_with(|| format!("{}: {e}", b.id));
                    }
                }
                if self.sample_time[i].is_some() {
                    for &s in &self.outs[i] {
                        let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                        y[r.clone()].copy_from_slice(&rs.held[r]);
                    }
                }
                return;
            }
            BlockKind::Chart { .. } => {
                let info = &self.charts[&i];
                let n = info.size();
                let ni = info.inputs.len();
                let evs: Vec<f64> = (0..info.in_events.len()).map(|p| y[self.in_idx(i, ni + p, 0)]).collect();
                // an event from another chart executes the chart at once
                if !rs.hit[i] && upd.relay && self.chart_event_arrived(i, &evs, rs) {
                    rs.hit[i] = true;
                }
                if rs.hit[i] {
                    let mut st = rs.xd[od..od + n].to_vec();
                    let ins: Vec<f64> = (0..ni).flat_map(|p| (0..info.in_w[p]).map(move |k| (p, k))).map(|(p, k)| y[self.in_idx(i, p, k)]).collect();
                    let fired = rs.chart_fired.get(&i).cloned().unwrap_or_default();
                    let res = match rs.rt.clone() {
                        Some(rt) => {
                            let mut rt = rt.borrow_mut();
                            let Runtime { host, charts, .. } = &mut *rt;
                            crate::chart::execute(info, &charts[&i], host, &mut st, &ins, &evs, &fired, t)
                        }
                        None => Err("the chart interpreter is not available".into()),
                    };
                    if let Err(e) = res {
                        rs.error.get_or_insert_with(|| format!("{}: {e}", b.id));
                    }
                    rs.xd[od + n..od + 2 * n].copy_from_slice(&st);
                    let v = info.port_values(&st);
                    let mut at = 0;
                    for &s in &self.outs[i] {
                        let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                        rs.held[r].copy_from_slice(&v[at..at + self.sig_w[s]]);
                        at += self.sig_w[s];
                    }
                }
                for &s in &self.outs[i] {
                    let r = self.sig_off[s]..self.sig_off[s] + self.sig_w[s];
                    y[r.clone()].copy_from_slice(&rs.held[r]);
                }
                return;
            }
            BlockKind::Condition { control, trigger, reset_states, .. } => {
                let parent = self.cond[i].is_none_or(|g| self.active(g, y));
                let mi = self.mode_offset[i];
                if control.has_enable() && upd.relay {
                    rs.modes[mi] = (y[self.in_idx(i, 0, 0)] > 0.0) as i64;
                }
                let enabled = parent && (!control.has_enable() || rs.modes[mi] == 1);
                if upd.relay {
                    if enabled && rs.modes[mi + 1] == 0 && *reset_states {
                        self.reset_group(i, rs);
                    }
                    rs.modes[mi + 1] = enabled as i64;
                }
                let mut active = enabled;
                if control.has_trigger() {
                    let (prev, now) = (rs.xd[od], y[self.in_idx(i, control.has_enable() as usize, 0)]);
                    let fired = upd.relay
                        && enabled
                        && match trigger.edge() {
                            Some(d) => crossed(prev, now, d),
                            None => !prev.is_nan() && now != prev,
                        };
                    // the blocks inside sample at the trigger events only
                    for &j in &self.members[&i] {
                        if self.sample_time[j].is_some() {
                            rs.hit[j] = fired;
                        }
                    }
                    rs.executed |= fired;
                    active = fired;
                }
                y[self.out_idx(i, 0)] = if active { 1.0 } else { 0.0 };
                return;
            }
            BlockKind::If { .. } | BlockKind::SwitchCase { .. } => {
                let mi = self.mode_offset[i];
                if upd.memoryless {
                    let u = |p: usize| y[self.in_idx(i, p, 0)];
                    rs.modes[mi] = match &b.kind {
                        BlockKind::If { .. } => {
                            let es = &self.if_exprs[&i].0;
                            es.iter().position(|e| e.eval(&u) != 0.0).unwrap_or(es.len())
                        }
                        BlockKind::SwitchCase { cases, .. } => {
                            let v = u(0).trunc();
                            cases.iter().position(|c| c.as_slice().contains(&v)).unwrap_or(cases.len())
                        }
                        _ => unreachable!(),
                    } as i64;
                }
                for (p, &s) in self.outs[i].iter().enumerate() {
                    y[self.sig_off[s]] = if rs.modes[mi] == p as i64 { 1.0 } else { 0.0 };
                }
                return;
            }
            BlockKind::Merge { .. } => {
                let pick = self.merge_pick(i, y);
                for k in 0..w {
                    let at = self.out_idx(i, k);
                    match pick {
                        Some(p) => {
                            y[at] = y[self.in_idx(i, p, k)];
                            if upd.relay {
                                rs.held[at] = y[at];
                            }
                        }
                        None => y[at] = rs.held[at],
                    }
                }
                return;
            }
            BlockKind::BusSelector { .. } => {
                let from = self.sig_off[self.inputs[i][0]];
                for (&os, &off) in self.outs[i].iter().zip(&self.bus_sel[&i]) {
                    for k in 0..self.sig_w[os] {
                        y[self.sig_off[os] + k] = y[from + off + k];
                    }
                }
                return;
            }
            BlockKind::Mux { .. } | BlockKind::BusCreator { .. } => {
                let start = self.sig_off[self.outs[i][0]];
                let mut at = start;
                for p in 0..nin {
                    let s = self.inputs[i][p];
                    for k in 0..self.sig_w[s] {
                        y[at] = y[self.sig_off[s] + k];
                        at += 1;
                    }
                }
                // a bus type's data types
                if let Some(dts) = self.bus_cast.get(&i) {
                    for (k, d) in dts.iter().enumerate() {
                        y[start + k] = d.cast(y[start + k]);
                    }
                }
                return;
            }
            BlockKind::Demux { .. } => {
                let s = self.inputs[i][0];
                let mut from = self.sig_off[s];
                for &os in &self.outs[i] {
                    for k in 0..self.sig_w[os] {
                        y[self.sig_off[os] + k] = y[from];
                        from += 1;
                    }
                }
                return;
            }
            BlockKind::StateSpace { .. } | BlockKind::TransferFn { .. } | BlockKind::Heat1d { .. } => {
                let s = &self.ss[&i];
                for r in 0..s.p() {
                    let mut v: f64 = s.c[r].iter().enumerate().map(|(j, c)| c * x[o + j]).sum();
                    if s.has_feedthrough() {
                        v += s.d[r].iter().enumerate().map(|(q, d)| d * y[self.ss_in(i, q)]).sum::<f64>();
                    }
                    y[self.out_idx(i, r)] = v;
                }
                return;
            }
            BlockKind::DiscreteTf { .. } => {
                let at = self.out_idx(i, 0);
                if rs.hit[i] {
                    let s = &self.ss[&i];
                    let mut v: f64 = s.c[0].iter().enumerate().map(|(j, c)| c * rs.xd[od + j]).sum();
                    if s.has_feedthrough() {
                        v += s.d[0][0] * y[self.in_idx(i, 0, 0)];
                    }
                    rs.held[at] = v;
                }
                y[at] = rs.held[at];
                return;
            }
            BlockKind::MinMax { function, inputs: 1 } => {
                // reduce over the elements of the input
                let s = self.inputs[i][0];
                let mut v = y[self.sig_off[s]];
                for k in 1..self.sig_w[s] {
                    v = minmax(*function, v, y[self.sig_off[s] + k]);
                }
                y[self.out_idx(i, 0)] = v;
                return;
            }
            BlockKind::Sum { signs } if nin == 1 => {
                let s = self.inputs[i][0];
                let v: f64 = (0..self.sig_w[s]).map(|k| y[self.sig_off[s] + k]).sum();
                y[self.out_idx(i, 0)] = if signs.contains('-') { -v } else { v };
                return;
            }
            _ => {}
        }
        for k in 0..w {
            let mi = self.mode_offset[i] + k * self.modes_per_elem[i];
            let at = self.out_idx(i, k);
            let u = |p: usize| y[self.in_idx(i, p, k)];
            let v = match &b.kind {
                BlockKind::Constant { value } => value.get(k),
                BlockKind::Step { time, before, after } => {
                    if upd.memoryless {
                        rs.modes[mi] = crate::sources::step_on(t, *time) as i64;
                    }
                    if rs.modes[mi] == 1 { *after } else { *before }
                }
                BlockKind::Pulse { amplitude, period, duty, delay } => {
                    if upd.memoryless {
                        rs.modes[mi] = pulse_edges(t, *period, *duty, *delay);
                    }
                    if rs.modes[mi] % 2 == 1 { *amplitude } else { 0.0 }
                }
                BlockKind::Sine { amplitude, frequency, phase, bias } => crate::sources::sine(t, *amplitude, *frequency, *phase, *bias),
                BlockKind::Ramp { slope, start } => crate::sources::ramp(t, *slope, *start),
                BlockKind::Inport { value } => {
                    // (live values, if any: most runs have none, and then no lookup by name)
                    let live = if rs.inports.is_empty() { None } else { rs.inports.get(&b.id).and_then(|v| v.get(k).copied()) };
                    let v = live.unwrap_or_else(|| value.get(k));
                    self.bus_cast.get(&i).map_or(v, |d| d[k].cast(v))
                }
                BlockKind::Gain { k: g } => g.get(k) * u(0),
                BlockKind::Sum { signs } => signs
                    .chars()
                    .filter(|c| matches!(c, '+' | '-'))
                    .enumerate()
                    .map(|(p, s)| if s == '-' { -u(p) } else { u(p) })
                    .sum(),
                BlockKind::Product => u(0) * u(1),
                BlockKind::MinMax { function, .. } => (1..nin).fold(u(0), |a, p| minmax(*function, a, u(p))),
                BlockKind::Abs => {
                    if upd.memoryless {
                        rs.modes[mi] = if u(0) < 0.0 { -1 } else { 1 };
                    }
                    if rs.modes[mi] < 0 { -u(0) } else { u(0) }
                }
                BlockKind::Sign => {
                    if upd.memoryless {
                        let v = u(0);
                        rs.modes[mi] = if v > 0.0 { 1 } else if v < 0.0 { -1 } else { 0 };
                    }
                    rs.modes[mi] as f64
                }
                BlockKind::Saturation { lower, upper } => {
                    if upd.memoryless {
                        let v = u(0);
                        rs.modes[mi] = if v < *lower { -1 } else if v > *upper { 1 } else { 0 };
                    }
                    match rs.modes[mi] {
                        -1 => *lower,
                        1 => *upper,
                        _ => u(0),
                    }
                }
                BlockKind::DeadZone { start, end } => {
                    if upd.memoryless {
                        let v = u(0);
                        rs.modes[mi] = if v < *start { -1 } else if v > *end { 1 } else { 0 };
                    }
                    match rs.modes[mi] {
                        -1 => u(0) - start,
                        1 => u(0) - end,
                        _ => 0.0,
                    }
                }
                BlockKind::Quantizer { interval } => {
                    if upd.memoryless {
                        rs.modes[mi] = (u(0) / interval).round().clamp(-1e15, 1e15) as i64;
                    }
                    interval * rs.modes[mi] as f64
                }
                BlockKind::Switch { threshold } => {
                    if upd.memoryless {
                        rs.modes[mi] = (u(1) >= *threshold) as i64;
                    }
                    if rs.modes[mi] == 1 { u(0) } else { u(2) }
                }
                BlockKind::MultiportSwitch { inputs } => {
                    if upd.memoryless {
                        rs.modes[mi] = u(0).round().clamp(1.0, *inputs as f64) as i64;
                    }
                    u(rs.modes[mi].clamp(1, *inputs as i64) as usize)
                }
                BlockKind::Relay { on_point, off_point, on_value, off_value } => {
                    if upd.relay {
                        if rs.modes[mi] == 0 && u(0) >= *on_point {
                            rs.modes[mi] = 1;
                        } else if rs.modes[mi] == 1 && u(0) <= *off_point {
                            rs.modes[mi] = 0;
                        }
                    }
                    if rs.modes[mi] == 1 { *on_value } else { *off_value }
                }
                BlockKind::Relational { op } => {
                    if upd.memoryless {
                        rs.modes[mi] = op.eval(u(0), u(1)) as i64;
                    }
                    rs.modes[mi] as f64
                }
                BlockKind::Logic { op, .. } => {
                    if upd.memoryless {
                        rs.modes[mi] = op.eval((0..nin).map(|p| u(p) != 0.0)) as i64;
                    }
                    rs.modes[mi] as f64
                }
                BlockKind::Lookup1d { table, .. } => {
                    let ax = &self.axes[&i][0];
                    let xin = u(0);
                    if upd.memoryless {
                        rs.modes[mi] = ax.region(xin) as i64;
                    }
                    ax.at(rs.modes[mi] as usize, xin, table)
                }
                BlockKind::Lookup2d { table, .. } => {
                    let ax = &self.axes[&i];
                    let (xr, xc) = (u(0), u(1));
                    if upd.memoryless {
                        rs.modes[mi] = ax[0].region(xr) as i64;
                        rs.modes[mi + 1] = ax[1].region(xc) as i64;
                    }
                    crate::lookup::at2(&ax[0], &ax[1], rs.modes[mi] as usize, rs.modes[mi + 1] as usize, xr, xc, table)
                }
                BlockKind::Backlash { width, .. } => {
                    let h = 0.5 * width;
                    let clamp = |m: f64| if m < u(0) - h { u(0) - h } else if m > u(0) + h { u(0) + h } else { m };
                    if upd.relay {
                        rs.xd[od + k] = clamp(rs.xd[od + k]);
                    }
                    clamp(rs.xd[od + k])
                }
                BlockKind::Integrator { lower, upper, .. } => limit(x[o + k], *lower, *upper),
                BlockKind::TransportDelay { delay, initial } => history_delay(&rs.delay_hist[&i][k], t - delay, initial.get(k), rs.delay_dt),
                BlockKind::VariableDelay { max_delay, initial } => {
                    let d = self.variable_delay(u(1), *max_delay);
                    history_delay(&rs.delay_hist[&i][k], t - d, initial.get(k), rs.delay_dt)
                }
                BlockKind::Derivative { .. } => {
                    let j = od + 3 * k;
                    let (u0, t0, d0) = (rs.xd[j], rs.xd[j + 1], rs.xd[j + 2]);
                    if t0.is_nan() {
                        0.0
                    } else if t > t0 {
                        (u(0) - u0) / (t - t0)
                    } else {
                        d0
                    }
                }
                BlockKind::Pid { kp, ki, kd, n } => {
                    let e = u(0);
                    kp * e + ki * x[o + k] + kd * n * (e - x[o + w + k])
                }
                BlockKind::UnitDelay { .. }
                | BlockKind::DiscreteIntegrator { .. }
                | BlockKind::Zoh { .. }
                | BlockKind::RateLimiter { .. }
                | BlockKind::RandomNumber { .. } => {
                    if rs.hit[i] {
                        rs.held[at] = match &b.kind {
                            BlockKind::Zoh { .. } => u(0),
                            BlockKind::RandomNumber { distribution, mean, variance, min, max, seed, .. } => {
                                let n = ((t - self.sample_offset[i]) / self.sample_time[i].unwrap_or(1.0)).round() as u64;
                                random_value(*distribution, *mean, *variance, *min, *max, *seed, n)
                            }
                            BlockKind::RateLimiter { rising, falling, .. } => {
                                let prev = rs.xd[od + k];
                                let (lo, hi) = crate::rate::step_bounds(*rising, *falling, self.sample_time[i].unwrap_or(0.0));
                                rate_limit(prev, u(0), lo, hi)
                            }
                            _ => rs.xd[od + k],
                        };
                    }
                    rs.held[at]
                }
                _ => unreachable!("{} handled above", b.kind.type_name()),
            };
            y[at] = v;
        }
    }

    /// The delay of a variable delay block for the value `d` of its delay input: held
    /// between 0 (one step `dt` for fixed-step solvers, which know the input only at steps)
    /// and `max_delay`.
    pub fn variable_delay(&self, d: f64, max_delay: f64) -> f64 {
        let lo = if self.model.solver.is_fixed_step() { self.model.dt } else { 0.0 };
        crate::timing::variable_delay(d, lo.min(max_delay), max_delay)
    }

    /// Remember the inputs of the transport and variable delays, and of the derivative
    /// blocks, at a major time point t.
    pub fn record_delays(&self, t: f64, y: &[f64], rs: &mut RunState) {
        self.record_derivatives(t, y, rs, false);
        self.record_histories(t, y, rs);
    }

    /// Remember the inputs of the derivative blocks that run now (in a conditional
    /// subsystem: the input when it last ran); with `triggered`, only those in triggered
    /// subsystems (the adaptive solvers' events, where they run).
    pub fn record_derivatives(&self, t: f64, y: &[f64], rs: &mut RunState, triggered: bool) {
        for (i, b) in self.model.blocks.iter().enumerate() {
            if triggered && self.trigger_of(i).is_none() {
                continue;
            }
            if let (BlockKind::Derivative { .. }, true) = (&b.kind, self.runs(i, y)) {
                let od = self.dstate_offset[i];
                for k in 0..self.width(i) {
                    let (u, j) = (y[self.in_idx(i, 0, k)], od + 3 * k);
                    let (u0, t0) = (rs.xd[j], rs.xd[j + 1]);
                    if !t0.is_nan() && t > t0 {
                        rs.xd[j + 2] = (u - u0) / (t - t0);
                    }
                    rs.xd[j] = u;
                    rs.xd[j + 1] = t;
                }
            }
        }
    }

    fn record_histories(&self, t: f64, y: &[f64], rs: &mut RunState) {
        for (&i, hist) in rs.delay_hist.iter_mut() {
            let delay = match self.model.blocks[i].kind {
                BlockKind::TransportDelay { delay, .. } => delay,
                BlockKind::VariableDelay { max_delay, .. } => max_delay,
                _ => continue,
            };
            for (k, h) in hist.iter_mut().enumerate() {
                let u = y[self.in_idx(i, 0, k)];
                match h.back_mut() {
                    // the same time again (after an event): keep the newest value
                    Some(last) if last.0 >= t => *last = (t, u),
                    _ => h.push_back((t, u)),
                }
                // keep one point at or before the oldest time still needed
                while h.len() > 2 && h[1].0 <= t - delay - 1e-12 * delay {
                    h.pop_front();
                }
            }
        }
    }

    /// Whether the model has transport delays, and the shortest.
    /// The largest step that still takes 8 steps per period of every sine source (adaptive
    /// solvers, so that no crossing fed by the source is stepped over).
    pub fn source_step_cap(&self) -> Option<f64> {
        self.model
            .blocks
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Sine { frequency, amplitude, .. } if frequency != 0.0 && amplitude != 0.0 && frequency.is_finite() => Some(1.0 / (8.0 * frequency.abs())),
                _ => None,
            })
            .reduce(f64::min)
    }

    pub fn min_delay(&self) -> Option<f64> {
        self.model
            .blocks
            .iter()
            .filter_map(|b| if let BlockKind::TransportDelay { delay, .. } = b.kind { Some(delay) } else { None })
            .reduce(f64::min)
    }

    /// Continuous state derivatives given outputs y.
    pub fn derivatives(&self, x: &[f64], y: &[f64], rs: &RunState, dx: &mut [f64]) {
        // only blocks with states write any (each its own)
        for i in (0..self.model.blocks.len()).filter(|&i| self.block_states(i) > 0) {
            self.block_derivatives(i, x, y, rs, dx);
        }
    }

    /// The derivatives of block i's continuous states (its part of dx).
    pub fn block_derivatives(&self, i: usize, x: &[f64], y: &[f64], rs: &RunState, dx: &mut [f64]) {
        let b = &self.model.blocks[i];
        let o = self.state_offset[i];
        if !self.integrates(i, y, rs) {
            // a disabled subsystem holds its states
            let n = self.block_states(i);
            dx[o..o + n].fill(0.0);
            return;
        }
        match &b.kind {
            BlockKind::Integrator { lower, upper, .. } => {
                for k in 0..self.width(i) {
                    let (u, xk) = (y[self.in_idx(i, 0, k)], x[o + k]);
                    // at a limit, the state stops while the input pushes it further out
                    let held = (upper.is_some_and(|h| xk >= h) && u > 0.0) || (lower.is_some_and(|l| xk <= l) && u < 0.0);
                    dx[o + k] = if held { 0.0 } else { u };
                }
            }
            BlockKind::Pid { n, .. } => {
                let w = self.width(i);
                for k in 0..w {
                    let e = y[self.in_idx(i, 0, k)];
                    dx[o + k] = e;
                    dx[o + w + k] = n * (e - x[o + w + k]);
                }
            }
            BlockKind::PhysicalNetwork(n) => {
                let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let ns = n.n_states();
                let mo = self.mode_offset[i];
                n.derivatives_at(&u, &x[o..o + ns], &rs.modes[mo..mo + n.n_modes()], &mut dx[o..o + ns]);
            }
            BlockKind::Fmu { .. } => {
                let n = self.block_states(i);
                if n == 0 {
                    return;
                }
                // the time and states are those of the outputs just evaluated; the inputs
                // may have been evaluated after the FMU's outputs
                let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                let r = rs.rt.as_ref().ok_or_else(|| "the FMU is not available".to_string()).and_then(|rt| {
                    let mut rt = rt.borrow_mut();
                    let inst = rt.fmus.get_mut(&i).ok_or("the FMU is not available")?;
                    inst.set_point(inst.time, &x[o..o + n], &u)?;
                    inst.derivatives()
                });
                match r {
                    Ok(d) => dx[o..o + n].copy_from_slice(&d),
                    Err(_) => dx[o..o + n].fill(f64::NAN),
                }
            }
            BlockKind::TransferFn { .. } | BlockKind::StateSpace { .. } | BlockKind::Heat1d { .. } => {
                let s = &self.ss[&i];
                for r in 0..s.n() {
                    dx[o + r] = s.a[r].iter().enumerate().map(|(j, a)| a * x[o + j]).sum::<f64>()
                        + s.b[r].iter().enumerate().map(|(q, b)| b * y[self.ss_in(i, q)]).sum::<f64>();
                }
            }
            _ => {}
        }
    }

    /// Update the discrete states of the blocks with a sample hit, then clear the hits.
    pub fn discrete_update(&self, y: &[f64], rs: &mut RunState) {
        for (i, b) in self.model.blocks.iter().enumerate() {
            if !rs.hit[i] {
                continue;
            }
            rs.hit[i] = false;
            // input events located while the subsystem did not run are gone
            rs.chart_fired.remove(&i);
            if !self.runs(i, y) {
                continue;
            }
            let od = self.dstate_offset[i];
            // commit the pending state of script blocks and charts
            let pending = match &b.kind {
                BlockKind::Script { state, .. } => state.values().map(|v| v.len()).sum(),
                BlockKind::Chart { .. } => self.charts[&i].size(),
                _ => 0,
            };
            if pending > 0 {
                rs.xd.copy_within(od + pending..od + 2 * pending, od);
            }
            if matches!(b.kind, BlockKind::Fmu { .. }) {
                // the inputs of the co-simulation's next step
                let u: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                if let Some(rt) = rs.rt.clone() {
                    if let Some(inst) = rt.borrow_mut().fmus.get_mut(&i) {
                        if let Err(e) = inst.set_inputs(&u) {
                            rs.error.get_or_insert_with(|| format!("{}: {e}", b.id));
                        }
                    }
                }
                continue;
            }
            if matches!(b.kind, BlockKind::Script { .. } | BlockKind::Chart { .. } | BlockKind::RandomNumber { .. }) {
                continue;
            }
            for k in 0..self.width(i) {
                let u = y[self.in_idx(i, 0, k)];
                match &b.kind {
                    BlockKind::UnitDelay { .. } => rs.xd[od + k] = u,
                    BlockKind::DiscreteIntegrator { k: g, .. } => rs.xd[od + k] += g * self.sample_time[i].unwrap_or(0.0) * u,
                    BlockKind::RateLimiter { .. } => rs.xd[od + k] = rs.held[self.out_idx(i, k)],
                    BlockKind::DiscreteTf { .. } => {
                        let s = &self.ss[&i];
                        let n = s.n();
                        let next: Vec<f64> =
                            (0..n).map(|r| s.a[r].iter().enumerate().map(|(j, a)| a * rs.xd[od + j]).sum::<f64>() + s.b[r][0] * u).collect();
                        rs.xd[od..od + n].copy_from_slice(&next);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Values of the zero-crossing functions for outputs y.
    pub fn zc_values(&self, t: f64, x: &[f64], y: &[f64], rs: &RunState, g: &mut Vec<f64>) {
        g.clear();
        // the crossing functions of the network last asked for
        let mut net: Option<(usize, Vec<f64>)> = None;
        let mut fmu: Option<(usize, Vec<f64>)> = None;
        for z in &self.zcs {
            let (i, k) = (z.block, z.k);
            let u = |p: usize| y[self.in_idx(i, p, k)];
            let mi = self.mode_offset[i] + k * self.modes_per_elem[i];
            let bound = |lo: Option<f64>, hi: Option<f64>, x: f64, upper: bool| match (upper, lo, hi) {
                (false, Some(b), _) | (true, _, Some(b)) => x - b,
                // no bound on this side: never crosses
                (false, None, _) => 1.0,
                (true, _, None) => -1.0,
            };
            g.push(match (z.kind, &self.model.blocks[i].kind) {
                (ZcKind::Lower, BlockKind::Saturation { lower, .. }) => u(0) - lower,
                (ZcKind::Upper, BlockKind::Saturation { upper, .. }) => u(0) - upper,
                (ZcKind::Lower, BlockKind::DeadZone { start, .. }) => u(0) - start,
                (ZcKind::Upper, BlockKind::DeadZone { end, .. }) => u(0) - end,
                (ZcKind::Input, _) => u(0),
                (ZcKind::Control, BlockKind::Switch { threshold }) => u(1) - threshold,
                (ZcKind::Relay, BlockKind::Relay { on_point, off_point, .. }) => {
                    if rs.modes[mi] == 1 { u(0) - off_point } else { u(0) - on_point }
                }
                (ZcKind::Time(time), _) => t - time,
                (ZcKind::Pulse, BlockKind::Pulse { period, duty, delay, .. }) => t - pulse_edge_time(rs.modes[mi], *period, *duty, *delay),
                (ZcKind::Reset(_), _) => u(1),
                (ZcKind::SegLo(_) | ZcKind::SegHi(_), BlockKind::Quantizer { interval }) => {
                    let m = rs.modes[mi] as f64;
                    let upper = matches!(z.kind, ZcKind::SegHi(_));
                    u(0) - interval * (m + if upper { 0.5 } else { -0.5 })
                }
                (ZcKind::SegLo(_) | ZcKind::SegHi(_), BlockKind::FromWorkspace { .. } | BlockKind::FromFile { .. }) => {
                    let (lo, hi) = self.axes[&i][0].region_bounds(rs.modes[mi] as usize);
                    bound(lo, hi, t, matches!(z.kind, ZcKind::SegHi(_)))
                }
                (ZcKind::SegLo(d) | ZcKind::SegHi(d), _) => {
                    let d = d as usize;
                    let (lo, hi) = self.axes[&i][d].region_bounds(rs.modes[mi + d] as usize);
                    bound(lo, hi, u(d), matches!(z.kind, ZcKind::SegHi(_)))
                }
                (ZcKind::Compare, _) => u(0) - u(1),
                (ZcKind::LogicIn(p), _) => u(p),
                (ZcKind::Chart(n, _), _) => self.chart_trigger(i, n, t, y, rs),
                (ZcKind::Enable, _) => u(0),
                (ZcKind::Trigger(_), BlockKind::Condition { control, .. }) => u(control.has_enable() as usize),
                (ZcKind::IfCmp(n), _) => self.if_exprs[&i].1[n].eval(&|p| y[self.in_idx(i, p, 0)]),
                (ZcKind::CaseBound(b), _) => u(0) - b,
                (ZcKind::Network(r), BlockKind::PhysicalNetwork(n)) => {
                    if net.as_ref().is_none_or(|(b, _)| *b != i) {
                        let uu: Vec<f64> = (0..self.inputs[i].len()).map(|p| y[self.in_idx(i, p, 0)]).collect();
                        let (o, mo) = (self.state_offset[i], self.mode_offset[i]);
                        net = Some((i, n.crossings(&uu, &x[o..o + n.n_states()], &rs.modes[mo..mo + n.n_modes()])));
                    }
                    net.as_ref().unwrap().1[r]
                }
                (ZcKind::Fmu(r), _) => {
                    if fmu.as_ref().is_none_or(|(b, _)| *b != i) {
                        let g = rs.rt.as_ref().and_then(|rt| rt.borrow_mut().fmus.get_mut(&i).and_then(|inst| inst.crossing_values(t).ok()));
                        fmu = Some((i, g.unwrap_or_default()));
                    }
                    let g = &fmu.as_ref().unwrap().1;
                    // the time event is the last one
                    g.get(r.unwrap_or(g.len().wrapping_sub(1))).copied().unwrap_or(-1.0)
                }
                _ => unreachable!(),
            });
        }
    }

    /// Has a `count` input event of chart i changed since its last execution?
    pub fn chart_event_arrived(&self, i: usize, evs: &[f64], rs: &RunState) -> bool {
        let info = &self.charts[&i];
        let od = self.dstate_offset[i];
        info.in_events.iter().enumerate().any(|(j, &e)| {
            let prev = rs.xd[od + info.off_prev(j)];
            info.events[e].trigger == crate::model::ChartTrigger::Count && !prev.is_nan() && evs[j] != prev
        })
    }

    /// Value of trigger n of the exact chart i (from its committed state).
    fn chart_trigger(&self, i: usize, n: usize, t: f64, y: &[f64], rs: &RunState) -> f64 {
        let info = &self.charts[&i];
        let od = self.dstate_offset[i];
        let st = &rs.xd[od..od + info.size()];
        let ni = info.inputs.len();
        let ins: Vec<f64> = (0..ni).flat_map(|p| (0..info.in_w[p]).map(move |k| (p, k))).map(|(p, k)| y[self.in_idx(i, p, k)]).collect();
        let evs: Vec<f64> = (0..info.in_events.len()).map(|p| y[self.in_idx(i, ni + p, 0)]).collect();
        match &rs.rt {
            Some(rt) => match rt.try_borrow_mut() {
                Ok(mut rt) => {
                    let Runtime { host, charts, .. } = &mut *rt;
                    info.trigger_value(n, &charts[&i], host, st, &ins, &evs, t)
                }
                Err(_) => -1.0,
            },
            None => -1.0,
        }
    }

    /// Exact charts whose triggers fired between `g0` and `g` get a sample hit now, with the
    /// input events that fired. Returns whether any did.
    pub fn fire_chart_triggers(&self, g0: &[f64], g: &[f64], rs: &mut RunState) -> bool {
        let mut any = false;
        for (j, z) in self.zcs.iter().enumerate() {
            if let ZcKind::Chart(n, _) = z.kind {
                if z.kind.fired(g0[j], g[j]) {
                    rs.hit[z.block] = true;
                    any = true;
                    if let crate::chart::Trigger::Event { port, .. } = self.charts[&z.block].triggers[n] {
                        let f = rs.chart_fired.entry(z.block).or_insert_with(|| vec![false; self.charts[&z.block].in_events.len()]);
                        f[port] = true;
                    }
                }
            }
        }
        any
    }

    /// Hold the states of limited integrators within their limits (a step can overshoot
    /// them). Returns whether any state changed.
    pub fn clamp_states(&self, x: &mut [f64]) -> bool {
        let mut changed = false;
        for (i, b) in self.model.blocks.iter().enumerate() {
            if let BlockKind::Integrator { lower, upper, .. } = b.kind {
                if lower.is_none() && upper.is_none() {
                    continue;
                }
                let o = self.state_offset[i];
                for v in &mut x[o..o + self.width(i)] {
                    let l = limit(*v, lower, upper);
                    if l != *v {
                        *v = l;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// The recorded signals: per recorded block, its id and its (name, position in `y`) pairs.
    pub fn recorded(&self) -> Vec<(String, Vec<(String, usize)>)> {
        let blocks = &self.model.blocks;
        let named = |base: &str, s: usize| -> Vec<(String, usize)> {
            let w = self.sig_w[s];
            if let Some(bus) = &self.bus[s] {
                // bus elements by name: `id.a`, `id.b.c`
                let mut names = Vec::new();
                bus_leaves(bus, base, &mut names);
                return names.into_iter().enumerate().map(|(k, n)| (n, self.sig_off[s] + k)).collect();
            }
            (0..w).map(|k| (if w == 1 { base.to_string() } else { format!("{base}[{}]", k + 1) }, self.sig_off[s] + k)).collect()
        };
        let sinks: Vec<_> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                matches!(
                    b.kind,
                    BlockKind::Scope
                        | BlockKind::XyScope
                        | BlockKind::ToWorkspace { .. }
                        | BlockKind::ToFile { .. }
                        | BlockKind::Display { .. }
                        | BlockKind::Led { .. }
                        | BlockKind::Outport
                )
            })
            .map(|(i, b)| match b.kind {
                BlockKind::XyScope => {
                    let mut v = named(&format!("{}:x", b.id), self.inputs[i][0]);
                    v.extend(named(&format!("{}:y", b.id), self.inputs[i][1]));
                    (b.id.clone(), v)
                }
                _ => (b.id.clone(), named(&b.id, self.inputs[i][0])),
            })
            .collect();
        if !sinks.is_empty() {
            return sinks;
        }
        blocks
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.outs[*i].is_empty())
            .map(|(i, b)| {
                let several = self.outs[i].len() > 1;
                let sig = self.outs[i]
                    .iter()
                    .enumerate()
                    .flat_map(|(p, &s)| named(&if several { format!("{}:{}", b.id, p + 1) } else { b.id.clone() }, s))
                    .collect();
                (b.id.clone(), sig)
            })
            .collect()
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
                Some(ts) => crate::timing::step_divisor(*ts, dt).ok_or_else(|| {
                    format!("{}: sample time {ts} must be a whole multiple of the step dt = {dt} for fixed-step solvers and code generation", self.model.blocks[i].id)
                }),
            })
            .collect()
    }

    /// For fixed-step execution: each discrete block's sample-time offset as a whole number of
    /// base steps `dt` (0 for other blocks).
    pub fn step_offsets(&self) -> Result<Vec<u64>, String> {
        let dt = self.model.dt;
        self.sample_offset
            .iter()
            .enumerate()
            .map(|(i, &off)| {
                crate::timing::step_offset(off, dt).ok_or_else(|| {
                    format!("{}: sample-time offset {off} must be a whole multiple of the step dt = {dt} for fixed-step solvers and code generation", self.model.blocks[i].id)
                })
            })
            .collect()
    }
}

/// `v` held within the optional limits.
pub fn limit(v: f64, lower: Option<f64>, upper: Option<f64>) -> f64 {
    let v = match upper {
        Some(h) if v > h => h,
        _ => v,
    };
    match lower {
        Some(l) if v < l => l,
        _ => v,
    }
}

/// Mixes the bits of z (SplitMix64); the generated C code uses the same function.
pub fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Sample `n` of a `random_number` block: a uniform number in (0, 1) from the seed and the
/// sample number, turned into the distribution (Box–Muller for the normal one).
pub fn random_value(dist: crate::model::Distribution, mean: f64, variance: f64, min: f64, max: f64, seed: f64, n: u64) -> f64 {
    let s = mix64(seed.round() as i64 as u64);
    let unif = |j: u64| ((mix64(s ^ (2 * n + j)) >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
    match dist {
        crate::model::Distribution::Uniform => min + (max - min) * unif(0),
        crate::model::Distribution::Normal => {
            mean + variance.sqrt() * (-2.0 * unif(0).ln()).sqrt() * (2.0 * std::f64::consts::PI * unif(1)).cos()
        }
    }
}

/// The signals of a signal builder, one row each.
fn signal_rows(values: &crate::model::MatParam) -> Vec<Vec<f64>> {
    values.rows(false)
}

/// Turn signal builders into `from_workspace` blocks. A time written twice (a jump) moves
/// the first of the two points a little earlier, as the data times must increase.
fn lower_signal_builders(blocks: &mut [crate::model::Block]) -> Result<(), String> {
    for b in blocks.iter_mut() {
        let BlockKind::SignalBuilder { time, values, interp, extrap } = &b.kind else { continue };
        let rows = signal_rows(values);
        let n = time.len();
        if n == 0 || rows.iter().any(|r| r.len() != n) {
            return Err(format!("{}: give one value per time point ({n}) in every signal", b.id));
        }
        let mut t = time.clone();
        for j in (1..n).rev() {
            if t[j] == t[j - 1] {
                t[j - 1] = t[j] - 1e-9 * t[j].abs().max(1.0);
            }
        }
        if t.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!("{}: the times must increase (write a time twice for a jump)", b.id));
        }
        let data = (0..n).map(|j| std::iter::once(t[j]).chain(rows.iter().map(|r| r[j])).collect()).collect();
        let (interp, extrap) = (*interp, *extrap);
        b.kind = BlockKind::FromWorkspace { data, interp, extrap };
    }
    Ok(())
}

/// Parameter checks of the random number, integrator limits, derivative and variable delay.
fn check_new_blocks(model: &Model) -> Result<(), String> {
    for b in &model.blocks {
        let id = &b.id;
        // port counts: at least 1, and not absurdly many
        let count = match &b.kind {
            BlockKind::MinMax { inputs, .. } | BlockKind::Mux { inputs } | BlockKind::MultiportSwitch { inputs } => Some(("inputs", *inputs)),
            BlockKind::Logic { inputs, .. } | BlockKind::Merge { inputs, .. } | BlockKind::BusCreator { inputs, .. } => Some(("inputs", *inputs)),
            BlockKind::If { inputs, .. } => Some(("inputs", *inputs)),
            BlockKind::Demux { outputs } => Some(("outputs", *outputs)),
            _ => None,
        };
        if let Some((what, n)) = count {
            if !(1..=10_000).contains(&n) {
                return Err(format!("{id}: the number of {what} must be between 1 and 10000, not {n}"));
            }
        }
        match &b.kind {
            BlockKind::Pulse { period, delay, .. } if *period > 0.0 && (model.t_end - delay.min(0.0)) / period > 1e12 => {
                return Err(format!("{id}: the period {period:e} is too short for t_end = {} (more than 10^12 pulses)", model.t_end));
            }
            BlockKind::Pulse { delay, .. } if !delay.is_finite() => {
                return Err(format!("{id}: the delay must be a finite number"));
            }
            BlockKind::RandomNumber { variance, min, max, .. } => {
                if !(*variance >= 0.0 && variance.is_finite()) {
                    return Err(format!("{id}: the variance must be >= 0"));
                }
                if min.is_nan() || max.is_nan() || min > max {
                    return Err(format!("{id}: min must not be above max"));
                }
            }
            BlockKind::Integrator { lower: Some(l), upper: Some(h), .. } if l > h => {
                return Err(format!("{id}: the lower limit is above the upper limit"));
            }
            BlockKind::Derivative { c: Some(c) } if !(*c > 0.0 && c.is_finite()) => {
                return Err(format!("{id}: c must be > 0"));
            }
            BlockKind::VariableDelay { max_delay, .. } if !(*max_delay > 0.0 && max_delay.is_finite()) => {
                return Err(format!("{id}: the maximum delay must be > 0"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// A delay's value at time `s` from its history, with the C's arithmetic on a fixed-step
/// run (`dt`): [`crate::timing::read_history`].
pub fn history_delay(h: &VecDeque<(f64, f64)>, s: f64, initial: f64, dt: Option<f64>) -> f64 {
    crate::timing::read_history(h, s, initial, dt)
}

/// The value of a recorded signal at time s (linear interpolation; `initial` before the
/// first point, the last value after it): [`crate::timing::read_history`] searching the times.
pub fn delayed(h: &VecDeque<(f64, f64)>, s: f64, initial: f64) -> f64 {
    crate::timing::read_history(h, s, initial, None)
}

fn minmax(f: MinMaxFn, a: f64, b: f64) -> f64 {
    match f {
        MinMaxFn::Min => if b < a { b } else { a },
        MinMaxFn::Max => if b > a { b } else { a },
    }
}

pub use crate::rate::rate_limit;

/// Width of every signal. Propagates from sources through element-wise blocks; in a loop
/// whose width cannot be decided, an integrator or delay without a vector `x0` is scalar.
#[allow(clippy::type_complexity)]
fn infer_widths(
    model: &Model,
    inputs: &[Vec<usize>],
    outs: &[Vec<usize>],
    nsig: usize,
    ss: &HashMap<usize, Ss>,
    types: &HashMap<String, Arc<Bus>>,
) -> Result<(Vec<usize>, Vec<Option<Arc<Bus>>>), String> {
    let mut w: Vec<Option<usize>> = vec![None; nsig];
    let mut bus: Vec<Option<Arc<Bus>>> = vec![None; nsig];
    let nb = model.blocks.len();
    let mut done = vec![false; nb];
    // the name of a signal in a bus: its source block's id (and port)
    let mut sig_name = vec![String::new(); nsig];
    for (i, b) in model.blocks.iter().enumerate() {
        let base = b.id.rsplit(crate::model::PATH_SEP).next().unwrap_or(&b.id);
        for (p, &s) in outs[i].iter().enumerate() {
            sig_name[s] = if outs[i].len() > 1 { format!("{base}_{}", p + 1) } else { base.to_string() };
        }
    }
    loop {
        let mut progress = false;
        for i in 0..nb {
            if done[i] {
                continue;
            }
            let inw: Vec<Option<usize>> = inputs[i].iter().map(|&s| w[s]).collect();
            let inb: Vec<Option<Arc<Bus>>> = inputs[i].iter().map(|&s| bus[s].clone()).collect();
            if let Some(ws) = out_widths(&model.blocks[i], ss.get(&i), &inw, &inb, false)? {
                let ob = out_buses(&model.blocks[i], &inputs[i], &inw, &inb, &ws, &sig_name, types)?;
                for (p, &s) in outs[i].iter().enumerate() {
                    w[s] = Some(ws[p]);
                    bus[s] = ob[p].clone();
                }
                done[i] = true;
                progress = true;
            }
        }
        if done.iter().all(|d| *d) {
            break;
        }
        if !progress {
            // break a loop at its first state block
            let i = (0..nb)
                .find(|&i| {
                    !done[i]
                        && matches!(
                            model.blocks[i].kind,
                            BlockKind::Integrator { .. }
                                | BlockKind::UnitDelay { .. }
                                | BlockKind::DiscreteIntegrator { .. }
                                | BlockKind::Pid { .. }
                                | BlockKind::TransportDelay { .. }
                                | BlockKind::VariableDelay { .. }
                        )
                })
                .or_else(|| (0..nb).find(|&i| !done[i]))
                .unwrap();
            let inw: Vec<Option<usize>> = inputs[i].iter().map(|&s| w[s]).collect();
            let inb: Vec<Option<Arc<Bus>>> = inputs[i].iter().map(|&s| bus[s].clone()).collect();
            let ws = out_widths(&model.blocks[i], ss.get(&i), &inw, &inb, true)?.unwrap_or_else(|| vec![1; outs[i].len()]);
            for (p, &s) in outs[i].iter().enumerate() {
                w[s] = Some(ws[p]);
            }
            done[i] = true;
        }
    }
    let w: Vec<usize> = w.into_iter().map(|v| v.unwrap_or(1)).collect();
    // check every block against the final widths
    for (i, b) in model.blocks.iter().enumerate() {
        let inw: Vec<Option<usize>> = inputs[i].iter().map(|&s| Some(w[s])).collect();
        let inb: Vec<Option<Arc<Bus>>> = inputs[i].iter().map(|&s| bus[s].clone()).collect();
        let ws = out_widths(b, ss.get(&i), &inw, &inb, true)?.unwrap_or_default();
        let have: Vec<usize> = outs[i].iter().map(|&s| w[s]).collect();
        if ws != have {
            return Err(format!(
                "{}: its inputs give an output of width {} but it feeds back a signal of width {} — give one integrator or delay in the loop a vector x0 of the right length",
                b.id,
                ws.first().copied().unwrap_or(0),
                have.first().copied().unwrap_or(0)
            ));
        }
    }
    Ok((w, bus))
}

/// The bus structure of each output of a block, for its input widths and buses.
fn out_buses(
    b: &crate::model::Block,
    ins: &[usize],
    inw: &[Option<usize>],
    inb: &[Option<Arc<Bus>>],
    ws: &[usize],
    sig_name: &[String],
    types: &HashMap<String, Arc<Bus>>,
) -> Result<Vec<Option<Arc<Bus>>>, String> {
    let shown = b.id.replace(crate::model::PATH_SEP, "/");
    // a bus passes through these blocks unchanged (from input `p`)
    let through = |p: usize| -> Vec<Option<Arc<Bus>>> {
        match (inb.get(p), inw.get(p)) {
            (Some(Some(bb)), Some(Some(iw))) if ws.first() == Some(iw) => vec![Some(bb.clone())],
            _ => vec![None; ws.len()],
        }
    };
    Ok(match &b.kind {
        BlockKind::BusCreator { names, nonvirtual, .. } if b.bus_type.is_some() => {
            let t = b.bus_type.as_deref().unwrap_or_default();
            let ty = bus_type_of(types, &shown, t)?;
            if ins.len() != ty.len() {
                return Err(format!("{shown}: bus type {t} has {} element(s), so the bus creator needs {} input(s), not {}", ty.len(), ty.len(), ins.len()));
            }
            for (p, e) in ty.iter().enumerate() {
                if let Some(n) = names.get(p).map(|n| n.trim()).filter(|n| !n.is_empty() && *n != e.name) {
                    return Err(format!("{shown}: input {} is named `{n}`, but element {} of bus type {t} is `{}`", p + 1, p + 1, e.name));
                }
                match (&e.bus, &inb[p]) {
                    (Some(sub), Some(ib)) if ib.type_name == sub.type_name => {}
                    (Some(sub), got) => {
                        return Err(format!(
                            "{shown}: input {} (element `{}` of bus type {t}) must be a bus of type {}, but it is {}",
                            p + 1,
                            e.name,
                            sub.type_name.as_deref().unwrap_or("?"),
                            got.as_ref().map_or("a signal that is not a bus".into(), |g| g.describe())
                        ))
                    }
                    (None, Some(ib)) => return Err(format!("{shown}: input {} (element `{}` of bus type {t}) is a signal, but it gets {}", p + 1, e.name, ib.describe())),
                    (None, None) if inw[p] != Some(e.width) => {
                        return Err(format!("{shown}: input {} (element `{}` of bus type {t}) has width {}, not {}", p + 1, e.name, e.width, inw[p].unwrap_or(0)))
                    }
                    (None, None) => {}
                }
            }
            vec![Some(Arc::new(Bus { nonvirtual: *nonvirtual, ..(*ty).clone() }))]
        }
        BlockKind::BusCreator { nonvirtual: true, .. } => return Err(format!("{shown}: a nonvirtual bus needs a bus_type")),
        BlockKind::BusCreator { names, .. } => {
            let mut elems: Vec<BusElem> = Vec::new();
            for (p, &s) in ins.iter().enumerate() {
                let name = names.get(p).filter(|n| !n.trim().is_empty()).map(|n| n.trim().to_string()).unwrap_or_else(|| sig_name[s].clone());
                if !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.is_empty() {
                    return Err(format!("{}: `{name}` is not a valid bus element name (letters, digits, _)", b.id));
                }
                if elems.iter().any(|e| e.name == name) {
                    return Err(format!("{}: two bus elements are named `{name}` — give the inputs different names", b.id));
                }
                elems.push(BusElem { name, width: inw[p].unwrap_or(1), bus: inb[p].clone(), dtype: DataType::Double });
            }
            vec![Some(Arc::new(Bus { elems, type_name: None, nonvirtual: false }))]
        }
        // a typed top-level inport: a nonvirtual bus of its type
        BlockKind::Inport { .. } if b.bus_type.is_some() => {
            let ty = bus_type_of(types, &shown, b.bus_type.as_deref().unwrap_or_default())?;
            vec![Some(Arc::new(Bus { nonvirtual: true, ..(*ty).clone() }))]
        }
        // the inport or outport of a subsystem: its bus must be of its type
        BlockKind::Mux { inputs: 1 } if b.bus_type.is_some() => {
            let t = b.bus_type.as_deref().unwrap_or_default();
            bus_type_of(types, &shown, t)?;
            let got = inb.first().cloned().flatten();
            if got.as_ref().and_then(|g| g.type_name.as_deref()) != Some(t) {
                return Err(format!(
                    "{shown}: the port expects a bus of type {t}, but gets {}{}",
                    got.as_ref().map_or("a signal that is not a bus".into(), |g| g.describe()),
                    if got.as_ref().is_some_and(|g| g.type_name.is_none()) { format!(" (give its bus creator the bus_type {t})") } else { String::new() }
                ));
            }
            through(0)
        }
        BlockKind::BusSelector { select } => match &inb[0] {
            Some(bb) => select.iter().map(|p| bus_find(bb, p).map(|r| r.2)).collect::<Result<_, _>>().map_err(|e| format!("{}: {e}", b.id))?,
            None => vec![None; ws.len()],
        },
        BlockKind::Mux { inputs: 1 } | BlockKind::Merge { .. } | BlockKind::UnitDelay { .. } | BlockKind::Zoh { .. } | BlockKind::Switch { .. } | BlockKind::TransportDelay { .. } => {
            through(0)
        }
        BlockKind::MultiportSwitch { .. } => through(1),
        _ => vec![None; ws.len()],
    })
}

/// Output widths of a block for its input widths (None while they are not all known).
fn out_widths(b: &crate::model::Block, ss: Option<&Ss>, inw: &[Option<usize>], inb: &[Option<Arc<Bus>>], force: bool) -> Result<Option<Vec<usize>>, String> {
    let id = &b.id;
    let known: Option<Vec<usize>> = inw.iter().copied().collect();
    let bc = |extra: &[usize]| -> Result<Option<Vec<usize>>, String> {
        let Some(k) = &known else { return Ok(None) };
        let all: Vec<usize> = k.iter().chain(extra).copied().collect();
        match broadcast(&all) {
            Some(w) => Ok(Some(vec![w])),
            None => Err(format!(
                "{id}: input and parameter widths {} do not match (each must be 1 or the same length)",
                all.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
            )),
        }
    };
    // state blocks: the width also follows from a vector x0, or is forced scalar in a loop
    let stateful = |x0: usize| -> Result<Option<Vec<usize>>, String> {
        match &known {
            Some(k) => {
                let w = broadcast(&[k[0], x0]).ok_or_else(|| format!("{id}: x0 has {x0} elements but the input has width {}", k[0]))?;
                if k.len() > 1 && broadcast(&k[1..].iter().copied().chain([w]).collect::<Vec<_>>()) != Some(w) {
                    return Err(format!("{id}: the reset inputs must be scalar or as wide as the input ({w})"));
                }
                Ok(Some(vec![w]))
            }
            None if x0 > 1 || force => Ok(Some(vec![x0])),
            None => Ok(None),
        }
    };
    let scalar_in = |what: &str| -> Result<Option<Vec<usize>>, String> {
        match &known {
            Some(k) if k.iter().any(|&w| w != 1) => Err(format!("{id}: {what} has a scalar input (got width {})", k[0])),
            _ => Ok(Some(vec![1])),
        }
    };
    Ok(match &b.kind {
        BlockKind::Constant { value } | BlockKind::Inport { value } => {
            if value.is_empty() {
                return Err(format!("{id}: the value must not be empty"));
            }
            Some(vec![value.len()])
        }
        BlockKind::Step { .. } | BlockKind::Sine { .. } | BlockKind::Ramp { .. } | BlockKind::Pulse { .. } | BlockKind::RandomNumber { .. } => Some(vec![1]),
        BlockKind::SignalBuilder { values, .. } => Some(vec![signal_rows(values).len()]),
        BlockKind::FromWorkspace { data, .. } | BlockKind::FromFile { data, .. } => Some(vec![data.first().map_or(1, |r| r.len().max(2) - 1)]),
        BlockKind::Script { outputs, output_widths, .. } => {
            Some(if output_widths.is_empty() { vec![1; outputs.len()] } else { output_widths.clone() })
        }
        BlockKind::Fmu { .. } => {
            if let Some(k) = &known {
                if let Some(p) = k.iter().position(|&w| w != 1) {
                    return Err(format!("{id}: FMU inputs are scalar, but input {} has width {}", p + 1, k[p]));
                }
            }
            Some(vec![1; b.kind.n_outputs()])
        }
        BlockKind::Chart { inputs, sizes, .. } => {
            let want = |p: usize| inputs.get(p).and_then(|n| sizes.get(n)).copied().unwrap_or(1);
            if let Some(k) = &known {
                if let Some(p) = (0..k.len()).find(|&p| k[p] != 1 && k[p] != want(p)) {
                    let what = inputs.get(p).map_or_else(|| format!("input event {}", p + 1 - inputs.len()), |n| format!("input `{n}`"));
                    return Err(format!("{id}: {what} has {} element(s), but the chart takes {} (set its size in the chart's inputs)", k[p], want(p)));
                }
            }
            let info = crate::chart::ChartInfo::from_block(id, &b.kind)?;
            Some(info.port_widths())
        }
        BlockKind::TransferFn { .. } => scalar_in("a transfer function")?,
        BlockKind::Heat1d { .. } => {
            if let Some(k) = &known {
                if let Some(p) = k.iter().position(|&w| w != 1) {
                    return Err(format!("{id}: the inputs of a heat1d block are scalar, but input {} has width {}", p + 1, k[p]));
                }
            }
            Some(vec![ss.unwrap().p()])
        }
        BlockKind::PhysicalNetwork(_) | BlockKind::PhysicalTap { .. } => {
            if let Some(k) = &known {
                if let Some(p) = k.iter().position(|&w| w != 1) {
                    return Err(format!("{id}: the signal inputs of physical components are scalar, but input {} has width {}", p + 1, k[p]));
                }
            }
            Some(vec![1; b.kind.n_outputs()])
        }
        BlockKind::DiscreteTf { .. } => scalar_in("a discrete transfer function")?,
        BlockKind::StateSpace { .. } => {
            let s = ss.unwrap();
            if let Some(k) = &known {
                if k[0] != s.m() && !(k[0] == 1 && s.m() == 1) {
                    return Err(format!("{id}: B and D have {} input column(s) but the input has width {}", s.m(), k[0]));
                }
            }
            Some(vec![s.p()])
        }
        BlockKind::Scope
        | BlockKind::XyScope
        | BlockKind::Terminator
        | BlockKind::ToWorkspace { .. }
        | BlockKind::ToFile { .. }
        | BlockKind::Display { .. }
        | BlockKind::Led { .. }
        | BlockKind::Outport => Some(vec![]),
        BlockKind::Subsystem { .. } => unreachable!("subsystems are flattened"),
        BlockKind::Condition { .. } => Some(vec![1]),
        BlockKind::If { .. } | BlockKind::SwitchCase { .. } => Some(vec![1; b.kind.n_outputs()]),
        BlockKind::Merge { y0, .. } => bc(&[y0.len()])?,
        BlockKind::BusSelector { select } => match (&known, inb.first()) {
            (Some(_), Some(Some(bb))) => Some(select.iter().map(|p| bus_find(bb, p).map(|r| r.1)).collect::<Result<_, _>>().map_err(|e| format!("{id}: {e}"))?),
            (Some(_), _) if force => return Err(format!("{id}: its input is not a bus — connect a bus creator (or a bus) to it")),
            _ => None,
        },
        BlockKind::Mux { .. } | BlockKind::BusCreator { .. } => known.map(|k| vec![k.iter().sum()]),
        BlockKind::Demux { outputs } => match &known {
            Some(k) if *outputs == 0 || k[0] % outputs != 0 => {
                return Err(format!("{id}: an input of width {} cannot be split into {outputs} equal parts", k[0]));
            }
            Some(k) => Some(vec![k[0] / outputs; *outputs]),
            None => None,
        },
        BlockKind::Sum { .. } | BlockKind::MinMax { .. } if inw.len() == 1 => known.map(|_| vec![1]),
        BlockKind::Gain { k } => bc(&[k.len()])?,
        BlockKind::Integrator { x0, .. } | BlockKind::UnitDelay { x0, .. } | BlockKind::DiscreteIntegrator { x0, .. } => stateful(x0.len())?,
        BlockKind::Backlash { x0, .. } => bc(&[x0.len()])?,
        BlockKind::TransportDelay { initial, .. } => stateful(initial.len())?,
        BlockKind::VariableDelay { initial, .. } => match &known {
            Some(k) if k[1] != 1 => return Err(format!("{id}: the delay input must be scalar (got width {})", k[1])),
            Some(k) => Some(vec![broadcast(&[k[0], initial.len()]).ok_or_else(|| format!("{id}: initial has {} elements but the input has width {}", initial.len(), k[0]))?]),
            None if initial.len() > 1 || force => Some(vec![initial.len()]),
            None => None,
        },
        BlockKind::Pid { .. } => stateful(1)?,
        _ => bc(&[])?,
    })
}

/// Simulation context: the compiled model plus everything that changes while it runs.
struct Sim<'a> {
    c: &'a Compiled,
    rs: RunState,
    y: Vec<f64>,
    /// Mode handling during solver stages.
    stage: Upd,
    /// Recorded signals: (name, position in `y`).
    rec: Vec<(String, usize)>,
    /// The positions in `y` of the recorded signals in the order of their names (the order of
    /// `out.signals`), when each name is one signal: a step then records without looking up
    /// names.
    rec_sorted: Option<Vec<usize>>,
    /// The outputs at the unperturbed point of a grouped Jacobian ([`Rhs::group_base`]).
    y0: Vec<f64>,
    out: SimResult,
    /// Called after every recorded point; returning false stops the simulation.
    observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>,
    stopped: bool,
}

impl Rhs for Sim<'_> {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]) {
        self.out.stats.rhs_evals += 1;
        self.c.outputs(t, x, &mut self.rs, self.stage, &mut self.y);
        self.c.derivatives(x, &self.y, &self.rs, dx);
    }
    fn groups(&self) -> Option<Arc<crate::ode::Groups>> {
        self.c.jac.as_ref().map(|p| p.groups.clone())
    }
    fn group_base(&mut self, t: f64, x: &[f64]) {
        self.out.stats.rhs_evals += 1;
        self.c.outputs(t, x, &mut self.rs, self.stage, &mut self.y);
        self.y0.clone_from(&self.y);
    }
    fn f_group(&mut self, t: f64, x: &[f64], g: usize, dx: &mut [f64]) {
        let Some(p) = self.c.jac.as_deref() else { return self.f(t, x, dx) };
        self.out.stats.rhs_evals += 1;
        self.y.copy_from_slice(&self.y0);
        for &i in &p.blocks[g] {
            self.c.block_outputs(i, t, x, &mut self.rs, self.stage, &mut self.y);
        }
        for &i in &p.derivs[g] {
            self.c.block_derivatives(i, x, &self.y, &self.rs, dx);
        }
    }
}

impl<'a> Sim<'a> {
    fn new(c: &'a Compiled, stage: Upd, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>) -> Sim<'a> {
        let groups = c.recorded();
        let rec: Vec<(String, usize)> = groups.iter().flat_map(|(_, v)| v.iter().cloned()).collect();
        let out = SimResult {
            t: Vec::new(),
            signals: rec.iter().map(|(n, _)| (n.clone(), Vec::new())).collect(),
            groups: groups.into_iter().map(|(id, v)| (id, v.into_iter().map(|(n, _)| n).collect())).collect(),
            events: Vec::new(),
            stats: SimStats::default(),
            charts: c
                .charts
                .iter()
                .map(|(&i, info)| {
                    let states = info.states.iter().map(|s| s.name.clone()).collect();
                    (c.model.blocks[i].id.clone(), ChartTrace { states, ..Default::default() })
                })
                .collect(),
        };
        let rec_sorted = (out.signals.len() == rec.len()).then(|| {
            let mut by_name: Vec<&(String, usize)> = rec.iter().collect();
            by_name.sort_by(|a, b| a.0.cmp(&b.0));
            by_name.into_iter().map(|r| r.1).collect()
        });
        Sim { c, rs: c.initial_run_state(), y: vec![0.0; c.ny], y0: Vec::new(), stage, rec, rec_sorted, out, observer, stopped: false }
    }

    fn eval(&mut self, t: f64, x: &[f64], upd: Upd) {
        self.c.outputs(t, x, &mut self.rs, upd, &mut self.y);
    }

    /// Record the current outputs `y` at time t.
    fn record(&mut self, t: f64) {
        self.out.t.push(t);
        match &self.rec_sorted {
            Some(pos) if pos.len() == self.out.signals.len() => {
                for (v, &at) in self.out.signals.values_mut().zip(pos) {
                    v.push(self.y[at]);
                }
            }
            _ => {
                for (name, at) in &self.rec {
                    self.out.signals.get_mut(name).unwrap().push(self.y[*at]);
                }
            }
        }
        for (&i, info) in &self.c.charts {
            let n = info.size();
            let od = self.c.dstate_offset[i] + if self.rs.hit[i] { n } else { 0 };
            let active = info.active_states(&self.rs.xd[od..od + n]);
            let tr = self.out.charts.get_mut(&self.c.model.blocks[i].id).unwrap();
            if tr.active.last() != Some(&active) {
                tr.t.push(t);
                tr.active.push(active);
            }
        }
        if let Some(f) = self.observer.as_mut() {
            if !f(&self.out) {
                self.stopped = true;
            }
        }
    }

    /// Why the simulation must end now: an error of user code, or the observer's stop.
    fn halted(&mut self) -> Option<String> {
        self.rs.error.take().or_else(|| self.stopped.then(|| STOPPED.to_string()))
    }

    fn zc(&mut self, t: f64, x: &[f64], g: &mut Vec<f64>) {
        self.eval(t, x, Upd::FROZEN);
        self.c.zc_values(t, x, &self.y, &self.rs, g);
    }
}

/// Simulate a model with its solver.
pub fn simulate(model: &Model) -> Result<SimResult, String> {
    run(&Compiled::new(model)?, None)
}

/// Simulate a model, calling `observer` with the results so far after every recorded point
/// (for live plots). The observer returns false to stop the simulation, which then ends
/// with the error [`STOPPED`].
pub fn simulate_observed(model: &Model, observer: &mut dyn FnMut(&SimResult) -> bool) -> Result<SimResult, String> {
    run(&Compiled::new(model)?, Some(observer))
}

/// Error message of a simulation stopped by its observer.
pub const STOPPED: &str = "simulation stopped";

fn run<'a>(c: &'a Compiled, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>) -> Result<SimResult, String> {
    run_full(c, observer).map(|r| r.0)
}

/// Simulate to the end and also return the final continuous state and run-time state.
pub fn simulate_final(c: &Compiled) -> Result<(SimResult, Vec<f64>, RunState), String> {
    run_full(c, None)
}

pub(crate) type Final = (SimResult, Vec<f64>, RunState);

fn run_full<'a>(c: &'a Compiled, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>) -> Result<Final, String> {
    let ot = &c.model.output_times;
    if !ot.is_empty() {
        if c.model.solver.is_fixed_step() {
            return Err("output_times needs a variable-step solver (dopri45, rosenbrock or rodas4)".into());
        }
        if ot.iter().any(|t| !t.is_finite() || *t < 0.0 || *t > c.model.t_end * (1.0 + 1e-12)) || ot.windows(2).any(|w| w[1] <= w[0]) {
            return Err("output_times must increase, from 0 to t_end".into());
        }
    }
    match c.model.solver {
        Solver::Euler | Solver::Rk4 | Solver::Ros2 => run_fixed(c, observer),
        Solver::Dopri45 | Solver::Rosenbrock | Solver::Rodas4 => run_adaptive(c, observer),
    }
}

/// The most steps of one simulation run (fixed-step and adaptive alike).
pub const MAX_STEPS: f64 = 50_000_000.0;

fn run_fixed<'a>(c: &'a Compiled, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>) -> Result<Final, String> {
    // (real-time runs, which keep only recent points, may go on longer)
    let n = c.model.t_end / c.model.dt;
    if n > MAX_STEPS {
        return Err(format!(
            "t_end / dt = {n:.3e} steps is more than the limit of {MAX_STEPS:.0}: choose a larger dt or a shorter t_end"
        ));
    }
    match run_fixed_from(c, observer, None, None)? {
        Segment::Done(f) => Ok(f),
        Segment::Paused(_) => Err(STOPPED.into()),
    }
}

/// Where a fixed-step run that its observer paused goes on: real-time runs pause to take
/// changed parameters (a model compiled again with the same layout) between two steps.
pub(crate) struct Carry {
    /// The next step.
    step: usize,
    x: Vec<f64>,
    rs: RunState,
    pub(crate) out: SimResult,
    gprev: Vec<f64>,
}

pub(crate) enum Segment {
    Done(Final),
    Paused(Carry),
}

/// Live inputs and outputs of a fixed-step run (see [`crate::live`]): `before` each step may
/// write the run's inport values, `after` it (once its point is recorded) reads its signals.
pub(crate) trait StepIo {
    fn before(&mut self, t: f64, rs: &mut RunState) -> Result<(), String>;
    fn after(&mut self, t: f64, y: &[f64]);
}

/// A fixed-step run from the start, or from where it paused. When the observer returns
/// false, the step whose point it saw is completed and the run pauses.
pub(crate) fn run_fixed_from<'a>(c: &'a Compiled, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>, carry: Option<Carry>, mut io: Option<&mut dyn StepIo>) -> Result<Segment, String> {
    let div = c.step_divisors()?;
    let doff = c.step_offsets()?;
    let nx = c.n_states;
    let dt = c.model.dt;
    let mut sim = Sim::new(c, Upd::MINOR, observer);
    sim.rs.delay_dt = Some(dt);
    let mut x = c.initial_state();
    if carry.is_none() {
        c.init_networks(&mut sim.rs, &mut x);
    }
    // exact charts: their trigger values after the previous step
    let exact = c.zcs.iter().any(|z| matches!(z.kind, ZcKind::Chart(..)));
    let mut gprev = vec![f64::NAN; c.zcs.len()];
    let mut gnow = Vec::new();
    let (mut k1, mut k2, mut k3, mut k4, mut xt) = (vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx], vec![0.0; nx]);
    let steps = c.n_steps();
    let mut first = 0;
    if let Some(k) = carry {
        (first, x, sim.rs, sim.out, gprev) = (k.step, k.x, k.rs, k.out, k.gprev);
        sim.rs.delay_dt = Some(dt);
    }
    for step in first..=steps {
        // the Stop button or Ctrl+C, when the simulation runs from code (`sim`)
        if numera_core::interrupt::requested() {
            return Err("Interrupted".into());
        }
        let t = step as f64 * dt;
        for (i, d) in div.iter().enumerate() {
            sim.rs.hit[i] = crate::timing::is_hit(step as u64, *d, doff[i]);
        }
        if let Some(io) = io.as_deref_mut() {
            io.before(t, &mut sim.rs)?;
        }
        sim.eval(t, &x, Upd::ALL);
        if c.major_resets(&sim.y, &mut sim.rs, &mut x) {
            sim.eval(t, &x, Upd::ALL);
        }
        if exact {
            c.zc_values(t, &x, &sim.y, &sim.rs, &mut gnow);
            if c.fire_chart_triggers(&gprev, &gnow, &mut sim.rs) {
                sim.eval(t, &x, Upd::ALL);
            }
        }
        c.record_delays(t, &sim.y, &mut sim.rs);
        sim.record(t);
        if let Some(e) = sim.rs.error.take() {
            return Err(e);
        }
        if let Some(io) = io.as_deref_mut() {
            io.after(t, &sim.y);
        }
        if step == steps {
            break;
        }
        c.commit_triggers(&sim.y, &mut sim.rs);
        c.discrete_update(&sim.y, &mut sim.rs);
        if exact {
            c.zc_values(t, &x, &sim.y, &sim.rs, &mut gprev);
        }
        sim.out.stats.steps += 1;
        // the first stage reuses the major-step evaluation of the outputs above
        sim.out.stats.rhs_evals += 1;
        match c.model.solver {
            Solver::Euler => {
                c.derivatives(&x, &sim.y, &sim.rs, &mut k1);
                for i in 0..nx {
                    x[i] += dt * k1[i];
                }
            }
            Solver::Ros2 if nx > 0 => {
                c.derivatives(&x, &sim.y, &sim.rs, &mut k1);
                sim.out.stats.jacobians += 1;
                x = ode::ros2_step(&mut sim, t, &x, &k1, dt).ok_or_else(|| format!("ros2: the step at t = {t} is singular (I − γ h J); try a smaller dt"))?;
            }
            Solver::Ros2 => {}
            _ => {
                c.derivatives(&x, &sim.y, &sim.rs, &mut k1);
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
        c.clamp_states(&mut x);
        if let Some(j) = x.iter().position(|v| !v.is_finite()) {
            return Err(c.not_finite(j, x[j], t + dt));
        }
        if sim.stopped {
            return Ok(Segment::Paused(Carry { step: step + 1, x, rs: sim.rs, out: sim.out, gprev }));
        }
    }
    if sim.stopped {
        return Ok(Segment::Paused(Carry { step: steps + 1, x, rs: sim.rs, out: sim.out, gprev }));
    }
    Ok(Segment::Done((sim.out, x, sim.rs)))
}

fn run_adaptive<'a>(c: &'a Compiled, observer: Option<&'a mut dyn FnMut(&SimResult) -> bool>) -> Result<Final, String> {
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
        None => (t_end / 50.0).max(f64::MIN_POSITIVE),
    };
    // A periodic source can make a crossing function change sign and back between two steps
    // when nothing else limits the step (a sine into a sign or relational block feeds
    // piecewise-constant derivatives, whose error estimate is 0): with zero crossings to
    // watch, take at least 8 steps per period of every sine source.
    let hmax = match c.source_step_cap() {
        Some(cap) if !c.zcs.is_empty() => hmax.min(cap),
        _ => hmax,
    };
    // without continuous states nothing limits the step size, so a zero crossing could be
    // stepped over: take output-interval steps
    let hmax = if c.n_states == 0 { hmax.min(dt) } else { hmax };
    // a delayed input must be known over a whole step
    let hmax = c.min_delay().map_or(hmax, |d| hmax.min(d));
    // the output times: every dt, or the given ones
    let given = &m.output_times;
    let grid = |k: u64| -> f64 {
        if given.is_empty() {
            k as f64 * dt
        } else {
            given.get(k as usize).copied().unwrap_or(f64::INFINITY)
        }
    };
    let gtol = if given.is_empty() {
        1e-9 * dt // grid matching tolerance
    } else {
        let gap = given.windows(2).map(|w| w[1] - w[0]).fold(given.first().copied().filter(|t| *t > 0.0).unwrap_or(f64::INFINITY), f64::min);
        1e-9 * gap.min(t_end)
    };

    // distinct sample rates and, per rate, the index of its next hit
    let mut rates: Vec<(f64, f64)> = Vec::new();
    let mut rate_of = vec![usize::MAX; m.blocks.len()];
    // blocks of triggered subsystems sample at the trigger events instead
    let mut by_trigger = vec![false; m.blocks.len()];
    for (g, b) in m.blocks.iter().enumerate() {
        if matches!(b.kind, BlockKind::Condition { control, .. } if control.has_trigger()) {
            for &j in &c.members[&g] {
                by_trigger[j] = true;
            }
        }
    }
    for (i, ts) in c.sample_time.iter().enumerate() {
        if by_trigger[i] {
            continue;
        }
        if let Some(ts) = ts {
            let off = c.sample_offset[i];
            let r = rates.iter().position(|(r, o)| (r - ts).abs() <= 1e-12 * ts && (o - off).abs() <= 1e-12 * ts).unwrap_or_else(|| {
                rates.push((*ts, off));
                rates.len() - 1
            });
            rate_of[i] = r;
        }
    }
    let mut rate_k = vec![0u64; rates.len()];

    let mut sim = Sim::new(c, Upd::FROZEN, observer);
    let mut x = c.initial_state();
    c.init_networks(&mut sim.rs, &mut x);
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
        // the Stop button or Ctrl+C, when the simulation runs from code (`sim`)
        if numera_core::interrupt::requested() {
            return Err("Interrupted".into());
        }
        // ---- major time point: sample hits and mode updates at t ----
        let mut any_hit = false;
        for (r, &(ts, off)) in rates.iter().enumerate() {
            if crate::timing::is_due(rate_k[r], ts, off, t) {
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
            if c.major_resets(&sim.y, &mut sim.rs, &mut x) {
                sim.eval(t, &x, Upd::ALL);
            }
            c.discrete_update(&sim.y, &mut sim.rs);
            c.commit_triggers(&sim.y, &mut sim.rs);
            sim.rs.executed = false;
        }
        match fsal.take() {
            Some(f) if !any_hit => f0 = f,
            _ => sim.f(t, &x, &mut f0),
        }
        c.record_delays(t, &sim.y, &mut sim.rs);
        sim.zc(t, &x, &mut g0);
        if first {
            h = ode::initial_step(&x, &f0, rtol, atol).min(hmax).min(dt);
            first = false;
        }
        if (grid(grid_k) - t).abs() <= gtol {
            sim.record(t);
            grid_k += 1;
        }
        if let Some(e) = sim.halted() {
            return Err(e);
        }
        if t >= t_end - 1e-12 * t_end.max(1.0) {
            break;
        }

        // ---- one accepted solver step (or a cut at an event) ----
        let stop = rates
            .iter()
            .enumerate()
            .map(|(r, &(ts, off))| crate::timing::hit_time(rate_k[r], ts, off))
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
        if sim.out.stats.steps as f64 > MAX_STEPS {
            return Err(format!("too many steps (stopped at t = {t})"));
        }

        // ---- zero crossings in (t, t1] ----
        sim.zc(t1, &step.x1, &mut g1);
        let mut fired: Vec<usize> = (0..g1.len()).filter(|&j| c.zcs[j].kind.fired(g0[j], g1[j])).collect();
        // a function that crosses and returns within the step is caught at an interior
        // sample point: the first of a quarter, half and three quarters of the step that
        // shows a crossing bounds the search
        let mut t_hi = t1;
        if !c.zcs.is_empty() {
            for q in [0.25, 0.5, 0.75] {
                let tm = t + q * (t1 - t);
                step.dense.eval((tm - t) / hh, &mut xm);
                sim.zc(tm, &xm, &mut gm);
                let inside: Vec<usize> = (0..gm.len()).filter(|&j| c.zcs[j].kind.fired(g0[j], gm[j])).collect();
                if !inside.is_empty() {
                    fired = inside;
                    t_hi = tm;
                    break;
                }
            }
        }
        let (tn, event) = if fired.is_empty() {
            (t1, false)
        } else {
            // bisection for the first time any of them has fired
            let (mut lo, mut hi) = (t, t_hi);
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
        while grid(grid_k) < tn - gtol {
            let tg = grid(grid_k);
            step.dense.eval((tg - t) / hh, &mut xm);
            sim.eval(tg, &xm, Upd::FROZEN);
            c.record_delays(tg, &sim.y, &mut sim.rs);
            sim.record(tg);
            grid_k += 1;
        }
        if event {
            if tn == t1 { x.copy_from_slice(&step.x1) } else { step.dense.eval((tn - t) / hh, &mut x) };
            c.clamp_states(&mut x);
            // the value just before the event
            sim.zc(tn, &x, &mut g1);
            if !c.members.is_empty() {
                sim.eval(tn, &x, Upd::BEFORE_EVENT);
            }
            sim.record(tn);
            c.fire_chart_triggers(&g0, &g1, &mut sim.rs);
            sim.eval(tn, &x, Upd::ALL);
            if c.major_resets(&sim.y, &mut sim.rs, &mut x) {
                sim.eval(tn, &x, Upd::ALL);
            }
            // charts and triggered subsystems executed at the event
            if sim.rs.hit.iter().any(|&h| h) {
                c.discrete_update(&sim.y, &mut sim.rs);
            }
            if sim.rs.executed {
                c.record_derivatives(tn, &sim.y, &mut sim.rs, true);
            }
            c.commit_triggers(&sim.y, &mut sim.rs);
            sim.rs.executed = false;
            if (grid(grid_k) - tn).abs() > gtol {
                sim.record(tn); // just after (a grid point here is recorded below)
            }
            sim.out.events.push(tn);
            zeno = if tn - t <= 1e-12 * tn.abs().max(1.0) { zeno + 1 } else { 0 };
            if zeno > 1000 {
                return Err(format!("too many events at t = {tn} (chattering / Zeno behaviour)"));
            }
        } else {
            x.copy_from_slice(&step.x1);
            let clamped = c.clamp_states(&mut x);
            // refresh the modes (corrects any crossing too fast to be seen)
            let before = sim.rs.modes.clone();
            sim.eval(tn, &x, Upd::ALL);
            let reset = c.major_resets(&sim.y, &mut sim.rs, &mut x);
            if reset {
                sim.eval(tn, &x, Upd::ALL);
            }
            if sim.rs.hit.iter().any(|&h| h) {
                c.discrete_update(&sim.y, &mut sim.rs);
            }
            if sim.rs.executed {
                c.record_derivatives(tn, &sim.y, &mut sim.rs, true);
            }
            c.commit_triggers(&sim.y, &mut sim.rs);
            if sim.rs.modes == before && !clamped && !reset && !sim.rs.executed {
                fsal = Some(step.f1);
            }
            sim.rs.executed = false;
        }
        t = tn;
    }
    if given.is_empty() && sim.out.t.last().is_none_or(|&tl| tl < t_end - gtol) {
        sim.eval(t, &x, Upd::FROZEN);
        sim.record(t);
    }
    Ok((sim.out, x, sim.rs))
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
