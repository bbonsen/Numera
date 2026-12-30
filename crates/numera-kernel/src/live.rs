//! Live data for the app's own real-time run: serial ports, UDP and CAN (SocketCAN on Linux,
//! frames in UDP datagrams everywhere, and USB adapters that speak the slcan/LAWICEL text
//! protocol over a serial port).
//!
//! Each connection has a thread of its own that owns the port: a step of the model only takes
//! what has arrived and hands over what to send, so it never waits for a device. A connection
//! is opened only when the user connects it for a run; [`Link::close`] sends its last bytes (an
//! output's safe value) and then closes the port.

use crate::serial::Port;
use numera_sim::firmware::codec::{can_pack, can_unpack, line_of, message_length, period_steps, Every, Freshness, LineReader};
use numera_sim::model::{BlockKind, CanSignal};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long the worker waits for input before it looks for something to send.
const POLL: Duration = Duration::from_millis(5);

/// A port that a worker thread reads and writes.
pub trait Device: Send + 'static {
    /// What arrived (a chunk of a stream, or one datagram or frame); waits at most `wait`,
    /// and gives 0 bytes if nothing came.
    fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String>;
    fn write(&mut self, data: &[u8]) -> Result<(), String>;
}

impl Device for Port {
    fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
        Port::read(self, buffer, wait)
    }
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        Port::write(self, data)
    }
}

/// What a worker shares with the run.
#[derive(Default)]
struct Shared {
    inbox: VecDeque<Vec<u8>>,
    error: Option<String>,
}

/// A connection with its worker thread.
pub struct Link {
    name: String,
    shared: Arc<Mutex<Shared>>,
    to_send: Option<Sender<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Link {
    /// Starts the worker for `device`, called `name` in messages.
    pub fn start(name: &str, mut device: impl Device) -> Link {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = mpsc::channel();
        let (s, st) = (shared.clone(), stop.clone());
        let worker = std::thread::Builder::new()
            .name(format!("live {name}"))
            .spawn(move || {
                let mut buffer = vec![0u8; 4096];
                let fail = |e: String| s.lock().unwrap_or_else(|p| p.into_inner()).error.get_or_insert(e).clone();
                loop {
                    // what to send: all of it, also after a stop (the last values)
                    loop {
                        match rx.try_recv() {
                            Ok(data) => {
                                if let Err(e) = device.write(&data) {
                                    fail(e);
                                    return;
                                }
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    }
                    if st.load(Ordering::Relaxed) {
                        return;
                    }
                    match device.read(&mut buffer, POLL) {
                        Ok(0) => {}
                        Ok(n) => s.lock().unwrap_or_else(|p| p.into_inner()).inbox.push_back(buffer[..n].to_vec()),
                        Err(e) => {
                            fail(e);
                            return;
                        }
                    }
                }
            })
            .expect("a thread for a live connection");
        Link { name: name.to_string(), shared, to_send: Some(tx), stop, worker: Some(worker) }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// What arrived since the last call, in order (chunks of a stream, or datagrams). Does not wait.
    pub fn take(&self) -> Vec<Vec<u8>> {
        self.shared.lock().unwrap_or_else(|p| p.into_inner()).inbox.drain(..).collect()
    }

    /// Hands `data` to the worker to send. Does not wait.
    pub fn send(&self, data: Vec<u8>) {
        if let Some(tx) = &self.to_send {
            let _ = tx.send(data);
        }
    }

    /// Why the connection stopped working, if it did (the port went away, a write failed).
    pub fn error(&self) -> Option<String> {
        self.shared.lock().unwrap_or_else(|p| p.into_inner()).error.clone()
    }

    /// Sends `last` (the safe values, if any) after everything handed over before, then closes
    /// the port. Waits for the worker.
    pub fn close(mut self, last: Option<Vec<u8>>) -> Option<String> {
        if let Some(data) = last {
            self.send(data);
        }
        self.finish();
        self.error()
    }

    fn finish(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // the worker sends what is queued, sees the stop and ends
        self.to_send = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.finish();
    }
}

/// UDP: datagrams from anyone to a local port, and datagrams to one address.
pub struct Udp {
    socket: std::net::UdpSocket,
    to: std::net::SocketAddr,
    name: String,
}

impl Udp {
    /// Receives on `local` (`PORT` or `HOST:PORT`; port 0 picks a free one) and sends to `to` (`HOST:PORT`).
    pub fn open(local: &str, to: &str) -> Result<Udp, String> {
        use std::net::ToSocketAddrs;
        let name = format!("udp {local} → {to}");
        let local = if local.contains(':') { local.to_string() } else { format!("0.0.0.0:{local}") };
        let to = to.to_socket_addrs().map_err(|e| format!("{to}: {e}"))?.next().ok_or_else(|| format!("{to}: no such host"))?;
        let socket = std::net::UdpSocket::bind(&local).map_err(|e| format!("cannot receive on UDP {local}: {e}"))?;
        Ok(Udp { socket, to, name })
    }

    /// The local port it receives on.
    pub fn port(&self) -> u16 {
        self.socket.local_addr().map_or(0, |a| a.port())
    }
}

impl Device for Udp {
    fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
        use std::io::ErrorKind;
        self.socket.set_read_timeout(Some(wait.max(Duration::from_millis(1)))).map_err(|e| format!("{}: {e}", self.name))?;
        match self.socket.recv(buffer) {
            Ok(n) => Ok(n),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted | ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset) => Ok(0),
            Err(e) => Err(format!("{}: {e}", self.name)),
        }
    }
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        use std::io::ErrorKind;
        match self.socket.send_to(data, self.to) {
            Ok(_) => Ok(()),
            // nobody listens there (yet): the datagram is lost, as on a bus without receivers
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset | ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(()),
            Err(e) => Err(format!("{}: {e}", self.name)),
        }
    }
}

/// A CAN frame.
#[derive(Clone, Debug, PartialEq)]
pub struct CanFrame {
    /// 11 or 29 bits.
    pub id: u32,
    pub extended: bool,
    /// A CAN FD frame (up to 64 data bytes).
    pub fd: bool,
    pub data: Vec<u8>,
}

/// Linux's flag for a 29-bit identifier, which the datagrams use too.
const EXTENDED: u32 = 0x8000_0000;
/// In a datagram's sixth byte: CANFD_BRS | CANFD_FDF.
const FD_FLAGS: u8 = 0x05;

impl CanFrame {
    /// The frame as a datagram, as the generated desktop programs send it: Linux's `struct
    /// can_frame` (16 bytes) or `struct canfd_frame` (72 bytes), little-endian.
    pub fn to_datagram(&self) -> Vec<u8> {
        let mut d = vec![0u8; if self.fd { 72 } else { 16 }];
        let id = if self.extended { (self.id & 0x1FFF_FFFF) | EXTENDED } else { self.id & 0x7FF };
        d[..4].copy_from_slice(&id.to_le_bytes());
        let n = self.data.len().min(d.len() - 8);
        d[4] = n as u8;
        d[5] = if self.fd { FD_FLAGS } else { 0 };
        d[8..8 + n].copy_from_slice(&self.data[..n]);
        d
    }

