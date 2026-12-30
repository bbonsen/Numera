//! Live data: dashboard controls and live connections in a real-time run.
//!
//! The blocks `knob`, `slider`, `toggle`, `push_button`, `live_in` and `live_out`, and the
//! `can_*` and `serial_*` blocks, are the model's *live points*. In a simulation and in
//! generated code a control is a (tunable) constant, a `live_in` its initial value or its
//! simulated input, a `live_out` an outport: [`lower`] turns them into those blocks.
//!
//! In a real-time run ([`crate::realtime::simulate_realtime_live`]) a [`LiveIo`] can serve
//! points: the runner asks it once which points it serves ([`LiveIo::open`]), then between
//! every two steps takes the newest values of the inputs ([`LiveIo::read`]) and hands over the
//! outputs that are due ([`LiveIo::write`]). A served input becomes an inport of the compiled
//! model, so a new value is a write into the run's state, not a new compilation. The points it
//! does not serve run as in a simulation.
//!
//! numera-sim does no network or device I/O itself: the program around it (the kernel)
//! implements [`LiveIo`], with its own threads, and keeps only the newest value of each point
//! for the runner. [`Loopback`] is the one implementation here: the connection `loopback`
//! hands what a `live_out` sends to the `live_in` blocks of the same topic, for models and
//! tests without any hardware or network.
//!
//! The model names a connection, never its address or its passwords: those are stored on the
//! computer.

use crate::model::{split_port, Block, BlockKind, Model, Vals, PATH_SEP};
use std::collections::{HashMap, HashSet};

/// The connection that needs no network: what a `live_out` sends to a topic, the `live_in`
/// blocks of that topic (and field) take in the next step.
pub const LOOPBACK: &str = "loopback";

/// The names of the status outputs of `live_in` (and of `can_receive`, `serial_receive`).
pub const STATUS_PORTS: [&str; 2] = ["new", "timed_out"];

/// One live input or output of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct LivePoint {
    /// The block's id in the flattened model (`panel__speed` for `speed` in `panel`).
    pub block: String,
    /// The block as the model has it: the connection, topic and field of a `live_*` block, the
    /// message and signals of a CAN block, the range of a knob.
    pub kind: BlockKind,
    /// Into the model (a control, `live_in`, `can_receive`, `serial_receive`) or out of it.
    pub input: bool,
    /// One name per value: the signals of a CAN or serial block, `value` (or `value[k]`) for
    /// the others.
    pub names: Vec<String>,
    /// The values before the first message (inputs), or zeros (outputs).
    pub initial: Vec<f64>,
}

impl LivePoint {
    /// The connection a `live_in` or `live_out` names; `None` for the controls (the dashboard)
    /// and the CAN and serial blocks (the computer's CAN or serial connection).
    pub fn connection(&self) -> Option<&str> {
        match &self.kind {
            BlockKind::LiveIn { connection, .. } | BlockKind::LiveOut { connection, .. } => Some(connection),
            _ => None,
        }
    }

    /// The number of values the point takes or gives.
    pub fn width(&self) -> usize {
        self.initial.len()
    }
}

/// The newest values of the inputs, filled by [`LiveIo::read`]. A point set twice before the
/// runner takes it keeps the second value (and counts the first as overwritten).
#[derive(Debug, Default)]
pub struct LiveInbox {
    values: Vec<Vec<f64>>,
    fresh: Vec<bool>,
    /// Values that were overwritten before a step took them (data faster than the step).
    pub overwritten: u64,
    /// Values with the wrong number of elements, which were not taken.
    pub rejected: u64,
}

impl LiveInbox {
    /// An inbox for these points, holding their initial values.
    pub fn new(points: &[LivePoint]) -> LiveInbox {
        LiveInbox { values: points.iter().map(|p| p.initial.clone()).collect(), fresh: vec![false; points.len()], overwritten: 0, rejected: 0 }
    }

    /// A new value of input `point` (its index in the list [`LiveIo::open`] got). A wrong
    /// number of values, or a point that is not an input, is not taken.
    pub fn set(&mut self, point: usize, values: &[f64]) {
        match self.values.get_mut(point) {
            Some(v) if v.len() == values.len() => {
                v.copy_from_slice(values);
                if std::mem::replace(&mut self.fresh[point], true) {
                    self.overwritten += 1;
                }
            }
            _ => self.rejected += 1,
        }
    }

