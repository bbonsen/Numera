//! An MQTT 3.1.1 client for live data (help "Connections").
//!
//! It connects with a user name and password, subscribes, publishes with QoS 0 and 1 and
//! the retain flag, keeps the connection alive and connects again by itself when the broker
//! goes away (subscriptions and unacknowledged QoS 1 messages are sent again). It runs on a
//! thread of its own: a simulation step only reads the newest message of a subscription and
//! queues messages to publish, and never waits for the network.
//!
//! `mqtt://` is plain; `mqtts://` is encrypted with TLS ([`crate::tls`]), the broker's
//! certificate and name always checked.

use crate::connections::{parse_address, Address, Connection};
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use crate::tls::Stream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The most messages waiting to be sent; beyond it the oldest QoS 0 ones are dropped.
const MAX_QUEUE: usize = 10_000;
/// The largest packet accepted from a broker.
const MAX_PACKET: usize = 1 << 20;

// ---------------------------------------------------------------- packets

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    let mut n = body.len();
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

/// A packet's first byte, its body and its length in the buffer.
type Split<'a> = Option<(u8, &'a [u8], usize)>;

/// A whole packet at the start of `buf`, or `None` if it has not all arrived.
fn split_packet(buf: &[u8]) -> Result<Split<'_>, String> {
    if buf.is_empty() {
        return Ok(None);
    }
    let (mut len, mut mult, mut i) = (0usize, 1usize, 1usize);
    loop {
        let Some(&b) = buf.get(i) else { return Ok(None) };
        len += (b & 0x7f) as usize * mult;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        mult *= 128;
        if i > 4 {
            return Err("the broker sent a damaged packet".into());
        }
    }
    if len > MAX_PACKET {
        return Err("the broker sent a packet larger than 1 MB".into());
    }
    if buf.len() < i + len {
        return Ok(None);
    }
    Ok(Some((buf[0], &buf[i..i + len], i + len)))
}

fn read_str(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = u16::from_be_bytes([*b.first()?, *b.get(1)?]) as usize;
    Some((b.get(2..2 + n)?, b.get(2 + n..)?))
}

fn connect_packet(o: &Options) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, b"MQTT");
    b.push(4);
    let mut flags = 0u8;
    if o.clean_session {
        flags |= 0x02;
    }
    if o.username.is_some() {
        flags |= 0x80;
        if o.password.is_some() {
            flags |= 0x40;
        }
    }
    b.push(flags);
    b.extend_from_slice(&o.keep_alive.to_be_bytes());
    put_str(&mut b, o.client_id.as_bytes());
    if let Some(u) = &o.username {
        put_str(&mut b, u.as_bytes());
        if let Some(p) = &o.password {
            put_str(&mut b, p.as_bytes());
        }
    }
    packet(0x10, &b)
}

fn publish_packet(topic: &str, payload: &[u8], qos: u8, retain: bool, dup: bool, pid: u16) -> Vec<u8> {
    let mut b = Vec::with_capacity(topic.len() + payload.len() + 4);
    put_str(&mut b, topic.as_bytes());
    if qos > 0 {
        b.extend_from_slice(&pid.to_be_bytes());
    }
    b.extend_from_slice(payload);
    packet(0x30 | (dup as u8) << 3 | qos << 1 | retain as u8, &b)
}

fn subscribe_packet(pid: u16, subs: &[(String, u8)]) -> Vec<u8> {
    let mut b = pid.to_be_bytes().to_vec();
    for (f, q) in subs {
        put_str(&mut b, f.as_bytes());
        b.push(*q);
    }
    packet(0x82, &b)
}

fn connack_text(code: u8) -> String {
    match code {
        1 => "the broker does not speak MQTT 3.1.1".into(),
        2 => "the broker refuses the client id: give the connection another one".into(),
        3 => "the broker is not available at the moment".into(),
        4 => "the broker refuses the user name or password".into(),
        5 => "the broker does not allow this client to connect".into(),
        c => format!("the broker refuses the connection (code {c})"),
    }
}

// ---------------------------------------------------------------- topics

/// Whether `topic` matches the subscription `filter` (`+` one level, `#` the rest).
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    if topic.starts_with('$') && (filter.starts_with('+') || filter.starts_with('#')) {
        return false;
    }
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub fn check_filter(filter: &str) -> Result<(), String> {
    if filter.is_empty() || filter.len() > 65535 || filter.contains('\0') {
        return Err("a topic is 1 to 65535 characters".into());
    }
    let levels: Vec<&str> = filter.split('/').collect();
    for (i, l) in levels.iter().enumerate() {
        if (l.contains('#') && (*l != "#" || i + 1 != levels.len())) || (l.contains('+') && *l != "+") {
            return Err(format!("`{filter}`: + stands for a whole level and # for the last one"));
        }
    }
    Ok(())
}

