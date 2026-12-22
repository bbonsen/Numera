//! Automatic updates, through Tauri's updater plugin.
//!
//! The release workflow publishes `latest.json` (the newest version, its notes, and per platform
//! the URL and minisign signature of the updater artifact); `plugins.updater` in
//! `tauri.conf.json` points the plugin at it and holds the public key that every download must
//! be signed with (`requireSignedVersion` also binds the signature to the announced version).
//! The UI (`ui/updates.js`) drives three commands: check, download (with progress events),
//! install and restart. Installing is a separate step so the UI can save open work in between.
//! A build whose configured public key is empty cannot update itself and says so.

use serde_json::{json, Value as Json};
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Where new versions can be downloaded by hand.
pub const RELEASES_PAGE: &str = "https://github.com/bbonsen/Numera/releases/latest";

/// The update found by the last check, and its verified download once there is one.
#[derive(Default)]
pub struct Pending(Mutex<Option<(Update, Option<Vec<u8>>)>>);

/// The public key the plugin checks updates with (`plugins.updater.pubkey`), if any.
pub fn configured_pubkey(plugins: &std::collections::HashMap<String, Json>) -> Option<String> {
    let key = plugins.get("updater")?.get("pubkey")?.as_str()?.trim();
    (!key.is_empty()).then(|| key.to_string())
}

/// What the UI is told about an update.
pub fn describe(version: &str, current: &str, notes: Option<&str>, date: Option<String>) -> Json {
    json!({ "available": true, "version": version, "current": current, "notes": notes.unwrap_or(""), "date": date, "page": RELEASES_PAGE })
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Asks the update server whether there is a newer version.
#[tauri::command]
pub async fn update_check(app: tauri::AppHandle, pending: tauri::State<'_, Pending>) -> Result<Json, String> {
    let current = app.package_info().version.to_string();
    if configured_pubkey(&app.config().plugins.0).is_none() {
        return Ok(json!({ "available": false, "current": current, "page": RELEASES_PAGE,
            "disabled": "This copy of Numera was built without an update key, so it cannot update itself." }));
    }
    let update = app.updater().map_err(err)?.check().await.map_err(err)?;
    let reply = match &update {
        Some(u) => describe(&u.version, &current, u.body.as_deref(), u.date.map(|d| d.to_string())),
        None => json!({ "available": false, "current": current, "page": RELEASES_PAGE }),
    };
    *pending.0.lock().map_err(err)? = update.map(|u| (u, None));
    Ok(reply)
}

/// Downloads the update found by `update_check` and checks its signature. Sends
/// `update-progress` events (`{ received, total }`, total null when unknown) to the window.
#[tauri::command]
pub async fn update_download(window: tauri::WebviewWindow, pending: tauri::State<'_, Pending>) -> Result<(), String> {
    let update = match pending.0.lock().map_err(err)?.as_ref() {
        Some((_, Some(_))) => return Ok(()), // downloaded earlier
        Some((u, None)) => u.clone(),
        None => return Err("there is no update to download; check for updates first".into()),
    };
    let mut received = 0usize;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk;
                let _ = window.emit_to(window.label(), "update-progress", json!({ "received": received, "total": total }));
            },
            || {},
        )
        .await
        .map_err(err)?;
    if let Some(p) = pending.0.lock().map_err(err)?.as_mut() {
        p.1 = Some(bytes);
    }
    Ok(())
}

/// Installs the downloaded update and restarts Numera. The UI has saved open work first.
/// (The Windows installer ends this process itself and starts the new version.)
#[tauri::command]
pub fn update_install(app: tauri::AppHandle) -> Result<(), String> {
    let pending = app.state::<Pending>();
    let (update, bytes) = match pending.0.lock().map_err(err)?.take() {
        Some((u, Some(b))) => (u, b),
        _ => return Err("the update has not been downloaded".into()),
    };
    update.install(&bytes).map_err(err)?; // verifies the signature again
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conf() -> Json {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    #[test]
    fn the_updater_reads_the_manifest_the_release_workflow_publishes() {
        let u = &conf()["plugins"]["updater"];
        assert_eq!(u["endpoints"], json!(["https://github.com/bbonsen/Numera/releases/latest/download/latest.json"]));
        // a manifest may not pair a version with an older release's signed artifact
        assert_eq!(u["requireSignedVersion"], json!(true));
        assert!(u.get("dangerousInsecureTransportProtocol").is_none());
        assert!(u["pubkey"].is_string());
        // updater artifacts are made in CI only, where the signing key is
        assert!(conf()["bundle"].get("createUpdaterArtifacts").is_none());
        let workflow = include_str!("../../../.github/workflows/release.yml");
        assert!(workflow.contains("createUpdaterArtifacts\":true") && workflow.contains("updater-manifest.mjs"));
    }

    #[test]
    fn an_empty_key_means_no_updates() {
        let mut p = std::collections::HashMap::new();
        assert_eq!(configured_pubkey(&p), None);
        p.insert("updater".to_string(), json!({ "pubkey": "  " }));
        assert_eq!(configured_pubkey(&p), None);
        p.insert("updater".to_string(), json!({ "pubkey": "dW50cnVzdGVk" }));
        assert_eq!(configured_pubkey(&p).as_deref(), Some("dW50cnVzdGVk"));
    }

    #[test]
    fn an_update_is_described_for_the_ui() {
        let d = describe("0.7.0", "0.6.0", Some("- New things"), None);
        assert_eq!(d["available"], json!(true));
        assert_eq!(d["version"], json!("0.7.0"));
        assert_eq!(d["notes"], json!("- New things"));
        assert_eq!(describe("0.7.0", "0.6.0", None, None)["notes"], json!(""));
    }
}
