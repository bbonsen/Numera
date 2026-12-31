//! The newer kinds of model as C on a single-precision board (`REAL_T=float`, as the STM32,
//! Pico and ESP32 projects build it), against the simulator in double: the pneumatic example
//! (an implicit solver), a hydraulic network that needs Newton's method, and a PDE reduced to a
//! state-space model by `pdeReduce`.

use numera_sim::*;
use std::process::Command;

/// The C of `model` built in float and run on this computer: the outports' names and one row per
/// step (time first). `None` without a C compiler.
fn run_in_float(model: &Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return None;
    };
    let code = generate_c(model).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_float_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("model_test");
    let st = Command::new(cc).args(["-std=c99", "-O2", "-DREAL_T=float", "-o"]).arg(&exe).arg(dir.join("main.c")).arg(dir.join(&src)).arg("-lm").output().unwrap();
    assert!(st.status.success(), "C compile failed:\n{}", String::from_utf8_lossy(&st.stderr));
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    // a fault (singular matrix, Newton failed) is a failure here
    assert!(out.status.success(), "{tag}: the C stopped: {}", String::from_utf8_lossy(&out.stderr));
    let csv = String::from_utf8(out.stdout).unwrap();
    let header: Vec<String> = csv.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
    Some((header, csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect()))
}

/// The largest difference of each outport from the simulator, relative to its largest value.
fn float_error(model: &Model, tag: &str) -> Option<Vec<(String, f64)>> {
    let sim = simulate(model).unwrap();
    let (outs, rows) = run_in_float(model, tag)?;
    assert_eq!(rows.len(), sim.t.len() - 1, "{tag}");
    Some(
        outs.iter()
            .enumerate()
            .map(|(c, name)| {
                let s = &sim.signals[name];
                let size = s.iter().fold(1e-300f64, |a, v| a.max(v.abs()));
                let worst = rows.iter().enumerate().map(|(k, r)| (r[c + 1] - s[k]).abs() / size).fold(0.0, f64::max);
                (name.clone(), worst)
            })
            .collect(),
    )
}

/// The pneumatic example with ROS2: in float the Jacobian's difference step must suit float (a
/// step sized for double vanished, the matrix was singular and the C stopped at its first step).
#[test]
fn the_pneumatic_example_runs_in_float() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pneumatic_cylinder.nsim")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["solver"] = serde_json::json!("ros2");
    v["dt"] = serde_json::json!(1e-4);
    v["t_end"] = serde_json::json!(1.5);
    for b in v["blocks"].as_array_mut().unwrap() {
        if b["type"] == "scope" {
            b["type"] = serde_json::json!("outport");
        }
    }
    let m = parse_model(&v.to_string()).unwrap();
    let Some(err) = float_error(&m, "pneumatic") else { return };
    assert_eq!(err.len(), 4);
    // measured: rod 1e-5, pressures 1.5e-4, temperature 8e-5 of their largest values
    for (name, e) in &err {
        assert!(*e < 1e-3, "{name}: {e}");
    }
}

/// A network solved by Newton's method each step, in float: it converges (to float's
/// resolution, not double's) and follows the simulator.
#[test]
fn a_newton_network_runs_in_float() {
    let m = parse_model(
        r#"{"name":"orifices","dt":0.001,"t_end":0.5,"solver":"rk4","blocks":[
         {"id":"p0","type":"sine","amplitude":2e5,"frequency":2,"bias":1e6},
         {"id":"src","type":"SignalPressure"},{"id":"t1","type":"Tank"},{"id":"t2","type":"Tank"},
         {"id":"o1","type":"Orifice"},{"id":"o2","type":"Orifice"},{"id":"q","type":"FlowSensor"},{"id":"flow","type":"outport"}],
         "connections":[["p0","src"],["q","flow"]],
         "links":[["src.port_a","t1.port"],["src.port_b","o1.port_a"],["o1.port_b","o2.port_a"],["o2.port_b","q.port_a"],["q.port_b","t2.port"]]}"#,
    )
    .unwrap();
    assert!(generate_c(&m).unwrap().files.iter().any(|(_, b)| b.contains("Newton, damped")));
    let Some(err) = float_error(&m, "newton") else { return };
    assert!(err[0].1 < 1e-4, "{err:?}");
}

/// A 2-D heat model reduced by `pdeReduce` to 10 modes in a `state_space` block, in float.
#[test]
fn a_reduced_pde_runs_in_float() {
    let init = r#"
        m = createpde(); geometryFromEdges(m, decsg([3 4 0 1 1 0 0 0 1 1]'));
        generateMesh(m, "Hmax", 0.15, "GeometricOrder", "linear");
        specifyCoefficients(m, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
        [A, B, C, D] = ssdata(pdeReduce(m, "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "OutputEdges", 2, "Modes", 10));
    "#;
    let m = parse_model(
        &serde_json::json!({
            "name": "plate", "dt": 0.001, "t_end": 6, "solver": "rk4", "init": init,
            "blocks": [
                {"id": "w1", "type": "step", "time": 0.5, "before": 0, "after": 1}, {"id": "w2", "type": "constant", "value": 2},
                {"id": "mux", "type": "mux", "inputs": 2},
                {"id": "plate", "type": "state_space", "a": "A", "b": "B", "c": "C", "d": "D"},
                {"id": "y", "type": "outport"}
            ],
            "connections": [["w1", "mux:1"], ["w2", "mux:2"], ["mux", "plate"], ["plate", "y"]]
        })
        .to_string(),
    )
    .unwrap();
    let Some(err) = float_error(&m, "plate") else { return };
    // measured: 2.3e-5 of the largest value, at the end (float's rounding adds up slowly)
    for (name, e) in &err {
        assert!(*e < 1e-4, "{name}: {e}");
    }
}
