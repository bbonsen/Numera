//! IANA zones from the ICU library the operating system ships, for systems without TZif
//! files (Windows). Windows 10 (version 1903 and later) and 11 have `icu.dll` in System32,
//! with the IANA database and ICU's plain C API; older Windows 10 has `icuin.dll` and
//! `icuuc.dll`. macOS has the same API in `libicucore`, which the tests use to check this
//! path against the TZif files. The library is loaded at run time through the system
//! loader (`LoadLibraryExW` from System32 only, or `dlopen`), so there is no crate, no link
//! step and no bundled data. Where no library is found, named zones give an error.
//!
//! A zone becomes the same transition list a TZif file gives: ICU is asked for each change
//! of offset from 1800 to 2400, and the last kind of local time holds after that. ICU has
//! abbreviations only for a zone's present rules (`CET`, `EDT`); other kinds of local time
//! get the numeric form the IANA data uses (`+0530`, `-03`).

use super::{Kind, LocalType};
use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

type Status = i32;
type Open = unsafe extern "C" fn(*const u16, i32, *const c_char, i32, *mut Status) -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type SetMillis = unsafe extern "C" fn(*mut c_void, f64, *mut Status);
type Get = unsafe extern "C" fn(*const c_void, i32, *mut Status) -> i32;
type Transition = unsafe extern "C" fn(*const c_void, i32, *mut f64, *mut Status) -> i8;
type DisplayName = unsafe extern "C" fn(*const c_void, i32, *const c_char, *mut u16, i32, *mut Status) -> i32;
type Canonical = unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, *mut Status) -> i32;
type Default = unsafe extern "C" fn(*mut u16, i32, *mut Status) -> i32;
type OpenZones = unsafe extern "C" fn(*mut Status) -> *mut c_void;
type EnumNext = unsafe extern "C" fn(*mut c_void, *mut i32, *mut Status) -> *const c_char;

/// The ICU functions this module uses.
struct Icu {
    open: Open,
    close: Close,
    set_millis: SetMillis,
    get: Get,
    transition: Transition,
    display_name: DisplayName,
    canonical: Canonical,
    default_zone: Default,
    open_zones: OpenZones,
    enum_next: EnumNext,
    enum_close: Close,
}

// ucal constants (ucal.h)
const UCAL_GREGORIAN: i32 = 1;
const UCAL_ZONE_OFFSET: i32 = 15;
const UCAL_DST_OFFSET: i32 = 16;
const UCAL_SHORT_STANDARD: i32 = 1;
const UCAL_SHORT_DST: i32 = 3;
const UCAL_TZ_TRANSITION_NEXT: i32 = 0;

#[cfg(windows)]
fn load_library() -> Option<Icu> {
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
    let open = |name: &str| -> *mut c_void {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated name; System32 only, so no other copy can be picked up.
        unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
    };
    let combined = open("icu.dll");
    let libs: Vec<*mut c_void> = if combined.is_null() { vec![open("icuin.dll"), open("icuuc.dll")] } else { vec![combined] };
    let libs: Vec<*mut c_void> = libs.into_iter().filter(|l| !l.is_null()).collect();
    // SAFETY: a loaded module and a NUL-terminated symbol name.
    resolve(|sym| libs.iter().map(|&l| unsafe { GetProcAddress(l, sym.as_ptr()) }).find(|p| !p.is_null()))
}

#[cfg(target_os = "macos")]
fn load_library() -> Option<Icu> {
    extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: i32 = 1;
    // SAFETY: a NUL-terminated path of a system library.
    let lib = unsafe { dlopen(c"/usr/lib/libicucore.A.dylib".as_ptr(), RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }
    // SAFETY: a loaded library and a NUL-terminated symbol name.
    resolve(|sym| Some(unsafe { dlsym(lib, sym.as_ptr()) }).filter(|p| !p.is_null()))
}

/// Linux and the BSDs ship TZif files, and their ICU has versioned symbol names.
#[cfg(not(any(windows, target_os = "macos")))]
fn load_library() -> Option<Icu> {
    None
}

#[cfg(any(windows, target_os = "macos"))]
fn resolve(find: impl Fn(&std::ffi::CStr) -> Option<*mut c_void>) -> Option<Icu> {
    macro_rules! f {
        ($name:literal, $ty:ty) => {{
            let p = find($name)?;
            // SAFETY: the symbol is the ICU C function of this name, and $ty is its signature
            // in ICU's headers (a stable C API since ICU 50).
            unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
        }};
    }
    Some(Icu {
        open: f!(c"ucal_open", Open),
        close: f!(c"ucal_close", Close),
        set_millis: f!(c"ucal_setMillis", SetMillis),
        get: f!(c"ucal_get", Get),
        transition: f!(c"ucal_getTimeZoneTransitionDate", Transition),
        display_name: f!(c"ucal_getTimeZoneDisplayName", DisplayName),
        canonical: f!(c"ucal_getCanonicalTimeZoneID", Canonical),
        default_zone: f!(c"ucal_getDefaultTimeZone", Default),
        open_zones: f!(c"ucal_openTimeZones", OpenZones),
        enum_next: f!(c"uenum_next", EnumNext),
        enum_close: f!(c"uenum_close", Close),
    })
}

fn icu() -> Option<&'static Icu> {
    static ICU: OnceLock<Option<Icu>> = OnceLock::new();
    ICU.get_or_init(|| if super::source_is("none") { None } else { load_library() }).as_ref()
}