    /// A datagram of 16 or 72 bytes as a frame; anything else is not one.
    pub fn from_datagram(d: &[u8]) -> Option<CanFrame> {
        if d.len() != 16 && d.len() != 72 {
            return None;
        }
        let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
        let extended = id & EXTENDED != 0;
        let n = (d[4] as usize).min(d.len() - 8);
        Some(CanFrame { id: if extended { id & 0x1FFF_FFFF } else { id & 0x7FF }, extended, fd: d.len() == 72, data: d[8..8 + n].to_vec() })
    }

    /// The frame in the slcan text protocol: `tIIILDD…` (11 bits) or `TIIIIIIIILDD…` (29 bits) and CR.
    pub fn to_slcan(&self) -> Result<String, String> {
        if self.fd || self.data.len() > 8 {
            return Err("slcan adapters send classic CAN frames of up to 8 bytes, not CAN FD".into());
        }
        let mut s = if self.extended { format!("T{:08X}", self.id & 0x1FFF_FFFF) } else { format!("t{:03X}", self.id & 0x7FF) };
        s.push_str(&self.data.len().to_string());
        for b in &self.data {
            s.push_str(&format!("{b:02X}"));
        }
        s.push('\r');
        Ok(s)
    }

    /// A received slcan line (without its CR) as a frame: `t`/`T` data frames; remote frames
    /// (`r`/`R`), answers and errors are not frames. A timestamp after the data is ignored.
    pub fn from_slcan(line: &[u8]) -> Option<CanFrame> {
        let (extended, digits) = match line.first()? {
            b't' => (false, 3),
            b'T' => (true, 8),
            _ => return None,
        };
        let hex = |s: &[u8]| std::str::from_utf8(s).ok().and_then(|s| u32::from_str_radix(s, 16).ok());
        let id = hex(line.get(1..1 + digits)?)?;
        let n = (*line.get(1 + digits)? as char).to_digit(10)? as usize;
        if n > 8 {
            return None;
        }
        let start = 2 + digits;
        let data = (0..n).map(|k| hex(line.get(start + 2 * k..start + 2 * k + 2)?).map(|b| b as u8)).collect::<Option<Vec<u8>>>()?;
        Some(CanFrame { id, extended, fd: false, data })
    }
}

/// The slcan command that sets a bit rate (`S0` … `S8`).
fn slcan_speed(bitrate: u32) -> Result<&'static str, String> {
    Ok(match bitrate {
        10_000 => "S0\r",
        20_000 => "S1\r",
        50_000 => "S2\r",
        100_000 => "S3\r",
        125_000 => "S4\r",
        250_000 => "S5\r",
        500_000 => "S6\r",
        800_000 => "S7\r",
        1_000_000 => "S8\r",
        _ => return Err(format!("slcan adapters take 10, 20, 50, 100, 125, 250, 500, 800 or 1000 kbit/s, not {} kbit/s", bitrate as f64 / 1e3)),
    })
}

/// Where the frames of a CAN connection travel.
pub enum CanKind {
    /// Frames in UDP datagrams, as the generated desktop programs send them.
    Udp,
    /// An slcan adapter on a serial port: the text protocol.
    Slcan,
    /// A SocketCAN interface (Linux).
    SocketCan,
}

/// A CAN bus: frames in and out, on a [`Link`].
pub struct CanBus {
    link: Link,
    kind: CanKind,
    /// The text of an slcan line that has not ended yet.
    partial: Vec<u8>,
    /// For frames in UDP datagrams: the local port they arrive on.
    port: u16,
}

impl CanBus {
    /// Frames in UDP datagrams: received on `local`, sent to `to`.
    pub fn udp(local: &str, to: &str) -> Result<CanBus, String> {
        let u = Udp::open(local, to)?;
        let port = u.port();
        Ok(CanBus { link: Link::start(&format!("CAN over UDP {local}"), u), kind: CanKind::Udp, partial: Vec::new(), port })
    }

