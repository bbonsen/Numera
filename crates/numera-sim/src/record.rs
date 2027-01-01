//! Recordings of live runs, and their replay.
//!
//! A real-time run with a [`Recorder`] writes down what its steps took in from live points
//! (dashboard controls, `live_in`, `can_receive`, `serial_receive`), at the step that took it,
//! and the parameter changes it took while running. [`replay`] runs the same model on such a
//! recording as fast as possible, without opening a connection and without sending anything,
//! and gives the same signals: the same points are served, and the same values arrive at the
//! same steps.
//!
//! The format (`.nrec`) is JSON Lines, one object per line:
//!
//! ```text
//! {"numera_recording":1,"model":"thermostat","dt":0.01,"model_hash":"…","points":[{"block":"setpoint","type":"knob","input":true,"names":["value"],"served":true}]}
//! {"k":0,"p":0,"v":[21]}
//! {"k":120,"update":{…the model…}}
//! {"end":500,"events":42}
//! ```
//!
//! A control's point has the `setting` it started from, which a replay starts from too.
//! `k` is the step (model time k·dt), `p` an index into `points` (all live points of the
//! flattened model, in block order), `v` the values as the point gave them (a control's
//! position before it is put on its range and steps); values that are not finite are the
//! strings `"NaN"`, `"Inf"` and `"-Inf"`. `end` is the last step of the run. A recording never
//! holds an address, a port, a password or a connection's settings: a parameter change holds
//! the model, which names its connections, and nothing else does.
//!
//! A recording to a file is written as the run goes, and read line by line when replayed, so
//! long runs never fill the memory; a recording in memory stops at a limit (64 MB).

use crate::engine::SimResult;
use crate::live::{LiveInbox, LiveIo, LivePoint};
use crate::model::{Block, BlockKind, Model, PATH_SEP};
use crate::realtime::{Control, RealTime, RtStats};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::rc::Rc;

/// The version of the format that this writes and reads.
pub const VERSION: u64 = 1;

/// The most bytes a recording in memory holds; then it stops (record to a file for longer runs).
pub const MEMORY_LIMIT: u64 = 64 << 20;

enum Out {
    File(BufWriter<File>),
    Memory(Vec<u8>),
}

/// Where a real-time run writes its recording.
pub struct Recorder {
    out: Out,
    path: Option<String>,
    limit: u64,
    bytes: u64,
    events: u64,
    updates: u64,
    /// Why the recording stopped before the run did.
    note: Option<String>,
    stopped: bool,
    started: bool,
    /// The last step the run showed.
    last_k: u64,
    /// The lines of the step in progress: a step's events are written all or none.
    pending: String,
    pending_events: u64,
}

/// How far a recording got.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordStatus {
    pub path: Option<String>,
    pub events: u64,
    pub updates: u64,
    pub bytes: u64,
    /// Why the recording stopped before the run did.
    pub note: Option<String>,
}

impl Recorder {
    /// Record to a file, which is created (or emptied) now.
    pub fn to_file(path: &str) -> Result<Recorder, String> {
        let f = File::create(path).map_err(|e| format!("cannot write the recording {path}: {e}"))?;
        Ok(Recorder::new(Out::File(BufWriter::new(f)), Some(path.to_string()), u64::MAX))
    }

    /// Record in memory, at most [`MEMORY_LIMIT`] bytes; [`Recorder::text`] gives it.
    pub fn in_memory() -> Recorder {
        Recorder::new(Out::Memory(Vec::new()), None, MEMORY_LIMIT)
    }

    /// The same with another limit in bytes (for tests, and for a caller with less room).
    pub fn with_limit(mut self, bytes: u64) -> Recorder {
        self.limit = bytes;
        self
    }

    fn new(out: Out, path: Option<String>, limit: u64) -> Recorder {
        Recorder { out, path, limit, bytes: 0, events: 0, updates: 0, note: None, stopped: false, started: false, last_k: 0, pending: String::new(), pending_events: 0 }
    }

