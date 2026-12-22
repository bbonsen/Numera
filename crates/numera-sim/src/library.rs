//! # Block libraries
//!
//! A *library block* is a masked subsystem: a small model with inports and outports, an
//! icon, and parameters that are set on each instance. A *library* is a set of them that
//! the editor shows as its own section of the palette. Libraries are plain JSON files, so
//! they can be shared by copying a folder (or one file) into a library folder.
//!
//! ## Files
//!
//! * **Library folder** `<id>/` — holds one `*.nblock` file per block and, optionally, a
//!   `library.json` manifest: `{ "format": 1, "name": "Mechanics", "description": "…",
//!   "author": "…", "version": "1.0", "locked": true }`. The folder name is the library's id.
//! * **Single-file library** `<id>.nlib` — the manifest with the block definitions inside:
//!   `{ "format": 1, "name": "…", "blocks": [ <block>, … ] }`. Handy to mail around.
//! * A **locked** library (`"locked": true` in its manifest) is read-only: its blocks can be
//!   used and opened, but Numera does not save into it ([`save_block`], [`write_document`]).
//!   Use it for libraries shared by a team, which change only through their owner.
//!
//! A **block file** (`<name>.nblock`) is a model document — it opens, simulates and saves in
//! the editor like any model — with a `mask` that turns it into a block:
//!
//! ```json
//! {
//!   "format": 1,
//!   "name": "msd",
//!   "mask": {
//!     "title": "Mass-spring-damper",
//!     "description": "m·x'' + c·x' + k·x = F",
//!     "icon": "MSD",
//!     "image": "M2 12h4l2-6 3 12 3-12 3 12 2-6h3",
//!     "version": 3,
//!     "changes": [ { "version": 2, "note": "damping c added" },
//!                  { "version": 3, "note": "k in N/m, was N/mm" } ],
//!     "params": [
//!       { "name": "m", "label": "mass", "unit": "kg", "default": 1, "min": 0 },
//!       { "name": "k", "label": "stiffness", "unit": "N/m", "default": 4, "min": 0 },
//!       { "name": "n", "type": "integer", "default": 2, "min": 1, "max": 8 },
//!       { "name": "damped", "type": "boolean", "default": 1 },
//!       { "name": "law", "type": "choice", "default": 1,
//!         "options": [ { "value": 1, "label": "linear" }, { "value": 2, "label": "cubic" } ] },
//!       { "name": "x0", "default": "[0 0]" }
//!     ]
//!   },
//!   "init": "wn = sqrt(k/m);",
//!   "dt": 0.01, "t_end": 10,
//!   "blocks": [ … inport / outport blocks and the rest … ],
//!   "connections": [ … ]
//! }
//! ```
//!
//! * `name` is the block's id in its library (the file name without `.nblock` by default).
//! * `mask.icon` is a short text drawn in the block; `mask.image`, optional, is SVG path
//!   data in a 24×24 box (path data only, so a shared library cannot run script in the editor).
//! * `mask.params` are the instance parameters, in order. A `default` is a number, a
//!   vector, a matrix or an expression of the parameters before it. Optional, for the
//!   parameter dialog and for checks when a model is prepared: `type` (`number`, the default;
//!   `integer`; `boolean`, 0 or 1; `choice`, one of `options`, each a number or
//!   `{ "value", "label" }`), `min` and `max` (for every element), and `unit` (shown only).
//! * `mask.version` (a whole number, default 1) and `mask.changes` (`{ version, note }`) tell
//!   the users of a block what changed: an instance records the version it was made with, and
//!   opening a model whose instances are older lists the notes since then ([`link`]).
//! * `init`, optional, runs after the parameters are set (like a mask initialization) and
//!   can define derived values.
//! * The inner blocks' numeric parameters are expressions of the mask parameters and the
//!   `init` variables only: a block runs in a workspace of its own, which keeps it
//!   self-contained. Nested library blocks pass values on through their own parameters.
//! * `dt`, `t_end` and the inports' `value` are only used when the block file is simulated
//!   on its own (its parameters then take their defaults).
//!
//! ## Instances
//!
//! ```json
//! { "id": "plant", "type": "library_block", "library": "mechanics", "block": "msd",
//!   "params": { "m": 2, "k": "k_spring" }, "copy": { …the block definition… } }
//! ```
//!
//! An instance *links* to `library`/`block` and also embeds a `copy` of the definition. The
//! instance's parameters are expressions in the model's workspace (like any parameter);
//! parameters left out take their defaults. `"version"` is the version of the block the
//! instance was made with (or last reviewed against).
//!
//! An instance with `"linked": false` has its link **broken**: its `copy` is its own, is never
//! refreshed from the library, and can be edited in the model (the editor opens it like a
//! subsystem). Removing `linked` (the editor's *Restore link*) takes the library's
//! definition again.
//!
//! * When the library is found, its definition is used and replaces the copy (the copy is
//!   refreshed whenever the model is opened, checked or simulated).
//! * When it is missing, the model still opens, simulates and generates code from the copy,
//!   with a warning; only an instance with neither library nor copy is an error.
//!
//! When a model is prepared ([`crate::prepare_model`]) each instance becomes a subsystem of
//! the expanded definition, so the simulator, linearization and C/firmware code generation
//! treat it like any subsystem (inner ids are `<instance>__<block>`).
//!
//! ## Where libraries are found
//!
//! In order, the first library with an id wins:
//! 1. `blocks/` next to the model file (libraries shipped with a project);
//! 2. the user library folder (Settings ▸ Block libraries; default `$NUMERA_HOME/blocks`, else
//!    `~/Numera/blocks`, next to the user's function libraries);
//! 3. the extra folders added in the settings;
//! 4. the folders in the `NUMERA_BLOCKS_PATH` environment variable.
//!
//! In each folder, the folder itself is a library when it holds a `library.json`; otherwise
//! every subfolder with a `library.json` or `*.nblock` files and every `*.nlib` file is one.
//! The settings are kept in `libraries.json` in Numera's configuration folder.

