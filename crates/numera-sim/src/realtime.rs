//! Real-time runs: a fixed-step model paced to the wall clock, for watching a model as it
//! would run on a board, for test benches and for tuning parameters while it runs.
//!
//! The point at time t is computed during the period that starts at t / speed on the wall
//! clock and is shown at its end, as a program on a board would do it. A step that ends after
//! its period is an *overrun*; the run then does not hurry to catch up but goes on from now.
//! Parameters change between two steps: the model is compiled again, and the run goes on with
//! its states if the layout of the model stayed the same.
//!
//! Live data ([`simulate_realtime_live`]) needs no new compilation: between two steps a
//! [`LiveIo`] hands over the newest values of the dashboard's controls and of live
//! connections, which go into the run's state, and takes the outputs that are due.

use crate::engine::{run_fixed_from, Carry, Compiled, RunState, Segment, SimResult, StepIo};
use crate::live::{self, LiveInbox, LiveIo, LivePoint};
use crate::model::{flatten, BlockKind, Model, PATH_SEP};
use crate::record::{RecordStatus, Recorder};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How to run in real time.
#[derive(Clone, Debug)]
pub struct RealTime {
    /// Model seconds per wall-clock second: 1 is real time, 2 twice as fast, infinity as fast
    /// as possible (not paced: a replay).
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
    /// Live points served by the run's [`LiveIo`].
    pub live_points: u32,
    /// Live values taken in by the steps, and values overwritten by a newer one before a step
    /// took them (data faster than the step).
    pub live_received: u64,
    pub live_overwritten: u64,
    /// Live values with the wrong number of elements, which were not taken.
    pub live_rejected: u64,
    /// Times a live input went without data for its `timeout`.
    pub live_timeouts: u64,
    /// Live values handed over to be sent.
    pub live_sent: u64,
    /// How far the run's recording got (a run with a [`Recorder`]).
    pub recording: Option<RecordStatus>,
    /// A replay ([`crate::record::replay`]): the recorded values and parameter changes it
    /// handed over.
    pub replay_events: u64,
    pub replay_updates: u64,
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
    simulate_realtime_live(model, opts, control, None)
}

/// [`simulate_realtime`] with live inputs and outputs: `io` serves the live points it chooses
/// ([`LiveIo::open`]); between two steps the run takes their newest values and hands over the
/// outputs that are due. It is closed when the run ends, also by an error.
pub fn simulate_realtime_live(model: &Model, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control, io: Option<&mut dyn LiveIo>) -> Result<(SimResult, RtStats), String> {
    simulate_realtime_with(model, opts, control, io, None)
}

/// [`simulate_realtime_live`] that also records what the live points gave the steps, and the
/// parameter changes taken while running, with `rec` (see [`crate::record`]). The recording
/// is finished when the run ends, also by an error; `RtStats::recording` says how far it got.
pub fn simulate_realtime_with(model: &Model, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control, io: Option<&mut dyn LiveIo>, rec: Option<&mut Recorder>) -> Result<(SimResult, RtStats), String> {
    // the run shares the recorder between its steps and its loop: it holds it meanwhile
    let cell = rec.as_ref().map(|_| RefCell::new(Recorder::in_memory()));
    let mut rec = rec;
    if let (Some(cell), Some(r)) = (&cell, rec.as_deref_mut()) {
        std::mem::swap(&mut *cell.borrow_mut(), r);
    }
    let r = match io {
        None => run(model, opts, control, None, cell.as_ref()),
        Some(io) => {
            let r = run(model, opts, control, Some(&mut *io), cell.as_ref());
            io.close();
            r
        }
    };
    match (cell, rec) {
        (Some(cell), Some(out)) => {
            *out = cell.into_inner();
            out.finish();
            r.map(|(res, mut s)| {
                s.recording = Some(out.status());
                (res, s)
            })
        }
        _ => r,
    }
}

