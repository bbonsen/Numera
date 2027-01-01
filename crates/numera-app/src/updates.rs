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

/// How this copy was installed, as Tauri's bundler marked it (`None`: a development build or
/// a copy installed some other way).
pub fn install_kind() -> Option<&'static str> {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    // macOS reports every unmarked copy as an .app, `cargo run` included
    if cfg!(debug_assertions) {
        return None;
    }
    Some(match bundle_type()? {
        BundleType::App | BundleType::Dmg => "app",
        BundleType::Nsis => "nsis",
        BundleType::Msi => "msi",
        BundleType::AppImage => "appimage",
        BundleType::Deb => "deb",
        BundleType::Rpm => "rpm",
        _ => "other",
    })
}

/// Whether a copy installed as `kind` can update itself, and what to tell the user about it.
pub fn support(kind: Option<&str>) -> (bool, String) {
    match kind {
        Some("app" | "nsis" | "msi" | "appimage") => (true, String::new()),
        Some(k @ ("deb" | "rpm")) => (
            true,
            format!(
                "Numera was installed from a .{k} package, so installing an update needs an administrator's password: the system asks for it (pkexec). \
                 If no password prompt appears, download the new .{k} from {RELEASES_PAGE} and install it with your package manager, or use the AppImage, which updates without a password."
            ),
        ),
        Some(_) => (false, format!("This copy of Numera was installed in a way it cannot update itself (only the AppImage, .deb and .rpm from {RELEASES_PAGE} can). Update it the way you installed it.")),
        None => (false, format!("This copy of Numera is a development build or was not installed from a Numera installer, so it cannot update itself. Download new versions from {RELEASES_PAGE}.")),
    }
}

/// Whether the file an update offers (its URL's path) is the kind of installer this copy was
/// installed with. The plugin falls back to the plain `<os>-<arch>` entry of `latest.json`
/// when there is none for the installer (the AppImage on Linux, the NSIS setup on Windows), and
/// installing that would fail for a `.deb` or `.rpm` copy and put a second copy beside an MSI one.
pub fn artifact_fits(kind: Option<&str>, url_path: &str) -> bool {
    let file = url_path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let ends = |exts: &[&str]| exts.iter().any(|e| file.ends_with(e));
    match kind {
        Some("app") => ends(&[".app.tar.gz"]),
        Some("nsis") => ends(&[".exe", ".exe.zip", ".nsis.zip"]),
        Some("msi") => ends(&[".msi", ".msi.zip"]),
        Some("appimage") => ends(&[".appimage", ".appimage.tar.gz"]),
        Some("deb") => ends(&[".deb"]),
        Some("rpm") => ends(&[".rpm"]),
        _ => true,
    }
}

/// What a copy is told when the release offers no update for its kind of installer.
pub fn no_artifact_note(kind: &str) -> String {
    let what = match kind {
        "msi" => "the MSI installer".to_string(),
        "nsis" => "the setup program".to_string(),
        "app" => "macOS".to_string(),
        "appimage" => "the AppImage".to_string(),
        k => format!("the .{k} package"),
    };
    format!("This release has no automatic update for {what}. Download it from {RELEASES_PAGE} and install it the way you installed Numera.")
}