use serde_json::{json, Map, Value as Json};
use std::path::{Path, PathBuf};

/// Extension of a block file (a model document with a `mask`).
pub const BLOCK_EXT: &str = "nblock";
/// Extension of a single-file library.
pub const LIBRARY_EXT: &str = "nlib";
/// The manifest of a library folder.
pub const MANIFEST: &str = "library.json";
/// The folder next to a model that holds the model's own libraries.
pub const PROJECT_FOLDER: &str = "blocks";
/// The `type` of an instance of a library block.
pub const INSTANCE_TYPE: &str = "library_block";
/// The version of the file format written.
pub const FORMAT: u64 = 1;
/// How deep library blocks may nest in each other.
const MAX_DEPTH: usize = 16;

/// A block of a library.
#[derive(Clone, Debug)]
pub struct LibBlock {
    pub name: String,
    /// The document to open to edit the block: the block file, or `<file>.nlib#<name>`.
    pub path: String,
    /// The block definition (a model document with a `mask`).
    pub def: Json,
}

/// A library: a folder of block files or a single `.nlib` file.
#[derive(Clone, Debug)]
pub struct Library {
    /// The folder name or the file name without its extension; instances refer to it.
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub single_file: bool,
    pub manifest: Json,
    /// Read-only: `"locked": true` in the manifest.
    pub locked: bool,
    pub blocks: Vec<LibBlock>,
}

/// The libraries found in a list of folders.
#[derive(Clone, Debug, Default)]
pub struct Libraries {
    pub folders: Vec<PathBuf>,
    pub libs: Vec<Library>,
    /// Files that could not be read, and libraries hidden by one of the same id.
    pub errors: Vec<String>,
}

impl Libraries {
    /// Look for libraries in `folders` (missing folders are skipped).
    pub fn discover(folders: &[PathBuf]) -> Libraries {
        let mut out = Libraries { folders: folders.to_vec(), ..Default::default() };
        for f in folders {
            for lib in scan_folder(f, &mut out.errors) {
                if let Some(first) = out.libs.iter().find(|l| l.id == lib.id) {
                    out.errors.push(format!("library `{}` in {} is hidden by the one in {}", lib.id, lib.path.display(), first.path.display()));
                } else {
                    out.libs.push(lib);
                }
            }
        }
        out
    }

    /// The libraries a model in folder `base` can use.
    pub fn for_model(base: Option<&Path>) -> Libraries {
        Libraries::discover(&search_folders(base))
    }

    pub fn get(&self, id: &str) -> Option<&Library> {
        self.libs.iter().find(|l| l.id == id)
    }

    pub fn find(&self, library: &str, block: &str) -> Option<&LibBlock> {
        self.get(library)?.blocks.iter().find(|b| b.name == block)
    }