    /// The value of `point` if one came since the last call.
    pub fn take(&mut self, point: usize) -> Option<&[f64]> {
        std::mem::replace(&mut self.fresh[point], false).then(|| self.values[point].as_slice())
    }
}

/// Live inputs and outputs of a real-time run. The runner calls it from its own thread
/// between two steps, so no call may wait: an implementation keeps its connections in threads
/// of its own and hands over only the newest values.
pub trait LiveIo {
    /// Once before the run: the model's live points. Return which of them this serves (one
    /// flag per point); the others run as in a simulation. An error stops the run before it
    /// starts.
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String>;
    /// Before each step (model time `t`): the values that came since the last call, with
    /// [`LiveInbox::set`]. Only the newest value of a point counts.
    fn read(&mut self, t: f64, inbox: &mut LiveInbox);
    /// After each step's period: the values of output `point` at time `t`, when it is due (a
    /// `live_out` when its input changed or its period came round, a CAN or serial block every
    /// period).
    fn write(&mut self, t: f64, point: usize, values: &[f64]);
    /// Asked after each `read`: an error that stops the run (a connection that failed for
    /// good). A connection that is only slow or quiet is no error: its inputs time out.
    fn error(&mut self) -> Option<String> {
        None
    }
    /// The run ended (or stopped, or failed). Send the `safe` values of the outputs that have
    /// them (`live_out`, and `can_transmit`/`serial_transmit`), then close the connections.
    fn close(&mut self) {}
}

/// The live points of a flattened model, in block order. The widths of `live_out` inputs are
/// not known before the model is compiled: give `widths` (by block id) to fill them in.
pub fn points(model: &Model, widths: &HashMap<String, usize>) -> Vec<LivePoint> {
    let mut out = Vec::new();
    for b in &model.blocks {
        let one = |v: f64| vec![v];
        let (input, names, initial): (bool, Vec<String>, Vec<f64>) = match &b.kind {
            BlockKind::Knob { value, .. } | BlockKind::Slider { value, .. } => (true, vec!["value".into()], one(*value)),
            BlockKind::Toggle { value, on, off } => (true, vec!["value".into()], one(if *value { *on } else { *off })),
            BlockKind::PushButton { off, .. } => (true, vec!["value".into()], one(*off)),
            BlockKind::LiveIn { value, .. } => {
                let v = value.as_slice().to_vec();
                (true, value_names(v.len()), v)
            }
            BlockKind::LiveOut { .. } => {
                let w = widths.get(&b.id).copied().unwrap_or(1);
                (false, value_names(w), vec![0.0; w])
            }
            BlockKind::CanReceive { signals, .. } => (true, signals.iter().map(|s| s.name.clone()).collect(), signals.iter().map(|s| s.value).collect()),
            BlockKind::SerialReceive { signals, .. } => (true, signals.iter().map(|s| s.name.clone()).collect(), signals.iter().map(|s| s.value).collect()),
            BlockKind::CanTransmit { signals, .. } => (false, signals.iter().map(|s| s.name.clone()).collect(), vec![0.0; signals.len()]),
            BlockKind::SerialTransmit { signals, .. } => (false, signals.iter().map(|s| s.name.clone()).collect(), vec![0.0; signals.len()]),
            _ => continue,
        };
        out.push(LivePoint { block: b.id.clone(), kind: b.kind.clone(), input, names, initial });
    }
    out
}

/// The live points of a model without running it (for showing what a run would read and
/// write before it is allowed to): the model flattened, `live_out` widths from compiling it
/// when it compiles (else 1). Never opens anything.
pub fn plan(model: &Model) -> Result<Vec<LivePoint>, String> {
    let flat = crate::model::flatten(model)?;
    let widths = match crate::engine::Compiled::new(model) {
        Ok(c) => flat.blocks.iter().filter(|b| matches!(b.kind, BlockKind::LiveOut { .. })).filter_map(|b| c.width_into(&b.id).map(|w| (b.id.clone(), w))).collect(),
        Err(_) => HashMap::new(),
    };
    Ok(points(&flat, &widths))
}

fn value_names(w: usize) -> Vec<String> {
    if w == 1 {
        vec!["value".into()]
    } else {
        (0..w).map(|k| format!("value[{k}]")).collect()
    }
}

/// Is this a control on the dashboard?
pub fn is_control(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::Knob { .. } | BlockKind::Slider { .. } | BlockKind::Toggle { .. } | BlockKind::PushButton { .. })
}

