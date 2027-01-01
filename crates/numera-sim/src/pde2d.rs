//! The `pde2d` block: a linear PDE model (2-D or 3-D, one equation or a system, built by the
//! model's `init` code with `createpde`) reduced by PDE's [`reduce_value`] to its lowest modes, and
//! simulated as the `state_space` block it becomes when the model's parameters are evaluated. The
//! engine, linearization and the generated C see only that `state_space` block.
//!
//! ```json
//! {"id": "plate", "type": "pde2d", "pde": "model",
//!  "value_inputs": [4], "flux_inputs": [2], "source_inputs": [],
//!  "output_points": [[0.5, 0.5]], "output_edges": [[2]], "output_faces": [], "output_cells": [],
//!  "input_equations": 1, "output_equations": [1, 2],
//!  "modes": 12, "static_correction": true, "x0": 0}
//! ```
//!
//! `pde` is an expression naming the model. Each `*_inputs` and `output_edges` / `output_faces` /
//! `output_cells` is a list of sets (each a list of boundary or region ids; a plain list of
//! numbers is one set) or an expression giving a vector (one set) or a cell (several).
//! `output_points` is a list of [x, y] (2-D) or [x, y, z] (3-D), or an expression giving a 2×n or
//! 3×n matrix. The block has one (vector) input, the inputs in the order value, flux, source, and
//! one (vector) output, the outputs in the order points, boundary means, region means: as
//! `pdeReduce` orders them. Boundaries are edges in 2-D and faces in 3-D; regions faces in 2-D and
//! cells in 3-D, so `output_faces` is a region mean in 2-D and a boundary mean in 3-D.
//! `input_equations` / `output_equations` give each input's and output's equation of a system
//! (1-based; one number for all; 1 by default).

use numera_core::handles::object_ref;
use numera_core::pde::reduce::{picture, reduce_value, Input, Output, Spec, MAX_STATES};
use numera_core::pde::PdeModel;
use numera_core::{Interpreter, Matrix, Value};
use serde_json::{json, Map, Value as Json};

/// The block's own keys (the others, such as its position or unit, stay).
pub(crate) const KEYS: [&str; 13] = [
    "pde",
    "value_inputs",
    "flux_inputs",
    "source_inputs",
    "output_points",
    "output_edges",
    "output_faces",
    "output_cells",
    "input_equations",
    "output_equations",
    "modes",
    "static_correction",
    "x0",
];

/// The keys of inputs, and of boundary and region outputs (points aside).
const INPUT_KEYS: [&str; 3] = ["value_inputs", "flux_inputs", "source_inputs"];
const OUTPUT_KEYS: [&str; 3] = ["output_edges", "output_faces", "output_cells"];

/// Rewrite a `pde2d` block into the `state_space` block of its reduced model. `it` evaluates
/// the expressions; without one (a structural pass: nothing of the model runs) the block becomes
/// a `state_space` of the right size with zero matrices (`modes` states).
pub(crate) fn rewrite(obj: &mut Map<String, Json>, it: Option<&mut Interpreter>) -> Result<(), String> {
    let own: Vec<(String, Json)> = KEYS.iter().filter_map(|&k| obj.remove(k).map(|v| (k.to_string(), v))).collect();
    let get = |k: &str| own.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let (a, b, c, d) = match it {
        Some(it) => {
            let (model, spec) = model_spec(it, &get)?;
            let r = reduce_value(it, &model, &spec).map_err(message)?;
            (mat_rows(&r.a), mat_rows(&r.b), mat_rows(&r.c), mat_rows(&r.d))
        }
        None => structural(&get),
    };
    let n = a.len();
    let x0 = match get("x0") {
        None => vec![0.0; n],
        Some(Json::Number(x)) => vec![x.as_f64().unwrap_or(0.0); n],
        Some(Json::Array(v)) if v.len() == n => v.iter().map(|x| x.as_f64().ok_or("x0: a number or a list of numbers")).collect::<Result<_, _>>()?,
        Some(Json::Array(v)) => return Err(format!("x0 has {} values but the reduced model has {n} states (give one number for all)", v.len())),
        Some(Json::String(s)) => return Err(format!("x0 = \"{s}\": give a number (the same for every state) or a list of {n} numbers")),
        Some(_) => return Err("x0: a number or a list of numbers".into()),
    };
    obj.insert("type".into(), Json::String("state_space".into()));
    obj.insert("a".into(), rows(&a));
    obj.insert("b".into(), rows(&b));
    obj.insert("c".into(), rows(&c));
    obj.insert("d".into(), rows(&d));
    obj.insert("x0".into(), x0.into());
    Ok(())
}