    /// The editor's view: every library with its blocks (definitions included).
    pub fn to_json(&self) -> Json {
        json!({
            "folders": self.folders.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>(),
            "errors": self.errors,
            "libraries": self.libs.iter().map(|l| json!({
                "id": l.id,
                "name": l.name,
                "description": l.description,
                "path": l.path.to_string_lossy(),
                "single_file": l.single_file,
                "locked": l.locked,
                "blocks": l.blocks.iter().map(|b| json!({
                    "name": b.name,
                    "path": b.path,
                    "title": mask_str(&b.def, "title").unwrap_or(&b.name),
                    "description": mask_str(&b.def, "description").unwrap_or(""),
                    "version": block_version(&b.def),
                    "definition": b.def,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

fn mask_str<'a>(def: &'a Json, key: &str) -> Option<&'a str> {
    def.get("mask")?.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Is `path` a block file or a block of a single-file library (`x.nlib#name`)?
pub fn is_block_path(path: &str) -> bool {
    let (file, frag) = split_fragment(path);
    has_ext(Path::new(file), BLOCK_EXT) || (frag.is_some() && has_ext(Path::new(file), LIBRARY_EXT))
}

fn split_fragment(path: &str) -> (&str, Option<&str>) {
    match path.rsplit_once('#') {
        Some((f, n)) if has_ext(Path::new(f), LIBRARY_EXT) => (f, Some(n)),
        _ => (path, None),
    }
}

fn read_json(p: &Path) -> Result<Json, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: invalid JSON: {e}", p.display()))
}

fn write_json(p: &Path, v: &Json) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n";
    std::fs::write(p, text).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn scan_folder(dir: &Path, errors: &mut Vec<String>) -> Vec<Library> {
    if !dir.is_dir() {
        return Vec::new();
    }
    if dir.join(MANIFEST).is_file() {
        return read_folder_library(dir, errors).into_iter().collect();
    }
    let mut out = Vec::new();
    for p in sorted_entries(dir) {
        if p.is_dir() {
            let has_blocks = p.join(MANIFEST).is_file() || sorted_entries(&p).iter().any(|f| has_ext(f, BLOCK_EXT));
            if has_blocks {
                out.extend(read_folder_library(&p, errors));
            }
        } else if has_ext(&p, LIBRARY_EXT) {
            match read_file_library(&p) {
                Ok(l) => out.push(l),
                Err(e) => errors.push(e),
            }
        }
    }
    out
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn manifest_fields(id: &str, m: &Json) -> (String, String) {
    let name = m.get("name").and_then(Json::as_str).filter(|s| !s.is_empty()).unwrap_or(id).to_string();
    let description = m.get("description").and_then(Json::as_str).unwrap_or("").to_string();
    (name, description)
}

fn read_folder_library(dir: &Path, errors: &mut Vec<String>) -> Option<Library> {
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let manifest = match dir.join(MANIFEST) {
        m if m.is_file() => match read_json(&m) {
            Ok(v) => v,
            Err(e) => {
                errors.push(e);
                json!({})
            }
        },
        _ => json!({}),
    };
    let (name, description) = manifest_fields(&id, &manifest);
    let mut blocks = Vec::new();
    for p in sorted_entries(dir) {
        if !has_ext(&p, BLOCK_EXT) {
            continue;
        }
        let def = match read_json(&p).and_then(|d| normalize(d, &stem(&p))) {
            Ok(d) => d,
            Err(e) => {
                errors.push(format!("{}: {e}", p.display()));
                continue;
            }
        };
        let name = def["name"].as_str().unwrap_or_default().to_string();
        blocks.push(LibBlock { name, path: p.to_string_lossy().into_owned(), def });
    }
    let locked = is_locked_manifest(&manifest);
    Some(Library { id, name, description, path: dir.to_path_buf(), single_file: false, manifest, locked, blocks })
}

fn read_file_library(p: &Path) -> Result<Library, String> {
    let v = read_json(p)?;
    let id = stem(p);
    let (name, description) = manifest_fields(&id, &v);
    let mut blocks = Vec::new();
    for (k, d) in v.get("blocks").and_then(Json::as_array).into_iter().flatten().enumerate() {
        let def = normalize(d.clone(), &format!("block{}", k + 1)).map_err(|e| format!("{}: block {}: {e}", p.display(), k + 1))?;
        let name = def["name"].as_str().unwrap_or_default().to_string();
        blocks.push(LibBlock { path: format!("{}#{name}", p.display()), name, def });
    }
    let mut manifest = v;
    if let Some(o) = manifest.as_object_mut() {
        o.remove("blocks");
    }
    let locked = is_locked_manifest(&manifest);
    Ok(Library { id, name, description, path: p.to_path_buf(), single_file: true, manifest, locked, blocks })
}

/// Check a block definition and fill in its defaults (`name`, `mask`, `t_end`).
pub fn normalize(mut def: Json, default_name: &str) -> Result<Json, String> {
    let o = def.as_object_mut().ok_or("a block definition is a JSON object")?;
    if !o.get("blocks").is_some_and(Json::is_array) {
        return Err("a block definition needs a `blocks` list".into());
    }
    o.entry("connections").or_insert_with(|| json!([]));
    let name = o.get("name").and_then(Json::as_str).filter(|s| !s.is_empty()).unwrap_or(default_name).to_string();
    if !is_ident(&name) {
        return Err(format!("`{name}` is not a valid block name (letters, digits and _)"));
    }
    o.insert("name".into(), json!(name));
    o.entry("t_end").or_insert(json!(10.0));
    let mask = o.entry("mask").or_insert_with(|| json!({}));
    let mask = mask.as_object_mut().ok_or("`mask` is an object")?;
    match mask.get("version") {
        None => {}
        Some(v) if v.as_u64().is_some_and(|n| n >= 1) => {}
        Some(v) => return Err(format!("`mask.version` is a whole number from 1, not {v}")),
    }
    for c in mask.get("changes").map(|c| c.as_array().ok_or("`mask.changes` is a list")).transpose()?.into_iter().flatten() {
        if !c.get("version").and_then(Json::as_u64).is_some_and(|n| n >= 1) || !c.get("note").is_some_and(Json::is_string) {
            return Err(format!("every entry of `mask.changes` is {{ \"version\": <number>, \"note\": \"…\" }}, not {c}"));
        }
    }
    let params = mask.entry("params").or_insert_with(|| json!([]));
    let params = params.as_array().ok_or("`mask.params` is a list")?;
    let mut seen = Vec::new();
    for p in params {
        let n = p.get("name").and_then(Json::as_str).ok_or("every mask parameter needs a `name`")?;
        if !is_ident(n) {
            return Err(format!("`{n}` is not a valid parameter name"));
        }
        if seen.contains(&n) {
            return Err(format!("parameter `{n}` appears twice"));
        }
        seen.push(n);
        let spec = ParamSpec::from_json(p).map_err(|e| format!("parameter `{n}`: {e}"))?;
        // a default written as a number must itself be allowed
        if let Some(v) = p.get("default").filter(|d| !d.is_string()) {
            let v = json_value(v).map_err(|e| format!("parameter `{n}`: default: {e}"))?;
            spec.check(&v).map_err(|e| format!("parameter `{n}`: the default {e}"))?;
        }
    }
    Ok(def)
}

/// The version of a block definition (`mask.version`, default 1).
pub fn block_version(def: &Json) -> u64 {
    def.get("mask").and_then(|m| m.get("version")).and_then(Json::as_u64).unwrap_or(1)
}

/// The change notes of a definition after version `since`, oldest first.
pub fn changes_since(def: &Json, since: u64) -> Vec<(u64, String)> {
    let mut v: Vec<(u64, String)> = def
        .get("mask")
        .and_then(|m| m.get("changes"))
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c.get("version")?.as_u64()?, c.get("note")?.as_str()?.to_string())))
        .filter(|(n, _)| *n > since)
        .collect();
    v.sort_by_key(|(n, _)| *n);
    v
}

/// What values a mask parameter accepts.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamKind {
    Number,
    Integer,
    Boolean,
    /// One of these values (each with a label for the dialog).
    Choice(Vec<(f64, String)>),
}

/// A mask parameter as the dialog shows it and as a prepared model checks it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: String,
    pub kind: ParamKind,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl ParamSpec {
    /// Read `type`, `options`, `min` and `max` of a parameter (see the module docs).
    pub fn from_json(p: &Json) -> Result<ParamSpec, String> {
        let name = p.get("name").and_then(Json::as_str).unwrap_or("").to_string();
        let num = |k: &str| -> Result<Option<f64>, String> {
            match p.get(k) {
                None | Some(Json::Null) => Ok(None),
                Some(v) => v.as_f64().filter(|x| !x.is_nan()).map(Some).ok_or_else(|| format!("`{k}` is a number, not {v}")),
            }
        };
        let (min, max) = (num("min")?, num("max")?);
        if let (Some(a), Some(b)) = (min, max) {
            if a > b {
                return Err(format!("`min` {a} is above `max` {b}"));
            }
        }
        let kind = match p.get("type").and_then(Json::as_str) {
            None | Some("number") if p.get("options").is_none() => ParamKind::Number,
            Some("integer") => ParamKind::Integer,
            Some("boolean") => ParamKind::Boolean,
            None | Some("choice") => {
                let opts = p.get("options").and_then(Json::as_array).filter(|o| !o.is_empty()).ok_or("a choice needs a list of `options`")?;
                let mut out = Vec::new();
                for o in opts {
                    let (v, label) = match o {
                        Json::Number(n) => (n.as_f64(), n.to_string()),
                        Json::Object(m) => (m.get("value").and_then(Json::as_f64), m.get("label").and_then(Json::as_str).map(str::to_string).unwrap_or_default()),
                        _ => (None, String::new()),
                    };
                    let v = v.ok_or_else(|| format!("an option is a number or {{ \"value\": <number>, \"label\": \"…\" }}, not {o}"))?;
                    let label = if label.is_empty() { format!("{v}") } else { label };
                    out.push((v, label));
                }
                ParamKind::Choice(out)
            }
            Some(t) => return Err(format!("unknown type `{t}` (number, integer, boolean or choice)")),
        };
        Ok(ParamSpec { name, kind, min, max })
    }

    /// Is `v` allowed? The error reads after the parameter's name: "must be …, not …".
    pub fn check(&self, v: &numera_core::Value) -> Result<(), String> {
        let numera_core::Value::Num(m) = v else { return Ok(()) };
        let show = |x: f64| format!("{x}");
        let list = |m: &numera_core::Matrix| if m.numel() == 1 { show(m.data[0]) } else { format!("[{}]", m.data.iter().map(|&x| show(x)).collect::<Vec<_>>().join(" ")) };
        match &self.kind {
            ParamKind::Number => {}
            ParamKind::Integer => {
                if let Some(x) = m.data.iter().find(|x| x.fract() != 0.0 || !x.is_finite()) {
                    return Err(format!("must be a whole number, not {}", show(*x)));
                }
            }
            ParamKind::Boolean => {
                if m.numel() != 1 || !(m.data[0] == 0.0 || m.data[0] == 1.0) {
                    return Err(format!("must be 0 (off) or 1 (on), not {}", list(m)));
                }
            }
            ParamKind::Choice(opts) => {
                if m.numel() != 1 || !opts.iter().any(|(o, _)| *o == m.data[0]) {
                    let names: Vec<String> = opts.iter().map(|(o, l)| if *l == show(*o) { l.clone() } else { format!("{} ({l})", show(*o)) }).collect();
                    return Err(format!("must be one of {}, not {}", names.join(", "), list(m)));
                }
            }
        }
        if let Some(lo) = self.min {
            if let Some(x) = m.data.iter().find(|&&x| x.is_nan() || x < lo) {
                return Err(format!("must be at least {}, not {}", show(lo), show(*x)));
            }
        }
        if let Some(hi) = self.max {
            if let Some(x) = m.data.iter().find(|&&x| x.is_nan() || x > hi) {
                return Err(format!("must be at most {}, not {}", show(hi), show(*x)));
            }
        }
        Ok(())
    }
}

/// The parameter specifications of a definition, in order.
pub fn param_specs(def: &Json) -> Vec<ParamSpec> {
    def.get("mask").and_then(|m| m.get("params")).and_then(Json::as_array).into_iter().flatten().filter_map(|p| ParamSpec::from_json(p).ok()).collect()
}

/// A library id is a folder name: letters, digits, `_`, `-`, `.` and spaces, not starting with a dot or a space.
pub fn valid_library_id(s: &str) -> bool {
    s.starts_with(|c: char| c.is_alphanumeric() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ')) && !s.ends_with([' ', '.'])
}

fn is_locked_manifest(m: &Json) -> bool {
    m.get("locked").and_then(Json::as_bool).unwrap_or(false)
}

/// Is `path` (a block file, `<file>.nlib#<block>`, or a library file or folder) in a locked
/// library?
pub fn is_locked(path: &str) -> bool {
    let (file, frag) = split_fragment(path);
    let p = Path::new(file);
    if frag.is_some() || has_ext(p, LIBRARY_EXT) {
        return read_json(p).is_ok_and(|v| is_locked_manifest(&v));
    }
    let dir = if p.is_dir() { Some(p) } else if has_ext(p, BLOCK_EXT) { p.parent() } else { None };
    dir.is_some_and(|d| read_json(&d.join(MANIFEST)).is_ok_and(|v| is_locked_manifest(&v)))
}

fn refuse_locked(what: &str) -> String {
    format!("{what} is locked (read-only): save the block in another library, or remove \"locked\" from the library's manifest")
}

pub(crate) fn is_ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.contains("__")
}

// ------------------------------------------------------------ settings and folders

/// The library settings: the user library folder and extra folders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// `None`: the default, [`default_user_folder`].
    pub user_folder: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
}

/// Numera's configuration folder: `NUMERA_CONFIG_DIR`, or the platform's usual place
/// (the same rule as the kernel's settings).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("NUMERA_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    let home = home_dir();
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support/Numera"));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Numera"));
    }
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(x) if !x.is_empty() => Some(PathBuf::from(x).join("numera")),
        _ => home.map(|h| h.join(".config/numera")),
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `blocks` in the user's Numera folder: `$NUMERA_HOME/blocks`, else `~/Numera/blocks`, next to
/// the user's function libraries (`lib`) and packages. The same rule as
/// `numera_core::locations::blocks_dir()`; use that once both are on one branch.
pub fn default_user_folder() -> Option<PathBuf> {
    // next to the user's function library (`numera_core::locations`)
    Some(numera_core::locations::blocks_dir())
}

fn settings_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("libraries.json"))
}

