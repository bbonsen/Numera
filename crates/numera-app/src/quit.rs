//! Quitting from outside the app on macOS: Dock ▸ Quit, logging out, restarting or shutting
//! down. macOS asks the app delegate's `applicationShouldTerminate:` first; tao (0.38) does not
//! implement it, so the app ended at once, past the unsaved-work question of `ui/app.js`. This
//! adds the method to tao's delegate class through the Objective-C runtime (libobjc, part of
//! macOS; no crate). The page reports whether anything is unsaved (`set_unsaved`, every second):
//! with nothing unsaved the app quits at once (the session is kept by then, `ui/session.js`);
//! otherwise the quit is cancelled (a logout stops, as with any app that has unsaved documents)
//! and the main window is closed instead, which asks and then ends the app.
//! The app's own Quit item (⌘Q, Ctrl+Q) closes the main window directly (main.rs, `QUIT`).
//! Windows gets the same answer before a logout or shutdown (`win`, below); Linux does not ask.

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

/// macOS and Windows ask the app before the session ends (below); Linux does not.
#[cfg(any(target_os = "macos", windows, test))]
#[derive(Debug, PartialEq)]
enum Answer {
    /// Quit now.
    Now,
    /// Cancel the quit and close the main window, which asks about unsaved work.
    CloseFirst,
}

#[cfg(any(target_os = "macos", windows, test))]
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

/// Windows: before a logout, restart or shutdown every top-level window gets
/// `WM_QUERYENDSESSION`; tao (0.38) does not handle it and ends the process at `WM_ENDSESSION`.
/// A subclass of the main window answers it as macOS's delegate does: with nothing unsaved the
/// session may end; otherwise it says no (FALSE), gives Windows a reason to show on its "apps are
/// preventing shutdown" screen, and closes the main window, which asks. "Shut down anyway" there
/// still ends the app, and the recovery copies bring the work back. The same answer goes to the
/// Restart Manager (an installer replacing the app). Declared here against user32 and comctl32
/// (both part of Windows; tao links them too), so no crate.
#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use tauri::Manager;

    type Hwnd = *mut c_void;
    type SubclassProc = unsafe extern "system" fn(Hwnd, u32, usize, isize, usize, usize) -> isize;

    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(hwnd: Hwnd, proc_: SubclassProc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn ShutdownBlockReasonCreate(hwnd: Hwnd, reason: *const u16) -> i32;
        fn ShutdownBlockReasonDestroy(hwnd: Hwnd) -> i32;
    }

    const WM_QUERYENDSESSION: u32 = 0x0011;
    /// Our subclass among those of the window (tao has its own).
    const SUBCLASS_ID: usize = 0x4e75_6d65; // "Nume"

    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

    unsafe extern "system" fn proc_(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize, _id: usize, _data: usize) -> isize {
        if msg == WM_QUERYENDSESSION {
            let main = APP.get().and_then(|app| app.get_webview_window("main"));
            match answer(UNSAVED.load(Ordering::Relaxed), ENDING.load(Ordering::Relaxed), main.is_some()) {
                Answer::Now => {
                    ShutdownBlockReasonDestroy(hwnd);
                }
                Answer::CloseFirst => {
                    static REASON: OnceLock<Vec<u16>> = OnceLock::new();
                    let reason = REASON.get_or_init(|| "Numera has unsaved work.\0".encode_utf16().collect());
                    ShutdownBlockReasonCreate(hwnd, reason.as_ptr());
                    if let Some(main) = main {
                        let _ = main.unminimize();
                        let _ = main.set_focus();
                        let _ = main.close(); // the page asks, then ends the app
                    }
                    return 0; // FALSE: not now
                }
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    /// Subclasses the main window. Call once, from setup (on the thread that made the window).
    pub fn install(app: &tauri::AppHandle) {
        let _ = APP.set(app.clone());
        let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) else { return };
        unsafe {
            SetWindowSubclass(hwnd.0 as Hwnd, proc_, SUBCLASS_ID, 0);
        }
    }
}

#[cfg(windows)]
pub use win::install;

/// Linux: the app's own Quit (Ctrl+Q, File ▸ Quit) closes the main window, which asks, as
/// closing it does. A logout or shutdown ends the process unasked; what is kept then is the
/// session (saved every second) and the recovery copies of unsaved work (`ui/app.js`, written
/// every 45 seconds and whenever the window loses the focus, as it usually does when a logout
/// begins; offered at the next start).
#[cfg(not(any(target_os = "macos", windows)))]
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
