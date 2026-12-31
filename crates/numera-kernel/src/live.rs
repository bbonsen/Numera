//! The kernel's live data for real-time runs (help "Live data", "Connections"): the
//! [`LiveIo`] that serves a model's dashboard controls and its `live_in` / `live_out` blocks
//! over the stored connections (MQTT, HTTP; `loopback`), and the safety rules around them.
//!
//! - A model names a connection; the address and secrets come from [`crate::connections`].
//! - Opening, checking or simulating a model never connects; only a real-time run does, and
//!   only in the directions its [`Grant`] allows (reading and writing separately). A model
//!   from elsewhere that is not trusted connects to nothing.
//! - A point that is not served (no grant, an unknown connection, an error) runs as in a
//!   simulation: its initial value, or its simulated input. The run's status says why.
//! - Nothing here waits for the network in `read` or `write`: the MQTT client and the HTTP
//!   polls and sends run on their own threads and hand over the newest values only.

use crate::connections::{self, Connection};
use crate::live_links::LiveLinks;
use crate::{http, mqtt, payload};
use numera_sim::live::{self as sl, LiveInbox, LiveIo, LivePoint, Loopback, LOOPBACK};
use numera_sim::BlockKind;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a run may do over its connections.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grant {
    pub read: bool,
    pub write: bool,
}

impl Grant {
    /// `live: { read, write }` of `simulate_model_start`; absent: neither.
    pub fn from_args(args: &Json) -> Grant {
        let l = args.get("live");
        let flag = |k: &str| l.and_then(|l| l.get(k)).and_then(Json::as_bool).unwrap_or(false);
        Grant { read: flag("read"), write: flag("write") }
    }
}

/// Values for the dashboard's controls, by block id, waiting for the run's next step.
pub type Controls = Arc<Mutex<HashMap<String, f64>>>;
/// How each live point of a run is doing, for `simulate_model_poll`.
pub type Status = Arc<Mutex<Vec<Json>>>;

enum Link {
    Off,
    Control,
    Loop,
    MqttIn { client: Arc<mqtt::Client>, filter: String, field: Option<String>, seq: u64 },
    MqttOut { client: Arc<mqtt::Client>, topic: String, field: Option<String>, qos: u8, retain: bool },
    HttpIn { poll: http::Poll, at: Option<Instant> },
    HttpOut { send: http::Send },
    /// A CAN or serial block, served by firmware's [`LiveLinks`] as its point `.0`.
    Wire(usize),
}

/// The run's CAN and serial connections by name (`connections: {can, serial}` of the run).
#[derive(Clone, Debug, Default)]
pub struct Wires {
    pub can: Option<String>,
    pub serial: Option<String>,
}

impl Wires {
    pub fn from_args(args: &Json) -> Wires {
        let name = |k: &str| args.get("connections").and_then(|c| c.get(k)).and_then(Json::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        Wires { can: name("can"), serial: name("serial") }
    }

    /// "can" or "serial" for the blocks that use the run's connections.
    fn role(kind: &BlockKind) -> Option<&'static str> {
        match kind {
            BlockKind::CanReceive { .. } | BlockKind::CanTransmit { .. } => Some("can"),
            BlockKind::SerialReceive { .. } | BlockKind::SerialTransmit { .. } => Some("serial"),
            _ => None,
        }
    }

    fn name(&self, role: &str) -> Option<&str> {
        if role == "can" { self.can.as_deref() } else { self.serial.as_deref() }
    }
}

fn role_label(role: &str) -> &'static str {
    if role == "can" { "CAN" } else { "serial" }
}

/// The kinds of stored connection each role takes.
fn role_takes(role: &str, kind: &str) -> bool {
    matches!((role, kind), ("can", "can" | "udp") | ("serial", "serial" | "udp"))
}

/// Firmware's CAN and serial links with only the granted points: its point j is ours `map[j]`.
struct WireSet {
    links: LiveLinks,
    map: Vec<usize>,
    inbox: LiveInbox,
}

/// One entry of the run's status.
struct Entry {
    block: String,
    connection: Option<String>,
    input: bool,
    /// "on", "off" or "error"
    state: &'static str,
    message: String,
    /// What the link does, shown while it works.
    what: String,
    /// The last message that could not be read, until a good one comes.
    bad: Option<String>,
}

/// The kernel's live data of one real-time run.
pub struct KernelLive {
    grant: Grant,
    trusted: bool,
    controls: Controls,
    status: Status,
    loopback: Loopback,
    links: Vec<Link>,
    entries: Vec<Entry>,
    widths: Vec<usize>,
    /// Control block id → point index.
    control_index: HashMap<String, usize>,
    /// `safe` values to send on close, by point.
    safe: Vec<Option<Vec<f64>>>,
    clients: HashMap<String, Arc<mqtt::Client>>,
    fatal: Option<String>,
    reported: bool,
    refreshed: Option<Instant>,
    wires: Wires,
    wire: Option<WireSet>,
}

impl KernelLive {
    /// `trusted`: whether the model may connect at all (a file from elsewhere not trusted yet
    /// may not); `grant`: the directions allowed.
    /// The run's CAN and serial connections, by name.
    pub fn with_wires(mut self, wires: Wires) -> KernelLive {
        self.wires = wires;
        self
    }

    pub fn new(grant: Grant, trusted: bool, controls: Controls, status: Status) -> KernelLive {
        KernelLive {
            grant,
            trusted,
            controls,
            status,
            loopback: Loopback::default(),
            links: Vec::new(),
            entries: Vec::new(),
            widths: Vec::new(),
            control_index: HashMap::new(),
            safe: Vec::new(),
            clients: HashMap::new(),
            wires: Wires::default(),
            wire: None,
            fatal: None,
            reported: false,
            refreshed: None,
        }
    }