    /// An slcan (LAWICEL) USB adapter on serial port `port`, at `bitrate` on the bus. The adapter
    /// is closed first (in case it was left open), set to the bit rate and opened.
    pub fn slcan(port: &str, bitrate: u32) -> Result<CanBus, String> {
        let speed = slcan_speed(bitrate)?;
        // the serial speed of such adapters hardly matters (USB); 115200 suits those that care
        let p = Port::open(port, 115_200)?;
        let link = Link::start(&format!("slcan {port}"), p);
        link.send(format!("\r\rC\r{speed}O\r").into_bytes());
        Ok(CanBus { link, kind: CanKind::Slcan, partial: Vec::new(), port: 0 })
    }

    /// A SocketCAN interface such as `can0` or `vcan0` (Linux; set its bit rate with `ip link` first).
    pub fn socketcan(interface: &str) -> Result<CanBus, String> {
        let s = socketcan::Socket::open(interface)?;
        Ok(CanBus { link: Link::start(&format!("CAN {interface}"), s), kind: CanKind::SocketCan, partial: Vec::new(), port: 0 })
    }

    /// The frames that arrived since the last call. Does not wait.
    pub fn receive(&mut self) -> Vec<CanFrame> {
        let mut frames = Vec::new();
        for chunk in self.link.take() {
            match self.kind {
                CanKind::Udp | CanKind::SocketCan => frames.extend(CanFrame::from_datagram(&chunk)),
                CanKind::Slcan => {
                    for b in chunk {
                        if b == b'\r' || b == b'\n' || b == 7 {
                            frames.extend(CanFrame::from_slcan(&self.partial));
                            self.partial.clear();
                        } else if self.partial.len() < 64 {
                            self.partial.push(b);
                        }
                    }
                }
            }
        }
        frames
    }

    /// Hands a frame to the worker. Does not wait.
    pub fn send(&self, frame: &CanFrame) -> Result<(), String> {
        let bytes = match self.kind {
            CanKind::Udp | CanKind::SocketCan => frame.to_datagram(),
            CanKind::Slcan => frame.to_slcan()?.into_bytes(),
        };
        self.link.send(bytes);
        Ok(())
    }

    pub fn error(&self) -> Option<String> {
        self.link.error()
    }

    /// For frames in UDP datagrams: the local port they arrive on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Sends `last` (the safe values), then closes; an slcan adapter is closed on the bus too.
    pub fn close(self, last: &[CanFrame]) -> Option<String> {
        let mut bytes = Vec::new();
        for f in last {
            match self.kind {
                CanKind::Slcan => bytes.extend(f.to_slcan().unwrap_or_default().into_bytes()),
                // one datagram each
                _ => self.link.send(f.to_datagram()),
            }
        }
        if let CanKind::Slcan = self.kind {
            bytes.extend_from_slice(b"C\r");
        }
        self.link.close((!bytes.is_empty()).then_some(bytes))
    }
}

/// A serial port as a stream of bytes, on a [`Link`].
pub fn serial(port: &str, baud: u32) -> Result<Link, String> {
    Ok(Link::start(port, Port::open(port, baud)?))
}

/// Where a run's serial blocks send and receive: a serial port, or lines of text in UDP datagrams.
#[derive(Clone, Debug, PartialEq)]
pub enum SerialLink {
    Port { port: String, baud: u32 },
    Udp { local: String, to: String },
}

/// Where a run's CAN blocks send and receive.
#[derive(Clone, Debug, PartialEq)]
pub enum CanLink {
    /// Frames in UDP datagrams (as the generated desktop programs send them).
    Udp { local: String, to: String },
    /// An slcan (LAWICEL) USB adapter on a serial port.
    Slcan { port: String, bitrate: u32 },
    /// A SocketCAN interface (Linux).
    SocketCan { interface: String },
}

/// The connections that the user made for one run. Blocks without one keep their simulated
/// behaviour (a receiving block gives its `value`s, a sending block sends nothing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connections {
    pub serial: Option<SerialLink>,
    pub can: Option<CanLink>,
}

impl Connections {
    /// From the run's arguments: `{ "serial": { "port", "baud" } | { "udp", "to" },
    /// "can": { "udp", "to" } | { "slcan", "bitrate" } | { "socketcan" } }`.
    pub fn from_json(v: &serde_json::Value) -> Result<Connections, String> {
        let text = |o: &serde_json::Value, k: &str| -> Option<String> {
            match o.get(k)? {
                serde_json::Value::String(s) => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        };
        let number = |o: &serde_json::Value, k: &str, default: u32| -> Result<u32, String> {
            match o.get(k) {
                None => Ok(default),
                Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| format!("`{k}` must be a whole number")),
            }
        };
        let mut c = Connections::default();
        if let Some(s) = v.get("serial").filter(|s| !s.is_null()) {
            c.serial = Some(if let Some(port) = text(s, "port") {
                SerialLink::Port { port, baud: number(s, "baud", 115_200)? }
            } else if let (Some(local), Some(to)) = (text(s, "udp"), text(s, "to")) {
                SerialLink::Udp { local, to }
            } else {
                return Err("a serial connection is { \"port\": \"COM3\", \"baud\": 115200 } or { \"udp\": PORT, \"to\": \"HOST:PORT\" }".into());
            });
        }
        if let Some(s) = v.get("can").filter(|s| !s.is_null()) {
            c.can = Some(if let (Some(local), Some(to)) = (text(s, "udp"), text(s, "to")) {
                CanLink::Udp { local, to }
            } else if let Some(port) = text(s, "slcan") {
                CanLink::Slcan { port, bitrate: number(s, "bitrate", 500_000)? }
            } else if let Some(interface) = text(s, "socketcan") {
                CanLink::SocketCan { interface }
            } else {
                return Err("a CAN connection is { \"udp\": PORT, \"to\": \"HOST:PORT\" }, { \"slcan\": \"/dev/…\", \"bitrate\": 500000 } or { \"socketcan\": \"can0\" }".into());
            });
        }
        Ok(c)
    }
}

