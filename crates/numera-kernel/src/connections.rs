//! Stored connections for live data (help "Connections").
//!
//! A connection is a name, a kind (MQTT, HTTP, serial, UDP or CAN) and its settings. They are
//! kept on this computer only, in `connections.json` in Numera's configuration folder,
//! readable by the user only (like `ai.json`). A model names a connection and holds nothing
//! else of it, so a model can be shared without its addresses, passwords or tokens.
//!
//! Passwords and tokens are written to that file and nowhere else: the calls that list a
//! connection say only whether it has one, and no error message, log or export contains one.

use serde_json::{json, Map, Value as Json};
use std::path::{Path, PathBuf};

/// The kinds of connection.
pub const KINDS: [&str; 5] = ["mqtt", "http", "serial", "udp", "can"];

/// Settings that are secrets: stored, used, never shown.
pub const SECRETS: [&str; 2] = ["password", "token"];

/// A stored connection with its settings, secrets included: for opening a link only.
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    pub name: String,
    pub kind: String,
    pub settings: Json,
}

impl Connection {
    pub fn str(&self, key: &str) -> Option<&str> {
        self.settings.get(key).and_then(Json::as_str).filter(|s| !s.is_empty())
    }
    pub fn num(&self, key: &str) -> Option<f64> {
        self.settings.get(key).and_then(Json::as_f64)
    }
    pub fn flag(&self, key: &str) -> Option<bool> {
        self.settings.get(key).and_then(Json::as_bool)
    }
}

// ---------------------------------------------------------------- addresses

/// A `scheme://host:port/path` address of an MQTT broker or HTTP server.
#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    /// Starts with `/`; with the query, if any.
    pub path: String,
    /// `mqtts://` or `https://`: TLS, with the certificate and host name checked.
    pub tls: bool,
}

impl Address {
    /// Whether the host is this computer (by name or loopback number: no lookup).
    pub fn is_local(&self) -> bool {
        let h = self.host.to_ascii_lowercase();
        h == "localhost" || h.ends_with(".localhost") || h.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    /// `host:port` for connecting, with brackets around an IPv6 number.
    pub fn host_port(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// `scheme://host:port` (no path), for lists and messages.
    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host_port())
    }
}

/// Parse an address for `kind` ("mqtt" or "http"): `mqtt://` and `http://` are plain,
/// `mqtts://` and `https://` encrypted (TLS).
pub fn parse_address(url: &str, kind: &str) -> Result<Address, String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").ok_or_else(|| format!("`{url}` is not an address: write it as {kind}://host:port"))?;
    let scheme = scheme.to_ascii_lowercase();
    let (default_port, tls) = match (kind, scheme.as_str()) {
        ("mqtt", "mqtt" | "tcp") => (1883, false),
        ("mqtt", "mqtts" | "ssl" | "tls") => (8883, true),
        ("http", "http") => (80, false),
        ("http", "https") => (443, true),
        _ => return Err(format!("a {} connection needs a {kind}:// or {kind}s:// address, not {scheme}://", kind.to_uppercase())),
    };
    if rest.contains('@') {
        return Err("put the user name and password in their own fields, not in the address".into());
    }
    let (hostport, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
        let (h, after) = r.split_once(']').ok_or_else(|| format!("`{url}`: a ] is missing after the IPv6 number"))?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| format!("`{url}`: the port is not a number from 1 to 65535"))?,
            None if after.is_empty() => default_port,
            None => return Err(format!("`{url}` is not an address")),
        };
        (h.to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| format!("`{url}`: the port is not a number from 1 to 65535"))?),
            None => (hostport.to_string(), default_port),
        }
    };
    if host.is_empty() || port == 0 || host.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/') {
        return Err(format!("`{url}` has no valid host and port"));
    }
    if path.chars().any(|c| c.is_control() || c == ' ') {
        return Err(format!("`{url}`: the path has a space or a control character (write %20)"));
    }
    Ok(Address { scheme: format!("{kind}{}", if tls { "s" } else { "" }), host, port, path, tls })
}

// ---------------------------------------------------------------- the store

/// For the tests of runs: the store to use instead of the configuration folder's (the
/// folder is process-wide and other tests change it).
#[cfg(test)]
pub(crate) static TEST_STORE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The file, in the user's configuration folder.
pub fn store_path() -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(p) = TEST_STORE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(p);
    }
    crate::ai::config_dir().map(|d| d.join("connections.json")).ok_or_else(|| "cannot find the user's configuration folder".to_string())
}