    fn client(&mut self, c: &Connection) -> Result<Arc<mqtt::Client>, String> {
        if let Some(cl) = self.clients.get(&c.name) {
            return Ok(cl.clone());
        }
        let cl = Arc::new(mqtt::Client::connect(mqtt::Options::from_connection(c)?)?);
        self.clients.insert(c.name.clone(), cl.clone());
        Ok(cl)
    }

    /// Open the link of a `live_in` / `live_out` of `connection`.
    fn open_link(&mut self, p: &LivePoint, name: &str) -> Result<(Link, String), String> {
        let c = connections::resolve(name)?;
        let address = connections::address_text(&c);
        match (c.kind.as_str(), &p.kind) {
            ("mqtt", BlockKind::LiveIn { topic, field, qos, .. }) => {
                if topic.trim().is_empty() {
                    return Err("a live_in of an MQTT connection needs a topic".into());
                }
                let client = self.client(&c)?;
                client.subscribe(topic.trim(), (*qos).min(1))?;
                Ok((Link::MqttIn { client, filter: topic.trim().to_string(), field: field.clone(), seq: 0 }, format!("subscribed to {topic} at {address}")))
            }
            ("mqtt", BlockKind::LiveOut { topic, field, qos, retain, .. }) => {
                mqtt::check_topic(topic.trim())?;
                let client = self.client(&c)?;
                Ok((Link::MqttOut { client, topic: topic.trim().to_string(), field: field.clone(), qos: (*qos).min(1), retain: *retain }, format!("publishes to {topic} at {address}")))
            }
            ("http", BlockKind::LiveIn { topic, field, period, .. }) => {
                let t = http::Target::from_connection(&c)?;
                let every = period.or(c.num("interval")).unwrap_or(1.0).max(0.01);
                let poll = http::Poll::start_width(t, topic, Duration::from_secs_f64(every), field.clone(), p.width())?;
                Ok((Link::HttpIn { poll, at: None }, format!("reads {} every {every} s", if topic.is_empty() { address } else { format!("{address} {topic}") })))
            }
            ("http", BlockKind::LiveOut { topic, field, period, method, .. }) => {
                let t = http::Target::from_connection(&c)?;
                let m = method.clone().unwrap_or_else(|| "POST".into());
                let send = http::Send::start(t, topic, &m, Duration::from_secs_f64(period.unwrap_or(0.0).max(0.0)), field.clone())?;
                Ok((Link::HttpOut { send }, format!("sends with {m} to {address} {topic}")))
            }
            (kind, _) => Err(format!("live_in and live_out blocks of a {} connection are not available yet", kind.to_uppercase())),
        }
    }

    /// Gives firmware's links only the CAN and serial points that may connect, so a port no
    /// granted block uses is never opened.
    fn open_wires(&mut self, points: &[LivePoint], served: &mut [bool]) {
        let mut map: Vec<usize> = (0..points.len()).filter(|&i| matches!(self.links[i], Link::Wire(_))).collect();
        if map.is_empty() {
            return;
        }
        // served only once a port is open for them
        for &i in &map {
            served[i] = false;
        }
        let mut stored: [Option<Connection>; 2] = [None, None];
        for (slot, role) in ["serial", "can"].into_iter().enumerate() {
            if !map.iter().any(|&i| Wires::role(&points[i].kind) == Some(role)) {
                continue;
            }
            let name = self.wires.name(role).unwrap_or_default().to_string();
            let problem = match connections::resolve(&name) {
                Ok(c) if role_takes(role, &c.kind) => {
                    stored[slot] = Some(c);
                    None
                }
                Ok(c) => Some(format!("\"{name}\" is a {} connection; the {} blocks take {}", c.kind, role_label(role), if role == "can" { "a CAN or UDP one" } else { "a serial or UDP one" })),
                Err(e) => Some(e),
            };
            if let Some(m) = problem {
                for &i in map.iter().filter(|&&i| Wires::role(&points[i].kind) == Some(role)) {
                    self.links[i] = Link::Off;
                    self.entries[i].state = "error";
                    self.entries[i].message = m.clone();
                }
            }
        }
        map.retain(|&i| matches!(self.links[i], Link::Wire(_)));
        if map.is_empty() {
            return;
        }
        fn pair(c: &Option<Connection>) -> Option<(&str, &Json)> {
            c.as_ref().map(|c| (c.kind.as_str(), &c.settings))
        }
        let sub: Vec<LivePoint> = map.iter().map(|&i| points[i].clone()).collect();
        let opened = LiveLinks::from_stored(pair(&stored[0]), pair(&stored[1]), self.grant.read, self.grant.write).and_then(|mut l| l.open(&sub).map(|f| (l, f)));
        let fail = |me: &mut KernelLive, m: String, map: &[usize]| {
            for &i in map {
                me.links[i] = Link::Off;
                me.entries[i].state = "error";
                me.entries[i].message = m.clone();
            }
        };
        match opened {
            Ok((links, flags)) => {
                for (j, &i) in map.iter().enumerate() {
                    if flags[j] {
                        let role = Wires::role(&points[i].kind).unwrap_or("can");
                        let c = stored[if role == "serial" { 0 } else { 1 }].as_ref();
                        let at = c.map(connections::address_text).unwrap_or_default();
                        self.links[i] = Link::Wire(j);
                        served[i] = true;
                        self.entries[i].what = format!("{} {at}", if points[i].input { "reads from" } else { "sends to" });
                        self.entries[i].message = self.entries[i].what.clone();
                    } else {
                        self.links[i] = Link::Off;
                        self.entries[i].message = "not served by this connection".into();
                    }
                }
                self.wire = Some(WireSet { links, inbox: LiveInbox::new(&sub), map });
            }
            Err(e) => fail(self, e, &map),
        }
    }