/// The picture of a `pde2d` block for its icon (PDE's [`picture`], SVG 160×110), with its sizes:
/// `{svg, inputs, outputs, states, three}`. The model's `init` code runs first in `it`; `block` is
/// the block as written. Nothing is reduced, so it is quick.
pub fn block_picture(model: &Json, block: &Json, it: &mut Interpreter) -> Result<Json, String> {
    if let Some(code) = model.get("init").and_then(Json::as_str).filter(|c| !c.trim().is_empty()) {
        it.eval(code).map_err(|e| format!("init code: {}", e.message))?;
    }
    let obj = block.as_object().ok_or("a block is a JSON object")?;
    let get = |k: &str| obj.get(k);
    let (value, spec) = model_spec(it, &get)?;
    let svg = picture(&value, &spec).map_err(message)?;
    let (second, three) = object_ref::<PdeModel>(&value).map_or((false, false), |m| {
        let d = m.0.borrow();
        (d.coefs.iter().any(|c| !c.m.is_zero()), d.solid.is_some())
    });
    Ok(json!({
        "svg": svg,
        "inputs": spec.inputs.len(),
        "outputs": spec.outputs.len(),
        "states": if second { 2 * spec.modes } else { spec.modes },
        "three": three,
    }))
}

type Rows = Vec<Vec<f64>>;

fn message(e: numera_core::Error) -> String {
    match e.hint {
        Some(h) => format!("{} ({h})", e.message),
        None => e.message,
    }
}

fn rows(m: &Rows) -> Json {
    Json::Array(m.iter().map(|r| r.clone().into()).collect())
}

fn mat_rows(m: &Matrix) -> Rows {
    (0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c)).collect()).collect()
}

/// Evaluate an expression of the block.
fn eval(it: &mut Interpreter, key: &str, src: &str) -> Result<Value, String> {
    crate::eval_expr(it, src).map_err(|e| format!("`{key}` = \"{src}\": {e}"))
}

fn number(x: &Json, key: &str) -> Result<f64, String> {
    x.as_f64().ok_or_else(|| format!("`{key}`: a list of numbers, or a list of such lists"))
}

/// What the model has: 3-D or not, boundaries, regions and equations.
struct Dims {
    three: bool,
    boundaries: usize,
    regions: usize,
    equations: usize,
}

impl Dims {
    fn of(model: &Value) -> Result<Dims, String> {
        let m = object_ref::<PdeModel>(model).ok_or("`pde` is not a PDE model (model = createpde() in the init code)")?;
        let d = m.0.borrow();
        let equations = d.n.max(1);
        match (&d.solid, &d.geom) {
            (Some(s), _) => Ok(Dims { three: true, boundaries: s.faces(), regions: s.cells(), equations }),
            (None, Some(g)) => Ok(Dims { three: false, boundaries: g.edges.len(), regions: g.faces, equations }),
            (None, None) => Err("the PDE model has no geometry yet (geometryFromEdges in the init code)".into()),
        }
    }

    /// What a key's ids are, and how many there are.
    fn ids(&self, key: &str) -> (&'static str, usize) {
        match (key, self.three) {
            ("source_inputs" | "output_faces", false) => ("face", self.regions),
            ("source_inputs" | "output_cells", true) => ("cell", self.regions),
            (_, false) => ("edge", self.boundaries),
            (_, true) => ("face", self.boundaries),
        }
    }
}