    pub fn events(&self) -> u64 {
        self.events
    }
    pub fn updates(&self) -> u64 {
        self.updates
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn status(&self) -> RecordStatus {
        RecordStatus { path: self.path.clone(), events: self.events, updates: self.updates, bytes: self.bytes, note: self.note.clone() }
    }

    /// The recording, for one made in memory.
    pub fn text(self) -> Option<String> {
        match self.out {
            Out::Memory(v) => String::from_utf8(v).ok(),
            Out::File(_) => None,
        }
    }

    fn line(&mut self, v: &Value) {
        let mut s = v.to_string();
        s.push('\n');
        self.write(&s);
    }

    fn write(&mut self, s: &str) {
        if self.stopped {
            return;
        }
        if self.bytes + s.len() as u64 > self.limit {
            self.stop(format!("it reached {} MB (record to a file for longer runs)", self.limit >> 20));
            return;
        }
        let r = match &mut self.out {
            Out::File(w) => w.write_all(s.as_bytes()),
            Out::Memory(m) => {
                m.extend_from_slice(s.as_bytes());
                Ok(())
            }
        };
        match r {
            Ok(()) => self.bytes += s.len() as u64,
            Err(e) => {
                self.stopped = true;
                self.note = Some(format!("the recording stopped after step {}: cannot write it: {e}", self.last_k));
            }
        }
    }

    /// Step `k` is done: write its events.
    pub(crate) fn step_done(&mut self, k: u64) {
        if !self.pending.is_empty() {
            let lines = std::mem::take(&mut self.pending);
            self.write(&lines);
            if !self.stopped {
                self.events += self.pending_events;
            }
            self.pending_events = 0;
        }
        if !self.stopped {
            self.last_k = k;
        }
    }

    /// Stop recording (the run goes on): write the end and why.
    fn stop(&mut self, why: String) {
        self.note = Some(format!("the recording stopped after step {} because {why}", self.last_k));
        self.end_line();
        self.stopped = true;
    }

    fn end_line(&mut self) {
        if self.stopped || !self.started {
            return;
        }
        let end = json!({ "end": self.last_k, "events": self.events, "updates": self.updates }).to_string() + "\n";
        let r = match &mut self.out {
            Out::File(w) => w.write_all(end.as_bytes()).and_then(|_| w.flush()),
            Out::Memory(m) => {
                m.extend_from_slice(end.as_bytes());
                Ok(())
            }
        };
        match r {
            Ok(()) => self.bytes += end.len() as u64,
            Err(e) => self.note = Some(format!("cannot finish the recording: {e}")),
        }
        self.stopped = true;
    }

    /// The header: the model's live points and which of them the run serves.
    pub(crate) fn begin(&mut self, model: &Model, points: &[LivePoint], served: &[bool]) {
        let pts: Vec<Value> = points
            .iter()
            .zip(served)
            .map(|(p, s)| {
                let mut v = json!({ "block": p.block, "type": p.kind.type_name(), "input": p.input, "names": p.names, "served": s });
                if let Some(x) = setting(&p.kind) {
                    v["setting"] = json!(x);
                }
                v
            })
            .collect();
        self.started = true;
        // the model as it started, so that a replay of a changed model can be compared with it
        // (without the names of its connections and topics: the header holds no addresses)
        let mut recorded = serde_json::to_value(model).unwrap_or(Value::Null);
        unnamed(&mut recorded);
        self.line(&json!({ "numera_recording": VERSION, "model": model.name, "dt": model.dt, "model_hash": model_hash(model), "points": pts, "recorded_model": recorded }));
    }

    /// Point `p` gave `v`, taken by step `k`.
    pub(crate) fn event(&mut self, k: u64, p: usize, v: &[f64]) {
        if self.stopped {
            return;
        }
        self.pending.push_str(&json!({ "k": k, "p": p, "v": encode(v) }).to_string());
        self.pending.push('\n');
        self.pending_events += 1;
    }

    /// The run took the parameters of `m` after step `k`.
    pub(crate) fn update(&mut self, k: u64, m: &Model) {
        if self.stopped {
            return;
        }
        match serde_json::to_value(m) {
            Ok(mv) => {
                self.line(&json!({ "k": k, "update": mv }));
                if !self.stopped {
                    self.updates += 1;
                }
            }
            Err(e) => self.stop(format!("a parameter change cannot be written: {e}")),
        }
    }

    /// The run ended (also by an error or a stop): write the last step and flush.
    pub(crate) fn finish(&mut self) {
        // the events of a step that did not finish (an error) are not written
        self.pending.clear();
        self.end_line();
    }
}

/// What a recorded model has for the name of a connection or topic.
const UNNAMED: &str = "(recorded)";

/// Put [`UNNAMED`] for the connection and topic of every block (inside subsystems too).
fn unnamed(v: &mut Value) {
    let Some(blocks) = v.get_mut("blocks").and_then(Value::as_array_mut) else { return };
    for b in blocks {
        for k in ["connection", "topic"] {
            if let Some(x) = b.get_mut(k).filter(|x| x.as_str().is_some_and(|s| !s.is_empty())) {
                *x = Value::String(UNNAMED.into());
            }
        }
        unnamed(b);
    }
}

/// Two blocks (as JSON) are the same but for the names of connections and topics; with
/// `blocks`, also their blocks inside.
fn same_block(a: &Value, b: &Value, blocks: bool) -> bool {
    let norm = |v: &Value| {
        let mut w = json!({ "blocks": [v.clone()] });
        unnamed(&mut w);
        let mut v = w["blocks"][0].take();
        if !blocks {
            if let Some(o) = v.as_object_mut() {
                o.remove("blocks");
            }
        }
        v
    };
    norm(a) == norm(b)
}

/// The setting a control starts from (a knob's or slider's value, a toggle's 1 or 0).
fn setting(k: &BlockKind) -> Option<f64> {
    match k {
        BlockKind::Knob { value, .. } | BlockKind::Slider { value, .. } => Some(*value),
        BlockKind::Toggle { value, .. } => Some(*value as u8 as f64),
        _ => None,
    }
}

/// Call `f` with the flattened id and kind of every block, inside subsystems too.
fn each_block(blocks: &mut [Block], prefix: &str, f: &mut dyn FnMut(&str, &mut BlockKind)) {
    for b in blocks {
        let id = format!("{prefix}{}", b.id);
        if let BlockKind::Subsystem { blocks, .. } = &mut b.kind {
            each_block(blocks, &format!("{id}{PATH_SEP}"), f);
        } else {
            f(&id, &mut b.kind);
        }
    }
}

/// Set the controls of `m` to the settings they started from in the recorded run.
fn start_settings(m: &mut Model, h: &Header) {
    let at: std::collections::HashMap<&str, f64> = h.points.iter().filter_map(|p| p.setting.map(|s| (p.block.as_str(), s))).collect();
    each_block(&mut m.blocks, "", &mut |id, k| {
        let Some(&s) = at.get(id) else { return };
        match k {
            BlockKind::Knob { value, .. } | BlockKind::Slider { value, .. } => *value = s,
            BlockKind::Toggle { value, .. } => *value = s != 0.0,
            _ => {}
        }
    });
}

/// A short fingerprint of a model (FNV-1a of its JSON), to tell whether a replay runs the
/// model that was recorded. The settings of the controls (which the editor keeps as the
/// dashboard moves them, and which the recording holds) and the dashboard are left out.
pub fn model_hash(m: &Model) -> String {
    let mut m = m.clone();
    m.dashboard = None;
    each_block(&mut m.blocks, "", &mut |_, k| match k {
        BlockKind::Knob { value, .. } | BlockKind::Slider { value, .. } => *value = 0.0,
        BlockKind::Toggle { value, .. } => *value = false,
        _ => {}
    });
    let s = serde_json::to_string(&m).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn encode(v: &[f64]) -> Vec<Value> {
    v.iter()
        .map(|&x| {
            if x.is_finite() {
                json!(x)
            } else if x.is_nan() {
                json!("NaN")
            } else if x > 0.0 {
                json!("Inf")
            } else {
                json!("-Inf")
            }
        })
        .collect()
}

fn decode(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => match s.as_str() {
            "NaN" => Some(f64::NAN),
            "Inf" => Some(f64::INFINITY),
            "-Inf" => Some(f64::NEG_INFINITY),
            _ => None,
        },
        _ => None,
    }
}

/// A point as a recording's header has it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedPoint {
    pub block: String,
    pub kind: String,
    pub input: bool,
    pub names: Vec<String>,
    pub served: bool,
    /// The setting a control started from.
    pub setting: Option<f64>,
}

