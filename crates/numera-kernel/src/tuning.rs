//! The computer's side of live tuning: a thread that talks to the board
//! ([`numera_sim::firmware::tuning`] describes the protocol).

use crate::serial::Channel;
use numera_sim::firmware::tuning::{frame, unframe, TuningInfo, CAPTURE_SIGNALS, MAX_WATCHED};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Ask again if there is no answer for so long.
const PATIENCE: Duration = Duration::from_millis(400);
/// Give up on a new connection, and call an existing one lost, after so long.
const SILENCE: Duration = Duration::from_secs(3);
const TRIES: u32 = 6;
/// Parameters that are asked for at the same time.
const READS: usize = 8;
/// The signals that are kept, in seconds and in messages.
const KEEP_SECONDS: f64 = 120.0;
const KEEP_POINTS: usize = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Connected,
    /// No answers at the moment; a board that answers again is used again.
    Lost,
    /// Over; see [`State::error`].
    Ended,
}

/// When a capture starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// At once.
    None,
    Rising,
    Falling,
    Either,
}

/// What to capture on the board.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureSettings {
    /// Indices in [`TuningInfo::signals`].
    pub signals: Vec<usize>,
    /// Samples in all.
    pub depth: usize,
    /// Samples before the trigger.
    pub pre: usize,
    /// Steps between two samples.
    pub every: u32,
    pub edge: Edge,
    /// The signal that triggers, and the level it crosses.
    pub trigger: usize,
    pub level: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CaptureStatus {
    /// Sent to the board, not confirmed yet.
    Arming,
    /// Waiting for the trigger.
    Armed,
    Triggered,
    /// Complete on the board; the samples are on their way.
    Fetching,
    Done,
    Refused,
}

pub struct Capture {
    pub settings: CaptureSettings,
    pub status: CaptureStatus,
    /// Seconds since the board started, at the trigger.
    pub trigger_time: Option<f64>,
    /// The samples, the oldest first; `None` until it arrived.
    pub samples: Vec<Option<Vec<f32>>>,
}

impl Capture {
    pub fn received(&self) -> usize {
        self.samples.iter().filter(|s| s.is_some()).count()
    }
    /// Seconds from the trigger of sample `k`.
    pub fn time(&self, k: usize, dt: f64) -> f64 {
        (k as f64 - self.settings.pre as f64) * self.settings.every as f64 * dt
    }
}

struct Write {
    value: f64,
    sent: Option<Instant>,
    tries: u32,
}

/// What is known about the board.
pub struct State {
    pub status: Status,
    pub error: Option<String>,
    /// The values on the board, once they are known.
    pub values: Vec<Option<f64>>,
    /// Why the last change of a parameter failed.
    pub failed: BTreeMap<usize, String>,
    /// How often the board started again during the connection.
    pub restarts: u32,
    /// The model on the board stopped in its fault state: the code and the step.
    pub fault: Option<(u8, u64)>,
    /// The signals in `data`, as indices in [`TuningInfo::signals`].
    pub watched: Vec<usize>,
    /// Seconds since the board started, and the watched signals at these times.
    pub t: VecDeque<f64>,
    pub data: VecDeque<Vec<f32>>,
    /// Seconds between two points.
    pub period: f64,
    /// The last capture asked for.
    pub capture: Option<Capture>,
    writes: BTreeMap<usize, Write>,
    /// A new choice of signals that the thread has not handled yet.
    new_watch: bool,
    /// A new capture (or its end) that the thread has not handled yet.
    new_capture: bool,
}

impl State {
    /// Changes that the board has not confirmed yet.
    pub fn pending(&self, parameter: usize) -> bool {
        self.writes.contains_key(&parameter)
    }
    pub fn busy(&self) -> bool {
        !self.writes.is_empty()
    }
    /// Are the values of all parameters known?
    pub fn complete(&self) -> bool {
        self.values.iter().all(Option::is_some)
    }
}

