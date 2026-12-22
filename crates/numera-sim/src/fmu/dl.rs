//! Loading a shared library (an FMU's binary) and finding its functions: `dlopen` on Linux
//! and macOS, `LoadLibraryW` on Windows. Kept to these few calls so that no crate is needed.

use std::ffi::{c_void, CString};
use std::path::Path;

pub struct Lib(*mut c_void);

// The library's functions can be called from any thread; each FMU instance is used by one
// simulation at a time.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_void};
    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    extern "C" {
        pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
        pub fn dlerror() -> *const c_char;
    }
    pub const RTLD_NOW: c_int = 2;
    #[cfg(target_os = "macos")]
    pub const RTLD_LOCAL: c_int = 4;
    #[cfg(not(target_os = "macos"))]
    pub const RTLD_LOCAL: c_int = 0;
}

#[cfg(windows)]
mod sys {
    use std::ffi::{c_char, c_void};
    #[link(name = "kernel32")]
    extern "system" {
        pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
        pub fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn FreeLibrary(module: *mut c_void) -> i32;
        pub fn GetLastError() -> u32;
    }
}

impl Lib {
    pub fn open(path: &Path) -> Result<Lib, String> {
        #[cfg(unix)]
        unsafe {
            use std::os::unix::ffi::OsStrExt;
            let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| "a path with a NUL character".to_string())?;
            let h = sys::dlopen(c.as_ptr(), sys::RTLD_NOW | sys::RTLD_LOCAL);
            if h.is_null() {
                let e = sys::dlerror();
                let msg = if e.is_null() { "unknown error".to_string() } else { std::ffi::CStr::from_ptr(e).to_string_lossy().into_owned() };
                return Err(format!("cannot load `{}`: {msg}", path.display()));
            }
            Ok(Lib(h))
        }
        #[cfg(windows)]
        unsafe {
            use std::os::windows::ffi::OsStrExt;
            let w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            let h = sys::LoadLibraryW(w.as_ptr());
            if h.is_null() {
                return Err(format!("cannot load `{}` (error {})", path.display(), sys::GetLastError()));
            }
            Ok(Lib(h))
        }
    }

    /// The address of the function `name`, or None.
    pub fn sym(&self, name: &str) -> Option<*mut c_void> {
        let c = CString::new(name).ok()?;
        #[cfg(unix)]
        let p = unsafe { sys::dlsym(self.0, c.as_ptr()) };
        #[cfg(windows)]
        let p = unsafe { sys::GetProcAddress(self.0, c.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}

impl Drop for Lib {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            sys::dlclose(self.0);
        }
        #[cfg(windows)]
        unsafe {
            sys::FreeLibrary(self.0);
        }
    }
}