    fn refresh_status(&mut self) {
        for (i, link) in self.links.iter().enumerate() {
            let e = &mut self.entries[i];
            let problem = match link {
                Link::MqttIn { client, .. } | Link::MqttOut { client, .. } => {
                    let s = client.status();
                    if s.connected {
                        s.error // a refused subscription
                    } else {
                        Some(s.error.unwrap_or_else(|| format!("connecting to {}…", client.address.origin())))
                    }
                }
                Link::HttpIn { poll, .. } => poll.error(),
                Link::HttpOut { send } => send.error(),
                Link::Wire(_) => self.wire.as_ref().and_then(|w| w.links.error()),
                _ => continue,
            }
            .or_else(|| e.bad.clone());
            if let (Some(m), Link::Wire(_), None) = (&problem, link, &self.fatal) {
                // a port that failed (unplugged) stops the run, as on a board
                self.fatal = Some(m.clone());
            }
            if let Some(m) = &problem {
                // a login or access refused for good stops the run
                let fatal = ["refuses the user name or password", "does not allow this client", "refuses the client id", "(401)", "(403)"];
                if self.fatal.is_none() && fatal.iter().any(|f| m.contains(f)) {
                    self.fatal = Some(format!("{}: {m}", e.connection.as_deref().unwrap_or("")));
                }
            }
            match problem {
                Some(m) if m.ends_with('…') => {
                    e.state = "off";
                    e.message = m;
                }
                Some(m) => {
                    e.state = "error";
                    e.message = m;
                }
                None => {
                    e.state = "on";
                    e.message = e.what.clone();
                }
            }
        }
        let list: Vec<Json> = self.entries.iter().map(|e| json!({ "block": e.block, "connection": e.connection, "input": e.input, "state": e.state, "message": e.message })).collect();
        if let Ok(mut s) = self.status.lock() {
            *s = list;
        }
    }
}

impl LiveIo for KernelLive {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        let looped = self.loopback.open(points)?;
        let mut served = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            let conn = p.connection().map(str::to_string);
            let (link, state, message) = if sl::is_control(&p.kind) {
                self.control_index.insert(p.block.clone(), i);
                (Link::Control, "on", "set from the dashboard".to_string())
            } else if conn.as_deref() == Some(LOOPBACK) {
                // nothing leaves the computer: no grant needed
                (if looped[i] { Link::Loop } else { Link::Off }, "on", "loopback".to_string())
            } else if let Some(name) = &conn {
                if !self.trusted {
                    (Link::Off, "off", "the model is from elsewhere and not trusted: it connects to nothing".into())
                } else if p.input && !self.grant.read {
                    (Link::Off, "off", "reading is not allowed for this run".into())
                } else if !p.input && !self.grant.write {
                    (Link::Off, "off", "writing is not allowed for this run".into())
                } else {
                    match self.open_link(p, name) {
                        Ok((link, what)) => (link, "off", what),
                        Err(e) => (Link::Off, "error", e),
                    }
                }
            } else if let Some(role) = Wires::role(&p.kind) {
                // CAN and serial blocks: the run's CAN or serial connection, opened below
                match self.wires.name(role) {
                    None => (Link::Off, "off", format!("no {} connection chosen for this run", role_label(role))),
                    Some(_) if !self.trusted => (Link::Off, "off", "the model is from elsewhere and not trusted: it connects to nothing".into()),
                    Some(_) if p.input && !self.grant.read => (Link::Off, "off", "reading is not allowed for this run".into()),
                    Some(_) if !p.input && !self.grant.write => (Link::Off, "off", "writing is not allowed for this run".into()),
                    Some(_) => (Link::Wire(usize::MAX), "off", String::new()),
                }
            } else {
                (Link::Off, "off", "not a live block".into())
            };
            served.push(!matches!(link, Link::Off));
            self.safe.push(match &p.kind {
                BlockKind::LiveOut { safe: Some(v), .. } if !matches!(link, Link::Off | Link::Loop) => Some(v.as_slice().to_vec()),
                _ => None,
            });
            self.links.push(link);
            self.widths.push(p.width());
            self.entries.push(Entry { block: p.block.clone(), connection: conn, input: p.input, state, what: message.clone(), message, bad: None });
        }
        self.open_wires(points, &mut served);
        self.refresh_status();
        Ok(served)
    }

    fn read(&mut self, t: f64, inbox: &mut LiveInbox) {
        // the dashboard
        let pending: Vec<(String, f64)> = self.controls.lock().map(|mut c| c.drain().collect()).unwrap_or_default();
        for (block, v) in pending {
            if let Some(&i) = self.control_index.get(&block) {
                inbox.set(i, &[v]);
            }
        }
        self.loopback.read(t, inbox);
        if let Some(w) = &mut self.wire {
            w.links.read(t, &mut w.inbox);
            for (j, &i) in w.map.iter().enumerate() {
                if let Some(v) = w.inbox.take(j) {
                    inbox.set(i, v);
                }
            }
        }
        for i in 0..self.links.len() {
            let w = self.widths[i];
            match &mut self.links[i] {
                Link::MqttIn { client, filter, field, seq } => {
                    if let Some(m) = client.latest(filter) {
                        if m.seq != *seq {
                            *seq = m.seq;
                            match payload::read_numbers(&m.payload, field.as_deref(), w) {
                                Ok(v) => {
                                    inbox.set(i, &v);
                                    self.entries[i].bad = None;
                                }
                                Err(e) => self.entries[i].bad = Some(format!("{}: {e}", m.topic)),
                            }
                        }
                    }
                }
                Link::HttpIn { poll, at } => {
                    if let Some((v, when)) = poll.values() {
                        if Some(when) != *at {
                            *at = Some(when);
                            inbox.set(i, &v);
                        }
                    }
                }
                _ => {}
            }
        }
        if self.refreshed.is_none_or(|r| r.elapsed() > Duration::from_millis(250)) {
            self.refreshed = Some(Instant::now());
            self.refresh_status();
        }
    }

    fn write(&mut self, t: f64, point: usize, values: &[f64]) {
        match self.links.get(point) {
            Some(Link::Loop) => self.loopback.write(t, point, values),
            Some(Link::MqttOut { client, topic, field, qos, retain }) => {
                if let Err(e) = client.publish(topic, &payload::write_numbers(values, field.as_deref()), *qos, *retain) {
                    self.entries[point].state = "error";
                    self.entries[point].message = e;
                }
            }
            Some(Link::HttpOut { send }) => send.send_all(values),
            Some(&Link::Wire(j)) => {
                if let Some(w) = &mut self.wire {
                    w.links.write(t, j, values);
                }
            }
            _ => {}
        }
    }

    fn error(&mut self) -> Option<String> {
        if self.reported {
            return None;
        }
        if self.fatal.is_none() {
            self.fatal = self.wire.as_mut().and_then(|w| w.links.error());
        }
        let e = self.fatal.clone();
        self.reported = e.is_some();
        e
    }

    fn close(&mut self) {
        for i in 0..self.links.len() {
            let Some(v) = self.safe[i].clone() else { continue };
            match &self.links[i] {
                Link::MqttOut { client, topic, field, qos, retain } => {
                    // QoS 1 so that it is sent again should the connection drop now
                    let _ = client.publish(topic, &payload::write_numbers(&v, field.as_deref()), (*qos).max(1), *retain);
                }
                Link::HttpOut { send } => send.send_all(&v),
                _ => {}
            }
        }
        // CAN and serial: each transmit block's safe value, then the ports close
        if let Some(mut w) = self.wire.take() {
            w.links.close();
            let errors = w.links.close_errors().join("; ");
            if !errors.is_empty() {
                for &i in &w.map {
                    self.entries[i].state = "error";
                    self.entries[i].message = errors.clone();
                }
            }
        }
        // dropping the links sends what waits (a moment for MQTT) and closes them
        self.links.clear();
        self.clients.clear();
        for e in &mut self.entries {
            if e.state == "on" {
                e.state = "off";
                e.message = "closed".into();
            }
        }
        let list: Vec<Json> = self.entries.iter().map(|e| json!({ "block": e.block, "connection": e.connection, "input": e.input, "state": e.state, "message": e.message })).collect();
        if let Ok(mut s) = self.status.lock() {
            *s = list;
        }
    }
}

