//! Live data for the app's own real-time run: serial ports, UDP and CAN (SocketCAN on Linux,
//! frames in UDP datagrams everywhere, and USB adapters that speak the slcan/LAWICEL text
//! protocol over a serial port).
//!
//! Each connection has a thread of its own that owns the port: a step of the model only takes
//! what has arrived and hands over what to send, so it never waits for a device. A connection
//! is opened only when the user connects it for a run; [`Link::close`] sends its last bytes (an
//! output's safe value) and then closes the port.
//!
//! [`LiveLinks`] is the engine's [`LiveIo`] for the `can_*` and `serial_*` blocks on the run's
//! CAN and serial connection, which the kernel's own `LiveIo` (stored connections, MQTT, HTTP)
//! hands those points to. [`test`] tries a stored serial, UDP or CAN connection.

use crate::serial::Port;
use numera_sim::firmware::codec::{can_pack, can_unpack, line_of, message_length, LineReader};
use numera_sim::live::{LiveInbox, LiveIo, LivePoint};
use numera_sim::model::{BlockKind, CanSignal};
use serde_json::Value as Json;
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

fn text(s: &Json, k: &str) -> Result<Option<String>, String> {
    match s.get(k) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(v)) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
        Some(Json::String(_)) => Ok(None),
        Some(_) => Err(format!("`{k}` must be text")),
    }
}

fn whole(s: &Json, k: &str, default: u32) -> Result<u32, String> {
    match s.get(k) {
        None | Some(Json::Null) => Ok(default),
        Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| format!("`{k}` must be a whole number")),
    }
}

/// A stored `udp` connection: `{ host: "127.0.0.1", port, local_port: 0 }`.
fn udp_of(s: &Json) -> Result<(String, String), String> {
    let host = text(s, "host")?.unwrap_or_else(|| "127.0.0.1".into());
    let port = whole(s, "port", 0)?;
    if port == 0 || port > 65535 {
        return Err("a UDP connection needs `port`: where its datagrams go (1 to 65535)".into());
    }
    let local = whole(s, "local_port", 0)?;
    if local > 65535 {
        return Err("`local_port` is 0 (any free port) to 65535".into());
    }
    let any = if host.parse::<std::net::Ipv6Addr>().is_ok() { "[::]" } else { "0.0.0.0" };
    let here = if host == "127.0.0.1" || host == "localhost" { "127.0.0.1" } else { any };
    let to = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    Ok((format!("{here}:{local}"), to))
}

impl SerialLink {
    /// From a stored connection of kind `serial` (`{ port, baud: 115200 }`) or `udp` (a line in each datagram).
    pub fn from_stored(kind: &str, s: &Json) -> Result<SerialLink, String> {
        match kind {
            "serial" => {
                let port = text(s, "port")?.ok_or("a SERIAL connection needs `port` (such as COM3 or /dev/cu.usbserial-…)")?;
                Ok(SerialLink::Port { port, baud: whole(s, "baud", 115_200)? })
            }
            "udp" => udp_of(s).map(|(local, to)| SerialLink::Udp { local, to }),
            _ => Err(format!("the serial blocks take a serial or UDP connection, not {kind}")),
        }
    }
}

impl CanLink {
    /// From a stored connection of kind `can` (`{ interface: "can0" }` or `{ port, bitrate: 500000 }`)
    /// or `udp` (a frame in each datagram).
    pub fn from_stored(kind: &str, s: &Json) -> Result<CanLink, String> {
        match kind {
            "can" => match (text(s, "interface")?, text(s, "port")?) {
                (Some(interface), None) => Ok(CanLink::SocketCan { interface }),
                (None, Some(port)) => {
                    let bitrate = whole(s, "bitrate", 500_000)?;
                    slcan_speed(bitrate)?;
                    Ok(CanLink::Slcan { port, bitrate })
                }
                _ => Err("a CAN connection needs `interface` (SocketCAN on Linux, such as can0) or `port` (the serial port of an slcan adapter), not both".into()),
            },
            "udp" => udp_of(s).map(|(local, to)| CanLink::Udp { local, to }),
            _ => Err(format!("the CAN blocks take a CAN or UDP connection, not {kind}")),
        }
    }
}