/// The sets of ids of a key: a list of lists, a list (one set), a number, or an expression giving
/// a vector (one set) or a cell (several).
fn sets(it: &mut Interpreter, key: &str, v: Option<&Json>, dims: &Dims) -> Result<Vec<Vec<usize>>, String> {
    let (what, count) = dims.ids(key);
    let check = |x: f64| -> Result<usize, String> {
        if x >= 1.0 && x.fract() == 0.0 && (x as usize) <= count {
            Ok(x as usize)
        } else {
            Err(format!("`{key}`: {what} {x} does not exist (the geometry has {count})"))
        }
    };
    let list = |items: &[Json]| -> Result<Vec<usize>, String> { items.iter().map(|x| check(number(x, key)?)).collect() };
    let of_value = |v: &Value| -> Result<Vec<usize>, String> { v.to_matrix().map_err(|e| format!("`{key}`: {}", e.message))?.data.iter().map(|&x| check(x)).collect() };
    match v {
        None | Some(Json::Null) => Ok(vec![]),
        Some(Json::String(s)) if s.trim().is_empty() => Ok(vec![]),
        Some(Json::String(s)) => match eval(it, key, s)? {
            Value::Cell(c) => c.data.iter().map(of_value).collect(),
            v => Ok(vec![of_value(&v)?]),
        },
        Some(Json::Array(items)) if items.is_empty() => Ok(vec![]),
        Some(Json::Array(items)) if items.iter().all(Json::is_array) => items.iter().map(|s| list(s.as_array().map_or(&[][..], Vec::as_slice))).collect(),
        Some(Json::Array(items)) => Ok(vec![list(items)?]),
        Some(Json::Number(x)) => Ok(vec![vec![check(x.as_f64().unwrap_or(0.0))?]]),
        Some(_) => Err(format!("`{key}`: a list of {what} numbers, a list of such lists, or an expression")),
    }
}

fn points(it: &mut Interpreter, v: Option<&Json>, dims: &Dims) -> Result<Vec<Vec<f64>>, String> {
    let dim = if dims.three { 3 } else { 2 };
    let shape = if dims.three { "[x, y, z]" } else { "[x, y]" };
    match v {
        None | Some(Json::Null) => Ok(vec![]),
        Some(Json::String(s)) if s.trim().is_empty() => Ok(vec![]),
        Some(Json::String(s)) => {
            let p = eval(it, "output_points", s)?.to_matrix().map_err(|e| format!("`output_points`: {}", e.message))?;
            if p.rows != dim {
                return Err(format!("`output_points` = \"{s}\" is {}×{}: the model is {dim}-D, so give a {dim}×n matrix, one point per column", p.rows, p.cols));
            }
            Ok((0..p.cols).map(|j| (0..dim).map(|i| p.get(i, j)).collect()).collect())
        }
        Some(Json::Array(ps)) => ps
            .iter()
            .map(|q| match q.as_array() {
                Some(q) if q.len() == dim => q.iter().map(|x| number(x, "output_points")).collect(),
                _ => Err(format!("`output_points`: the model is {dim}-D, so give a list of {shape} points")),
            })
            .collect(),
        Some(_) => Err(format!("`output_points`: a list of {shape} points or an expression of a {dim}×n matrix")),
    }
}

/// Each input's or output's equation (0-based) from a key: a number for all, a list, or an expression.
fn equations(it: &mut Interpreter, key: &str, v: Option<&Json>, count: usize, dims: &Dims) -> Result<Vec<usize>, String> {
    let given: Vec<f64> = match v {
        None | Some(Json::Null) => return Ok(vec![0; count]),
        Some(Json::String(s)) if s.trim().is_empty() => return Ok(vec![0; count]),
        Some(Json::Array(items)) if items.is_empty() => return Ok(vec![0; count]),
        Some(Json::String(s)) => eval(it, key, s)?.to_matrix().map_err(|e| format!("`{key}`: {}", e.message))?.data.to_vec(),
        Some(Json::Number(x)) => vec![x.as_f64().unwrap_or(0.0)],
        Some(Json::Array(items)) => items.iter().map(|x| x.as_f64().ok_or_else(|| format!("`{key}`: equation numbers"))).collect::<Result<_, _>>()?,
        Some(_) => return Err(format!("`{key}`: an equation number, a list of them, or an expression")),
    };
    let given = if given.len() == 1 { vec![given[0]; count] } else { given };
    if given.len() != count {
        return Err(format!("`{key}` has {} equation numbers for {count} {}", given.len(), if key.starts_with("input") { "inputs" } else { "outputs" }));
    }
    given
        .iter()
        .map(|&e| {
            if e >= 1.0 && e.fract() == 0.0 && (e as usize) <= dims.equations {
                Ok(e as usize - 1)
            } else {
                Err(format!("`{key}`: equation {e} does not exist (the model has {})", dims.equations))
            }
        })
        .collect()
}