/// `live_plan { model, path? }`: what a real-time run of the model would read and write,
/// without connecting: per point and per connection (for the question before a run).
pub fn plan(model: &numera_sim::Model, path: Option<&str>, wires: &Wires) -> Result<Json, String> {
    let points = sl::plan(model)?;
    let trust = path.filter(|p| !p.is_empty()).map(crate::trust::status).unwrap_or_else(|| json!({ "trusted": true }));
    let mut per: Vec<(String, Json)> = Vec::new();
    let mut list = Vec::new();
    let mut controls = Vec::new();
    for p in &points {
        if sl::is_control(&p.kind) {
            controls.push(json!(p.block));
            continue;
        }
        let (topic, field, extra) = match &p.kind {
            BlockKind::LiveIn { topic, field, qos, period, .. } => (topic.clone(), field.clone(), json!({ "qos": qos, "period": period })),
            BlockKind::LiveOut { topic, field, qos, retain, method, period, safe, .. } => {
                (topic.clone(), field.clone(), json!({ "qos": qos, "retain": retain, "method": method, "period": period, "safe": safe.as_ref().map(|s| s.as_slice().to_vec()) }))
            }
            _ => (String::new(), None, json!({})),
        };
        let what = match (&field, topic.is_empty()) {
            (Some(f), false) => format!("{topic} ({f})"),
            (Some(f), true) => format!("({f})"),
            (None, false) => topic.clone(),
            (None, true) => p.names.join(", "),
        };
        let conn = p.connection().map(str::to_string);
        list.push(json!({ "block": p.block, "connection": conn, "input": p.input, "topic": topic, "field": field, "width": p.width(), "kind": p.kind.type_name(), "options": extra }));
        // CAN and serial blocks: the run's connection of their kind, if one was chosen
        let role = Wires::role(&p.kind);
        let Some(key) = conn.clone().or_else(|| role.and_then(|r| wires.name(r)).map(str::to_string)) else { continue };
        let i = match per.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                let link = match conn.as_deref() {
                    Some(LOOPBACK) => json!({ "connection": key, "address": "this run only", "exists": true, "kind": "loopback", "reads": [], "writes": [], "warnings": [] }),
                    Some(name) => match connections::resolve(name) {
                        Ok(c) => json!({ "connection": key, "address": connections::address_text(&c), "exists": true, "kind": c.kind, "reads": [], "writes": [], "warnings": connections::warnings(&c) }),
                        Err(_) => json!({ "connection": key, "address": "", "exists": false, "reads": [], "writes": [], "warnings": [] }),
                    },
                    None => match connections::resolve(&key) {
                        Ok(c) => {
                            let r = role.unwrap_or("can");
                            let warnings = if role_takes(r, &c.kind) { vec![] } else { vec![format!("a {} connection; the {} blocks take {}", c.kind, role_label(r), if r == "can" { "a CAN or UDP one" } else { "a serial or UDP one" })] };
                            json!({ "connection": key, "address": connections::address_text(&c), "exists": role_takes(r, &c.kind), "kind": c.kind, "reads": [], "writes": [], "warnings": warnings })
                        }
                        Err(_) => json!({ "connection": key, "address": "", "exists": false, "reads": [], "writes": [], "warnings": [] }),
                    },
                };
                per.push((key.clone(), link));
                per.len() - 1
            }
        };
        let dir = if p.input { "reads" } else { "writes" };
        if let Some(a) = per[i].1[dir].as_array_mut() {
            a.push(json!(what));
        }
    }
    let mut out = json!({ "points": list, "links": per.into_iter().map(|(_, v)| v).collect::<Vec<_>>(), "controls": controls, "trusted": trust["trusted"] });
    if let Some(r) = trust.get("reason") {
        out["reason"] = r.clone();
    }
    Ok(out)
}