/// The header of a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub model: String,
    pub dt: f64,
    pub model_hash: String,
    pub points: Vec<RecordedPoint>,
    /// The model as the run started (recordings made before round 16 have none).
    pub recorded: Option<Box<Model>>,
}

enum Line {
    Event(u64, usize, Vec<f64>),
    Update(u64, Box<Model>),
    End(u64),
}

/// A recording being read, line by line.
pub struct Recording {
    reader: Box<dyn BufRead + Send>,
    pub header: Header,
    next: Option<Line>,
    line_no: usize,
    /// The last step: the `end` line's, else (a recording cut off) the last event's.
    end: Option<u64>,
    last_k: u64,
    events: u64,
    updates: u64,
    error: Option<String>,
}

impl Recording {
    /// Open a recording file.
    pub fn open(path: &str) -> Result<Recording, String> {
        let f = File::open(path).map_err(|e| format!("cannot read the recording {path}: {e}"))?;
        Recording::from_reader(Box::new(BufReader::new(f)))
    }

    /// A recording from its text (as a recording in memory gives it).
    pub fn from_text(text: String) -> Result<Recording, String> {
        Recording::from_reader(Box::new(std::io::Cursor::new(text.into_bytes())))
    }

    pub fn from_reader(mut reader: Box<dyn BufRead + Send>) -> Result<Recording, String> {
        let mut first = String::new();
        reader.read_line(&mut first).map_err(|e| format!("cannot read the recording: {e}"))?;
        let h: Value = serde_json::from_str(first.trim()).map_err(|_| "this is not a Numera recording (.nrec)".to_string())?;
        let version = h.get("numera_recording").and_then(Value::as_u64).ok_or("this is not a Numera recording (.nrec)")?;
        if version > VERSION {
            return Err(format!("this recording has format {version}; this Numera reads format {VERSION} (update Numera)"));
        }
        let points = h
            .get("points")
            .and_then(Value::as_array)
            .ok_or("the recording has no points")?
            .iter()
            .map(|p| RecordedPoint {
                block: p.get("block").and_then(Value::as_str).unwrap_or_default().to_string(),
                kind: p.get("type").and_then(Value::as_str).unwrap_or_default().to_string(),
                input: p.get("input").and_then(Value::as_bool).unwrap_or(false),
                names: p.get("names").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.as_str().map(String::from)).collect()).unwrap_or_default(),
                served: p.get("served").and_then(Value::as_bool).unwrap_or(false),
                setting: p.get("setting").and_then(Value::as_f64),
            })
            .collect();
        let header = Header {
            model: h.get("model").and_then(Value::as_str).unwrap_or_default().to_string(),
            dt: h.get("dt").and_then(Value::as_f64).ok_or("the recording has no step size (dt)")?,
            model_hash: h.get("model_hash").and_then(Value::as_str).unwrap_or_default().to_string(),
            points,
            recorded: h.get("recorded_model").filter(|m| m.is_object()).and_then(|m| serde_json::from_value(m.clone()).ok()).map(Box::new),
        };
        let mut r = Recording { reader, header, next: None, line_no: 1, end: None, last_k: 0, events: 0, updates: 0, error: None };
        r.advance();
        Ok(r)
    }

    /// Read the next line into `next` (None at the end, or after an `end` line).
    fn advance(&mut self) {
        self.next = None;
        let mut s = String::new();
        loop {
            s.clear();
            match self.reader.read_line(&mut s) {
                Ok(0) => return,
                Ok(_) => {}
                Err(e) => {
                    self.error = Some(format!("cannot read the recording: {e}"));
                    return;
                }
            }
            self.line_no += 1;
            if !s.trim().is_empty() {
                break;
            }
        }
        match self.parse(s.trim()) {
            Ok(l) => {
                match &l {
                    Line::Event(k, ..) | Line::Update(k, _) => self.last_k = self.last_k.max(*k),
                    Line::End(k) => self.end = Some(*k),
                }
                self.next = Some(l);
            }
            // a line cut off at the end (a run that crashed) ends the recording; any other bad line is an error
            Err(e) => self.error = Some(format!("line {} of the recording: {e}", self.line_no)),
        }
    }

    fn parse(&self, s: &str) -> Result<Line, String> {
        let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
        if let Some(e) = v.get("end").and_then(Value::as_u64) {
            return Ok(Line::End(e));
        }
        let k = v.get("k").and_then(Value::as_u64).ok_or("no step `k`")?;
        if let Some(m) = v.get("update") {
            let m: Model = serde_json::from_value(m.clone()).map_err(|e| format!("the parameter change does not read: {e}"))?;
            return Ok(Line::Update(k, Box::new(m)));
        }
        let p = v.get("p").and_then(Value::as_u64).ok_or("no point `p`")? as usize;
        if p >= self.header.points.len() {
            return Err(format!("point {p} is not in the header"));
        }
        let vals = v.get("v").and_then(Value::as_array).ok_or("no values `v`")?.iter().map(decode).collect::<Option<Vec<f64>>>().ok_or("a value is not a number")?;
        Ok(Line::Event(k, p, vals))
    }

    /// The values that step `k` takes in; `map` gives the model's point of each recorded one.
    fn feed(&mut self, k: u64, inbox: &mut LiveInbox, map: &[Option<usize>]) {
        while let Some(Line::Event(ek, p, _)) = &self.next {
            if *ek > k {
                break;
            }
            let p = *p;
            if let Some(Line::Event(_, _, v)) = self.next.take() {
                if let Some(&Some(q)) = map.get(p) {
                    inbox.set(q, &v);
                }
                self.events += 1;
            }
            self.advance();
        }
    }

    /// The parameter change the run took after step `k`, if any.
    fn update_at(&mut self, k: u64) -> Option<Box<Model>> {
        match &self.next {
            Some(Line::Update(uk, _)) if *uk <= k => {}
            _ => return None,
        }
        let m = match self.next.take() {
            Some(Line::Update(_, m)) => m,
            _ => unreachable!(),
        };
        self.updates += 1;
        self.advance();
        Some(m)
    }

    /// Has the replay reached the recording's last step?
    fn done_at(&self, k: u64) -> bool {
        match (self.end, &self.next) {
            (Some(e), _) => k >= e,
            (None, None) => k >= self.last_k,
            _ => false,
        }
    }
}

