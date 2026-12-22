//! The app's AI chat: provider settings and a proxy for local model servers.
//!
//! The settings (provider, base URL, model, API key) live in Numera's own settings file,
//! `ai.json` in the user's configuration folder, readable by the user only. They are never
//! written to notebooks, models or exports.
//!
//! Cloud providers (https) are called by the web page itself. Local servers such as Ollama
//! and LM Studio speak plain http on this computer; the page reaches them through this proxy,
//! so that no CORS set-up is needed. The proxy only talks to loopback addresses, runs each
//! request on a thread of its own and hands the answer over in pieces (`ai_poll`), so the
//! kernel stays free while a model writes.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Numera's configuration folder: `NUMERA_CONFIG_DIR`, or the platform's usual place.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("NUMERA_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support/Numera"));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Numera"));
    }
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(x) if !x.is_empty() => Some(PathBuf::from(x).join("numera")),
        _ => home.map(|h| h.join(".config/numera")),
    }
}

fn settings_path() -> Result<PathBuf, String> {
    config_dir().map(|d| d.join("ai.json")).ok_or_else(|| "cannot find the user's configuration folder".to_string())
}

const FIELDS: [&str; 4] = ["provider", "base_url", "model", "api_key"];

fn read_settings() -> serde_json::Map<String, Json> {
    settings_path()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Json>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_settings(s: &serde_json::Map<String, Json>) -> Result<(), String> {
    let path = settings_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        // an older file may have been created with wider permissions
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    f.write_all(text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// `ai_settings`: the settings without the key (only whether there is one, and its end),
/// unless `with_key` asks for it (to send a request).
pub fn get_settings(args: &Json) -> Json {
    let s = read_settings();
    let key = s.get("api_key").and_then(Json::as_str).unwrap_or("");
    let mut out = json!({
        "provider": s.get("provider").and_then(Json::as_str).unwrap_or(""),
        "base_url": s.get("base_url").and_then(Json::as_str).unwrap_or(""),
        "model": s.get("model").and_then(Json::as_str).unwrap_or(""),
        "has_key": !key.is_empty(),
        "key_hint": if key.chars().count() > 8 { format!("…{}", key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { String::new() },
        "file": settings_path().map(|p| p.display().to_string()).unwrap_or_default(),
    });
    if args.get("with_key").and_then(Json::as_bool).unwrap_or(false) {
        out["api_key"] = json!(key);
    }
    out
}

/// `ai_settings_set`: change the fields given. A missing `api_key` keeps the stored key;
/// an empty one removes it. A new base URL forgets the key unless one is given with it: a
/// key is never sent to an address other than the one it was entered for.
pub fn set_settings(args: &Json) -> Result<Json, String> {
    let mut s = read_settings();
    let base = |m: &serde_json::Map<String, Json>| m.get("base_url").and_then(Json::as_str).unwrap_or("").trim().trim_end_matches('/').to_string();
    if let Some(new) = args.get("base_url").and_then(Json::as_str) {
        if new.trim().trim_end_matches('/') != base(&s) && args.get("api_key").is_none() {
            s.remove("api_key");
        }
    }
    for k in FIELDS {
        if let Some(v) = args.get(k).and_then(Json::as_str) {
            if v.is_empty() {
                s.remove(k);
            } else {
                s.insert(k.to_string(), json!(v.trim()));
            }
        }
    }
    write_settings(&s)?;
    Ok(get_settings(&json!({})))
}

// ---------------------------------------------------------------- proxy for local servers

#[derive(Default)]
struct Job {
    status: Option<u16>,
    body: Vec<u8>,
    sent: usize,
    done: bool,
    error: Option<String>,
}

/// Requests to local model servers that are running or not yet collected.
#[derive(Default)]
pub struct Proxy {
    jobs: HashMap<u64, Arc<Mutex<Job>>>,
    next: u64,
}

/// `http://host:port/path` with a loopback host, or an error.
fn parse_local(url: &str) -> Result<(String, u16, String), String> {
    let rest = url.strip_prefix("http://").ok_or("only http:// addresses on this computer go through Numera; https services are called directly")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || hostport.starts_with('[') => (h, p.parse::<u16>().map_err(|_| format!("bad port in {url}"))?),
        _ => (hostport, 80),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<_> = (host, port).to_socket_addrs().map_err(|e| format!("cannot find {host}: {e}"))?.collect();
    if addrs.is_empty() || !addrs.iter().all(|a| a.ip().is_loopback()) {
        return Err(format!("{host} is not on this computer: only local servers (localhost, 127.0.0.1) go through Numera"));
    }
    Ok((host.to_string(), port, path.to_string()))
}

/// Undo `Transfer-Encoding: chunked` on what has arrived so far; returns the decoded bytes
/// and how much of the input they used.
fn dechunk(raw: &[u8]) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(nl) = raw[at..].windows(2).position(|w| w == b"\r\n") {
        let line = String::from_utf8_lossy(&raw[at..at + nl]);
        let Ok(size) = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16) else { break };
        let start = at + nl + 2;
        if size == 0 {
            at = raw.len();
            break;
        }
        if raw.len() < start + size + 2 {
            break;
        }
        out.extend_from_slice(&raw[start..start + size]);
        at = start + size + 2;
    }
    (out, at)
}

fn run_request(job: Arc<Mutex<Job>>, host: String, port: u16, path: String, method: String, headers: Vec<(String, String)>, body: String) {
    let fail = |job: &Arc<Mutex<Job>>, e: String| {
        let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
        j.error = Some(e);
        j.done = true;
    };
    let mut stream = match TcpStream::connect((host.as_str(), port)) {
        Ok(s) => s,
        Err(e) => return fail(&job, format!("cannot reach {host}:{port}: {e}. Is the model server running?")),
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(600)));
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nAccept: */*\r\n");
    for (k, v) in &headers {
        if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
            return fail(&job, "a header has a line break".into());
        }
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if method != "GET" {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("\r\n");
    req.push_str(&body);
    if let Err(e) = stream.write_all(req.as_bytes()) {
        return fail(&job, format!("cannot send the request: {e}"));
    }
    let mut raw = Vec::new();
    let mut head_end = None;
    let mut chunked = false;
    let mut used = 0; // bytes of the (chunked) body already decoded
    let mut buf = [0u8; 8192];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return fail(&job, format!("the model server stopped answering: {e}")),
        };
        raw.extend_from_slice(&buf[..n]);
        if head_end.is_none() {
            if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                head_end = Some(i + 4);
                let head = String::from_utf8_lossy(&raw[..i]).to_ascii_lowercase();
                chunked = head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked"));
                let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok());
                job.lock().unwrap_or_else(|e| e.into_inner()).status = status;
            }
        }
        if let Some(h) = head_end {
            let body = &raw[h..];
            let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
            if chunked {
                let (bytes, n) = dechunk(&body[used..]);
                j.body.extend_from_slice(&bytes);
                used += n;
            } else {
                let have = j.body.len();
                j.body.extend_from_slice(&body[have..]);
            }
        }
    }
    let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
    if head_end.is_none() {
        j.error = Some("the model server closed the connection without an answer".into());
    }
    j.done = true;
}

impl Proxy {
    /// `ai_request { url, method?, headers?, body? }`: start a request to a local server.
    pub fn start(&mut self, args: &Json) -> Result<Json, String> {
        let url = args.get("url").and_then(Json::as_str).ok_or("missing `url`")?;
        let (host, port, path) = parse_local(url)?;
        let method = args.get("method").and_then(Json::as_str).unwrap_or("POST").to_ascii_uppercase();
        if method != "GET" && method != "POST" {
            return Err("only GET and POST requests".into());
        }
        let headers: Vec<(String, String)> = args
            .get("headers")
            .and_then(Json::as_object)
            .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        let body = args.get("body").and_then(Json::as_str).unwrap_or("").to_string();
        let job = Arc::new(Mutex::new(Job::default()));
        self.next += 1;
        let id = self.next;
        self.jobs.insert(id, job.clone());
        std::thread::spawn(move || run_request(job, host, port, path, method, headers, body));
        Ok(json!({ "job": id }))
    }

    /// `ai_poll { job }`: what arrived since the last poll; `done` once it is all there.
    pub fn poll(&mut self, args: &Json) -> Result<Json, String> {
        let id = args.get("job").and_then(Json::as_u64).ok_or("missing `job`")?;
        let job = self.jobs.get(&id).ok_or("no such request")?.clone();
        let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
        // whole UTF-8 characters only: a piece may end inside one
        let mut end = j.body.len();
        if !j.done {
            while end > j.sent && std::str::from_utf8(&j.body[j.sent..end]).is_err() && j.body.len() - end < 4 {
                end -= 1;
            }
        }
        let text = String::from_utf8_lossy(&j.body[j.sent..end]).into_owned();
        j.sent = end;
        let out = json!({ "status": j.status, "text": text, "done": j.done, "error": j.error });
        if j.done {
            drop(j);
            self.jobs.remove(&id);
        }
        Ok(out)
    }

    /// `ai_cancel { job }`: forget a request (its thread ends when the server stops).
    pub fn cancel(&mut self, args: &Json) -> Json {
        if let Some(id) = args.get("job").and_then(Json::as_u64) {
            self.jobs.remove(&id);
        }
        json!({})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn only_local_addresses() {
        assert!(parse_local("http://localhost:11434/v1/chat/completions").is_ok());
        assert_eq!(parse_local("http://127.0.0.1:1234/v1/models").unwrap().1, 1234);
        assert!(parse_local("https://api.openai.com/v1").is_err());
        assert!(parse_local("http://192.0.2.10:8080/").is_err());
    }

    #[test]
    fn dechunks_complete_chunks_only() {
        let (b, n) = dechunk(b"5\r\nhello\r\n3\r\nabc");
        assert_eq!((b.as_slice(), n), (&b"hello"[..], 10));
        let (b, _) = dechunk(b"5\r\nhello\r\n0\r\n\r\n");
        assert_eq!(b, b"hello");
    }

    #[test]
    fn proxies_a_chunked_answer_from_a_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
            assert!(req.contains("Authorization: Bearer k"));
            s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\ndata: \r\na\r\n{\"x\":\"\xc3\xa9\"}\r\n0\r\n\r\n").unwrap();
        });
        let mut p = Proxy::default();
        let r = p
            .start(&json!({ "url": format!("http://127.0.0.1:{port}/v1/chat/completions"), "headers": { "Authorization": "Bearer k" }, "body": "{}" }))
            .unwrap();
        let job = r["job"].clone();
        let mut text = String::new();
        for _ in 0..200 {
            let r = p.poll(&json!({ "job": job })).unwrap();
            text.push_str(r["text"].as_str().unwrap());
            if r["done"] == true {
                assert_eq!(r["status"], 200);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(text, "data: {\"x\":\"é\"}");
    }

    #[test]
    fn settings_keep_the_key_out_of_sight() {
        let dir = std::env::temp_dir().join(format!("numera-ai-{}", std::process::id()));
        std::env::set_var("NUMERA_CONFIG_DIR", &dir);
        set_settings(&json!({ "provider": "anthropic", "model": "claude-opus-5-5", "api_key": "sk-test-123456789" })).unwrap();
        let s = get_settings(&json!({}));
        assert_eq!((s["provider"].as_str(), s["has_key"].as_bool(), s["key_hint"].as_str()), (Some("anthropic"), Some(true), Some("…6789")));
        assert!(s.get("api_key").is_none());
        assert_eq!(get_settings(&json!({ "with_key": true }))["api_key"], "sk-test-123456789");
        // no key given: kept; an empty key: removed
        set_settings(&json!({ "model": "other" })).unwrap();
        assert_eq!(get_settings(&json!({}))["has_key"], true);
        set_settings(&json!({ "api_key": "" })).unwrap();
        assert_eq!(get_settings(&json!({}))["has_key"], false);
        // review SE-4: a new base URL forgets the key; the same one (or with a key) keeps it
        set_settings(&json!({ "base_url": "https://a.example/v1", "api_key": "sk-a" })).unwrap();
        set_settings(&json!({ "base_url": "https://a.example/v1/" })).unwrap();
        assert_eq!(get_settings(&json!({}))["has_key"], true);
        set_settings(&json!({ "base_url": "https://b.example/v1" })).unwrap();
        assert_eq!(get_settings(&json!({}))["has_key"], false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("ai.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::env::remove_var("NUMERA_CONFIG_DIR");
        std::fs::remove_dir_all(&dir).ok();
    }
}
