//! `numera web`: serve the desktop UI to a local browser.
//!
//! Listens on 127.0.0.1 only. API calls must carry a random per-run token (given in the
//! printed URL) and a localhost Host header, so other web pages cannot drive the kernel.

use numera_kernel::Kernel;
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));

/// A file of the page: from the folder given with `--ui`, or else from the binary.
fn ui_file(dir: Option<&Path>, rel: &Path) -> Option<std::borrow::Cow<'static, [u8]>> {
    match dir {
        Some(d) => std::fs::read(d.join(rel)).ok().map(Into::into),
        None => {
            let rel = rel.to_string_lossy().replace('\\', "/");
            UI.iter().find(|(p, _)| *p == rel).map(|(_, b)| (*b).into())
        }
    }
}

fn content_type(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// The desktop app's content security policy (`tauri.conf.json`), sent here too: no script
/// but the app's own, so a link or text in a notebook from elsewhere cannot run code that
/// reaches the kernel (review SE-2).
fn csp() -> &'static str {
    static CSP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CSP.get_or_init(|| {
        let conf: Json = serde_json::from_str(include_str!("../../numera-app/tauri.conf.json")).unwrap_or_default();
        conf["app"]["security"]["csp"].as_str().unwrap_or("default-src 'self'; script-src 'self'").to_string()
    })
}

fn respond(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    // no Referer: the page address holds the session token
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: {}\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len(),
        csp()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}

fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

type Request = (String, Json, std::sync::mpsc::Sender<Result<Json, String>>);

/// The kernel on its own thread, like in the desktop app: requests queue up for it, while the
/// connections are answered on threads of their own, so `interrupt` (the Stop button) gets
/// through while code runs.
fn spawn_kernel() -> (std::sync::mpsc::Sender<Request>, (Arc<AtomicBool>, numera_kernel::LiveHandle)) {
    let (tx, rx) = std::sync::mpsc::channel::<Request>();
    let (flag_tx, flag_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("numera-kernel".into())
        .stack_size(64 * 1024 * 1024) // deep recursion in user code
        .spawn(move || {
            let mut kernel = Kernel::new();
            let _ = flag_tx.send((kernel.interrupt_handle(), kernel.live_output()));
            for (cmd, args, reply) in rx {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| kernel.handle(&cmd, &args)))
                    .unwrap_or_else(|_| Err("internal error in the kernel (please report this)".into()));
                let _ = reply.send(r);
            }
        })
        .expect("failed to start kernel thread");
    (tx, flag_rx.recv().expect("kernel thread did not start"))
}

struct Server {
    /// `--ui`: serve this folder instead of the page built into the binary
    ui_dir: Option<PathBuf>,
    token: String,
    allowed_hosts: [String; 2],
    kernel: Mutex<std::sync::mpsc::Sender<Request>>,
    interrupt: Arc<AtomicBool>,
    /// The output of the running `eval`, for `eval_progress`.
    live: numera_kernel::LiveHandle,
}

pub fn serve(port: u16, ui_dir: Option<PathBuf>) -> Result<(), String> {
    if ui_file(ui_dir.as_deref(), Path::new("index.html")).is_none() {
        return Err(format!("UI files not found in {}", ui_dir.as_deref().unwrap_or(Path::new("the program")).display()));
    }
    if ui_file(ui_dir.as_deref(), Path::new("vendor/katex/katex.min.js")).is_none() {
        eprintln!("note: math rendering needs KaTeX — run `npm install && npm run vendor` in the repository");
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot listen on port {port}: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = random_token();
    println!("Numera is running at http://127.0.0.1:{port}/?token={token}");
    println!("Press Ctrl+C to stop.");
    let (kernel, (interrupt, live)) = spawn_kernel();
    let server = Arc::new(Server {
        ui_dir,
        token,
        allowed_hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        kernel: Mutex::new(kernel),
        interrupt,
        live,
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = server.clone();
        std::thread::spawn(move || server.answer(stream));
    }
    Ok(())
}

impl Server {
    fn answer(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        });
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            return;
        }
        let mut parts = request_line.split_whitespace();
        let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
        let mut len = 0usize;
        let mut host = String::new();
        let mut tok = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                let v = v.trim();
                match k.trim().to_ascii_lowercase().as_str() {
                    "content-length" => len = v.parse().unwrap_or(0),
                    "host" => host = v.to_string(),
                    "x-numera-token" => tok = v.to_string(),
                    _ => {}
                }
            }
        }
        if !self.allowed_hosts.contains(&host) {
            return respond(&mut stream, "403 Forbidden", "text/plain", b"forbidden host");
        }
        let path = target.split('?').next().unwrap_or("/");
        if let (Some(cmd), "POST") = (path.strip_prefix("/api/"), method) {
            if tok != self.token {
                return respond(&mut stream, "403 Forbidden", "application/json", br#"{"error":"missing or wrong token"}"#);
            }
            let mut body = vec![0u8; len.min(64 * 1024 * 1024)];
            if reader.read_exact(&mut body).is_err() {
                return;
            }
            let args: Json = serde_json::from_slice(&body).unwrap_or(json!({}));
            let result = if cmd == "interrupt" {
                // the kernel's thread is busy with the code to stop
                self.interrupt.store(true, Ordering::Relaxed);
                Ok(json!({}))
            } else if cmd == "eval_progress" {
                // the output of the running eval so far, read while the kernel's thread runs it
                Ok(numera_kernel::eval_progress(&self.live))
            } else if cmd == "figure_click" {
                // the clicks ginput waits for, while the kernel's thread waits in it
                numera_kernel::figure_click(&self.live, &args)
            } else {
                let (tx, rx) = std::sync::mpsc::channel();
                let sent = self.kernel.lock().map_err(|e| e.to_string()).and_then(|k| k.send((cmd.to_string(), args, tx)).map_err(|e| e.to_string()));
                sent.and_then(|_| rx.recv().map_err(|e| e.to_string())?)
            };
            let (status, out) = match result {
                Ok(v) => ("200 OK", v),
                Err(e) => ("400 Bad Request", json!({ "error": e })),
            };
            return respond(&mut stream, status, "application/json", out.to_string().as_bytes());
        }
        if method != "GET" {
            return respond(&mut stream, "405 Method Not Allowed", "text/plain", b"");
        }
        let rel = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
        let rel = Path::new(rel);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return respond(&mut stream, "400 Bad Request", "text/plain", b"bad path");
        }
        match ui_file(self.ui_dir.as_deref(), rel) {
            Some(bytes) => respond(&mut stream, "200 OK", content_type(rel), &bytes),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
        }
    }
}
