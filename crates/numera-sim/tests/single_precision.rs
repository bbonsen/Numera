//! The newer kinds of model as C on a single-precision board (`"precision": "single"`, as the
//! STM32, Pico and ESP32 projects build it), against the simulator in double: the pneumatic
//! example (an implicit solver), a hydraulic network that needs Newton's method, and a PDE
//! reduced to a state-space model by `pdeReduce`. The C computes in float throughout: it
//! compiles with `-Werror=double-promotion`, as do the examples.

use numera_sim::*;
use std::process::Command;

/// A C compiler, or `None` (then the tests skip, unless `NUMERA_REQUIRE_CC` is set).
fn compiler() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    assert!(cc.is_some() || std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
    cc
}

/// `model` for a single-precision board (with live tuning or without).
fn on_single(model: &Model, tuning: bool) -> Model {
    let mut m = model.clone();
    m.target = Some(serde_json::from_value(serde_json::json!({"board": "nucleo_f446re", "precision": "single", "tuning": tuning})).unwrap());
    m
}

/// No float promoted to double anywhere in the model's C (and no other warning about it).
const FLOAT_ONLY: [&str; 2] = ["-Wdouble-promotion", "-Werror=double-promotion"];

/// The C of `model` built in float and run on this computer: the outports' names and one row per
/// step (time first). `None` without a C compiler.
fn run_in_float(model: &Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let cc = compiler()?;
    let code = generate_c(&on_single(model, false)).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_float_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("model_test");
    // the model's C in float throughout (the test program around it prints in double)
    let st = Command::new(cc).args(["-std=c99", "-O2", "-c"]).args(FLOAT_ONLY).arg(dir.join(&src)).arg("-o").arg(dir.join("model.o")).output().unwrap();
    assert!(st.status.success(), "{tag}: the C computes in double somewhere:\n{}", String::from_utf8_lossy(&st.stderr));
    let st = Command::new(cc).args(["-std=c99", "-O2", "-o"]).arg(&exe).arg(dir.join("main.c")).arg(dir.join("model.o")).arg("-lm").output().unwrap();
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
    let report = |e: &Vec<(String, f64)>| eprintln!("{tag}: largest differences {e:?}");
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
    .inspect(report)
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

/// Every example that can run with a fixed-step solver, as C for a single-precision board with
/// and without live tuning: float literals and float functions throughout, double only where it
/// is meant (time, lookup breakpoints, the derivative's memory, cast explicitly).
#[test]
fn every_example_computes_in_float() {
    let Some(cc) = compiler() else { return };
    let dir = std::env::temp_dir().join(format!("numera_float_examples_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut checked = 0;
    for e in std::fs::read_dir(examples).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "nsim") {
            continue;
        }
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v["solver"] = serde_json::json!("rk4");
        v.as_object_mut().unwrap().remove("target");
        let Ok(m) = parse_model(&v.to_string()) else { continue };
        for tuning in [false, true] {
            // models the C does not take (FMUs, hardware blocks without a board, …) are skipped
            let Ok(code) = generate_c(&on_single(&m, tuning)) else { continue };
            let (name, body) = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap();
            assert!(code.files.iter().any(|(n, h)| n.ends_with(".h") && h.contains("#define REAL_T float")), "{name}");
            let sub = dir.join(format!("{}_{tuning}", path.file_stem().unwrap().to_string_lossy()));
            std::fs::create_dir_all(&sub).unwrap();
            for (n, b) in &code.files {
                std::fs::write(sub.join(n), b).unwrap();
            }
            let st = Command::new(cc).args(["-std=c99", "-O2", "-c"]).args(FLOAT_ONLY).arg(sub.join(name)).arg("-o").arg(sub.join("m.o")).output().unwrap();
            assert!(st.status.success(), "{} (tuning {tuning}) computes in double somewhere:\n{}", path.display(), String::from_utf8_lossy(&st.stderr));
            assert!(!body.contains("sqrt(") && !body.contains(" pow("), "{name}");
            checked += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(checked >= 40, "only {checked} examples were checked");
}

/// A chart's timers after a long run in float: entry times are kept in double (`CT`), so at
/// t = 1e5 s (where float's step is 8 ms) `after(0.03)` still waits exactly 3 steps of 10 ms. The
/// model's own C is stepped 1e7 times by a small program that prints how long each state lasted
/// over the last 60 changes.
#[test]
fn chart_timers_keep_time_on_a_long_run_in_float() {
    let Some(cc) = compiler() else { return };
    let m = parse_model(
        r#"{"name":"blink","dt":0.01,"t_end":1,"blocks":[
         {"id":"c","type":"chart","outputs":["y"],"ts":0.01,
          "states":[{"name":"A","entry":"y = 0;"},{"name":"B","entry":"y = 1;"}],
          "transitions":[{"from":"A","to":"B","after":0.03},{"from":"B","to":"A","after":0.03}]},
         {"id":"o","type":"outport"}],"connections":[["c","o"]]}"#,
    )
    .unwrap();
    let code = generate_c(&on_single(&m, false)).unwrap();
    let (src, body) = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap();
    assert!(body.contains("static double CT["), "the entry times are not in double");
    let dir = std::env::temp_dir().join(format!("numera_float_timers_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, b) in &code.files {
        std::fs::write(dir.join(name), b).unwrap();
    }
    let main = r#"#include <stdio.h>
#include "blink.h"
int main(void) {
    unsigned long k, n = 10000000UL, last = 0, changes = 0;
    float prev = -1.0f;
    blink_init();
    for (k = 0; k < n; ++k) {
        blink_step();
        if (blink_Y.o != prev) {
            if (k > n - 1000 && changes < 60) { printf("%lu\n", k - last); ++changes; }
            prev = blink_Y.o; last = k;
        }
    }
    return blink_fault;
}
"#;
    std::fs::write(dir.join("timers_main.c"), main).unwrap();
    let exe = dir.join("timers");
    let st = Command::new(cc).args(["-std=c99", "-O2", "-c"]).args(FLOAT_ONLY).arg(dir.join(src)).arg("-o").arg(dir.join("model.o")).output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let st = Command::new(cc).args(["-std=c99", "-O2", "-o"]).arg(&exe).arg(dir.join("timers_main.c")).arg(dir.join("model.o")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "the C stopped");
    let runs: Vec<u64> = String::from_utf8(out.stdout).unwrap().lines().map(|l| l.trim().parse().unwrap()).collect();
    assert!(runs.len() > 20, "{runs:?}");
    assert!(runs.iter().all(|&r| r == 3), "each state should last 3 steps at t = 1e5 s: {runs:?}");
}