/// What a recording holds, read through without replaying it (line by line).
pub fn info(path: &str) -> Result<Value, String> {
    let mut r = Recording::open(path)?;
    let (mut events, mut updates) = (0u64, 0u64);
    while let Some(l) = r.next.take() {
        match l {
            Line::Event(..) => events += 1,
            Line::Update(..) => updates += 1,
            Line::End(_) => break,
        }
        r.advance();
    }
    if let Some(e) = r.error.take() {
        return Err(e);
    }
    let steps = r.end.unwrap_or(r.last_k);
    let h = &r.header;
    Ok(json!({
        "model": h.model,
        "dt": h.dt,
        "steps": steps,
        "duration": steps as f64 * h.dt,
        "events": events,
        "updates": updates,
        "complete": r.end.is_some(),
        "points": h.points.iter().map(|p| json!({ "block": p.block, "type": p.kind, "input": p.input, "names": p.names, "served": p.served })).collect::<Vec<_>>(),
    }))
}

/// The [`LiveIo`] of a replay: serves the points the recorded run served, hands over the
/// recorded values at their steps, and sends nothing.
struct ReplayIo {
    rec: Rc<RefCell<Recording>>,
    dt: f64,
    /// The model's point of each recorded point (None: not in the model).
    map: Vec<Option<usize>>,
    /// What of the recording the model does not use, or has no recording of.
    notes: Vec<String>,
}