pub fn load_settings() -> Settings {
    let Some(v) = settings_path().and_then(|p| read_json(&p).ok()) else { return Settings::default() };
    let path = |x: &Json| x.as_str().filter(|s| !s.trim().is_empty()).map(PathBuf::from);
    Settings {
        user_folder: v.get("user_folder").and_then(path),
        folders: v.get("folders").and_then(Json::as_array).into_iter().flatten().filter_map(path).collect(),
    }
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    let p = settings_path().ok_or("cannot find the user's configuration folder")?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }
    write_json(&p, &json!({
        "user_folder": s.user_folder.as_ref().map(|f| f.to_string_lossy()),
        "folders": s.folders.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>(),
    }))
}

/// The user library folder in use.
pub fn user_folder() -> Option<PathBuf> {
    load_settings().user_folder.or_else(default_user_folder)
}

/// The folders searched for the libraries of a model in folder `base`, in order.
pub fn search_folders(base: Option<&Path>) -> Vec<PathBuf> {
    let s = load_settings();
    let mut v: Vec<PathBuf> = Vec::new();
    v.extend(base.filter(|b| !b.as_os_str().is_empty()).map(|b| b.join(PROJECT_FOLDER)));
    v.extend(s.user_folder.or_else(default_user_folder));
    v.extend(s.folders);
    if let Some(p) = std::env::var_os("NUMERA_BLOCKS_PATH") {
        v.extend(std::env::split_paths(&p).filter(|p| !p.as_os_str().is_empty()));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for f in v {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

// ------------------------------------------------------------ linking instances

/// Does the model (JSON) hold a library block anywhere?
pub fn uses_libraries(model: &Json) -> bool {
    model.get("blocks").and_then(Json::as_array).is_some_and(|bs| {
        bs.iter().any(|b| b.get("type").and_then(Json::as_str) == Some(INSTANCE_TYPE) || uses_libraries(b))
    })
}

/// Refresh the `copy` of every library block in `model` from `libs`, nested ones included.
/// Returns one warning per instance whose library or block was not found.
pub fn link(model: &mut Json, libs: &Libraries) -> Vec<String> {
    let mut warnings = Vec::new();
    link_blocks(model, libs, "", 0, &mut warnings);
    warnings
}

fn link_blocks(v: &mut Json, libs: &Libraries, path: &str, depth: usize, warnings: &mut Vec<String>) {
    let Some(blocks) = v.get_mut("blocks").and_then(Json::as_array_mut) else { return };
    for b in blocks {
        let id = format!("{path}{}", b.get("id").and_then(Json::as_str).unwrap_or("?"));
        if b.get("type").and_then(Json::as_str) != Some(INSTANCE_TYPE) {
            link_blocks(b, libs, &format!("{id}/"), depth, warnings);
            continue;
        }
        if depth >= MAX_DEPTH {
            warnings.push(format!("{id}: library blocks nest more than {MAX_DEPTH} deep (does a block contain itself?)"));
            if let Some(o) = b.as_object_mut() {
                o.remove("copy");
            }
            continue;
        }
        let lib = b.get("library").and_then(Json::as_str).unwrap_or("").to_string();
        let name = b.get("block").and_then(Json::as_str).unwrap_or("").to_string();
        let broken = b.get("linked").and_then(Json::as_bool) == Some(false);
        match libs.find(&lib, &name) {
            _ if broken => {
                // its own copy, edited in the model
                if !b.get("copy").is_some_and(Json::is_object) {
                    warnings.push(format!("{id}: the link to {lib}/{name} is broken and the model holds no copy of the block"));
                }
            }
            Some(found) => {
                let now = block_version(&found.def);
                match b.get("version").and_then(Json::as_u64) {
                    Some(had) if had < now => {
                        let notes: Vec<String> = changes_since(&found.def, had).into_iter().map(|(n, note)| format!("version {n}: {note}")).collect();
                        warnings.push(format!(
                            "{id}: {lib}/{name} is now version {now} (this instance was made with version {had}){}",
                            if notes.is_empty() { String::new() } else { format!(". {}", notes.join("; ")) }
                        ));
                    }
                    Some(had) if had > now => warnings.push(format!("{id}: this instance was made with version {had} of {lib}/{name}, but the library holds version {now}")),
                    _ => {}
                }
                b["copy"] = found.def.clone();
            }
            None => {
                let why = if libs.get(&lib).is_some() { format!("library `{lib}` has no block `{name}`") } else { format!("library `{lib}` was not found") };
                if b.get("copy").is_some_and(Json::is_object) {
                    warnings.push(format!("{id}: {why}; using the copy saved in the model"));
                } else {
                    warnings.push(format!("{id}: {why}, and the model holds no copy of {lib}/{name}: add the library (Settings ▸ Block libraries) to use this block"));
                }
            }
        }
        if let Some(copy) = b.get_mut("copy") {
            link_blocks(copy, libs, &format!("{id}/"), depth + 1, warnings);
        }
    }
}

/// A new instance of `def` from library `library`, with default parameters.
pub fn instance(id: &str, library: &str, def: &Json) -> Json {
    json!({
        "id": id,
        "type": INSTANCE_TYPE,
        "library": library,
        "block": def.get("name").and_then(Json::as_str).unwrap_or(""),
        "version": block_version(def),
        "params": {},
        "copy": def,
    })
}

/// The mask parameters of a definition: `(name, default)`.
pub fn mask_params(def: &Json) -> Vec<(String, Json)> {
    def.get("mask")
        .and_then(|m| m.get("params"))
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p.get("name")?.as_str()?.to_string(), p.get("default").cloned().unwrap_or(json!(0)))))
        .collect()
}