fn run(model: &Model, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control, io: Option<&mut dyn LiveIo>, rec: Option<&RefCell<Recorder>>) -> Result<(SimResult, RtStats), String> {
    if !model.solver.is_fixed_step() {
        return Err(format!("real-time runs need a fixed-step solver (euler, rk4 or ros2), not {:?}", model.solver).to_lowercase());
    }
    if opts.speed.is_nan() || opts.speed <= 0.0 {
        return Err("the speed of a real-time run must be a number above 0".into());
    }
    let paced = opts.speed.is_finite();
    let duration = opts.duration.unwrap_or(model.t_end);
    if duration.is_nan() || duration < 0.0 {
        return Err("the duration of a real-time run must be 0 or more (Inf: until stopped)".into());
    }
    // the live points that `io` serves become inports, which the steps write
    let mut served: HashSet<String> = HashSet::new();
    let mut live_setup = None;
    if let Some(io) = io {
        let plain = Compiled::new(model)?;
        let flat = flatten(model)?;
        let widths: HashMap<String, usize> = flat
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::LiveOut { .. }))
            .filter_map(|b| plain.width_into(&b.id).map(|w| (b.id.clone(), w)))
            .collect();
        let points = live::points(&flat, &widths);
        let on = io.open(&points)?;
        if on.len() != points.len() {
            return Err(format!("the live connections answered for {} live points, not {}", on.len(), points.len()));
        }
        served = points.iter().zip(&on).filter(|(_, &s)| s).map(|(p, _)| p.block.clone()).collect();
        if let Some(rec) = rec {
            rec.borrow_mut().begin(model, &points, &on);
        }
        live_setup = Some((io, points, on));
    } else if let Some(rec) = rec {
        let points = live::plan(model)?;
        rec.borrow_mut().begin(model, &points, &vec![false; points.len()]);
    }
    let compile = |m: &Model| -> Result<Compiled, String> {
        let mut c = if served.is_empty() { Compiled::new(m)? } else { Compiled::new(&live::lower(&flatten(m)?, &served)?)? };
        c.model.t_end = duration; // may be infinite: Compiled::new wants a finite one
        Ok(c)
    };
    let mut c = compile(model)?;
    let counts = LiveCounts::default();
    let mut live = match live_setup {
        Some((io, points, on)) => Some(LiveRun::new(&c, io, points, &on, &counts, rec)?),
        None => None,
    };
    let dt = c.model.dt;
    let period = if paced { dt / opts.speed } else { 0.0 };
    let keep = ((opts.keep / dt).ceil() as usize).clamp(2, MOST_POINTS);
    let mut stats = RtStats::default();
    let start = Instant::now();
    // the end of the current step's period, in seconds since `start`
    let mut deadline = period;
    let mut began = 0.0; // when the current step began
    let mut carry: Option<Carry> = None;
    let mut last_k = 0u64; // the step of the last point shown
    loop {
        let mut stop = false;
        let mut update: Option<Box<Model>> = None;
        let mut trim = false;
        let segment = {
            let mut observe = |r: &SimResult| -> bool {
                let now = start.elapsed().as_secs_f64();
                stats.steps += 1;
                last_k = r.t.last().map(|t| (t / dt).round() as u64).unwrap_or(0);
                if let Some(rec) = rec {
                    let mut rec = rec.borrow_mut();
                    rec.step_done(last_k);
                    let st = stats.recording.get_or_insert_with(Default::default);
                    (st.events, st.updates, st.bytes) = (rec.events(), rec.updates(), rec.bytes());
                    if st.note.is_none() {
                        st.note = rec.note().map(String::from);
                    }
                }
                if paced {
                    let used = (now - began) / period;
                    stats.load += (used - stats.load) / stats.steps.min(1000) as f64;
                    stats.max_load = stats.max_load.max(used);
                    if now > deadline {
                        stats.overruns += 1;
                        stats.max_late = stats.max_late.max(now - deadline);
                        deadline = now; // do not hurry to catch up
                    } else {
                        sleep_until(start, deadline);
                    }
                }
                stats.wall = start.elapsed().as_secs_f64();
                began = stats.wall;
                deadline += period;
                counts.copy_to(&mut stats);
                match control(r, &stats) {
                    Control::Go => {}
                    Control::Stop => stop = true,
                    Control::Update(m) => update = Some(m),
                }
                trim = r.t.len() >= 2 * keep;
                !(stop || update.is_some() || trim)
            };
            run_fixed_from(&c, Some(&mut observe), carry.take(), live.as_mut().map(|l| l as &mut dyn StepIo))?
        };
        counts.copy_to(&mut stats);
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
                    if let Some(rec) = rec {
                        rec.borrow_mut().update(last_k, &m);
                    }
                    stats.updates += 1;
                    stats.note = None;
                }
                Err(e) => stats.note = Some(e),
            }
        }
        carry = Some(k);
    }
}