/// A receiving block in a run.
struct Rx {
    id: String,
    /// For CAN: the message and its signals; for serial: none.
    can: Option<(u32, bool, Vec<CanSignal>)>,
    values: Vec<f64>,
    status: bool,
    fresh: Freshness,
    arrived: bool,
}

/// A sending block in a run.
struct Tx {
    id: String,
    /// For CAN: the message, its signals, its data length and whether it is CAN FD.
    can: Option<(u32, bool, Vec<CanSignal>, usize, bool)>,
    every: Every,
}

/// The CAN and serial blocks of a model in a real-time run, on the connections the user made:
/// in each step [`LiveBlocks::receive`] gives the receiving blocks' outputs, and
/// [`LiveBlocks::transmit`] sends a sending block's inputs, encoded and timed as the generated C
/// does it. Nothing here waits for a device.
pub struct LiveBlocks {
    serial: Option<Link>,
    lines: Option<LineReader>,
    can: Option<CanBus>,
    rx: Vec<Rx>,
    tx: Vec<Tx>,
}

impl LiveBlocks {
    /// The model's I/O blocks `(id, kind)` (of the flattened model, as the run names them),
    /// and the run's connections, which are opened here. Blocks without a connection are left
    /// out: the run simulates them.
    pub fn open<'a>(blocks: impl IntoIterator<Item = (&'a str, &'a BlockKind)>, dt: f64, connections: &Connections) -> Result<LiveBlocks, String> {
        let (mut rx, mut tx) = (Vec::new(), Vec::new());
        let mut lines = None;
        let (mut any_serial, mut any_can, mut any_fd) = (false, false, false);
        for (id, kind) in blocks {
            match kind {
                BlockKind::CanReceive { message, extended, signals, status, timeout, .. } if connections.can.is_some() => {
                    any_can = true;
                    any_fd |= message_length(signals) > 8;
                    rx.push(Rx { id: id.into(), can: Some((*message, *extended, signals.clone())), values: signals.iter().map(|s| s.value).collect(), status: *status, fresh: Freshness::new(*timeout, dt), arrived: false });
                }
                BlockKind::CanTransmit { message, extended, signals, period, bytes } if connections.can.is_some() => {
                    any_can = true;
                    let len = bytes.map_or_else(|| message_length(signals), |b| b as usize);
                    any_fd |= len > 8;
                    tx.push(Tx { id: id.into(), can: Some((*message, *extended, signals.clone(), len, len > 8)), every: Every::new(period_steps(*period, dt)) });
                }
                BlockKind::SerialReceive { signals, status, timeout, .. } if connections.serial.is_some() => {
                    any_serial = true;
                    lines = Some(LineReader::new(signals.len()));
                    rx.push(Rx { id: id.into(), can: None, values: signals.iter().map(|s| s.value).collect(), status: *status, fresh: Freshness::new(*timeout, dt), arrived: false });
                }
                BlockKind::SerialTransmit { period, .. } if connections.serial.is_some() => {
                    any_serial = true;
                    tx.push(Tx { id: id.into(), can: None, every: Every::new(period_steps(*period, dt)) });
                }
                _ => {}
            }
        }
        if rx.iter().filter(|r| r.can.is_none()).count() > 1 || tx.iter().filter(|t| t.can.is_none()).count() > 1 {
            return Err("one serial port takes one serial_receive and one serial_transmit block; use one block with all numbers".into());
        }
        // a port is opened only if a block uses it
        let serial = match (&connections.serial, any_serial) {
            (Some(SerialLink::Port { port, baud }), true) => Some(serial(port, *baud)?),
            (Some(SerialLink::Udp { local, to }), true) => Some(Link::start(&format!("serial over UDP {local}"), Udp::open(local, to)?)),
            _ => None,
        };
        let can = match (&connections.can, any_can) {
            (Some(CanLink::Slcan { .. }), true) if any_fd => return Err("this model sends or receives CAN FD messages (more than 8 bytes), which slcan adapters cannot".into()),
            (Some(CanLink::Udp { local, to }), true) => Some(CanBus::udp(local, to)?),
            (Some(CanLink::Slcan { port, bitrate }), true) => Some(CanBus::slcan(port, *bitrate)?),
            (Some(CanLink::SocketCan { interface }), true) => Some(CanBus::socketcan(interface)?),
            _ => None,
        };
        Ok(LiveBlocks { serial, lines, can, rx, tx })
    }

    /// Whether a block is live in this run (else the run simulates it).
    pub fn handles(&self, id: &str) -> bool {
        self.rx.iter().any(|r| r.id == id) || self.tx.iter().any(|t| t.id == id)
    }

    /// The local UDP port that CAN frames arrive on, for frames in UDP datagrams.
    pub fn can_port(&self) -> Option<u16> {
        self.can.as_ref().map(CanBus::port).filter(|p| *p != 0)
    }

    /// Once per step, before the model's step: the outputs of each live receiving block, its
    /// signals and then (with `status`) `new` and `timed_out` as 0 or 1. A message that arrived
    /// since the last step gives new values; else they stay.
    pub fn receive(&mut self) -> Vec<(String, Vec<f64>)> {
        if let Some(can) = &mut self.can {
            for f in can.receive() {
                // the newest frame of a message wins, as on a board
                if let Some(r) = self.rx.iter_mut().find(|r| r.can.as_ref().is_some_and(|(m, e, _)| *m == f.id && *e == f.extended)) {
                    let (_, _, signals) = r.can.as_ref().unwrap();
                    r.values = signals.iter().map(|s| can_unpack(&f.data, s)).collect();
                    r.arrived = true;
                }
            }
        }
        if let (Some(link), Some(lines)) = (&self.serial, &mut self.lines) {
            for chunk in link.take() {
                if let (Some(x), _) = lines.push(&chunk, false) {
                    if let Some(r) = self.rx.iter_mut().find(|r| r.can.is_none()) {
                        r.values = x;
                        r.arrived = true;
                    }
                }
            }
        }
        self.rx
            .iter_mut()
            .map(|r| {
                let (new, late) = r.fresh.step(std::mem::take(&mut r.arrived));
                let mut out = r.values.clone();
                if r.status {
                    out.push(f64::from(u8::from(new)));
                    out.push(f64::from(u8::from(late)));
                }
                (r.id.clone(), out)
            })
            .collect()
    }

    /// Once per step, after the model's step: a live sending block's inputs, sent when its
    /// period says so.
    pub fn transmit(&mut self, id: &str, inputs: &[f64]) -> Result<(), String> {
        let Some(t) = self.tx.iter_mut().find(|t| t.id == id) else { return Ok(()) };
        if !t.every.step() {
            return Ok(());
        }
        match &t.can {
            Some((message, extended, signals, len, fd)) => {
                let Some(can) = &self.can else { return Ok(()) };
                can.send(&can_frame(*message, *extended, signals, *len, *fd, inputs))
            }
            None => {
                if let Some(link) = &self.serial {
                    link.send(line_of(inputs).into_bytes());
                }
                Ok(())
            }
        }
    }

    /// Why a connection stopped working, if one did: the run should stop.
    pub fn error(&self) -> Option<String> {
        self.serial.as_ref().and_then(Link::error).or_else(|| self.can.as_ref().and_then(CanBus::error))
    }

    /// Ends the run's I/O: each sending block whose id is in `safe` sends those values once,
    /// then the ports close. Returns the errors on the way.
    pub fn close(self, safe: &[(String, Vec<f64>)]) -> Vec<String> {
        let mut errors = Vec::new();
        let mut frames = Vec::new();
        let mut line = None;
        for (id, values) in safe {
            match self.tx.iter().find(|t| &t.id == id).map(|t| &t.can) {
                Some(Some((message, extended, signals, len, fd))) => frames.push(can_frame(*message, *extended, signals, *len, *fd, values)),
                Some(None) => line = Some(line_of(values).into_bytes()),
                None => {}
            }
        }
        if let Some(can) = self.can {
            errors.extend(can.close(&frames));
        }
        if let Some(link) = self.serial {
            errors.extend(link.close(line));
        }
        errors
    }
}

