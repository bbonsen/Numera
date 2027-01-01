//! Numera desktop app.
//!
//! The interpreter is single-threaded, so it lives on its own thread and the UI talks to
//! it through one command, `kernel(cmd, args)`, which forwards to
//! [`numera_kernel::Kernel::handle`]. The UI stays responsive while code runs, and the
//! `interrupt` command (the Stop button) is answered here, without the kernel's thread.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod quit;
mod updates;
mod window_menu;

use numera_kernel::Kernel;
use serde_json::Value as Json;
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu, HELP_SUBMENU_ID};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

type Reply = Sender<Result<Json, String>>;

struct KernelHandle(Mutex<Sender<(String, Json, Reply)>>, Arc<AtomicBool>, numera_kernel::LiveHandle);

/// When `main` began, for `NUMERA_STARTUP_LOG`.
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// With `NUMERA_STARTUP_LOG=<file>` set, appends `{ "mark", "ms", "epoch_ms" }` to it: the
/// milliseconds since `main` began and since 1970, to measure start-up from outside. Off otherwise.
fn startup_mark(mark: &str) {
    let Some(path) = std::env::var_os("NUMERA_STARTUP_LOG") else { return };
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock();
    let ms = STARTED.get().map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
    let epoch_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let line = serde_json::json!({ "mark": mark, "ms": ms, "epoch_ms": epoch_ms as u64 });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "{line}");
    }
}

/// The UI is ready for typing (ui/app.js, at "Numera ready"): `NUMERA_STARTUP_LOG`'s last mark.
#[tauri::command]
fn startup_ready() {
    startup_mark("ready");
}

/// How long a closing or updating app waits for running simulations to send their safe values
/// and close their connections.
const RUNS_END_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

fn spawn_kernel() -> (KernelHandle, numera_kernel::Runs) {
    let (tx, rx) = channel::<(String, Json, Reply)>();
    let (flag_tx, flag_rx) = channel();
    std::thread::Builder::new()
        .name("numera-kernel".into())
        .stack_size(64 * 1024 * 1024) // deep recursion in user code
        .spawn(move || {
            let mut kernel = Kernel::new();
            let _ = flag_tx.send((kernel.interrupt_handle(), kernel.live_output(), kernel.runs()));
            for (cmd, args, reply) in rx {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| kernel.handle(&cmd, &args)))
                    .unwrap_or_else(|_| Err("internal error in the kernel (please report this)".into()));
                let _ = reply.send(r);
            }
        })
        .expect("failed to start kernel thread");
    let (flag, live, runs) = flag_rx.recv().expect("kernel thread did not start");
    (KernelHandle(Mutex::new(tx), flag, live), runs)
}

#[tauri::command]
async fn kernel(cmd: String, args: Json, state: tauri::State<'_, KernelHandle>) -> Result<Json, String> {
    if cmd == "interrupt" {
        // the kernel's thread is busy with the code to stop
        state.1.store(true, Ordering::Relaxed);
        return Ok(Json::Object(Default::default()));
    }
    if cmd == "eval_progress" {
        // the output of the running eval so far, read while the kernel's thread runs it
        return Ok(numera_kernel::eval_progress(&state.2));
    }
    if cmd == "figure_click" {
        // the clicks ginput waits for, while the kernel's thread waits in it
        return numera_kernel::figure_click(&state.2, &args);
    }
    let (tx, rx) = channel();
    state.0.lock().map_err(|e| e.to_string())?.send((cmd, args, tx)).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string())?)
        .await
        .map_err(|e| e.to_string())?
}

/// Open an http(s) or mailto link in the system's browser or mail program (review SE-3).
/// Other kinds of links are refused: notebooks come from anywhere.
#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")) || url.chars().any(char::is_control) {
        return Err(format!("not opening {url}: only http, https and mailto links open outside Numera"));
    }
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = {
        // no shell in between, so nothing in the link is run as a command
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(&url).spawn().map(|_| ()).map_err(|e| format!("cannot open {url}: {e}"))
}