/// The live counters of a run, shared by the steps (which count) and the observer (which
/// reports them).
#[derive(Default)]
struct LiveCounts {
    points: Cell<u32>,
    received: Cell<u64>,
    overwritten: Cell<u64>,
    rejected: Cell<u64>,
    timeouts: Cell<u64>,
    sent: Cell<u64>,
}

impl LiveCounts {
    fn copy_to(&self, s: &mut RtStats) {
        s.live_points = self.points.get();
        s.live_received = self.received.get();
        s.live_overwritten = self.overwritten.get();
        s.live_rejected = self.rejected.get();
        s.live_timeouts = self.timeouts.get();
        s.live_sent = self.sent.get();
    }
}

/// A served live input: the inports its values go to, and its status.
struct InSlot {
    point: usize,
    /// (inport id, width), in the order of the point's values.
    to: Vec<(String, usize)>,
    /// The inports of `new` and `timed_out`.
    status: Option<[String; 2]>,
    timeout: Option<f64>,
    /// Model time of the last value; one step before the start before the first, so the
    /// steps without a message count the current one, as the generated C counts them.
    last: f64,
    timed_out: bool,
    /// A control: its values are positions, mapped to its range.
    control: Option<BlockKind>,
}

/// A served live output: where its values are in `y`, and when it is due.
struct OutSlot {
    point: usize,
    at: Vec<(usize, usize)>,
    /// Every `period` seconds; `None`: when the values change.
    period: Option<f64>,
    next: f64,
    last: Option<Vec<f64>>,
    buf: Vec<f64>,
}

/// The live inputs and outputs of a real-time run, between its steps.
struct LiveRun<'a> {
    io: &'a mut dyn LiveIo,
    inbox: LiveInbox,
    ins: Vec<InSlot>,
    outs: Vec<OutSlot>,
    counts: &'a LiveCounts,
    buf: Vec<f64>,
    dt: f64,
    rec: Option<&'a RefCell<Recorder>>,
}