struct Shared {
    info: TuningInfo,
    state: Mutex<State>,
    stop: AtomicBool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A connection to a board. Dropping it ends the connection; the program on the board goes on.
pub struct Session {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn open(info: TuningInfo, port: &str) -> Result<Session, String> {
        let port = Channel::open(port, info.baud)?;
        let watched = info.first_choice();
        let state = State {
            status: Status::Connecting,
            error: None,
            values: vec![None; info.parameters.len()],
            failed: BTreeMap::new(),
            restarts: 0,
            fault: None,
            period: period(&info, watched.len()).1,
            watched,
            t: VecDeque::new(),
            data: VecDeque::new(),
            capture: None,
            writes: BTreeMap::new(),
            new_watch: true,
            new_capture: false,
        };
        let shared = Arc::new(Shared { info, state: Mutex::new(state), stop: AtomicBool::new(false) });
        let mine = shared.clone();
        let thread = std::thread::Builder::new()
            .name("numera-tuning".into())
            .spawn(move || {
                let end = Link::new(&mine, port).run();
                let mut s = mine.state();
                s.status = Status::Ended;
                s.error = end.err();
            })
            .map_err(|e| format!("cannot start live tuning: {e}"))?;
        Ok(Session { shared, thread: Some(thread) })
    }

    pub fn info(&self) -> &TuningInfo {
        &self.shared.info
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state()
    }

    /// Change a parameter on the board.
    pub fn write(&self, parameter: usize, value: f64) -> Result<(), String> {
        if parameter >= self.info().parameters.len() || !value.is_finite() {
            return Err("no such parameter, or not a number".into());
        }
        let mut s = self.state();
        s.failed.remove(&parameter);
        s.writes.insert(parameter, Write { value, sent: None, tries: 0 });
        Ok(())
    }

