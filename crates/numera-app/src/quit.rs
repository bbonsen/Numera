//! Quitting from outside the app on macOS: Dock ▸ Quit, logging out, restarting or shutting
//! down. macOS asks the app delegate's `applicationShouldTerminate:` first; tao (0.38) does not
//! implement it, so the app ended at once, past the unsaved-work question of `ui/app.js`. This
//! adds the method to tao's delegate class through the Objective-C runtime (libobjc, part of
//! macOS; no crate). The page reports whether anything is unsaved (`set_unsaved`, every second):
//! with nothing unsaved the app quits at once (the session is kept by then, `ui/session.js`);
//! otherwise the quit is cancelled (a logout stops, as with any app that has unsaved documents)
//! and the main window is closed instead, which asks and then ends the app.
//! The app's own Quit item (⌘Q) closes the main window directly (main.rs, `QUIT`).

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the page has unsaved work (notebooks, scripts, block diagrams).
static UNSAVED: AtomicBool = AtomicBool::new(false);
/// Set once the app is ending on its own (the main window has closed): quit without asking.
static ENDING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn set_unsaved(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Relaxed);
}

/// The main window is gone and the app ends now.
pub fn ending() {
    ENDING.store(true, Ordering::Relaxed);
}

/// Only macOS asks the app before it ends (the delegate method below); see `install` elsewhere.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, PartialEq)]
enum Answer {
    /// Quit now.
    Now,
    /// Cancel the quit and close the main window, which asks about unsaved work.
    CloseFirst,
}

#[cfg(any(target_os = "macos", test))]
fn answer(unsaved: bool, ending: bool, has_main: bool) -> Answer {
    if unsaved && !ending && has_main {
        Answer::CloseFirst
    } else {
        Answer::Now
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::OnceLock;
    use tauri::Manager;

    type Id = *mut c_void;
    type Sel = *const c_void;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn object_getClass(obj: Id) -> Id;
        fn class_addMethod(cls: Id, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
        fn objc_msgSend();
    }

    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

    const TERMINATE_CANCEL: usize = 0;
    const TERMINATE_NOW: usize = 1;

    extern "C" fn should_terminate(_this: Id, _cmd: Sel, _sender: Id) -> usize {
        let Some(app) = APP.get() else { return TERMINATE_NOW };
        let main = app.get_webview_window("main");
        match answer(UNSAVED.load(Ordering::Relaxed), ENDING.load(Ordering::Relaxed), main.is_some()) {
            Answer::Now => TERMINATE_NOW,
            Answer::CloseFirst => {
                if let Some(main) = main {
                    let _ = main.unminimize();
                    let _ = main.set_focus();
                    let _ = main.close(); // the page asks, then ends the app
                }
                TERMINATE_CANCEL
            }
        }
    }

    fn sel(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// Adds `applicationShouldTerminate:` to the app delegate's class. Call once, from setup
    /// (the delegate is set when the event loop is made). Does nothing if the class already has
    /// the method (a later tao).
    pub fn install(app: &tauri::AppHandle) {
        let _ = APP.set(app.clone());
        unsafe {
            // objc_msgSend called with the signature of `-(id)method` (no arguments)
            let send: unsafe extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let class = objc_getClass(c"NSApplication".as_ptr());
            if class.is_null() {
                return;
            }
            let ns_app = send(class, sel(c"sharedApplication"));
            let delegate = if ns_app.is_null() { std::ptr::null_mut() } else { send(ns_app, sel(c"delegate")) };
            if delegate.is_null() {
                return;
            }
            // NSApplicationTerminateReply (an NSUInteger) from (self, _cmd, sender)
            let imp = should_terminate as extern "C" fn(Id, Sel, Id) -> usize;
            class_addMethod(object_getClass(delegate), sel(c"applicationShouldTerminate:"), imp as *const c_void, c"Q@:@".as_ptr());
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::install;

/// Elsewhere the app's own Quit (Ctrl+Q, File ▸ Quit) closes the main window, which asks, as
/// closing it does. Logging out or shutting down is not asked about: on Windows tao (0.38) ends
/// the process on `WM_ENDSESSION` and does not handle `WM_QUERYENDSESSION`, and on Linux the
/// session ends the process. What is kept then: the session (saved every second) and the
/// recovery copies of unsaved work (`ui/app.js`, written every 45 seconds and whenever the window
/// loses the focus, as it usually does when a logout begins; offered at the next start).
#[cfg(not(target_os = "macos"))]
pub fn install(_app: &tauri::AppHandle) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quits_at_once_unless_there_is_unsaved_work_to_ask_about() {
        assert_eq!(answer(false, false, true), Answer::Now);
        assert_eq!(answer(true, false, true), Answer::CloseFirst);
        // the main window has already closed (it asked then), or there is none to ask in
        assert_eq!(answer(true, true, true), Answer::Now);
        assert_eq!(answer(true, false, false), Answer::Now);
    }
}
