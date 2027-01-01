//! # numera-sim
//!
//! Block-diagram models ([`Model`]) with subsystems, a simulator ([`simulate`]) with
//! fixed-step, adaptive and stiff solvers, zero-crossing events and multirate discrete
//! blocks, and a C99 code generator ([`generate_c`]) for model-based firmware design.

pub mod chart;
pub mod fit;
pub mod frest;
pub mod heat;
pub mod linearize;
pub mod codegen;
pub mod cond;
pub mod dae;
pub mod engine;
pub mod jacplan;
pub mod firmware;
pub mod fmu;
mod lang_ode;
pub mod library;
pub mod live;
pub mod model;
pub mod physical;
pub mod ode;
mod pde2d;
pub use pde2d::block_picture as pde2d_picture;
mod pdepe;
pub mod realtime;
pub mod record;
pub mod units;
pub mod script;
pub mod lookup;
pub mod rate;
pub mod timing;
pub mod sources;
pub mod truth_table;
pub mod state_table;

pub use codegen::{generate, generate_c, GeneratedCode};
pub use engine::{simulate, simulate_observed, Compiled, SimResult, SimStats, STOPPED};
pub use library::Libraries;
pub use realtime::{simulate_realtime, RealTime, RtStats};
pub use model::{flatten, Block, BlockKind, Model, Reset, Solver};

use numera_core::{Error, Interpreter, Matrix, Value};

/// A line plot of every recorded signal against time.
pub fn result_figure(title: &str, r: &SimResult) -> numera_core::plot::Figure {
    let names: Vec<&str> = r.groups.iter().flat_map(|(_, v)| v.iter().map(String::as_str)).collect();
    signals_figure(title, r, &names, None, 1)
}

/// A line plot of the named signals; `xlim` fixes the time axis and every `stride`-th point
/// is drawn (cheaper previews of long results).
pub fn signals_figure(title: &str, r: &SimResult, names: &[&str], xlim: Option<(f64, f64)>, stride: usize) -> numera_core::plot::Figure {
    use numera_core::plot::{Figure, PlotKind, Series};
    let stride = stride.max(1);
    let pick = |v: &[f64]| -> Vec<f64> {
        let mut out: Vec<f64> = v.iter().step_by(stride).copied().collect();
        // keep the last point so the trace reaches the current time
        if stride > 1 && !(v.len() - 1).is_multiple_of(stride) {
            out.extend(v.last());
        }
        out
    };
    Figure {
        title: Some(title.to_string()),
        xlabel: Some("time [s]".into()),
        grid: true,
        xlim,
        series: names
            .iter()
            .filter_map(|n| r.signals.get(*n).map(|v| (n, v)))
            .map(|(n, v)| Series { x: pick(&r.t), y: pick(v), label: Some(n.to_string()), kind: PlotKind::Line })
            .collect(),
        ..Default::default()
    }
}

/// The editor's plots of a result: one figure per scope (all elements of a vector signal
/// together) and one for all outports.
pub fn scope_figures(c: &Compiled, r: &SimResult, xlim: Option<(f64, f64)>, max_points: usize) -> Vec<numera_core::plot::Figure> {
    let stride = if max_points == 0 { 1 } else { r.t.len().div_ceil(max_points).max(1) };
    let mut figs = Vec::new();
    let mut outs: Vec<&str> = Vec::new();
    for (id, names) in &r.groups {
        let kind = c.model.blocks.iter().find(|b| &b.id == id).map(|b| &b.kind);
        if matches!(kind, Some(BlockKind::Display { .. } | BlockKind::Led { .. } | BlockKind::ToWorkspace { .. } | BlockKind::ToFile { .. })) {
            continue; // shown on the block itself, or saved
        }
        if matches!(kind, Some(BlockKind::XyScope)) {
            figs.push(xy_figure(id, r, names, stride));
            continue;
        }
        if matches!(kind, Some(BlockKind::Outport)) {
            outs.extend(names.iter().map(String::as_str));
        } else {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            figs.push(signals_figure(id, r, &names, xlim, stride));
        }
    }
    if !outs.is_empty() {
        figs.push(signals_figure("outports", r, &outs, xlim, stride));
    }
    figs
}

/// An XY scope's plot: each element of its y input against the same element of x.
fn xy_figure(id: &str, r: &SimResult, names: &[String], stride: usize) -> numera_core::plot::Figure {
    use numera_core::plot::{Figure, PlotKind, Series};
    let half = names.len() / 2;
    let pick = |n: &String| r.signals.get(n).map(|v| v.iter().step_by(stride.max(1)).copied().collect::<Vec<f64>>()).unwrap_or_default();
    Figure {
        title: Some(id.to_string()),
        xlabel: Some(names.first().cloned().unwrap_or_default()),
        ylabel: Some(names.get(half).cloned().unwrap_or_default()),
        grid: true,
        series: (0..half)
            .map(|k| Series { x: pick(&names[k]), y: pick(&names[half + k]), label: (half > 1).then(|| names[half + k].clone()), kind: PlotKind::Line })
            .collect(),
        ..Default::default()
    }
}

