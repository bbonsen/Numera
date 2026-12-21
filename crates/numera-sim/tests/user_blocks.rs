//! Workspace parameters, data playback, script blocks and state machines.

use numera_core::Interpreter;
use numera_sim::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

/// Value of a signal at the first output time ≥ t (after both sides of an event).
fn at(r: &SimResult, name: &str, t: f64) -> f64 {
    let k = r.t.iter().rposition(|&x| x <= t + 1e-9).unwrap();
    r.signals[name][k]
}

#[test]
fn parameters_can_be_workspace_expressions() {
    let literal = sim(r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[
        {"id":"u","type":"step","time":0.1},{"id":"g","type":"gain","k":3},
        {"id":"p","type":"transfer_fn","num":[1],"den":[0.5,1]},{"id":"y","type":"outport"}],
        "connections":[["u","g"],["g","p"],["p","y"]]}"#);
    // from the model's init code
    let init = sim(r#"{"name":"m","dt":0.01,"t_end":1,"init":"K = 3; tau = 0.25;","blocks":[
        {"id":"u","type":"step","time":0.1},{"id":"g","type":"gain","k":"K"},
        {"id":"p","type":"transfer_fn","num":[1],"den":"[2*tau 1]"},{"id":"y","type":"outport"}],
        "connections":[["u","g"],["g","p"],["p","y"]]}"#);
    assert_eq!(literal.signals, init.signals);
    // from a caller's workspace
    let mut it = Interpreter::new();
    it.eval("K = 3; tau = 0.25;").unwrap();
    let m = load_model_with(
        r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[
        {"id":"u","type":"step","time":0.1},{"id":"g","type":"gain","k":"K"},
        {"id":"p","type":"transfer_fn","num":[1],"den":"[2*tau 1]"},{"id":"y","type":"outport"}],
        "connections":[["u","g"],["g","p"],["p","y"]]}"#,
        Some(&mut it),
    )
    .unwrap();
    assert_eq!(simulate(&m).unwrap().signals, literal.signals);
    // a missing variable names the block and the parameter
    let e = parse_model(r#"{"name":"m","t_end":1,"blocks":[{"id":"g","type":"gain","k":"Kp"}],"connections":[]}"#).unwrap_err();
    assert!(e.contains("g: parameter `k`") && e.contains("Kp"), "{e}");
    // the language's simulate() sees the workspace
    let dir = std::env::temp_dir().join(format!("numera_ws_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ws.nmodel.json");
    std::fs::write(&path, r#"{"name":"ws","dt":0.1,"t_end":1,"blocks":[{"id":"c","type":"constant","value":"[a b]"},{"id":"y","type":"outport"}],"connections":[["c","y"]]}"#).unwrap();
    let mut it = Interpreter::new();
    register(&mut it);
    let out = it.eval(&format!("a = 2; b = 5; [t, y] = simulate(\"{}\"); v = y(end, :)", path.display())).unwrap();
    assert!(out.contains('2') && out.contains('5'), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn from_workspace_interpolates_and_holds() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&r#"{"name":"d","dt":0.05,"t_end":3,"solver":"SOLVER","init":"D = [0 0 10; 1 2 20; 2 -2 30];","blocks":[
            {"id":"lin","type":"from_workspace","data":"D"},
            {"id":"prev","type":"from_workspace","data":"D","interp":"previous"},
            {"id":"area","type":"integrator"},{"id":"dm","type":"demux"},
            {"id":"y_lin","type":"outport"},{"id":"y_prev","type":"outport"},{"id":"y_area","type":"outport"}],
            "connections":[["lin","y_lin"],["prev","dm"],["dm:1","y_prev"],["lin","area"],["area","y_area"]]}"#
            .replace("SOLVER", solver));
        assert!((at(&r, "y_lin[1]", 0.5) - 1.0).abs() < 1e-12);
        assert!((at(&r, "y_lin[2]", 1.5) - 25.0).abs() < 1e-12);
        // clipped after the last time
        assert!((at(&r, "y_lin[1]", 2.8) + 2.0).abs() < 1e-12);
        assert_eq!(at(&r, "y_prev", 0.95), 0.0);
        assert_eq!(at(&r, "y_prev", 1.0), 2.0);
        assert_eq!(at(&r, "y_prev", 2.5), -2.0);
        // ∫ of the first column: 1 over 0..1 (0 → 2), 0 over 1..2 (2 → −2), then −2 per second
        let a2 = at(&r, "y_area[1]", 2.0);
        let a3 = at(&r, "y_area[1]", 3.0);
        assert!((a2 - 1.0).abs() < 1e-6 && (a3 + 1.0).abs() < 1e-6, "{solver}: {a2} {a3}");
    }
}