// ------------------------------------------------------------ documents

/// Read a model document: a model or block file, or `<file>.nlib#<block>`.
pub fn read_document(path: &str) -> Result<Json, String> {
    match split_fragment(path) {
        (file, Some(name)) => {
            let lib = read_file_library(Path::new(file))?;
            lib.blocks.into_iter().find(|b| b.name == name).map(|b| b.def).ok_or_else(|| format!("{file} has no block `{name}`"))
        }
        // a block file gets the defaults a library gives it (`t_end`, `connections`, …)
        (file, None) if has_ext(Path::new(file), BLOCK_EXT) => normalize(read_json(Path::new(file))?, &stem(Path::new(file))),
        (file, None) => read_json(Path::new(file)),
    }
}

/// Write a model document; for `<file>.nlib#<block>`, replace (or add) that block.
pub fn write_document(path: &str, doc: &Json) -> Result<(), String> {
    match split_fragment(path) {
        (file, Some(name)) => {
            if is_locked(file) {
                return Err(refuse_locked(&format!("library {}", stem(Path::new(file)))));
            }
            // the name after `#` is the block's name
            let mut doc = doc.clone();
            doc["name"] = json!(name);
            let def = normalize(doc, name)?;
            let p = Path::new(file);
            let mut lib = if p.exists() { read_json(p)? } else { json!({ "format": FORMAT, "name": stem(p), "blocks": [] }) };
            let blocks = lib.get_mut("blocks").and_then(Json::as_array_mut).ok_or_else(|| format!("{file} has no `blocks` list"))?;
            match blocks.iter_mut().find(|b| b.get("name").and_then(Json::as_str) == Some(name)) {
                Some(b) => *b = def,
                None => blocks.push(def),
            }
            write_json(p, &lib)
        }
        (file, None) => {
            if has_ext(Path::new(file), BLOCK_EXT) && is_locked(file) {
                let lib = Path::new(file).parent().map(stem).unwrap_or_default();
                return Err(refuse_locked(&format!("library {lib}")));
            }
            // models (not block definitions) say which version of the format they are in
            let mut doc = doc.clone();
            if let Some(obj) = doc.as_object_mut().filter(|o| !o.contains_key("mask")) {
                obj.insert("format_version".into(), json!(crate::FORMAT_VERSION));
            }
            write_json(Path::new(file), &doc)
        }
    }
}

