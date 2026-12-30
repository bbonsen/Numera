//! Plain HTTP for live data: read a number with a GET at an interval, send one with POST or
//! PUT (help "Connections"). HTTP/1.1 on the standard library; `https://` with TLS
//! ([`crate::tls`]), the server's certificate and name always checked.

use crate::connections::{parse_address, Address, Connection};
use crate::payload;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most of an answer that is read.
const MAX_BODY: usize = 4 << 20;

/// Where requests go, with the connection's authorisation.
#[derive(Clone)]
pub struct Target {
    pub address: Address,
    /// `Authorization` header value; never shown.
    auth: Option<String>,
    pub timeout: Duration,
    tls: Option<Arc<rustls::ClientConfig>>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target").field("address", &self.address).field("auth", &self.auth.as_ref().map(|_| "•••")).finish()
    }
}

impl Target {
    pub fn from_connection(c: &Connection) -> Result<Target, String> {
        let address = parse_address(c.str("url").ok_or("the HTTP connection has no address")?, "http")?;
        let auth = match (c.str("token"), c.str("username")) {
            (Some(t), _) => Some(format!("Bearer {t}")),
            (None, Some(u)) => Some(format!("Basic {}", base64(format!("{u}:{}", c.str("password").unwrap_or("")).as_bytes()))),
            _ => None,
        };
        let timeout = Duration::from_secs_f64(c.num("timeout").unwrap_or(5.0).clamp(0.1, 60.0));
        let tls = if address.tls { Some(crate::tls::client_config(c)?) } else { None };
        Ok(Target { address, auth, timeout, tls })
    }

    /// The path of a request: the block's `path` after the connection's own (`/api` + `temp`
    /// = `/api/temp`), or the connection's alone. A full `http://…` address is refused: the
    /// connection says where requests go.
    pub fn join(&self, path: &str) -> Result<String, String> {
        let p = path.trim();
        if p.contains("://") {
            return Err("give the block a path on the connection's server, not a whole address".into());
        }
        if p.chars().any(|c| c.is_control() || c == ' ') {
            return Err(format!("the path `{p}` has a space or a control character (write %20)"));
        }
        if p.is_empty() {
            return Ok(self.address.path.clone());
        }
        let base = self.address.path.split('?').next().unwrap_or("/").trim_end_matches('/');
        Ok(format!("{base}/{}", p.trim_start_matches('/')))
    }