/// A control keeps its setting when a recording has nothing for it.
fn is_control(k: &BlockKind) -> bool {
    matches!(k, BlockKind::Knob { .. } | BlockKind::Slider { .. } | BlockKind::Toggle { .. } | BlockKind::PushButton { .. })
}

impl LiveIo for ReplayIo {
    /// The points are matched by block: a changed model may have its points in another order,
    /// more outputs or controls, and fewer points; each input it has needs its recording, of the
    /// same kind and width ("the inputs fit").
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        let rec = self.rec.borrow();
        let h = &rec.header;
        if (h.dt - self.dt).abs() > 1e-12 * self.dt.abs() {
            return Err(format!("the recording was made with a step of {} s, the model has {} s", h.dt, self.dt));
        }
        let differ = |what: String| Err(format!("the recording was made with another model (`{}`) and its inputs do not fit this one: {what}", h.model));
        let mut served = vec![false; points.len()];
        let mut map = vec![None; h.points.len()];
        let mut unused = Vec::new();
        for (ri, r) in h.points.iter().enumerate() {
            let Some(pi) = points.iter().position(|p| p.block == r.block && p.input == r.input) else {
                if r.input && r.served {
                    unused.push(format!("`{}`", r.block));
                }
                continue;
            };
            let p = &points[pi];
            if p.kind.type_name() != r.kind {
                return differ(format!("`{}` is a {} in the model and a {} in the recording", p.block, p.kind.type_name(), r.kind));
            }
            if p.input && p.names.len() != r.names.len() {
                return differ(format!("`{}` has {} values in the model and {} in the recording", p.block, p.names.len(), r.names.len()));
            }
            map[ri] = Some(pi);
            served[pi] = r.served;
        }
        let mut kept = Vec::new();
        for (pi, p) in points.iter().enumerate().filter(|(_, p)| p.input) {
            if map.contains(&Some(pi)) {
                continue;
            }
            if !is_control(&p.kind) {
                return differ(format!("the recording has nothing for the input `{}`", p.block));
            }
            kept.push(format!("`{}`", p.block));
        }
        if !unused.is_empty() {
            self.notes.push(format!("the recording's {} {} not in the model", unused.join(", "), if unused.len() == 1 { "is" } else { "are" }));
        }
        if !kept.is_empty() {
            let one = kept.len() == 1;
            self.notes.push(format!("{} {} not recorded and {}", kept.join(", "), if one { "was" } else { "were" }, if one { "keeps its setting" } else { "keep their settings" }));
        }
        drop(rec);
        self.map = map;
        Ok(served)
    }

    fn read(&mut self, t: f64, inbox: &mut LiveInbox) {
        let k = (t / self.dt).round() as u64;
        self.rec.borrow_mut().feed(k, inbox, &self.map);
    }

    fn write(&mut self, _t: f64, _point: usize, _values: &[f64]) {}

    fn error(&mut self) -> Option<String> {
        self.rec.borrow_mut().error.take()
    }
}