/// For runs started from the language (`simulate(..., "RealTime", 1)`): code the user runs
/// may read and write (a notebook or script from elsewhere runs nothing until trusted).
pub fn install_factory() {
    sl::set_factory(Some(Box::new(|| Box::new(KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), Status::default())))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::broker;
    use std::path::PathBuf;

    /// One test at a time uses the test store.
    static ONE: Mutex<()> = Mutex::new(());

    struct Store(PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Drop for Store {
        fn drop(&mut self) {
            *connections::TEST_STORE.lock().unwrap() = None;
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    fn store(tag: &str, list: &[(&str, &str, Json)]) -> Store {
        let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let path = std::env::temp_dir().join(format!("numera-live-{tag}-{}", std::process::id())).join("connections.json");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        *connections::TEST_STORE.lock().unwrap() = Some(path.clone());
        for (name, kind, settings) in list {
            connections::add(&json!({ "name": name, "kind": kind, "settings": settings })).unwrap();
        }
        Store(path, guard)
    }

    /// live_in (topic in) ×2 → live_out (topic out), for `seconds` of real time.
    fn model(conn: &str, input: &str, output: &str, seconds: f64) -> numera_sim::Model {
        let m = json!({ "name": "live", "dt": 0.01, "t_end": seconds, "solver": "rk4",
            "blocks": [
                { "id": "inp", "type": "live_in", "connection": conn, "topic": input, "value": 0 },
                { "id": "k", "type": "gain", "k": 2 },
                { "id": "out", "type": "live_out", "connection": conn, "topic": output, "safe": -1 },
                { "id": "knob", "type": "knob", "value": 1, "min": 0, "max": 10 },
                { "id": "y", "type": "scope" }],
            "connections": [["inp", "k"], ["k", "out"], ["knob", "y"]] });
        numera_sim::prepare_model(&m, None, None).unwrap()
    }

    fn run(m: &numera_sim::Model, io: &mut KernelLive) -> numera_sim::RtStats {
        let opts = numera_sim::RealTime { speed: 1.0, keep: 10.0, ..Default::default() };
        numera_sim::realtime::simulate_realtime_live(m, &opts, &mut |_, _| numera_sim::realtime::Control::Go, Some(io)).unwrap().1
    }

    fn status(s: &Status) -> Vec<(String, String, String)> {
        s.lock().unwrap().iter().map(|e| (e["block"].as_str().unwrap().to_string(), e["state"].as_str().unwrap().to_string(), e["message"].as_str().unwrap().to_string())).collect()
    }

    #[test]
    fn mqtt_reads_and_writes_only_as_granted() {
        let b = broker::start(Some(("ada", "pw")));
        let _s = store("mqtt", &[("Broker", "mqtt", json!({ "url": b.url(), "username": "ada", "password": "pw" }))]);
        // a retained reading waits on the broker
        let pre = mqtt::Client::connect(mqtt::Options::new(connections::parse_address(&b.url(), "mqtt").unwrap()).with_login("ada", Some("pw"))).unwrap();
        pre.wait_connected(Duration::from_secs(5)).unwrap();
        pre.publish("plant/temp", b"21.5", 1, true).unwrap();
        drop(pre);
        let m = model("Broker", "plant/temp", "plant/cmd", 1.0);

        // reading and writing
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), st.clone());
        let stats = run(&m, &mut io);
        assert!(stats.live_received >= 1, "{stats:?}");
        let published: Vec<(String, Vec<u8>)> = b.state.lock().unwrap().published.iter().map(|p| (p.0.clone(), p.1.clone())).collect();
        assert!(published.iter().any(|p| p.0 == "plant/cmd" && p.1 == b"43"), "{published:?}");
        // the safe value, sent when the run ended
        assert_eq!(published.iter().rev().find(|p| p.0 == "plant/cmd").unwrap().1, b"-1");
        assert!(status(&st).iter().all(|e| e.1 != "error"), "{:?}", status(&st));

        // reading only: nothing is published
        let before = b.state.lock().unwrap().published.len();
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: false }, true, Controls::default(), st.clone());
        let stats = run(&model("Broker", "plant/temp", "plant/cmd", 0.3), &mut io);
        assert!(stats.live_received >= 1);
        assert_eq!(b.state.lock().unwrap().published.len(), before, "a write that was not allowed");
        assert!(status(&st).iter().any(|e| e.0 == "out" && e.1 == "off" && e.2.contains("writing is not allowed")));

        // no grant, or not trusted: no connection at all
        let connects = b.state.lock().unwrap().connects.len();
        for (grant, trusted, why) in [(Grant::default(), true, "reading is not allowed"), (Grant { read: true, write: true }, false, "not trusted")] {
            let st = Status::default();
            let mut io = KernelLive::new(grant, trusted, Controls::default(), st.clone());
            let stats = run(&model("Broker", "plant/temp", "plant/cmd", 0.1), &mut io);
            assert_eq!(stats.live_received, 0);
            assert!(status(&st).iter().any(|e| e.0 == "inp" && e.2.contains(why)), "{:?}", status(&st));
        }
        assert_eq!(b.state.lock().unwrap().connects.len(), connects, "connected without a grant");
    }

    #[test]
    fn a_wrong_password_stops_the_run_and_an_unknown_name_does_not() {
        let b = broker::start(Some(("ada", "pw")));
        let _s = store("fatal", &[("Broker", "mqtt", json!({ "url": b.url(), "username": "ada", "password": "nope-secret" }))]);
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), Status::default());
        let opts = numera_sim::RealTime { speed: 1.0, keep: 10.0, ..Default::default() };
        let e = numera_sim::realtime::simulate_realtime_live(&model("Broker", "a", "b", 3.0), &opts, &mut |_, _| numera_sim::realtime::Control::Go, Some(&mut io)).unwrap_err();
        assert!(e.contains("user name or password") && !e.contains("nope-secret"), "{e}");
        // a name that is not stored: those points run as in a simulation
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), st.clone());
        run(&model("Elsewhere", "a", "b", 0.1), &mut io);
        assert!(status(&st).iter().any(|e| e.0 == "inp" && e.1 == "error" && e.2.contains("no connection called")));
    }

    #[test]
    fn http_polls_and_sends() {
        let n = Arc::new(Mutex::new(0.0));
        let n2 = n.clone();
        let srv = crate::http::tests::server(move |m, _, _, body| {
            if m == "POST" {
                *n2.lock().unwrap() = body.parse().unwrap_or(f64::NAN);
                (204, String::new())
            } else {
                (200, r#"{"v": 5}"#.into())
            }
        });
        let _s = store("http", &[("Srv", "http", json!({ "url": format!("http://127.0.0.1:{}/api", srv.port), "interval": 0.05 }))]);
        let m = numera_sim::prepare_model(&json!({ "name": "h", "dt": 0.01, "t_end": 0.6, "solver": "rk4",
            "blocks": [{ "id": "inp", "type": "live_in", "connection": "Srv", "topic": "temp", "field": "v" },
                       { "id": "k", "type": "gain", "k": 3 },
                       { "id": "out", "type": "live_out", "connection": "Srv", "topic": "cmd" }],
            "connections": [["inp", "k"], ["k", "out"]] }), None, None).unwrap();
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), Status::default());
        run(&m, &mut io);
        drop(io);
        assert_eq!(*n.lock().unwrap(), 15.0);
        let seen = srv.seen.lock().unwrap();
        assert!(seen.iter().any(|r| r.0 == "GET" && r.1 == "/api/temp"));
        assert!(seen.iter().all(|r| r.0 != "POST" || r.1 == "/api/cmd"));
    }

    #[test]
    fn controls_and_loopback_need_no_grant() {
        let _s = store("controls", &[]);
        let controls = Controls::default();
        controls.lock().unwrap().insert("knob".into(), 7.0);
        let st = Status::default();
        let mut io = KernelLive::new(Grant::default(), true, controls.clone(), st.clone());
        let m = numera_sim::prepare_model(&json!({ "name": "c", "dt": 0.01, "t_end": 0.2, "solver": "rk4",
            "blocks": [{ "id": "knob", "type": "knob", "value": 1, "min": 0, "max": 10 },
                       { "id": "out", "type": "live_out", "connection": "loopback", "topic": "x" },
                       { "id": "inp", "type": "live_in", "connection": "loopback", "topic": "x" },
                       { "id": "y", "type": "scope" }],
            "connections": [["knob", "out"], ["inp", "y"]] }), None, None).unwrap();
        let opts = numera_sim::RealTime { speed: 1.0, keep: 10.0, ..Default::default() };
        let (r, _) = numera_sim::realtime::simulate_realtime_live(&m, &opts, &mut |_, _| numera_sim::realtime::Control::Go, Some(&mut io)).unwrap();
        let y = r.signals.get("y").cloned().unwrap_or_default();
        assert_eq!(y.last().copied(), Some(7.0), "the knob's value came back through loopback");
        assert!(controls.lock().unwrap().is_empty());
    }

    #[test]
    fn the_plan_says_what_a_run_reads_and_writes() {
        let _s = store("plan", &[("Broker", "mqtt", json!({ "url": "mqtt://10.0.0.7", "username": "u", "password": "secret-pw" }))]);
        let p = plan(&model("Broker", "plant/temp", "plant/cmd", 1.0), None, &Wires::default()).unwrap();
        let text = p.to_string();
        assert!(!text.contains("secret-pw"));
        assert_eq!(p["trusted"], true);
        assert_eq!(p["controls"], json!(["knob"]));
        let l = &p["links"][0];
        assert_eq!((l["connection"].as_str(), l["exists"].as_bool()), (Some("Broker"), Some(true)));
        assert_eq!(l["reads"], json!(["plant/temp"]));
        assert_eq!(l["writes"], json!(["plant/cmd"]));
        assert!(l["warnings"][0].as_str().unwrap().contains("unencrypted"));
        // the system's own temporary folder, by its real name: the file itself doesn't exist
        let temp = std::fs::canonicalize(std::env::temp_dir()).unwrap().join("x").join("model.nsim");
        let p = plan(&model("Missing", "a", "b", 1.0), temp.to_str(), &Wires::default()).unwrap();
        assert_eq!(p["links"][0]["exists"], false);
        assert_eq!(p["trusted"], false);
        assert!(p["reason"].as_str().unwrap().contains("temporary"));
    }

    #[test]
    fn the_kernel_sets_controls_and_reports_live_points() {
        let _s = store("kernel", &[]);
        let mut k = crate::Kernel::new();
        let m = json!({ "name": "c", "dt": 0.01, "t_end": 1.5, "solver": "rk4",
            "blocks": [{ "id": "knob", "type": "knob", "value": 1, "min": 0, "max": 10 },
                       { "id": "inp", "type": "live_in", "connection": "Nowhere", "topic": "t" },
                       { "id": "y", "type": "scope" }, { "id": "z", "type": "scope" }],
            "connections": [["knob", "y"], ["inp", "z"]] });
        let job = k.handle("simulate_model_start", &json!({ "model": m, "realtime": 1, "live": { "read": true } })).unwrap()["job"].clone();
        assert!(k.handle("live_set", &json!({ "job": job, "block": "nope", "value": 1 })).unwrap_err().contains("no knob"));
        k.handle("live_set", &json!({ "job": job, "block": "knob", "value": 4 })).unwrap();
        let mut saw = false;
        for _ in 0..150 {
            std::thread::sleep(Duration::from_millis(10));
            let p = k.handle("simulate_model_poll", &json!({ "job": job })).unwrap();
            let live = &p["realtime"]["live"];
            if let Some(e) = live.as_array().and_then(|l| l.iter().find(|e| e["block"] == "inp")) {
                assert_eq!(e["state"], "error");
                assert!(e["message"].as_str().unwrap().contains("no connection called \"Nowhere\""));
                saw = true;
                break;
            }
        }
        assert!(saw, "no live status");
        k.handle("simulate_model_stop", &json!({ "job": job })).unwrap();
        // not a real-time run: no controls to set
        let plain = k.handle("simulate_model_start", &json!({ "model": m })).unwrap()["job"].clone();
        assert!(k.handle("live_set", &json!({ "job": plain, "block": "knob", "value": 1 })).unwrap_err().contains("real time"));
        let _ = k.handle("simulate_model_stop", &json!({ "job": plain }));
    }

    fn free_udp() -> u16 {
        std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// Whether something holds UDP port `p` on 127.0.0.1 (a link opened there).
    fn udp_taken(p: u16) -> bool {
        std::net::UdpSocket::bind(("127.0.0.1", p)).is_err()
    }

    #[test]
    fn can_and_serial_open_only_what_the_grant_allows() {
        let device = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        device.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let to = device.local_addr().unwrap().port();
        let (can_port, serial_port) = (free_udp(), free_udp());
        let _s = store("wires", &[
            ("Bus", "udp", json!({ "host": "127.0.0.1", "port": to, "local_port": can_port })),
            ("Line", "udp", json!({ "host": "127.0.0.1", "port": to, "local_port": serial_port })),
            ("Broker", "mqtt", json!({ "url": "mqtt://127.0.0.1:1" })),
        ]);
        let m = numera_sim::prepare_model(&json!({ "name": "w", "dt": 0.01, "t_end": 0.5, "solver": "rk4",
            "blocks": [
                { "id": "k", "type": "constant", "value": 2 },
                { "id": "tx", "type": "can_transmit", "message": 512, "signals": [{ "name": "a", "start": 0, "length": 16, "scale": 0.25 }], "safe": [0] },
                { "id": "srx", "type": "serial_receive", "signals": [{ "name": "a" }] },
                { "id": "y", "type": "outport" }],
            "connections": [["k", "tx"], ["srx", "y"]] }), None, None).unwrap();
        let wires = Wires { can: Some("Bus".into()), serial: Some("Line".into()) };
        let points = sl::plan(&m).unwrap();
        let tx = points.iter().position(|p| p.block == "tx").unwrap();
        let srx = points.iter().position(|p| p.block == "srx").unwrap();

        // reading only: the serial port (a receive block) opens, the CAN port (only a transmit block) never does
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: false }, true, Controls::default(), st.clone()).with_wires(wires.clone());
        let served = io.open(&points).unwrap();
        assert!(served[srx] && !served[tx]);
        assert!(!udp_taken(can_port), "a CAN port opened for a block that may not write");
        assert!(udp_taken(serial_port));
        assert!(status(&st).iter().any(|e| e.0 == "tx" && e.2.contains("writing is not allowed")));
        io.close();
        drop(io);
        assert!(device.recv(&mut [0u8; 128]).is_err(), "something was sent");

        // not trusted, or no grant: no port at all
        for (grant, trusted) in [(Grant::default(), true), (Grant { read: true, write: true }, false)] {
            let mut io = KernelLive::new(grant, trusted, Controls::default(), Status::default()).with_wires(wires.clone());
            assert!(io.open(&points).unwrap().iter().all(|s| !s));
            assert!(!udp_taken(can_port) && !udp_taken(serial_port));
        }

        // reading and writing: frames go out, a line comes in, and the safe value is the last frame
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), st.clone()).with_wires(wires.clone());
        let opts = numera_sim::RealTime { speed: 1.0, keep: 10.0, ..Default::default() };
        let mut sent = false;
        let (r, stats) = numera_sim::realtime::simulate_realtime_live(&m, &opts, &mut |res, _| {
            if !sent && res.t.last().is_some_and(|t| *t >= 0.1) {
                device.send_to(b"\n4.5\n", ("127.0.0.1", serial_port)).unwrap();
                sent = true;
            }
            numera_sim::realtime::Control::Go
        }, Some(&mut io)).unwrap();
        assert_eq!(stats.live_points, 2);
        assert_eq!(r.signals["y"].last().copied(), Some(4.5));
        let mut frames = Vec::new();
        let mut buf = [0u8; 128];
        while let Ok(n) = device.recv(&mut buf) {
            if let Some(f) = crate::live_links::CanFrame::from_datagram(&buf[..n]) {
                frames.push(f);
            }
        }
        assert!(frames.len() > 10 && frames.iter().all(|f| f.id == 512), "{} frames", frames.len());
        assert_eq!(frames[0].data, [8, 0], "2 at 0.25 a bit");
        assert_eq!(frames.last().unwrap().data, [0, 0], "the safe value");

        // a connection of the wrong kind, or a name that is not stored
        let st = Status::default();
        let mut io = KernelLive::new(Grant { read: true, write: true }, true, Controls::default(), st.clone())
            .with_wires(Wires { can: Some("Broker".into()), serial: Some("Nope".into()) });
        assert!(io.open(&points).unwrap().iter().all(|s| !s));
        let s = status(&st);
        assert!(s.iter().any(|e| e.0 == "tx" && e.1 == "error" && e.2.contains("is a mqtt connection")), "{s:?}");
        assert!(s.iter().any(|e| e.0 == "srx" && e.1 == "error" && e.2.contains("no connection called")), "{s:?}");

        // the plan names the run's CAN and serial connections
        let p = plan(&m, None, &wires).unwrap();
        let names: Vec<&str> = p["links"].as_array().unwrap().iter().map(|l| l["connection"].as_str().unwrap()).collect();
        assert_eq!(names, ["Bus", "Line"]);
        assert_eq!(p["links"][0]["writes"], json!(["a"]));
        assert!(plan(&m, None, &Wires::default()).unwrap()["links"].as_array().unwrap().is_empty());
    }

    /// Not a test: a broker, an HTTP server and a sensor on 127.0.0.1 for trying live runs in
    /// the app by hand. `NUMERA_BENCH=<folder> cargo test -p numera-kernel --lib live_bench --
    /// --ignored`: writes `ports.json` there; a file `cmd` holding `down` or `up` takes the
    /// broker away or brings it back; `seen.txt` lists what was published and posted.
    #[test]
    #[ignore]
    fn live_bench() {
        let dir = PathBuf::from(std::env::var("NUMERA_BENCH").expect("NUMERA_BENCH=<folder>"));
        let b = broker::start(Some(("ada", "pw")));
        let posted = Arc::new(Mutex::new(Vec::<String>::new()));
        let p2 = posted.clone();
        let start = Instant::now();
        let srv = crate::http::tests::server(move |m, path, _, body| {
            if m == "GET" {
                let t = start.elapsed().as_secs_f64();
                (200, format!(r#"{{"outside": {:.2}}}"#, 5.0 + 3.0 * (t / 5.0).sin()))
            } else {
                p2.lock().unwrap().push(format!("{m} {path} {body}"));
                (204, String::new())
            }
        });
        std::fs::write(dir.join("ports.json"), json!({ "mqtt": b.port, "http": srv.port }).to_string()).unwrap();
        let addr = connections::parse_address(&b.url(), "mqtt").unwrap();
        let sensor = mqtt::Client::connect(mqtt::Options::new(addr).with_login("ada", Some("pw"))).unwrap();
        let mut last = Instant::now();
        while start.elapsed() < Duration::from_secs(1800) {
            std::thread::sleep(Duration::from_millis(200));
            let t = start.elapsed().as_secs_f64();
            let _ = sensor.publish("plant/temp", format!("{:.2}", 20.0 + 4.0 * (t / 3.0).sin()).as_bytes(), 0, false);
            if let Ok(c) = std::fs::read_to_string(dir.join("cmd")) {
                let _ = std::fs::remove_file(dir.join("cmd"));
                match c.trim() {
                    "down" => {
                        b.down.store(true, std::sync::atomic::Ordering::SeqCst);
                        b.kick_all();
                    }
                    "up" => b.down.store(false, std::sync::atomic::Ordering::SeqCst),
                    _ => {}
                }
            }
            if last.elapsed() > Duration::from_secs(1) {
                last = Instant::now();
                let st = b.state.lock().unwrap();
                let mut text = format!("down {}\nconnects {}\n", b.down.load(std::sync::atomic::Ordering::SeqCst), st.connects.len());
                for p in st.published.iter().filter(|p| p.0 != "plant/temp").rev().take(30).collect::<Vec<_>>().into_iter().rev() {
                    text += &format!("mqtt {} {} qos{} retain{}\n", p.0, String::from_utf8_lossy(&p.1), p.2, p.3);
                }
                for p in posted.lock().unwrap().iter().rev().take(10) {
                    text += &format!("http {p}\n");
                }
                std::fs::write(dir.join("seen.txt"), text).unwrap();
            }
        }
    }
}