/// Whether the system's ICU could be loaded.
pub(super) fn available() -> bool {
    icu().is_some()
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A calendar in a zone, closed when dropped.
struct Cal<'a> {
    icu: &'a Icu,
    ptr: *mut c_void,
}

impl Drop for Cal<'_> {
    fn drop(&mut self) {
        // SAFETY: a calendar from ucal_open, closed once.
        unsafe { (self.icu.close)(self.ptr) }
    }
}

impl Cal<'_> {
    fn set(&self, ms: f64) -> bool {
        let mut st = 0;
        // SAFETY: a live calendar and a status out-parameter.
        unsafe { (self.icu.set_millis)(self.ptr, ms, &mut st) };
        st <= 0
    }

    /// The UTC offset in seconds and whether it is daylight saving time, at the set time.
    fn offset(&self) -> Option<(i64, bool)> {
        let mut st = 0;
        // SAFETY: a live calendar and a status out-parameter.
        let (zone, dst) = unsafe { ((self.icu.get)(self.ptr, UCAL_ZONE_OFFSET, &mut st), (self.icu.get)(self.ptr, UCAL_DST_OFFSET, &mut st)) };
        (st <= 0).then_some(((zone as i64 + dst as i64) / 1000, dst != 0))
    }

    /// The next change of offset after the set time, in milliseconds.
    fn next(&self) -> Option<f64> {
        let (mut st, mut at) = (0, 0.0);
        // SAFETY: a live calendar and out-parameters.
        let found = unsafe { (self.icu.transition)(self.ptr, UCAL_TZ_TRANSITION_NEXT, &mut at, &mut st) };
        (found != 0 && st <= 0).then_some(at)
    }

    fn name(&self, style: i32, locale: &std::ffi::CStr) -> Option<String> {
        let mut buf = [0u16; 64];
        let mut st = 0;
        // SAFETY: a live calendar, a NUL-terminated locale and a buffer of the given size.
        let n = unsafe { (self.icu.display_name)(self.ptr, style, locale.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, &mut st) };
        (st <= 0 && n > 0 && n as usize <= buf.len()).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// The canonical ID of a zone ICU knows (`Asia/Calcutta` for `Asia/Kolkata`); None for an
/// unknown name, which ICU would otherwise quietly treat as GMT.
fn known(icu: &Icu, name: &str) -> Option<String> {
    let id = utf16(name);
    let mut buf = [0u16; 128];
    let (mut system, mut st) = (0i8, 0);
    // SAFETY: a UTF-16 name of the given length, a buffer of the given size, out-parameters.
    let n = unsafe { (icu.canonical)(id.as_ptr(), id.len() as i32, buf.as_mut_ptr(), buf.len() as i32, &mut system, &mut st) };
    (st <= 0 && system != 0 && n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
}

/// `+01`, `-0330`: the IANA form for a local time without an abbreviation.
fn numeric(off: i64) -> String {
    let sign = if off < 0 { '-' } else { '+' };
    let (h, m) = (off.abs() / 3600, off.abs() % 3600 / 60);
    if m == 0 { format!("{sign}{h:02}") } else { format!("{sign}{h:02}{m:02}") }
}

/// An abbreviation from ICU's short names, which are "GMT+1" where English has none.
fn abbreviation(cal: &Cal, style: i32) -> Option<String> {
    [c"en_US", c"en_GB"].into_iter().filter_map(|l| cal.name(style, l)).find(|s| !s.starts_with("GMT") && !s.starts_with("UTC"))
}

/// The transitions of an IANA zone, as a TZif file would give them; None if ICU does not
/// know the name or is not available.
pub(super) fn zone(name: &str) -> Option<Kind> {
    let icu = icu()?;
    known(icu, name)?;
    let id = utf16(name);
    let mut st = 0;
    // SAFETY: a UTF-16 name of the given length, a NUL-terminated locale, a status.
    let ptr = unsafe { (icu.open)(id.as_ptr(), id.len() as i32, c"en_US".as_ptr(), UCAL_GREGORIAN, &mut st) };
    if ptr.is_null() || st > 0 {
        return None;
    }
    let cal = Cal { icu, ptr };
    // the abbreviations of the present rules
    let present = {
        cal.set(now_ms());
        let (off, dst) = cal.offset()?;
        let std_off = if dst { None } else { Some(off) };
        (std_off, abbreviation(&cal, UCAL_SHORT_STANDARD), abbreviation(&cal, UCAL_SHORT_DST))
    };
    let (start, end) = (-5_364_662_400_000.0, 13_569_465_600_000.0); // 1800 and 2400
    cal.set(start);
    let mut types: Vec<LocalType> = Vec::new();
    let mut type_of = |off: i64, dst: bool| -> usize {
        if let Some(k) = types.iter().position(|t| t.off == off && t.dst == dst) {
            return k;
        }
        types.push(LocalType { off, dst, abbr: numeric(off) });
        types.len() - 1
    };
    let (off, dst) = cal.offset()?;
    let first = type_of(off, dst);
    let (mut times, mut idx) = (Vec::new(), Vec::new());
    let mut last = first;
    while let Some(at) = cal.next() {
        if at > end || !cal.set(at) {
            break;
        }
        let (off, dst) = cal.offset()?;
        let k = type_of(off, dst);
        if k != last {
            times.push((at / 1000.0).floor() as i64);
            idx.push(k);
            last = k;
        }
    }
    // names for the present standard and daylight saving times
    let std_off = present.0.or_else(|| types.iter().rev().find(|t| !t.dst).map(|t| t.off));
    let now = (now_ms() / 1000.0) as i64;
    let dst_off = times.iter().zip(&idx).filter(|(&at, _)| at >= now).map(|(_, &k)| &types[k]).find(|t| t.dst).map(|t| t.off);
    for t in &mut types {
        let name = match t.dst {
            false if Some(t.off) == std_off => present.1.clone(),
            true if Some(t.off) == dst_off => present.2.clone(),
            _ => None,
        };
        if let Some(n) = name {
            t.abbr = n;
        } else if t.off == 0 && !t.dst {
            t.abbr = "GMT".into();
        }
    }
    // before the first change: the first kind of local time
    if first != 0 {
        types.swap(0, first);
        for k in &mut idx {
            *k = if *k == first { 0 } else if *k == 0 { first } else { *k };
        }
    }
    Some(Kind::Tzif { times, idx, types, footer: None })
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// The IANA name of the computer's zone.
pub(super) fn local_name() -> Option<String> {
    let icu = icu()?;
    let mut buf = [0u16; 128];
    let mut st = 0;
    // SAFETY: a buffer of the given size and a status.
    let n = unsafe { (icu.default_zone)(buf.as_mut_ptr(), buf.len() as i32, &mut st) };
    let name = (st <= 0 && n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))?;
    known(icu, &name).map(|_| name)
}

/// The IANA zone names ICU knows, sorted.
pub(super) fn names() -> Vec<String> {
    let Some(icu) = icu() else { return Vec::new() };
    let mut st = 0;
    // SAFETY: a status out-parameter.
    let e = unsafe { (icu.open_zones)(&mut st) };
    if e.is_null() || st > 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    loop {
        let mut len = 0;
        // SAFETY: a live enumeration; the result is valid until the next call.
        let p = unsafe { (icu.enum_next)(e, &mut len, &mut st) };
        if p.is_null() || st > 0 {
            break;
        }
        // SAFETY: p points at len bytes of ASCII.
        let bytes = unsafe { std::slice::from_raw_parts(p as *const u8, len.max(0) as usize) };
        let name = String::from_utf8_lossy(bytes).into_owned();
        if name.contains('/') && !name.starts_with("SystemV/") && !name.starts_with("Etc/") {
            out.push(name);
        }
    }
    // SAFETY: the enumeration from ucal_openTimeZones, closed once.
    unsafe { (icu.enum_close)(e) };
    out.sort();
    out.dedup();
    out
}