/// A message with its signals packed, as `can_send` sends it.
fn can_frame(message: u32, extended: bool, signals: &[CanSignal], len: usize, fd: bool, inputs: &[f64]) -> CanFrame {
    let mut data = vec![0u8; 64];
    for (s, v) in signals.iter().zip(inputs) {
        can_pack(&mut data, s, *v);
    }
    data.truncate(len);
    CanFrame { id: message, extended, fd, data }
}

#[cfg(target_os = "linux")]
mod socketcan {
    //! A raw CAN socket of Linux. Its frames are `struct can_frame` / `struct canfd_frame`,
    //! the same bytes as the datagrams of [`super::CanFrame::to_datagram`] on a little-endian
    //! computer.
    use std::time::Duration;

    pub struct Socket {
        fd: libc::c_int,
        name: String,
    }

    impl Socket {
        pub fn open(interface: &str) -> Result<Socket, String> {
            let name = interface.to_string();
            if interface.is_empty() || interface.len() >= libc::IFNAMSIZ {
                return Err(format!("`{interface}` is not a CAN interface name"));
            }
            // SAFETY: plain socket calls; `addr` and `ifr` are zeroed C structs filled before use,
            // and the descriptor is closed when `Socket` is dropped (or here on an error).
            unsafe {
                let fd = libc::socket(libc::PF_CAN, libc::SOCK_RAW, libc::CAN_RAW);
                if fd < 0 {
                    return Err(format!("CAN {name}: {}", std::io::Error::last_os_error()));
                }
                let s = Socket { fd, name };
                // CAN FD frames too
                let on: libc::c_int = 1;
                libc::setsockopt(fd, libc::SOL_CAN_RAW, libc::CAN_RAW_FD_FRAMES, &on as *const _ as *const libc::c_void, std::mem::size_of::<libc::c_int>() as libc::socklen_t);
                let index = {
                    let c = std::ffi::CString::new(interface).map_err(|_| format!("`{interface}` is not a CAN interface name"))?;
                    libc::if_nametoindex(c.as_ptr())
                };
                if index == 0 {
                    return Err(format!("there is no CAN interface {interface} (`ip link` lists them)"));
                }
                let mut addr: libc::sockaddr_can = std::mem::zeroed();
                addr.can_family = libc::AF_CAN as libc::sa_family_t;
                addr.can_ifindex = index as libc::c_int;
                if libc::bind(fd, &addr as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_can>() as libc::socklen_t) < 0 {
                    return Err(format!("CAN {interface}: {}", std::io::Error::last_os_error()));
                }
                Ok(s)
            }
        }
    }

