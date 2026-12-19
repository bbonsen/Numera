//! Simulation tests and a software-in-the-loop check: the generated C, compiled with the
//! host C compiler, must reproduce the simulator's outputs.

use numera_sim::*;
use std::process::Command;

const FIRST_ORDER: &str = r#"{
  "name": "lag", "dt": 0.01, "t_end": 2.0,
  "blocks": [
    {"id": "u", "type": "constant", "value": 1.0},
    {"id": "g", "type": "transfer_fn", "num": [1], "den": [0.5, 1]},
    {"id": "y", "type": "outport"}
  ],
  "connections": [["u", "g"], ["g", "y"]]
}"#;

#[test]
fn first_order_step_matches_analytic() {
    let r = simulate(&parse_model(FIRST_ORDER).unwrap()).unwrap();
    let y = &r.signals["y"];
    for (t, v) in r.t.iter().zip(y) {
        let exact = 1.0 - (-t / 0.5f64).exp();
        assert!((v - exact).abs() < 1e-8, "t={t} y={v} exact={exact}");
    }
}

#[test]
fn closed_loop_motor_settles() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nmodel.json")).unwrap();
    let r = simulate(&parse_model(&text).unwrap()).unwrap();
    let speed = r.signals["speed"].last().copied().unwrap();
    assert!((speed - 100.0).abs() < 1.0, "final speed {speed}");
    assert!(r.signals["voltage"].iter().all(|v| v.abs() <= 12.0 + 1e-12));
}

#[test]
fn algebraic_loop_is_reported() {
    let m = parse_model(r#"{"name":"bad","t_end":1,"blocks":[
        {"id":"a","type":"gain","k":2},{"id":"b","type":"gain","k":0.5}],
        "connections":[["a","b"],["b","a"]]}"#).unwrap();
    let e = Compiled::new(&m).unwrap_err();
    assert!(e.contains("algebraic loop"), "{e}");
}

#[test]
fn generated_c_matches_simulation() {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    let Some(cc) = cc else {
        eprintln!("no C compiler found; skipping SIL test");
        return;
    };
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nmodel.json")).unwrap();
    let model = parse_model(&text).unwrap();
    let sim = simulate(&model).unwrap();
    let code = generate_c(&model).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_sil_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let exe = dir.join("model_test");
    let st = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"])
        .arg(&exe)
        .arg(dir.join("main.c"))
        .arg(dir.join("motor_speed.c"))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(st.status.success(), "C compile failed:\n{}", String::from_utf8_lossy(&st.stderr));
    let out = Command::new(&exe).output().unwrap();
    let csv = String::from_utf8(out.stdout).unwrap();
    let rows: Vec<Vec<f64>> = csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect();
    assert_eq!(rows.len(), sim.t.len() - 1);
    for (k, row) in rows.iter().enumerate() {
        let v = sim.signals["voltage"][k];
        assert!((row[1] - v).abs() < 1e-9, "step {k}: C {} vs sim {v}", row[1]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