    /// One request; the status and the body. `path` is a whole path from [`Target::join`].
    pub fn request(&self, method: &str, path: &str, body: Option<(&[u8], &str)>) -> Result<(u16, Vec<u8>), String> {
        let a = &self.address;
        let mut s = crate::tls::connect(a, self.timeout, self.tls.as_ref(), "the server")?;
        let host = if a.port == (if a.tls { 443 } else { 80 }) { a.host.clone() } else { a.host_port() };
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json, text/plain, */*\r\nUser-Agent: Numera\r\n");
        if let Some(auth) = &self.auth {
            req.push_str(&format!("Authorization: {auth}\r\n"));
        }
        if let Some((b, ctype)) = body {
            req.push_str(&format!("Content-Type: {ctype}\r\nContent-Length: {}\r\n", b.len()));
        }
        req.push_str("\r\n");
        let mut bytes = req.into_bytes();
        if let Some((b, _)) = body {
            bytes.extend_from_slice(b);
        }
        s.write_all(&bytes).map_err(|e| format!("cannot send to {}: {e}", a.origin()))?;
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        let deadline = Instant::now() + self.timeout * 2;
        let mut head: Option<Head> = None;
        loop {
            let n = match s.read(&mut buf) {
                Ok(n) => n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Err(format!("{} did not answer within {:.1} s", a.origin(), self.timeout.as_secs_f64()))
                }
                Err(e) => return Err(format!("{} stopped answering: {e}", a.origin())),
            };
            raw.extend_from_slice(&buf[..n]);
            if head.is_none() {
                if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let text = String::from_utf8_lossy(&raw[..i]).to_string();
                    let status = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| format!("{} did not answer in HTTP", a.origin()))?;
                    let field = |name: &str| text.lines().skip(1).find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
                    let len = field("content-length").and_then(|v| v.parse().ok());
                    let chunked = field("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
                    head = Some(Head { start: i + 4, status, len, chunked, location: field("location") });
                }
            }
            if let Some(Head { start, status, len, chunked, ref location }) = head {
                let body = &raw[start..];
                let complete = match (len, chunked) {
                    (Some(l), false) => body.len() >= l,
                    (_, true) => body.windows(5).any(|w| w == b"0\r\n\r\n"),
                    _ => n == 0,
                };
                if complete || n == 0 {
                    if (300..400).contains(&status) {
                        // never follow: the authorisation would go along to another place
                        return Err(format!("{} sends the request on to {}: put that address in the connection", a.origin(), location.as_deref().unwrap_or("another address")));
                    }
                    let mut out = if chunked { dechunk(body) } else { body.to_vec() };
                    if let Some(l) = len {
                        out.truncate(l);
                    }
                    return Ok((status, out));
                }
            } else if n == 0 {
                return Err(format!("{} closed the connection without an answer", a.origin()));
            }
            if raw.len() > MAX_BODY {
                return Err(format!("the answer of {} is larger than 4 MB", a.origin()));
            }
            if Instant::now() > deadline {
                return Err(format!("{} is too slow to answer", a.origin()));
            }
        }
    }
}

/// What the head of an answer says.
struct Head {
    /// Where the body starts.
    start: usize,
    status: u16,
    len: Option<usize>,
    chunked: bool,
    location: Option<String>,
}

fn dechunk(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(nl) = raw[at..].windows(2).position(|w| w == b"\r\n") {
        let line = String::from_utf8_lossy(&raw[at..at + nl]);
        let Ok(size) = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16) else { break };
        let start = at + nl + 2;
        if size == 0 || raw.len() < start + size {
            break;
        }
        out.extend_from_slice(&raw[start..start + size]);
        at = start + size + 2;
        if at > raw.len() {
            break;
        }
    }
    out
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= c.len() { T[(n >> shift & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn status_error(status: u16, origin: &str) -> String {
    match status {
        401 => format!("{origin} wants a user name and password or a token (401)"),
        403 => format!("{origin} refuses access with these credentials (403)"),
        404 => format!("{origin} has nothing at that path (404)"),
        405 => format!("{origin} does not take this method there (405)"),
        s => format!("{origin} answered {s}"),
    }
}

/// `connection_test` for HTTP: a GET of the connection's own address.
pub fn test(c: &Connection) -> Result<String, String> {
    let mut t = Target::from_connection(c)?;
    t.timeout = t.timeout.min(Duration::from_secs(4));
    let (status, body) = t.request("GET", &t.address.path.clone(), None)?;
    if (200..300).contains(&status) {
        Ok(format!("{} answered {status} with {} bytes", t.address.origin(), body.len()))
    } else {
        Err(status_error(status, &t.address.origin()))
    }
}

// ---------------------------------------------------------------- reading and sending at a pace

#[derive(Default)]
struct Latest {
    value: Option<(Vec<f64>, Instant)>,
    error: Option<String>,
    requests: u64,
}

/// A GET at an interval on a thread of its own; the newest number is kept.
pub struct Poll {
    latest: Arc<Mutex<Latest>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Poll {
    pub fn start(target: Target, path: &str, interval: Duration, field: Option<String>) -> Result<Poll, String> {
        Self::start_width(target, path, interval, field, 1)
    }

    /// The same for `width` numbers per answer ([`payload::read_numbers`]).
    pub fn start_width(target: Target, path: &str, interval: Duration, field: Option<String>, width: usize) -> Result<Poll, String> {
        let path = target.join(path)?;
        let latest = Arc::new(Mutex::new(Latest::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, st) = (latest.clone(), stop.clone());
        let interval = interval.max(Duration::from_millis(10));
        let thread = std::thread::Builder::new()
            .name("numera-http-poll".into())
            .spawn(move || {
                while !st.load(Ordering::Relaxed) {
                    let began = Instant::now();
                    let r = target.request("GET", &path, None).and_then(|(status, body)| {
                        if (200..300).contains(&status) {
                            payload::read_numbers(&body, field.as_deref(), width)
                        } else {
                            Err(status_error(status, &target.address.origin()))
                        }
                    });
                    if let Ok(mut g) = l.lock() {
                        g.requests += 1;
                        match r {
                            Ok(x) => {
                                g.value = Some((x, Instant::now()));
                                g.error = None;
                            }
                            Err(e) => g.error = Some(e),
                        }
                    }
                    while !st.load(Ordering::Relaxed) && began.elapsed() < interval {
                        std::thread::sleep((interval - began.elapsed().min(interval)).min(Duration::from_millis(20)));
                    }
                }
            })
            .map_err(|e| format!("cannot start reading: {e}"))?;
        Ok(Poll { latest, stop, thread: Some(thread) })
    }

    /// The newest number and when it came.
    pub fn value(&self) -> Option<(f64, Instant)> {
        self.values().map(|(v, at)| (v[0], at))
    }

    /// The newest numbers and when they came.
    pub fn values(&self) -> Option<(Vec<f64>, Instant)> {
        self.latest.lock().ok().and_then(|g| g.value.clone())
    }

    /// The last request's error, if it failed.
    pub fn error(&self) -> Option<String> {
        self.latest.lock().ok().and_then(|g| g.error.clone())
    }

    pub fn requests(&self) -> u64 {
        self.latest.lock().map(|g| g.requests).unwrap_or(0)
    }
}

impl Drop for Poll {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Default)]
struct Outbox {
    pending: Option<Vec<f64>>,
    error: Option<String>,
    sent: u64,
}

/// Sends numbers with POST or PUT on a thread of its own, at most one request per
/// `interval`; a number that is not sent yet is replaced by a newer one, so a slow server
/// never holds the simulation up and gets the newest value.
pub struct Send {
    outbox: Arc<(Mutex<Outbox>, std::sync::Condvar)>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Send {
    pub fn start(target: Target, path: &str, method: &str, interval: Duration, field: Option<String>) -> Result<Send, String> {
        let method = method.trim().to_ascii_uppercase();
        if method != "POST" && method != "PUT" {
            return Err(format!("numbers are sent with POST or PUT, not {method}"));
        }
        let path = target.join(path)?;
        let outbox = Arc::new((Mutex::new(Outbox::default()), std::sync::Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (o, st) = (outbox.clone(), stop.clone());
        let ctype = if field.is_some() { "application/json" } else { "text/plain" };
        let thread = std::thread::Builder::new()
            .name("numera-http-send".into())
            .spawn(move || {
                let mut last: Option<Instant> = None;
                loop {
                    let x = {
                        let (m, cv) = &*o;
                        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                        while g.pending.is_none() && !st.load(Ordering::Relaxed) {
                            g = cv.wait_timeout(g, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
                        }
                        if st.load(Ordering::Relaxed) && g.pending.is_none() {
                            return;
                        }
                        if let Some(l) = last {
                            if l.elapsed() < interval {
                                drop(g);
                                std::thread::sleep((interval - l.elapsed()).min(Duration::from_millis(20)));
                                continue;
                            }
                        }
                        g.pending.take()
                    };
                    let Some(x) = x else { continue };
                    last = Some(Instant::now());
                    let body = payload::write_numbers(&x, field.as_deref());
                    let r = target.request(&method, &path, Some((&body, ctype)));
                    let mut g = o.0.lock().unwrap_or_else(|e| e.into_inner());
                    match r {
                        Ok((s, _)) if (200..300).contains(&s) => {
                            g.sent += 1;
                            g.error = None;
                        }
                        Ok((s, _)) => g.error = Some(status_error(s, &target.address.origin())),
                        Err(e) => g.error = Some(e),
                    }
                    if st.load(Ordering::Relaxed) && g.pending.is_none() {
                        return;
                    }
                }
            })
            .map_err(|e| format!("cannot start sending: {e}"))?;
        Ok(Send { outbox, stop, thread: Some(thread) })
    }

    /// Queue `x`, replacing a number not sent yet.
    pub fn send(&self, x: f64) {
        self.send_all(&[x]);
    }

    /// Queue several numbers (sent as a JSON array), replacing those not sent yet.
    pub fn send_all(&self, xs: &[f64]) {
        let (m, cv) = &*self.outbox;
        if let Ok(mut g) = m.lock() {
            g.pending = Some(xs.to_vec());
        }
        cv.notify_one();
    }

    pub fn error(&self) -> Option<String> {
        self.outbox.0.lock().ok().and_then(|g| g.error.clone())
    }

    pub fn sent(&self) -> u64 {
        self.outbox.0.lock().map(|g| g.sent).unwrap_or(0)
    }
}

impl Drop for Send {
    /// Stops after sending a number still waiting.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.outbox.1.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;

    /// A small HTTP server on 127.0.0.1 with a free port: answers each request with
    /// `answer(method, path, headers, body)` and records the requests.
    /// Requests seen: method, path, head and body.
    pub type Seen = Arc<Mutex<Vec<(String, String, String, String)>>>;

    pub struct Server {
        pub port: u16,
        pub seen: Seen,
    }

    pub fn server(answer: impl Fn(&str, &str, &str, &str) -> (u16, String) + std::marker::Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let (head, body) = loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break (String::new(), String::new());
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..i]).to_string();
                        let len: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        while raw.len() < i + 4 + len {
                            let n = s.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            raw.extend_from_slice(&buf[..n]);
                        }
                        break (head, String::from_utf8_lossy(&raw[i + 4..]).to_string());
                    }
                };
                if head.is_empty() {
                    continue;
                }
                let mut first = head.lines().next().unwrap_or("").split_whitespace();
                let (m, p) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let (status, text) = answer(&m, &p, &head, &body);
                s2.lock().unwrap().push((m, p, head, body));
                let reply = if status == 299 {
                    // chunked
                    format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{text}\r\n0\r\n\r\n", text.len())
                } else if status == 302 {
                    "HTTP/1.1 302 Found\r\nLocation: http://elsewhere.example/\r\nContent-Length: 0\r\n\r\n".to_string()
                } else {
                    format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{text}", text.len())
                };
                let _ = s.write_all(reply.as_bytes());
            }
        });
        Server { port, seen }
    }

    fn conn(port: u16, extra: serde_json::Value) -> Connection {
        let mut s = json!({ "url": format!("http://127.0.0.1:{port}/api") });
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        Connection { name: "srv".into(), kind: "http".into(), settings: s }
    }

    #[test]
    fn requests_answers_and_authorisation() {
        let srv = server(|_, p, _, _| match p {
            "/api/temp" => (200, r#"{"t": 21.5}"#.into()),
            "/api/chunk" => (299, "42".into()),
            "/api/moved" => (302, String::new()),
            "/api" => (200, "ok".into()),
            _ => (404, String::new()),
        });
        let t = Target::from_connection(&conn(srv.port, json!({ "username": "ada", "password": "pw" }))).unwrap();
        assert_eq!(t.request("GET", &t.join("temp").unwrap(), None).unwrap(), (200, br#"{"t": 21.5}"#.to_vec()));
        assert_eq!(t.request("GET", &t.join("/chunk").unwrap(), None).unwrap().1, b"42");
        assert!(t.request("GET", &t.join("moved").unwrap(), None).unwrap_err().contains("put that address in the connection"));
        let head = srv.seen.lock().unwrap()[0].2.clone();
        assert!(head.contains("Authorization: Basic YWRhOnB3"), "{head}");
        assert!(!format!("{t:?}").contains("YWRh"));
        // the test call, with a bearer token
        let c = conn(srv.port, json!({ "token": "tok-1" }));
        assert!(test(&c).unwrap().contains("answered 200"));
        assert!(srv.seen.lock().unwrap().last().unwrap().2.contains("Authorization: Bearer tok-1"));
        assert!(t.join("http://x/y").is_err());
        assert_eq!(t.join("").unwrap(), "/api");
    }

    #[test]
    fn errors_name_the_server_not_the_secret() {
        let srv = server(|_, _, _, _| (401, String::new()));
        let e = test(&conn(srv.port, json!({ "token": "s3cr3t-token" }))).unwrap_err();
        assert!(e.contains("401") && !e.contains("s3cr3t"), "{e}");
        // nothing listens
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(test(&conn(free, json!({}))).unwrap_err().contains("cannot reach"));
    }

    #[test]
    fn polling_keeps_the_newest_number() {
        let n = Arc::new(Mutex::new(0));
        let n2 = n.clone();
        let srv = server(move |_, _, _, _| {
            let mut g = n2.lock().unwrap();
            *g += 1;
            (200, format!(r#"{{"data":{{"v":{}}}}}"#, *g))
        });
        let t = Target::from_connection(&conn(srv.port, json!({}))).unwrap();
        let p = Poll::start(t, "now", Duration::from_millis(20), Some("data.v".into())).unwrap();
        let start = Instant::now();
        while p.requests() < 3 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (v, _) = p.value().unwrap();
        assert!(v >= 2.0, "{v}");
        assert!(p.error().is_none());
        drop(p);
        assert!(srv.seen.lock().unwrap().iter().all(|r| r.0 == "GET" && r.1 == "/api/now"));
    }

    #[test]
    fn sending_replaces_numbers_not_sent_yet() {
        let srv = server(|_, _, _, _| {
            std::thread::sleep(Duration::from_millis(30));
            (204, String::new())
        });
        let t = Target::from_connection(&conn(srv.port, json!({}))).unwrap();
        let s = Send::start(t.clone(), "heater", "put", Duration::from_millis(0), Some("duty".into())).unwrap();
        for i in 0..50 {
            s.send(i as f64);
        }
        drop(s);
        let seen = srv.seen.lock().unwrap().clone();
        assert!(seen.len() < 50 && !seen.is_empty(), "{}", seen.len());
        assert!(seen.iter().all(|r| r.0 == "PUT" && r.1 == "/api/heater" && r.2.contains("Content-Type: application/json")));
        assert_eq!(seen.last().unwrap().3, r#"{"duty":49.0}"#);
        assert!(Send::start(t, "x", "GET", Duration::ZERO, None).is_err());
    }

    #[test]
    fn base64_as_in_the_rfc() {
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }
}