/// Whether a window may show this address: the app's own pages only. Anything else (a link
/// in a notebook) opens in the system browser instead of replacing the app (review SE-3).
fn own_page(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" | "asset" | "about" | "data" | "blob" => true,
        "http" | "https" => matches!(url.host_str(), Some("tauri.localhost" | "ipc.localhost" | "localhost" | "127.0.0.1")),
        _ => false,
    }
}

/// Menu item ids starting with this show or hide a part of the window; the rest of the id
/// is the setting in `ui/settings.js` that holds its state.
const PANE_PREFIX: &str = "pane:";

/// The check marks in the View menu.
struct ViewMenu {
    editor: CheckMenuItem<tauri::Wry>,
    console: CheckMenuItem<tauri::Wry>,
    model_window: CheckMenuItem<tauri::Wry>,
}

/// The UI owns the state (it is a saved setting) and reports it here after every change.
#[tauri::command]
fn set_view_menu(editor: bool, console: bool, view: tauri::State<'_, ViewMenu>) -> Result<(), String> {
    view.editor.set_checked(editor).and_then(|_| view.console.set_checked(console)).map_err(|e| e.to_string())
}

/// Is the block diagram in its own window? Reported by `ui/model-view.js`.
#[tauri::command]
fn set_model_menu(separate: bool, view: tauri::State<'_, ViewMenu>) -> Result<(), String> {
    view.model_window.set_checked(separate).map_err(|e| e.to_string())
}

/// Label of the block diagram's own window; `capabilities/model.json` names it too.
const MODEL_WINDOW: &str = "model";

/// Files the system asked the app to open (a double-clicked `.nsim`, or paths on the command
/// line), kept until the main window takes them: it may not have loaded yet.
#[derive(Default)]
struct OpenedFiles(Mutex<Vec<String>>);

fn queue_opened(app: &tauri::AppHandle, paths: impl IntoIterator<Item = String>) {
    let state = app.state::<OpenedFiles>();
    state.0.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
    let _ = app.emit_to("main", "files-opened", ());
}