    impl super::Device for Socket {
        fn read(&mut self, buffer: &mut [u8], wait: Duration) -> Result<usize, String> {
            let mut p = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd, and a buffer of its own length.
            unsafe {
                if libc::poll(&mut p, 1, wait.as_millis() as libc::c_int) <= 0 {
                    return Ok(0);
                }
                let n = libc::read(self.fd, buffer.as_mut_ptr() as *mut libc::c_void, buffer.len().min(72));
                if n < 0 {
                    return Err(format!("CAN {}: {}", self.name, std::io::Error::last_os_error()));
                }
                // remote and error frames are not data
                let id = u32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
                if id & (libc::CAN_RTR_FLAG | libc::CAN_ERR_FLAG) != 0 {
                    return Ok(0);
                }
                Ok(n as usize)
            }
        }
        fn write(&mut self, data: &[u8]) -> Result<(), String> {
            // SAFETY: writes `data` as it is: a can_frame or canfd_frame.
            let n = unsafe { libc::write(self.fd, data.as_ptr() as *const libc::c_void, data.len()) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                // a full queue (no one acknowledges on the bus): this frame is lost
                if e.raw_os_error() == Some(libc::ENOBUFS) || e.kind() == std::io::ErrorKind::WouldBlock {
                    return Ok(());
                }
                return Err(format!("CAN {}: {e}", self.name));
            }
            Ok(())
        }
    }

