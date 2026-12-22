//! The computer's side of live tuning: a thread that talks to the board
//! ([`numera_sim::firmware::tuning`] describes the protocol).

use crate::serial::Channel;
use numera_sim::firmware::tuning::{frame, unframe, TuningInfo, MAX_WATCHED};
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
    writes: BTreeMap<usize, Write>,
    /// A new choice of signals that the thread has not handled yet.
    new_watch: bool,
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
            writes: BTreeMap::new(),
            new_watch: true,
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