#[test]
fn from_file_reads_csv_relative_to_the_model() {
    let dir = std::env::temp_dir().join(format!("numera_ff_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("log.csv"), "time,speed\n0,0\n1,10\n2,10\n").unwrap();
    let path = dir.join("m.nmodel.json");
    std::fs::write(&path, r#"{"name":"f","dt":0.1,"t_end":2,"blocks":[{"id":"src","type":"from_file","file":"log.csv"},{"id":"y","type":"outport"}],"connections":[["src","y"]]}"#).unwrap();
    let m = load_model(path.to_str().unwrap()).unwrap();
    let r = simulate(&m).unwrap();
    assert!((at(&r, "y", 0.5) - 5.0).abs() < 1e-12);
    assert_eq!(at(&r, "y", 1.7), 10.0);
    // the data is not written back into model files
    assert!(!serde_json::to_string(&m).unwrap().contains("\"data\""));
    let _ = std::fs::remove_dir_all(&dir);
    let e = parse_model(r#"{"name":"f","t_end":1,"blocks":[{"id":"src","type":"from_file","file":"/nonexistent/x.csv"}],"connections":[]}"#)
        .and_then(|m| Compiled::new(&m).map(|_| ()))
        .unwrap_err();
    assert!(e.contains("src: cannot read"), "{e}");
}

#[test]
fn script_blocks_compute_with_numera_code() {
    for solver in ["euler", "rk4", "dopri45", "rosenbrock", "rodas4"] {
        let r = sim(&r#"{"name":"s","dt":0.01,"t_end":1,"solver":"SOLVER","blocks":[
            {"id":"u","type":"sine","frequency":1},
            {"id":"f","type":"script","inputs":["a"],"outputs":["sq","lin"],"params":{"K":[1,2]},
             "output_widths":[1,2],"code":"sq = a^2;\nlin = K' * a + t;"},
            {"id":"x","type":"integrator"},
            {"id":"y_sq","type":"outport"},{"id":"y_lin","type":"outport"},{"id":"y_x","type":"outport"}],
            "connections":[["u","f"],["f:1","y_sq"],["f:2","y_lin"],["f:1","x"],["x","y_x"]]}"#
            .replace("SOLVER", solver));
        for (k, &t) in r.t.iter().enumerate() {
            let a = (2.0 * std::f64::consts::PI * t).sin();
            assert!((r.signals["y_sq"][k] - a * a).abs() < 1e-12);
            assert!((r.signals["y_lin[2]"][k] - (2.0 * a + t)).abs() < 1e-12);
        }
        // ∫ sin² over one period = 1/2
        let x = *r.signals["y_x"].last().unwrap();
        assert!((x - 0.5).abs() < 2e-4, "{solver}: {x}");
    }
}

#[test]
fn sampled_script_blocks_keep_state() {
    let r = sim(r#"{"name":"s","dt":0.01,"t_end":1,"blocks":[
        {"id":"u","type":"ramp"},
        {"id":"f","type":"script","inputs":["u"],"outputs":["n","peak"],"state":{"count":0,"best":-1},"ts":0.1,
         "code":"count = count + 1;\nbest = max(best, u);\nn = count;\npeak = best;"},
        {"id":"y_n","type":"outport"},{"id":"y_p","type":"outport"}],
        "connections":[["u","f"],["f:1","y_n"],["f:2","y_p"]]}"#);
    assert_eq!(at(&r, "y_n", 0.05), 1.0);
    assert_eq!(at(&r, "y_n", 0.95), 10.0);
    assert_eq!(at(&r, "y_n", 1.0), 11.0);
    assert!((at(&r, "y_p", 0.55) - 0.5).abs() < 1e-12);
}

#[test]
fn script_errors_are_reported() {
    let run = |code: &str, extra: &str| {
        parse_model(&format!(
            r#"{{"name":"s","dt":0.1,"t_end":1,"blocks":[{{"id":"u","type":"constant","value":1}},
            {{"id":"f","type":"script","code":{code:?}{extra}}},{{"id":"y","type":"outport"}}],"connections":[["u","f"],["f","y"]]}}"#
        ))
        .and_then(|m| simulate(&m))
        .unwrap_err()
    };
    let e = run("y = u + missing;", "");
    assert!(e.starts_with("f: ") && e.contains("missing"), "{e}");
    let e = run("y = [u u];", "");
    assert!(e.contains("output `y` must have 1 element"), "{e}");
    let e = run("y = u;", r#","state":{"n":0}"#);
    assert!(e.contains("needs a sample time"), "{e}");
    let e = run("y = (u;", "");
    assert!(e.starts_with("f: code"), "{e}");
    let e = run("y = u;", r#","inputs":["t"]"#);
    assert!(e.contains("reserved"), "{e}");
}

/// A ramp drives A → B (guard), B → C (after 0.2 s), an internal `every` action in C, and
/// an event (a step) back to A.
const CHART: &str = r#"{"name":"c","dt":0.01,"t_end":2,"solver":"SOLVER","blocks":[
    {"id":"u","type":"ramp"},{"id":"go","type":"step","time":1.5},
    {"id":"sm","type":"chart","inputs":["u"],"outputs":["n","k"],"state_output":true,
     "events":[{"name":"back","trigger":"rising"}],"variables":{"m":0},
     "states":[{"name":"A","entry":"k = k + 1;"},{"name":"B"},{"name":"C","entry":"m = m + 10;"}],
     "transitions":[
        {"from":"A","to":"B","guard":"u > 0.5"},
        {"from":"B","to":"C","after":0.2},
        {"from":"C","to":"C","every":0.1,"action":"n = n + 1;"},
        {"from":"C","to":"A","event":"back"}]},
    {"id":"y_n","type":"outport"},{"id":"y_k","type":"outport"},{"id":"y_s","type":"outport"}],
    "connections":[["u","sm:1"],["go","sm:2"],["sm:1","y_n"],["sm:2","y_k"],["sm:3","y_s"]]}"#;

