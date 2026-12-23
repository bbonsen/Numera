//! The Window menu's list of what is open: the notebooks and scripts (tabs of the main window),
//! the block diagrams (tabs of the simulation view, or the diagram in its own window) and the
//! plot windows. The page sends its part (`set_window_menu`, from `ui/window-menu.js`) when it
//! changes; the plot windows are read here, after one opens, changes its title or closes.
//! The default Window menu is swapped for one of ours with the same items (`replace`), and each
//! change swaps in a new one: Tauri hands the default one to AppKit on macOS, which then puts
//! its own items in it (its window list, tiling, moving to a display), and muda, removing by
//! position, removed the wrong ones. So on macOS the Window menu has no tiling items; the list
//! covers the windows.
//! Choosing a tab tells the page (event `window-menu`); a window is brought to the front here.

use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Emitter, Manager};

/// Ids of the list's items start with this.
pub const PREFIX: &str = "win:";

/// GTK (Linux) shows the predefined Minimize, Maximize and Close Window items greyed out (muda
/// 0.22 has no action for them there), so on Linux the menu has its own, acting on the window in
/// front. macOS and Windows act on the window the menu belongs to.
const OWN_CONTROLS: bool = cfg!(not(any(target_os = "macos", target_os = "windows")));
/// Kind of the ids of those items (`win:ctl:minimize`).
const CONTROL: &str = "ctl";

/// A tab of the main window, as the page describes it.
#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, PartialEq)]
pub struct Tab {
    /// "doc" (a notebook or script tab), "model" (a block diagram tab) or "away" (the diagram
    /// in its own window).
    pub kind: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub current: bool,
    #[serde(default)]
    pub dirty: bool,
}

/// The menu bar, the Window submenu in it now, and the page's last list.
pub struct WindowMenu {
    bar: tauri::menu::Menu<tauri::Wry>,
    current: Mutex<(Submenu<tauri::Wry>, u32)>,
    tabs: Mutex<Vec<Tab>>,
}

/// A Window submenu: minimize, maximize, close window, then `groups` (each after a separator).
fn window_submenu(app: &tauri::AppHandle, n: u32, groups: Vec<Vec<Entry>>) -> tauri::Result<Submenu<tauri::Wry>> {
    let m = Submenu::with_id(app, format!("numera-window-{n}"), "Window", true)?;
    if OWN_CONTROLS {
        // no shortcuts: GTK's are window-wide and would take Ctrl+W and Ctrl+M from the editors
        let item = |id: &str, title: &str| MenuItem::with_id(app, format!("{PREFIX}{CONTROL}:{id}"), title, true, None::<&str>);
        m.append_items(&[&item("minimize", "Minimize")?, &item("maximize", "Maximize")?, &PredefinedMenuItem::separator(app)?, &item("close", "Close Window")?])?;
    } else {
        m.append_items(&[&PredefinedMenuItem::minimize(app, None)?, &PredefinedMenuItem::maximize(app, None)?, &PredefinedMenuItem::separator(app)?, &PredefinedMenuItem::close_window(app, None)?])?;
    }
    for group in groups {
        m.append(&PredefinedMenuItem::separator(app)?)?;
        for e in group {
            let title = e.title.replace('&', "&&");
            if e.check {
                m.append(&CheckMenuItem::with_id(app, &e.id, title, true, true, None::<&str>)?)?;
            } else {
                m.append(&MenuItem::with_id(app, &e.id, title, true, None::<&str>)?)?;
            }
        }
    }
    Ok(m)
}

impl WindowMenu {
    /// Puts a Window menu of ours in place of the menu bar's default one and returns the state
    /// to manage.
    pub fn replace(app: &tauri::AppHandle, bar: &tauri::menu::Menu<tauri::Wry>) -> tauri::Result<Option<Self>> {
        let Some(at) = bar.items()?.iter().position(|i| i.id().as_ref() == tauri::menu::WINDOW_SUBMENU_ID) else { return Ok(None) };
        let ours = window_submenu(app, 0, Vec::new())?;
        bar.remove_at(at)?;
        bar.insert(&ours, at)?;
        Ok(Some(Self { bar: bar.clone(), current: Mutex::new((ours, 0)), tabs: Mutex::new(Vec::new()) }))
    }
}

/// One entry of the list: its menu id, title, and whether it is the one in front.
#[derive(Debug, PartialEq)]
struct Entry {
    id: String,
    title: String,
    check: bool,
}