/// For Settings and the Help: whether this copy can update itself, and how.
#[tauri::command]
pub fn update_support(app: tauri::AppHandle) -> Json {
    let kind = install_kind();
    let (can, note) = support(kind);
    let keyed = configured_pubkey(&app.config().plugins.0).is_some();
    json!({ "can": can && keyed, "kind": kind, "note": if keyed { note } else { "This copy of Numera was built without an update key, so it cannot update itself.".to_string() }, "version": app.package_info().version.to_string() })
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
    let kind = install_kind();
    let (can, note) = support(kind);
    let update = app.updater().map_err(err)?.check().await.map_err(err)?;
    let (can, note) = match (&update, kind) {
        (Some(u), Some(k)) if can && !artifact_fits(kind, u.download_url.path()) => (false, no_artifact_note(k)),
        _ => (can, note),
    };
    let reply = match &update {
        // a copy that cannot install it still hears of the new version, with how to get it
        Some(u) if !can => json!({ "available": false, "current": current, "page": RELEASES_PAGE, "newer": u.version, "disabled": note }),
        Some(u) => {
            let mut d = describe(&u.version, &current, u.body.as_deref(), u.date.map(|d| d.to_string()));
            d["note"] = json!(note);
            d
        }
        None => json!({ "available": false, "current": current, "page": RELEASES_PAGE }),
    };
    if !can {
        return Ok(reply);
    }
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

/// What an update's restart would end: `{ code, simulations, realtime }`: whether code is
/// running (in any window), the running simulations, and how many of them are real-time runs
/// (live connections, hardware, a recording). The UI asks before it stops them.
#[tauri::command]
pub fn update_busy(runs: tauri::State<'_, numera_kernel::Runs>, kernel: tauri::State<'_, crate::KernelHandle>) -> Json {
    let (simulations, realtime) = runs.count();
    json!({ "code": numera_kernel::eval_running(&kernel.2), "simulations": simulations, "realtime": realtime })
}

/// Installs the downloaded update and restarts Numera. The UI has saved open work and asked
/// about running simulations first; they are stopped here, as with their Stop button, and the
/// update waits until they have sent their safe values, closed their connections and written
/// their recordings. (The Windows installer ends this process itself and starts the new version.)
#[tauri::command]
pub fn update_install(app: tauri::AppHandle) -> Result<(), String> {
    let pending = app.state::<Pending>();
    if !app.state::<numera_kernel::Runs>().stop_and_wait(crate::RUNS_END_WAIT) {
        return Err("A simulation did not stop in time, so the update was not installed. Stop it, then choose Install and Restart again.".into());
    }
    let (update, bytes) = match pending.0.lock().map_err(err)?.take() {
        Some((u, Some(b))) => (u, b),
        _ => return Err("the update has not been downloaded".into()),
    };
    update.install(&bytes).map_err(err)?; // verifies the signature again
    app.restart()
}

/// The update self-test of `.github/workflows/update-test.yml`, built only with the cargo feature
/// `update-selftest` (never in a release). With `NUMERA_UPDATE_SELFTEST=<file>` set, the app
/// checks for an update, downloads it and installs it as Install and Restart would, but without
/// the UI, writes each step to `<file>` as a JSON line, and restarts (an update) or exits (none:
/// code 0, refused: code 3). The Windows installers end the app themselves.
#[cfg(feature = "update-selftest")]
pub fn selftest(app: &tauri::AppHandle) {
    let Some(log) = std::env::var_os("NUMERA_UPDATE_SELFTEST") else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let write = |v: Json| {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
                let _ = writeln!(f, "{v}");
            }
        };
        let kind = install_kind();
        write(json!({ "step": "start", "version": app.package_info().version.to_string(), "kind": kind }));
        let run = async {
            let Some(u) = app.updater().map_err(err)?.check().await.map_err(err)? else {
                write(json!({ "step": "check", "available": false }));
                return Ok(false);
            };
            let fits = artifact_fits(kind, u.download_url.path());
            write(json!({ "step": "check", "available": true, "version": u.version, "url": u.download_url.as_str(), "fits": fits }));
            if !fits {
                return Err(no_artifact_note(kind.unwrap_or("other")));
            }
            let bytes = u.download(|_, _| {}, || {}).await.map_err(err)?;
            write(json!({ "step": "downloaded", "bytes": bytes.len() }));
            write(json!({ "step": "installing" }));
            u.install(&bytes).map_err(err)?;
            write(json!({ "step": "installed" }));
            Ok::<bool, String>(true)
        };
        match run.await {
            Ok(true) => app.restart(),
            Ok(false) => app.exit(0),
            Err(e) => {
                write(json!({ "step": "refused", "error": e }));
                app.exit(3)
            }
        }
    });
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
    fn installers_that_can_update_themselves() {
        for k in ["app", "nsis", "msi", "appimage"] {
            assert_eq!(support(Some(k)), (true, String::new()), "{k}");
        }
        // packages need a password, and the note says what to do without one
        let (can, note) = support(Some("deb"));
        assert!(can && note.contains(".deb package") && note.contains("password") && note.contains("AppImage"));
        assert!(support(Some("rpm")).1.contains(".rpm"));
        let (can, note) = support(Some("other"));
        assert!(!can && note.contains("the way you installed it"));
        let (can, note) = support(None);
        assert!(!can && note.contains("development build"));
    }

    /// The platform file merged over tauri.conf.json, as the Tauri CLI does (JSON merge patch).
    fn merged(platform: &str) -> Json {
        fn patch(base: &mut Json, p: &Json) {
            match (base, p) {
                (Json::Object(b), Json::Object(p)) => {
                    for (k, v) in p {
                        patch(b.entry(k.clone()).or_insert(Json::Null), v);
                    }
                }
                (b, p) => *b = p.clone(),
            }
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let p: Json = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("tauri.{platform}.conf.json"))).unwrap()).unwrap();
        let mut c = conf();
        patch(&mut c, &p);
        c
    }

    #[test]
    fn every_document_type_has_its_icon_on_every_system() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let assoc = |c: &Json| c["bundle"]["fileAssociations"].as_array().unwrap().clone();
        let ext = |a: &Json| a["ext"][0].as_str().unwrap().to_string();
        for platform in ["macos", "windows", "linux"] {
            let c = merged(platform);
            // Tauri reads it (unknown keys are refused)
            serde_json::from_value::<tauri::utils::config::Config>(c.clone()).unwrap_or_else(|e| panic!("tauri.{platform}.conf.json: {e}"));
            // every file the bundle takes exists
            let b = &c["bundle"];
            let mut sources: Vec<String> = b["resources"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
            for k in ["deb", "rpm"] {
                sources.extend(b["linux"][k]["files"].as_object().map(|m| m.values().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default());
                sources.extend(b["linux"][k]["postInstallScript"].as_str().map(str::to_string));
            }
            sources.extend(b["windows"]["nsis"]["installerHooks"].as_str().map(str::to_string));
            for s in &sources {
                assert!(dir.join(s).is_file(), "tauri.{platform}.conf.json: {s} is missing");
            }
            for a in assoc(&c) {
                let e = ext(&a);
                match platform {
                    "macos" => assert!(sources.contains(&format!("icons/documents/{e}.icns")), "{e}.icns"),
                    "windows" => assert!(sources.contains(&format!("icons/documents/{e}.ico")), "{e}.ico"),
                    _ => assert!(sources.contains(&format!("icons/documents/{e}.png")), "{e}.png"),
                }
            }
        }
        // macOS: Info.plist replaces the document and exported types Tauri writes, to add their
        // icons, so it must list the same types
        let plist = std::fs::read_to_string(dir.join("Info.plist")).unwrap();
        let types = assoc(&conf());
        assert_eq!(plist.matches("<key>CFBundleTypeIconFile</key>").count(), types.len());
        assert_eq!(plist.matches("<key>UTTypeIconFile</key>").count(), types.iter().filter(|a| a["exportedType"].is_object()).count());
        for a in &types {
            let e = ext(a);
            for needle in [format!("<string>{e}</string>"), format!("<string>{e}.icns</string>"), format!("<string>{}</string>", a["name"].as_str().unwrap())] {
                assert!(plist.contains(&needle), "Info.plist lacks {needle}");
            }
            if let Some(id) = a["exportedType"]["identifier"].as_str() {
                assert!(plist.contains(&format!("<string>{id}</string>")), "Info.plist lacks {id}");
            }
        }
        // Windows: the installer hook gives each type's class (named after the type) its icon
        let hooks = std::fs::read_to_string(dir.join("bundle/windows-hooks.nsh")).unwrap();
        for a in assoc(&merged("windows")) {
            let line = format!("Software\\Classes\\{}\\DefaultIcon\" \"\" \"$INSTDIR\\documents\\{}.ico\"", a["name"].as_str().unwrap(), ext(&a));
            assert!(hooks.contains(&line), "windows-hooks.nsh lacks {line}");
        }
        // Linux: one MIME type per association, with its icon name
        let mime = std::fs::read_to_string(dir.join("bundle/numera-mime.xml")).unwrap();
        for a in &types {
            let mt = a["mimeType"].as_str().unwrap();
            assert!(mime.contains(&format!("<mime-type type=\"{mt}\">")) && mime.contains(&format!("<icon name=\"{}\"/>", mt.replace('/', "-"))), "{mt}");
            assert!(mime.contains(&format!("<glob pattern=\"*.{}\"", ext(a))));
        }
    }

    #[test]
    fn documents_open_in_numera_and_mo_is_left_alone_on_windows() {
        let exts = |c: &Json| -> Vec<String> {
            c["bundle"]["fileAssociations"].as_array().unwrap().iter().flat_map(|a| a["ext"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_string())).collect()
        };
        let all = exts(&conf());
        assert_eq!(all, ["nmd", "nm", "nsim", "nblock", "mo", "fmu"]);
        // other programs' formats: offered in Open With, never claimed as their owner (macOS)
        for a in conf()["bundle"]["fileAssociations"].as_array().unwrap() {
            let ours = a["exportedType"].is_object();
            assert_eq!(a["rank"], json!(if ours { "Owner" } else { "Alternate" }), "{a}");
        }
        // The Windows installer makes Numera the default program of every type it lists, and
        // .mo is also gettext's compiled translations: the Windows list is the same without it.
        let win: Json = serde_json::from_str(include_str!("../tauri.windows.conf.json")).unwrap();
        let mut expected = conf()["bundle"]["fileAssociations"].as_array().unwrap().clone();
        expected.retain(|a| a["ext"] != json!(["mo"]));
        assert_eq!(win["bundle"]["fileAssociations"], json!(expected));
        assert_eq!(exts(&win), ["nmd", "nm", "nsim", "nblock", "fmu"]);
    }

    #[test]
    fn a_copy_installs_only_its_own_kind_of_installer() {
        let gh = "/bbonsen/Numera/releases/download/v1.0.0/";
        let fits = |k: &str, f: &str| artifact_fits(Some(k), &format!("{gh}{f}"));
        assert!(fits("app", "Numera_aarch64.app.tar.gz"));
        assert!(fits("nsis", "Numera_1.0.0_x64-setup.exe"));
        assert!(fits("msi", "Numera_1.0.0_x64_en-US.msi"));
        assert!(fits("appimage", "Numera_1.0.0_amd64.AppImage"));
        assert!(fits("deb", "Numera_1.0.0_amd64.deb"));
        assert!(fits("rpm", "Numera-1.0.0-1.x86_64.rpm"));
        // the plain entries the plugin falls back to
        assert!(!fits("deb", "Numera_1.0.0_amd64.AppImage"));
        assert!(!fits("rpm", "Numera_1.0.0_amd64.AppImage"));
        assert!(!fits("msi", "Numera_1.0.0_x64-setup.exe"));
        assert!(!fits("app", "Numera_1.0.0_amd64.AppImage"));
        assert!(artifact_fits(None, "/anything"));
        let n = no_artifact_note("deb");
        assert!(n.contains(".deb package") && n.contains(RELEASES_PAGE));
        assert!(no_artifact_note("msi").contains("MSI installer"));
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