/// What the `to_workspace` and `to_file` blocks of `model` keep of a result `r`: each
/// `to_workspace` block's matrix [t, u1, u2, …] goes into `it` (when given), each `to_file`
/// block's CSV is written. Returns one line per block saying what was done.
pub fn save_logged(model: &Model, r: &SimResult, mut it: Option<&mut Interpreter>) -> Result<Vec<String>, String> {
    let flat = flatten(model)?;
    let mut done = Vec::new();
    for (id, names) in &r.groups {
        let Some(b) = flat.blocks.iter().find(|b| &b.id == id) else { continue };
        let cols: Vec<&Vec<f64>> = names.iter().filter_map(|n| r.signals.get(n)).collect();
        match &b.kind {
            BlockKind::ToWorkspace { name } => {
                let name = if name.is_empty() { id.as_str() } else { name.as_str() };
                if !(name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
                    return Err(format!("{id}: `{name}` is not a valid variable name"));
                }
                let Some(it) = it.as_deref_mut() else { continue };
                let prefix = format!("{id}.");
                if !names.is_empty() && names.iter().all(|n| n.starts_with(&prefix)) {
                    // a bus: a struct with the time and one field per element
                    let paths: Vec<&str> = names.iter().map(|n| &n[prefix.len()..]).collect();
                    let mut v = bus_struct(&paths, &cols);
                    v.insert(0, ("time".to_string(), Value::Num(Matrix::col_vec(r.t.clone()))));
                    it.set_var(name, numera_core::containers::struct_val(numera_core::containers::StructArray::scalar(v)));
                    done.push(format!("{name} (a struct with the bus elements) in the workspace"));
                    continue;
                }
                let mut m = Matrix::zeros(r.t.len(), 1 + cols.len());
                for (row, t) in r.t.iter().enumerate() {
                    m.set(row, 0, *t);
                    for (c, v) in cols.iter().enumerate() {
                        m.set(row, c + 1, v[row]);
                    }
                }
                it.set_var(name, Value::Num(m));
                done.push(format!("{name} ({}×{}) in the workspace", r.t.len(), 1 + cols.len()));
            }
            BlockKind::ToFile { file } => {
                let mut s = String::from("t");
                for n in names {
                    s.push(',');
                    s.push_str(n);
                }
                s.push('\n');
                for (row, t) in r.t.iter().enumerate() {
                    s.push_str(&t.to_string());
                    for v in &cols {
                        s.push(',');
                        s.push_str(&v[row].to_string());
                    }
                    s.push('\n');
                }
                std::fs::write(file, s).map_err(|e| format!("{id}: cannot write {file}: {e}"))?;
                done.push(format!("{file} written"));
            }
            _ => {}
        }
    }
    Ok(done)
}

/// The fields of a logged bus: element paths `a`, `b.c`, `v[2]` with their columns; a
/// vector element is a matrix with one column per element, a nested bus a struct.
fn bus_struct(paths: &[&str], cols: &[&Vec<f64>]) -> Vec<(String, Value)> {
    let mut fields: Vec<(String, Vec<usize>)> = Vec::new();
    for (k, p) in paths.iter().enumerate() {
        let head = p.split(['.', '[']).next().unwrap_or(p);
        match fields.iter_mut().find(|f| f.0 == head) {
            Some(f) => f.1.push(k),
            None => fields.push((head.to_string(), vec![k])),
        }
    }
    fields
        .into_iter()
        .map(|(head, ks)| {
            let rest: Vec<&str> = ks.iter().map(|&k| &paths[k][head.len()..]).collect();
            let value = if rest.iter().all(|r| r.starts_with('.')) {
                let sub: Vec<&str> = rest.iter().map(|r| &r[1..]).collect();
                let sub_cols: Vec<&Vec<f64>> = ks.iter().map(|&k| cols[k]).collect();
                numera_core::containers::struct_val(numera_core::containers::StructArray::scalar(bus_struct(&sub, &sub_cols)))
            } else {
                let n = cols.first().map_or(0, |c| c.len());
                let mut m = Matrix::zeros(n, ks.len());
                for (c, &k) in ks.iter().enumerate() {
                    for (row, &v) in cols[k].iter().enumerate().take(n) {
                        m.set(row, c, v);
                    }
                }
                Value::Num(m)
            };
            (head, value)
        })
        .collect()
}

/// The version of the model file format that this Numera writes (`"format_version"` in a
/// `.nsim` file). Files without one are version 1, the format of Numera 0.5.
pub const FORMAT_VERSION: u64 = 1;

/// Refuse a model saved by a newer Numera, and bring an older one up to date (version 1 is
/// the first, so there is nothing to migrate yet: this is where it would happen).
pub fn check_format_version(json: &serde_json::Value) -> Result<(), String> {
    match json.get("format_version") {
        None => Ok(()),
        Some(v) => match v.as_u64() {
            Some(n) if n <= FORMAT_VERSION => Ok(()),
            Some(n) => Err(format!(
                "this model was saved by a newer Numera (file format version {n}; this Numera reads versions up to {FORMAT_VERSION}): update Numera to open it"
            )),
            None => Err(format!("`format_version` must be a whole number, not {v}")),
        },
    }
}

/// Keys that the editor writes and the simulator does not read (`"grid": "ports"`: the
/// blocks are placed with their ports on the editor's grid; `dashboard`: its widgets).
const EDITOR_KEYS: &[&str] = &["notes", "format_version", "grid", "dashboard"];
/// The keys of a block definition (a model document with a `mask`) besides a model's.
const BLOCK_DOC_KEYS: &[&str] = &["mask", "format", "init"];

