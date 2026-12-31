//! Signal builder, random numbers, derivative, limited integrator, variable delay, XY scope,
//! terminator and the to_workspace / to_file sinks.

use numera_sim::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

fn at(r: &SimResult, name: &str, t: f64) -> f64 {
    let k = r.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap_or_else(|| panic!("no time {t}"));
    r.signals[name][k]
}

#[test]
fn signal_builder_draws_lines_and_jumps() {
    let r = sim(r#"{"name":"sb","dt":0.01,"t_end":3,"blocks":[
        {"id":"g","type":"signal_builder","time":[0,1,1,2,3],"values":[0,2,5,5,1]},
        {"id":"v","type":"signal_builder","time":[0,2],"values":[[0,4],[1,1]]},
        {"id":"y","type":"outport"},{"id":"w","type":"outport"}],
        "connections":[["g","y"],["v","w"]]}"#);
    assert!((at(&r, "y", 0.5) - 1.0).abs() < 1e-6);
    assert!((at(&r, "y", 1.5) - 5.0).abs() < 1e-9);
    assert!((at(&r, "y", 2.5) - 3.0).abs() < 1e-9);
    assert!((at(&r, "w[1]", 1.0) - 2.0).abs() < 1e-9);
    assert!((at(&r, "w[2]", 1.0) - 1.0).abs() < 1e-9);
    let e = Compiled::new(&parse_model(r#"{"name":"sb","t_end":1,"blocks":[{"id":"g","type":"signal_builder","time":[0,1],"values":[1,2,3]},{"id":"y","type":"outport"}],"connections":[["g","y"]]}"#).unwrap()).unwrap_err();
    assert!(e.contains("one value per time point"), "{e}");
}

#[test]
fn random_numbers_are_repeatable_held_and_distributed() {
    let model = r#"{"name":"rnd","dt":0.01,"t_end":200,"blocks":[
        {"id":"n","type":"random_number","mean":1,"variance":4,"seed":7},
        {"id":"u","type":"random_number","distribution":"uniform","min":2,"max":3,"seed":7,"ts":0.05},
        {"id":"y","type":"outport"},{"id":"z","type":"outport"}],
        "connections":[["n","y"],["u","z"]]}"#;
    let (a, b) = (sim(model), sim(model));
    assert_eq!(a.signals, b.signals);
    let y = &a.signals["y"];
    let n = y.len() as f64;
    let mean = y.iter().sum::<f64>() / n;
    let var = y.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    assert!((mean - 1.0).abs() < 0.05, "mean {mean}");
    assert!((var - 4.0).abs() < 0.15, "variance {var}");
    let z = &a.signals["z"];
    assert!(z.iter().all(|v| (2.0..3.0).contains(v)));
    // held for 5 steps of dt between samples
    assert!(z[..5].iter().all(|v| *v == z[0]) && z[5] != z[0]);
    let other = sim(&model.replace("\"seed\":7,\"ts\"", "\"seed\":8,\"ts\""));
    assert_ne!(other.signals["z"], a.signals["z"]);
}

#[test]
fn derivative_of_a_ramp_and_a_sine() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&format!(r#"{{"name":"d","dt":0.001,"t_end":2,"solver":"{solver}","blocks":[
            {{"id":"r","type":"ramp","slope":3}},{{"id":"s","type":"sine","frequency":0.5}},
            {{"id":"dr","type":"derivative"}},{{"id":"ds","type":"derivative"}},
            {{"id":"y","type":"outport"}},{{"id":"z","type":"outport"}}],
            "connections":[["r","dr"],["s","ds"],["dr","y"],["ds","z"]]}}"#));
        assert_eq!(r.signals["y"][0], 0.0);
        assert!((at(&r, "y", 1.0) - 3.0).abs() < 1e-6, "{solver}: {}", at(&r, "y", 1.0));
        let w = std::f64::consts::PI;
        assert!((at(&r, "z", 1.5) - w * (w * 1.5).cos()).abs() < 5e-3, "{solver}: {}", at(&r, "z", 1.5));
    }
}