/// The model (evaluated) and what to reduce, from the block's keys.
fn model_spec<'a>(it: &mut Interpreter, get: &impl Fn(&str) -> Option<&'a Json>) -> Result<(Value, Spec), String> {
    let model = match get("pde") {
        Some(Json::String(s)) if !s.trim().is_empty() => eval(it, "pde", s)?,
        _ => return Err("`pde`: the name (or an expression) of the PDE model, built by the model's init code with createpde".into()),
    };
    let dims = Dims::of(&model)?;
    if dims.three && count_sets(get("output_edges")) > 0 {
        return Err("`output_edges`: a 3-D model has no edges to average over (output_faces averages over boundary faces, output_cells over cells)".into());
    }
    if !dims.three && count_sets(get("output_cells")) > 0 {
        return Err("`output_cells`: a 2-D model has no cells (output_faces averages over faces)".into());
    }
    let mut inputs = Vec::new();
    for key in INPUT_KEYS {
        for ids in sets(it, key, get(key), &dims)? {
            inputs.push(match key {
                "value_inputs" => Input::Value(ids, 0),
                "flux_inputs" => Input::Flux(ids, 0),
                _ => Input::Source(ids, 0),
            });
        }
    }
    let mut outputs: Vec<Output> = points(it, get("output_points"), &dims)?.into_iter().map(|p| Output::Point(p, 0)).collect();
    // boundary means first, then region means
    let (boundary, region) = if dims.three { ("output_faces", "output_cells") } else { ("output_edges", "output_faces") };
    for ids in sets(it, boundary, get(boundary), &dims)? {
        outputs.push(Output::BoundaryMean(ids, 0));
    }
    for ids in sets(it, region, get(region), &dims)? {
        outputs.push(Output::RegionMean(ids, 0));
    }
    let ie = equations(it, "input_equations", get("input_equations"), inputs.len(), &dims)?;
    for (inp, e) in inputs.iter_mut().zip(ie) {
        let (Input::Value(_, q) | Input::Flux(_, q) | Input::Source(_, q)) = inp;
        *q = e;
    }
    let oe = equations(it, "output_equations", get("output_equations"), outputs.len(), &dims)?;
    for (out, e) in outputs.iter_mut().zip(oe) {
        let (Output::Point(_, q) | Output::BoundaryMean(_, q) | Output::RegionMean(_, q)) = out;
        *q = e;
    }
    let modes = match get("modes") {
        None | Some(Json::Null) => 20.0,
        Some(Json::String(s)) => eval(it, "modes", s)?.as_scalar().map_err(|e| format!("`modes`: {}", e.message))?,
        Some(x) => number(x, "modes")?,
    };
    if !(modes >= 1.0 && modes.fract() == 0.0) {
        return Err(format!("`modes` = {modes}: a positive whole number (at most {MAX_STATES} states)"));
    }
    let static_correction = match get("static_correction") {
        None | Some(Json::Null) => true,
        Some(Json::Bool(b)) => *b,
        Some(Json::String(s)) => eval(it, "static_correction", s)?.as_scalar().map_err(|e| format!("`static_correction`: {}", e.message))? != 0.0,
        Some(_) => return Err("`static_correction`: true or false".into()),
    };
    Ok((model, Spec { inputs, outputs, modes: modes as usize, static_correction }))
}

/// How many sets a key gives without evaluating anything (an expression counts as one).
fn count_sets(v: Option<&Json>) -> usize {
    match v {
        None | Some(Json::Null) => 0,
        Some(Json::String(s)) => usize::from(!s.trim().is_empty()),
        Some(Json::Array(items)) if items.is_empty() => 0,
        Some(Json::Array(items)) if items.iter().all(Json::is_array) => items.len(),
        Some(_) => 1,
    }
}

fn structural<'a>(get: &impl Fn(&str) -> Option<&'a Json>) -> (Rows, Rows, Rows, Rows) {
    let m = INPUT_KEYS.iter().map(|k| count_sets(get(k))).sum::<usize>().max(1);
    let p = (count_sets(get("output_points")) + OUTPUT_KEYS.iter().map(|k| count_sets(get(k))).sum::<usize>()).max(1);
    let n = get("modes").and_then(Json::as_f64).filter(|r| *r >= 1.0 && *r <= MAX_STATES as f64).unwrap_or(20.0) as usize;
    let z = |r: usize, c: usize| vec![vec![0.0; c]; r];
    (z(n, n), z(n, m), z(p, n), z(p, m))
}