/// Run `model` on a recording, as fast as possible: no connection is opened and nothing is
/// sent. `opts.keep` sets how many seconds of results are kept; its speed and duration are
/// not used (the replay ends at the recording's last step). `control` is called after every
/// point as in a real-time run (it may stop the replay early). `RtStats::note` says when the
/// model is not the one recorded (its parameters differ).
///
/// A changed model replays as long as its inputs fit the recording (see [`LiveIo::open`] of the
/// replay: matched by block). The parameter changes made during the recorded run are applied to
/// the blocks the model has as they were recorded; a change to a block the model changed itself
/// is left out (the note counts them).
pub fn replay(model: &Model, recording: Recording, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control) -> Result<(SimResult, RtStats), String> {
    let same = recording.header.model_hash.is_empty() || recording.header.model_hash == model_hash(model);
    replay_with(model, recording, opts, control, same)
}

/// Replay the model a recording was made with (kept in its header; None for a recording made
/// before round 16): the recorded run, to compare a changed model's replay with.
pub fn replay_recorded(recording: Recording, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control) -> Option<Result<(SimResult, RtStats), String>> {
    let model = recording.header.recorded.clone()?;
    Some(replay_with(&model, recording, opts, control, true))
}

fn replay_with(model: &Model, recording: Recording, opts: &RealTime, control: &mut dyn FnMut(&SimResult, &RtStats) -> Control, same: bool) -> Result<(SimResult, RtStats), String> {
    // the controls start where they started in the recorded run (the editor may have kept a later setting)
    let mut started = model.clone();
    start_settings(&mut started, &recording.header);
    let model = &started;
    // for a changed model: the recorded model before each parameter change, and the model run
    let mut recorded = if same { None } else { recording.header.recorded.as_deref().and_then(|m| serde_json::to_value(m).ok()) };
    let mut running = serde_json::to_value(model).unwrap_or(Value::Null);
    let (mut carried, mut left_out) = (0usize, 0usize);
    let rec = Rc::new(RefCell::new(recording));
    let mut io = ReplayIo { rec: rec.clone(), dt: model.dt, map: Vec::new(), notes: Vec::new() };
    let fast = RealTime { speed: f64::INFINITY, duration: Some(f64::INFINITY), keep: opts.keep };
    let dt = model.dt;
    let mut ctl = |r: &SimResult, s: &RtStats| -> Control {
        let k = r.t.last().map(|t| (t / dt).round() as u64).unwrap_or(0);
        let user = control(r, s);
        if matches!(user, Control::Stop) || rec.borrow().done_at(k) {
            return Control::Stop;
        }
        let Some(m) = rec.borrow_mut().update_at(k) else { return user };
        if same {
            return Control::Update(m);
        }
        let Some(before) = recorded.as_mut() else {
            left_out += 1;
            return user;
        };
        let after = serde_json::to_value(&*m).unwrap_or(Value::Null);
        let (c, l) = carry(before, &after, &mut running);
        *before = after;
        carried += c;
        left_out += l;
        if c == 0 {
            return user;
        }
        match serde_json::from_value::<Model>(running.clone()) {
            Ok(m) => Control::Update(Box::new(m)),
            Err(_) => user,
        }
    };
    let (r, mut stats) = crate::realtime::simulate_realtime_with(model, &fast, &mut ctl, Some(&mut io), None)?;
    if let Some(e) = rec.borrow_mut().error.take() {
        return Err(e);
    }
    let rec = rec.borrow();
    stats.replay_events = rec.events;
    stats.replay_updates = rec.updates;
    stats.live_sent = 0; // the replay's outputs went nowhere
    let mut notes = Vec::new();
    if !same {
        notes.push("the model is not the one recorded (its parameters or blocks changed), so the signals may differ".to_string());
    }
    notes.append(&mut io.notes);
    if carried + left_out > 0 && !same {
        notes.push(match (carried, left_out) {
            (c, 0) => format!("{c} recorded parameter change{} applied", if c == 1 { " was" } else { "s were" }),
            (c, l) => format!("{c} recorded parameter change{} applied and {l} left out (their blocks changed in the model{})", if c == 1 { " was" } else { "s were" }, if rec.header.recorded.is_none() { ", or the recording holds no model" } else { "" }),
        });
    }
    if let Some(n) = stats.note.take() {
        notes.push(n);
    }
    stats.note = (!notes.is_empty()).then(|| notes.join("; "));
    Ok((r, stats))
}