/// The value a control puts out for a value from the dashboard: a knob or slider's position
/// within its range and on its steps, a toggle or button's `on` for anything but 0.
pub fn control_value(kind: &BlockKind, v: f64) -> f64 {
    match kind {
        BlockKind::Knob { min, max, step, .. } | BlockKind::Slider { min, max, step, .. } => {
            if v.is_nan() {
                return *min;
            }
            let v = v.clamp(*min, *max);
            if *step > 0.0 {
                (min + ((v - min) / step).round() * step).min(*max)
            } else {
                v
            }
        }
        BlockKind::Toggle { on, off, .. } | BlockKind::PushButton { on, off } => {
            if v != 0.0 && !v.is_nan() {
                *on
            } else {
                *off
            }
        }
        _ => v,
    }
}

/// The blocks a live point becomes, in a simulation (`served` false) or served by a
/// [`LiveIo`] (an inport the runner writes). Run on a flattened model; the CAN and serial
/// blocks stay for the firmware lowering, served ones without their simulated inputs.
pub fn lower(model: &Model, served: &HashSet<String>) -> Result<Model, String> {
    let live = |k: &BlockKind| is_control(k) || matches!(k, BlockKind::LiveIn { .. } | BlockKind::LiveOut { .. });
    let any_served_hw = model.blocks.iter().any(|b| served.contains(&b.id) && matches!(b.kind, BlockKind::CanReceive { .. } | BlockKind::SerialReceive { .. }));
    if !model.blocks.iter().any(|b| live(&b.kind)) && !any_served_hw {
        return Ok(model.clone());
    }
    let mut blocks = Vec::with_capacity(model.blocks.len());
    // a status output of a live_in, by "id:port"
    let mut renamed: HashMap<String, String> = HashMap::new();
    // blocks whose input wires go (a served block with a simulated input)
    let mut no_inputs: HashSet<&str> = HashSet::new();
    for b in &model.blocks {
        let on = served.contains(&b.id);
        let shown = b.id.replace(PATH_SEP, "/");
        let as_block = |kind: BlockKind| Block { kind, ..b.clone() };
        let source = |v: Vals| if on { BlockKind::Inport { value: v } } else { BlockKind::Constant { value: v } };
        match &b.kind {
            BlockKind::Knob { value, min, max, step } | BlockKind::Slider { value, min, max, step } => {
                if !(min.is_finite() && max.is_finite() && min <= max) {
                    return Err(format!("{shown}: min and max must be numbers with min ≤ max"));
                }
                if !(*step >= 0.0 && step.is_finite()) {
                    return Err(format!("{shown}: step must be 0 (any value) or more"));
                }
                if !(value >= min && value <= max) {
                    return Err(format!("{shown}: value {value} is outside min..max ({min}..{max})"));
                }
                blocks.push(as_block(source(Vals::One(*value))));
            }
            BlockKind::Toggle { value, on: v_on, off } => blocks.push(as_block(source(Vals::One(if *value { *v_on } else { *off })))),
            BlockKind::PushButton { off, .. } => blocks.push(as_block(source(Vals::One(*off)))),
            BlockKind::LiveIn { connection, value, status, timeout, period, qos, sim_input, .. } => {
                if connection.trim().is_empty() {
                    return Err(format!("{shown}: live_in needs the name of a connection"));
                }
                if *qos > 1 {
                    return Err(format!("{shown}: qos must be 0 or 1"));
                }
                if timeout.is_some_and(|t| t.is_nan() || t <= 0.0) || period.is_some_and(|p| p.is_nan() || p <= 0.0) {
                    return Err(format!("{shown}: timeout and period must be above 0"));
                }
                let kind = match (on, sim_input) {
                    (true, _) | (false, false) => source(value.clone()),
                    // the simulated input passes
                    (false, true) => BlockKind::Gain { k: Vals::One(1.0) },
                };
                if on && *sim_input {
                    no_inputs.insert(&b.id);
                }
                blocks.push(as_block(kind));
                if *status {
                    // in a simulation a message arrives in every step, as on can_receive
                    for (k, (name, sim)) in STATUS_PORTS.iter().zip([1.0, 0.0]).enumerate() {
                        let id = format!("{}{PATH_SEP}{name}", b.id);
                        blocks.push(Block { cond: b.cond.clone(), ..Block::new(&id, source(Vals::One(if on { 0.0 } else { sim }))) });
                        renamed.insert(format!("{}:{}", b.id, k + 2), id);
                    }
                }
            }
            BlockKind::LiveOut { connection, period, qos, method, .. } => {
                if connection.trim().is_empty() {
                    return Err(format!("{shown}: live_out needs the name of a connection"));
                }
                if *qos > 1 {
                    return Err(format!("{shown}: qos must be 0 or 1"));
                }
                if method.as_deref().is_some_and(|m| !m.eq_ignore_ascii_case("post") && !m.eq_ignore_ascii_case("put")) {
                    return Err(format!("{shown}: method must be POST or PUT"));
                }
                if period.is_some_and(|p| p.is_nan() || p <= 0.0) {
                    return Err(format!("{shown}: period must be above 0"));
                }
                blocks.push(as_block(BlockKind::Outport));
            }
            BlockKind::CanReceive { sim_input: true, .. } | BlockKind::SerialReceive { sim_input: true, .. } if on => {
                let mut kind = b.kind.clone();
                if let BlockKind::CanReceive { sim_input, .. } | BlockKind::SerialReceive { sim_input, .. } = &mut kind {
                    *sim_input = false;
                }
                no_inputs.insert(&b.id);
                blocks.push(as_block(kind));
            }
            _ => blocks.push(b.clone()),
        }
    }
    let mut connections = Vec::with_capacity(model.connections.len());
    for (src, dst) in &model.connections {
        let (d, _) = split_port(dst)?;
        if no_inputs.contains(d) {
            continue;
        }
        let (s, sp) = split_port(src)?;
        let src = renamed.get(&format!("{s}:{sp}")).cloned().unwrap_or_else(|| src.clone());
        connections.push((src, dst.clone()));
    }
    Ok(Model { blocks, connections, ..model.clone() })
}

