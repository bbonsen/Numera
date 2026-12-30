//! Serial, UDP and CAN connections: the firmware session's part of stored connections.
//! Until it lands, the shapes are checked loosely and testing says it is not available.

use serde_json::{Map, Value as Json};

/// The settings' shape for `kind` ("serial", "udp" or "can").
pub fn check_settings(kind: &str, s: &Map<String, Json>) -> Result<(), String> {
    let need = |k: &str| -> Result<(), String> {
        match s.get(k) {
            Some(v) if v.as_str().is_some_and(|t| !t.trim().is_empty()) || v.is_number() => Ok(()),
            _ => Err(format!("a {} connection needs `{k}`", kind.to_uppercase())),
        }
    };
    match kind {
        "serial" => need("port"),
        "udp" => need("host").and_then(|_| need("port")),
        "can" => need("interface"),
        _ => Err(format!("`{kind}` is not a kind of connection")),
    }
}

/// A short text for lists.
pub fn address_text(c: &crate::connections::Connection) -> String {
    let v = |k: &str| c.settings.get(k).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default();
    match c.kind.as_str() {
        "serial" => v("port"),
        "udp" => format!("udp://{}:{}", v("host"), v("port")),
        "can" => v("interface"),
        _ => String::new(),
    }
}

/// Try to reach the connection.
pub fn test(kind: &str, _settings: &Json) -> Result<String, String> {
    Err(format!("testing a {kind} connection is not available yet"))
}