/// The list in menu order: notebooks and scripts, then block diagrams, then plot windows
/// (`plots`: label and title, sorted by title). Unsaved ones get a dot, as their tabs do.
fn entries(tabs: &[Tab], plots: &[(String, String)]) -> Vec<Vec<Entry>> {
    let tab = |kinds: &[&str]| -> Vec<Entry> {
        tabs.iter()
            .filter(|t| kinds.contains(&t.kind.as_str()))
            .map(|t| Entry { id: format!("{PREFIX}{}:{}", t.kind, t.id), title: format!("{}{}", if t.dirty { "● " } else { "" }, t.title), check: t.current })
            .collect()
    };
    let mut plots: Vec<Entry> = plots.iter().map(|(label, title)| Entry { id: format!("{PREFIX}plot:{label}"), title: title.clone(), check: false }).collect();
    plots.sort_by(|a, b| a.title.cmp(&b.title));
    [tab(&["doc"]), tab(&["model", "away"]), plots].into_iter().filter(|g| !g.is_empty()).collect()
}

/// Rebuild the list: a new Window submenu in place of the old one. Not by removing items: on
/// macOS AppKit may add its own to a menu titled Window, and muda removes by position.
pub fn refresh(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<WindowMenu>() else { return };
    let plots: Vec<(String, String)> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(crate::FIGURE_PREFIX))
        .map(|(label, w)| (label, w.title().unwrap_or_default()))
        .collect();
    let groups = entries(&state.tabs.lock().unwrap_or_else(|e| e.into_inner()), &plots);
    let mut current = state.current.lock().unwrap_or_else(|e| e.into_inner());
    let swap = || -> tauri::Result<(Submenu<tauri::Wry>, u32)> {
        let n = current.1.wrapping_add(1);
        let new = window_submenu(app, n, groups)?;
        let at = state.bar.items()?.iter().position(|i| i.id() == current.0.id());
        match at {
            Some(at) => {
                state.bar.remove_at(at)?;
                state.bar.insert(&new, at)?;
            }
            None => state.bar.append(&new)?,
        }
        Ok((new, n))
    };
    match swap() {
        Ok(next) => *current = next,
        Err(e) => eprintln!("Window menu: {e}"),
    }
}

/// The page's tabs changed.
#[tauri::command]
pub fn set_window_menu(app: tauri::AppHandle, tabs: Vec<Tab>) {
    if let Some(state) = app.try_state::<WindowMenu>() {
        *state.tabs.lock().unwrap_or_else(|e| e.into_inner()) = tabs;
    }
    refresh(&app);
}

/// A list item was chosen (`id` without the prefix). Returns false if it is not one of ours.
pub fn chosen(app: &tauri::AppHandle, id: &str) -> bool {
    let Some(rest) = id.strip_prefix(PREFIX) else { return false };
    let front = |label: &str| {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    };
    match rest.split_once(':') {
        Some((CONTROL, what)) => {
            control(app, what);
            return true;
        }
        Some(("plot", label)) => front(label),
        Some(("away", _)) => front(crate::MODEL_WINDOW),
        Some((kind, id)) => {
            front("main");
            let _ = app.emit_to("main", "window-menu", serde_json::json!({ "kind": kind, "id": id }));
        }
        None => {}
    }
    // a CheckMenuItem toggles itself when chosen: draw the list again from the state
    refresh(app);
    true
}

/// Minimize, Maximize (or restore) or Close the window in front: the one with the focus, else
/// the main window. Closing the main window asks about unsaved work, as its close button does.
fn control(app: &tauri::AppHandle, what: &str) {
    let windows = app.webview_windows();
    let Some(w) = windows.values().find(|w| w.is_focused().unwrap_or(false)).or_else(|| windows.get("main")) else { return };
    let _ = match what {
        "minimize" => w.minimize(),
        "maximize" if w.is_maximized().unwrap_or(false) => w.unmaximize(),
        "maximize" => w.maximize(),
        "close" => w.close(),
        _ => Ok(()),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(kind: &str, id: &str, title: &str, current: bool, dirty: bool) -> Tab {
        Tab { kind: kind.into(), id: id.into(), title: title.into(), current, dirty }
    }

    #[test]
    fn lists_notebooks_then_diagrams_then_plots() {
        let tabs = [tab("model", "0", "motor.nsim", true, false), tab("doc", "3", "Untitled.nmd", false, true), tab("doc", "4", "fit.nm", true, false), tab("away", "0", "plant.nsim", false, false)];
        let plots = [("figure-2".to_string(), "Figure 2".to_string()), ("figure-1".to_string(), "Figure 1".to_string())];
        let g = entries(&tabs, &plots);
        let titles: Vec<Vec<&str>> = g.iter().map(|g| g.iter().map(|e| e.title.as_str()).collect()).collect();
        assert_eq!(titles, vec![vec!["● Untitled.nmd", "fit.nm"], vec!["motor.nsim", "plant.nsim"], vec!["Figure 1", "Figure 2"]]);
        assert_eq!(g[0][1], Entry { id: "win:doc:4".into(), title: "fit.nm".into(), check: true });
        assert_eq!(g[2][0].id, "win:plot:figure-1");
        // empty groups leave no separators behind
        assert_eq!(entries(&tabs[1..2], &[]).len(), 1);
        assert!(entries(&[], &[]).is_empty());
    }
}