    /// Choose the signals to show.
    pub fn watch(&self, signals: &[usize]) -> Result<(), String> {
        let mut chosen: Vec<usize> = Vec::new();
        for s in signals {
            if *s >= self.info().signals.len() {
                return Err("no such signal".into());
            }
            if !chosen.contains(s) {
                chosen.push(*s);
            }
        }
        if chosen.len() > MAX_WATCHED {
            return Err(format!("at most {MAX_WATCHED} signals can be shown at the same time"));
        }
        let mut s = self.state();
        if s.watched != chosen {
            s.period = period(self.info(), chosen.len()).1;
            s.watched = chosen;
            s.t.clear();
            s.data.clear();
            s.new_watch = true;
        }
        Ok(())
    }
}

impl Session {
    /// Capture signals on the board at up to the full step rate; `None` ends a capture.
    pub fn capture(&self, settings: Option<CaptureSettings>) -> Result<(), String> {
        let info = self.info();
        if let Some(c) = &settings {
            let n = c.signals.len();
            if n == 0 || n > CAPTURE_SIGNALS {
                return Err(format!("a capture takes 1 to {CAPTURE_SIGNALS} signals"));
            }
            if c.signals.iter().chain([&c.trigger]).any(|k| *k >= info.signals.len()) {
                return Err("no such signal".into());
            }
            if c.depth < 2 || c.depth > 0xFFFF || c.depth * n > info.capture_values {
                return Err(format!(
                    "the board keeps {} values for a capture: at most {} samples of {n} signal{}",
                    info.capture_values,
                    (info.capture_values / n).min(0xFFFF),
                    if n == 1 { "" } else { "s" }
                ));
            }
            if c.pre >= c.depth {
                return Err("the samples before the trigger must be fewer than all samples".into());
            }
            if c.every == 0 || c.every > 0xFFFF {
                return Err("a sample every 1 to 65535 steps".into());
            }
            if c.edge != Edge::None && !c.level.is_finite() {
                return Err("the trigger level must be a number".into());
            }
        }
        let mut s = self.state();
        s.capture = settings.map(|settings| Capture { samples: vec![None; settings.depth], settings, status: CaptureStatus::Arming, trigger_time: None });
        s.new_capture = true;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Steps and seconds between two messages with `n` signals: as often as 60% of the serial
/// port's speed allows (UDP: no limit), and at most 500 times per second.
fn period(info: &TuningInfo, n: usize) -> (u32, f64) {
    let bits = 10.0 * (16 + 8 * n) as f64;
    let seconds = if info.baud == 0 { 0.002 } else { (bits / (0.6 * info.baud as f64)).max(0.002) };
    let steps = (seconds / info.dt - 1e-6).ceil().max(1.0);
    (steps as u32, steps * info.dt)
}

struct Link<'a> {
    shared: &'a Shared,
    port: Channel,
    started: Instant,
    /// The last intact line from the board.
    heard: Option<Instant>,
    asked: Option<Instant>,
    /// Number of this connection. The board forgets it when it restarts.
    id: u16,
    connected: bool,
    /// The board's last step number, and the steps before its counter (32 bits) began again.
    step: Option<u32>,
    turns: u64,
    unread: BTreeSet<usize>,
    reading: BTreeMap<usize, Instant>,
    /// The current request for signals: its number, when it was sent, and if it was accepted.
    request: u8,
    requested: Option<Instant>,
    accepted: bool,
    /// The last message with signals.
    shown: Instant,
    /// The number of the current capture request, the last time it was asked about, and the
    /// samples asked for: when, and in which order (the board answers in order, so an answer to
    /// a later request means that the earlier ones or their answers got lost).
    capture: u8,
    capture_asked: Option<Instant>,
    fetching: BTreeMap<usize, (Instant, u64)>,
    fetch_order: u64,
}

/// Any number but 0.
fn random_id() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    (std::collections::hash_map::RandomState::new().build_hasher().finish() as u16).max(1)
}

fn number(text: &str, from: usize, digits: usize) -> Option<u64> {
    u64::from_str_radix(text.get(from..from + digits)?, 16).ok()
}

impl<'a> Link<'a> {
    fn new(shared: &'a Shared, port: Channel) -> Link<'a> {
        let now = Instant::now();
        Link {
            shared,
            port,
            started: now,
            heard: None,
            asked: None,
            id: random_id(),
            connected: false,
            step: None,
            turns: 0,
            unread: (0..shared.info.parameters.len()).collect(),
            reading: BTreeMap::new(),
            request: 0,
            requested: None,
            accepted: false,
            shown: now,
            capture: 0,
            capture_asked: None,
            fetching: BTreeMap::new(),
            fetch_order: 0,
        }
    }

    fn send(&mut self, text: &str) -> Result<(), String> {
        self.port.write(frame(text).as_bytes())
    }

    /// Talk to the board until the user stops or it cannot go on.
    fn run(mut self) -> Result<(), String> {
        let mut buffer = [0u8; 1024];
        let mut line: Vec<u8> = Vec::new();
        while !self.shared.stop.load(Ordering::Relaxed) {
            let n = self.port.read(&mut buffer, Duration::from_millis(10))?;
            for &c in &buffer[..n] {
                if c != b'\n' {
                    // text that is not ours can be endless
                    if line.len() < 1000 {
                        line.push(c);
                    }
                    continue;
                }
                if let Some(text) = std::str::from_utf8(&line).ok().and_then(unframe) {
                    self.hear(text)?;
                }
                line.clear();
            }
            self.ask()?;
        }
        // let the board be quiet again; it does not matter if this gets lost
        let _ = self.send("s0000000000");
        Ok(())
    }

    /// Handle an intact line from the board.
    fn hear(&mut self, text: &str) -> Result<(), String> {
        let now = Instant::now();
        let info = &self.shared.info;
        if text.starts_with('i') {
            let (Some(version), Some(id)) = (number(text, 1, 8), number(text, 17, 4)) else { return Ok(()) };
            if version != info.version as u64 {
                return Err(if self.heard.is_some() {
                    "The board now runs another program. Connect again if it belongs to this model.".into()
                } else {
                    "The board runs another program, or another version of this model. Generate the code again, build it and flash it.".into()
                });
            }
            self.heard = Some(now);
            let ours = id == self.id as u64;
            if self.connected && !ours {
                self.restarted();
            }
            self.connected = ours;
            if ours {
                self.shared.state().status = Status::Connected;
            }
            return Ok(());
        }
        if !self.connected {
            return Ok(()); // not sure yet that this is our program
        }
        self.heard = Some(now);
        let mut s = self.shared.state();
        s.status = Status::Connected;
        match text.as_bytes()[..] {
            [b'p', ..] => {
                let (Some(k), Some(bits)) = (number(text, 1, 4), number(text, 5, 16)) else { return Ok(()) };
                let (k, value) = (k as usize, f64::from_bits(bits));
                if k < s.values.len() {
                    s.values[k] = Some(value);
                    self.unread.remove(&k);
                    self.reading.remove(&k);
                    if s.writes.get(&k).is_some_and(|w| w.sent.is_some() && info.stored(w.value) == value) {
                        s.writes.remove(&k);
                    }
                }
            }
            [b'f', ..] => {
                if let (Some(code), Some(step)) = (number(text, 1, 2), number(text, 3, 8)) {
                    s.fault = Some((code as u8, step));
                }
            }
            [b'e', ..] => {
                if let Some(k) = number(text, 1, 4).map(|k| k as usize) {
                    if s.writes.get(&k).is_some_and(|w| w.sent.is_some()) {
                        s.writes.remove(&k);
                        s.failed.insert(k, "the board refuses this value".into());
                    }
                }
            }
            [b's', ..] => {
                if number(text, 1, 2) == Some(self.request as u64) && self.requested.is_some() && !s.new_watch {
                    self.accepted = true;
                    self.shown = now;
                }
            }
            [b't', ..] => {
                if number(text, 1, 2) == Some(self.capture as u64) {
                    if let Some(c) = s.capture.as_mut().filter(|c| c.status == CaptureStatus::Arming) {
                        c.status = if number(text, 3, 1) == Some(1) { CaptureStatus::Armed } else { CaptureStatus::Refused };
                        self.capture_asked = Some(now);
                    }
                }
            }
            [b'T', ..] => {
                let (Some(n), Some(state), Some(step)) = (number(text, 1, 2), number(text, 3, 1), number(text, 4, 8)) else { return Ok(()) };
                if n != self.capture as u64 {
                    return Ok(());
                }
                let t = self.board_time(step as u32) * info.dt;
                if let Some(c) = s.capture.as_mut() {
                    match (state, &c.status) {
                        // the board forgot it (it restarted, or the request got lost)
                        (0, CaptureStatus::Armed | CaptureStatus::Triggered | CaptureStatus::Fetching) => {
                            c.status = CaptureStatus::Arming;
                            c.samples.fill(None);
                            c.trigger_time = None;
                            self.capture_asked = None;
                        }
                        (2, CaptureStatus::Armed | CaptureStatus::Arming) => {
                            c.status = CaptureStatus::Triggered;
                            c.trigger_time = Some(t);
                        }
                        (3, CaptureStatus::Armed | CaptureStatus::Arming | CaptureStatus::Triggered) => {
                            c.status = CaptureStatus::Fetching;
                            c.trigger_time = Some(t);
                            self.fetching.clear();
                        }
                        _ => {}
                    }
                }
            }
            [b'b', ..] => {
                let (Some(n), Some(k)) = (number(text, 1, 2), number(text, 3, 4)) else { return Ok(()) };
                let Some(c) = s.capture.as_mut().filter(|c| n == self.capture as u64 && c.status == CaptureStatus::Fetching) else { return Ok(()) };
                let k = k as usize;
                if k >= c.samples.len() || text.len() != 7 + 8 * c.settings.signals.len() {
                    return Ok(());
                }
                let values: Option<Vec<f32>> = (0..c.settings.signals.len()).map(|j| number(text, 7 + 8 * j, 8).map(|b| f32::from_bits(b as u32))).collect();
                if let Some(values) = values {
                    c.samples[k] = Some(values);
                    if let Some((_, order)) = self.fetching.remove(&k) {
                        // ask again at once for what was asked before it
                        self.fetching.retain(|_, (_, o)| *o > order);
                    }
                    if c.samples.iter().all(Option::is_some) {
                        c.status = CaptureStatus::Done;
                    }
                }
            }
            [b'd', ..] => {
                let Some(step) = number(text, 1, 8) else { return Ok(()) };
                if !self.accepted || s.new_watch || text.len() != 9 + 8 * s.watched.len() {
                    return Ok(());
                }
                let values: Option<Vec<f32>> =
                    (0..s.watched.len()).map(|k| number(text, 9 + 8 * k, 8).map(|b| f32::from_bits(b as u32))).collect();
                let Some(values) = values else { return Ok(()) };
                self.shown = now;
                let step = step as u32;
                if let Some(last) = self.step.filter(|last| step < *last) {
                    if (step.wrapping_sub(last) as i32) < 0 {
                        self.asked = None; // has it restarted?
                        return Ok(());
                    }
                    self.turns += 1 << 32;
                }
                self.step = Some(step);
                let t = (self.turns + step as u64) as f64 * info.dt;
                s.t.push_back(t);
                s.data.push_back(values);
                while s.t.len() > KEEP_POINTS || s.t.front().is_some_and(|first| t - first > KEEP_SECONDS) {
                    s.t.pop_front();
                    s.data.pop_front();
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Steps since the board started, from its 32-bit count: as the last count was, give or
    /// take half its range.
    fn board_time(&self, step: u32) -> f64 {
        match self.step {
            Some(last) => (self.turns as i128 + last as i128 + step.wrapping_sub(last) as i32 as i128) as f64,
            None => step as f64,
        }
    }

    /// The board has started again, with the parameters of the program.
    fn restarted(&mut self) {
        let mut s = self.shared.state();
        s.restarts += 1;
        s.fault = None;
        s.values.fill(None);
        s.writes.clear();
        s.failed.clear();
        s.t.clear();
        s.data.clear();
        self.unread = (0..s.values.len()).collect();
        self.reading.clear();
        self.accepted = false;
        self.requested = None;
        self.asked = None;
        self.step = None;
        self.turns = 0;
        // a capture that is not complete starts again
        if let Some(c) = s.capture.as_mut().filter(|c| c.status != CaptureStatus::Done && c.status != CaptureStatus::Refused) {
            c.status = CaptureStatus::Arming;
            c.samples.fill(None);
            c.trigger_time = None;
            self.capture_asked = None;
        }
    }

    /// Send what is due.
    fn ask(&mut self) -> Result<(), String> {
        let now = Instant::now();
        let due = |t: Option<Instant>, wait: Duration| t.is_none_or(|t| now - t >= wait);
        if self.heard.is_some_and(|heard| now - heard > SILENCE) {
            self.shared.state().status = Status::Lost;
        }
        if !self.connected {
            if self.heard.is_none() && now - self.started > SILENCE {
                if self.shared.info.baud == 0 {
                    return Err("No answer from the program. Is it running, made by Generate C with live tuning on, and listening on this UDP port (--tuning)?".into());
                }
                return Err(format!(
                    "No answer from the board. Is this its port, is it running a program generated with live tuning on, and at {} bit/s?",
                    self.shared.info.baud
                ));
            }
            if due(self.asked, PATIENCE) {
                self.asked = Some(now);
                self.send(&format!("c{:04X}", self.id))?;
            }
            return Ok(());
        }
        if due(self.asked, Duration::from_secs(1)) {
            self.asked = Some(now);
            self.send("?")?;
        }
        let mut lines: Vec<String> = Vec::new();
        {
            let info = &self.shared.info;
            let mut s = self.shared.state();
            // changes go first
            let mut given_up = Vec::new();
            for (k, w) in s.writes.iter_mut() {
                if !due(w.sent, PATIENCE) {
                    continue;
                }
                if w.tries == TRIES {
                    given_up.push(*k);
                    continue;
                }
                w.tries += 1;
                w.sent = Some(now);
                lines.push(format!("w{:08X}{k:04X}{:016X}", info.version, w.value.to_bits()));
            }
            for k in given_up {
                // it may have arrived all the same
                s.writes.remove(&k);
                s.failed.insert(k, "the board did not confirm the change".into());
                self.unread.insert(k);
            }
            // signals
            if s.new_watch {
                s.new_watch = false;
                self.request = self.request.wrapping_add(1);
                self.accepted = false;
                self.requested = None;
            }
            if self.accepted && !s.watched.is_empty() && now - self.shown > Duration::from_secs_f64(1.0 + 2.0 * s.period) {
                self.accepted = false; // the board stopped sending
            }
            if !self.accepted && due(self.requested, PATIENCE) {
                self.requested = Some(now);
                let every = if s.watched.is_empty() { 0 } else { period(info, s.watched.len()).0 };
                let wanted: String = s.watched.iter().map(|k| format!("{:04X}", info.signals[*k].index)).collect();
                lines.push(format!("s{:02X}{every:08X}{wanted}", self.request));
            }
            // a capture
            if s.new_capture {
                s.new_capture = false;
                self.capture = self.capture.wrapping_add(1).max(1);
                self.capture_asked = None;
                self.fetching.clear();
                if s.capture.is_none() {
                    // it does not matter if this gets lost
                    lines.push(format!("t{:02X}{}", self.capture, "0".repeat(33)));
                }
            }
            if let Some(c) = &s.capture {
                let due_now = due(self.capture_asked, PATIENCE);
                match c.status {
                    CaptureStatus::Arming if due_now => {
                        let c = &c.settings;
                        let edge = match c.edge {
                            Edge::None => 0,
                            Edge::Rising => 1,
                            Edge::Falling => 2,
                            Edge::Either => 3,
                        };
                        let wanted: String = c.signals.iter().map(|k| format!("{:04X}", info.signals[*k].index)).collect();
                        lines.push(format!(
                            "t{:02X}{:04X}{:04X}{:04X}{edge:X}{:04X}{:016X}{wanted}",
                            self.capture,
                            c.depth,
                            c.pre,
                            c.every,
                            info.signals[c.trigger].index,
                            info.stored(c.level).to_bits()
                        ));
                        self.capture_asked = Some(now);
                    }
                    CaptureStatus::Armed | CaptureStatus::Triggered if due_now => {
                        lines.push(format!("q{:02X}", self.capture));
                        self.capture_asked = Some(now);
                    }
                    CaptureStatus::Fetching => {
                        // a few lines at a time over a serial port, so that its queue on the board does not overflow
                        let most = if info.baud == 0 { 64 } else { (info.baud as usize / 25_000).clamp(1, 16) };
                        self.fetching.retain(|_, (sent, _)| now - *sent < PATIENCE);
                        let missing: Vec<usize> = (0..c.samples.len()).filter(|k| c.samples[*k].is_none() && !self.fetching.contains_key(k)).collect();
                        for k in missing.into_iter().take(most.saturating_sub(self.fetching.len())) {
                            self.fetch_order += 1;
                            self.fetching.insert(k, (now, self.fetch_order));
                            lines.push(format!("g{:02X}{k:04X}", self.capture));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.reading.retain(|_, sent| now - *sent < PATIENCE);
        for k in &self.unread {
            if self.reading.len() >= READS {
                break;
            }
            if !self.reading.contains_key(k) {
                self.reading.insert(*k, now);
                lines.push(format!("r{k:04X}"));
            }
        }
        lines.iter().try_for_each(|l| self.send(l))
    }
}
