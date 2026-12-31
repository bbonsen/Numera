//! The `pde2d` block: a linear 2-D PDE model (built by the model's `init` code with
//! `createpde`) reduced by PDE's `pdeReduce` to its lowest modes, and simulated as the
//! `state_space` block it becomes when the model's parameters are evaluated. The engine,
//! linearization and the generated C see only that `state_space` block.
//!
//! ```json
//! {"id": "plate", "type": "pde2d", "pde": "model",
//!  "value_inputs": [4], "flux_inputs": [2], "source_inputs": [],
//!  "output_points": [[0.5, 0.5]], "output_edges": [[2]], "output_faces": [],
//!  "modes": 12, "static_correction": true, "x0": 0}
//! ```
//!
//! `pde` is an expression naming the model. Each `*_inputs` and `output_edges` /
//! `output_faces` is a list of sets (each a list of edge or face numbers; a plain list of
//! numbers is one set) or an expression giving a vector (one set) or a cell (several).
//! `output_points` is a list of [x, y] or an expression giving a 2×n matrix. The block has one
//! (vector) input, the inputs in the order value, flux, source, and one (vector) output, the
//! outputs in the order points, edges, faces: as `pdeReduce` orders them.

use numera_core::containers::CellArray;
use numera_core::{Interpreter, Matrix, Value};
use serde_json::{Map, Value as Json};
use std::rc::Rc;

/// The block's own keys (the others, such as its position or unit, stay).
pub(crate) const KEYS: [&str; 10] = ["pde", "value_inputs", "flux_inputs", "source_inputs", "output_points", "output_edges", "output_faces", "modes", "static_correction", "x0"];

/// The sets of an input or output key: (pdeReduce option, block key).
const SETS: [(&str, &str); 5] = [
    ("ValueInputs", "value_inputs"),
    ("FluxInputs", "flux_inputs"),
    ("SourceInputs", "source_inputs"),
    ("OutputEdges", "output_edges"),
    ("OutputFaces", "output_faces"),
];