    impl Drop for Socket {
        fn drop(&mut self) {
            // SAFETY: the descriptor is ours and still open.
            unsafe { libc::close(self.fd) };
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod socketcan {
    pub struct Socket;

    impl Socket {
        pub fn open(interface: &str) -> Result<Socket, String> {
            Err(format!("CAN interface {interface}: only Linux has CAN interfaces (SocketCAN); on this computer use an slcan USB adapter on its serial port, or frames in UDP datagrams"))
        }
    }

    impl super::Device for Socket {
        fn read(&mut self, _: &mut [u8], _: std::time::Duration) -> Result<usize, String> {
            Ok(0)
        }
        fn write(&mut self, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Waits until `done` holds, at most 10 s (a busy computer may be slow; a broken link never gets there).
    fn until(mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn frames_as_datagrams_and_slcan_text() {
        let f = CanFrame { id: 0x123, extended: false, fd: false, data: vec![0xDE, 0xAD] };
        let d = f.to_datagram();
        assert_eq!(d.len(), 16);
        assert_eq!(&d[..8], &[0x23, 0x01, 0, 0, 2, 0, 0, 0]);
        assert_eq!(CanFrame::from_datagram(&d), Some(f.clone()));
        let x = CanFrame { id: 0x1ABC_DEF0, extended: true, fd: true, data: (0..12).collect() };
        let d = x.to_datagram();
        assert_eq!((d.len(), d[3] & 0x80, d[5]), (72, 0x80, 0x05));
        assert_eq!(CanFrame::from_datagram(&d), Some(x.clone()));
        assert_eq!(CanFrame::from_datagram(&[0; 10]), None);
        assert_eq!(f.to_slcan().unwrap(), "t1232DEAD\r");
        assert_eq!(CanFrame::from_slcan(b"t1232DEAD"), Some(f));
        let e = CanFrame { id: 0x1ABC_DEF0, extended: true, fd: false, data: vec![1] };
        assert_eq!(e.to_slcan().unwrap(), "T1ABCDEF0101\r");
        assert_eq!(CanFrame::from_slcan(b"T1ABCDEF0101"), Some(e));
        // with a timestamp; remote frames, errors and nonsense are not frames
        assert_eq!(CanFrame::from_slcan(b"t1231112A3F").map(|f| f.data), Some(vec![0x11]));
        assert!(CanFrame::from_slcan(b"r1230").is_none() && CanFrame::from_slcan(b"t12").is_none() && CanFrame::from_slcan(b"").is_none());
        assert!(x.to_slcan().is_err());
        assert!(slcan_speed(333_000).is_err());
    }

    #[test]
    fn udp_both_ways_without_waiting_in_a_step() {
        let a = Udp::open("127.0.0.1:0", "127.0.0.1:9").unwrap();
        let pa = a.port();
        let me = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let a = Udp { to: me.local_addr().unwrap(), ..a };
        let link = Link::start("test", a);
        let t = Instant::now();
        link.send(b"hello".to_vec());
        assert!(link.take().is_empty());
        assert!(t.elapsed() < Duration::from_millis(500), "a step does not wait");
        let mut buf = [0u8; 64];
        me.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let n = me.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"hello");
        me.send_to(b"one", ("127.0.0.1", pa)).unwrap();
        me.send_to(b"two", ("127.0.0.1", pa)).unwrap();
        let mut got = Vec::new();
        assert!(until(|| {
            got.extend(link.take());
            got.len() == 2
        }));
        assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
        // the last values go out before the port closes
        assert_eq!(link.close(Some(b"safe".to_vec())), None);
        let n = me.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"safe");
    }

    #[test]
    fn can_frames_in_udp_datagrams() {
        let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut bus = CanBus::udp("127.0.0.1:0", &other.local_addr().unwrap().to_string()).unwrap();
        let f = CanFrame { id: 0x201, extended: false, fd: false, data: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        bus.send(&f).unwrap();
        let mut buf = [0u8; 128];
        other.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let n = other.recv(&mut buf).unwrap();
        assert_eq!(CanFrame::from_datagram(&buf[..n]), Some(f.clone()));
        // what the generated desktop program sends arrives as a frame; other datagrams do not
        let x = CanFrame { id: 0x18FF_0001, extended: true, fd: false, data: vec![9; 3] };
        other.send_to(b"not a frame", ("127.0.0.1", bus.port())).unwrap();
        other.send_to(&x.to_datagram(), ("127.0.0.1", bus.port())).unwrap();
        let mut got = Vec::new();
        assert!(until(|| {
            got.extend(bus.receive());
            !got.is_empty()
        }));
        assert_eq!(got, [x]);
        // the safe value goes out once when the bus closes
        assert_eq!(bus.close(std::slice::from_ref(&f)), None);
        let n = other.recv(&mut buf).unwrap();
        assert_eq!(CanFrame::from_datagram(&buf[..n]), Some(f));
    }

    fn signal(name: &str, start: u32, length: u32, signed: bool, scale: f64, value: f64) -> CanSignal {
        CanSignal { name: name.into(), start, length, order: numera_sim::model::ByteOrder::Little, signed, scale, offset: 0.0, value }
    }

    fn receive_until(live: &mut LiveBlocks, id: &str, want: impl Fn(&[f64]) -> bool) -> Vec<f64> {
        let mut last = Vec::new();
        assert!(
            until(|| {
                last = live.receive().into_iter().find(|(i, _)| i == id).unwrap().1;
                want(&last)
            }),
            "{id}: {last:?}"
        );
        last
    }

    #[test]
    fn can_blocks_on_frames_in_udp_datagrams() {
        let dt = 0.01;
        let rx = BlockKind::CanReceive { message: 0x100, extended: false, signals: vec![signal("speed", 0, 16, false, 0.1, 5.0), signal("torque", 16, 12, true, 0.5, 0.0)], status: true, timeout: 0.03, sim_input: false };
        let tx = BlockKind::CanTransmit { message: 0x200, extended: true, signals: vec![signal("duty", 0, 8, false, 0.5, 0.0)], period: Some(0.02), bytes: None };
        let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        other.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let connections = Connections { can: Some(CanLink::Udp { local: "127.0.0.1:0".into(), to: other.local_addr().unwrap().to_string() }), serial: None };
        let mut live = LiveBlocks::open([("rx", &rx), ("tx", &tx), ("other", &BlockKind::Outport)], dt, &connections).unwrap();
        assert!(live.handles("rx") && live.handles("tx") && !live.handles("other"));
        // before the first message: the signals' values; no message yet, not timed out yet
        assert_eq!(live.receive(), [("rx".to_string(), vec![5.0, 0.0, 0.0, 0.0])]);
        // a frame as a board sends it: speed 123.4 (raw 1234), torque -3 (raw -6)
        let mut data = [0u8; 8];
        data[..2].copy_from_slice(&1234u16.to_le_bytes());
        data[2] = 0xFA;
        data[3] = 0x0F;
        let frame = CanFrame { id: 0x100, extended: false, fd: false, data: data[..4].to_vec() };
        other.send_to(&frame.to_datagram(), ("127.0.0.1", live.can_port().unwrap())).unwrap();
        let got = receive_until(&mut live, "rx", |v| v[2] == 1.0);
        let RxKind(signals) = RxKind(match &rx { BlockKind::CanReceive { signals, .. } => signals.clone(), _ => unreachable!() });
        assert_eq!(got, [can_unpack(&data, &signals[0]), can_unpack(&data, &signals[1]), 1.0, 0.0]);
        assert!((got[0] - 123.4).abs() < 1e-9 && got[1] == -3.0, "{got:?}");
        // then no new message: the values stay, and after 3 steps (0.03 s) it has timed out
        let steps: Vec<Vec<f64>> = (0..3).map(|_| live.receive()[0].1.clone()).collect();
        assert_eq!(steps.iter().map(|v| (v[0], v[2], v[3])).collect::<Vec<_>>(), [(got[0], 0.0, 0.0), (got[0], 0.0, 0.0), (got[0], 0.0, 1.0)]);
        // sending every 2 steps, from the first
        let mut buf = [0u8; 128];
        for k in 0..4 {
            live.transmit("tx", &[10.0 + k as f64]).unwrap();
        }
        let mut sent = Vec::new();
        for _ in 0..2 {
            let n = other.recv(&mut buf).unwrap();
            sent.push(CanFrame::from_datagram(&buf[..n]).unwrap());
        }
        assert_eq!(sent.iter().map(|f| (f.id, f.extended, f.data.clone())).collect::<Vec<_>>(), [(0x200, true, vec![20]), (0x200, true, vec![24])]);
        // on stop: the safe value once, then the port closes
        assert!(live.close(&[("tx".into(), vec![0.0])]).is_empty());
        let n = other.recv(&mut buf).unwrap();
        assert_eq!(CanFrame::from_datagram(&buf[..n]).unwrap().data, [0]);
    }

    struct RxKind(Vec<CanSignal>);

    #[test]
    fn connections_from_the_run_arguments() {
        let c = Connections::from_json(&serde_json::json!({ "serial": { "port": "COM3" }, "can": { "slcan": "/dev/cu.usbmodem1", "bitrate": 250000 } })).unwrap();
        assert_eq!(c.serial, Some(SerialLink::Port { port: "COM3".into(), baud: 115_200 }));
        assert_eq!(c.can, Some(CanLink::Slcan { port: "/dev/cu.usbmodem1".into(), bitrate: 250_000 }));
        let c = Connections::from_json(&serde_json::json!({ "can": { "udp": 17730, "to": "127.0.0.1:17731" } })).unwrap();
        assert_eq!((c.serial, c.can), (None, Some(CanLink::Udp { local: "17730".into(), to: "127.0.0.1:17731".into() })));
        assert!(Connections::from_json(&serde_json::json!({ "can": { "bus": 1 } })).is_err());
        assert_eq!(Connections::from_json(&serde_json::json!({})).unwrap(), Connections::default());
        // a block without a connection is simulated, and nothing is opened
        let tx = BlockKind::SerialTransmit { signals: vec![], period: None };
        let live = LiveBlocks::open([("tx", &tx)], 0.01, &Connections::default()).unwrap();
        assert!(!live.handles("tx") && live.serial.is_none());
    }

    /// A pseudo-terminal of our own: the test is the device on its master side.
    #[cfg(unix)]
    fn pty() -> (std::fs::File, String) {
        use std::os::fd::FromRawFd;
        // SAFETY: plain calls of the pseudo-terminal API; the master is owned by the File.
        unsafe {
            let m = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(m >= 0 && libc::grantpt(m) == 0 && libc::unlockpt(m) == 0);
            let name = std::ffi::CStr::from_ptr(libc::ptsname(m)).to_string_lossy().into_owned();
            (std::fs::File::from_raw_fd(m), name)
        }
    }

    /// Reads from the master side until `want` holds of all that came.
    #[cfg(unix)]
    fn read_until(master: &mut std::fs::File, want: impl Fn(&str) -> bool) -> String {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let mut all = String::new();
        let end = Instant::now() + Duration::from_secs(10);
        while !want(&all) && Instant::now() < end {
            let mut p = libc::pollfd { fd: master.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            if unsafe { libc::poll(&mut p, 1, 50) } > 0 {
                let mut buf = [0u8; 256];
                let n = master.read(&mut buf).unwrap_or(0);
                all.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        }
        all
    }

    #[cfg(unix)]
    #[test]
    fn serial_blocks_on_a_pseudo_terminal() {
        use std::io::Write;
        let (mut master, name) = pty();
        let rx = BlockKind::SerialReceive { signals: vec![numera_sim::model::SerialSignal { name: "a".into(), value: 7.0 }, numera_sim::model::SerialSignal { name: "b".into(), value: 0.0 }], status: false, timeout: 1.0, sim_input: false };
        let tx = BlockKind::SerialTransmit { signals: vec![], period: None };
        let connections = Connections { serial: Some(SerialLink::Port { port: name, baud: 115_200 }), can: None };
        let mut live = LiveBlocks::open([("rx", &rx), ("tx", &tx)], 0.01, &connections).unwrap();
        assert_eq!(live.receive()[0].1, [7.0, 0.0]);
        // the rest of a line from before the run is skipped; then the newest line counts
        master.write_all(b"99,99\n1.5,-2\r\n").unwrap();
        assert_eq!(receive_until(&mut live, "rx", |v| v[0] == 1.5), [1.5, -2.0]);
        live.transmit("tx", &[0.25, 1e7]).unwrap();
        assert_eq!(read_until(&mut master, |s| s.ends_with('\n')), "0.25,1e7\n");
        // (the port waits until its last bytes are out, so they are read while it closes)
        let closing = std::thread::spawn(move || live.close(&[("tx".into(), vec![0.0, 0.0])]));
        assert_eq!(read_until(&mut master, |s| s.ends_with('\n')), "0,0\n");
        assert!(closing.join().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn an_slcan_adapter_on_a_pseudo_terminal() {
        use std::io::Write;
        let (mut master, name) = pty();
        let mut bus = CanBus::slcan(&name, 500_000).unwrap();
        // the adapter is closed, set to 500 kbit/s and opened
        assert_eq!(read_until(&mut master, |s| s.ends_with("O\r")), "\r\rC\rS6\rO\r");
        // its answers (CR), an error (BEL) and a frame with a timestamp
        master.write_all(b"\r\x07t12320102A3F\r").unwrap();
        let mut got = Vec::new();
        assert!(until(|| {
            got.extend(bus.receive());
            !got.is_empty()
        }));
        assert_eq!(got, [CanFrame { id: 0x123, extended: false, fd: false, data: vec![0x01, 0x02] }]);
        bus.send(&CanFrame { id: 0x1F, extended: true, fd: false, data: vec![0xAB] }).unwrap();
        assert_eq!(read_until(&mut master, |s| s.ends_with('\r')), "T0000001F1AB\r");
        // the safe value, then the adapter goes off the bus
        let closing = std::thread::spawn(move || bus.close(&[CanFrame { id: 0x1F, extended: true, fd: false, data: vec![0] }]));
        assert_eq!(read_until(&mut master, |s| s.ends_with("C\r")), "T0000001F100\rC\r");
        assert_eq!(closing.join().unwrap(), None);
    }
}