/// Makes the [`LiveIo`] of a real-time run started from the language.
pub type Factory = Box<dyn Fn() -> Box<dyn LiveIo> + Send + Sync>;

static FACTORY: std::sync::Mutex<Option<Factory>> = std::sync::Mutex::new(None);

/// Install the program's live connections for real-time runs started from the language
/// (`simulate(..., "RealTime", 1)`); `None` goes back to [`Loopback`] only.
pub fn set_factory(f: Option<Factory>) {
    if let Ok(mut g) = FACTORY.lock() {
        *g = f;
    }
}

/// The live connections of a run started from the language: the installed factory's, or
/// [`Loopback`].
pub fn new_io() -> Box<dyn LiveIo> {
    match FACTORY.lock().ok().as_deref().and_then(|f| f.as_ref()) {
        Some(f) => f(),
        None => Box::new(Loopback::default()),
    }
}

/// The connection `loopback`: what a `live_out` of that connection sends to a topic (and
/// field), the `live_in` blocks of the same topic take in the next step. It serves nothing
/// else.
#[derive(Debug, Default)]
pub struct Loopback {
    /// (topic, field) of each served point; None for points it does not serve.
    keys: Vec<Option<(String, Option<String>)>>,
    inputs: Vec<usize>,
    /// The newest value of each topic, and a count that grows with every new one.
    latest: HashMap<(String, Option<String>), (Vec<f64>, u64)>,
    /// What each input took last.
    seen: Vec<u64>,
}

impl LiveIo for Loopback {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        self.keys = points
            .iter()
            .map(|p| match &p.kind {
                BlockKind::LiveIn { connection, topic, field, .. } | BlockKind::LiveOut { connection, topic, field, .. } if connection == LOOPBACK => Some((topic.clone(), field.clone())),
                _ => None,
            })
            .collect();
        self.inputs = (0..points.len()).filter(|&i| points[i].input && self.keys[i].is_some()).collect();
        self.seen = vec![0; points.len()];
        Ok(self.keys.iter().map(Option::is_some).collect())
    }

    fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
        for &i in &self.inputs {
            let Some(key) = &self.keys[i] else { continue };
            if let Some((v, n)) = self.latest.get(key) {
                if *n != self.seen[i] {
                    self.seen[i] = *n;
                    inbox.set(i, v);
                }
            }
        }
    }

    fn write(&mut self, _t: f64, point: usize, values: &[f64]) {
        if let Some(Some(key)) = self.keys.get(point) {
            match self.latest.get_mut(key) {
                Some((v, n)) => {
                    v.clear();
                    v.extend_from_slice(values);
                    *n += 1;
                }
                None => {
                    self.latest.insert(key.clone(), (values.to_vec(), 1));
                }
            }
        }
    }
}