/// Rewrite a `pde2d` block into the `state_space` block of its reduced model. `it` evaluates
/// the expressions; without one (a structural pass: nothing of the model runs) the block becomes
/// a `state_space` of the right size with zero matrices (`modes` states).
pub(crate) fn rewrite(obj: &mut Map<String, Json>, it: Option<&mut Interpreter>) -> Result<(), String> {
    let own: Vec<(String, Json)> = KEYS.iter().filter_map(|&k| obj.remove(k).map(|v| (k.to_string(), v))).collect();
    let get = |k: &str| own.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let (a, b, c, d) = match it {
        Some(it) => reduced(it, &get)?,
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

type Rows = Vec<Vec<f64>>;

fn rows(m: &Rows) -> Json {
    Json::Array(m.iter().map(|r| r.clone().into()).collect())
}

fn mat_rows(v: &Value) -> Result<Rows, String> {
    let m = v.to_matrix().map_err(|e| e.message)?;
    Ok((0..m.rows).map(|r| (0..m.cols).map(|c| m.data[c * m.rows + r]).collect()).collect())
}

/// Evaluate an expression of the block.
fn eval(it: &mut Interpreter, key: &str, src: &str) -> Result<Value, String> {
    crate::eval_expr(it, src).map_err(|e| format!("`{key}` = \"{src}\": {e}"))
}

fn number(x: &Json, key: &str) -> Result<f64, String> {
    x.as_f64().ok_or_else(|| format!("`{key}`: a list of numbers, or a list of such lists"))
}

/// The value of a set key: a vector for one set, a cell for several.
fn sets_value(it: &mut Interpreter, key: &str, v: &Json) -> Result<Option<Value>, String> {
    Ok(match v {
        Json::String(s) if s.trim().is_empty() => None,
        Json::String(s) => Some(eval(it, key, s)?),
        Json::Array(items) if items.is_empty() => None,
        Json::Array(items) if items.iter().all(|x| x.is_array()) => {
            let sets = items
                .iter()
                .map(|s| Ok(Value::Num(Matrix::row_vec(s.as_array().into_iter().flatten().map(|x| number(x, key)).collect::<Result<_, String>>()?))))
                .collect::<Result<Vec<_>, String>>()?;
            Some(Value::Cell(Rc::new(CellArray::row(sets))))
        }
        Json::Array(items) => Some(Value::Num(Matrix::row_vec(items.iter().map(|x| number(x, key)).collect::<Result<_, _>>()?))),
        Json::Number(x) => Some(Value::scalar(x.as_f64().unwrap_or(0.0))),
        _ => return Err(format!("`{key}`: a list of edge or face numbers, a list of such lists, or an expression")),
    })
}

fn points_value(it: &mut Interpreter, v: &Json) -> Result<Option<Value>, String> {
    Ok(match v {
        Json::String(s) if s.trim().is_empty() => None,
        Json::String(s) => Some(eval(it, "output_points", s)?),
        Json::Array(p) if p.is_empty() => None,
        Json::Array(p) => {
            let mut data = Vec::with_capacity(2 * p.len());
            for q in p {
                match q.as_array().map(|q| q.as_slice()) {
                    Some([x, y]) => data.extend([number(x, "output_points")?, number(y, "output_points")?]),
                    _ => return Err("`output_points`: a list of [x, y] points".into()),
                }
            }
            Some(Value::Num(Matrix::new(2, p.len(), data)))
        }
        _ => return Err("`output_points`: a list of [x, y] points or an expression of a 2×n matrix".into()),
    })
}

fn reduced<'a>(it: &mut Interpreter, get: &impl Fn(&str) -> Option<&'a Json>) -> Result<(Rows, Rows, Rows, Rows), String> {
    let model = match get("pde") {
        Some(Json::String(s)) if !s.trim().is_empty() => eval(it, "pde", s)?,
        _ => return Err("`pde`: the name (or an expression) of the PDE model, built by the model's init code with createpde".into()),
    };
    let mut args = vec![model];
    let mut add = |opt: &str, v: Option<Value>| {
        if let Some(v) = v {
            args.push(Value::Str(opt.into()));
            args.push(v);
        }
    };
    for (opt, key) in &SETS[..3] {
        let v = get(key).map(|v| sets_value(it, key, v)).transpose()?.flatten();
        add(opt, v);
    }
    let v = get("output_points").map(|v| points_value(it, v)).transpose()?.flatten();
    add("OutputPoints", v);
    for (opt, key) in &SETS[3..] {
        let v = get(key).map(|v| sets_value(it, key, v)).transpose()?.flatten();
        add(opt, v);
    }
    match get("modes") {
        None => {}
        Some(Json::String(s)) => {
            let v = eval(it, "modes", s)?;
            add("Modes", Some(v));
        }
        Some(x) => add("Modes", Some(Value::scalar(number(x, "modes")?))),
    }
    match get("static_correction") {
        None => {}
        Some(Json::Bool(b)) => add("StaticCorrection", Some(Value::Bool(Matrix::scalar(*b as u8 as f64)))),
        Some(Json::String(s)) => {
            let v = eval(it, "static_correction", s)?;
            add("StaticCorrection", Some(v));
        }
        Some(_) => return Err("`static_correction`: true or false".into()),
    }
    let sys = it.call_named("pdeReduce", args, 1).map_err(|e| e.message)?.into_iter().next().ok_or("pdeReduce gave no result")?;
    let abcd = it.call_named("ssdata", vec![sys], 4).map_err(|e| e.message)?;
    let [a, b, c, d] = abcd.as_slice() else { return Err("ssdata gave no matrices".into()) };
    Ok((mat_rows(a)?, mat_rows(b)?, mat_rows(c)?, mat_rows(d)?))
}

/// How many sets a key gives without evaluating anything (an expression counts as one).
fn count_sets(v: Option<&Json>) -> usize {
    match v {
        None | Some(Json::Null) => 0,
        Some(Json::String(s)) => usize::from(!s.trim().is_empty()),
        Some(Json::Array(items)) if items.is_empty() => 0,
        Some(Json::Array(items)) if items.iter().all(|x| x.is_array()) => items.len(),
        Some(_) => 1,
    }
}

fn structural<'a>(get: &impl Fn(&str) -> Option<&'a Json>) -> (Rows, Rows, Rows, Rows) {
    let m = SETS[..3].iter().map(|(_, k)| count_sets(get(k))).sum::<usize>().max(1);
    let p = (count_sets(get("output_points")) + SETS[3..].iter().map(|(_, k)| count_sets(get(k))).sum::<usize>()).max(1);
    let n = get("modes").and_then(|x| x.as_f64()).filter(|r| *r >= 1.0 && *r <= 200.0).unwrap_or(20.0) as usize;
    let z = |r: usize, c: usize| vec![vec![0.0; c]; r];
    (z(n, n), z(n, m), z(p, n), z(p, m))
}