#[test]
fn limited_integrator_stops_at_its_limits_and_resets() {
    for solver in ["rk4", "euler", "dopri45"] {
        let r = sim(&format!(r#"{{"name":"li","dt":0.001,"t_end":3,"solver":"{solver}","blocks":[
            {{"id":"u","type":"step","time":1,"before":1,"after":-1}},
            {{"id":"ramp","type":"ramp","slope":1}},{{"id":"t0","type":"constant","value":2.5}},
            {{"id":"rst","type":"sum","signs":"+-"}},
            {{"id":"x0","type":"constant","value":-0.2}},
            {{"id":"i","type":"limited_integrator","x0":0,"lower":-0.4,"upper":0.5,"reset":"rising"}},
            {{"id":"y","type":"outport"}}],
            "connections":[["ramp","rst"],["t0","rst:2"],["u","i"],["rst","i:2"],["x0","i:3"],["i","y"]]}}"#));
        let y = &r.signals["y"];
        assert!(y.iter().all(|v| (-0.4 - 1e-12..=0.5 + 1e-12).contains(v)), "{solver}");
        assert!((at(&r, "y", 0.9) - 0.5).abs() < 1e-9, "{solver}");
        // no wind-up: it leaves the upper limit as soon as the input turns
        assert!((at(&r, "y", 1.25) - 0.25).abs() < 1e-3, "{solver}: {}", at(&r, "y", 1.25));
        assert!((at(&r, "y", 2.4) + 0.4).abs() < 1e-9, "{solver}");
        // reset to -0.2, then down again to the lower limit
        assert!((at(&r, "y", 2.6) + 0.3).abs() < 2e-3, "{solver}: {}", at(&r, "y", 2.6));
    }
    let e = Compiled::new(&parse_model(r#"{"name":"li","t_end":1,"blocks":[{"id":"c","type":"constant","value":1},{"id":"i","type":"integrator","lower":1,"upper":0},{"id":"y","type":"outport"}],"connections":[["c","i"],["i","y"]]}"#).unwrap()).unwrap_err();
    assert!(e.contains("lower limit"), "{e}");
}

#[test]
fn variable_delay_follows_its_delay_input_and_is_no_algebraic_loop() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&format!(r#"{{"name":"vd","dt":0.01,"t_end":3,"solver":"{solver}","blocks":[
            {{"id":"r","type":"ramp","slope":1}},
            {{"id":"d","type":"step","time":1.5,"before":0.5,"after":0.2}},
            {{"id":"vd","type":"variable_delay","max_delay":1,"initial":-1}},
            {{"id":"y","type":"outport"}}],
            "connections":[["r","vd"],["d","vd:2"],["vd","y"]]}}"#));
        assert!((at(&r, "y", 0.3) + 1.0).abs() < 1e-9, "{solver}");
        assert!((at(&r, "y", 1.2) - 0.7).abs() < 1e-6, "{solver}: {}", at(&r, "y", 1.2));
        assert!((at(&r, "y", 2.5) - 2.3).abs() < 1e-6, "{solver}: {}", at(&r, "y", 2.5));
    }
    // a loop through the delayed signal is fine
    let m = parse_model(r#"{"name":"loop","dt":0.01,"t_end":1,"blocks":[
        {"id":"c","type":"constant","value":1},{"id":"s","type":"sum","signs":"+-"},
        {"id":"d","type":"constant","value":0.1},{"id":"vd","type":"variable_delay","max_delay":0.5},
        {"id":"y","type":"outport"}],
        "connections":[["c","s"],["vd","s:2"],["s","vd"],["d","vd:2"],["vd","y"]]}"#).unwrap();
    simulate(&m).unwrap();
}