/// For each signal of `new` (in its order): the largest difference from the same signal of
/// `old` over the steps both have; NaN for a signal `old` does not have.
pub fn difference(new: &SimResult, old: &SimResult) -> Vec<f64> {
    new.signals
        .iter()
        .map(|(name, v)| match old.signals.get(name) {
            Some(w) => v.iter().zip(w).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max),
            None => f64::NAN,
        })
        .collect()
}

/// Carry the parameter changes from `before` to `after` (the recorded model, as JSON) over to
/// `running` (the model replayed): a block is changed where `running` has it as `before` had it
/// (by id, inside subsystems too). Returns the number of blocks changed and left out.
fn carry(before: &Value, after: &Value, running: &mut Value) -> (usize, usize) {
    let blocks = |v: &Value| v.get("blocks").and_then(Value::as_array).cloned().unwrap_or_default();
    let id = |b: &Value| b.get("id").and_then(Value::as_str).map(String::from);
    let old = blocks(before);
    let (mut carried, mut left_out) = (0, 0);
    for nb in blocks(after) {
        let Some(bid) = id(&nb) else { continue };
        let ob = old.iter().find(|b| id(b).as_deref() == Some(&bid));
        if ob.is_some_and(|ob| same_block(ob, &nb, true)) {
            continue;
        }
        let Some(rb) = running.get_mut("blocks").and_then(Value::as_array_mut).and_then(|v| v.iter_mut().find(|b| id(b).as_deref() == Some(&bid))) else {
            left_out += 1;
            continue;
        };
        match ob {
            Some(ob) if same_block(rb, ob, true) => {
                *rb = nb;
                carried += 1;
            }
            // a subsystem whose own keys are as recorded: its blocks one by one
            Some(ob) if nb.get("blocks").is_some() && rb.get("blocks").is_some() && same_block(ob, &nb, false) && same_block(rb, ob, false) => {
                let (c, l) = carry(ob, &nb, rb);
                carried += c;
                left_out += l;
            }
            _ => left_out += 1,
        }
    }
    (carried, left_out)
}

