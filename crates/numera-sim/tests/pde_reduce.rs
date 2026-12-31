//! A 2-D heat model reduced by `pdeReduce` running in the simulator's `state_space` block, its
//! matrices from the model's init script: it settles to the PDE's steady state.

use numera_sim::*;

#[test]
fn a_reduced_pde_runs_in_a_state_space_block() {
    // the unit square, left edge held at the first input, a flux (the second) into the right edge:
    // u = w1 + w2·x at steady state, so u(0.5, 0.5) = 1 + 2·0.5 = 2 and the right edge 3
    let init = r#"
        m = createpde(); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
        generateMesh(m, "Hmax", 0.15, "GeometricOrder", "linear");
        specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        [A, B, C, D] = ssdata(pdeReduce(m, "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "OutputEdges", 2, "Modes", 10));
    "#;
    let m = parse_model(&serde_json::json!({
        "name": "plate", "dt": 0.001, "t_end": 6, "solver": "rk4", "init": init,
        "blocks": [
            {"id": "w1", "type": "constant", "value": 1}, {"id": "w2", "type": "constant", "value": 2},
            {"id": "mux", "type": "mux", "inputs": 2},
            {"id": "plate", "type": "state_space", "a": "A", "b": "B", "c": "C", "d": "D"},
            {"id": "y", "type": "outport"}
        ],
        "connections": [["w1", "mux:1"], ["w2", "mux:2"], ["mux", "plate"], ["plate", "y"]]
    }).to_string())
    .unwrap();
    let r = simulate(&m).unwrap();
    let mid = *r.signals["y[1]"].last().unwrap();
    let right = *r.signals["y[2]"].last().unwrap();
    assert!((mid - 2.0).abs() < 1e-3 && (right - 3.0).abs() < 1e-3, "{mid} {right}");
}