/// Checks the settings of a stored connection of `kind` ("serial", "udp" or "can").
pub fn check_settings(kind: &str, s: &serde_json::Map<String, Json>) -> Result<(), String> {
    let s = Json::Object(s.clone());
    match kind {
        "serial" => SerialLink::from_stored(kind, &s).map(|_| ()),
        "udp" => udp_of(&s).map(|_| ()),
        "can" => CanLink::from_stored(kind, &s).map(|_| ()),
        _ => Err(format!("`{kind}` is not a kind of connection")),
    }
}

/// A short text for lists: `COM3 at 115200`, `udp://10.0.0.2:17730`, `can0`,
/// `slcan /dev/cu.usbmodem1, 500 kbit/s`.
pub fn address_text(kind: &str, s: &Json) -> String {
    match kind {
        "serial" => match SerialLink::from_stored(kind, s) {
            Ok(SerialLink::Port { port, baud }) => format!("{port} at {baud}"),
            _ => String::new(),
        },
        "udp" => udp_of(s).map(|(_, to)| format!("udp://{to}")).unwrap_or_default(),
        "can" => match CanLink::from_stored(kind, s) {
            Ok(CanLink::SocketCan { interface }) => interface,
            Ok(CanLink::Slcan { port, bitrate }) => format!("slcan {port}, {} kbit/s", bitrate / 1000),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// Tries a stored connection: opens its port or socket and closes it again, without sending a
/// frame or a line. (An slcan adapter gets its set-up commands and then `C`: nothing goes on the bus.)
pub fn test(kind: &str, settings: &Json) -> Result<String, String> {
    match kind {
        "serial" => {
            let SerialLink::Port { port, baud } = SerialLink::from_stored(kind, settings)? else { unreachable!() };
            drop(Port::open(&port, baud)?);
            Ok(format!("{port} opens at {baud} bit/s"))
        }
        "udp" => {
            let (local, to) = udp_of(settings)?;
            let u = Udp::open(&local, &to)?;
            Ok(format!("receives on UDP port {}, sends to {to}", u.port()))
        }
        "can" => match CanLink::from_stored(kind, settings)? {
            CanLink::SocketCan { interface } => {
                drop(CanBus::socketcan(&interface)?);
                Ok(format!("CAN interface {interface} opens"))
            }
            CanLink::Slcan { port, bitrate } => {
                let bus = CanBus::slcan(&port, bitrate)?;
                // its answers: CR for each command it took, BEL for one it refused
                let mut answers = Vec::new();
                let end = std::time::Instant::now() + Duration::from_millis(500);
                while std::time::Instant::now() < end && answers.iter().filter(|b| **b == b'\r' || **b == 7).count() < 5 {
                    answers.extend(bus.link.take().concat());
                    std::thread::sleep(Duration::from_millis(10));
                }
                let refused = answers.contains(&7);
                if let Some(e) = bus.close(&[]) {
                    return Err(e);
                }
                match (answers.is_empty(), refused) {
                    (true, _) => Err(format!("{port} opens, but no slcan adapter answers there")),
                    (false, true) => Err(format!("the slcan adapter on {port} refused a command (is {} kbit/s possible?)", bitrate / 1000)),
                    (false, false) => Ok(format!("slcan adapter on {port}, {} kbit/s", bitrate / 1000)),
                }
            }
            CanLink::Udp { .. } => unreachable!(),
        },
        _ => Err(format!("{kind} connections are not tested here")),
    }
}

/// What a served point is.
enum Served {
    CanIn { message: u32, extended: bool, signals: Vec<CanSignal> },
    SerialIn,
    CanOut(u32, bool, Vec<CanSignal>, usize, bool),
    SerialOut,
}

/// The CAN and serial blocks of a real-time run, on the computer's serial and CAN connection
/// of the run: a [`LiveIo`] for `can_receive`, `can_transmit`, `serial_receive` and
/// `serial_transmit`, which decodes and encodes as the generated C does. The runner times the
/// blocks (`new`, `timed_out`, periods); nothing here waits for a device.
pub struct LiveLinks {
    serial_link: Option<SerialLink>,
    can_link: Option<CanLink>,
    /// May the run take data in, and send data out?
    read: bool,
    write: bool,
    served: Vec<(usize, String, Served)>,
    serial: Option<Link>,
    lines: Option<LineReader>,
    can: Option<CanBus>,
    safe: Vec<(String, Vec<f64>)>,
    errors: Vec<String>,
}

impl LiveLinks {
    /// The run's serial and CAN connections, as the user chose them, and what the run may do:
    /// without `read` no receiving block is served (nothing comes in), without `write` no
    /// sending block (nothing goes out). None is opened before [`LiveIo::open`] finds a served
    /// block that uses it.
    pub fn new(serial: Option<SerialLink>, can: Option<CanLink>, read: bool, write: bool) -> LiveLinks {
        LiveLinks { serial_link: serial, can_link: can, read, write, served: Vec::new(), serial: None, lines: None, can: None, safe: Vec::new(), errors: Vec::new() }
    }

    /// From stored connections `(kind, settings)`, with what the run may do (as [`LiveLinks::new`]).
    pub fn from_stored(serial: Option<(&str, &Json)>, can: Option<(&str, &Json)>, read: bool, write: bool) -> Result<LiveLinks, String> {
        Ok(LiveLinks::new(serial.map(|(k, s)| SerialLink::from_stored(k, s)).transpose()?, can.map(|(k, s)| CanLink::from_stored(k, s)).transpose()?, read, write))
    }

    /// The safe values of a sending block, in place of its `safe` field: sent once when the
    /// run ends, stops or fails.
    pub fn set_safe(&mut self, block: &str, values: Vec<f64>) {
        self.safe.retain(|(b, _)| b != block);
        self.safe.push((block.to_string(), values));
    }

    /// The local UDP port that CAN frames arrive on, for frames in UDP datagrams.
    pub fn can_port(&self) -> Option<u16> {
        self.can.as_ref().map(CanBus::port).filter(|p| *p != 0)
    }

    /// Why a connection stopped working, if one did: the run should stop.
    pub fn error(&self) -> Option<String> {
        self.serial.as_ref().and_then(Link::error).or_else(|| self.can.as_ref().and_then(CanBus::error))
    }

    /// A block's `safe` field, unless [`LiveLinks::set_safe`] gave it one already.
    fn safe_of(&mut self, block: &str, safe: &Option<Vec<f64>>, n: usize) -> Result<(), String> {
        let Some(v) = safe else { return Ok(()) };
        if v.len() != n || v.iter().any(|x| !x.is_finite()) {
            return Err(format!("{block}: `safe` has one number per signal ({n})"));
        }
        if !self.safe.iter().any(|(b, _)| b == block) {
            self.safe.push((block.to_string(), v.clone()));
        }
        Ok(())
    }

    /// The errors of the last close.
    pub fn close_errors(&self) -> &[String] {
        &self.errors
    }
}

impl LiveIo for LiveLinks {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        let (has_serial, has_can, read, write) = (self.serial_link.is_some(), self.can_link.is_some(), self.read, self.write);
        let mut flags = vec![false; points.len()];
        let mut any_fd = false;
        for (i, p) in points.iter().enumerate() {
            let served = match &p.kind {
                BlockKind::CanReceive { message, extended, signals, .. } if has_can && read => {
                    any_fd |= message_length(signals) > 8;
                    Served::CanIn { message: *message, extended: *extended, signals: signals.clone() }
                }
                BlockKind::CanTransmit { message, extended, signals, bytes, safe, .. } if has_can && write => {
                    let len = bytes.map_or_else(|| message_length(signals), |b| b as usize);
                    any_fd |= len > 8;
                    self.safe_of(&p.block, safe, signals.len())?;
                    Served::CanOut(*message, *extended, signals.clone(), len, len > 8)
                }
                BlockKind::SerialReceive { signals, .. } if has_serial && read => {
                    if self.lines.replace(LineReader::new(signals.len())).is_some() {
                        return Err("one serial port takes one serial_receive block; use one block with all numbers".into());
                    }
                    Served::SerialIn
                }
                BlockKind::SerialTransmit { signals, safe, .. } if has_serial && write => {
                    self.safe_of(&p.block, safe, signals.len())?;
                    Served::SerialOut
                }
                _ => continue,
            };
            flags[i] = true;
            self.served.push((i, p.block.clone(), served));
        }
        let uses = |f: fn(&Served) -> bool| self.served.iter().any(|(_, _, s)| f(s));
        // a port is opened only if a block uses it
        if uses(|s| matches!(s, Served::SerialIn | Served::SerialOut)) {
            self.serial = Some(match self.serial_link.as_ref().unwrap() {
                SerialLink::Port { port, baud } => serial(port, *baud)?,
                SerialLink::Udp { local, to } => Link::start(&format!("serial over UDP {local}"), Udp::open(local, to)?),
            });
        }
        if uses(|s| matches!(s, Served::CanIn { .. } | Served::CanOut(..))) {
            self.can = Some(match self.can_link.as_ref().unwrap() {
                CanLink::Slcan { .. } if any_fd => return Err("this model sends or receives CAN FD messages (more than 8 bytes), which slcan adapters cannot".into()),
                CanLink::Udp { local, to } => CanBus::udp(local, to)?,
                CanLink::Slcan { port, bitrate } => CanBus::slcan(port, *bitrate)?,
                CanLink::SocketCan { interface } => CanBus::socketcan(interface)?,
            });
        }
        Ok(flags)
    }

    fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
        if let Some(can) = &mut self.can {
            for f in can.receive() {
                for (i, _, s) in &self.served {
                    if let Served::CanIn { message, extended, signals } = s {
                        if *message == f.id && *extended == f.extended {
                            let v: Vec<f64> = signals.iter().map(|s| can_unpack(&f.data, s)).collect();
                            inbox.set(*i, &v);
                        }
                    }
                }
            }
        }
        if let (Some(link), Some(lines)) = (&self.serial, &mut self.lines) {
            let mut newest = None;
            for chunk in link.take() {
                if let (Some(x), _) = lines.push(&chunk, false) {
                    newest = Some(x);
                }
            }
            if let (Some(x), Some((i, _, _))) = (newest, self.served.iter().find(|(_, _, s)| matches!(s, Served::SerialIn))) {
                inbox.set(*i, &x);
            }
        }
    }

    fn write(&mut self, _t: f64, point: usize, values: &[f64]) {
        match self.served.iter().find(|(i, _, _)| *i == point).map(|(_, _, s)| s) {
            Some(Served::CanOut(message, extended, signals, len, fd)) => {
                if let Some(can) = &self.can {
                    if let Err(e) = can.send(&can_frame(*message, *extended, signals, *len, *fd, values)) {
                        self.errors.push(e);
                    }
                }
            }
            Some(Served::SerialOut) => {
                if let Some(link) = &self.serial {
                    link.send(line_of(values).into_bytes());
                }
            }
            _ => {}
        }
    }

    fn error(&mut self) -> Option<String> {
        LiveLinks::error(self)
    }

    fn close(&mut self) {
        let (mut frames, mut line) = (Vec::new(), None);
        for (block, values) in &self.safe {
            match self.served.iter().find(|(_, b, _)| b == block).map(|(_, _, s)| s) {
                Some(Served::CanOut(message, extended, signals, len, fd)) => frames.push(can_frame(*message, *extended, signals, *len, *fd, values)),
                Some(Served::SerialOut) => line = Some(line_of(values).into_bytes()),
                _ => {}
            }
        }
        if let Some(can) = self.can.take() {
            self.errors.extend(can.close(&frames));
        }
        if let Some(link) = self.serial.take() {
            self.errors.extend(link.close(line));
        }
    }
}

impl Drop for LiveLinks {
    fn drop(&mut self) {
        // also when the runner never got to close it
        self.close();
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

    #[test]
    fn stored_settings() {
        use serde_json::json;
        assert_eq!(SerialLink::from_stored("serial", &json!({ "port": "COM3" })).unwrap(), SerialLink::Port { port: "COM3".into(), baud: 115_200 });
        assert_eq!(SerialLink::from_stored("udp", &json!({ "port": 9000, "local_port": 9001 })).unwrap(), SerialLink::Udp { local: "127.0.0.1:9001".into(), to: "127.0.0.1:9000".into() });
        assert_eq!(CanLink::from_stored("can", &json!({ "interface": "can0" })).unwrap(), CanLink::SocketCan { interface: "can0".into() });
        assert_eq!(CanLink::from_stored("can", &json!({ "port": "/dev/cu.usbmodem1", "bitrate": 250000 })).unwrap(), CanLink::Slcan { port: "/dev/cu.usbmodem1".into(), bitrate: 250_000 });
        assert_eq!(CanLink::from_stored("udp", &json!({ "host": "10.0.0.2", "port": 17730 })).unwrap(), CanLink::Udp { local: "0.0.0.0:0".into(), to: "10.0.0.2:17730".into() });
        for (kind, s) in [("can", json!({})), ("can", json!({ "interface": "can0", "port": "COM5" })), ("can", json!({ "port": "COM5", "bitrate": 333000 })), ("serial", json!({ "baud": 9600 })), ("udp", json!({ "host": "x" })), ("mqtt", json!({}))] {
            assert!(CanLink::from_stored(kind, &s).is_err() || kind == "serial" || kind == "udp", "{kind} {s}");
            assert!(SerialLink::from_stored(kind, &s).is_err() || kind == "can", "{kind} {s}");
        }
        // trying: a UDP connection binds; one that cannot be opened says why
        assert!(test("udp", &json!({ "port": 9 })).unwrap().starts_with("receives on UDP port"));
        assert!(test("serial", &json!({ "port": "/dev/no-such-port-here" })).unwrap_err().contains("no serial port"));
        assert!(test("mqtt", &json!({})).is_err());
    }

    /// A free local UDP port (found by binding port 0).
    fn free_port() -> u16 {
        std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// A whole real-time run (the engine's runner, paced to the clock) with its CAN blocks on
    /// frames in UDP datagrams and its serial blocks on a pseudo-terminal: what arrives is
    /// decoded as the generated C decodes it, what the model sends is encoded as the C encodes
    /// it, and at the end the safe values go out once before the ports close.
    #[cfg(unix)]
    #[test]
    fn a_real_time_run_with_live_can_and_serial() {
        use numera_sim::realtime::{simulate_realtime_live, Control, RealTime};
        use std::io::Write;
        let model = numera_sim::parse_model(
            r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[
            {"id":"rx","type":"can_receive","message":256,"status":true,"timeout":0.05,
             "signals":[{"name":"speed","start":0,"length":16,"scale":0.1,"offset":-5,"value":1},{"name":"temp","start":16,"length":12,"signed":true,"scale":0.5}]},
            {"id":"g","type":"gain","k":2},
            {"id":"tx","type":"can_transmit","message":512,"extended":true,
             "signals":[{"name":"twice","start":0,"length":16,"signed":true,"scale":0.25}],"safe":[0]},
            {"id":"srx","type":"serial_receive","signals":[{"name":"a","value":3},{"name":"b"}]},
            {"id":"stx","type":"serial_transmit","period":0.05,"signals":[{"name":"sum"}]},
            {"id":"add","type":"sum","signs":"++"},
            {"id":"o1","type":"outport"},{"id":"o2","type":"outport"},{"id":"o3","type":"outport"},{"id":"o4","type":"outport"},{"id":"o5","type":"outport"}],
            "connections":[["rx:1","o1"],["rx:2","o2"],["rx:3","o3"],["rx:4","o4"],["rx:1","g"],["g","tx"],
             ["srx:1","add:1"],["srx:2","add:2"],["add","stx"],["add","o5"]]}"#,
        )
        .unwrap();
        let (mut master, pts) = pty();
        // the device's side reads while the run goes on (a pseudo-terminal drops what nobody
        // has read once its other side closes)
        let mut reader = master.try_clone().unwrap();
        let heard = std::thread::spawn(move || read_until(&mut reader, |s| s.ends_with("-1\n")));
        let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        other.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let port = free_port();
        let mut links = LiveLinks::new(
            Some(SerialLink::Port { port: pts, baud: 115_200 }),
            Some(CanLink::Udp { local: format!("127.0.0.1:{port}"), to: other.local_addr().unwrap().to_string() }),
            true,
            true,
        );
        links.set_safe("stx", vec![-1.0]);
        // the frame that a board sends: speed 123.4 (raw 1284 with the offset), temp -3 (raw -6)
        let rx_signals = match &model.blocks[0].kind {
            BlockKind::CanReceive { signals, .. } => signals.clone(),
            _ => unreachable!(),
        };
        let mut data = vec![0u8; 4];
        can_pack(&mut data, &rx_signals[0], 123.4);
        can_pack(&mut data, &rx_signals[1], -3.0);
        let frame = CanFrame { id: 256, extended: false, fd: false, data: data.clone() };
        // once the run has started: the frame, and a line on the serial port
        let mut sent = false;
        let run = RealTime { speed: 1.0, duration: Some(0.6), ..RealTime::default() };
        let (r, stats) = simulate_realtime_live(
            &model,
            &run,
            &mut |res, _| {
                if !sent && res.t.last().is_some_and(|t| *t >= 0.1) {
                    other.send_to(&frame.to_datagram(), ("127.0.0.1", port)).unwrap();
                    master.write_all(b"\n1.5, 2.25\n").unwrap();
                    sent = true;
                }
                Control::Go
            },
            Some(&mut links),
        )
        .unwrap();
        assert!(sent && stats.live_points == 4, "{stats:?}");
        let col = |s: &str| r.signals[s].clone();
        // decoded as the C decodes it (bit for bit: firmware::codec's test), before it the values
        let (o1, o2, o3) = (col("o1"), col("o2"), col("o3"));
        assert_eq!((o1[0], o2[0]), (1.0, 0.0));
        let at = o3.iter().position(|v| *v == 1.0).expect("a step with a new message");
        assert_eq!((o1[at], o2[at]), (can_unpack(&data, &rx_signals[0]), can_unpack(&data, &rx_signals[1])));
        assert!((o1[at] - 123.4).abs() < 1e-9 && o2[at] == -3.0);
        assert_eq!(o3.iter().filter(|v| **v == 1.0).count(), 1);
        // the serial line: the sum of its numbers
        assert_eq!(*col("o5").last().unwrap(), 3.75);
        // the frames sent: every step, the speed twice, packed as the C packs it
        let tx_signal = match &model.blocks[2].kind {
            BlockKind::CanTransmit { signals, .. } => signals[0].clone(),
            _ => unreachable!(),
        };
        let mut frames = Vec::new();
        let mut buf = [0u8; 128];
        while let Ok(n) = other.recv(&mut buf) {
            frames.push(CanFrame::from_datagram(&buf[..n]).unwrap());
        }
        assert!(frames.len() > 30, "{} frames", frames.len());
        let mut want = vec![0u8; 2];
        can_pack(&mut want, &tx_signal, 2.0 * 123.4);
        assert!(frames.iter().all(|f| f.id == 512 && f.extended));
        assert!(frames.iter().any(|f| f.data == want), "{:?}", &frames[frames.len() - 3..]);
        // the last one: the safe value
        assert_eq!(frames.last().unwrap().data, [0, 0]);
        // the serial lines: every 5 steps, and at the end the safe value
        let text = heard.join().unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() > 8 && lines.contains(&"3.75") && lines[0] == "3", "{lines:?}");
        assert_eq!(*lines.last().unwrap(), "-1");
        assert!(links.close_errors().is_empty(), "{:?}", links.close_errors());
    }

    #[test]
    fn settings_checked_and_shown_for_lists() {
        use serde_json::json;
        let map = |v: Json| v.as_object().unwrap().clone();
        let address = |k: &str, m: &serde_json::Map<String, Json>| address_text(k, &Json::Object(m.clone()));
        assert!(check_settings("serial", &map(json!({ "port": "COM3" }))).is_ok());
        assert!(check_settings("can", &map(json!({ "interface": "can0", "port": "COM5" }))).is_err());
        assert!(check_settings("udp", &map(json!({ "host": "h" }))).is_err());
        assert!(check_settings("mqtt", &map(json!({}))).is_err());
        assert_eq!(address("serial", &map(json!({ "port": "COM3", "baud": 9600 }))), "COM3 at 9600");
        assert_eq!(address("udp", &map(json!({ "host": "10.0.0.2", "port": 17730 }))), "udp://10.0.0.2:17730");
        assert_eq!(address("can", &map(json!({ "interface": "vcan0" }))), "vcan0");
        assert_eq!(address("can", &map(json!({ "port": "/dev/cu.usbmodem1" }))), "slcan /dev/cu.usbmodem1, 500 kbit/s");
    }

    #[test]
    fn a_safe_value_needs_one_number_per_signal() {
        let model = numera_sim::parse_model(
            r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[{"id":"c","type":"constant","value":1},
            {"id":"tx","type":"can_transmit","message":1,"signals":[{"name":"a","start":0,"length":8}],"safe":[0,1]}],
            "connections":[["c","tx"]]}"#,
        )
        .unwrap();
        let points = numera_sim::live::plan(&model).unwrap();
        let udp = || Some(CanLink::Udp { local: "127.0.0.1:0".into(), to: "127.0.0.1:9".into() });
        let mut links = LiveLinks::new(None, udp(), true, true);
        assert!(links.open(&points).unwrap_err().contains("one number per signal"));
        assert!(links.can.is_none(), "nothing opened");
        // without the right to write, a sending block is not served, and no port opens
        let mut links = LiveLinks::new(None, udp(), true, false);
        assert_eq!(links.open(&points).unwrap(), [false]);
        assert!(links.can.is_none() && links.served.is_empty());
    }

    /// A port that goes away stops the run with the reason.
    #[cfg(unix)]
    #[test]
    fn a_run_stops_when_its_port_goes_away() {
        use numera_sim::realtime::{simulate_realtime_live, Control, RealTime};
        let model = numera_sim::parse_model(
            r#"{"name":"m","dt":0.01,"t_end":10,"blocks":[{"id":"rx","type":"serial_receive","signals":[{"name":"a"}]},{"id":"o","type":"outport"}],
            "connections":[["rx","o"]]}"#,
        )
        .unwrap();
        let (master, pts) = pty();
        let mut master = Some(master);
        let mut links = LiveLinks::new(Some(SerialLink::Port { port: pts.clone(), baud: 115_200 }), None, true, true);
        // without the right to read, a receiving block is not served (and its port not opened)
        let points = numera_sim::live::plan(&model).unwrap();
        let mut not_read = LiveLinks::new(Some(SerialLink::Port { port: pts, baud: 115_200 }), None, false, true);
        assert_eq!(not_read.open(&points).unwrap(), [false]);
        assert!(not_read.serial.is_none());
        let run = RealTime { speed: 1.0, duration: Some(10.0), ..RealTime::default() };
        let started = Instant::now();
        let r = simulate_realtime_live(
            &model,
            &run,
            &mut |res, _| {
                if res.t.last().is_some_and(|t| *t >= 0.1) {
                    // the device is unplugged
                    master = None;
                }
                Control::Go
            },
            Some(&mut links),
        );
        let Err(e) = r else { panic!("the run went on") };
        assert!(e.contains("disconnected"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(8), "it stopped early");
    }

    /// A virtual CAN interface of Linux (`vcan`): `NUMERA_VCAN` names it, `vcan0` if unset.
    /// Skipped when it is not there, unless `NUMERA_REQUIRE_VCAN=1` (CI, once it can make one).
    /// Set up with `sudo modprobe vcan; sudo ip link add vcan0 type vcan; sudo ip link set vcan0 mtu 72 up`.
    fn vcan() -> Option<String> {
        let name = std::env::var("NUMERA_VCAN").unwrap_or_else(|_| "vcan0".into());
        if std::path::Path::new("/sys/class/net").join(&name).exists() {
            return Some(name);
        }
        assert!(std::env::var("NUMERA_REQUIRE_VCAN").as_deref() != Ok("1"), "NUMERA_REQUIRE_VCAN=1 but there is no CAN interface {name}");
        eprintln!("skipped: no CAN interface {name} (see the comment on `vcan()`)");
        None
    }

    #[test]
    fn frames_on_a_virtual_can_interface() {
        use numera_sim::realtime::{simulate_realtime_live, Control, RealTime};
        let Some(name) = vcan() else { return };
        let mut a = CanBus::socketcan(&name).unwrap();
        let mut b = CanBus::socketcan(&name).unwrap();
        // CAN FD frames need an interface with the MTU of `canfd_frame` (72)
        let fd = std::fs::read_to_string(format!("/sys/class/net/{name}/mtu")).is_ok_and(|m| m.trim().parse::<u32>().is_ok_and(|m| m >= 72));
        let mut sent = vec![
            CanFrame { id: 0x123, extended: false, fd: false, data: vec![0xDE, 0xAD, 0xBE, 0xEF] },
            CanFrame { id: 0x1ABC_DEF0, extended: true, fd: false, data: vec![] },
            CanFrame { id: 0x7FF, extended: false, fd: false, data: (1..=8).collect() },
        ];
        if fd {
            sent.push(CanFrame { id: 0x18FF_0001, extended: true, fd: true, data: (0..12).collect() });
        }
        let ours = |f: &CanFrame| sent.iter().any(|s| s.id == f.id);
        for f in &sent {
            a.send(f).unwrap();
        }
        // a raw socket does not hear its own frames, but every other socket on the interface does
        let mut got = Vec::new();
        assert!(until(|| {
            got.extend(b.receive().into_iter().filter(ours));
            got.len() >= sent.len()
        }), "received {got:?}");
        assert_eq!(got, sent);
        b.send(&sent[0]).unwrap();
        let mut back = Vec::new();
        assert!(until(|| {
            back.extend(a.receive().into_iter().filter(ours));
            !back.is_empty()
        }));
        assert_eq!(back, [sent[0].clone()]);
        assert_eq!(a.close(&[]), None);
        assert_eq!(b.close(&[]), None);

        // a real-time run on the interface: what arrives is decoded, what goes out ends with the safe value
        let model = numera_sim::parse_model(
            r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[
            {"id":"rx","type":"can_receive","message":801,"signals":[{"name":"v","start":0,"length":16,"scale":0.5}]},
            {"id":"tx","type":"can_transmit","message":802,"signals":[{"name":"w","start":0,"length":16,"signed":true}],"safe":[-2]},
            {"id":"o","type":"outport"}],
            "connections":[["rx","tx"],["rx","o"]]}"#,
        )
        .unwrap();
        let mut device = CanBus::socketcan(&name).unwrap();
        let mut links = LiveLinks::new(None, Some(CanLink::SocketCan { interface: name.clone() }), true, true);
        links.set_safe("tx", vec![-2.0]);
        let run = RealTime { speed: 1.0, duration: Some(0.4), ..RealTime::default() };
        let mut heard = Vec::new();
        let mut told = false;
        let (r, _) = simulate_realtime_live(
            &model,
            &run,
            &mut |res, _| {
                heard.extend(device.receive().into_iter().filter(|f| f.id == 802));
                if !told && res.t.last().is_some_and(|t| *t >= 0.1) {
                    // 21 / 0.5 = raw 42
                    device.send(&CanFrame { id: 801, extended: false, fd: false, data: vec![42, 0] }).unwrap();
                    told = true;
                }
                Control::Go
            },
            Some(&mut links),
        )
        .unwrap();
        assert!(links.close_errors().is_empty(), "{:?}", links.close_errors());
        assert_eq!(*r.signals["o"].last().unwrap(), 21.0);
        assert!(until(|| {
            heard.extend(device.receive().into_iter().filter(|f| f.id == 802));
            heard.last().is_some_and(|f| f.data == [0xFE, 0xFF])
        }), "last frames {:?}", &heard[heard.len().saturating_sub(3)..]);
        assert!(heard.iter().any(|f| f.data == [21, 0]), "the value 21 went out");
    }
}