fn read_at(path: &Path) -> Result<Vec<Connection>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    // never quote the file's text in an error: it holds passwords
    let v: Json = serde_json::from_str(&text).map_err(|e| format!("{} is damaged (line {}); fix or remove it", path.display(), e.line()))?;
    Ok(v.get("connections")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some(Connection {
                        name: c.get("name")?.as_str()?.to_string(),
                        kind: c.get("kind")?.as_str()?.to_string(),
                        settings: c.get("settings").filter(|s| s.is_object()).cloned().unwrap_or_else(|| json!({})),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

fn write_at(path: &Path, list: &[Connection]) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let doc = json!({ "connections": list.iter().map(|c| json!({ "name": c.name, "kind": c.kind, "settings": c.settings })).collect::<Vec<_>>() });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    // write a new file beside it and move it over the old one, readable by the user only
    let tmp = path.with_extension("json.new");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The stored connection called `name`, secrets included, to open a link with.
pub fn resolve(name: &str) -> Result<Connection, String> {
    resolve_at(&store_path()?, name)
}

fn resolve_at(path: &Path, name: &str) -> Result<Connection, String> {
    read_at(path)?
        .into_iter()
        .find(|c| c.name == name)
        .ok_or_else(|| format!("there is no connection called \"{name}\" on this computer: add it under Simulation ▸ Connections"))
}

// ---------------------------------------------------------------- checks and views

fn check_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("a connection needs a name".into());
    }
    if n.chars().count() > 64 || n.chars().any(char::is_control) {
        return Err("a connection's name is at most 64 characters, without line breaks".into());
    }
    Ok(n.to_string())
}

fn check_kind(kind: &str) -> Result<String, String> {
    let k = kind.trim().to_ascii_lowercase();
    if KINDS.contains(&k.as_str()) {
        Ok(k)
    } else {
        Err(format!("`{kind}` is not a kind of connection: use one of {}", KINDS.join(", ")))
    }
}

/// The settings' shape for `kind`; the values themselves are tried by `connection_test`.
fn check_settings(kind: &str, s: &Map<String, Json>) -> Result<(), String> {
    let text = |k: &str| s.get(k).and_then(Json::as_str).unwrap_or("");
    let positive = |k: &str, max: f64| -> Result<(), String> {
        match s.get(k) {
            None | Some(Json::Null) => Ok(()),
            Some(v) => match v.as_f64() {
                Some(x) if x > 0.0 && x <= max => Ok(()),
                _ => Err(format!("`{k}` must be a number above 0 and at most {max}")),
            },
        }
    };
    for (k, v) in s {
        if !(v.is_string() || v.is_number() || v.is_boolean() || v.is_null()) {
            return Err(format!("the setting `{k}` must be a text, a number or yes/no"));
        }
        if let Some(t) = v.as_str() {
            if t.contains(['\r', '\n', '\0']) {
                return Err(format!("the setting `{k}` has a line break"));
            }
        }
    }
    if matches!(kind, "mqtt" | "http") {
        let tls = parse_address(text("url"), kind)?.tls;
        let files = ["ca_file", "client_cert", "client_key"].into_iter().filter(|k| !text(k).trim().is_empty()).collect::<Vec<_>>();
        if !tls && !files.is_empty() {
            return Err(format!("{} is for encrypted addresses ({kind}s://)", files.join(", ")));
        }
        if text("client_cert").is_empty() != text("client_key").is_empty() {
            return Err("a client certificate needs both client_cert and client_key".into());
        }
    }
    match kind {
        "mqtt" => {
            positive("keep_alive", 65535.0)?;
            if !text("password").is_empty() && text("username").is_empty() {
                return Err("MQTT sends a password only with a user name".into());
            }
            Ok(())
        }
        "http" => {
            positive("timeout", 60.0)?;
            if !text("password").is_empty() && !text("token").is_empty() {
                return Err("give a password (with a user name) or a token, not both".into());
            }
            Ok(())
        }
        _ => crate::live_links::check_settings(kind, s),
    }
}

/// The settings without secrets, which secrets there are, a short address and warnings.
fn view(c: &Connection) -> Json {
    let mut shown = Map::new();
    let mut secrets = Map::new();
    if let Some(o) = c.settings.as_object() {
        for (k, v) in o {
            if SECRETS.contains(&k.as_str()) {
                secrets.insert(k.clone(), json!(v.as_str().is_some_and(|s| !s.is_empty())));
            } else {
                shown.insert(k.clone(), v.clone());
            }
        }
    }
    for k in SECRETS {
        secrets.entry(k).or_insert(json!(false));
    }
    json!({
        "name": c.name,
        "kind": c.kind,
        "settings": shown,
        "secrets": secrets,
        "address": address_text(c),
        "warnings": warnings(c),
    })
}

/// A short text for lists: the broker or server, the port or the bus.
pub fn address_text(c: &Connection) -> String {
    match c.kind.as_str() {
        "mqtt" | "http" => c.str("url").and_then(|u| parse_address(u, &c.kind).ok()).map(|a| a.origin()).unwrap_or_else(|| c.str("url").unwrap_or("").to_string()),
        _ => c.settings.as_object().map(|m| crate::live_links::address(&c.kind, m)).unwrap_or_default(),
    }
}

/// What the user should know before connecting, such as a password sent unencrypted.
pub fn warnings(c: &Connection) -> Vec<String> {
    let mut w = Vec::new();
    if matches!(c.kind.as_str(), "mqtt" | "http") {
        if let Some(a) = c.str("url").and_then(|u| parse_address(u, &c.kind).ok()) {
            if !a.is_local() && !a.tls {
                for k in SECRETS {
                    if c.str(k).is_some() {
                        w.push(format!("the {k} goes unencrypted to {}: anyone on the network between can read it", a.host));
                    }
                }
            }
        }
    }
    w
}

// ---------------------------------------------------------------- the calls

fn settings_arg(args: &Json) -> Result<Map<String, Json>, String> {
    match args.get("settings") {
        None | Some(Json::Null) => Ok(Map::new()),
        Some(Json::Object(o)) => Ok(o.clone()),
        Some(_) => Err("`settings` must be an object".into()),
    }
}

/// `connections`: every stored connection, without secrets.
pub fn list() -> Result<Json, String> {
    let path = store_path()?;
    list_at(&path)
}

fn list_at(path: &Path) -> Result<Json, String> {
    Ok(json!({ "file": path.display().to_string(), "connections": read_at(path)?.iter().map(view).collect::<Vec<_>>() }))
}

/// `connection_add { name, kind, settings }`.
pub fn add(args: &Json) -> Result<Json, String> {
    add_at(&store_path()?, args)
}

fn add_at(path: &Path, args: &Json) -> Result<Json, String> {
    let name = check_name(args.get("name").and_then(Json::as_str).unwrap_or(""))?;
    let kind = check_kind(args.get("kind").and_then(Json::as_str).unwrap_or(""))?;
    let mut settings = settings_arg(args)?;
    settings.retain(|k, v| !(SECRETS.contains(&k.as_str()) && v.as_str() == Some("")));
    check_settings(&kind, &settings)?;
    let mut list = read_at(path)?;
    if list.iter().any(|c| c.name == name) {
        return Err(format!("there is a connection called \"{name}\" already"));
    }
    let c = Connection { name, kind, settings: Json::Object(settings) };
    let out = view(&c);
    list.push(c);
    write_at(path, &list)?;
    Ok(out)
}

/// `connection_set { name, new_name?, settings }`: change the settings given. A missing
/// password or token keeps the stored one and an empty one removes it; a new address or
/// host forgets them unless they come with it, so a secret never goes to a place other than
/// the one it was entered for.
pub fn set(args: &Json) -> Result<Json, String> {
    set_at(&store_path()?, args)
}

fn set_at(path: &Path, args: &Json) -> Result<Json, String> {
    let name = args.get("name").and_then(Json::as_str).ok_or("missing `name`")?;
    let mut list = read_at(path)?;
    let i = list.iter().position(|c| c.name == name).ok_or_else(|| format!("there is no connection called \"{name}\""))?;
    let new = settings_arg(args)?;
    let mut s = list[i].settings.as_object().cloned().unwrap_or_default();
    let place = |m: &Map<String, Json>| ["url", "host", "port", "interface"].map(|k| m.get(k).map(|v| v.to_string().trim_end_matches(['/', '"']).to_string()));
    let before = place(&s);
    for (k, v) in &new {
        if v.is_null() || v.as_str() == Some("") {
            s.remove(k);
        } else {
            s.insert(k.clone(), v.clone());
        }
    }
    if place(&s) != before {
        for k in SECRETS {
            if !new.contains_key(k) {
                s.remove(k);
            }
        }
    }
    let kind = list[i].kind.clone();
    check_settings(&kind, &s)?;
    if let Some(n) = args.get("new_name").and_then(Json::as_str) {
        let n = check_name(n)?;
        if n != list[i].name && list.iter().any(|c| c.name == n) {
            return Err(format!("there is a connection called \"{n}\" already"));
        }
        list[i].name = n;
    }
    list[i].settings = Json::Object(s);
    let out = view(&list[i]);
    write_at(path, &list)?;
    Ok(out)
}

/// `connection_remove { name }`.
pub fn remove(args: &Json) -> Result<Json, String> {
    remove_at(&store_path()?, args)
}

fn remove_at(path: &Path, args: &Json) -> Result<Json, String> {
    let name = args.get("name").and_then(Json::as_str).ok_or("missing `name`")?;
    let mut list = read_at(path)?;
    let n = list.len();
    list.retain(|c| c.name != name);
    if list.len() == n {
        return Err(format!("there is no connection called \"{name}\""));
    }
    write_at(path, &list)?;
    Ok(json!({ "removed": name }))
}

/// `connection_test { name }` or `{ kind, settings }` (values not saved yet; a missing
/// secret is taken from the stored connection `name`, if given): try to reach it.
pub fn test(args: &Json) -> Result<Json, String> {
    test_at(&store_path()?, args)
}

fn test_at(path: &Path, args: &Json) -> Result<Json, String> {
    let c = match args.get("kind").and_then(Json::as_str) {
        Some(kind) => {
            let kind = check_kind(kind)?;
            let mut s = settings_arg(args)?;
            if let Some(stored) = args.get("name").and_then(Json::as_str).and_then(|n| resolve_at(path, n).ok()) {
                // same place: the stored secret may be used; another place: never
                let same = stored.settings.get("url") == s.get("url");
                for k in SECRETS {
                    if !s.contains_key(k) && same {
                        if let Some(v) = stored.settings.get(k) {
                            s.insert(k.to_string(), v.clone());
                        }
                    }
                }
            }
            s.retain(|k, v| !(SECRETS.contains(&k.as_str()) && v.as_str() == Some("")));
            check_settings(&kind, &s)?;
            Connection { name: args.get("name").and_then(Json::as_str).unwrap_or("").to_string(), kind, settings: Json::Object(s) }
        }
        None => resolve_at(path, args.get("name").and_then(Json::as_str).ok_or("missing `name` or `kind`")?)?,
    };
    let start = std::time::Instant::now();
    let r = match c.kind.as_str() {
        "mqtt" => crate::mqtt::test(&c),
        "http" => crate::http::test(&c),
        _ => crate::live_links::test(&c.kind, &c.settings),
    };
    let ms = start.elapsed().as_millis() as u64;
    Ok(match r {
        Ok(msg) => json!({ "ok": true, "message": msg, "ms": ms, "warnings": warnings(&c) }),
        Err(msg) => json!({ "ok": false, "message": scrub(&msg, &c), "ms": ms, "warnings": warnings(&c) }),
    })
}

/// `msg` with any secret of `c` taken out: a last guard, as no message should hold one.
pub fn scrub(msg: &str, c: &Connection) -> String {
    let mut m = msg.to_string();
    for k in SECRETS {
        if let Some(s) = c.str(k).filter(|s| s.len() >= 3) {
            m = m.replace(s, "•••");
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("numera-conn-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("connections.json")
    }

    #[test]
    fn addresses() {
        let a = parse_address("mqtt://192.168.1.5", "mqtt").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.is_local()), ("192.168.1.5", 1883, false));
        let a = parse_address("http://localhost:8080/api/v1?x=1", "http").unwrap();
        assert_eq!((a.port, a.path.as_str(), a.is_local()), (8080, "/api/v1?x=1", true));
        let a = parse_address("http://[::1]:9000", "http").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.is_local(), a.host_port()), ("::1", 9000, true, "[::1]:9000".to_string()));
        let a = parse_address("mqtts://broker", "mqtt").unwrap();
        assert_eq!((a.port, a.tls, a.origin()), (8883, true, "mqtts://broker:8883".to_string()));
        let a = parse_address("https://x/y", "http").unwrap();
        assert_eq!((a.port, a.tls, a.path.as_str()), (443, true, "/y"));
        assert!(!parse_address("http://x", "http").unwrap().tls);
        assert!(parse_address("http://u:p@host", "http").unwrap_err().contains("own fields"));
        assert!(parse_address("mqtt://host:99999", "mqtt").is_err());
        assert!(parse_address("host:1883", "mqtt").is_err());
        assert!(parse_address("http://broker", "mqtt").is_err());
    }

    #[test]
    fn the_store_keeps_secrets_out_of_sight() {
        let path = store("secrets");
        let added = add_at(&path, &json!({ "name": "Plant", "kind": "mqtt", "settings": { "url": "mqtt://10.0.0.7", "username": "ada", "password": "hunter22" } })).unwrap();
        assert_eq!(added["secrets"]["password"], true);
        assert!(added["settings"].get("password").is_none());
        assert_eq!(added["address"], "mqtt://10.0.0.7:1883");
        assert!(added["warnings"][0].as_str().unwrap().contains("unencrypted to 10.0.0.7"));
        let listed = list_at(&path).unwrap().to_string();
        assert!(!listed.contains("hunter22"), "{listed}");
        assert_eq!(resolve_at(&path, "Plant").unwrap().str("password"), Some("hunter22"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // a duplicate name
        assert!(add_at(&path, &json!({ "name": "Plant", "kind": "http", "settings": { "url": "http://localhost" } })).is_err());
        // no secret given: kept
        set_at(&path, &json!({ "name": "Plant", "settings": { "keep_alive": 10 } })).unwrap();
        assert_eq!(resolve_at(&path, "Plant").unwrap().str("password"), Some("hunter22"));
        // a new address forgets it
        let moved = set_at(&path, &json!({ "name": "Plant", "settings": { "url": "mqtt://10.0.0.8" } })).unwrap();
        assert_eq!(moved["secrets"]["password"], false);
        // ... unless it comes with it; an empty one removes it
        set_at(&path, &json!({ "name": "Plant", "settings": { "url": "mqtt://localhost", "password": "pw2" } })).unwrap();
        assert!(warnings(&resolve_at(&path, "Plant").unwrap()).is_empty());
        // encrypted: no warning
        set_at(&path, &json!({ "name": "Plant", "settings": { "url": "mqtts://10.0.0.9", "password": "pw3" } })).unwrap();
        assert!(warnings(&resolve_at(&path, "Plant").unwrap()).is_empty());
        set_at(&path, &json!({ "name": "Plant", "settings": { "password": "" } })).unwrap();
        assert_eq!(resolve_at(&path, "Plant").unwrap().str("password"), None);
        // renaming, removing
        set_at(&path, &json!({ "name": "Plant", "new_name": "Rig" })).unwrap();
        assert!(resolve_at(&path, "Plant").unwrap_err().contains("no connection called"));
        remove_at(&path, &json!({ "name": "Rig" })).unwrap();
        assert!(remove_at(&path, &json!({ "name": "Rig" })).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn settings_are_checked() {
        let path = store("checks");
        let bad = |kind: &str, s: Json| add_at(&path, &json!({ "name": "x", "kind": kind, "settings": s })).unwrap_err();
        assert!(bad("mqtt", json!({ "url": "mqtt://b", "ca_file": "/x/ca.pem" })).contains("encrypted addresses"));
        assert!(bad("http", json!({ "url": "https://b", "client_cert": "/x/c.pem" })).contains("both client_cert and client_key"));
        assert!(bad("mqtt", json!({ "url": "mqtt://b", "password": "p" })).contains("user name"));
        assert!(bad("http", json!({ "url": "http://b", "password": "p", "token": "t" })).contains("not both"));
        assert!(bad("http", json!({ "url": "http://b", "timeout": -1 })).contains("timeout"));
        assert!(bad("ftp", json!({})).contains("not a kind"));
        assert!(bad("mqtt", json!({ "url": "mqtt://b", "username": "a\nb" })).contains("line break"));
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_damaged_file_is_not_quoted() {
        let path = store("damaged");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ \"connections\": [ { \"password\": \"s3cret\" ").unwrap();
        let e = list_at(&path).unwrap_err();
        assert!(e.contains("damaged") && !e.contains("s3cret"), "{e}");
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn scrub_removes_secrets() {
        let c = Connection { name: "a".into(), kind: "http".into(), settings: json!({ "token": "abc123" }) };
        assert_eq!(scrub("bad token abc123", &c), "bad token •••");
    }
}