/// A recording as data: the time of every step and, for each served input, its values as the
/// steps used them (held from one message to the next). Before its first message a control
/// has the setting it started from and any other input NaN (nothing measured yet).
pub struct RecordedData {
    pub header: Header,
    /// k·dt for k = 0 … the last step.
    pub t: Vec<f64>,
    /// (column name, values per step): `block` for a point with one value, `block_name` for
    /// each signal of a CAN or serial block and `block_k` for each element of a vector.
    pub columns: Vec<(String, Vec<f64>)>,
    pub events: u64,
    pub updates: u64,
    pub complete: bool,
}

/// Read a recording into [`RecordedData`] (line by line; the data itself is one value per step
/// and column).
pub fn read_data(mut r: Recording) -> Result<RecordedData, String> {
    let h = r.header.clone();
    // the columns of each served input point
    let mut cols: Vec<(String, Vec<f64>)> = Vec::new();
    let mut first: Vec<Option<usize>> = vec![None; h.points.len()];
    let mut cur: Vec<f64> = Vec::new();
    for (i, p) in h.points.iter().enumerate().filter(|(_, p)| p.input && p.served) {
        first[i] = Some(cols.len());
        let n = p.names.len().max(1);
        for (j, name) in p.names.iter().enumerate().take(n) {
            let col = if n == 1 {
                p.block.clone()
            } else if name.starts_with("value[") {
                format!("{}_{}", p.block, j + 1)
            } else {
                format!("{}_{name}", p.block)
            };
            cols.push((col, Vec::new()));
            cur.push(p.setting.unwrap_or(f64::NAN));
        }
    }
    let mut rows = 0usize; // rows filled so far: steps 0 … rows-1
    let fill = |cols: &mut Vec<(String, Vec<f64>)>, cur: &[f64], upto: usize, rows: &mut usize| {
        if upto > *rows {
            for (c, v) in cols.iter_mut().zip(cur) {
                c.1.resize(upto, *v);
            }
            *rows = upto;
        }
    };
    let (mut events, mut updates) = (0u64, 0u64);
    while let Some(l) = r.next.take() {
        match l {
            Line::Event(k, p, v) => {
                // the steps before k keep the old values; step k takes the new one
                fill(&mut cols, &cur, k as usize, &mut rows);
                if let Some(c0) = first[p] {
                    for (j, x) in v.iter().enumerate() {
                        if let Some(slot) = cur.get_mut(c0 + j) {
                            *slot = *x;
                        }
                    }
                }
                events += 1;
            }
            Line::Update(..) => updates += 1,
            Line::End(_) => break,
        }
        r.advance();
    }
    if let Some(e) = r.error.take() {
        return Err(e);
    }
    let last = r.end.unwrap_or(r.last_k) as usize;
    fill(&mut cols, &cur, last + 1, &mut rows);
    let t = (0..rows.max(last + 1)).map(|k| k as f64 * h.dt).collect();
    Ok(RecordedData { complete: r.end.is_some(), header: h, t, columns: cols, events, updates })
}
