//! Numera desktop app.
//!
//! The interpreter is single-threaded, so it lives on its own thread and the UI talks to
//! it through one command, `kernel(cmd, args)`, which forwards to
//! [`numera_kernel::Kernel::handle`]. The UI stays responsive while code runs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use numera_kernel::Kernel;
use serde_json::Value as Json;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

type Reply = Sender<Result<Json, String>>;

struct KernelHandle(Mutex<Sender<(String, Json, Reply)>>);

fn spawn_kernel() -> Sender<(String, Json, Reply)> {
    let (tx, rx) = channel::<(String, Json, Reply)>();
    std::thread::Builder::new()
        .name("numera-kernel".into())
        .stack_size(64 * 1024 * 1024) // deep recursion in user code
        .spawn(move || {
            let mut kernel = Kernel::new();
            for (cmd, args, reply) in rx {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| kernel.handle(&cmd, &args)))
                    .unwrap_or_else(|_| Err("internal error in the kernel (please report this)".into()));
                let _ = reply.send(r);
            }
        })
        .expect("failed to start kernel thread");
    tx
}

#[tauri::command]
async fn kernel(cmd: String, args: Json, state: tauri::State<'_, KernelHandle>) -> Result<Json, String> {
    let (tx, rx) = channel();
    state.0.lock().map_err(|e| e.to_string())?.send((cmd, args, tx)).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string())?)
        .await
        .map_err(|e| e.to_string())?
}

fn main() {
    // Apps launched from Finder or the Start menu start in `/` (or a system folder);
    // the Files tab and relative paths are more useful from the home folder.
    let in_root = std::env::current_dir().map(|d| d.parent().is_none()).unwrap_or(true);
    if in_root {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let _ = std::env::set_current_dir(home);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(KernelHandle(Mutex::new(spawn_kernel())))
        .invoke_handler(tauri::generate_handler![kernel])
        .run(tauri::generate_context!())
        .expect("error while running Numera");
}
