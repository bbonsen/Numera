//! `block_picture`: the picture the block editor draws on a block. For a `pde2d` block, its PDE
//! model's mesh with the inputs and outputs marked (the PDE session's `reduce::picture`).
//!
//! The model's init code runs first, in the kernel's workspace, as `check_model` with `evaluate`
//! does: the editor asks only for a model that has run (trusted). The block's keys are read as the
//! simulator reads them (`numera-sim/src/pde2d.rs`): a list of numbers is one set, a list of lists
//! several, text an expression (a vector for one set, a cell array for several); points are
//! `[[x, y], …]` or an expression of a 2×n matrix.
use numera_core::pde::reduce::{picture, Input, Output, Spec};
use numera_core::{Interpreter, Value};
use serde_json::{json, Value as Json};

/// `{ svg }`, or `{ svg: null, reason }` for a block that has no picture.
pub fn block_picture(args: &Json, it: &mut Interpreter) -> Result<Json, String> {
    let block = args.get("block").and_then(Json::as_object).ok_or("missing `block`")?;
    if block.get("type").and_then(Json::as_str) != Some("pde2d") {
        return Ok(json!({ "svg": null, "reason": "only pde2d blocks have a picture" }));
    }
    let pde = match block.get("pde") {
        Some(Json::String(s)) if !s.trim().is_empty() => s.clone(),
        _ => return Ok(json!({ "svg": null, "reason": "the block names no PDE model" })),
    };
    if let Some(init) = args.get("model").and_then(|m| m.get("init")).and_then(Json::as_str).filter(|c| !c.trim().is_empty()) {
        it.eval(init).map_err(|e| format!("init code: {}", e.message))?;
    }
    let model = numera_sim::eval_expr(it, &pde).map_err(|e| format!("`pde` = \"{pde}\": {e}"))?;
    // equation 0 until the block names equations for its inputs and outputs
    let eq = |_: &str| 0;
    let mut spec = Spec { inputs: Vec::new(), outputs: Vec::new(), modes: 1, static_correction: false };
    for (key, make) in [("value_inputs", Input::Value as fn(Vec<usize>, usize) -> Input), ("flux_inputs", Input::Flux), ("source_inputs", Input::Source)] {
        for ids in sets(it, block.get(key), key)? {
            spec.inputs.push(make(ids, eq("equation")));
        }
    }
    for p in points(it, block.get("output_points"))? {
        spec.outputs.push(Output::Point(p, eq("equation")));
    }
    for (key, make) in [("output_edges", Output::BoundaryMean as fn(Vec<usize>, usize) -> Output), ("output_faces", Output::RegionMean)] {
        for ids in sets(it, block.get(key), key)? {
            spec.outputs.push(make(ids, eq("equation")));
        }
    }
    let svg = picture(&model, &spec).map_err(|e| e.message)?;
    Ok(json!({ "svg": svg }))
}

fn ids_of(v: &Value, key: &str) -> Result<Vec<usize>, String> {
    let m = v.to_matrix().map_err(|_| format!("`{key}`: edge or face numbers"))?;
    m.data.iter().map(|&x| if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize) } else { Err(format!("`{key}`: edge and face numbers are whole numbers from 1, not {x}")) }).collect()
}