/// The files a launch asks to open: its arguments (the program itself first) that name a file,
/// relative ones taken from `cwd`, the folder it was started in.
fn launch_files(args: &[String], cwd: &std::path::Path) -> Vec<String> {
    args.iter()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .map(|a| cwd.join(a))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[tauri::command]
fn take_opened_files(state: tauri::State<'_, OpenedFiles>) -> Vec<String> {
    std::mem::take(&mut *state.0.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A window's place and size in logical pixels, as `ui/layout.js` remembers it per screen.
#[derive(serde::Deserialize)]
struct Bounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Open the block diagram's window, or bring it to the front. It asks the main window for the
/// diagram itself (`ui/model-window.js`). `bounds` is where it was on this screen (fitted to the
/// screen already); without it, the window goes beside the main window. Async for the same
/// reason as `show_figure`.
#[tauri::command]
async fn show_model_window(app: tauri::AppHandle, bounds: Option<Bounds>) -> Result<(), String> {
    let show = || -> tauri::Result<()> {
        if let Some(w) = app.get_webview_window(MODEL_WINDOW) {
            if w.is_minimized()? {
                w.unminimize()?;
            }
            return w.set_focus();
        }
        let mut w = WebviewWindowBuilder::new(&app, MODEL_WINDOW, WebviewUrl::App("model.html".into()))
            .title("Block diagram — Numera")
            .min_inner_size(700.0, 450.0);
        if let Some(b) = &bounds {
            return w.position(b.x, b.y).inner_size(b.w.max(700.0), b.h.max(450.0)).build().map(|_| ());
        }
        // Beside the main window, so that the notebook stays in view: to its right if the
        // screen has room, otherwise both windows share the screen, half and half.
        let mut place = (None, (1180.0, 800.0));
        if let Some(main) = app.get_webview_window("main") {
            let scale = main.scale_factor()?;
            let at = main.outer_position()?.to_logical::<f64>(scale);
            let size = main.outer_size()?.to_logical::<f64>(scale);
            place.0 = Some((at.x + 60.0, at.y + 40.0));
            if let Some(screen) = main.current_monitor()? {
                let area = screen.work_area();
                let (ax, ay) = (area.position.x as f64 / scale, area.position.y as f64 / scale);
                let (aw, ah) = (area.size.width as f64 / scale, area.size.height as f64 / scale);
                let room = ax + aw - (at.x + size.width);
                if room >= 700.0 {
                    place = (Some((at.x + size.width, at.y)), (room.min(1180.0), size.height.min(ah)));
                } else if aw >= 1400.0 && !main.is_maximized()? && !main.is_fullscreen()? {
                    let half = (aw / 2.0).floor();
                    main.set_position(tauri::LogicalPosition::new(ax, ay))?;
                    main.set_size(tauri::LogicalSize::new(half, ah))?;
                    place = (Some((ax + half, ay)), (aw - half, ah));
                }
            }
        }
        if let Some((x, y)) = place.0 {
            w = w.position(x, y);
        }
        w = w.inner_size(place.1 .0, place.1 .1);
        w.build().map(|_| ())
    };
    show().map_err(|e| e.to_string())
}

/// Labels of plot windows start with this; `capabilities/figure.json` names them too.
const FIGURE_PREFIX: &str = "figure-";

/// Show figure `id` in the plot window `key`, opening it if needed. The window loads the
/// figure from the kernel itself (`ui/figure-window.js`). `activate` also gives it the keyboard.
/// A new window goes to `x`, `y` (where a plot window was last on this screen), each further
/// one a little lower and to the right; without them, it is staggered over the main window.
/// Async, because creating a window in a
/// synchronous command deadlocks on Windows.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the arguments of a command come from the page by name
async fn show_figure(
    app: tauri::AppHandle,
    key: String,
    id: u64,
    number: Option<u64>,
    title: String,
    width: f64,
    height: f64,
    x: Option<f64>,
    y: Option<f64>,
    activate: bool,
) -> Result<(), String> {
    let label = format!("{FIGURE_PREFIX}{key}");
    let show = || -> tauri::Result<()> {
        if let Some(w) = app.get_webview_window(&label) {
            w.set_title(&title)?;
            // the figure's number too: the window follows that figure while code runs
            app.emit_to(&label, "show-figure", serde_json::json!({ "id": id, "number": number.unwrap_or(0) }))?;
            if w.is_minimized()? {
                w.unminimize()?;
            }
            if activate {
                return w.set_focus();
            }
            // Raise it but leave the keyboard where it is, so a cell can be run again and again.
            w.set_always_on_top(true)?;
            return w.set_always_on_top(false);
        }
        // Staggered over the main window, and without taking the keyboard from it.
        let n = app.webview_windows().keys().filter(|l| l.starts_with(FIGURE_PREFIX)).count();
        let mut w = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(format!("figure.html?id={id}&number={}", number.unwrap_or(0)).into()))
            .title(&title)
            .inner_size(width, height)
            .min_inner_size(240.0, 180.0)
            .focused(activate);
        if let (Some(x), Some(y)) = (x, y) {
            let step = 28.0 * (n % 12) as f64;
            w = w.position(x + step, y + step);
        } else if let Some(main) = app.get_webview_window("main") {
            let at = main.outer_position()?.to_logical::<f64>(main.scale_factor()?);
            let step = 60.0 + 28.0 * (n % 12) as f64;
            w = w.position(at.x + 280.0 + step, at.y + step);
        }
        w.build().map(|_| ())
    };
    let shown = show().map_err(|e| e.to_string());
    window_menu::refresh(&app); // a new plot window or a new title
    shown
}

/// Menu item ids starting with this are file commands; the rest of the id is the command for
/// `fileCommand` in `ui/app.js`.
const FILE_PREFIX: &str = "file:";

/// File › Open Recent.
struct RecentMenu(Submenu<tauri::Wry>);

#[derive(serde::Deserialize)]
struct RecentFile {
    path: String,
    title: String,
}

/// The UI keeps the list of recent files and sends it here after every change.
#[tauri::command]
fn set_recent_menu(app: tauri::AppHandle, files: Vec<RecentFile>, menu: tauri::State<'_, RecentMenu>) -> Result<(), String> {
    fill_recent(&app, &menu.0, &files).map_err(|e| e.to_string())
}

fn fill_recent(app: &tauri::AppHandle, menu: &Submenu<tauri::Wry>, files: &[RecentFile]) -> tauri::Result<()> {
    while menu.remove_at(0)?.is_some() {}
    if files.is_empty() {
        return menu.append(&MenuItem::new(app, "No Recent Files", false, None::<&str>)?);
    }
    for f in files {
        menu.append(&menu_item(app, FILE_PREFIX, &format!("recent:{}", f.path), &f.title, None)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&menu_item(app, FILE_PREFIX, "clear-recent", "Clear Menu", None)?)
}

/// An item with the id `prefix` + `id`. `&` marks a shortcut letter in menu text, so a
/// literal one is doubled.
fn menu_item(app: &tauri::AppHandle, prefix: &str, id: &str, title: &str, key: Option<&str>) -> tauri::Result<MenuItem<tauri::Wry>> {
    MenuItem::with_id(app, format!("{prefix}{id}"), title.replace('&', "&&"), true, key)
}

/// Guides listed in the Help menu: id in `ui/help.js` and title.
const HELP_GUIDES: &[(&str, &str)] = &[
    ("start", "Getting Started"),
    ("tutorial", "Tutorial"),
    ("language", "Language Basics"),
    ("path", "Your Functions and Packages"),
    ("notebooks", "Notebooks & Scripts"),
    ("plots", "Plots"),
    ("tables", "Tables & Data"),
    ("linalg", "Linear Algebra"),
    ("statistics", "Statistics, Sets & Text"),
    ("symbolic", "Symbolic Math"),
    ("optimization", "Optimization & Root Finding"),
    ("numerics", "Fitting, Interpolation & ODEs"),
    ("pdes", "Sparse Matrices & PDEs"),
    ("control", "Control Systems"),
    ("signals", "Signal Processing"),
    ("simulation", "Simulation & C Code"),
    ("dashboard", "Dashboards"),
    ("physical", "Physical Modelling"),
    ("assistant", "AI Assistant"),
    ("export", "Export"),
    ("keys", "Keyboard Shortcuts"),
];

/// Menu item ids starting with this open the Help window; the rest of the id is the
/// page for `NumeraHelp.open` (empty: wherever the window was last).
const HELP_PREFIX: &str = "help:";

/// Help ▸ Check for Updates… (ui/updates.js).
const CHECK_UPDATES: &str = "update:check";
/// Help ▸ What's New in Numera (the release notes of this version and the ones skipped).
const WHATS_NEW: &str = "update:whats-new";

/// View menu items for the block diagram.
/// Quit on macOS: the standard item ends the app at once (tao has no
/// applicationShouldTerminate), past the unsaved-work question and the session that
/// ui/app.js keeps when the main window closes; this one closes the main window instead.
const QUIT: &str = "app:quit";
const TOGGLE_VIEW: &str = "view:toggle";
const SEPARATE_MODEL: &str = "view:model-window";

/// "Quit Numera" (macOS's wording), "Quit" in the File menu elsewhere.
fn quit_title(app: &tauri::AppHandle) -> String {
    if cfg!(target_os = "macos") {
        format!("Quit {}", app.package_info().name)
    } else {
        "Quit".to_string()
    }
}

/// The system's default menu, plus the file commands in File, the editor and console in View
/// and the in-app help in Help.
fn build_menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    if let Some(help) = menu.get(HELP_SUBMENU_ID).and_then(|m| m.as_submenu().cloned()) {
        let item = |page: &str, title: &str| menu_item(app, HELP_PREFIX, page, title, None);
        let has_items = !help.items()?.is_empty();
        let mut at = 0;
        let mut add = |i: &dyn tauri::menu::IsMenuItem<tauri::Wry>| {
            at += 1;
            help.insert(i, at - 1)
        };
        add(&item("", "Numera Help")?)?;
        add(&item("fn:", "Function Reference")?)?;
        add(&PredefinedMenuItem::separator(app)?)?;
        for (id, title) in HELP_GUIDES {
            add(&item(&format!("guide:{id}"), title)?)?;
        }
        add(&PredefinedMenuItem::separator(app)?)?;
        add(&menu_item(app, "", WHATS_NEW, "What’s New in Numera", None)?)?;
        add(&menu_item(app, "", CHECK_UPDATES, "Check for Updates…", None)?)?;
        if has_items {
            add(&PredefinedMenuItem::separator(app)?)?;
        }
    }

    // The default Quit (macOS: app menu; Windows: File) ends the app past the unsaved-work
    // question; ours closes the main window, which asks. Linux has none: see the File menu.
    let quit_item = || menu_item(app, "", QUIT, &quit_title(app), Some("CmdOrCtrl+Q"));
    for m in menu.items()?.iter().filter_map(|m| m.as_submenu().cloned()) {
        let is_quit = |i: &tauri::menu::MenuItemKind<tauri::Wry>| i.as_predefined_menuitem().is_some_and(|p| p.text().is_ok_and(|t| t.starts_with("Quit") || t.starts_with("&Quit")));
        if let Some(at) = m.items()?.iter().position(is_quit) {
            m.remove_at(at)?;
            m.insert(&quit_item()?, at)?;
        }
    }

    let pane = |key: &str, title: &str| {
        CheckMenuItem::with_id(app, format!("{PANE_PREFIX}{key}"), title, true, true, None::<&str>)
    };
    let view = ViewMenu {
        editor: pane("showEditor", "Editor")?,
        console: pane("showConsole", "Console")?,
        model_window: CheckMenuItem::with_id(app, SEPARATE_MODEL, "Simulation in Separate Window", true, false, None::<&str>)?,
    };
    let toggle = menu_item(app, "", TOGGLE_VIEW, "Switch Notebook / Simulation", Some("CmdOrCtrl+E"))?;
    let line = PredefinedMenuItem::separator(app)?;
    let view_items: [&dyn tauri::menu::IsMenuItem<tauri::Wry>; 5] = [&toggle, &view.model_window, &line, &view.editor, &view.console];
    let find = |title: &str| -> tauri::Result<Option<(usize, Submenu<tauri::Wry>)>> {
        let items = menu.items()?;
        let mut subs = items.iter().enumerate().filter_map(|(i, m)| Some((i, m.as_submenu()?.clone())));
        Ok(subs.find(|(_, s)| s.text().is_ok_and(|t| t == title)))
    };
    // Only macOS has a View menu by default; elsewhere it goes after Edit.
    match find("View")? {
        Some((_, m)) => {
            m.insert_items(&view_items, 0)?;
            m.insert(&PredefinedMenuItem::separator(app)?, view_items.len())?;
        }
        None => {
            let at = find("Edit")?.map_or(0, |(i, _)| i + 1);
            menu.insert(&Submenu::with_items(app, "View", true, &view_items)?, at)?;
        }
    }
    app.manage(view);

    let file = |id: &str, title: &str, key: Option<&str>| menu_item(app, FILE_PREFIX, id, title, key);
    let recent = Submenu::new(app, "Open Recent", true)?;
    fill_recent(app, &recent, &[])?;
    let file_items: [&dyn tauri::menu::IsMenuItem<tauri::Wry>; 13] = [
        &file("new", "New Notebook", Some("CmdOrCtrl+N"))?,
        &file("new-script", "New Script", Some("CmdOrCtrl+Shift+N"))?,
        &file("new-model", "New Block Diagram", None)?,
        &PredefinedMenuItem::separator(app)?,
        &file("open", "Open…", Some("CmdOrCtrl+O"))?,
        &recent,
        &PredefinedMenuItem::separator(app)?,
        &file("save", "Save", Some("CmdOrCtrl+S"))?,
        &file("save-as", "Save As…", Some("CmdOrCtrl+Shift+S"))?,
        &PredefinedMenuItem::separator(app)?,
        &file("export", "Export…", None)?,
        &PredefinedMenuItem::separator(app)?,
        &file("settings", "Settings…", Some("CmdOrCtrl+,"))?,
    ];
    // Linux has no File menu by default; elsewhere it already holds Close (and Quit).
    match find("File")? {
        Some((_, m)) => {
            m.insert_items(&file_items, 0)?;
            m.insert(&PredefinedMenuItem::separator(app)?, file_items.len())?;
        }
        None => {
            let file = Submenu::with_items(app, "File", true, &file_items)?;
            file.append_items(&[&PredefinedMenuItem::separator(app)?, &quit_item()?])?;
            menu.insert(&file, 0)?;
        }
    }
    app.manage(RecentMenu(recent));
    if let Some(w) = window_menu::WindowMenu::replace(app, &menu)? {
        app.manage(w);
    }
    Ok(menu)
}

fn main() {
    STARTED.get_or_init(std::time::Instant::now);
    let (kernel_handle, runs) = spawn_kernel();
    startup_mark("kernel");
    // Apps launched from Finder or the Start menu start in `/` (or a system folder);
    // the Files tab and relative paths are more useful from the home folder.
    let in_root = std::env::current_dir().map(|d| d.parent().is_none()).unwrap_or(true);
    if in_root {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let _ = std::env::set_current_dir(home);
        }
    }
    tauri::Builder::default()
        // A second start (Windows and Linux open a double-clicked file that way; also
        // `numera-app file.nm` while it runs) hands its files to this one and ends; macOS
        // sends them as RunEvent::Opened instead. First, so it runs before anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            queue_opened(app, launch_files(&args, std::path::Path::new(&cwd)));
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.unminimize();
                let _ = main.show();
                let _ = main.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("links")
                .on_navigation(|_, url| {
                    if own_page(url) {
                        return true;
                    }
                    let _ = open_external(url.to_string());
                    false
                })
                .build(),
        )
        .menu(build_menu)
        // Plot windows do not outlive the main window.
        .on_window_event(|window, event| {
            if window.label().starts_with(FIGURE_PREFIX) && matches!(event, tauri::WindowEvent::Destroyed) {
                window_menu::refresh(window.app_handle());
            }
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                quit::ending();
                // a running simulation stops as with its Stop button: live outputs, CAN and
                // serial send their safe values and a recording is finished before the app ends
                window.app_handle().state::<numera_kernel::Runs>().stop_and_wait(RUNS_END_WAIT);
                window.app_handle().exit(0);
            }
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if window_menu::chosen(app, id) {
                return;
            }
            let in_model = app.get_webview_window(MODEL_WINDOW).is_some_and(|w| w.is_focused().unwrap_or(false));
            // Save in the block diagram's window saves the diagram.
            if let (true, Some(cmd @ ("save" | "save-as"))) = (in_model, id.strip_prefix(FILE_PREFIX)) {
                let _ = app.emit_to(MODEL_WINDOW, "file-command", cmd);
                return;
            }
            // File, Help and View act on the main window, also when another one is in front.
            if let (true, Some(main)) = (id.contains(':'), app.get_webview_window("main")) {
                let _ = main.set_focus();
            }
            if let Some(page) = id.strip_prefix(HELP_PREFIX) {
                let _ = app.emit_to("main", "open-help", page);
            } else if let Some(key) = id.strip_prefix(PANE_PREFIX) {
                let _ = app.emit_to("main", "toggle-pane", key);
            } else if let Some(cmd) = id.strip_prefix(FILE_PREFIX) {
                let _ = app.emit_to("main", "file-command", cmd);
            } else if id == TOGGLE_VIEW {
                let _ = app.emit_to("main", "file-command", if in_model { "toggle-view:model" } else { "toggle-view" });
            } else if id == SEPARATE_MODEL {
                let _ = app.emit_to("main", "model-window", ());
            } else if id == CHECK_UPDATES {
                let _ = app.emit_to("main", "check-updates", ());
            } else if id == WHATS_NEW {
                let _ = app.emit_to("main", "whats-new", ());
            } else if id == QUIT {
                match app.get_webview_window("main") {
                    Some(main) => drop(main.close()),
                    None => app.exit(0),
                }
            }
        })
        .manage(kernel_handle)
        .manage(runs)
        .manage(OpenedFiles::default())
        .manage(updates::Pending::default())
        .setup(|app| {
            startup_mark("setup");
            quit::install(app.handle()); // Dock ▸ Quit and logout ask about unsaved work (macOS, Windows)
            // Windows and Linux pass the files to open as arguments
            let args: Vec<String> = std::env::args().collect();
            queue_opened(app.handle(), launch_files(&args, &std::env::current_dir().unwrap_or_default()));
            #[cfg(feature = "update-selftest")]
            updates::selftest(app.handle()); // .github/workflows/update-test.yml only
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![kernel, open_external, set_view_menu, set_recent_menu, show_figure, set_model_menu, show_model_window, take_opened_files, quit::set_unsaved, window_menu::set_window_menu, updates::update_check, updates::update_download, updates::update_install, updates::update_support, updates::update_busy, startup_ready])
        .build(tauri::generate_context!())
        .expect("error while starting Numera")
        .run(|_app, _event| {
            // Quit (⌘Q / Ctrl+Q, the QUIT menu item) goes through the main window's close request, which asks about
            // unsaved work (ui/app.js); the window, once closed, ends the app with a code
            // one arm and the catch-all outside macOS
            #[allow(clippy::single_match)]
            match _event {
                tauri::RunEvent::ExitRequested { code: None, api, .. } => {
                    if let Some(main) = _app.get_webview_window("main") {
                        api.prevent_exit();
                        let _ = main.close();
                    }
                }
                // macOS hands over double-clicked files as an event
                #[cfg(any(target_os = "macos", target_os = "ios"))]
                tauri::RunEvent::Opened { urls } => {
                    queue_opened(_app, urls.into_iter().filter_map(|u| u.to_file_path().ok()).map(|p| p.to_string_lossy().into_owned()));
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_launch_opens_the_files_it_names() {
        let dir = std::env::temp_dir().join(format!("numera-launch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.nm"), "").unwrap();
        std::fs::write(dir.join("sub/b.nsim"), "").unwrap();
        let abs = dir.join("sub/b.nsim").to_string_lossy().into_owned();
        let args: Vec<String> = ["numera-app", "a.nm", "--flag", "missing.nm", "sub", &abs].iter().map(|s| s.to_string()).collect();
        let got = super::launch_files(&args, &dir);
        assert_eq!(got, vec![dir.join("a.nm").to_string_lossy().into_owned(), abs]);
        // the program itself is never a file to open
        assert!(super::launch_files(&args[..1], &dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn help_menu_lists_every_guide() {
        let js = include_str!("../../../ui/help.js");
        let guides: Vec<&str> =
            js.lines().filter_map(|l| l.strip_prefix("      id: \"")?.strip_suffix("\",")).collect();
        assert_eq!(guides, super::HELP_GUIDES.iter().map(|g| g.0).collect::<Vec<_>>());
    }
}
