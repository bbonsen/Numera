//! `numera web`: serve the desktop UI to a local browser.
//!
//! Listens on 127.0.0.1 only. API calls must carry a random per-run token (given in the
//! printed URL) and a localhost Host header, so other web pages cannot drive the kernel.

use numera_kernel::Kernel;
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};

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

fn respond(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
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

pub fn serve(port: u16, ui_dir: PathBuf) -> Result<(), String> {
    if !ui_dir.join("index.html").exists() {
        return Err(format!("UI files not found in {}", ui_dir.display()));
    }
    if !ui_dir.join("vendor/katex/katex.min.js").exists() {
        eprintln!("note: math rendering needs KaTeX — run `npm install && npm run vendor` in the repository");
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot listen on port {port}: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = random_token();
    println!("Numera is running at http://127.0.0.1:{port}/?token={token}");
    println!("Press Ctrl+C to stop.");
    let mut kernel = Kernel::new();
    let allowed_hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        });
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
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
        if !allowed_hosts.contains(&host) {
            respond(&mut stream, "403 Forbidden", "text/plain", b"forbidden host");
            continue;
        }
        let path = target.split('?').next().unwrap_or("/");
        if let (Some(cmd), "POST") = (path.strip_prefix("/api/"), method) {
            if tok != token {
                respond(&mut stream, "403 Forbidden", "application/json", br#"{"error":"missing or wrong token"}"#);
                continue;
            }
            let mut body = vec![0u8; len.min(64 * 1024 * 1024)];
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            let args: Json = serde_json::from_slice(&body).unwrap_or(json!({}));
            let (status, out) = match kernel.handle(cmd, &args) {
                Ok(v) => ("200 OK", v),
                Err(e) => ("400 Bad Request", json!({ "error": e })),
            };
            respond(&mut stream, status, "application/json", out.to_string().as_bytes());
            continue;
        }
        if method != "GET" {
            respond(&mut stream, "405 Method Not Allowed", "text/plain", b"");
            continue;
        }
        let rel = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
        let rel = Path::new(rel);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            respond(&mut stream, "400 Bad Request", "text/plain", b"bad path");
            continue;
        }
        let file = ui_dir.join(rel);
        match std::fs::read(&file) {
            Ok(bytes) => respond(&mut stream, "200 OK", content_type(&file), &bytes),
            Err(_) => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
        }
    }
    Ok(())
}