/// The sets of a key: each a list of edge or face numbers.
fn sets(it: &mut Interpreter, v: Option<&Json>, key: &str) -> Result<Vec<Vec<usize>>, String> {
    let num = |x: &Json| x.as_f64().ok_or_else(|| format!("`{key}`: a list of numbers, or a list of such lists"));
    let whole = |x: f64| if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize) } else { Err(format!("`{key}`: edge and face numbers are whole numbers from 1, not {x}")) };
    Ok(match v {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::String(s)) if s.trim().is_empty() => Vec::new(),
        Some(Json::String(s)) => match numera_sim::eval_expr(it, s).map_err(|e| format!("`{key}` = \"{s}\": {e}"))? {
            Value::Cell(c) => c.data.iter().map(|x| ids_of(x, key)).collect::<Result<_, _>>()?,
            x => vec![ids_of(&x, key)?],
        },
        Some(Json::Array(items)) if items.is_empty() => Vec::new(),
        Some(Json::Array(items)) if items.iter().all(Json::is_array) => items
            .iter()
            .map(|s| s.as_array().into_iter().flatten().map(|x| num(x).and_then(whole)).collect::<Result<Vec<_>, String>>())
            .collect::<Result<_, _>>()?,
        Some(Json::Array(items)) => vec![items.iter().map(|x| num(x).and_then(whole)).collect::<Result<_, _>>()?],
        Some(Json::Number(x)) => vec![vec![whole(x.as_f64().unwrap_or(0.0))?]],
        Some(_) => return Err(format!("`{key}`: a list of edge or face numbers, a list of such lists, or an expression")),
    })
}

/// The output points: [x, y] (or [x, y, z]) each.
fn points(it: &mut Interpreter, v: Option<&Json>) -> Result<Vec<Vec<f64>>, String> {
    Ok(match v {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::String(s)) if s.trim().is_empty() => Vec::new(),
        Some(Json::String(s)) => {
            let m = numera_sim::eval_expr(it, s).map_err(|e| format!("`output_points` = \"{s}\": {e}"))?.to_matrix().map_err(|_| "`output_points`: a 2×n matrix of points".to_string())?;
            // one point per column, as the simulator reads it
            (0..m.cols).map(|c| (0..m.rows).map(|r| m.get(r, c)).collect()).collect()
        }
        Some(Json::Array(p)) => p
            .iter()
            .map(|q| q.as_array().map(|q| q.iter().filter_map(Json::as_f64).collect::<Vec<_>>()).filter(|q| q.len() == 2 || q.len() == 3).ok_or_else(|| "`output_points`: a list of [x, y] points".to_string()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`output_points`: a list of [x, y] points or an expression".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INIT: &str = "plate_model = createpde(); geometryFromEdges(plate_model, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(plate_model, \"Hmax\", 0.25, \"GeometricOrder\", \"linear\"); specifyCoefficients(plate_model, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0);";

    #[test]
    fn a_pde2d_block_gets_its_mesh_with_inputs_and_outputs() {
        let mut it = Interpreter::new();
        let block = json!({ "id": "plate", "type": "pde2d", "pde": "plate_model", "value_inputs": [[4]], "flux_inputs": "{2, [1 3]}", "output_points": [[0.5, 0.5]], "output_edges": [[2]] });
        let r = block_picture(&json!({ "model": { "name": "m", "init": INIT, "blocks": [] }, "block": block }), &mut it).unwrap();
        let svg = r["svg"].as_str().unwrap();
        assert!(svg.starts_with("<svg"), "{svg}");
        // three inputs numbered where they act, one point output
        assert!(svg.contains("y1"), "{svg}");
    }

    #[test]
    fn other_blocks_and_bad_keys() {
        let mut it = Interpreter::new();
        let r = block_picture(&json!({ "model": { "name": "m", "blocks": [] }, "block": { "id": "g", "type": "gain" } }), &mut it).unwrap();
        assert!(r["svg"].is_null());
        let r = block_picture(&json!({ "model": { "name": "m", "blocks": [] }, "block": { "id": "p", "type": "pde2d", "pde": "" } }), &mut it).unwrap();
        assert!(r["svg"].is_null());
        let e = block_picture(&json!({ "model": { "name": "m", "init": INIT, "blocks": [] }, "block": { "id": "p", "type": "pde2d", "pde": "plate_model", "value_inputs": [[0]] } }), &mut it).unwrap_err();
        assert!(e.contains("whole numbers from 1"), "{e}");
        let e = block_picture(&json!({ "model": { "name": "m", "blocks": [] }, "block": { "id": "p", "type": "pde2d", "pde": "no_such_model" } }), &mut it).unwrap_err();
        assert!(e.contains("no_such_model"), "{e}");
    }
}
