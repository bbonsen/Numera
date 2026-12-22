//! Copies of unsaved work, for when the app ends without saving (review GS-1).
//!
//! The app writes every unsaved notebook and block diagram here every 45 seconds and when
//! its window loses focus (`recovery_save`), and drops a copy once its document is saved or
//! closed (`recovery_drop`). On the next start it offers what is left (`recovery_list`).
//! The copies live in `recovery/` in the configuration folder, one JSON file each.

use serde_json::{json, Value as Json};
use std::path::PathBuf;

fn folder() -> Result<PathBuf, String> {
    crate::ai::config_dir().map(|d| d.join("recovery")).ok_or_else(|| "cannot find the user's configuration folder".to_string())
}

/// A copy's file: its id with only letters, digits, `-` and `_`.
fn file(id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || id.len() > 80 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("invalid recovery id `{id}`"));
    }
    Ok(folder()?.join(format!("{id}.json")))
}

/// `recovery_save {id, kind, name, path?, data}`: keep (or replace) a copy.
pub fn save(args: &Json) -> Result<Json, String> {
    let id = args.get("id").and_then(Json::as_str).unwrap_or("");
    let path = file(id)?;
    let entry = json!({
        "id": id,
        "kind": args.get("kind").and_then(Json::as_str).unwrap_or("notebook"),
        "name": args.get("name").and_then(Json::as_str).unwrap_or("Untitled"),
        "path": args.get("path").cloned().unwrap_or(Json::Null),
        "format": args.get("format").cloned().unwrap_or(Json::Null),
        "saved": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "data": args.get("data").cloned().unwrap_or(Json::Null),
    });
    std::fs::create_dir_all(folder()?).map_err(|e| format!("cannot create the recovery folder: {e}"))?;
    // written next to it, then moved: a crash while writing leaves the older copy
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&entry).map_err(|e| e.to_string())?).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(json!({ "ok": true }))
}

/// `recovery_list`: the copies there are, oldest first.
pub fn list() -> Json {
    let mut out: Vec<Json> = folder()
        .ok()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Json>(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by_key(|e| e["saved"].as_u64().unwrap_or(0));
    json!({ "entries": out })
}

/// `recovery_drop {id}` or `{ids}`: forget copies (saved, closed or restored).
pub fn drop(args: &Json) -> Result<Json, String> {
    let ids: Vec<&str> = match args.get("ids").and_then(Json::as_array) {
        Some(a) => a.iter().filter_map(Json::as_str).collect(),
        None => vec![args.get("id").and_then(Json::as_str).unwrap_or("")],
    };
    for id in ids {
        let _ = std::fs::remove_file(file(id)?);
    }
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_are_file_names_only() {
        assert!(super::file("s1-nb_3").is_ok());
        for bad in ["", "../x", "a/b", "a.json", "a b"] {
            assert!(super::file(bad).is_err(), "{bad}");
        }
    }
}