/// Save `def` as a block of library `library`: into that library when it exists in `libs`,
/// else into a new library folder in `user_folder`. Returns the document path written.
pub fn save_block(library: &str, def: &Json, libs: &Libraries, user_folder: &Path) -> Result<String, String> {
    if !valid_library_id(library) {
        return Err(format!("`{library}` is not a valid library name: use letters, digits, spaces, - and _"));
    }
    let mut def = normalize(def.clone(), "block")?;
    def["format"] = json!(FORMAT);
    let name = def["name"].as_str().unwrap_or_default().to_string();
    if let Some(lib) = libs.get(library) {
        if lib.locked {
            return Err(refuse_locked(&format!("library `{library}`")));
        }
        if lib.single_file {
            let path = format!("{}#{name}", lib.path.display());
            write_document(&path, &def)?;
            return Ok(path);
        }
        let p = lib.path.join(format!("{name}.{BLOCK_EXT}"));
        write_json(&p, &def)?;
        return Ok(p.to_string_lossy().into_owned());
    }
    let dir = user_folder.join(library);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    if !dir.join(MANIFEST).exists() {
        write_json(&dir.join(MANIFEST), &json!({ "format": FORMAT, "name": library, "description": "" }))?;
    }
    let p = dir.join(format!("{name}.{BLOCK_EXT}"));
    write_json(&p, &def)?;
    Ok(p.to_string_lossy().into_owned())
}