#[test]
fn xy_scope_terminator_and_saved_signals() {
    let dir = std::env::temp_dir().join(format!("numera_more_blocks_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.nsim");
    std::fs::write(&path, r#"{"name":"xy","dt":0.01,"t_end":1,"blocks":[
        {"id":"s","type":"sine","frequency":1},{"id":"c","type":"sine","frequency":1,"phase":1.5707963267948966},
        {"id":"xy","type":"xy_scope"},{"id":"t","type":"terminator"},
        {"id":"log","type":"to_workspace","name":"logged"},{"id":"f","type":"to_file"}],
        "connections":[["s","xy"],["c","xy:2"],["s","t"],["c","log"],["s","f"]]}"#).unwrap();
    let model = load_model(path.to_str().unwrap()).unwrap();
    let r = simulate(&model).unwrap();
    assert!(r.signals.contains_key("xy:x") && r.signals.contains_key("xy:y"));
    assert!(!r.signals.contains_key("t"));
    let c = Compiled::new(&model).unwrap();
    let figs = scope_figures(&c, &r, None, 0);
    assert_eq!(figs.len(), 1, "only the XY scope plots");
    assert_eq!(figs[0].series[0].x, r.signals["xy:x"]);
    let mut it = numera_core::Interpreter::new();
    let done = save_logged(&model, &r, Some(&mut it)).unwrap();
    assert_eq!(done.len(), 2, "{done:?}");
    let v = it.get_var("logged").expect("variable set");
    assert_eq!(v.size(), (r.t.len(), 2));
    let csv = std::fs::read_to_string(dir.join("f.csv")).unwrap();
    assert!(csv.starts_with("t,f\n0,0\n"), "{}", &csv[..40.min(csv.len())]);
    assert_eq!(csv.lines().count(), r.t.len() + 1);
    // the file plays back in a from_file block
    let back = sim(&format!(r#"{{"name":"back","dt":0.01,"t_end":1,"blocks":[{{"id":"ff","type":"from_file","file":"{}"}},{{"id":"y","type":"outport"}}],"connections":[["ff","y"]]}}"#, dir.join("f.csv").display().to_string().replace('\\', "/")));
    assert!((at(&back, "y", 0.25) - 1.0).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_blocks_linearize() {
    use numera_sim::linearize::*;
    let m = parse_model(r#"{"name":"lin","dt":0.01,"t_end":1,"blocks":[
        {"id":"u","type":"inport"},{"id":"d","type":"derivative","c":0.01},
        {"id":"i","type":"limited_integrator","lower":-1,"upper":1},
        {"id":"dl","type":"constant","value":0.2},{"id":"vd","type":"variable_delay"},
        {"id":"y","type":"outport"},{"id":"z","type":"outport"},{"id":"w","type":"outport"}],
        "connections":[["u","d"],["u","i"],["u","vd"],["dl","vd:2"],["d","y"],["i","z"],["vd","w"]],
        "linearization":[{"signal":"u","type":"input"},{"signal":"d","type":"output"},{"signal":"i","type":"output"},{"signal":"vd","type":"output"}]}"#).unwrap();
    let c = Compiled::new(&m).unwrap();
    let l = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    assert_eq!(l.outputs.len(), 3);
    assert!(l.notes.iter().any(|n| n.contains("fixed delay of 0.2")), "{:?}", l.notes);
}

#[test]
fn a_dashboard_is_the_editors_and_changes_nothing() {
    // the editor keeps its dashboard in the model; its texts are not expressions
    let json = r#"{ "name": "d", "t_end": 1, "dt": 0.5,
        "blocks": [{ "id": "c", "type": "constant", "value": 2 }, { "id": "y", "type": "outport" }],
        "connections": [["c", "y"]],
        "dashboard": { "widgets": [{ "id": "w1", "type": "dial", "x": 0, "y": 0, "w": 3, "h": 3, "signal": "c", "unit": "bar",
            "zones": [{ "from": 1, "color": "red" }] }, { "id": "w2", "type": "knob", "block": "c", "param": "value" }] } }"#;
    let r = sim(json);
    assert_eq!(at(&r, "y", 1.0), 2.0);
    assert_eq!(unknown_keys(&serde_json::from_str(json).unwrap()), Vec::<String>::new());
}
