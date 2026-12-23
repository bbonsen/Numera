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
pub use import::{Fmu, Iface, Instance};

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

/// A new model that runs the FMU at `path` (for opening an `.fmu` file in the editor): the
/// FMU block, a constant at each input's start value and a scope on each output. The file is
/// named by its absolute path, as the model is not saved yet.
pub fn host_model(path: &Path) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let f = get(path)?;
    let file = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut blocks = vec![json!({ "id": "fmu", "type": "fmu", "file": file.to_string_lossy(), "pos": [400, 100 + 30 * f.inputs.len().max(f.outputs.len())] })];
    let mut wires = Vec::new();
    let id = |name: &str, taken: &[serde_json::Value]| {
        let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        let base = if base.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) { base } else { format!("v_{base}") };
        let mut n = base.clone();
        let mut k = 2;
        while taken.iter().any(|b| b["id"] == n.as_str()) {
            n = format!("{base}_{k}");
            k += 1;
        }
        n
    };
    let port = |k: usize, n: usize| if n > 1 { format!("fmu:{}", k + 1) } else { "fmu".to_string() };
    for (k, &i) in f.inputs.iter().enumerate() {
        let v = &f.desc.vars[i];
        let b = id(&v.name, &blocks);
        blocks.push(json!({ "id": b, "type": "constant", "value": v.start.unwrap_or(0.0), "pos": [150, 100 + 60 * k] }));
        wires.push(json!([b, port(k, f.inputs.len())]));
    }
    for (k, &i) in f.outputs.iter().enumerate() {
        let v = &f.desc.vars[i];
        let b = id(&v.name, &blocks);
        blocks.push(json!({ "id": b, "type": "scope", "pos": [650, 100 + 60 * k] }));
        wires.push(json!([port(k, f.outputs.len()), b]));
    }
    let t_end = f.desc.stop_time.filter(|t| *t > 0.0).unwrap_or(10.0);
    let dt = f.desc.step_size.unwrap_or(t_end / 1000.0);
    let name = if f.desc.model_name.is_empty() { path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { f.desc.model_name.clone() };
    // Model Exchange runs best with an adaptive solver; co-simulation with the FMU's step
    let solver = if f.model_exchange(None).unwrap_or(false) { "dopri45" } else { "rk4" };
    Ok(json!({ "name": name, "dt": dt, "t_end": t_end, "solver": solver, "blocks": blocks, "connections": wires }))
}