pub fn check_topic(topic: &str) -> Result<(), String> {
    check_filter(topic)?;
    if topic.contains(['+', '#']) {
        return Err(format!("`{topic}`: messages are published to one topic, without + or #"));
    }
    Ok(())
}

// ---------------------------------------------------------------- options

#[derive(Clone)]
pub struct Options {
    pub address: Address,
    pub client_id: String,
    pub username: Option<String>,
    password: Option<String>,
    /// Seconds; 0 turns keep-alive off.
    pub keep_alive: u16,
    pub clean_session: bool,
    pub timeout: Duration,
    /// For `mqtts://`.
    pub tls: Option<Arc<rustls::ClientConfig>>,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options").field("address", &self.address).field("client_id", &self.client_id).field("username", &self.username).field("password", &self.password.as_ref().map(|_| "•••")).finish()
    }
}

fn unique_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.write_u32(std::process::id());
    format!("numera-{:012x}", h.finish() & 0xffff_ffff_ffff)
}

impl Options {
    pub fn new(address: Address) -> Options {
        Options { address, client_id: unique_id(), username: None, password: None, keep_alive: 30, clean_session: true, timeout: Duration::from_secs(5), tls: None }
    }

    pub fn with_login(mut self, username: &str, password: Option<&str>) -> Options {
        self.username = Some(username.to_string());
        self.password = password.map(str::to_string);
        self
    }

    pub fn from_connection(c: &Connection) -> Result<Options, String> {
        let mut o = Options::new(parse_address(c.str("url").ok_or("the MQTT connection has no address")?, "mqtt")?);
        if let Some(id) = c.str("client_id") {
            o.client_id = id.to_string();
        }
        if let Some(u) = c.str("username") {
            o = o.with_login(u, c.str("password"));
        }
        if let Some(k) = c.num("keep_alive") {
            o.keep_alive = k.round().clamp(0.0, 65535.0) as u16;
        }
        if let Some(cs) = c.flag("clean_session") {
            o.clean_session = cs;
        }
        if o.address.tls {
            o.tls = Some(crate::tls::client_config(c)?);
        }
        Ok(o)
    }
}

/// Connect and wait for the broker's CONNACK; the stream and what arrived after it.
fn handshake(o: &Options) -> Result<(Stream, Vec<u8>), String> {
    let a = &o.address;
    let tls = match (&o.tls, a.tls) {
        (Some(t), true) => Some(t),
        (None, true) => return Err(format!("{} needs the connection's TLS settings", a.origin())),
        _ => None,
    };
    let mut s = crate::tls::connect(a, o.timeout, tls, "the broker")?;
    s.set_read_timeout(Some(Duration::from_millis(50)));
    s.write_all(&connect_packet(o)).map_err(|e| format!("cannot send to the broker {}: {e}", a.origin()))?;
    let start = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some((first, body, used)) = split_packet(&buf)? {
            if first >> 4 != 2 || body.len() != 2 {
                return Err(format!("{} did not answer as an MQTT broker", a.origin()));
            }
            if body[1] != 0 {
                return Err(connack_text(body[1]));
            }
            let rest = buf[used..].to_vec();
            return Ok((s, rest));
        }
        if start.elapsed() > o.timeout {
            return Err(format!("the broker {} did not answer within {:.0} s", a.origin(), o.timeout.as_secs_f64()));
        }
        match s.read(&mut chunk) {
            Ok(0) => return Err(format!("{} closed the connection: is it an MQTT broker (port 1883)?", a.origin())),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(format!("the broker {} stopped answering: {e}", a.origin())),
        }
    }
}

/// `connection_test` for MQTT: connect, then say goodbye.
pub fn test(c: &Connection) -> Result<String, String> {
    let mut o = Options::from_connection(c)?;
    o.timeout = Duration::from_secs(4);
    let (mut s, _) = handshake(&o)?;
    let _ = s.write_all(&[0xe0, 0]);
    Ok(format!("connected to the broker {}{}", o.address.origin(), if o.username.is_some() { " and logged in" } else { "" }))
}