impl<'a> LiveRun<'a> {
    fn new(c: &Compiled, io: &'a mut dyn LiveIo, points: Vec<LivePoint>, on: &[bool], counts: &'a LiveCounts, rec: Option<&'a RefCell<Recorder>>) -> Result<LiveRun<'a>, String> {
        let dt = c.model.dt;
        let sub = |b: &str, n: &str| format!("{b}{PATH_SEP}{n}");
        let (mut ins, mut outs) = (Vec::new(), Vec::new());
        for (i, p) in points.iter().enumerate().filter(|(i, _)| on[*i]) {
            let b = &p.block;
            if p.input {
                let (to, status, timeout) = match &p.kind {
                    BlockKind::LiveIn { status, timeout, .. } => (vec![(b.clone(), p.width())], status.then(|| [sub(b, "new"), sub(b, "timed_out")]), *timeout),
                    BlockKind::CanReceive { signals, status, timeout, .. } => (signals.iter().map(|s| (sub(b, &s.name), 1)).collect(), status.then(|| [sub(b, "new"), sub(b, "timed_out")]), Some(*timeout)),
                    BlockKind::SerialReceive { signals, status, timeout, .. } => (signals.iter().map(|s| (sub(b, &s.name), 1)).collect(), status.then(|| [sub(b, "new"), sub(b, "timed_out")]), Some(*timeout)),
                    _ => (vec![(b.clone(), 1)], None, None),
                };
                let ids = to.iter().map(|(id, _)| id).chain(status.iter().flatten());
                if let Some(id) = ids.into_iter().find(|id| c.index_of(id).is_none()) {
                    return Err(format!("internal error: the live input `{id}` has no inport"));
                }
                ins.push(InSlot { point: i, to, status, timeout, last: -dt, timed_out: false, control: live::is_control(&p.kind).then(|| p.kind.clone()) });
            } else {
                let (from, period): (Vec<String>, Option<f64>) = match &p.kind {
                    BlockKind::LiveOut { period, .. } => (vec![b.clone()], *period),
                    BlockKind::CanTransmit { signals, period, .. } => (signals.iter().map(|s| sub(b, &s.name)).collect(), Some(period.unwrap_or(dt))),
                    BlockKind::SerialTransmit { signals, period, .. } => (signals.iter().map(|s| sub(b, &s.name)).collect(), Some(period.unwrap_or(dt))),
                    _ => continue,
                };
                let at = from.iter().map(|id| c.input_slot(id).ok_or_else(|| format!("internal error: the live output `{id}` has no input"))).collect::<Result<Vec<_>, _>>()?;
                let n = at.iter().map(|a| a.1).sum();
                outs.push(OutSlot { point: i, at, period, next: 0.0, last: None, buf: vec![0.0; n] });
            }
        }
        counts.points.set(on.iter().filter(|s| **s).count() as u32);
        Ok(LiveRun { io, inbox: LiveInbox::new(&points), ins, outs, counts, buf: Vec::new(), dt, rec })
    }
}

/// Write `v` as the value of inport `id`.
fn put(rs: &mut RunState, id: &str, v: &[f64]) {
    match rs.inports.get_mut(id) {
        Some(old) => {
            old.clear();
            old.extend_from_slice(v);
        }
        None => {
            rs.inports.insert(id.to_string(), v.to_vec());
        }
    }
}

impl StepIo for LiveRun<'_> {
    fn before(&mut self, t: f64, rs: &mut RunState) -> Result<(), String> {
        self.io.read(t, &mut self.inbox);
        if let Some(e) = self.io.error() {
            return Err(e);
        }
        for s in &mut self.ins {
            let got = match self.inbox.take(s.point) {
                Some(v) => {
                    if let Some(rec) = self.rec {
                        rec.borrow_mut().event((t / self.dt).round() as u64, s.point, v);
                    }
                    self.buf.clear();
                    match &s.control {
                        Some(k) => self.buf.extend(v.iter().map(|&x| live::control_value(k, x))),
                        None => self.buf.extend_from_slice(v),
                    }
                    let mut k = 0;
                    for (id, w) in &s.to {
                        put(rs, id, &self.buf[k..k + w]);
                        k += w;
                    }
                    s.last = t;
                    self.counts.received.set(self.counts.received.get() + 1);
                    true
                }
                None => false,
            };
            if let Some([new, timed_out]) = &s.status {
                // as the generated C: timed out when the steps without a message, the current one
                // included, reach round(timeout / dt)
                let late = s.timeout.is_some_and(|to| ((t - s.last) / self.dt).round() >= (to / self.dt).round());
                if late && !s.timed_out {
                    self.counts.timeouts.set(self.counts.timeouts.get() + 1);
                }
                s.timed_out = late;
                put(rs, new, &[got as u8 as f64]);
                put(rs, timed_out, &[late as u8 as f64]);
            }
        }
        self.counts.overwritten.set(self.inbox.overwritten);
        self.counts.rejected.set(self.inbox.rejected);
        Ok(())
    }

    fn after(&mut self, t: f64, y: &[f64]) {
        let eps = 1e-9 * self.dt;
        for s in &mut self.outs {
            let mut k = 0;
            for &(off, w) in &s.at {
                s.buf[k..k + w].copy_from_slice(&y[off..off + w]);
                k += w;
            }
            let due = match s.period {
                Some(p) => {
                    let due = t + eps >= s.next;
                    while s.next <= t + eps {
                        s.next += p;
                    }
                    due
                }
                None => s.last.as_deref() != Some(&s.buf[..]),
            };
            if due {
                self.io.write(t, s.point, &s.buf);
                match &mut s.last {
                    Some(l) => l.copy_from_slice(&s.buf),
                    None => s.last = Some(s.buf.clone()),
                }
                self.counts.sent.set(self.counts.sent.get() + 1);
            }
        }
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