/// A JSON parameter value (number, vector or matrix) as a Numera value.
pub(crate) fn json_value(v: &Json) -> Result<numera_core::Value, String> {
    use numera_core::{Matrix, Value};
    let num = |x: &Json| x.as_f64().ok_or_else(|| format!("`{x}` is not a number"));
    Ok(Value::Num(match v {
        Json::Number(_) => Matrix::scalar(num(v)?),
        Json::Bool(b) => Matrix::scalar(f64::from(u8::from(*b))),
        Json::Array(items) if items.iter().all(Json::is_array) && !items.is_empty() => {
            let rows = items.iter().map(|r| r.as_array().unwrap().iter().map(num).collect::<Result<Vec<f64>, String>>()).collect::<Result<Vec<_>, _>>()?;
            if rows.iter().any(|r| r.len() != rows[0].len()) {
                return Err("the rows of the matrix differ in length".into());
            }
            Matrix::from_rows(&rows)
        }
        Json::Array(items) => Matrix::row_vec(items.iter().map(num).collect::<Result<_, _>>()?),
        _ => return Err(format!("`{v}` is not a number, vector or matrix")),
    }))
}

/// Keep only the instance fields the expanded subsystem needs.
pub(crate) fn expanded(inst: &Map<String, Json>, blocks: Vec<Json>, connections: Json, links: Option<Json>) -> Json {
    let mut o = Map::new();
    for k in ["id", "pos", "size", "rotation"] {
        if let Some(v) = inst.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
    o.insert("type".into(), json!("subsystem"));
    o.insert("blocks".into(), Json::Array(blocks));
    o.insert("connections".into(), connections);
    if let Some(l) = links {
        o.insert("links".into(), l);
    }
    Json::Object(o)
}