// ---------------------------------------------------------------- the client

/// A message received.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub topic: String,
    pub payload: Vec<u8>,
    pub retained: bool,
    pub at: Instant,
    /// Counts the messages of the client, so a reader can tell a new one from the last.
    pub seq: u64,
}

struct Sub {
    filter: String,
    qos: u8,
    /// Acknowledged by the broker in this connection.
    acked: bool,
    /// Sent in this connection, waiting for SUBACK.
    sent: bool,
    last: Option<Message>,
}

#[derive(Clone)]
struct Out {
    topic: String,
    payload: Vec<u8>,
    qos: u8,
    retain: bool,
}

#[derive(Default)]
struct State {
    stop: bool,
    connected: bool,
    error: Option<String>,
    connects: u32,
    subs: Vec<Sub>,
    out: VecDeque<Out>,
    /// QoS 1 messages sent and not acknowledged yet, by packet id.
    inflight: BTreeMap<u16, Out>,
    next_pid: u16,
    seq: u64,
    sent: u64,
    dropped: u64,
}

impl State {
    fn pid(&mut self) -> u16 {
        loop {
            self.next_pid = self.next_pid.wrapping_add(1).max(1);
            if !self.inflight.contains_key(&self.next_pid) {
                return self.next_pid;
            }
        }
    }
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How a client is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub connected: bool,
    /// Why the last connection failed or ended, while not connected (or a refused subscription).
    pub error: Option<String>,
    /// How many times it has connected.
    pub connects: u32,
    pub received: u64,
    pub sent: u64,
    /// QoS 0 messages dropped because the queue was full or there was no connection.
    pub dropped: u64,
}

/// A connection to a broker, kept up by a thread of its own; closed when dropped.
pub struct Client {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub address: Address,
}

impl Client {
    /// Start connecting; returns at once ([`Client::wait_connected`] waits).
    pub fn connect(o: Options) -> Result<Client, String> {
        let shared = Arc::new(Shared { st: Mutex::new(State::default()), cv: Condvar::new() });
        let sh = shared.clone();
        let address = o.address.clone();
        let thread = std::thread::Builder::new().name("numera-mqtt".into()).spawn(move || run(&sh, &o)).map_err(|e| format!("cannot start the MQTT client: {e}"))?;
        Ok(Client { shared, thread: Some(thread), address })
    }

