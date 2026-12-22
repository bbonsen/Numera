//! Checked allocation of arrays: `zeros(1e7, 1e7)`, `x(1e17) = 1` or `cell(1e8)` give a
//! normal error instead of aborting the process (an allocation failure is an abort, which
//! no `catch_unwind` can catch) or quietly filling the computer's memory.
//!
//! [`numel`] multiplies the sizes with overflow checks and refuses arrays larger than
//! [`limit`]: the computer's physical memory (read once), or `NUMERA_MAX_ARRAY_BYTES`
//! when set. [`filled`] then reserves with `try_reserve_exact` and fills in blocks,
//! looking at the Stop button between blocks.

use crate::error::{Error, Result};
use std::sync::OnceLock;

/// Elements filled between two looks at the Stop button.
const BLOCK: usize = 1 << 24;

/// The largest array, in bytes, that may be made: half the computer's physical memory
/// (an array as large as all of it would only swap), or `NUMERA_MAX_ARRAY_BYTES`.
pub fn limit() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    let set = SET.load(std::sync::atomic::Ordering::Relaxed);
    if set > 0 {
        return set;
    }
    *LIMIT.get_or_init(|| {
        std::env::var("NUMERA_MAX_ARRAY_BYTES")
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|b| *b >= 1.0)
            .map(|b| b as u64)
            .or_else(|| physical_memory().map(|m| m / 2))
            .unwrap_or(8 << 30)
    })
}

static SET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Sets the largest array, in bytes, for this process (0: back to the default).
pub fn set_limit(bytes: u64) {
    SET.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_os = "linux")]
fn physical_memory() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = s.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(target_os = "macos")]
fn physical_memory() -> Option<u64> {
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    String::from_utf8(out.stdout).ok()?.trim().parse().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn physical_memory() -> Option<u64> {
    None
}

/// "800 TB" and the like.
pub fn human(bytes: f64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes >= 1e21 {
        return "more than 1000 EB".into();
    }
    let mut b = bytes;
    let mut u = 0;
    while b >= 1000.0 && u + 1 < units.len() {
        b /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{b:.0} {}", units[0])
    } else if b < 10.0 {
        format!("{b:.1} {}", units[u])
    } else {
        format!("{b:.0} {}", units[u])
    }
}

fn shape(dims: &[usize]) -> String {
    dims.iter().map(usize::to_string).collect::<Vec<_>>().join("×")
}

fn too_large(dims: &[usize], bytes: f64) -> Error {
    let what = if dims.len() == 1 { format!("{} elements", dims[0]) } else { shape(dims) };
    Error::msg(format!("an array of {what} needs {}, more than the {} allowed for one array", human(bytes), human(limit() as f64)))
        .hint("the limit is half this computer's memory (NUMERA_MAX_ARRAY_BYTES sets another); for files larger than memory see parquetread with \"RowFilter\" or scantable")
}

/// The number of elements of an array of these sizes holding `elem` bytes each, or an
/// error when it overflows or would not fit in memory.
pub fn numel_of(dims: &[usize], elem: usize) -> Result<usize> {
    let mut n: usize = 1;
    for &d in dims {
        match n.checked_mul(d) {
            Some(m) => n = m,
            None => {
                let bytes = dims.iter().map(|&d| d as f64).product::<f64>() * elem as f64;
                return Err(too_large(dims, bytes));
            }
        }
    }
    let bytes = n as f64 * elem as f64;
    if bytes > limit() as f64 {
        return Err(too_large(dims, bytes));
    }
    Ok(n)
}

/// The number of elements of a numeric array of these sizes (8 bytes each), checked.
pub fn numel(dims: &[usize]) -> Result<usize> {
    numel_of(dims, std::mem::size_of::<f64>())
}

/// The number of elements of a numeric array of these sizes, for constructors that cannot
/// return an error ([`Matrix::filled`](crate::matrix::Matrix::filled)): a size too large
/// panics with the same message, which the interpreter turns into an error (see
/// [`guard`]), instead of the process aborting when the allocation fails.
pub fn numel_or_panic(dims: &[usize]) -> usize {
    numel_of_or_panic(dims, std::mem::size_of::<f64>())
}

/// [`numel_or_panic`] for elements of `elem` bytes (complex numbers: 16).
pub fn numel_of_or_panic(dims: &[usize], elem: usize) -> usize {
    match numel_of(dims, elem) {
        Ok(n) => n,
        Err(e) => std::panic::panic_any(Unwound(e)),
    }
}

/// A panic payload carrying an ordinary error ([`numel_or_panic`]).
struct Unwound(Error);

thread_local! {
    /// Builtin calls running on this thread under [`guard`]: their panics are reported as
    /// errors, so the panic hook stays quiet.
    static GUARDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs a builtin, turning a panic inside it into an error: a bug in one builtin, or an
/// array too large for [`Matrix::filled`](crate::matrix::Matrix::filled), ends that
/// command with a message and keeps the session (the CLI, the MCP server) running.
pub fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if GUARDED.with(|g| g.get()) == 0 {
                previous(info);
            }
        }));
    });
    GUARDED.with(|g| g.set(g.get() + 1));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    GUARDED.with(|g| g.set(g.get() - 1));
    r.unwrap_or_else(|p| {
        if let Some(Unwound(e)) = p.downcast_ref::<Unwound>() {
            return Err(e.clone());
        }
        let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        Err(Error::msg(format!("internal error ({what})")).hint("this is a bug in Numera; please report it with the code that caused it"))
    })
}

/// A vector of `n` copies of `v`, or an error instead of an abort when memory runs out.
/// Large fills look at the Stop button between blocks.
pub fn filled<T: Clone>(n: usize, v: T) -> Result<Vec<T>> {
    let mut out = reserve(n)?;
    while out.len() < n {
        let k = (n - out.len()).min(BLOCK);
        out.extend(std::iter::repeat_n(v.clone(), k));
        if out.len() < n {
            crate::interrupt::check()?;
        }
    }
    Ok(out)
}

/// An empty vector with room for `n` elements, or an error instead of an abort.
pub fn reserve<T>(n: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| {
        let bytes = n as f64 * std::mem::size_of::<T>().max(1) as f64;
        Error::msg(format!("not enough memory for {} elements ({})", n, human(bytes))).hint("make the array smaller")
    })?;
    Ok(out)
}

/// The values `f(0), f(1), …, f(n - 1)`, checked as [`filled`].
pub fn generate<T>(n: usize, mut f: impl FnMut(usize) -> T) -> Result<Vec<T>> {
    let mut out = reserve(n)?;
    let mut i = 0;
    while i < n {
        let end = (i + BLOCK).min(n);
        out.extend((i..end).map(&mut f));
        i = end;
        if i < n {
            crate::interrupt::check()?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_and_limit() {
        assert!(numel(&[1 << 32, 1 << 32]).is_err());
        assert!(numel(&[usize::MAX, 2]).is_err());
        assert!(numel(&[10_000_000, 10_000_000]).is_err());
        assert_eq!(numel(&[3, 4, 5]).unwrap(), 60);
        assert_eq!(numel(&[0, usize::MAX]).unwrap(), 0);
        assert_eq!(filled(5, 1.5).unwrap(), vec![1.5; 5]);
        assert_eq!(generate(4, |i| i * 2).unwrap(), vec![0, 2, 4, 6]);
        let e = numel(&[10_000_000, 10_000_000]).unwrap_err().to_string();
        assert!(e.contains("800 TB"), "{e}");
    }
}