#[test]
fn chart_transitions_follow_guards_timers_and_events() {
    for solver in ["rk4", "euler", "dopri45"] {
        let r = sim(&CHART.replace("SOLVER", solver));
        let mut changes = Vec::new();
        let s = &r.signals["y_s"];
        for k in 1..s.len() {
            if s[k] != s[k - 1] {
                changes.push(((r.t[k] * 100.0).round() / 100.0, s[k]));
            }
        }
        assert_eq!(changes, vec![(0.51, 2.0), (0.71, 3.0), (1.5, 1.0), (1.51, 2.0), (1.71, 3.0)], "{solver}");
        // every 0.1 s in C: 0.81 … 1.41 (7 times), then 1.81 and 1.91
        assert_eq!(*r.signals["y_n"].last().unwrap(), 9.0, "{solver}");
        assert_eq!(*r.signals["y_k"].last().unwrap(), 2.0, "{solver}");
    }
}

#[test]
fn chart_errors_are_reported() {
    let check = |states: &str, trans: &str, want: &str| {
        let json = format!(
            r#"{{"name":"c","t_end":1,"blocks":[{{"id":"u","type":"constant","value":1}},{{"id":"sm","type":"chart","inputs":["u"],"outputs":["y"],
            "states":{states},"transitions":{trans}}}],"connections":[["u","sm"]]}}"#
        );
        let e = parse_model(&json).and_then(|m| Compiled::new(&m).map(|_| ())).unwrap_err();
        assert!(e.contains(want), "{e} (wanted {want})");
    };
    check(r#"[{"name":"A"}]"#, r#"[{"from":"A","to":"Z"}]"#, "no state named `Z`");
    check(r#"[{"name":"A"},{"name":"A"}]"#, "[]", "unique");
    check(r#"[{"name":"A","entry":"u = 2;"}]"#, "[]", "assigns to `u`");
    check(r#"[{"name":"A"}]"#, r#"[{"from":"A","to":"A","event":"go"}]"#, "no event named `go`");
    check(r#"[{"name":"A"}]"#, r#"[{"from":"A","to":"A","guard":"y = 1"}]"#, "one expression");
    check("[]", "[]", "at least one state");
}

#[test]
fn user_blocks_survive_a_json_round_trip() {
    let m = parse_model(&CHART.replace("SOLVER", "rk4")).unwrap();
    let again = parse_model(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(m, again);
}

#[test]
fn block_sizes_are_kept_and_do_not_matter_to_the_simulator() {
    let src = r#"{"name":"m","dt":0.1,"t_end":1.0,"blocks":[
        {"id":"c","pos":[10,20],"size":[200,90],"type":"constant","value":2},
        {"id":"g","type":"gain","k":3},
        {"id":"y","type":"outport"}],"connections":[["c","g"],["g","y"]]}"#;
    let m = parse_model(src).unwrap();
    assert_eq!(m.blocks[0].size, Some([200.0, 90.0]));
    let text = serde_json::to_string(&m).unwrap();
    assert_eq!(text.matches("size").count(), 1, "{text}");
    assert_eq!(parse_model(&text).unwrap(), m);
    let mut plain = m.clone();
    plain.blocks[0].size = None;
    assert_eq!(numera_sim::generate_c(&m).unwrap().files, numera_sim::generate_c(&plain).unwrap().files);
}

#[test]
fn round_blocks_keep_their_shape_and_simulate_the_same() {
    let src = r#"{"name":"m","dt":0.1,"t_end":1.0,"blocks":[
        {"id":"c","type":"constant","value":2},
        {"id":"s","type":"sum","signs":"+-","shape":"circle","second_in":"top"},
        {"id":"g","type":"gain","k":3,"shape":"triangle","rotation":90},
        {"id":"y","type":"outport"}],"connections":[["c","s:1"],["c","s:2"],["s","g"],["g","y"]]}"#;
    let m = parse_model(src).unwrap();
    assert_eq!((m.blocks[1].shape.as_deref(), m.blocks[1].second_in.as_deref()), (Some("circle"), Some("top")));
    let text = serde_json::to_string(&m).unwrap();
    assert_eq!(parse_model(&text).unwrap(), m);
    let mut plain = m.clone();
    for b in &mut plain.blocks {
        b.shape = None;
        b.second_in = None;
        b.rotation = None;
    }
    assert_eq!(numera_sim::generate_c(&m).unwrap().files, numera_sim::generate_c(&plain).unwrap().files);
    // the expression resolver leaves them alone
    let v: serde_json::Value = serde_json::from_str(src).unwrap();
    assert!(numera_sim::prepare_model(&v, None, None).is_ok());
}