/// Warnings for the keys of a model and its blocks that Numera does not know (a misspelled
/// `"uper"` is otherwise ignored without a word): `block i: unknown key "uper"`. A key counts
/// as known when giving it a value of the wrong kind changes what the block reads.
pub fn unknown_keys(json: &serde_json::Value) -> Vec<String> {
    use serde_json::{json, Value as J};
    let probe = json!({ "\u{0}probe": true });
    let mut out = Vec::new();
    // the model's own keys
    if let Some(obj) = json.as_object() {
        let base = json!({ "name": "m", "t_end": 1, "blocks": [], "connections": [] });
        let outcome = |m: &J| serde_json::from_value::<Model>(m.clone()).map_err(|e| e.to_string());
        let plain = outcome(&base);
        let is_block = obj.get("mask").is_some_and(J::is_object);
        for k in obj.keys().filter(|k| !EDITOR_KEYS.contains(&k.as_str()) && base.get(k.as_str()).is_none() && !(is_block && BLOCK_DOC_KEYS.contains(&k.as_str()))) {
            let mut m = base.clone();
            m[k.as_str()] = probe.clone();
            if outcome(&m) == plain {
                out.push(format!("model: unknown key \"{k}\""));
            }
        }
    }
    fn blocks(list: &J, path: &str, probe: &J, out: &mut Vec<String>) {
        for b in list.as_array().into_iter().flatten() {
            let (Some(obj), Some(id), Some(ty)) = (b.as_object(), b.get("id").and_then(J::as_str), b.get("type").and_then(J::as_str)) else { continue };
            let at = format!("{path}{id}");
            if ty == library::INSTANCE_TYPE {
                instance(obj, &at, probe, out);
                continue;
            }
            if let Some(c) = physical::component_info(ty) {
                for k in obj.keys().filter(|k| !physical::BLOCK_KEYS.contains(&k.as_str()) && !EDITOR_KEYS.contains(&k.as_str())) {
                    if !c.params.iter().any(|p| &p.name == k && !p.constant) {
                        let names: Vec<&str> = c.params.iter().filter(|p| !p.constant).map(|p| p.name.as_str()).collect();
                        out.push(format!("block {at}: unknown key \"{k}\" (a {ty} has {})", if names.is_empty() { "no parameters".into() } else { format!("the parameters {}", names.join(", ")) }));
                    }
                }
                continue;
            }
            // a pde2d block's own keys are read by its rewrite; the others as a state_space's
            let (ty, own): (&str, &[&str]) = if ty == "pde2d" { ("state_space", &pde2d::KEYS) } else { (ty, &[]) };
            let base = serde_json::json!({ "id": id, "type": ty });
            let outcome = |m: &J| serde_json::from_value::<Block>(m.clone()).map_err(|e| e.to_string());
            let plain = outcome(&base);
            // a connection port's side is read by `flatten` and the editor, not by its kind
            let side = |k: &str| ty == "connection_port" && k == "side";
            for k in obj.keys().filter(|k| !matches!(k.as_str(), "id" | "type") && !EDITOR_KEYS.contains(&k.as_str()) && !side(k) && !own.contains(&k.as_str())) {
                let mut m = base.clone();
                m[k.as_str()] = probe.clone();
                if outcome(&m) == plain {
                    out.push(format!("block {at}: unknown key \"{k}\""));
                }
            }
            if let Some(inner) = b.get("blocks") {
                blocks(inner, &format!("{at}/"), probe, out);
            }
        }
    }
    /// A library block instance: its own keys, parameters the block has, and the blocks of
    /// its copy (the library's definition).
    fn instance(obj: &serde_json::Map<String, J>, at: &str, probe: &J, out: &mut Vec<String>) {
        const KEYS: &[&str] = &["id", "type", "pos", "size", "rotation", "library", "block", "params", "copy", "version", "linked"];
        for k in obj.keys().filter(|k| !KEYS.contains(&k.as_str()) && !EDITOR_KEYS.contains(&k.as_str())) {
            out.push(format!("block {at}: unknown key \"{k}\""));
        }
        let Some(copy) = obj.get("copy") else { return };
        let names: Vec<String> = library::mask_params(copy).into_iter().map(|(n, _)| n).collect();
        for k in obj.get("params").and_then(J::as_object).into_iter().flat_map(|p| p.keys()) {
            if !names.contains(k) {
                let lib = format!("{}/{}", obj.get("library").and_then(J::as_str).unwrap_or("?"), obj.get("block").and_then(J::as_str).unwrap_or("?"));
                out.push(format!("block {at}: {lib} has no parameter \"{k}\" ({})", if names.is_empty() { "it has none".into() } else { format!("its parameters: {}", names.join(", ")) }));
            }
        }
        if let Some(inner) = copy.get("blocks") {
            blocks(inner, &format!("{at}/"), probe, out);
        }
    }
    if let Some(list) = json.get("blocks") {
        blocks(list, "", &probe, &mut out);
    }
    out
}

/// Parse a model from JSON text. Parameters written as expressions (see [`prepare_model`])
/// are evaluated in a fresh interpreter.
pub fn parse_model(json: &str) -> Result<Model, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("invalid model: {e}"))?;
    prepare_model(&v, None, None)
}

/// Load a model from a file path, or parse it directly if the text looks like JSON.
/// Relative `from_file` paths are relative to the model file.
pub fn load_model(path_or_json: &str) -> Result<Model, String> {
    load_model_with(path_or_json, None)
}

/// [`load_model`], evaluating parameter expressions in the interpreter `it` (so they can
/// refer to its workspace variables).
pub fn load_model_with(path_or_json: &str, it: Option<&mut Interpreter>) -> Result<Model, String> {
    if path_or_json.trim_start().starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(path_or_json).map_err(|e| format!("invalid model: {e}"))?;
        return prepare_model(&v, it, None);
    }
    let text = std::fs::read_to_string(path_or_json).map_err(|e| format!("cannot read `{path_or_json}`: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("invalid model: {e}"))?;
    prepare_model(&v, it, std::path::Path::new(path_or_json).parent())
}

/// [`load_model_with`] with workspace variables set after the model's `init` code (one point
/// of a parameter sweep). The variables of `it` with those names are restored afterwards.
pub fn load_model_setting(path_or_json: &str, it: &mut Interpreter, vars: &[(String, f64)]) -> Result<Model, String> {
    let (v, base): (serde_json::Value, Option<std::path::PathBuf>) = if path_or_json.trim_start().starts_with('{') {
        (serde_json::from_str(path_or_json).map_err(|e| format!("invalid model: {e}"))?, None)
    } else {
        let text = std::fs::read_to_string(path_or_json).map_err(|e| format!("cannot read `{path_or_json}`: {e}"))?;
        (serde_json::from_str(&text).map_err(|e| format!("invalid model: {e}"))?, std::path::Path::new(path_or_json).parent().map(|p| p.to_path_buf()))
    };
    prepare_model_setting(&v, it, base.as_deref(), vars)
}

/// [`prepare_model`] with workspace variables set after the model's `init` code (one point
/// of a parameter sweep); `base` is the folder relative data files are in. The variables of
/// `it` with those names are restored afterwards.
pub fn prepare_model_setting(v: &serde_json::Value, it: &mut Interpreter, base: Option<&std::path::Path>, vars: &[(String, f64)]) -> Result<Model, String> {
    let mut v = v.clone();
    let mut assign = String::new();
    for (name, x) in vars {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(format!("`{name}` is not a variable name"));
        }
        assign.push_str(&format!("{name} = {x:?};\n"));
    }
    let init = v.get("init").and_then(|c| c.as_str()).unwrap_or("").to_string();
    if let Some(obj) = v.as_object_mut() {
        obj.insert("init".into(), serde_json::Value::String(format!("{init}\n{assign}")));
    }
    let saved: Vec<(String, Option<Value>)> = vars.iter().map(|(n, _)| (n.clone(), it.get_var(n).cloned())).collect();
    let r = prepare_model(&v, Some(&mut *it), base);
    for (n, old) in saved {
        match old {
            Some(val) => it.set_var(&n, val),
            None => it.clear_var(&n),
        }
    }
    r
}

