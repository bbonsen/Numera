//! FMU exchange (FMI 2.0 and 3.0): models exported as Co-Simulation (and Model Exchange)
//! FMUs from their generated C, and FMUs used in models through the FMU block.
//!
//! An FMU is a zip of `modelDescription.xml` (read by [`desc`]), C sources and binaries per
//! platform. Unpacked FMUs are cached by file and modification time, so the block's ports,
//! compile checks and every run share one unpacking (and one build of the sources).

pub mod desc;
mod dl;
pub mod export;
pub mod import;

pub use desc::{Desc, Version};
pub use export::{export, ExportOptions, Exported};
pub use import::{Fmu, Instance};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

type Cache = Mutex<HashMap<PathBuf, (Option<SystemTime>, Arc<Fmu>)>>;

/// The FMU in `file`, unpacked (once per version of the file).
pub fn get(file: &Path) -> Result<Arc<Fmu>, String> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = file.canonicalize().map_err(|e| format!("cannot open the FMU `{}`: {e}", file.display()))?;
    let mtime = std::fs::metadata(&key).and_then(|m| m.modified()).ok();
    if let Some((t, f)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        if *t == mtime {
            return Ok(f.clone());
        }
    }
    let f = Arc::new(Fmu::open(&key)?);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (mtime, f.clone()));
    Ok(f)
}
