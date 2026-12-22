//! Which opened files may run code (help "Files from elsewhere").
//!
//! A notebook, script or model can run code that reads and writes files: a model's `init` and
//! parameter expressions, a notebook's cells. Files in the user's own folders are trusted. A
//! file from elsewhere (Downloads, a temporary folder, another disk or a network share, a
//! file Windows marks as downloaded) is opened, shown and can be read and edited, but runs
//! nothing until the user trusts it once; that choice is kept in `trust.json` in the
//! configuration folder. The app asks before running such a file; the kernel itself never
//! runs anything from a file on open (`check_model` is structural unless asked otherwise).

use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};

fn store_path() -> Option<PathBuf> {
    crate::ai::config_dir().map(|d| d.join("trust.json"))
}

fn read_store() -> Vec<String> {
    store_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Json>(&t).ok())
        .and_then(|v| v.get("files").and_then(Json::as_array).cloned())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn canonical(path: &str) -> PathBuf {
    let file = path.rsplit_once('#').filter(|(f, _)| f.ends_with(".nsim") || f.ends_with(".json")).map_or(path, |(f, _)| f);
    std::fs::canonicalize(file).unwrap_or_else(|_| PathBuf::from(file))
}

/// Why `path` is not in the user's own folders, or `None` when it is.
pub fn untrusted_reason(path: &Path, home: Option<&Path>, temp: &[PathBuf]) -> Option<String> {
    let under = |dir: &Path| path.starts_with(dir);
    if temp.iter().any(|t| under(t)) {
        return Some("it is in a temporary folder".into());
    }
    if cfg!(windows) && path.to_string_lossy().starts_with(r"\\") && !path.to_string_lossy().starts_with(r"\\?\C:") {
        return Some("it is on a network share".into());
    }
    if ["/Volumes/", "/media/", "/mnt/", "/run/media/"].iter().any(|v| path.to_string_lossy().starts_with(v)) {
        return Some("it is on another disk or a network share".into());
    }
    if zone_identifier(path) {
        return Some("Windows marks it as downloaded from the internet".into());
    }
    match home {
        Some(h) if under(h) => {
            let rel = path.strip_prefix(h).ok()?;
            let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
            match first.as_deref() {
                Some("downloads") => Some("it is in the Downloads folder".into()),
                Some("library") if rel.starts_with("Library/Mail") || rel.starts_with("Library/Containers") => Some("it is a mail or app attachment".into()),
                _ => None,
            }
        }
        // the app's own examples, next to the program
        _ if std::env::current_exe().ok().and_then(|e| e.parent().and_then(Path::parent).map(Path::to_path_buf)).is_some_and(|d| under(&d)) => None,
        Some(_) => Some("it is outside your home folder".into()),
        None => None,
    }
}

/// Windows records where a downloaded file came from in a `Zone.Identifier` stream; zone 3
/// is the internet, 4 untrusted sites.
fn zone_identifier(path: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let mut s = path.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    std::fs::read_to_string(PathBuf::from(s)).is_ok_and(|t| t.lines().any(|l| matches!(l.trim(), "ZoneId=3" | "ZoneId=4")))
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).and_then(|h| std::fs::canonicalize(&h).ok().or(Some(h)))
}

fn temp_dirs() -> Vec<PathBuf> {
    let mut t = vec![std::env::temp_dir()];
    if cfg!(unix) {
        t.push("/tmp".into());
        t.push("/var/tmp".into());
    }
    t.into_iter().map(|d| std::fs::canonicalize(&d).unwrap_or(d)).collect()
}

/// Whether the file may run code, and if not, why: `{ "trusted": bool, "reason": text }`.
pub fn status(path: &str) -> Json {
    let p = canonical(path);
    if read_store().iter().any(|f| Path::new(f) == p) {
        return json!({ "trusted": true });
    }
    match untrusted_reason(&p, home().as_deref(), &temp_dirs()) {
        None => json!({ "trusted": true }),
        Some(reason) => json!({ "trusted": false, "reason": reason }),
    }
}

/// `trust_file`: remember that the user trusts this file.
pub fn trust(path: &str) -> Result<Json, String> {
    let p = canonical(path).to_string_lossy().into_owned();
    let mut files = read_store();
    if !files.contains(&p) {
        files.push(p);
    }
    let store = store_path().ok_or("cannot find the user's configuration folder")?;
    if let Some(dir) = store.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&json!({ "files": files })).map_err(|e| e.to_string())?;
    std::fs::write(&store, text).map_err(|e| format!("cannot write {}: {e}", store.display()))?;
    Ok(json!({ "trusted": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_folders_and_elsewhere() {
        let home = Path::new("/Users/ada");
        let temp = [PathBuf::from("/private/tmp")];
        let why = |p: &str| untrusted_reason(Path::new(p), Some(home), &temp);
        assert_eq!(why("/Users/ada/Documents/lab/plant.nsim"), None);
        assert_eq!(why("/Users/ada/Desktop/plant.nmd"), None);
        assert!(why("/Users/ada/Downloads/plant.nsim").unwrap().contains("Downloads"));
        assert!(why("/private/tmp/x/plant.nsim").unwrap().contains("temporary"));
        assert!(why("/Volumes/USB/plant.nsim").unwrap().contains("another disk"));
        assert!(why("/opt/elsewhere/plant.nsim").unwrap().contains("outside your home folder"));
    }
}