/// Keys whose text values are names or code, not expressions.
const TEXT_KEYS: &[&str] = &[
    "id", "type", "name", "solver", "init", "signs", "interp", "extrap", "op", "function", "reset", "file", "code", "initial", "pin", "pin_b", "index", "index_mode", "pull", "cs", "style", "colors",
    "distribution", "control", "trigger", "conditions", "names", "select", "signal", "side", "actions", "decisions", "bus_type", "interface", "left", "right", "connection", "topic", "field", "method", "unit",
];
/// Keys that are handled separately (nested diagrams, chart structure, editor data).
const SKIP_KEYS: &[&str] = &["blocks", "mask", "format", "linearization", "connections", "pos", "states", "transitions", "junctions", "functions", "events", "size", "target", "signals", "shape", "second_in", "rotation", "notes", "links", "format_version", "bus_types", "grid", "dashboard"];

/// Turn a model as written (JSON) into a [`Model`]:
///
/// * the model's `init` code runs first (in `it`, or a fresh interpreter);
/// * every parameter given as text is a Numera expression, evaluated in that interpreter:
///   `"k": "Kp"`, `"den": "[tau 1]"`, `"data": "measured"` (a matrix or a table);
/// * relative `from_file` paths are made relative to `base` (the model's folder).
pub fn prepare_model(json: &serde_json::Value, it: Option<&mut Interpreter>, base: Option<&std::path::Path>) -> Result<Model, String> {
    let libs = if library::uses_libraries(json) { library::Libraries::for_model(base) } else { library::Libraries::default() };
    prepare_model_with(json, it, base, &libs)
}

/// [`prepare_model`] with the block libraries given: every `library_block` instance is
/// linked to `libs` (falling back to the copy saved in the model) and expanded into a
/// subsystem (see [`library`]).
pub fn prepare_model_with(json: &serde_json::Value, it: Option<&mut Interpreter>, base: Option<&std::path::Path>, libs: &library::Libraries) -> Result<Model, String> {
    prepare(json, it, base, libs, false).map(|(m, _)| m)
}

/// A model prepared without running anything from it, for a check of its structure when a
/// file is opened (it may come from anywhere): no `init` code runs, and only parameters that
/// are plain numbers (`2`, `[1 2; 3 4]`, `-1e-3 * 4`) are evaluated. Every other expression is
/// taken as 1; their places (`block: parameter`) are returned, so sizes and state counts that
/// depend on them are only estimates.
pub fn prepare_model_structure(json: &serde_json::Value, base: Option<&std::path::Path>) -> Result<(Model, Vec<String>), String> {
    let libs = if library::uses_libraries(json) { library::Libraries::for_model(base) } else { library::Libraries::default() };
    prepare(json, None, base, &libs, true)
}

fn prepare(json: &serde_json::Value, it: Option<&mut Interpreter>, base: Option<&std::path::Path>, libs: &library::Libraries, structural: bool) -> Result<(Model, Vec<String>), String> {
    check_format_version(json)?;
    let mut v = json.clone();
    if library::uses_libraries(&v) {
        library::link(&mut v, libs);
    }
    // a block file simulated on its own: its own workspace, parameters at their defaults
    let is_block = v.get("mask").is_some_and(serde_json::Value::is_object);
    let mut ctx = Resolver { it: if is_block || structural { None } else { it }, own: None, structural, guessed: Vec::new() };
    if is_block {
        let defaults = library::mask_params(&v);
        ctx.set_params(&defaults, &library::param_specs(&v), &serde_json::Map::new(), None, "block")?;
    }
    if let Some(code) = v.get("init").and_then(|c| c.as_str()).filter(|c| !c.trim().is_empty()) {
        let code = code.to_string();
        ctx.run_init(&code).map_err(|e| format!("init code: {e}"))?;
    }
    if let Some(obj) = v.as_object_mut() {
        for (k, val) in obj.iter_mut() {
            if !TEXT_KEYS.contains(&k.as_str()) && !SKIP_KEYS.contains(&k.as_str()) {
                ctx.resolve(val, k, "model", false)?;
            }
        }
    }
    if let Some(blocks) = v.get_mut("blocks").and_then(|b| b.as_array_mut()) {
        ctx.blocks(blocks, base)?;
    }
    let model = serde_json::from_value(v).map_err(|e| format!("invalid model: {e}"))?;
    Ok((model, ctx.guessed))
}

/// Evaluates parameter expressions, creating an interpreter only when one is needed.
struct Resolver<'a> {
    it: Option<&'a mut Interpreter>,
    own: Option<Box<Interpreter>>,
    /// Run nothing from the model: see [`prepare_model_structure`].
    structural: bool,
    /// With `structural`: the parameters taken as 1.
    guessed: Vec<String>,
}

/// Whether an expression is made of number literals only: numbers, matrices of them,
/// arithmetic and ranges. Such an expression can be evaluated without calling anything.
fn is_literal(e: &numera_core::ast::Expr) -> bool {
    use numera_core::ast::Expr as E;
    match e.strip() {
        E::Num(_) | E::Imag(_) => true,
        E::Matrix(rows) => rows.iter().flatten().all(is_literal),
        E::Range(a, b, c) => is_literal(a) && b.as_deref().is_none_or(is_literal) && is_literal(c),
        E::Binary(_, a, b) => is_literal(a) && is_literal(b),
        E::Unary(_, a) | E::Transpose(a) | E::DotTranspose(a) => is_literal(a),
        _ => false,
    }
}