    /// Wait until connected, or give the reason it is not.
    pub fn wait_connected(&self, timeout: Duration) -> Result<(), String> {
        let start = Instant::now();
        let mut g = self.shared.lock();
        loop {
            if g.connected {
                return Ok(());
            }
            if start.elapsed() >= timeout {
                return Err(g.error.clone().unwrap_or_else(|| format!("no connection to the broker {} yet", self.address.origin())));
            }
            g = self.shared.cv.wait_timeout(g, Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Subscribe to `filter` with QoS 0 or 1 (kept across reconnections).
    pub fn subscribe(&self, filter: &str, qos: u8) -> Result<(), String> {
        check_filter(filter)?;
        if qos > 1 {
            return Err("QoS 0 or 1".into());
        }
        let mut g = self.shared.lock();
        match g.subs.iter_mut().find(|s| s.filter == filter) {
            Some(s) if s.qos >= qos => {}
            Some(s) => {
                s.qos = qos;
                s.acked = false;
                s.sent = false;
            }
            None => g.subs.push(Sub { filter: filter.to_string(), qos, acked: false, sent: false, last: None }),
        }
        Ok(())
    }

    /// Whether the broker has acknowledged the subscription in the current connection.
    pub fn subscribed(&self, filter: &str) -> bool {
        self.shared.lock().subs.iter().any(|s| s.filter == filter && s.acked)
    }

    /// The newest message on a subscription.
    pub fn latest(&self, filter: &str) -> Option<Message> {
        self.shared.lock().subs.iter().find(|s| s.filter == filter).and_then(|s| s.last.clone())
    }

    /// Queue a message. QoS 0 messages are dropped while there is no connection; QoS 1
    /// ones wait for it and are sent until the broker acknowledges them.
    pub fn publish(&self, topic: &str, payload: &[u8], qos: u8, retain: bool) -> Result<(), String> {
        check_topic(topic)?;
        if qos > 1 {
            return Err("QoS 0 or 1".into());
        }
        let mut g = self.shared.lock();
        if qos == 0 && !g.connected {
            g.dropped += 1;
            return Ok(());
        }
        if g.out.len() >= MAX_QUEUE {
            match g.out.iter().position(|m| m.qos == 0) {
                Some(i) => {
                    g.out.remove(i);
                    g.dropped += 1;
                }
                None => return Err(format!("{MAX_QUEUE} messages are waiting for the broker {}", self.address.origin())),
            }
        }
        g.out.push_back(Out { topic: topic.to_string(), payload: payload.to_vec(), qos, retain });
        Ok(())
    }

    pub fn status(&self) -> Status {
        let g = self.shared.lock();
        Status { connected: g.connected, error: g.error.clone(), connects: g.connects, received: g.seq, sent: g.sent, dropped: g.dropped }
    }

    /// Messages queued or waiting for an acknowledgement.
    pub fn pending(&self) -> usize {
        let g = self.shared.lock();
        g.out.len() + g.inflight.len()
    }
}

impl Drop for Client {
    /// Sends what is queued (for a moment), says goodbye and ends the thread.
    fn drop(&mut self) {
        let start = Instant::now();
        while self.status().connected && self.pending() > 0 && start.elapsed() < Duration::from_millis(500) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.shared.lock().stop = true;
        self.shared.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(sh: &Shared, o: &Options) {
    let mut backoff = Duration::from_millis(250);
    // once connected, a broker that goes away is being reconnected to, not misconfigured
    let mut ever = false;
    loop {
        if sh.lock().stop {
            return;
        }
        let began = Instant::now();
        let r = session(sh, o);
        {
            let mut g = sh.lock();
            ever |= g.connected;
            g.connected = false;
            for s in &mut g.subs {
                s.acked = false;
                s.sent = false;
            }
            // QoS 0 messages do not wait for a connection
            let before = g.out.len();
            g.out.retain(|m| m.qos > 0);
            g.dropped += (before - g.out.len()) as u64;
            match r {
                Ok(()) => return,
                // a refused login stays what it is (it stops a run)
                Err(e) if ever && !e.contains("refuses") && !e.contains("does not allow") => {
                    g.error = Some(if e.contains("closed the connection") || e.contains("refused") {
                        format!("lost the broker {}, connecting again…", o.address.origin())
                    } else {
                        format!("{e}; connecting again…")
                    })
                }
                Err(e) => g.error = Some(e),
            }
        }
        sh.cv.notify_all();
        if began.elapsed() > Duration::from_secs(10) {
            backoff = Duration::from_millis(250);
        }
        // wait, but wake for a stop
        let until = Instant::now() + backoff;
        let mut g = sh.lock();
        while !g.stop && Instant::now() < until {
            g = sh.cv.wait_timeout(g, until.saturating_duration_since(Instant::now()).min(Duration::from_millis(50))).unwrap_or_else(|e| e.into_inner()).0;
        }
        drop(g);
        backoff = (backoff * 2).min(Duration::from_secs(10));
    }
}

/// One connection, until it fails (`Err`) or the client stops (`Ok`).
fn session(sh: &Shared, o: &Options) -> Result<(), String> {
    let (mut s, mut buf) = handshake(o)?;
    s.set_read_timeout(Some(Duration::from_millis(5)));
    let origin = o.address.origin();
    let lost = |e: std::io::Error| format!("the connection to the broker {origin} broke: {e}");
    let mut last_sent = Instant::now();
    let mut ping_sent: Option<Instant> = None;
    let keep = Duration::from_secs(o.keep_alive as u64);
    {
        let mut g = sh.lock();
        g.connected = true;
        g.error = None;
        g.connects += 1;
        // QoS 1 messages the broker has not acknowledged go again
        let again: Vec<Vec<u8>> = g.inflight.iter().map(|(pid, m)| publish_packet(&m.topic, &m.payload, 1, m.retain, true, *pid)).collect();
        drop(g);
        sh.cv.notify_all();
        for p in again {
            s.write_all(&p).map_err(lost)?;
        }
    }
    let mut chunk = vec![0u8; 16384];
    loop {
        // what to send
        let mut packets: Vec<Vec<u8>> = Vec::new();
        {
            let mut g = sh.lock();
            if g.stop {
                drop(g);
                let _ = s.write_all(&[0xe0, 0]);
                return Ok(());
            }
            let unsent: Vec<(String, u8)> = g.subs.iter().filter(|x| !x.sent).map(|x| (x.filter.clone(), x.qos)).collect();
            if !unsent.is_empty() {
                let pid = g.pid();
                for x in g.subs.iter_mut().filter(|x| !x.sent) {
                    x.sent = true;
                }
                packets.push(subscribe_packet(pid, &unsent));
            }
            while let Some(m) = g.out.pop_front() {
                if m.qos == 0 {
                    packets.push(publish_packet(&m.topic, &m.payload, 0, m.retain, false, 0));
                    g.sent += 1;
                } else {
                    let pid = g.pid();
                    packets.push(publish_packet(&m.topic, &m.payload, 1, m.retain, false, pid));
                    g.inflight.insert(pid, m);
                }
                if packets.len() >= 256 {
                    break;
                }
            }
        }
        if !packets.is_empty() {
            let all: Vec<u8> = packets.concat();
            s.write_all(&all).map_err(lost)?;
            last_sent = Instant::now();
        }
        // keep-alive
        if !keep.is_zero() {
            if let Some(p) = ping_sent {
                if p.elapsed() > keep.max(Duration::from_secs(1)) {
                    return Err(format!("the broker {origin} stopped answering"));
                }
            } else if last_sent.elapsed() >= keep.mul_f32(0.75) {
                s.write_all(&[0xc0, 0]).map_err(lost)?;
                last_sent = Instant::now();
                ping_sent = Some(last_sent);
            }
        }
        // what arrived
        match s.read(&mut chunk) {
            Ok(0) => return Err(format!("the broker {origin} closed the connection")),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(lost(e)),
        }
        let mut replies: Vec<u8> = Vec::new();
        while let Some((first, body, used)) = split_packet(&buf)? {
            let body = body.to_vec();
            buf.drain(..used);
            match first >> 4 {
                3 => {
                    let qos = (first >> 1) & 3;
                    let (topic, rest) = read_str(&body).ok_or("the broker sent a damaged message")?;
                    let topic = String::from_utf8_lossy(topic).into_owned();
                    let (pid, payload) = if qos > 0 {
                        if rest.len() < 2 {
                            return Err("the broker sent a damaged message".into());
                        }
                        (u16::from_be_bytes([rest[0], rest[1]]), &rest[2..])
                    } else {
                        (0, rest)
                    };
                    match qos {
                        1 => replies.extend_from_slice(&[0x40, 2, (pid >> 8) as u8, pid as u8]),
                        2 => replies.extend_from_slice(&[0x50, 2, (pid >> 8) as u8, pid as u8]), // PUBREC
                        _ => {}
                    }
                    let mut g = sh.lock();
                    g.seq += 1;
                    let msg = Message { topic: topic.clone(), payload: payload.to_vec(), retained: first & 1 == 1, at: Instant::now(), seq: g.seq };
                    for x in g.subs.iter_mut().filter(|x| topic_matches(&x.filter, &topic)) {
                        x.last = Some(msg.clone());
                    }
                }
                4 if body.len() >= 2 => {
                    let pid = u16::from_be_bytes([body[0], body[1]]);
                    let mut g = sh.lock();
                    if g.inflight.remove(&pid).is_some() {
                        g.sent += 1;
                    }
                }
                6 if body.len() >= 2 => replies.extend_from_slice(&[0x70, 2, body[0], body[1]]), // PUBREL → PUBCOMP
                9 if body.len() >= 2 => {
                    let mut g = sh.lock();
                    let codes = &body[2..];
                    // the subscriptions of that packet are the ones sent and not acked, in order
                    let mut refused = Vec::new();
                    for (x, code) in g.subs.iter_mut().filter(|x| x.sent && !x.acked).zip(codes) {
                        if *code == 0x80 {
                            refused.push(x.filter.clone());
                        } else {
                            x.acked = true;
                        }
                    }
                    if !refused.is_empty() {
                        g.error = Some(format!("the broker refuses the subscription to {}", refused.join(", ")));
                    }
                }
                13 => ping_sent = None,
                _ => {}
            }
        }
        if !replies.is_empty() {
            s.write_all(&replies).map_err(lost)?;
            last_sent = Instant::now();
        }
    }
}

#[cfg(test)]
pub(crate) mod broker {
    //! A small MQTT broker for tests, on 127.0.0.1 with a free port: QoS 0 and 1, retained
    //! messages, wildcards, PINGREQ and an optional user name and password.
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    pub struct BrokerState {
        pub retained: BTreeMap<String, Vec<u8>>,
        /// Messages published to it: topic, payload, qos, retain, dup.
        pub published: Vec<(String, Vec<u8>, u8, bool, bool)>,
        pub connects: Vec<(String, Option<String>, Option<String>, u16)>,
        clients: Vec<(TcpStream, Vec<(String, u8)>)>,
    }

    pub struct Broker {
        pub port: u16,
        pub state: Arc<Mutex<BrokerState>>,
        /// No PINGRESP while set (to try keep-alive).
        pub silent: Arc<AtomicBool>,
        /// No PUBACK while set.
        pub no_ack: Arc<AtomicBool>,
        /// While set the broker is away: connections are closed as they come.
        pub down: Arc<AtomicBool>,
    }

    impl Broker {
        /// Close every client's connection.
        pub fn kick_all(&self) {
            let mut g = self.state.lock().unwrap();
            for (s, _) in g.clients.drain(..) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
        }
        pub fn url(&self) -> String {
            format!("mqtt://127.0.0.1:{}", self.port)
        }
    }

    pub fn start(login: Option<(&str, &str)>) -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(BrokerState::default()));
        let silent = Arc::new(AtomicBool::new(false));
        let no_ack = Arc::new(AtomicBool::new(false));
        let down = Arc::new(AtomicBool::new(false));
        let dn = down.clone();
        let login = login.map(|(u, p)| (u.to_string(), p.to_string()));
        let (st, si, na) = (state.clone(), silent.clone(), no_ack.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(s) = stream else { continue };
                if dn.load(Ordering::SeqCst) {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                    continue;
                }
                let (st, si, na, login) = (st.clone(), si.clone(), na.clone(), login.clone());
                std::thread::spawn(move || serve(s, &st, &si, &na, login));
            }
        });
        Broker { port, state, silent, no_ack, down }
    }

    fn serve(mut s: TcpStream, st: &Arc<Mutex<BrokerState>>, silent: &AtomicBool, no_ack: &AtomicBool, login: Option<(String, String)>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut me: Option<usize> = None; // index into clients, by stream address
        let peer = s.peer_addr().ok();
        loop {
            let n = match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&chunk[..n]);
            while let Ok(Some((first, body, used))) = split_packet(&buf) {
                let body = body.to_vec();
                buf.drain(..used);
                match first >> 4 {
                    1 => {
                        let (_, r) = read_str(&body).unwrap();
                        let flags = r[1];
                        let keep = u16::from_be_bytes([r[2], r[3]]);
                        let (id, mut r) = read_str(&r[4..]).unwrap();
                        let mut user = None;
                        let mut pass = None;
                        if flags & 0x80 != 0 {
                            let (u, rest) = read_str(r).unwrap();
                            user = Some(String::from_utf8_lossy(u).into_owned());
                            r = rest;
                        }
                        if flags & 0x40 != 0 {
                            pass = Some(String::from_utf8_lossy(read_str(r).unwrap().0).into_owned());
                        }
                        let ok = login.as_ref().is_none_or(|(u, p)| user.as_deref() == Some(u) && pass.as_deref() == Some(p));
                        st.lock().unwrap().connects.push((String::from_utf8_lossy(id).into_owned(), user, pass, keep));
                        let _ = s.write_all(&[0x20, 2, 0, if ok { 0 } else { 4 }]);
                        if !ok {
                            return;
                        }
                        let mut g = st.lock().unwrap();
                        g.clients.push((s.try_clone().unwrap(), Vec::new()));
                        me = Some(g.clients.len() - 1);
                    }
                    3 => {
                        let qos = (first >> 1) & 3;
                        let (t, rest) = read_str(&body).unwrap();
                        let topic = String::from_utf8_lossy(t).into_owned();
                        let (pid, payload) = if qos > 0 { (Some([rest[0], rest[1]]), rest[2..].to_vec()) } else { (None, rest.to_vec()) };
                        let retain = first & 1 == 1;
                        let mut g = st.lock().unwrap();
                        g.published.push((topic.clone(), payload.clone(), qos, retain, first & 8 != 0));
                        if retain {
                            if payload.is_empty() {
                                g.retained.remove(&topic);
                            } else {
                                g.retained.insert(topic.clone(), payload.clone());
                            }
                        }
                        for (c, subs) in g.clients.iter_mut() {
                            if let Some((_, q)) = subs.iter().find(|(f, _)| topic_matches(f, &topic)) {
                                let _ = c.write_all(&publish_packet(&topic, &payload, (*q).min(qos), false, false, 7));
                            }
                        }
                        drop(g);
                        if let (Some(p), false) = (pid, no_ack.load(Ordering::Relaxed)) {
                            let _ = s.write_all(&[0x40, 2, p[0], p[1]]);
                        }
                    }
                    8 => {
                        let pid = [body[0], body[1]];
                        let mut r = &body[2..];
                        let mut subs = Vec::new();
                        while !r.is_empty() {
                            let (f, rest) = read_str(r).unwrap();
                            subs.push((String::from_utf8_lossy(f).into_owned(), rest[0].min(1)));
                            r = &rest[1..];
                        }
                        let mut ack = vec![pid[0], pid[1]];
                        let mut g = st.lock().unwrap();
                        let mut retained = Vec::new();
                        for (f, q) in &subs {
                            ack.push(if f == "forbidden" { 0x80 } else { *q });
                            for (t, p) in &g.retained {
                                if topic_matches(f, t) {
                                    retained.push(publish_packet(t, p, 0, true, false, 0));
                                }
                            }
                        }
                        if let Some(i) = me.filter(|i| g.clients.get(*i).is_some_and(|c| c.0.peer_addr().ok() == peer)) {
                            g.clients[i].1.extend(subs);
                        }
                        drop(g);
                        let _ = s.write_all(&packet(0x90, &ack));
                        for p in retained {
                            let _ = s.write_all(&p);
                        }
                    }
                    12 if !silent.load(Ordering::Relaxed) => {
                        let _ = s.write_all(&[0xd0, 0]);
                    }
                    14 => return,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::broker;
    use super::*;
    use serde_json::json;
    use std::sync::atomic::Ordering;

    fn until(what: &str, f: impl Fn() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn options(b: &broker::Broker) -> Options {
        Options::new(parse_address(&b.url(), "mqtt").unwrap())
    }

    #[test]
    fn packets_and_topics() {
        assert_eq!(packet(0xc0, &[]), vec![0xc0, 0]);
        let big = vec![0u8; 321];
        let p = packet(0x30, &big);
        assert_eq!(&p[..3], &[0x30, 0xc1, 0x02]);
        assert_eq!(split_packet(&p).unwrap().unwrap().2, p.len());
        assert_eq!(split_packet(&p[..100]).unwrap(), None);
        assert!(topic_matches("plant/+/temp", "plant/a/temp"));
        assert!(topic_matches("plant/#", "plant/a/b"));
        assert!(topic_matches("plant/#", "plant"));
        assert!(!topic_matches("plant/+", "plant/a/b"));
        assert!(!topic_matches("#", "$SYS/uptime"));
        assert!(check_filter("a/#/b").is_err());
        assert!(check_filter("a/b+").is_err());
        assert!(check_topic("a/+").is_err());
        assert!(check_topic("a/b").is_ok());
    }

    #[test]
    fn login_subscribe_publish_and_retained() {
        let b = broker::start(Some(("ada", "pw")));
        // a retained message waiting before the client subscribes
        let pre = Client::connect(options(&b).with_login("ada", Some("pw"))).unwrap();
        pre.wait_connected(Duration::from_secs(5)).unwrap();
        pre.publish("plant/setpoint", b"42", 1, true).unwrap();
        drop(pre);
        let c = Client::connect(options(&b).with_login("ada", Some("pw"))).unwrap();
        c.wait_connected(Duration::from_secs(5)).unwrap();
        c.subscribe("plant/+", 1).unwrap();
        until("retained", || c.latest("plant/+").is_some());
        let m = c.latest("plant/+").unwrap();
        assert_eq!((m.topic.as_str(), m.payload.as_slice(), m.retained), ("plant/setpoint", &b"42"[..], true));
        until("suback", || c.subscribed("plant/+"));
        c.publish("plant/temp", b"21.5", 0, false).unwrap();
        until("own message back", || c.latest("plant/+").is_some_and(|m| m.topic == "plant/temp"));
        c.publish("plant/q1", b"x", 1, false).unwrap();
        until("puback", || c.pending() == 0 && c.status().sent >= 2);
        let g = b.state.lock().unwrap();
        let (_, user, pass, keep) = g.connects.last().unwrap().clone();
        assert_eq!((user.as_deref(), pass.as_deref(), keep), (Some("ada"), Some("pw"), 30));
        assert!(g.published.iter().any(|p| p.0 == "plant/q1" && p.2 == 1));
    }

    #[test]
    fn a_wrong_password_is_named_not_shown() {
        let b = broker::start(Some(("ada", "pw")));
        let c = Connection { name: "b".into(), kind: "mqtt".into(), settings: json!({ "url": b.url(), "username": "ada", "password": "wrong-pass" }) };
        let e = test(&c).unwrap_err();
        assert!(e.contains("user name or password") && !e.contains("wrong-pass"), "{e}");
        let ok = Connection { settings: json!({ "url": b.url(), "username": "ada", "password": "pw" }), ..c.clone() };
        assert!(test(&ok).unwrap().contains("logged in"));
        // the client keeps trying and says why
        let cl = Client::connect(Options::from_connection(&c).unwrap()).unwrap();
        let e = cl.wait_connected(Duration::from_millis(500)).unwrap_err();
        assert!(e.contains("user name or password"), "{e}");
        assert!(!format!("{:?}", Options::from_connection(&c).unwrap()).contains("wrong-pass"));
        // nothing listening
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let none = Connection { settings: json!({ "url": format!("mqtt://127.0.0.1:{free}") }), ..c };
        assert!(test(&none).unwrap_err().contains("cannot reach"));
    }

    #[test]
    fn a_broker_away_for_a_while_is_waited_for() {
        let b = broker::start(None);
        let c = Client::connect(options(&b)).unwrap();
        c.wait_connected(Duration::from_secs(5)).unwrap();
        b.down.store(true, Ordering::SeqCst);
        b.kick_all();
        until("away", || c.status().error.as_deref().is_some_and(|e| e.starts_with("lost the broker") && e.ends_with('…')));
        assert!(!c.status().connected);
        b.down.store(false, Ordering::SeqCst);
        until("back", || c.status().connected);
    }

    #[test]
    fn it_reconnects_and_resubscribes_and_resends() {
        let b = broker::start(None);
        let c = Client::connect(options(&b)).unwrap();
        c.wait_connected(Duration::from_secs(5)).unwrap();
        c.subscribe("t/#", 0).unwrap();
        until("suback", || c.subscribed("t/#"));
        // a QoS 1 message the broker does not acknowledge goes again after reconnecting
        b.no_ack.store(true, Ordering::Relaxed);
        c.publish("t/q", b"1", 1, false).unwrap();
        until("sent", || b.state.lock().unwrap().published.iter().any(|p| p.0 == "t/q"));
        b.no_ack.store(false, Ordering::Relaxed);
        b.kick_all();
        until("reconnected", || c.status().connects >= 2 && c.status().connected);
        until("resubscribed", || c.subscribed("t/#"));
        until("resent", || c.pending() == 0);
        assert!(b.state.lock().unwrap().published.iter().any(|p| p.0 == "t/q" && p.4), "the second copy has DUP set");
        // messages still arrive
        let other = Client::connect(options(&b)).unwrap();
        other.wait_connected(Duration::from_secs(5)).unwrap();
        other.publish("t/x", b"7", 0, false).unwrap();
        until("message", || c.latest("t/#").is_some_and(|m| m.payload == b"7"));
    }

    #[test]
    fn keep_alive_finds_a_silent_broker() {
        let b = broker::start(None);
        let mut o = options(&b);
        o.keep_alive = 1;
        let c = Client::connect(o).unwrap();
        c.wait_connected(Duration::from_secs(5)).unwrap();
        // pings answered: still connected after more than the keep-alive time
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(c.status().connects, 1);
        b.silent.store(true, Ordering::Relaxed);
        until("noticed", || c.status().connects >= 2 || c.status().error.as_deref().is_some_and(|e| e.contains("stopped answering")));
    }

    #[test]
    fn a_refused_subscription_is_reported() {
        let b = broker::start(None);
        let c = Client::connect(options(&b)).unwrap();
        c.wait_connected(Duration::from_secs(5)).unwrap();
        c.subscribe("forbidden", 0).unwrap();
        until("refusal", || c.status().error.is_some_and(|e| e.contains("refuses the subscription to forbidden")));
    }

    #[test]
    fn qos0_without_a_connection_is_dropped() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let c = Client::connect(Options::new(parse_address(&format!("mqtt://127.0.0.1:{free}"), "mqtt").unwrap())).unwrap();
        c.publish("a", b"1", 0, false).unwrap();
        c.publish("a", b"1", 1, false).unwrap();
        let s = c.status();
        assert_eq!((s.connected, s.dropped), (false, 1));
        assert_eq!(c.pending(), 1);
        assert!(c.publish("a/#", b"1", 0, false).is_err());
    }
}