impl Resolver<'_> {
    /// Evaluate a parameter expression (structurally: only number literals; others give 1).
    fn eval(&mut self, src: &str, place: &str) -> Result<Value, String> {
        if !self.structural {
            return eval_expr(self.interp(), src);
        }
        // long text is not parsed here: deep nesting could exhaust the stack
        let literal = src.len() <= 2000
            && matches!(numera_core::parser::parse(src).as_deref(), Ok([s]) if matches!(&s.kind, numera_core::ast::StmtKind::Expr(e) if is_literal(e)));
        if literal {
            if let Ok(v) = eval_expr(self.interp(), src) {
                return Ok(v);
            }
        }
        self.guessed.push(place.to_string());
        Ok(Value::scalar(1.0))
    }

    /// Run a model's (or library block's) `init` code; structurally, nothing runs.
    fn run_init(&mut self, code: &str) -> Result<(), String> {
        if self.structural {
            self.guessed.push("init".into());
            return Ok(());
        }
        self.interp().eval(code).map(|_| ()).map_err(|e| e.message)
    }

    fn interp(&mut self) -> &mut Interpreter {
        match &mut self.it {
            Some(i) => i,
            None => self.own.get_or_insert_with(Box::default),
        }
    }

    fn blocks(&mut self, blocks: &mut [serde_json::Value], base: Option<&std::path::Path>) -> Result<(), String> {
        for b in blocks {
            let id = b.get("id").and_then(|i| i.as_str()).unwrap_or("?").to_string();
            let ty = b.get("type").and_then(|i| i.as_str()).unwrap_or("").to_string();
            if ty == library::INSTANCE_TYPE {
                *b = self.library_block(b, &id, base)?;
                continue;
            }
            let Some(obj) = b.as_object_mut() else { continue };
            if ty == "pde2d" {
                // becomes the state_space block of its reduced model (structurally: of its size)
                let it = if self.structural {
                    self.guessed.push(format!("{id}: pde"));
                    None
                } else {
                    Some(self.interp())
                };
                pde2d::rewrite(obj, it).map_err(|e| format!("{id} (pde2d): {e}"))?;
            }
            for (k, val) in obj.iter_mut() {
                let key = k.as_str();
                let names = matches!(key, "inputs" | "outputs") && val.is_array();
                if TEXT_KEYS.contains(&key) || SKIP_KEYS.contains(&key) || names {
                    continue;
                }
                let rows = key == "data" || (key == "a" && ty == "state_space") || (key == "table" && ty == "lookup2d");
                self.resolve(val, key, &id, rows)?;
            }
            if physical::is_component(&ty) {
                physical::rewrite_block(b)?;
                continue;
            }
            if ty == "to_file" && obj.get("file").and_then(|f| f.as_str()).is_none_or(|f| f.trim().is_empty()) {
                obj.insert("file".into(), serde_json::Value::String(format!("{id}.csv")));
            }
            if ty == "from_file" || ty == "to_file" || ty == "fmu" {
                if let (Some(base), Some(serde_json::Value::String(f))) = (base, obj.get_mut("file")) {
                    if std::path::Path::new(f.as_str()).is_relative() {
                        *f = base.join(&*f).to_string_lossy().into_owned();
                    }
                }
            }
            if let Some(inner) = obj.get_mut("blocks").and_then(|x| x.as_array_mut()) {
                self.blocks(inner, base)?;
            }
        }
        Ok(())
    }

    /// Define the mask parameters `defs` in this resolver's workspace: the value given in
    /// `given` (an expression evaluated by `outer`, or a number) or else the default (an
    /// expression of the parameters before it).
    /// Values outside a parameter's type or range (`specs`) are errors.
    fn set_params(
        &mut self,
        defs: &[(String, serde_json::Value)],
        specs: &[library::ParamSpec],
        given: &serde_json::Map<String, serde_json::Value>,
        mut outer: Option<&mut Resolver>,
        block: &str,
    ) -> Result<(), String> {
        for k in given.keys() {
            if !defs.iter().any(|(n, _)| n == k) {
                let names: Vec<&str> = defs.iter().map(|(n, _)| n.as_str()).collect();
                return Err(format!("{block}: the block has no parameter `{k}` (its parameters: {})", if names.is_empty() { "none".into() } else { names.join(", ") }));
            }
        }
        for (name, default) in defs {
            let place = format!("{block}: {name}");
            let value = match (given.get(name), outer.as_deref_mut()) {
                (Some(serde_json::Value::String(src)), Some(o)) => o.eval(src, &place).map_err(|e| format!("{block}: parameter `{name}` = \"{src}\": {e}"))?,
                (Some(serde_json::Value::String(src)), None) => self.eval(src, &place).map_err(|e| format!("{block}: parameter `{name}` = \"{src}\": {e}"))?,
                (Some(v), _) => library::json_value(v).map_err(|e| format!("{block}: parameter `{name}`: {e}"))?,
                (None, _) => match default {
                    serde_json::Value::String(src) => self.eval(src, &place).map_err(|e| format!("{block}: default of parameter `{name}` = \"{src}\": {e}"))?,
                    v => library::json_value(v).map_err(|e| format!("{block}: default of parameter `{name}`: {e}"))?,
                },
            };
            if !self.structural {
                if let Some(spec) = specs.iter().find(|s| &s.name == name) {
                    spec.check(&value).map_err(|e| format!("{block}: parameter `{name}` {e}"))?;
                }
            }
            self.interp().set_var(name, value);
        }
        Ok(())
    }

    /// Expand a library block instance into a subsystem. Its inner parameters are evaluated
    /// in a workspace of its own that holds the mask parameters and what its `init` defines.
    fn library_block(&mut self, b: &serde_json::Value, id: &str, base: Option<&std::path::Path>) -> Result<serde_json::Value, String> {
        let obj = b.as_object().ok_or("a block is a JSON object")?;
        let lib = obj.get("library").and_then(|x| x.as_str()).unwrap_or("");
        let name = obj.get("block").and_then(|x| x.as_str()).unwrap_or("");
        let Some(copy) = obj.get("copy").filter(|c| c.is_object()) else {
            return Err(format!("{id}: library block {lib}/{name} is not available: the library was not found and the model holds no copy of the block. Add the library folder in Settings ▸ Block libraries."));
        };
        let copy = library::normalize(copy.clone(), name).map_err(|e| format!("{id} ({lib}/{name}): {e}"))?;
        let given = obj.get("params").and_then(|p| p.as_object()).cloned().unwrap_or_default();
        let mut inner = Resolver { it: None, own: None, structural: self.structural, guessed: Vec::new() };
        inner.set_params(&library::mask_params(&copy), &library::param_specs(&copy), &given, Some(self), id)?;
        if let Some(code) = copy.get("init").and_then(|c| c.as_str()).filter(|c| !c.trim().is_empty()) {
            inner.run_init(code).map_err(|e| format!("{id} ({lib}/{name}): init code: {e}"))?;
        }
        let mut blocks = copy.get("blocks").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        inner.blocks(&mut blocks, base).map_err(|e| format!("in {id} ({lib}/{name}): {e}"))?;
        self.guessed.extend(inner.guessed.into_iter().map(|g| format!("{id}/{g}")));
        Ok(library::expanded(obj, blocks, copy.get("connections").cloned().unwrap_or_else(|| serde_json::json!([])), copy.get("links").cloned()))
    }

    /// Replace text in `v` (recursively) by the value of the expression.
    fn resolve(&mut self, v: &mut serde_json::Value, key: &str, block: &str, rows: bool) -> Result<(), String> {
        match v {
            serde_json::Value::String(src) => {
                let src = src.clone();
                let value = self.eval(&src, &format!("{block}: {key}")).map_err(|e| format!("{block}: parameter `{key}` = \"{src}\": {e}"))?;
                *v = value_json(&value, rows).map_err(|e| format!("{block}: parameter `{key}` = \"{src}\": {e}"))?;
            }
            serde_json::Value::Array(items) => {
                for x in items {
                    self.resolve(x, key, block, false)?;
                }
            }
            serde_json::Value::Object(map) => {
                for (k, x) in map.iter_mut() {
                    self.resolve(x, k, block, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Evaluate one expression.
pub fn eval_expr(it: &mut Interpreter, src: &str) -> Result<Value, String> {
    let stmts = numera_core::parser::parse(src).map_err(|e| e.message)?;
    match stmts.as_slice() {
        [s] => match &s.kind {
            numera_core::ast::StmtKind::Expr(e) => it.eval_expr(e).map_err(|e| e.message),
            _ => Err("expected an expression".into()),
        },
        _ => Err("expected one expression".into()),
    }
}

/// A numeric value as JSON: a number, a vector (flat array) or a matrix (array of rows);
/// with `rows`, always an array of rows. Tables become their numeric matrix.
pub fn value_json(v: &Value, rows: bool) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let m = match v {
        Value::Num(m) | Value::Bool(m) => m.clone(),
        Value::Table(t) => t.to_matrix().map_err(|e| e.message)?,
        Value::Str(_) | Value::Strs(_) => return Err("the value is text, not a number".into()),
        _ => return Err("the value is not a number, vector or matrix".into()),
    };
    if m.data.iter().any(|x| !x.is_finite()) {
        // NaN and Inf have no JSON form
        return Err("the value is not finite".into());
    }
    let as_rows = || json!((0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c)).collect::<Vec<f64>>()).collect::<Vec<_>>());
    Ok(if rows {
        as_rows()
    } else if m.rows == 1 && m.cols == 1 {
        json!(m.data[0])
    } else if m.rows == 1 || m.cols == 1 {
        json!(m.data.as_slice())
    } else {
        as_rows()
    })
}

/// The options of `simulate` after the model: `"RealTime", speed` and `"Duration", seconds`.
/// Where `simulate` records a real-time run: a file, or `info.recording`.
enum RecordTo {
    File(String),
    Info,
}

/// The options of `simulate`.
#[derive(Default)]
struct SimOptions {
    /// A real-time run, with live connections or not.
    rt: Option<(RealTime, bool)>,
    record: Option<RecordTo>,
    /// A recording to replay: its file, or its text.
    replay: Option<String>,
    /// With `replay`: also replay the model the recording was made with, to compare.
    compare: bool,
}

/// The recorded run of a comparison as simulate gives a run: struct t, y, names.
fn recorded_value(r: &SimResult) -> Value {
    let mut y = Matrix::zeros(r.t.len(), r.signals.len());
    for (c, v) in r.signals.values().enumerate() {
        for (row, x) in v.iter().enumerate() {
            y.set(row, c, *x);
        }
    }
    Value::Struct(std::rc::Rc::new(numera_core::containers::StructArray::scalar(vec![
        ("t".to_string(), Value::Num(Matrix::col_vec(r.t.clone()))),
        ("y".to_string(), Value::Num(y)),
        ("names".to_string(), Value::Str(r.signals.keys().cloned().collect::<Vec<_>>().join(","))),
    ])))
}

fn sim_options(a: &[Value]) -> Result<SimOptions, Error> {
    if !a.len().is_multiple_of(2) {
        return Err(Error::msg("simulate: options come in pairs, such as \"RealTime\", 1"));
    }
    let mut o = SimOptions::default();
    let mut rt: Option<RealTime> = None;
    let mut duration = None;
    let mut live = None;
    for pair in a.chunks(2) {
        let name = pair[0].as_str()?.to_ascii_lowercase();
        let v = &pair[1];
        match name.as_str() {
            "realtime" => {
                // true or a speed; false or 0: as fast as possible
                let speed = match v {
                    Value::Bool(_) => if v.as_scalar()? != 0.0 { 1.0 } else { 0.0 },
                    _ => v.as_scalar()?,
                };
                rt = (speed != 0.0).then(|| RealTime { speed, ..RealTime::default() });
            }
            "duration" => duration = Some(v.as_scalar()?),
            "live" => live = Some(v.as_scalar()? != 0.0),
            "record" => {
                o.record = match v {
                    Value::Str(_) => Some(RecordTo::File(v.as_str()?.to_string())),
                    _ => (v.as_scalar()? != 0.0).then_some(RecordTo::Info),
                }
            }
            "replay" => o.replay = Some(v.as_str().map_err(|_| Error::msg("simulate: Replay takes a recording: its file, or info.recording"))?.to_string()),
            "compare" => o.compare = v.as_scalar()? != 0.0,
            _ => return Err(Error::msg(format!("simulate: unknown option `{}`; use RealTime, Duration, Live, Record, Replay or Compare", pair[0].as_str()?))),
        }
    }
    if o.compare && o.replay.is_none() {
        return Err(Error::msg("simulate: Compare compares a replay with the recorded run: give \"Replay\", the recording"));
    }
    if o.replay.is_some() && (rt.is_some() || duration.is_some() || live.is_some() || o.record.is_some()) {
        return Err(Error::msg("simulate: Replay runs a recording as fast as possible, without RealTime, Duration, Live or Record"));
    }
    if let Some(r) = rt.as_mut() {
        r.duration = duration;
    } else if duration.is_some() || live.is_some() || o.record.is_some() {
        return Err(Error::msg("simulate: Duration, Live and Record are options of real-time runs (\"RealTime\", 1)"));
    }
    o.rt = rt.map(|r| (r, live.unwrap_or(true)));
    Ok(o)
}

/// Add `simulate` to the language:
/// `[t, y, names, info] = simulate("model.nsim", "RealTime", speed, "Duration", seconds)`.
pub fn register(it: &mut Interpreter) {
    linearize::register(it);
    fit::register(it);
    lang_ode::register(it);
    pdepe::register(it);
    it.register(
        "importmodelica",
        "importmodelica(\"circuit.mo\", \"circuit.nsim\") — read a Modelica model built from Standard Library components\n  (electrical, translational, rotational, thermal, sensors, a few signal sources) joined by connect equations,\n  and write it as a Numera block model. Its parameters become the model's init code; models of the other .mo files\n  in its folder can be its components or bases.",
        |_, a, _| {
            let src = a.first().ok_or_else(|| Error::msg("missing Modelica file"))?.as_str()?.to_string();
            let out = a.get(1).ok_or_else(|| Error::msg("missing model file to write"))?.as_str()?.to_string();
            // the other .mo files in its folder may hold models it uses or extends
            let json = physical::modelica::import_file(std::path::Path::new(&src), None).map_err(|e| Error::msg(format!("{src}: {e}")))?;
            library::write_document(&out, &json).map_err(Error::msg)?;
            Ok(vec![])
        },
    );
    it.register(
        "fmuexport",
        "fmuexport(\"model.nsim\", \"out.fmu\") — export a model as an FMU (FMI 2.0, Co-Simulation) from its generated C.\n  fmuexport(..., \"FMI\", 3) for FMI 3.0; \"ModelExchange\", true adds Model Exchange (continuous models);\n  \"Binary\", false leaves out the binary for this computer (the FMU keeps its C sources).\n  The model needs a fixed-step solver (rk4, euler or ros2); its inports and outports are the FMU's variables.",
        |it, a, _| {
            let src = a.first().ok_or_else(|| Error::msg("missing model file"))?.as_str()?.to_string();
            let out = a.get(1).ok_or_else(|| Error::msg("missing FMU file to write"))?.as_str()?.to_string();
            let mut opts = fmu::ExportOptions::default();
            let mut rest = a[2..].iter();
            while let Some(k) = rest.next() {
                let key = k.as_str()?.to_ascii_lowercase();
                let v = rest.next().ok_or_else(|| Error::msg(format!("fmuexport: `{key}` needs a value")))?;
                match key.as_str() {
                    "fmi" => {
                        opts.version = match v.as_scalar()? {
                            2.0 => fmu::Version::V2,
                            3.0 => fmu::Version::V3,
                            x => return Err(Error::msg(format!("fmuexport: FMI is 2 or 3, not {x}"))),
                        }
                    }
                    "modelexchange" => opts.model_exchange = v.as_scalar()? != 0.0,
                    "binary" => opts.binary = v.as_scalar()? != 0.0,
                    _ => return Err(Error::msg(format!("fmuexport: unknown option `{key}` (FMI, ModelExchange, Binary)"))),
                }
            }
            let model = load_model_with(&src, Some(it)).map_err(Error::msg)?;
            let e = fmu::export(&model, &opts).map_err(Error::msg)?;
            std::fs::write(&out, &e.bytes).map_err(|err| Error::msg(format!("cannot write {out}: {err}")))?;
            for n in &e.notes {
                it.print(&format!("fmuexport: {n}\n"));
            }
            Ok(vec![])
        },
    );
    it.register(
        "nrecread",
        "rec = nrecread(\"run.nrec\") — a recording of a real-time run (simulate(…, \"Record\", file)) as data: rec.t the time of every\n  step and one column per recorded input, named as its block (block_signal for each signal of a CAN or serial block,\n  block_1, block_2, … for a vector), its values as the steps used them (held between messages; NaN before the first,\n  a control's starting setting). For simfit(model, rec, params) and iddata. [rec, info] = nrecread(…): info has\n  model, dt, steps, events, updates and complete.",
        |_, a, nargout| {
            if a.len() != 1 {
                return Err(Error::msg("nrecread takes the recording's file name (or its text)"));
            }
            let src = a[0].as_str()?.to_string();
            let rec = if src.trim_start().starts_with('{') { record::Recording::from_text(src) } else { record::Recording::open(&src) }.map_err(Error::msg)?;
            let d = record::read_data(rec).map_err(Error::msg)?;
            let mut fields = vec![("t".to_string(), Value::Num(Matrix::col_vec(d.t.clone())))];
            for (name, v) in &d.columns {
                // a struct field needs a name: other characters become _
                let mut f: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
                if !f.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    f = format!("x{f}");
                }
                fields.push((f, Value::Num(Matrix::col_vec(v.clone()))));
            }
            let mut out = vec![Value::Struct(std::rc::Rc::new(numera_core::containers::StructArray::scalar(fields)))];
            if nargout >= 2 {
                let f = |k: &str, v: f64| (k.to_string(), Value::scalar(v));
                out.push(Value::Struct(std::rc::Rc::new(numera_core::containers::StructArray::scalar(vec![
                    ("model".to_string(), Value::Str(d.header.model.clone())),
                    f("dt", d.header.dt),
                    f("steps", d.t.len().saturating_sub(1) as f64),
                    f("events", d.events as f64),
                    f("updates", d.updates as f64),
                    ("complete".to_string(), Value::Bool(Matrix::scalar(d.complete as u8 as f64))),
                ]))));
            }
            Ok(out)
        },
    );
    it.register(
        "simulate",
        "[t, y] = simulate(\"model.nsim\") — run a block-diagram model.\n  y has one column per scope/outport, sorted by block id.\n  [t, y, names, info] = simulate(\"model.nsim\", \"RealTime\", speed, \"Duration\", seconds) runs a fixed-step\n  model paced to the clock (speed 1: real time); info has steps, overruns, max_late, load and wall.\n  Live data: knobs and live_in/live_out blocks take the program's live connections (\"Live\", false: none),\n  or the connection \"loopback\"; info also has live_points, live_received, live_overwritten, live_timeouts\n  and live_sent.\n  \"Record\", \"run.nrec\" records what the live points gave the steps (and parameter changes) to a file;\n  \"Record\", true into info.recording. simulate(\"model.nsim\", \"Replay\", \"run.nrec\") (or info.recording) runs the\n  model on a recording as fast as possible, without connections, and gives the live run's signals; a changed model\n  replays while its live inputs fit the recording, and \"Compare\", true also replays the recorded model: info.recorded\n  (t, y, names) and info.difference (the largest difference of each signal).\n  info.units has the unit of each signal whose block has a `unit` (or gets one along the connections).",
        |it, a, nargout| {
            let src = a.first().ok_or_else(|| Error::msg("missing model file"))?.as_str()?.to_string();
            let o = sim_options(&a[1..])?;
            // parameters may name variables of the caller's workspace
            let model = load_model_with(&src, Some(it)).map_err(Error::msg)?;
            let mut recording_text = None;
            let mut compared: Option<SimResult> = None;
            let (r, stats) = match (&o.rt, &o.replay) {
                (Some((opts, live)), _) => {
                    // live connections: the program's (installed with live::set_factory), or loopback
                    let mut io = live.then(live::new_io);
                    let mut rec = match &o.record {
                        Some(RecordTo::File(p)) => Some(record::Recorder::to_file(p).map_err(Error::msg)?),
                        Some(RecordTo::Info) => Some(record::Recorder::in_memory()),
                        None => None,
                    };
                    let (r, s) = realtime::simulate_realtime_with(&model, opts, &mut |_, _| realtime::Control::Go, io.as_mut().map(|b| &mut **b as &mut dyn live::LiveIo), rec.as_mut()).map_err(Error::msg)?;
                    if matches!(o.record, Some(RecordTo::Info)) {
                        recording_text = rec.and_then(record::Recorder::text);
                    }
                    (r, Some(s))
                }
                (None, Some(src)) => {
                    // a recording's text starts with its header; anything else is a file
                    let open = || if src.trim_start().starts_with('{') { record::Recording::from_text(src.clone()) } else { record::Recording::open(src) };
                    let rec = open().map_err(Error::msg)?;
                    let (r, s) = record::replay(&model, rec, &RealTime::default(), &mut |_, _| realtime::Control::Go).map_err(Error::msg)?;
                    if let Some(n) = &s.note {
                        it.print(&format!("simulate: {n}\n"));
                    }
                    if o.compare {
                        let (ro, _) = record::replay_recorded(open().map_err(Error::msg)?, &RealTime::default(), &mut |_, _| realtime::Control::Go)
                            .ok_or_else(|| Error::msg("simulate: the recording holds no model (it was made before Numera kept it), so there is nothing to compare with"))?
                            .map_err(|e| Error::msg(format!("simulate: the recorded model does not replay: {e}")))?;
                        compared = Some(ro);
                    }
                    (r, Some(s))
                }
                (None, None) => (simulate(&model).map_err(Error::msg)?, None),
            };
            save_logged(&model, &r, Some(it)).map_err(Error::msg)?;
            let n = r.t.len();
            let mut y = Matrix::zeros(n, r.signals.len());
            for (c, v) in r.signals.values().enumerate() {
                for (row, x) in v.iter().enumerate() {
                    y.set(row, c, *x);
                }
            }
            // the unit of each logged signal that has one
            let units = units::of_model(&model).unwrap_or_default();
            let signal_units: Vec<(String, Value)> = r.signals.keys().filter_map(|k| units.get(k).and_then(|u| u.first().cloned().flatten()).map(|u| (k.clone(), Value::Str(u)))).collect();
            let diff = compared.as_ref().map(|o| record::difference(&r, o));
            let mut out = vec![Value::Num(Matrix::col_vec(r.t)), Value::Num(y)];
            if nargout >= 3 {
                out.push(Value::Str(r.signals.keys().cloned().collect::<Vec<_>>().join(",")));
            }
            if nargout >= 4 {
                let s = stats.unwrap_or_default();
                let f = |k: &str, v: f64| (k.to_string(), Value::scalar(v));
                out.push(Value::Struct(std::rc::Rc::new(numera_core::containers::StructArray::scalar(vec![
                    f("steps", s.steps as f64),
                    f("overruns", s.overruns as f64),
                    f("max_late", s.max_late),
                    f("load", s.load),
                    f("max_load", s.max_load),
                    f("wall", s.wall),
                    f("live_points", s.live_points as f64),
                    f("live_received", s.live_received as f64),
                    f("live_overwritten", s.live_overwritten as f64),
                    f("live_timeouts", s.live_timeouts as f64),
                    f("live_sent", s.live_sent as f64),
                    f("recorded_events", s.recording.as_ref().map_or(0.0, |r| r.events as f64)),
                    f("recorded_bytes", s.recording.as_ref().map_or(0.0, |r| r.bytes as f64)),
                    ("recording".to_string(), Value::Str(recording_text.unwrap_or_default())),
                    ("recording_note".to_string(), Value::Str(s.recording.as_ref().and_then(|r| r.note.clone()).unwrap_or_default())),
                    f("replay_events", s.replay_events as f64),
                    f("replay_updates", s.replay_updates as f64),
                    ("units".to_string(), Value::Struct(std::rc::Rc::new(numera_core::containers::StructArray::scalar(signal_units)))),
                    ("recorded".to_string(), compared.as_ref().map_or_else(|| Value::Num(Matrix::empty()), recorded_value)),
                    ("difference".to_string(), Value::Num(diff.map_or_else(Matrix::empty, Matrix::row_vec))),
                ]))));
            }
            Ok(out)
        },
    );
}
