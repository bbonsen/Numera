//! Simulation tests and a software-in-the-loop check: the generated C, compiled with the
//! host C compiler, must reproduce the simulator's outputs.

use numera_sim::*;

mod common;
use common::charts::*;
use common::conditional;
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
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nsim")).unwrap();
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

/// Compile the generated C with the host compiler and run it; `None` if there is no compiler.
fn run_generated_c(model: &Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    let Some(cc) = cc else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        eprintln!("no C compiler found; skipping SIL test");
        return None;
    };
    let code = generate_c(model).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_sil_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("model_test");
    let st = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"])
        .arg(&exe)
        .arg(dir.join("main.c"))
        .arg(dir.join(&src))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(st.status.success(), "C compile failed:\n{}\n{}", String::from_utf8_lossy(&st.stderr), code.files[1].1);
    let out = Command::new(&exe).output().unwrap();
    let csv = String::from_utf8(out.stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let header: Vec<String> = csv.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
    Some((header, csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect()))
}

/// The C outports (in block order) must match the simulation at every step.
fn check_sil(model: &Model, tag: &str) {
    check_sil_within(model, tag, 1e-9);
}

/// `check_sil` with the difference allowed, as a part of each signal's size.
fn check_sil_within(model: &Model, tag: &str, tol: f64) {
    // the same with parameters that live tuning can change
    if model.target.is_none() {
        let target = serde_json::from_value(serde_json::json!({ "board": "nucleo_f446re", "tuning": true })).unwrap();
        check_sil_within(&Model { target: Some(target), ..model.clone() }, &format!("{tag}_tuning"), tol);
    }
    let sim = simulate(model).unwrap();
    let Some((outs, rows)) = run_generated_c(model, tag) else { return };
    assert!(!outs.is_empty());
    assert_eq!(rows.len(), sim.t.len() - 1);
    // the same arithmetic gives the same bits; another C library (Windows' against Rust's)
    // may round a function differently in the last bit, which a stiff model can grow: allow
    // `tol` (1e-9) of the signal's size
    let size: Vec<f64> = outs.iter().map(|name| sim.signals[name].iter().fold(1.0f64, |a, v| a.max(v.abs()))).collect();
    for (k, row) in rows.iter().enumerate() {
        for (c, name) in outs.iter().enumerate() {
            let v = sim.signals[name][k];
            assert!((row[c + 1] - v).abs() < tol * size[c], "{tag} step {k} `{name}`: C {} vs sim {v}", row[c + 1]);
        }
    }
}

#[test]
fn generated_c_matches_simulation() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nsim")).unwrap();
    check_sil(&parse_model(&text).unwrap(), "motor");
}

#[test]
fn generated_c_matches_simulation_digital_control_example() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/digital_control.nsim")).unwrap();
    check_sil(&parse_model(&text).unwrap(), "digital");
}

/// Multirate discrete blocks, discontinuities, an integrator reset and nested subsystems.
#[test]
fn generated_c_matches_simulation_all_block_kinds() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&r#"{"name":"everything","dt":0.002,"t_end":2,"solver":"SOLVER",
          "blocks":[
            {"id":"s","type":"sine","frequency":1.3,"amplitude":2},
            {"id":"st","type":"step","time":0.5,"before":-1,"after":2},
            {"id":"rp","type":"ramp","slope":0.5,"start":0.1},
            {"id":"a","type":"abs"},{"id":"sg","type":"sign"},
            {"id":"sw","type":"switch","threshold":0.3},
            {"id":"rl","type":"relay","on_point":0.8,"off_point":-0.4,"on_value":3,"off_value":-2},
            {"id":"sat","type":"saturation","lower":-1,"upper":1.5},
            {"id":"zoh","type":"zoh","ts":0.02},
            {"id":"dl","type":"unit_delay","x0":0.25,"ts":0.01},
            {"id":"di","type":"discrete_integrator","k":2,"x0":-1,"ts":0.05},
            {"id":"dtf","type":"discrete_tf","num":[0.5,0.2],"den":[1,-0.6,0.08],"ts":0.004},
            {"id":"pr","type":"product"},
            {"id":"saw","type":"integrator","reset":"rising"},
            {"id":"one","type":"constant","value":1},{"id":"zero","type":"constant","value":0},
            {"id":"trig","type":"sum","signs":"+-"},{"id":"lim","type":"constant","value":0.3},
            {"id":"sub","type":"subsystem","blocks":[
                {"id":"in","type":"inport"},
                {"id":"pid","type":"pid","kp":1,"ki":2,"kd":0.1},
                {"id":"plant","type":"transfer_fn","num":[1],"den":[0.2,1]},
                {"id":"inner","type":"subsystem","blocks":[
                    {"id":"u","type":"inport"},{"id":"g","type":"gain","k":0.5},{"id":"y","type":"outport"}],
                 "connections":[["u","g"],["g","y"]]},
                {"id":"e","type":"sum","signs":"+-"},
                {"id":"out","type":"outport"},{"id":"ctl","type":"outport"}],
             "connections":[["in","e:1"],["plant","e:2"],["e","pid"],["pid","inner"],["inner","plant"],["plant","out"],["pid","ctl"]]},
            {"id":"y1","type":"outport"},{"id":"y2","type":"outport"},{"id":"y3","type":"outport"},{"id":"y4","type":"outport"},
            {"id":"y5","type":"outport"},{"id":"y6","type":"outport"},{"id":"y7","type":"outport"},{"id":"y8","type":"outport"},
            {"id":"y9","type":"outport"},{"id":"y10","type":"outport"}],
          "connections":[
            ["s","a"],["s","sg"],["st","sw:1"],["s","sw:2"],["rp","sw:3"],["s","rl"],["s","sat"],
            ["sat","zoh"],["zoh","dl"],["s","di"],["rl","dtf"],["a","pr:1"],["dtf","pr:2"],
            ["one","saw:1"],["trig","saw:2"],["zero","saw:3"],["saw","trig:1"],["lim","trig:2"],
            ["sw","sub"],
            ["a","y1"],["sg","y2"],["sw","y3"],["rl","y4"],["zoh","y5"],["dl","y6"],["di","y7"],["pr","y8"],["saw","y9"],["sub:1","y10"]]}"#
            .replace("SOLVER", solver))
        .unwrap();
        check_sil(&m, solver);
        // the sawtooth resets every 0.3 s
        let r = simulate(&m).unwrap();
        assert!(r.signals["y9"].iter().all(|&v| (-1e-9..0.31).contains(&v)), "{solver}");
    }
}

#[test]
fn codegen_refuses_adaptive_solvers() {
    let mut m = parse_model(FIRST_ORDER).unwrap();
    m.solver = Solver::Dopri45;
    let e = generate_c(&m).err().unwrap();
    assert!(e.contains("fixed-step"), "{e}");
}

/// The newer blocks and vector signals: lookup tables, dead zone, quantizer, backlash, rate
/// limiter, pulse, min/max, relational and logic operators, mux/demux, element-wise vector
/// blocks, vector inports/outports and a MIMO state-space block.
#[test]
fn generated_c_matches_simulation_new_blocks_and_vectors() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&r#"{"name":"newblocks","dt":0.002,"t_end":3,"solver":"SOLVER",
          "blocks":[
            {"id":"s","type":"sine","frequency":0.7,"amplitude":3},
            {"id":"c","type":"sine","frequency":1.1,"amplitude":2,"phase":1},
            {"id":"lut","type":"lookup1d","breakpoints":[-2,-1,0.5,2],"table":[4,1,0,3]},
            {"id":"lutx","type":"lookup1d","breakpoints":[-1,0,1],"table":[-1,0,2],"extrap":"linear"},
            {"id":"lutn","type":"lookup1d","breakpoints":[-1,0,1],"table":[5,6,7],"interp":"nearest"},
            {"id":"lutp","type":"lookup1d","breakpoints":[-1,0,1],"table":[5,6,7],"interp":"previous"},
            {"id":"lut2","type":"lookup2d","row_breakpoints":[-2,0,2],"col_breakpoints":[-1,1],"table":[[1,2],[3,5],[0,-1]]},
            {"id":"dz","type":"dead_zone","start":-0.5,"end":1},
            {"id":"q","type":"quantizer","interval":0.25},
            {"id":"bl","type":"backlash","width":0.8,"x0":0.1},
            {"id":"rl","type":"rate_limiter","rising":2,"falling":-1,"ts":0.01},
            {"id":"pu","type":"pulse","amplitude":2,"period":0.4,"duty":0.3,"delay":0.1},
            {"id":"mn","type":"min_max","function":"min","inputs":2},
            {"id":"gt","type":"relational","op":">"},
            {"id":"lo","type":"logic","op":"xor"},
            {"id":"nt","type":"logic","op":"not"},
            {"id":"mx","type":"mux","inputs":3},
            {"id":"vg","type":"gain","k":[1,-2,0.5]},
            {"id":"vs","type":"saturation","lower":-1,"upper":1},
            {"id":"vi","type":"integrator","x0":[0,1,-1]},
            {"id":"vsum","type":"sum","signs":"+-"},
            {"id":"vmax","type":"min_max","function":"max"},
            {"id":"tot","type":"sum","signs":"+"},
            {"id":"vu","type":"inport","value":[0.3,-0.2]},
            {"id":"vd","type":"unit_delay","x0":[1,2,3],"ts":0.01},
            {"id":"dm","type":"demux","outputs":3},
            {"id":"mimo","type":"state_space","a":[[-1,0.5],[0,-2]],"b":[[1,0],[0.5,1]],"c":[[1,0],[0,1],[1,1]],"d":[[0,0],[0,0.1],[0,0]]},
            {"id":"ymimo","type":"outport"},{"id":"yvec","type":"outport"},{"id":"ydm","type":"outport"},
            {"id":"y1","type":"outport"},{"id":"y2","type":"outport"},{"id":"y3","type":"outport"},{"id":"y4","type":"outport"},
            {"id":"y5","type":"outport"},{"id":"y6","type":"outport"},{"id":"y7","type":"outport"},{"id":"y8","type":"outport"},
            {"id":"y9","type":"outport"},{"id":"y10","type":"outport"},{"id":"y11","type":"outport"},{"id":"y12","type":"outport"},
            {"id":"y13","type":"outport"},{"id":"y14","type":"outport"},{"id":"y15","type":"outport"},{"id":"y16","type":"outport"}],
          "connections":[
            ["s","lut"],["s","lutx"],["c","lutn"],["c","lutp"],["s","lut2:1"],["c","lut2:2"],
            ["s","dz"],["s","q"],["s","bl"],["s","rl"],["s","mn:1"],["c","mn:2"],["s","gt:1"],["c","gt:2"],
            ["gt","lo:1"],["pu","lo:2"],["pu","nt"],
            ["s","mx:1"],["c","mx:2"],["pu","mx:3"],["mx","vg"],["vg","vs"],["vs","vsum:1"],["vi","vsum:2"],["vsum","vi"],
            ["vi","vmax"],["vi","tot"],["vi","vd"],["vd","dm"],
            ["vu","mimo"],["mimo","ymimo"],["vi","yvec"],["dm:2","ydm"],
            ["lut","y1"],["lutx","y2"],["lutn","y3"],["lutp","y4"],["lut2","y5"],["dz","y6"],["q","y7"],["bl","y8"],
            ["rl","y9"],["pu","y10"],["mn","y11"],["lo","y12"],["nt","y13"],["vmax","y14"],["tot","y15"],["dm:3","y16"]]}"#
            .replace("SOLVER", solver))
        .unwrap();
        check_sil(&m, &format!("new_{solver}"));
        let r = simulate(&m).unwrap();
        assert_eq!(r.signals["yvec[3]"].len(), r.t.len());
        assert_eq!(r.groups.iter().find(|(id, _)| id == "ymimo").unwrap().1, ["ymimo[1]", "ymimo[2]", "ymimo[3]"]);
    }
}

/// Workspace parameters, data playback, script blocks and a state machine.
pub const USER_BLOCKS: &str = r#"{"name":"userblocks","dt":0.002,"t_end":2.5,"solver":"SOLVER",
  "init":"G = 1.5; D = [0 0 1; 0.5 1 -1; 1.2 0.3 2; 2 -1 0];",
  "blocks":[
    {"id":"s","type":"sine","frequency":0.7,"amplitude":2},
    {"id":"p","type":"pulse","period":0.4,"duty":0.5},
    {"id":"fw","type":"from_workspace","data":"D"},
    {"id":"fwp","type":"from_workspace","data":"D(:, [1 3])","interp":"previous"},
    {"id":"g","type":"gain","k":"2*G"},
    {"id":"dm","type":"demux","outputs":2},
    {"id":"f","type":"script","inputs":["u","v"],"outputs":["y"],"params":{"K":0.25},
     "code":"acc = 0;\nfor i = 1:3\n  acc = acc + u / i;\nend\nif v > 0.5\n  y = max(acc, v) + K;\nelseif v < -0.5\n  y = mod(u, 0.7);\nelse\n  y = abs(u) ^ 1.5 - t;\nend"},
    {"id":"avg","type":"script","inputs":["u"],"outputs":["count","mean"],"state":{"n":0,"m":1},"ts":0.01,
     "code":"n = n + 1;\nm = 0.9 * m + 0.1 * u;\ncount = n;\nk = 0;\nfor i = 1:6\n  switch mod(i + n, 5)\n    case {1, 3}\n      continue\n    case 4\n      break\n    otherwise\n      k = k + i;\n  end\nend\nmean = m + k;"},
    {"id":"x","type":"integrator"},
    {"id":"c","type":"chart","inputs":["temp"],"outputs":["heat","level"],"ts":0.004,"state_output":true,
     "events":[{"name":"tick","trigger":"rising"}],
     "variables":{"cycles":0},
     "states":[
       {"name":"Off","entry":"heat = 0; level = 1;"},
       {"name":"On","entry":"heat = 1; level = 2;","during":"level = level + 0.001;","exit":"level = -level;"},
       {"name":"Hold","entry":"level = 3 + cycles;"}],
     "transitions":[
       {"from":"Off","to":"On","guard":"temp < -1"},
       {"from":"On","to":"Off","guard":"temp > 1","action":"cycles = cycles + 1;"},
       {"from":"On","to":"On","every":0.1,"action":"heat = heat * 0.95;"},
       {"from":"Off","to":"Hold","event":"tick","guard":"cycles >= 1"},
       {"from":"Hold","to":"Off","after":0.3}]},
    {"id":"y_fw","type":"outport"},{"id":"y_fwp","type":"outport"},{"id":"y_f","type":"outport"},
    {"id":"y_n","type":"outport"},{"id":"y_m","type":"outport"},{"id":"y_x","type":"outport"},
    {"id":"y_heat","type":"outport"},{"id":"y_level","type":"outport"},{"id":"y_state","type":"outport"}],
  "connections":[
    ["fw","dm"],["dm:1","g"],["g","f:1"],["s","f:2"],["fwp","y_fwp"],["fw","y_fw"],["f","y_f"],
    ["s","avg"],["avg:1","y_n"],["avg:2","y_m"],["f","x"],["x","y_x"],
    ["s","c:1"],["p","c:2"],["c:1","y_heat"],["c:2","y_level"],["c:3","y_state"]]}"#;

#[test]
fn generated_c_matches_simulation_user_blocks() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&USER_BLOCKS.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("user_{solver}"));
    }
}

const DELAYS: &str = r#"{
  "name": "delays", "dt": 0.01, "t_end": 3, "solver": "SOLVER",
  "blocks": [
    { "id": "r", "type": "step", "time": 0.1 },
    { "id": "e", "type": "sum", "signs": "+-" },
    { "id": "c", "type": "gain", "k": 2 },
    { "id": "p", "type": "transfer_fn", "num": [1], "den": [0.5, 1] },
    { "id": "d", "type": "transport_delay", "delay": 0.2 },
    { "id": "w", "type": "sine", "frequency": 0.7 },
    { "id": "v", "type": "mux", "inputs": 2 },
    { "id": "dv", "type": "transport_delay", "delay": 0.035, "initial": [1, -1] },
    { "id": "y", "type": "outport" }, { "id": "yv", "type": "outport" }
  ],
  "connections": [["r", "e:1"], ["d", "e:2"], ["e", "c"], ["c", "p"], ["p", "d"], ["p", "y"],
                  ["w", "v:1"], ["p", "v:2"], ["v", "dv"], ["dv", "yv"]]
}"#;

#[test]
fn generated_c_matches_simulation_transport_delays() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&DELAYS.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("delays_{solver}"));
    }
}

/// Delays of one step or less (a variable delay whose maximum is shorter than the step, and a
/// transport delay of exactly one step, whose read may land a rounding past the newest
/// sample): at a major step the current sample is not stored yet, so the C reads the newest
/// stored one, as the simulator's history does (it read an old sample from the buffer
/// before); the integrator sees the delays at the solver's stages.
#[test]
fn generated_c_matches_simulation_delays_shorter_than_a_step() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&format!(
            r#"{{"name":"short","dt":0.01,"t_end":1,"solver":"{solver}","blocks":[
            {{"id":"w","type":"sine","frequency":3}},
            {{"id":"d","type":"transport_delay","delay":0.01,"initial":0.5}},
            {{"id":"dc","type":"constant","value":0.003}},
            {{"id":"vd","type":"variable_delay","max_delay":0.006}},
            {{"id":"i","type":"integrator"}},
            {{"id":"y","type":"outport"}},{{"id":"yv","type":"outport"}},{{"id":"yi","type":"outport"}}],
            "connections":[["w","d"],["d","y"],["w","vd:1"],["dc","vd:2"],["vd","yv"],["vd","i"],["i","yi"]]}}"#
        ))
        .unwrap();
        check_sil(&m, &format!("short_delays_{solver}"));
        // the variable delay (0.003 < dt) at a major step is the newest sample: one step back
        let r = simulate(&m).unwrap();
        let k = r.t.iter().position(|&t| (t - 0.5).abs() < 1e-9).unwrap();
        let want = (6.0 * std::f64::consts::PI * 0.49).sin();
        assert!((r.signals["yv"][k] - want).abs() < 1e-12, "{} against {want}", r.signals["yv"][k]);
    }
}

#[test]
fn multiport_switch_picks_the_nearest_input_and_display_blocks_only_record() {
    let src = r##"{"name":"mps","dt":0.01,"t_end":4.0,"solver":"rk4","blocks":[
        {"id":"sel","type":"ramp","slope":1,"start":0},
        {"id":"a","type":"constant","value":10},
        {"id":"b","type":"constant","value":20},
        {"id":"c","type":"constant","value":30},
        {"id":"m","type":"multiport_switch","inputs":3},
        {"id":"d","type":"display","digits":3},
        {"id":"l","type":"led","style":"levels","colors":["#000","#f00","#ff0","#0f0"]},
        {"id":"y","type":"outport"}],
      "connections":[["sel","m:1"],["a","m:2"],["b","m:3"],["c","m:4"],["m","y"],["m","d"],["sel","l"]]}"##;
    let m = parse_model(src).unwrap();
    assert_eq!(m.blocks[4].kind.n_inputs(), 4);
    let r = simulate(&m).unwrap();
    let at = |t: f64| r.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap();
    let y = &r.signals["y"];
    // below 1.5 the first input (held at 1 below 1), then the second, the third from 2.5 on
    assert_eq!((y[at(0.2)], y[at(1.2)], y[at(2.0)], y[at(3.9)]), (10.0, 10.0, 20.0, 30.0));
    // display and LED record their input but get no plot of their own
    assert_eq!(r.signals["d"].last(), y.last());
    assert!(r.signals.contains_key("l"));
    let c = Compiled::new(&m).unwrap();
    let figs = scope_figures(&c, &r, None, 0);
    assert_eq!(figs.len(), 1, "only the outports figure");
    assert_eq!(parse_model(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    // the generated C ignores the display blocks and switches the same way
    check_sil(&m, "mps");
}

#[test]
fn generated_c_matches_simulation_state_charts() {
    for solver in ["rk4", "euler"] {
        let fixed = |m: &str| m.replace("\"dt\":0.01,", &format!("\"dt\":0.01,\"solver\":\"{solver}\","));
        for (tag, json) in [
            ("hier_deep", fixed(&HIERARCHY.replace("HISTORY", "deep"))),
            ("hier_shallow", fixed(&HIERARCHY.replace("HISTORY", "shallow"))),
            ("parallel", fixed(PARALLEL)),
            ("cross", fixed(CROSS)),
            ("between", fixed(BETWEEN)),
            ("exact", EXACT.replace("SOLVER", solver).replace("EXACT", "true")),
            ("sampled", EXACT.replace("SOLVER", solver).replace("EXACT", "false")),
            ("table_events", STATE_TABLE_EVENTS.replace("SOLVER", solver)),
            ("before_fast", BEFORE.replace("SOLVER", solver).replace("SLOPE", "1")),
            ("before_slow", BEFORE.replace("SOLVER", solver).replace("SLOPE", "0.4")),
            ("count", COUNT.replace("SOLVER", solver)),
            ("default_junctions", DEFAULT_JUNCTIONS.replace("SOLVER", solver)),
            ("count_reset", COUNT_RESET.replace("SOLVER", solver)),
            ("duration", DURATION.replace("SOLVER", solver)),
            ("flow", FLOW.replace("SOLVER", solver)),
            ("duration_exact", DURATION_EXACT.replace("SOLVER", solver).replace("EXACT", "true")),
            ("duration_sampled", DURATION_EXACT.replace("SOLVER", solver).replace("EXACT", "false")),
        ] {
            check_sil(&parse_model(&json).unwrap(), &format!("chart_{tag}_{solver}"));
        }
    }
}

/// Charts with condition junctions, graphical functions and vector data.
#[test]
fn generated_c_matches_simulation_junctions_functions_vectors() {
    for solver in ["rk4", "euler"] {
        for (tag, json) in [
            ("junctions", JUNCTIONS.replace("SOLVER", solver).replace("EXACT", "false")),
            ("junctions_exact", JUNCTIONS.replace("SOLVER", solver).replace("EXACT", "true")),
            ("flow_when", flow_when(solver, false)),
            ("junction_duration", JUNCTION_DURATION.replace("SOLVER", solver).replace("EXACT", "false")),
            ("junction_duration_exact", JUNCTION_DURATION.replace("SOLVER", solver).replace("EXACT", "true")),
            ("functions", FUNCTIONS.replace("SOLVER", solver)),
            ("vectors", VECTORS.replace("SOLVER", solver)),
            ("reads", reads(solver)),
            ("fnvec", fnvec(solver)),
            // reductions of vector expressions: of the vector a function returns, of products
            (
                "fnreduce",
                fnvec(solver).replace("q = 0.5 * mix(q, -1) + 1;", "q = 0.5 * mix(q, -1) + 1;\\nr = sum(mix(q, -1)) + max(q .* 2) - min(-q) + numel(q + 1);"),
            ),
        ] {
            check_sil(&parse_model(&json).unwrap(), &format!("chart_{tag}_{solver}"));
        }
    }
    // the C of the graphical functions and the vectors
    let code = generate_c(&parse_model(&FUNCTIONS.replace("SOLVER", "rk4")).unwrap()).unwrap();
    let src = &code.files[1].1;
    assert!(src.contains("static real_t nm_cf1_divmod(real_t v_a, real_t v_b, real_t *nm_o1)"), "{src}");
    // a function nothing calls is left out (no unused static function)
    let code = generate_c(&parse_model(&FUNCTIONS.replace("SOLVER", "rk4").replace("y3 = twice(u);", "y3 = 0;")).unwrap()).unwrap();
    assert!(!code.files[1].1.contains("nm_cf1_twice") && code.files[1].1.contains("nm_cf1_sat("));
    let code = generate_c(&parse_model(&VECTORS.replace("SOLVER", "rk4")).unwrap()).unwrap();
    assert!(code.files[1].1.contains("v_buf[4]"));
    // a function whose first output is a vector, inside a vector expression: one element each
    let code = generate_c(&parse_model(&fnvec("rk4")).unwrap()).unwrap();
    let src = &code.files[1].1;
    assert!(src.contains("static inline real_t nm_cf") && src.matches("_mix_e(").count() >= 4, "{src}");
    // functions get the chart data they read as their first arguments
    let code = generate_c(&parse_model(&reads("rk4")).unwrap()).unwrap();
    assert!(code.files[1].1.contains("static real_t nm_cf4_scaled(const real_t *v_u, const real_t *v_buf, const real_t v_seen, real_t v_x)"), "{}", code.files[1].1);
}

/// Vector chart code that C cannot express is refused at code generation, naming it.
#[test]
fn vector_chart_code_outside_the_c_subset_is_refused() {
    let model = |during: &str| {
        format!(
            r#"{{"name":"v","dt":0.1,"t_end":1,"blocks":[{{"id":"c","type":"chart","outputs":["y"],"variables":{{"b":[1,2,3]}},"ts":0.1,
            "states":[{{"name":"A","during":"{during}"}}]}},{{"id":"y","type":"outport"}}],"connections":[["c","y"]]}}"#
        )
    };
    for (code, want) in [
        ("b = 2; y = b(1);", "assigning a scalar to the vector `b`"),
        ("y = b;", "using the vector `b` as a whole"),
        ("y = b * b; ", "a matrix product"),
        ("b = [1 2]; y = 1;", "`b` has 3 elements, but the value given has 2"),
        ("y = b(1, 2);", "more than one index"),
    ] {
        let m = parse_model(&model(code)).unwrap();
        let e = generate_c(&m).map(|_| ()).unwrap_err();
        assert!(e.contains(want), "{code}: {e}");
    }
    // in range, the same code is fine
    assert!(generate_c(&parse_model(&model("b(end) = b(1) + 1; b(:) = b .* 2; y = sum(b) + numel(b);")).unwrap()).is_ok());
}

/// Random numbers, a signal builder, a derivative, a variable delay and a limited
/// integrator with reset; the sinks that only matter in simulation are left out of the C.
#[test]
fn generated_c_matches_simulation_more_blocks() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&r#"{"name":"more","dt":0.005,"t_end":2,"solver":"SOLVER",
          "blocks":[
            {"id":"rn","type":"random_number","mean":0.5,"variance":2,"seed":3,"ts":0.02},
            {"id":"ru","type":"random_number","distribution":"uniform","min":-1,"max":2,"seed":11},
            {"id":"sb","type":"signal_builder","time":[0,0.5,0.5,1.5],"values":[[0,1,3,-1],[2,2,0,0]]},
            {"id":"dm","type":"demux","outputs":2},
            {"id":"s","type":"sine","frequency":1.5},
            {"id":"der","type":"derivative"},
            {"id":"dly","type":"ramp","slope":0.2},
            {"id":"vd","type":"variable_delay","max_delay":0.3,"initial":0.7},
            {"id":"tr","type":"ramp","slope":1},{"id":"th","type":"constant","value":1.2},
            {"id":"trig","type":"sum","signs":"+-"},
            {"id":"li","type":"limited_integrator","lower":-0.3,"upper":0.4,"reset":"rising"},
            {"id":"term","type":"terminator"},{"id":"xy","type":"xy_scope"},{"id":"ws","type":"to_workspace"},
            {"id":"o1","type":"outport"},{"id":"o2","type":"outport"},{"id":"o3","type":"outport"},
            {"id":"o4","type":"outport"},{"id":"o5","type":"outport"},{"id":"o6","type":"outport"}],
          "connections":[["rn","o1"],["ru","o2"],["sb","dm"],["dm:1","o3"],["dm:2","term"],
            ["s","der"],["der","o4"],["s","vd"],["dly","vd:2"],["vd","o5"],
            ["tr","trig"],["th","trig:2"],["s","li"],["trig","li:2"],["dm:2","li:3"],["li","o6"],
            ["s","xy"],["der","xy:2"],["vd","ws"]]}"#
            .replace("SOLVER", solver))
        .unwrap();
        check_sil(&m, &format!("more_{solver}"));
    }
}

#[test]
fn generated_c_matches_simulation_library_blocks() {
    // instances of the example library's blocks with different parameters (found next to the model)
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/library_demo.nsim");
    check_sil(&load_model(path).unwrap(), "library");
}

/// Conditional subsystems (enabled, triggered, function call, if / switch case actions with
/// merge) and buses: the C matches the simulation at every step.
#[test]
fn generated_c_matches_simulation_conditional_subsystems_and_buses() {
    use conditional::*;
    for solver in ["rk4", "euler"] {
        for (tag, m) in [
            ("enabled", ENABLED),
            ("triggered", TRIGGERED),
            ("fcall", FUNCTION_CALL),
            ("ifmerge", IF_MERGE),
            ("bus", BUS),
            ("trigcont", TRIGGERED_CONTINUOUS),
            ("conddelay", DELAYS_IN_CONDITIONAL),
            ("typedbus", TYPED_BUS),
            ("condusr", &user_in_conditional()),
            ("condexact", EXACT_IN_ENABLED),
            ("busthrough", BUS_THROUGH),
            ("buscond", BUS_IN_CONDITIONAL),
        ] {
            check_sil(&parse_model(&with_solver(m, solver)).unwrap(), &format!("{tag}_{solver}"));
        }
    }
}

/// The truth table and state table (charts in C) and bus types (nonvirtual: C structs) examples.
#[test]
fn generated_c_matches_simulation_truth_table_and_bus_types_examples() {
    for name in ["truth_table", "bus_types", "state_table"] {
        let text = std::fs::read_to_string(format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let text = text.replace(r#""type": "scope""#, r#""type": "outport""#);
        for solver in ["rk4", "euler"] {
            let text = text.replace(r#""solver": "rk4""#, &format!(r#""solver": "{solver}""#));
            check_sil(&parse_model(&text).unwrap(), &format!("{name}_{solver}"));
        }
    }
}

/// The phase 6 example models: their generated C matches the simulator.
#[test]
fn generated_c_matches_simulation_conditional_examples() {
    for name in ["enabled_subsystem", "triggered_subsystem", "function_call", "if_action", "switch_case", "buses"] {
        let text = std::fs::read_to_string(format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
        // the C harness prints outports: watch what the scopes show
        let text = text.replace(r#""type": "scope""#, r#""type": "outport""#);
        check_sil(&parse_model(&text).unwrap(), &format!("example_{name}"));
    }
}

// ---- physical networks (M6) ----

/// An example with its scopes as outports, on a fixed-step solver.
fn physical_example(name: &str, solver: &str, dt: f64, t_end: f64) -> Model {
    let text = std::fs::read_to_string(format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    for b in v["blocks"].as_array_mut().unwrap() {
        if b["type"] == "scope" {
            b["type"] = "outport".into();
        }
    }
    v["solver"] = solver.into();
    v["dt"] = dt.into();
    v["t_end"] = t_end.into();
    parse_model(&v.to_string()).unwrap()
}

/// Linear networks (assignments and linear blocks), a driven network that starts
/// consistently with its inputs, a probe and a tap, on both fixed-step solvers.
#[test]
fn generated_c_matches_simulation_physical_networks() {
    check_sil(&physical_example("rc_filter", "rk4", 0.0005, 0.05), "phys_rc");
    check_sil(&physical_example("dc_motor", "rk4", 0.001, 1.0), "phys_motor");
    check_sil(&physical_example("dc_motor", "euler", 0.0005, 0.5), "phys_motor_euler");
    check_sil(&physical_example("quarter_car", "rk4", 0.001, 2.0), "phys_car");
    // a voltage that follows the source at once: the network's tap
    let text = std::fs::read_to_string(format!("{}/../../examples/dc_motor.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut j: serde_json::Value = serde_json::from_str(&text).unwrap();
    for b in j["blocks"].as_array_mut().unwrap() {
        if b["type"] == "scope" {
            b["type"] = "outport".into();
        }
    }
    j["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": "v_source", "type": "probe", "signal": "V1.p.v"}));
    j["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": "vs", "type": "outport"}));
    j["connections"].as_array_mut().unwrap().push(serde_json::json!(["v_source", "vs"]));
    j["t_end"] = 0.5.into();
    j["solver"] = "rk4".into();
    let m = parse_model(&j.to_string()).unwrap();
    assert!(Compiled::new(&m).unwrap().model.blocks.iter().any(|b| matches!(b.kind, model::BlockKind::PhysicalTap { .. })));
    check_sil(&m, "phys_tap");
}

/// Modes and events at the steps: a hard stop, stick–slip friction (Integer modes with
/// `pre`) and a half-wave rectifier (a diode).
#[test]
fn generated_c_matches_simulation_physical_events() {
    check_sil(&physical_example("hard_stop", "rk4", 0.0005, 1.5), "phys_stop");
    check_sil(&physical_example("stick_slip", "rk4", 0.001, 3.0), "phys_slip");
    let m = parse_model(r#"{"name":"rectifier","dt":0.00005,"t_end":0.04,"solver":"rk4",
      "blocks":[{"id":"src","type":"sine","amplitude":10,"frequency":50},{"id":"V1","type":"SignalVoltage"},
        {"id":"D1","type":"Diode","Ron":1,"Goff":1e-5},{"id":"R1","type":"Resistor","R":100},{"id":"C1","type":"Capacitor","C":0.0001},
        {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v_out","type":"outport"},
        {"id":"i_d","type":"probe","signal":"D1.i"},{"id":"id","type":"outport"}],
      "connections":[["src","V1"],["VS","v_out"],["i_d","id"]],
      "links":[["V1.p","D1.p"],["D1.n","R1.p"],["R1.n","G.p"],["C1.p","D1.n"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","G.p"]]}"#).unwrap();
    let r = simulate(&m).unwrap();
    assert!(r.signals["v_out"].iter().cloned().fold(0.0, f64::max) > 8.0);
    check_sil(&m, "phys_rectifier");
}

/// ROS2 in C: the motor, and a stiff rectifier (the ideal diode's default 1e-5 Ω, which no
/// explicit method survives at this step) give what the simulator gives.
#[test]
fn generated_c_matches_simulation_ros2() {
    check_sil(&physical_example("dc_motor", "ros2", 0.001, 0.5), "ros2_motor");
    check_sil(&physical_example("hard_stop", "ros2", 0.0005, 1.0), "ros2_stop");
    let m = parse_model(r#"{"name":"rectifier","dt":0.0001,"t_end":0.06,"solver":"ros2",
      "blocks":[{"id":"src","type":"sine","amplitude":10,"frequency":50},{"id":"V1","type":"SignalVoltage"},
        {"id":"D1","type":"Diode"},{"id":"R1","type":"Resistor","R":100},{"id":"C1","type":"Capacitor","C":0.0001},
        {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v_out","type":"outport"}],
      "connections":[["src","V1"],["VS","v_out"]],
      "links":[["V1.p","D1.p"],["D1.n","R1.p"],["R1.n","G.p"],["C1.p","D1.n"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","G.p"]]}"#).unwrap();
    let r = simulate(&m).unwrap();
    let v = &r.signals["v_out"];
    assert!(v.iter().all(|x| x.is_finite()) && v.iter().cloned().fold(0.0, f64::max) > 9.0, "{:?}", &v[..20]);
    check_sil(&m, "ros2_rectifier");
}

/// Hydraulic and thermal networks in C: the heated room (a relay thermostat, RK4) and the
/// hydraulic cylinder (orifices solved by Newton's method inside every step; RK4 and, for the
/// stiff oil, ROS2).
#[test]
fn generated_c_matches_simulation_hydraulic_and_thermal() {
    check_sil(&physical_example("heated_room", "rk4", 10.0, 20000.0), "heated_room");
    check_sil(&physical_example("hydraulic_cylinder", "rk4", 1e-4, 0.6), "hydraulic_cylinder_rk4");
    check_sil(&physical_example("hydraulic_cylinder", "ros2", 1e-4, 0.6), "hydraulic_cylinder");
}

/// One network over nested subsystems (connection ports), with a probe two levels down.
#[test]
fn generated_c_matches_simulation_network_in_subsystems() {
    let m = parse_model(r#"{"name":"nested","dt":0.01,"t_end":5,"solver":"rk4",
      "blocks":[{"id":"u","type":"step","time":0},{"id":"V1","type":"SignalVoltage"},{"id":"G","type":"Ground"},
        {"id":"AM","type":"CurrentSensor"},{"id":"i","type":"outport"},{"id":"vc","type":"outport"},{"id":"vc2","type":"outport"},
        {"id":"plant","type":"subsystem",
         "blocks":[{"id":"p","type":"connection_port"},{"id":"n","type":"connection_port"},{"id":"R1","type":"Resistor","R":1},
           {"id":"L1","type":"Inductor","L":1},{"id":"VS","type":"VoltageSensor"},{"id":"y","type":"outport"},{"id":"y2","type":"outport"},
           {"id":"cap","type":"subsystem",
            "blocks":[{"id":"a","type":"connection_port"},{"id":"b","type":"connection_port"},{"id":"C1","type":"Capacitor","C":1},
              {"id":"pr","type":"probe","signal":"C1.v"},{"id":"z","type":"outport"}],
            "connections":[["pr","z"]],
            "links":[["a.p","C1.p"],["C1.n","b.p"]]}],
         "connections":[["VS","y"],["cap","y2"]],
         "links":[["p.p","R1.p"],["R1.n","L1.p"],["L1.n","cap.a"],["cap.b","n.p"],["VS.p","cap.a"],["VS.n","n.p"]]}],
      "connections":[["u","V1"],["AM","i"],["plant:1","vc"],["plant:2","vc2"]],
      "links":[["V1.p","AM.p"],["AM.n","plant.p"],["plant.n","G.p"],["V1.n","G.p"]]}"#)
    .unwrap();
    check_sil(&m, "phys_nested");
}

// ---------- findings of the 0.5.0 review: CG-1 to CG-6, SIM-4 in C, GT-4 ----------

/// Compile the generated C, with `main` instead of the CSV harness when given and extra
/// compiler flags; `None` without a compiler. Returns the program.
fn build_c(model: &Model, tag: &str, flags: &[&str], main: Option<&str>) -> Option<std::path::PathBuf> {
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        eprintln!("no C compiler found; skipping");
        return None;
    };
    let code = generate_c(model).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_review_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    if let Some(m) = main {
        std::fs::write(dir.join("main.c"), m).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("program");
    let st = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2"])
        .args(flags)
        .arg("-o")
        .arg(&exe)
        .arg(dir.join("main.c"))
        .arg(dir.join(&src))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(st.status.success(), "C compile failed:\n{}", String::from_utf8_lossy(&st.stderr));
    Some(exe)
}

/// CG-1: time is a double also when the board calculates with float. One hour of a 50 Hz sine,
/// its delayed copy and a pulse at 1 kHz: the float build stays within float rounding of the
/// double build, and the double build of the exact sine (time in float was off by 0.09 after
/// an hour).
#[test]
fn cg1_time_does_not_drift_in_single_precision() {
    let m = parse_model(
        r#"{"name":"s1","dt":0.001,"t_end":1,"solver":"rk4",
         "blocks":[{"id":"u","type":"sine","amplitude":1,"frequency":50},
          {"id":"d","type":"transport_delay","delay":0.005},
          {"id":"p","type":"pulse","period":0.02,"duty":0.25},
          {"id":"y","type":"outport"},{"id":"yd","type":"outport"},{"id":"yp","type":"outport"}],
         "connections":[["u","y"],["u","d"],["d","yd"],["p","yp"]]}"#,
    )
    .unwrap();
    let main = r#"#include <stdio.h>
#include "s1.h"
int main(void)
{
    unsigned long k;
    s1_init();
    for (k = 0; k < 3600000UL; ++k) {
        s1_step();
        if (k % 997 == 0) printf("%lu %.9g %.9g %.9g\n", k, (double)s1_Y.y, (double)s1_Y.yd, (double)s1_Y.yp);
    }
    return 0;
}
"#;
    let run = |flags: &[&str], tag: &str| -> Option<Vec<Vec<f64>>> {
        let exe = build_c(&m, tag, flags, Some(main))?;
        let out = Command::new(&exe).output().unwrap();
        assert!(out.status.success());
        Some(String::from_utf8(out.stdout).unwrap().lines().map(|l| l.split(' ').map(|x| x.parse().unwrap()).collect()).collect())
    };
    let Some(double) = run(&[], "cg1_double") else { return };
    let single = run(&["-DREAL_T=float"], "cg1_float").unwrap();
    let tau = 2.0 * std::f64::consts::PI * 50.0;
    let (mut worst_exact, mut worst_float) = (0.0f64, [0.0f64; 3]);
    for (a, b) in double.iter().zip(&single) {
        let t = a[0] * 0.001;
        worst_exact = worst_exact.max((a[1] - (tau * t).sin()).abs());
        if t >= 0.005 {
            worst_exact = worst_exact.max((a[2] - (tau * (t - 0.005)).sin()).abs());
        }
        for c in 0..3 {
            worst_float[c] = worst_float[c].max((a[c + 1] - b[c + 1]).abs());
        }
    }
    assert!(worst_exact < 1e-9, "double build against the exact sine: {worst_exact}");
    assert!(worst_float[0] < 1e-6 && worst_float[1] < 1e-6 && worst_float[2] == 0.0, "float against double: {worst_float:?}");
}

/// CG-2: the pulse's falling edge in C was one step late where rounding put t in the next
/// period; now C counts edges as the simulator does.
#[test]
fn cg2_pulse_edges_match_the_simulator() {
    // without a delay the edges fall on sample times (the review's case: the falling edge
    // came one step late); with one they fall between them
    for (period, duty, t_end, delay) in [(0.1, 0.5, 3.0, 0.0), (0.02, 0.25, 2.0, 0.0), (0.1, 0.5, 3.0, 0.0013), (0.03, 0.7, 2.0, 0.0013)] {
        let m = parse_model(&format!(
            r#"{{"name":"pulse","dt":0.001,"t_end":{t_end},"solver":"rk4",
             "blocks":[{{"id":"p","type":"pulse","period":{period},"duty":{duty},"delay":{delay}}},{{"id":"i","type":"integrator"}},
                       {{"id":"y","type":"outport"}},{{"id":"yi","type":"outport"}}],
             "connections":[["p","y"],["p","i"],["i","yi"]]}}"#
        ))
        .unwrap();
        check_sil(&m, &format!("cg2_{period}_{delay}"));
    }
}

/// Run the C harness of a model whose simulation fails; the C must stop in its fault state
/// with this code, having printed only finite numbers.
fn c_stops_with_fault(json: &str, tag: &str, code: u8) {
    let m = parse_model(json).unwrap();
    assert!(simulate(&m).is_err(), "{tag}: the simulation should fail too");
    let Some(exe) = build_c(&m, tag, &[], None) else { return };
    let out = Command::new(&exe).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{tag}: {err}");
    assert!(err.contains(&format!("fault {code}")), "{tag}: {err}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.lines().skip(1).flat_map(|l| l.split(',')).all(|x| x.parse::<f64>().unwrap().is_finite()), "{tag}: {text}");
}

/// CG-3: a state that becomes NaN or infinite stops the model (it used to go on for ever with
/// NaN, and a digital output wrote NaN as high).
#[test]
fn cg3_non_finite_state_enters_the_fault_state() {
    c_stops_with_fault(
        r#"{"name":"e1","dt":0.1,"t_end":100,"solver":"euler",
         "blocks":[{"id":"u","type":"constant","value":1},{"id":"g","type":"transfer_fn","num":[1],"den":[0.001,1]},{"id":"y","type":"outport"}],
         "connections":[["u","g"],["g","y"]]}"#,
        "cg3",
        1,
    );
}

/// CG-4: a singular solve of the ROS2 step (an infinite Jacobian) is a fault, as in the
/// simulator, instead of a silently skipped update.
#[test]
fn cg4_singular_ros2_step_enters_the_fault_state() {
    c_stops_with_fault(
        r#"{"name":"sing","dt":0.01,"t_end":1,"solver":"ros2",
         "blocks":[{"id":"x","type":"integrator","x0":1e308},{"id":"k","type":"gain","k":10},{"id":"y","type":"outport"}],
         "connections":[["x","k"],["k","x"],["x","y"]]}"#,
        "cg4",
        2,
    );
}

/// SIM-4 in C: a network whose Newton iteration cannot succeed (a NaN input) ends the line
/// search and enters the fault state, instead of spinning until the watchdog bites.
#[test]
fn sim4_failed_newton_enters_the_fault_state_in_c() {
    c_stops_with_fault(
        r#"{"name":"n","dt":0.001,"t_end":0.02,"solver":"rk4","blocks":[
         {"id":"big","type":"constant","value":1e200},{"id":"g","type":"gain","k":1e200},{"id":"d","type":"sum","signs":"+-"},
         {"id":"p0","type":"constant","value":1e6},{"id":"pp","type":"sum","signs":"++"},
         {"id":"src","type":"SignalPressure"},{"id":"t1","type":"Tank"},{"id":"t2","type":"Tank"},
         {"id":"o1","type":"Orifice"},{"id":"o2","type":"Orifice"},{"id":"q","type":"FlowSensor"},{"id":"s","type":"outport"}],
         "connections":[["big","g"],["g","d:1"],["g","d:2"],["p0","pp:1"],["d","pp:2"],["pp","src"],["q","s"]],
         "links":[["src.port_a","t1.port"],["src.port_b","o1.port_a"],["o1.port_b","o2.port_a"],["o2.port_b","q.port_a"],["q.port_b","t2.port"]]}"#,
        "sim4",
        3,
    );
}

/// CG-5: the model's name cannot end a C comment and add code.
#[test]
fn cg5_model_name_stays_inside_comments() {
    let mut m = parse_model(FIRST_ORDER).unwrap();
    m.name = "x */ int injected(void) { return 1; } /*\nmore".into();
    let target = serde_json::from_value(serde_json::json!({ "board": "nucleo_f446re" })).unwrap();
    let board = generate(&Model { target: Some(target), ..m.clone() }).unwrap().files;
    let mut seen = false;
    for (name, body) in generate_c(&m).unwrap().files.into_iter().chain(board) {
        if name.ends_with(".c") || name.ends_with(".h") {
            assert!(!body.contains("*/ int injected"), "{name}");
            seen |= body.contains("* / int injected");
        }
    }
    assert!(seen);
    check_sil(&m, "cg5");
}

/// CG-6: C keywords cannot name inports or outports, and a model named like another
/// generated file or a standard header gets another file name.
#[test]
fn cg6_keywords_and_reserved_file_names() {
    let kw = parse_model(
        r#"{"name":"kw","dt":0.01,"t_end":0.02,"solver":"rk4",
         "blocks":[{"id":"int","type":"inport","value":1},{"id":"double","type":"outport"}],"connections":[["int","double"]]}"#,
    )
    .unwrap();
    let e = generate_c(&kw).unwrap_err();
    assert!(e.contains("C keyword"), "{e}");
    for (name, file) in [("main", "main_model.c"), ("Board", "Board_model.c"), ("math", "math_model.c")] {
        let mut m = parse_model(FIRST_ORDER).unwrap();
        m.name = name.into();
        let files: Vec<String> = generate_c(&m).unwrap().files.into_iter().map(|f| f.0).collect();
        assert!(files.contains(&file.to_string()) && files.contains(&"main.c".to_string()), "{files:?}");
        check_sil(&m, &format!("cg6_{name}"));
    }
}

/// GT-4: random parameters per block (seeded, so a failure can be repeated): the generated C
/// must match the simulation for every draw, not only for the values of hand-written tests.
#[test]
fn gt4_generated_c_matches_simulation_with_random_parameters() {
    // a small linear congruential generator: the same numbers on every platform
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn in_(&mut self, lo: f64, hi: f64) -> f64 {
            let x = lo + (hi - lo) * self.next();
            (x * 1e4).round() / 1e4 // short numbers, as a user would type them
        }
    }
    for seed in 1..=4u64 {
        let mut r = Rng(seed);
        let dt = [0.001, 0.002, 0.005][seed as usize % 3];
        let (lo, hi) = (r.in_(-2.0, 0.0), r.in_(0.1, 2.0));
        let (dz0, dz1) = (r.in_(-1.0, 0.0), r.in_(0.0, 1.0));
        let (off, on) = (r.in_(-1.0, 0.0), r.in_(0.0, 1.0));
        let bp: Vec<f64> = {
            let mut v = vec![r.in_(-3.0, -1.0)];
            for _ in 0..4 {
                let last = *v.last().unwrap();
                v.push(last + r.in_(0.2, 1.5));
            }
            v
        };
        let table: Vec<f64> = (0..bp.len()).map(|_| r.in_(-2.0, 2.0)).collect();
        let (wn, zeta) = (r.in_(1.0, 10.0), r.in_(0.2, 1.5));
        let json = format!(
            r#"{{"name":"random{seed}","dt":{dt},"t_end":3,"solver":"rk4",
             "blocks":[
              {{"id":"s","type":"sine","amplitude":{},"frequency":{},"phase":{},"bias":{}}},
              {{"id":"p","type":"pulse","amplitude":{},"period":{},"duty":{},"delay":{}}},
              {{"id":"st","type":"step","time":{},"before":{},"after":{}}},
              {{"id":"rp","type":"ramp","slope":{},"start":{}}},
              {{"id":"mix","type":"sum","signs":"++++"}},
              {{"id":"sat","type":"saturation","lower":{lo},"upper":{hi}}},
              {{"id":"dz","type":"dead_zone","start":{dz0},"end":{dz1}}},
              {{"id":"rl","type":"relay","on_point":{on},"off_point":{off},"on_value":{},"off_value":{}}},
              {{"id":"q","type":"quantizer","interval":{}}},
              {{"id":"bl","type":"backlash","width":{}}},
              {{"id":"rate","type":"rate_limiter","rising":{},"falling":{}}},
              {{"id":"lut","type":"lookup1d","breakpoints":{bp:?},"table":{table:?}}},
              {{"id":"tf","type":"transfer_fn","num":[{}],"den":[1,{},{}]}},
              {{"id":"td","type":"transport_delay","delay":{}}},
              {{"id":"pid","type":"pid","kp":{},"ki":{},"kd":{},"n":{}}},
              {{"id":"y1","type":"outport"}},{{"id":"y2","type":"outport"}},{{"id":"y3","type":"outport"}},{{"id":"y4","type":"outport"}},
              {{"id":"y5","type":"outport"}},{{"id":"y6","type":"outport"}},{{"id":"y7","type":"outport"}},{{"id":"y8","type":"outport"}},
              {{"id":"y9","type":"outport"}},{{"id":"y10","type":"outport"}},{{"id":"y11","type":"outport"}}],
             "connections":[["s","mix:1"],["p","mix:2"],["st","mix:3"],["rp","mix:4"],
              ["mix","sat"],["mix","dz"],["mix","rl"],["mix","q"],["mix","bl"],["mix","rate"],["mix","lut"],["mix","tf"],["mix","td"],["mix","pid"],
              ["sat","y1"],["dz","y2"],["rl","y3"],["q","y4"],["bl","y5"],["rate","y6"],["lut","y7"],["tf","y8"],["td","y9"],["pid","y10"],["p","y11"]]}}"#,
            r.in_(0.1, 2.0), r.in_(0.2, 5.0), r.in_(0.0, 3.0), r.in_(-0.5, 0.5),
            r.in_(0.1, 2.0), r.in_(0.03, 0.7), r.in_(0.05, 0.95), r.in_(0.0, 0.3),
            r.in_(0.0, 2.0), r.in_(-1.0, 1.0), r.in_(-1.0, 1.0),
            r.in_(-0.5, 0.5), r.in_(0.0, 1.0),
            r.in_(0.5, 3.0), r.in_(-3.0, -0.5),
            r.in_(0.05, 0.5),
            r.in_(0.0, 0.8),
            r.in_(0.5, 20.0), r.in_(-20.0, -0.5),
            wn * wn, 2.0 * zeta * wn, wn * wn,
            r.in_(dt, 0.3),
            r.in_(0.0, 3.0), r.in_(0.0, 3.0), r.in_(0.0, 0.3), r.in_(5.0, 100.0),
        );
        check_sil(&parse_model(&json).unwrap(), &format!("gt4_seed{seed}"));
    }
}

/// GA-1: the source blocks' computations (`numera_sim::sources`) and their C counterparts
/// give the same bits for random arguments, edges included.
#[test]
fn ga1_source_helpers_agree_bit_for_bit() {
    use numera_sim::sources::*;
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return;
    };
    let mut seed = 7u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    // (t, a, b, c, d): times near and far, some exactly on a pulse edge
    let mut rows: Vec<[f64; 5]> = Vec::new();
    for k in 0..2000 {
        let (period, duty, delay) = (0.001 + next() * 2.0, next(), next() * 0.5);
        let t = match k % 4 {
            0 => pulse_edge_time((next() * 1e5) as i64, period, duty, delay),
            1 => next() * 10.0,
            2 => next() * 1e6,
            _ => (k as f64) * 0.001,
        };
        rows.push([t, period, duty, delay, next() * 4.0 - 2.0]);
    }
    let list: String = rows.iter().map(|r| format!("{{ {:?}, {:?}, {:?}, {:?}, {:?} }},\n", r[0], r[1], r[2], r[3], r[4])).collect();
    let src = format!(
        "#include <stdio.h>\n#include <math.h>\n#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\ntypedef double real_t;\n{C_PULSE}\nstatic const double R[][5] = {{\n{list}}};\n\
         int main(void)\n{{\n    unsigned k;\n    for (k = 0; k < sizeof R / sizeof R[0]; ++k) {{\n\
         const double t = R[k][0], a = R[k][1], b = R[k][2], c = R[k][3], d = R[k][4];\n\
         printf(\"%.17g %.17g %.17g %.17g\\n\", (double)({}), (double)({}), (double)({}), (double)({}));\n    }}\n    return 0;\n}}\n",
        c_step("c", "a", "d"),
        c_ramp("d", "c"),
        c_sine("d", "a", "b", "c"),
        c_pulse("d", "a", "b", "c"),
    );
    let dir = std::env::temp_dir().join(format!("numera_ga1_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("h.c"), src).unwrap();
    let st = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(dir.join("h")).arg(dir.join("h.c")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let out = String::from_utf8(Command::new(dir.join("h")).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for (r, line) in rows.iter().zip(out.lines()) {
        let [t, a, b, c, d] = *r;
        let got: Vec<f64> = line.split(' ').map(|x| x.parse().unwrap()).collect();
        let want = [
            if step_on(t, c) { d } else { a },
            ramp(t, d, c),
            sine(t, d, a, b, c),
            if pulse_edges(t, a, b, c) % 2 == 1 { d } else { 0.0 },
        ];
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.to_bits(), w.to_bits(), "t = {t:?} a = {a:?} b = {b:?} c = {c:?} d = {d:?}: C {got:?} against {want:?}");
        }
    }
}

/// Breakpoints of a table played over time stay `double` on single-precision boards. Past
/// 2^24 s a float cannot tell 16777216 from 16777217: as float breakpoints the step between
/// them was a division by zero (NaN out of the C). The derivative block keeps its memory in
/// double too.
#[test]
fn time_tables_and_derivative_memory_stay_double_in_single_precision() {
    let m = parse_model(
        r#"{"name":"tt","dt":1,"t_end":10,"solver":"rk4","init":"D = [0 0; 16777216 0; 16777217 1; 16777219 5];",
         "blocks":[{"id":"w","type":"from_workspace","data":"D"},{"id":"d","type":"derivative"},
          {"id":"y","type":"outport"},{"id":"yd","type":"outport"}],
         "connections":[["w","y"],["w","d"],["d","yd"]]}"#,
    )
    .unwrap();
    let code = generate_c(&m).unwrap();
    let src = &code.files.iter().find(|(n, _)| n == "tt.c").unwrap().1;
    assert!(src.contains("static const double L0_bp0[]") && src.contains("DMU1[1], DMD1[1]"), "{src}");
    let main = r#"#include <stdio.h>
#include "tt.h"
int main(void)
{
    unsigned long k;
    tt_init();
    for (k = 0; k < 16777222UL; ++k) {
        tt_step();
        if (k >= 16777212UL) printf("%lu %.9g %.9g\n", k, (double)tt_Y.y, (double)tt_Y.yd);
    }
    return 0;
}
"#;
    let Some(exe) = build_c(&m, "tt_float", &["-DREAL_T=float"], Some(main)) else { return };
    let out = String::from_utf8(Command::new(&exe).output().unwrap().stdout).unwrap();
    let rows: Vec<Vec<f64>> = out.lines().map(|l| l.split(' ').map(|x| x.parse().unwrap()).collect()).collect();
    assert_eq!(rows.len(), 10);
    for r in &rows {
        // the outputs at t = k·dt (computed by step k), the slope over the step before
        let t = r[0];
        let want = if t <= 16777216.0 { 0.0 } else if t <= 16777217.0 { t - 16777216.0 } else { (1.0 + 2.0 * (t - 16777217.0)).min(5.0) };
        assert!(r[1].is_finite() && (r[1] - want).abs() < 1e-6, "t = {t}: y = {} (want {want})\n{out}", r[1]);
        assert!(r[2].is_finite(), "t = {t}: the derivative is {}\n{out}", r[2]);
    }
    // the slopes 1 and 2 are seen after the breakpoints
    assert!(rows.iter().any(|r| r[2] == 1.0) && rows.iter().any(|r| r[2] == 2.0), "{out}");
}

/// GA-1: the lookup formulas of the simulator (`numera_sim::lookup`) and their C helpers give
/// the same bits, for every kind of axis, on and between breakpoints and outside the table.
#[test]
fn ga1_lookup_helpers_agree_bit_for_bit() {
    use numera_sim::lookup::{at2, Axis, C_LOOKUP};
    use numera_sim::model::{Extrap, Interp};
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return;
    };
    let mut seed = 11u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let kinds = [(Interp::Linear, Extrap::Clip), (Interp::Linear, Extrap::Linear), (Interp::Nearest, Extrap::Clip), (Interp::Previous, Extrap::Clip)];
    let arr = |v: &[f64]| format!("{{ {} }}", v.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(", "));
    let (mut src, mut calls, mut want) = (String::new(), String::new(), Vec::new());
    for case in 0..40 {
        let mut axis = |n: usize| {
            let mut x = next() * 10.0 - 5.0;
            let bp: Vec<f64> = (0..n).map(|_| { x += 0.01 + next() * 3.0; x }).collect();
            let (i, e) = kinds[case % 4];
            Axis::new(&bp, i, e, "breakpoints").unwrap()
        };
        let (ar, ac) = (axis(2 + case % 5), axis(2 + case % 3));
        let t1: Vec<f64> = (0..ar.bp.len()).map(|_| next() * 100.0 - 50.0).collect();
        let t2: Vec<Vec<f64>> = (0..ar.bp.len()).map(|_| (0..ac.bp.len()).map(|_| next() * 100.0 - 50.0).collect()).collect();
        for (n, v) in [("rbp", &ar.bp), ("rb", &ar.bounds), ("cbp", &ac.bp), ("cb", &ac.bounds), ("t1", &t1)] {
            src += &format!("static const {} {n}{case}[] = {};\n", if n.starts_with('t') { "real_t" } else { "double" }, arr(if v.is_empty() { &[0.0] } else { v }));
        }
        src += &format!("static const real_t t2_{case}[] = {};\n", arr(&t2.concat()));
        for _ in 0..30 {
            // on a breakpoint, between, or outside
            let pick = |a: &Axis, next: &mut dyn FnMut() -> f64| {
                let r = next();
                if r < 0.3 { a.bp[(next() * a.bp.len() as f64) as usize % a.bp.len()] } else { a.bp[0] - 2.0 + next() * (a.bp[a.bp.len() - 1] - a.bp[0] + 4.0) }
            };
            let (xr, xc) = (pick(&ar, &mut next), pick(&ac, &mut next));
            calls += &format!(
                "    printf(\"%a %a\\n\", (double)nm_lookup1({xr:?}, rbp{case}, {nr}, rb{case}, {nbr}, {kr}, t1{case}), (double)nm_lookup2({xr:?}, {xc:?}, rbp{case}, {nr}, rb{case}, {nbr}, cbp{case}, {nc}, cb{case}, {nbc}, {kr}, t2_{case}));\n",
                nr = ar.bp.len(), nbr = ar.bounds.len(), nc = ac.bp.len(), nbc = ac.bounds.len(), kr = ar.kind.code()
            );
            assert_eq!(ar.kind, ac.kind);
            want.push((ar.at(ar.region(xr), xr, &t1), at2(&ar, &ac, ar.region(xr), ac.region(xc), xr, xc, &t2)));
        }
    }
    let program = format!(
        "#include <stdio.h>\n#include <math.h>\n#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\ntypedef double real_t;\n{C_LOOKUP}\n{src}\nint main(void)\n{{\n{calls}    return 0;\n}}\n"
    );
    let dir = std::env::temp_dir().join(format!("numera_ga1_lookup_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("l.c"), program).unwrap();
    let st = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wno-unused-function", "-O2", "-o"]).arg(dir.join("l")).arg(dir.join("l.c")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let out = String::from_utf8(Command::new(dir.join("l")).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.lines().count(), want.len());
    for (line, (w1, w2)) in out.lines().zip(&want) {
        let (g1, g2) = line.split_once(' ').unwrap();
        assert_eq!((hex(g1).to_bits(), hex(g2).to_bits()), (w1.to_bits(), w2.to_bits()), "{line} against {w1:?} {w2:?}");
    }
}

/// A number printed by C's `%a` (`[-]0x1.hhhp±d`, `nan`, `inf`).
fn hex(s: &str) -> f64 {
    match s {
        "nan" | "-nan" => return f64::NAN,
        "inf" => return f64::INFINITY,
        "-inf" => return f64::NEG_INFINITY,
        _ => {}
    }
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let s = s.strip_prefix("0x").unwrap();
    let (mant, exp) = s.split_once('p').unwrap();
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let mut m = u64::from_str_radix(int, 16).unwrap() as f64;
    for (k, c) in frac.chars().enumerate() {
        m += c.to_digit(16).unwrap() as f64 / 16f64.powi(k as i32 + 1);
    }
    let v = m * 2f64.powi(exp.parse().unwrap());
    if neg { -v } else { v }
}

/// GA-1, third group: the rate limiter's Rust and C give the same bits, on random rates,
/// sample times and inputs (and the first sample, with no previous output).
#[test]
fn ga1_rate_limiter_agrees_bit_for_bit() {
    use numera_sim::rate::{c_rate, rate_limit, step_bounds, C_RATE};
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return;
    };
    let mut seed = 23u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut calls, mut want) = (String::new(), Vec::new());
    for case in 0..600 {
        let (rising, falling, ts) = (next() * 20.0, -next() * 20.0, [0.001, 0.01, 0.1, 0.37][case % 4]);
        let (lo, hi) = step_bounds(rising, falling, ts);
        let prev = if case % 10 == 0 { f64::NAN } else { next() * 10.0 - 5.0 };
        // inside the bounds, at them, and outside
        let u = match case % 3 {
            0 => prev + lo + next() * (hi - lo),
            1 => prev + if next() < 0.5 { lo } else { hi },
            _ => next() * 40.0 - 20.0,
        };
        let u = if u.is_nan() { next() } else { u };
        let lit = |x: f64| if x.is_nan() { "NAN".to_string() } else { format!("{x:?}") };
        calls += &format!("    printf(\"%a\\n\", (double){});\n", c_rate(&lit(prev), &lit(u), &lit(lo), &lit(hi)));
        want.push(rate_limit(prev, u, lo, hi));
    }
    let program = format!(
        "#include <stdio.h>\n#include <math.h>\n#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\ntypedef double real_t;\n{C_RATE}\nint main(void)\n{{\n{calls}    return 0;\n}}\n"
    );
    let dir = std::env::temp_dir().join(format!("numera_ga1_rate_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("r.c"), program).unwrap();
    let st = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(dir.join("r")).arg(dir.join("r.c")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let out = String::from_utf8(Command::new(dir.join("r")).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.lines().count(), want.len());
    for (line, w) in out.lines().zip(&want) {
        assert_eq!(hex(line).to_bits(), w.to_bits(), "{line} against {w:?}");
    }
}

/// GA-1, sample hits and delays: `timing.rs` and its C give the same numbers bit for bit, and
/// the C's ring buffer reads a fixed-step history as the simulator's time-stamped one does.
#[test]
fn ga1_sample_hits_and_delays_agree_bit_for_bit() {
    use numera_sim::timing::{c_hit, c_hit_index, delay_len, hit_index, is_hit, ring_delay, step_divisor, step_offset, variable_delay, C_DELAY, C_VDELAY};
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return;
    };
    let mut seed = 41u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let lit = |x: f64| if x.is_nan() { "NAN".to_string() } else { format!("{x:?}") };
    let (mut calls, mut want) = (String::new(), Vec::new());
    // sample hits: the step counter against the divisor of a sample time and its offset
    for (ts, off, dt) in [(0.1, 0.0, 0.01), (0.05, 0.0, 0.001), (0.3, 0.1, 0.1), (1.0, 0.75, 0.25), (0.02, 0.0, 0.02), (0.1, 0.03, 0.01)] {
        let d = step_divisor(ts, dt).unwrap();
        let o = step_offset(off, dt).unwrap();
        for k in [0u64, 1, d - 1, d, d + 1, 2 * d, 7 * d + 3, 1000 * d, o, o + d, o + 5 * d, o.saturating_sub(1)] {
            calls += &format!("    {{ unsigned long K = {k}UL; printf(\"%a\\n\", (double)({})); }}\n", c_hit(d, o));
            want.push(if is_hit(k, d, o) { 1.0 } else { 0.0 });
            if is_hit(k, d, o) {
                calls += &format!("    {{ unsigned long K = {k}UL; printf(\"%a\\n\", (double)({})); }}\n", c_hit_index(d, o));
                want.push(hit_index(k, d, o) as f64);
            }
        }
    }
    assert_eq!(step_divisor(0.15, 0.1), None);
    assert_eq!(step_offset(0.015, 0.01), None);
    // a variable-step run that lands on the grid takes the same hits as a fixed-step one
    for (ts, off, dt) in [(0.1, 0.0, 0.01), (0.05, 0.0, 0.001), (0.3, 0.2, 0.1), (1.0, 0.25, 0.25), (0.07, 0.0, 0.01), (0.07, 0.06, 0.01)] {
        let d = step_divisor(ts, dt).unwrap();
        let o = step_offset(off, dt).unwrap();
        let mut k = 0;
        for step in 0..5000u64 {
            let due = numera_sim::timing::is_due(k, ts, off, step as f64 * dt);
            k += due as u64;
            assert_eq!(due, is_hit(step, d, o), "ts = {ts}, off = {off}, dt = {dt}, step {step}");
        }
    }
    assert!(!is_hit(0, 0, 0), "a continuous block has no sample hits");
    // variable delays: inside, at and beyond their bounds, NaN
    for case in 0..300 {
        let (lo, hi) = (next() * 0.01, 0.01 + next());
        let d = match case % 5 {
            0 => f64::NAN,
            1 => lo,
            2 => hi,
            3 => lo + next() * (hi - lo),
            _ => next() * 4.0 - 2.0,
        };
        calls += &format!("    printf(\"%a\\n\", (double)nm_vdelay({}, {}, {}));\n", lit(d), lit(lo), lit(hi));
        want.push(variable_delay(d, lo, hi));
    }
    // ring buffers: a signal sampled every dt, read at times before, on and between samples,
    // and past the newest stored (a delay shorter than a step: at a major step the current
    // sample is not stored yet, at the solver's stages it is)
    for case in 0..40 {
        let dt = [0.001, 0.01, 0.1, 0.37][case % 4];
        let delay = next() * 0.5 + dt;
        let n = delay_len(delay, dt);
        let steps = 3 * n + case; // the buffer has wrapped round
        let m = steps - case % 2; // the newest sample stored
        let u = |k: usize| (0.7 * k as f64 * dt).sin() + 0.1 * k as f64;
        let mut buf = vec![0.0; n];
        for k in 0..=m {
            buf[k % n] = u(k);
        }
        let vals: Vec<String> = buf.iter().map(|x| lit(*x)).collect();
        let _ = std::fmt::Write::write_fmt(&mut calls, format_args!("    {{ static const real_t b[{n}] = {{ {} }};\n", vals.join(", ")));
        let t = steps as f64 * dt;
        let mut hist = std::collections::VecDeque::new();
        for k in 0..=m {
            hist.push_back((k as f64 * dt, u(k)));
        }
        for s in [t - delay, t - (n as f64 - 2.0) * dt, t - dt * 0.5, -dt, t - delay * next(), t - 0.3 * dt, t, t + 0.4 * dt] {
            calls += &format!("      printf(\"%a\\n\", (double)nm_delay({}, b, {n}, {}, 0.0, {m}LL));\n", lit(s), lit(dt));
            let r = ring_delay(s, &buf, dt, 0.0, m as i64);
            if s >= m as f64 * dt {
                assert_eq!(r, u(m), "past the newest sample: the newest");
            }
            want.push(r);
            // where the buffer still holds the samples, the simulator of a fixed-step run reads
            // its history bit for bit as the C reads the buffer (an adaptive run, to rounding)
            if s >= t - (n as f64 - 2.0) * dt || s < 0.0 {
                let h = numera_sim::engine::history_delay(&hist, s, 0.0, Some(dt));
                assert_eq!(h.to_bits(), r.to_bits(), "s = {s}: history {h} against buffer {r}");
                let h = numera_sim::engine::delayed(&hist, s, 0.0);
                assert!((h - r).abs() <= 1e-12 * (1.0 + h.abs()), "s = {s}: history {h} against buffer {r}");
            }
        }
        calls += "    }\n";
    }
    // a variable-step history (times off any grid) keeps the same rules
    let h: std::collections::VecDeque<(f64, f64)> = [(0.0, 1.0), (0.03, 2.0), (0.1, 4.0)].into();
    for (s, want) in [(-0.01, 9.0), (0.0, 1.0), (0.015, 1.5), (0.065, 3.0), (0.1, 4.0), (0.2, 4.0)] {
        assert_eq!(numera_sim::timing::read_history(&h, s, 9.0, None), want, "s = {s}");
        assert_eq!(numera_sim::timing::read_history(&h, s, 9.0, Some(0.01)), want, "s = {s} (not on the grid of 0.01)");
    }
    let program = format!(
        "#include <stdio.h>\n#include <math.h>\n#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\ntypedef double real_t;\n{C_VDELAY}{C_DELAY}int main(void)\n{{\n{calls}    (void)nm_delay_from;\n    return 0;\n}}\n"
    );
    let dir = std::env::temp_dir().join(format!("numera_ga1_timing_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.c"), program).unwrap();
    let st = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(dir.join("t")).arg(dir.join("t.c")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let out = String::from_utf8(Command::new(dir.join("t")).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.lines().count(), want.len());
    for (line, w) in out.lines().zip(&want) {
        assert_eq!(hex(line).to_bits(), w.to_bits(), "{line} against {w:?}");
    }
}

// ---- networks that switch their states (dynamic state selection) in C ----

/// The Cartesian pendulum of M8 as one network block: released from `theta0` it passes the
/// horizontal and the bottom, switching between x and y as its states.
fn cartesian_pendulum(theta0: f64, solver: &str, dt: f64, t_end: f64, driven: bool) -> Model {
    use numera_sim::physical::{lang, library, network};
    let src = r#"model Pendulum
         parameter Real L(unit = "m") = 1;
         parameter Real g(unit = "m/s2") = 9.81;
         parameter Real theta0(unit = "rad") = 2;
         parameter Real d(unit = "1/s") = 0;
         input Real f(unit = "m/s2");
         Real x(unit = "m", start = L * sin(theta0));
         Real y(unit = "m", start = -L * cos(theta0));
         Real vx(unit = "m/s", start = 0);
         Real vy(unit = "m/s", start = 0);
         Real lam(unit = "1/s2");
         output Real px(unit = "m");
         output Real py(unit = "m");
       equation
         der(x) = vx;
         der(y) = vy;
         der(vx) = -lam * x - d * vx + f;
         der(vy) = -lam * y - g - d * vy;
         x^2 + y^2 = L^2;
         px = x;
         py = y;
       end Pendulum;"#;
    let src = if driven { src.to_string() } else { src.replace("input Real f(unit = \"m/s2\");", "").replace(" + f;", ";") };
    let mut lib: std::collections::HashMap<String, lang::Class> = library::classes().clone();
    for c in lang::parse(&src).unwrap() {
        lib.insert(c.name.clone(), c);
    }
    let comp = library::resolve(&lib["Pendulum"], &lib).unwrap();
    let params: std::collections::BTreeMap<String, f64> = [("theta0".to_string(), theta0), ("d".to_string(), 0.1)].into();
    let net = network::build(&[network::Instance { id: "P", comp: &comp, params: &params }], &[], Default::default()).unwrap();
    assert!(net.selects_states());
    let mut blocks = r#"[{"id":"px","type":"outport"},{"id":"py","type":"outport"}"#.to_string();
    if driven {
        blocks.push_str(r#",{"id":"push","type":"sine","amplitude":2,"frequency":0.7}"#);
    }
    let mut model = parse_model(&format!(r#"{{"name":"pend","dt":{dt},"t_end":{t_end},"solver":"{solver}","blocks":{blocks}],"connections":[]}}"#)).unwrap();
    model.blocks.push(model::Block::new("P", model::BlockKind::PhysicalNetwork(std::sync::Arc::new(net))));
    model.connections.push(("P:1".into(), "px".into()));
    model.connections.push(("P:2".into(), "py".into()));
    if driven {
        model.connections.push(("push".into(), "P".into()));
    }
    model
}

/// The generated C switches its states where the simulator does and gives the same
/// positions at every step: RK4 and Euler, free and driven by a signal, ROS2.
#[test]
fn generated_c_matches_simulation_dynamic_state_selection() {
    let m = cartesian_pendulum(2.0, "rk4", 0.001, 4.0, false);
    // it does switch: x near the bottom, y near the horizontal
    let r = simulate(&m).unwrap();
    let px = &r.signals["px"];
    assert!(px.iter().any(|&x| x > 0.99) && px.iter().any(|&x| x < -0.99), "it swings through");
    check_sil(&m, "pend_rk4");
    check_sil(&cartesian_pendulum(2.0, "euler", 0.0002, 2.0, false), "pend_euler");
    check_sil(&cartesian_pendulum(2.5, "rk4", 0.002, 5.0, true), "pend_driven");
    check_sil(&cartesian_pendulum(2.0, "ros2", 0.002, 3.0, false), "pend_ros2");
}

/// Planar mechanics in C: the double pendulum (joint coordinates, explicit) and the
/// slider-crank (a closed loop: its constraints solved by Newton inside every step).
#[test]
fn generated_c_matches_simulation_planar_mechanics() {
    let mut m = physical_example("double_pendulum", "rk4", 0.002, 3.0);
    m.blocks.retain(|b| b.id != "path");
    m.connections.retain(|(_, d)| !d.starts_with("path"));
    check_sil(&m, "planar_double");
    check_sil(&physical_example("slider_crank", "rk4", 0.001, 1.0), "planar_crank");
}

/// A nonvirtual bus is a C struct inside the model too: its bus creator fills a struct of the
/// bus type (values in their data types) and bus selectors read it, also through subsystem
/// ports; a typed top-level inport's selectors read the input struct.
#[test]
fn nonvirtual_buses_are_structs_inside_the_generated_c() {
    let code = generate_c(&parse_model(&conditional::with_solver(conditional::TYPED_BUS, "rk4")).unwrap()).unwrap();
    let c = &code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().1;
    assert!(c.contains("static Status B"), "{c}");
    assert!(c.contains(".mode = (int8_t)y["), "{c}");
    assert!(c.contains(".on = (unsigned char)y["), "{c}");
    // the selector in the subsystem
    assert!(c.lines().any(|l| l.contains("(real_t)B") && l.contains(".motion.speed;") && l.contains("sub__sel")), "{c}");
    // the selector of the typed inport `cmd`
    assert!(c.lines().any(|l| l.contains("_U.cmd.pos[0];") && l.contains("pick")), "{c}");
    // through a delay, a switch and a merge, and made in conditional subsystems: a struct each
    let code = generate_c(&parse_model(&conditional::with_solver(conditional::BUS_THROUGH, "rk4")).unwrap()).unwrap();
    let c = &code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().1;
    for id in ["bc", "pos__b", "neg__b"] {
        assert!(c.lines().any(|l| l.contains(".n = (int8_t)y[") && l.contains(&format!("/* {id}: its nonvirtual bus */"))), "{id}: {c}");
    }
    // the delay's state is a struct, the switch and the merge pick structs: no numbers in between
    assert!(c.contains("static Pair D") && c.lines().any(|l| l.contains("/* d: its state, a struct */") && l.contains(" = B")), "{c}");
    assert!(c.lines().any(|l| l.contains("/* d (unit_delay) */") && l.contains("B") && l.contains(" = D")), "{c}");
    assert!(c.lines().any(|l| l.contains("/* sw (switch) */") && l.contains(">= 0.5 ? B")), "{c}");
    assert!(c.lines().any(|l| l.contains("/* m (merge) */") && l.contains(" = B")), "{c}");
    for id in ["d", "sw", "m"] {
        assert!(!c.contains(&format!("/* {id}: its nonvirtual bus */")), "{id} fills its struct from y: {c}");
    }
    for id in ["sd", "ss", "sm"] {
        assert!(c.lines().any(|l| l.contains("= (real_t)B") && l.contains(&format!("/* {id} ("))), "{id}: {c}");
    }
    // and the outports of the action subsystems, which hold theirs while they do not run
    assert_eq!(c.matches("static Pair B").count(), 8, "{c}");
    // in conditional subsystems: the state and the held output are structs too, and are reset
    // with the subsystem
    let code = generate_c(&parse_model(&conditional::with_solver(conditional::BUS_IN_CONDITIONAL, "rk4")).unwrap()).unwrap();
    let c = &code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().1;
    for id in ["held__d", "held__sw", "fresh__d", "fresh__h", "trig__d"] {
        assert!(!c.contains(&format!("/* {id}: its nonvirtual bus */")), "{id} fills its struct from y: {c}");
        assert!(c.lines().any(|l| l.starts_with("static Pair GB") && l.contains(&format!("/* {id}: "))), "{id}: no held struct: {c}");
    }
    assert!(c.lines().any(|l| l.contains("if (en && !M[") && l.contains(".n = (int8_t)(-4") && l.contains("GB")), "the delay of `fresh` is not reset: {c}");
}

/// Live tuning of transfer functions: the generated C computes their realizations from `num`
/// and `den` in `<model>_params_changed()`. New coefficients written into the parameter struct
/// give what a simulation with those coefficients gives; the coefficients that would change the
/// realization's order or feedthrough are held by the tuning table's ranges.
#[test]
fn transfer_function_coefficients_are_tuned_in_the_generated_c() {
    let make = |tf1: &str, tf2: &str, dtf: &str, dtf0: &str| -> Model {
        let json = format!(
            r#"{{"name":"tftune","dt":0.002,"t_end":2,"solver":"rk4","target":{{"board":"nucleo_f446re","tuning":true}},
             "blocks":[{{"id":"s","type":"sine","amplitude":1,"frequency":1.3}},
              {{"id":"tf1","type":"transfer_fn",{tf1}}},{{"id":"tf2","type":"transfer_fn",{tf2}}},
              {{"id":"dtf","type":"discrete_tf","ts":0.01,{dtf}}},{{"id":"dtf0","type":"discrete_tf",{dtf0}}},
              {{"id":"y1","type":"outport"}},{{"id":"y2","type":"outport"}},{{"id":"y3","type":"outport"}},{{"id":"y4","type":"outport"}}],
             "connections":[["s","tf1"],["s","tf2"],["s","dtf"],["s","dtf0"],["tf1","y1"],["tf2","y2"],["dtf","y3"],["dtf0","y4"]]}}"#
        );
        parse_model(&json).unwrap()
    };
    let before = make(r#""num":[1,2],"den":[1,3,2]"#, r#""num":[2,1],"den":[1,4]"#, r#""num":[0.5,0.1],"den":[0,1,-0.6]"#, r#""num":[0,0.3],"den":[1,-0.5]"#);
    let after = make(r#""num":[-1,5],"den":[2,1,8]"#, r#""num":[0.5,3],"den":[1,0.5]"#, r#""num":[0.2,-0.4],"den":[0,2,-0.2]"#, r#""num":[0,1.5],"den":[1,0.9]"#);
    // without changes: the simulation (check_sil runs the tuned C too)
    check_sil(&before, "tftune");
    let code = generate_c(&before).unwrap();
    let src = &code.files.iter().find(|(n, _)| n == "tftune.c").unwrap().1;
    assert!(src.contains("static real_t TF1[5];") && src.contains("void tftune_params_changed(void)") && src.contains("tftune_P.tf1__den[0]"), "{src}");
    // the same program, with the coefficients of `after` written in after init
    let main = &code.files.iter().find(|(n, _)| n == "main.c").unwrap().1;
    let mut writes = String::new();
    for (id, num, den) in [("tf1", "-1,5", "2,1,8"), ("tf2", "0.5,3", "1,0.5"), ("dtf", "0.2,-0.4", "0,2,-0.2"), ("dtf0", "0,1.5", "1,0.9")] {
        for (key, list) in [("num", num), ("den", den)] {
            for (k, v) in list.split(',').enumerate() {
                writes += &format!(" tftune_P.{id}__{key}[{k}] = {v};");
            }
        }
    }
    let main = main.replacen("tftune_init();", &format!("tftune_init();{writes} tftune_params_changed();"), 1);
    assert!(main.contains("tftune_params_changed();"));
    let Some(exe) = build_c(&before, "tftune_after", &[], Some(&main)) else { return };
    let csv = String::from_utf8(Command::new(&exe).output().unwrap().stdout).unwrap();
    let names: Vec<&str> = csv.lines().next().unwrap().split(',').skip(1).collect();
    let sim = simulate(&after).unwrap();
    for (k, l) in csv.lines().skip(1).enumerate() {
        for (c, v) in l.split(',').skip(1).enumerate() {
            let want = sim.signals[names[c]][k];
            assert!((v.parse::<f64>().unwrap() - want).abs() < 1e-9 * (1.0 + want.abs()), "step {k} {}: C {v} vs sim {want}", names[c]);
        }
    }
    // the tuning table: den's leading zero stays 0 and its first coefficient keeps its sign;
    // num[0] of a function without feedthrough stays 0
    let project = generate(&before).unwrap();
    let tuning = &project.files.iter().find(|f| f.0 == "src/tuning.c").unwrap().1;
    assert!(tuning.contains("&tftune_P.dtf__den[0], 0.0, 0.0 }") && tuning.contains("&tftune_P.dtf__den[1], 2.2250738585072014e-308, INFINITY }"), "{tuning}");
    assert!(tuning.contains("&tftune_P.dtf0__num[0], 0.0, 0.0 }") && tuning.contains("&tftune_P.tf2__num[0], (-INFINITY), INFINITY }"), "{tuning}");
}

/// A nonvirtual bus of two types (a double and an int8) through a fixed-point subsystem, in
/// a delay there (whose state is a struct of raw values) and a gain (a vector), then out through a delay
/// outside (a struct of the model) and as a struct outport. The ports of the subsystem convert
/// between the model's structs and the raw values directly (no element through y on the way
/// in, no fill from y on the way out), and the C follows the simulation within the formats'
/// tolerances.
const BUS_FIXED: &str = r#"{"name":"busfixed","dt":0.01,"t_end":2,"solver":"rk4",
 "bus_types":{"Pair":[{"name":"a"},{"name":"n","type":"int8"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":3},
 {"id":"r","type":"ramp","slope":20},
 {"id":"bc","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},
 {"id":"fx","type":"subsystem","fixed_point":{"word":16},"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","ts":0.05,"x0":[0.5,2]},{"id":"y","type":"outport"},
   {"id":"g","type":"gain","k":0.5},{"id":"z","type":"outport"}],
  "connections":[["u","d"],["d","y"],["u","g"],["g","z"]]},
 {"id":"d2","type":"unit_delay","ts":0.05},
 {"id":"sel","type":"bus_selector","select":["a","n"]},
 {"id":"oa","type":"outport"},{"id":"on","type":"outport"},{"id":"og","type":"outport"},{"id":"ob","type":"outport"}],
 "connections":[["s","bc:1"],["r","bc:2"],["bc","fx"],["fx:1","d2"],["d2","sel"],["sel:1","oa"],["sel:2","on"],["fx:2","og"],["fx:1","ob"]]}"#;

#[test]
fn a_struct_bus_through_a_fixed_point_subsystem_is_converted_at_its_ports() {
    let model = parse_model(BUS_FIXED).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let plan = numera_sim::firmware::fixed::plan_fixed(&model, "fx", &numera_sim::firmware::fixed::FixedOptions::of(&fx, false)).unwrap();
    let code = generate_c(&model).unwrap();
    let src = &code.files.iter().find(|(n, _)| n == "busfixed.c").unwrap().1;
    // the input port reads the bus creator's struct, the output ports fill their own structs
    // from raw values; the delay inside keeps a struct of raw values
    assert!(src.contains("static void fx_fx_in1(const Pair *b)") && src.lines().any(|l| l.trim_start().starts_with("fx_fx_in1(&B")), "{src}");
    // (the gain's output is a vector, not a bus: only the first output port is one)
    assert!(src.lines().any(|l| l.contains("fx_fx_out1(&B")) && !src.contains("fx_fx_out2"), "{src}");
    // and no struct of the subsystem's ports is filled from y
    let y_port = format!("fx{}y: its nonvirtual bus */", model::PATH_SEP);
    assert!(!src.lines().any(|l| l.contains(&y_port) && l.contains("= (")), "{src}");
    assert!(src.contains("_Pair_q fx_fx_D"), "{src}");
    let Some((names, rows)) = run_generated_c(&model, "busfixed") else { return };
    let sim = simulate(&model).unwrap();
    for (col, name) in names.iter().enumerate() {
        // og is the gain's output (the subsystem's second), the rest come from the delay
        let tol = plan.outputs[if name.starts_with("og") { 1 } else { 0 }].tolerance;
        let worst = rows.iter().enumerate().map(|(s, row)| (row[col + 1] - sim.signals[name][s]).abs()).fold(0.0, f64::max);
        assert!(worst <= tol, "{name}: {worst:e} > {tol:e}");
    }
    // oa, on, og (a and n), ob (a and n)
    assert_eq!(names.len(), 6, "{names:?}");
}

/// Script blocks with vector inputs, outputs, parameters and state, continuous and sampled.
const VECTOR_SCRIPTS: &str = r#"{"name":"vecscripts","dt":0.01,"t_end":2,"solver":"SOLVER",
  "blocks":[
    {"id":"s","type":"sine","frequency":0.8,"amplitude":2},
    {"id":"c","type":"constant","value":[0.5,-1,2]},
    {"id":"g","type":"gain","k":[1,2,-1]},
    {"id":"sum","type":"sum","signs":"++"},
    {"id":"f","type":"script","inputs":["u","w"],"outputs":["y","m"],"output_widths":[3,1],"params":{"K":[2,-1,0.5]},
     "code":"y = K .* u + w;\ny(2) = y(2) - u(end);\nm = sum(u) + max(u) * min(y);"},
    {"id":"acc","type":"script","inputs":["u"],"outputs":["total","last"],"output_widths":[3,1],"state":{"s":[0,1,2],"n":0},"ts":0.05,
     "code":"n = n + 1;\nfor k = 1:3\n  s(k) = 0.9 * s(k) + 0.1 * u(k) * k;\nend\ntotal = s;\nlast = s(end) + n;"},
    {"id":"x","type":"integrator","initial":[0,0,0]},
    {"id":"y_f","type":"outport"},{"id":"y_m","type":"outport"},{"id":"y_t","type":"outport"},{"id":"y_l","type":"outport"},{"id":"y_x","type":"outport"}],
  "connections":[["s","g"],["g","sum:1"],["c","sum:2"],["sum","f:1"],["s","f:2"],["f:1","y_f"],["f:2","y_m"],
    ["f:1","acc"],["acc:1","y_t"],["acc:2","y_l"],["f:1","x"],["x","y_x"]]}"#;

#[test]
fn generated_c_matches_simulation_vector_scripts() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&VECTOR_SCRIPTS.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("vecscripts_{solver}"));
    }
}

/// Sample-time offsets: discrete blocks of one rate at different offsets, a random number and
/// a script block, against the generated C, and the hits where they belong.
const OFFSETS: &str = r#"{"name":"offsets","dt":0.01,"t_end":1.5,"solver":"SOLVER",
  "blocks":[
    {"id":"r","type":"ramp","slope":1},
    {"id":"z0","type":"zoh","ts":0.1},
    {"id":"z3","type":"zoh","ts":0.1,"ts_offset":0.03},
    {"id":"d","type":"unit_delay","ts":0.1,"ts_offset":0.05,"x0":-1},
    {"id":"i","type":"discrete_integrator","ts":0.2,"ts_offset":0.07,"x0":0.5},
    {"id":"rn","type":"random_number","seed":5,"ts":0.05,"ts_offset":0.02},
    {"id":"f","type":"script","inputs":["u"],"outputs":["y"],"state":{"n":0},"ts":0.1,"ts_offset":0.09,"code":"n = n + 1;\ny = n + u;"},
    {"id":"y0","type":"outport"},{"id":"y3","type":"outport"},{"id":"yd","type":"outport"},{"id":"yi","type":"outport"},
    {"id":"yr","type":"outport"},{"id":"yf","type":"outport"}],
  "connections":[["r","z0"],["r","z3"],["r","d"],["r","i"],["r","f"],["z0","y0"],["z3","y3"],["d","yd"],["i","yi"],["rn","yr"],["f","yf"]]}"#;

#[test]
fn generated_c_matches_simulation_sample_time_offsets() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&OFFSETS.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("offsets_{solver}"));
    }
}

#[test]
fn sample_time_offsets_move_the_hits() {
    for solver in ["rk4", "dopri45"] {
        let m = parse_model(&OFFSETS.replace("SOLVER", solver)).unwrap();
        let r = simulate(&m).unwrap();
        let at = |name: &str, t: f64| {
            let k = r.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap_or_else(|| panic!("{solver}: no point at {t}"));
            r.signals[name][k]
        };
        // the zoh with offset 0.03 holds 0 (its initial output) until 0.03, then the ramp at 0.03, 0.13, …
        assert_eq!(at("y3", 0.02), 0.0, "{solver}");
        assert!((at("y3", 0.03) - 0.03).abs() < 1e-12, "{solver}");
        assert!((at("y3", 0.12) - 0.03).abs() < 1e-12, "{solver}");
        assert!((at("y3", 0.13) - 0.13).abs() < 1e-12, "{solver}");
        assert!((at("y0", 0.12) - 0.1).abs() < 1e-12, "{solver}");
        // the unit delay keeps its initial value through its first hit at 0.05 and puts out u(0.05) from 0.15
        assert_eq!(at("yd", 0.1), -1.0, "{solver}");
        assert!((at("yd", 0.15) - 0.05).abs() < 1e-12, "{solver}");
        // the script runs first at 0.09: n = 1, y = 1 + 0.09
        assert_eq!(at("yf", 0.08), 0.0, "{solver}");
        assert!((at("yf", 0.09) - 1.09).abs() < 1e-12, "{solver}");
        assert!((at("yf", 0.19) - 2.19).abs() < 1e-12, "{solver}");
    }
    // an offset that is not less than the sample time, on a continuous block, or off the grid
    for (block, want) in [
        (r#"{"id":"z","type":"zoh","ts":0.1,"ts_offset":0.1}"#, "less than the sample time"),
        (r#"{"id":"z","type":"gain","k":1,"ts_offset":0.1}"#, "needs a discrete block"),
        (r#"{"id":"z","type":"zoh","ts":0.1,"ts_offset":0.015}"#, "whole multiple of the step"),
    ] {
        let m = parse_model(&format!(r#"{{"name":"o","dt":0.01,"t_end":0.1,"blocks":[{{"id":"c","type":"constant","value":1}},{block},{{"id":"y","type":"outport"}}],"connections":[["c","z"],["z","y"]]}}"#)).unwrap();
        let e = simulate(&m).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
}

/// A unit delay with a sample-time offset inside a fixed-point subsystem: the model's C runs it
/// at the offset hits and holds x0 until the first, as the simulation does (within its step).
#[test]
fn a_sample_time_offset_inside_a_fixed_point_subsystem() {
    let json = r#"{"name":"fxoff","dt":0.01,"t_end":1,"solver":"rk4","blocks":[
 {"id":"r","type":"ramp","slope":2},
 {"id":"fx","type":"subsystem","fixed_point":{"word":16},"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","ts":0.1,"ts_offset":0.04,"x0":0.75},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"o","type":"outport"}],
 "connections":[["r","fx"],["fx","o"]]}"#;
    let model = parse_model(json).unwrap();
    let sim = simulate(&model).unwrap();
    let k = |t: f64| sim.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap();
    assert_eq!(sim.signals["o"][k(0.1)], 0.75);
    assert!((sim.signals["o"][k(0.14)] - 0.08).abs() < 1e-12);
    let Some((names, rows)) = run_generated_c(&model, "fxoff") else { return };
    let worst = rows.iter().enumerate().map(|(s, row)| (row[1] - sim.signals[&names[0]][s]).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-3, "{worst:e}: {:?} against {:?}", rows[..20].iter().map(|r| r[1]).collect::<Vec<_>>(), &sim.signals[&names[0]][..20]);
}

/// A heat1d block (a temperature end driven by a sine, a flux end, a source) at its nodes and
/// at points between them, in generated C.
const HEAT: &str = r#"{"name":"heat","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"a","type":"sine","amplitude":20,"frequency":0.5,"bias":50},
 {"id":"b","type":"step","time":1,"final":-3},
 {"id":"q","type":"constant","value":2},
 {"id":"h","type":"heat1d","length":0.5,"nodes":6,"k":0.2,"rho":2,"cp":0.5,"right":"flux","source":true,"t0":[20,21,22,23,24,25]},
 {"id":"hp","type":"heat1d","length":0.5,"nodes":6,"k":0.2,"rho":2,"cp":0.5,"points":[0,0.07,0.25,0.5]},
 {"id":"T","type":"outport"},{"id":"Tp","type":"outport"}],
 "connections":[["a","h:1"],["b","h:2"],["q","h:3"],["h","T"],["a","hp:1"],["b","hp:2"],["hp","Tp"]]}"#;

#[test]
fn generated_c_matches_simulation_heat1d() {
    for solver in ["rk4", "euler"] {
        let m = parse_model(&HEAT.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("heat_{solver}"));
    }
}

/// Each element of a nonvirtual (struct) bus in its own fixed-point format, through the model's
/// struct ports of a fixed-point subsystem (the port conversions in `codegen.rs`) and a delay
/// inside: a tiny and a large double, an int8, an int16 and a nested bus. The C follows the
/// simulation within each element's own step.
const BUS_ELEMENTS: &str = r#"{"name":"buselems","dt":0.01,"t_end":2,"solver":"rk4",
 "bus_types":{"Inner":[{"name":"c"}],
   "Mix":[{"name":"small"},{"name":"big"},{"name":"n","type":"int8"},{"name":"m","type":"int16"},{"name":"in","bus":"Inner"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":0.004,"bias":0.005},
 {"id":"r","type":"ramp","slope":450},
 {"id":"rn","type":"ramp","slope":40},
 {"id":"rm","type":"ramp","slope":-9000},
 {"id":"w","type":"sine","frequency":1,"amplitude":3},
 {"id":"bi","type":"bus_creator","inputs":1,"bus_type":"Inner","nonvirtual":true},
 {"id":"bc","type":"bus_creator","inputs":5,"bus_type":"Mix","nonvirtual":true},
 {"id":"fx","type":"subsystem","fixed_point":{"word":32},"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","ts":0.05},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"ob","type":"outport"}],
 "connections":[["w","bi"],["s","bc:1"],["r","bc:2"],["rn","bc:3"],["rm","bc:4"],["bi","bc:5"],["bc","fx"],["fx","ob"]]}"#;

#[test]
fn each_element_of_a_struct_bus_keeps_its_own_fixed_point_format_through_the_ports() {
    let model = parse_model(BUS_ELEMENTS).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let plan = numera_sim::firmware::fixed::plan_fixed(&model, "fx", &numera_sim::firmware::fixed::FixedOptions::of(&fx, false)).unwrap();
    let y = &plan.outputs[0];
    assert_eq!(y.tolerances.len(), 5, "{:?}", y.tolerances);
    // the tiny element is resolved far finer than the large one; the integers are exact
    assert!(y.tolerances[0] < 1e-6 && y.tolerances[1] > 1e-5, "{:?}", y.tolerances);
    let fmt: Vec<(i32, u32)> = y.formats.iter().map(|f| (f.frac, f.word)).collect();
    assert_eq!(fmt[2], (0, 8), "int8 in whole numbers: {fmt:?}");
    assert_eq!(fmt[3].0, 0, "int16 in whole numbers: {fmt:?}");
    let code = generate_c(&model).unwrap();
    let src = &code.files.iter().find(|(n, _)| n == "buselems.c").unwrap().1;
    // the struct goes in and out through the port functions
    assert!(src.lines().any(|l| l.trim_start().starts_with("fx_fx_in1(&B")) && src.lines().any(|l| l.contains("fx_fx_out1(&B")), "{src}");
    let Some((names, rows)) = run_generated_c(&model, "buselems") else { return };
    let sim = simulate(&model).unwrap();
    assert_eq!(names.len(), 5, "{names:?}");
    for (col, name) in names.iter().enumerate() {
        let tol = y.tolerances[col];
        let worst = rows.iter().enumerate().map(|(s, row)| (row[col + 1] - sim.signals[name][s]).abs()).fold(0.0, f64::max);
        assert!(worst <= tol, "{name}: {worst:e} > {tol:e}");
        if col == 2 || col == 3 {
            assert_eq!(worst, 0.0, "{name} is an integer element");
        }
    }
}

/// Networks in enabled subsystems: an RC that pauses (and, with `reset_states`, starts again
/// empty) and a half-wave rectifier whose diode switches modes only while it runs.
#[test]
fn generated_c_matches_simulation_network_in_enabled_subsystem() {
    for solver in ["rk4", "ros2"] {
        for reset in ["", r#","reset_states":true"#] {
            let json = r#"{"name":"enabled_net","dt":0.001,"t_end":3,"solver":"SOLVER",
              "blocks":[{"id":"en","type":"pulse","amplitude":1,"period":0.8,"duty":0.6,"delay":0.05},
                {"id":"rc","type":"subsystem","control":"enabled"RESET,
                 "blocks":[{"id":"V","type":"ConstantVoltage","V":1},{"id":"R","type":"Resistor","R":1},{"id":"C","type":"Capacitor","C":0.25},
                   {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v","type":"outport"}],
                 "connections":[["VS","v"]],
                 "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
                {"id":"s","type":"sine","amplitude":5,"frequency":3},
                {"id":"rect","type":"subsystem","control":"enabled"RESET,
                 "blocks":[{"id":"u","type":"inport"},{"id":"V","type":"SignalVoltage"},{"id":"D","type":"Diode","Ron":1},{"id":"R","type":"Resistor","R":100},
                   {"id":"C","type":"Capacitor","C":1e-3},{"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"y","type":"outport"}],
                 "connections":[["u","V"],["VS","y"]],
                 "links":[["V.p","D.p"],["D.n","R.p"],["D.n","C.p"],["R.n","G.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
                {"id":"vc","type":"outport"},{"id":"vr","type":"outport"}],
              "connections":[["en","rc"],["rc","vc"],["s","rect:1"],["en","rect:2"],["rect","vr"]]}"#;
            let m = parse_model(&json.replace("SOLVER", solver).replace("RESET", reset)).unwrap();
            check_sil(&m, &format!("phys_enabled_{solver}{}", reset.len()));
        }
    }
}

/// Networks in triggered subsystems: an RC driven by a ramp held from the latest trigger, and
/// a half-wave rectifier driven by a held sine whose diode switches modes between triggers.
#[test]
fn generated_c_matches_simulation_network_in_triggered_subsystem() {
    for solver in ["rk4", "ros2"] {
        let json = r#"{"name":"triggered_net","dt":0.001,"t_end":2,"solver":"SOLVER",
          "blocks":[{"id":"tr","type":"pulse","amplitude":1,"period":0.1,"duty":0.5,"delay":0.05},{"id":"ramp","type":"ramp","slope":1},
            {"id":"rc","type":"subsystem","control":"triggered","trigger":"rising",
             "blocks":[{"id":"u","type":"inport"},{"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1},{"id":"C","type":"Capacitor","C":0.25},
               {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v","type":"outport"}],
             "connections":[["u","V"],["VS","v"]],
             "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
            {"id":"s","type":"sine","amplitude":5,"frequency":3},
            {"id":"rect","type":"subsystem","control":"triggered","trigger":"either",
             "blocks":[{"id":"u","type":"inport"},{"id":"V","type":"SignalVoltage"},{"id":"D","type":"Diode","Ron":1},{"id":"R","type":"Resistor","R":100},
               {"id":"C","type":"Capacitor","C":1e-3},{"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"y","type":"outport"}],
             "connections":[["u","V"],["VS","y"]],
             "links":[["V.p","D.p"],["D.n","R.p"],["D.n","C.p"],["R.n","G.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
            {"id":"vc","type":"outport"},{"id":"vr","type":"outport"}],
          "connections":[["ramp","rc:1"],["tr","rc:2"],["rc","vc"],["s","rect:1"],["tr","rect:2"],["rect","vr"]]}"#;
        let m = parse_model(&json.replace("SOLVER", solver)).unwrap();
        check_sil(&m, &format!("phys_triggered_{solver}"));
    }
}

/// Round 15's library components in generated C: a Zener clamp on a sine, power and
/// potential sensors, a flywheel on a flexible coupling slowed by a fan load, bearing friction
/// that sticks, and a thermal resistor with a fixed heat flow.
#[test]
fn generated_c_matches_simulation_msl_components() {
    for solver in ["rk4", "ros2"] {
        let json = r#"{"name":"msl15","dt":0.0005,"t_end":3,"solver":"SOLVER",
          "blocks":[{"id":"s","type":"sine","amplitude":12,"frequency":6},{"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1000},
            {"id":"Z","type":"ZDiode","Vz":5.1,"Vf":0.6},{"id":"GL","type":"Conductor","G":1e-4},{"id":"GND","type":"Ground"},
            {"id":"PS","type":"PowerSensor"},{"id":"PH","type":"PotentialSensor"},
            {"id":"J1","type":"Inertia","J":0.5,"w0":20},{"id":"K","type":"RotationalSpringDamper","c":50,"d":0.5},{"id":"J2","type":"Inertia","J":0.2},
            {"id":"fan","type":"QuadraticSpeedDependentTorque","tau_nominal":-2,"w_nominal":20},{"id":"lin","type":"LinearSpeedDependentTorque","tau_nominal":-0.2,"w_nominal":20},
            {"id":"B","type":"RotationalFriction","tau_s":8,"tau_c":6},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},
            {"id":"Q","type":"FixedHeatFlow","Q_flow":10},{"id":"C","type":"HeatCapacitor","C":100,"T0":300},{"id":"RT","type":"ThermalResistor","R":2},
            {"id":"A","type":"FixedTemperature","T":300},{"id":"DT","type":"RelativeTemperatureSensor"},
            {"id":"vz","type":"outport"},{"id":"p","type":"outport"},{"id":"w","type":"outport"},{"id":"dT","type":"outport"}],
          "connections":[["s","V"],["PH","vz"],["PS","p"],["W","w"],["DT","dT"]],
          "links":[["V.p","PS.pc"],["PS.nc","R.p"],["R.n","Z.n"],["Z.p","GND.p"],["R.n","GL.p"],["GL.n","GND.p"],["V.n","GND.p"],["PS.pv","V.p"],["PS.nv","GND.p"],["PH.p","R.n"],
            ["J1.flange_b","K.flange_a"],["K.flange_b","J2.flange_a"],["J2.flange_b","fan.flange"],["J1.flange_a","lin.flange"],["J2.flange_b","B.flange_a"],["B.flange_b","F.flange"],["W.flange","J2.flange_a"],
            ["Q.port","C.port"],["C.port","RT.port_a"],["RT.port_b","A.port"],["DT.port_a","C.port"],["DT.port_b","A.port"]]}"#;
        let m = parse_model(&json.replace("SOLVER", solver)).unwrap();
        let r = simulate(&m).unwrap();
        // the clamp holds the node between −Vf and Vz, and the friction and loads slow the
        // shafts from 20 rad/s (the coupling still rings, and the friction catches it now and then)
        assert!(r.signals["vz"].iter().all(|v| (-0.61..=5.11).contains(v)), "clamp");
        assert!(r.signals["w"].last().unwrap().abs() < 1.0, "the shafts slow: {}", r.signals["w"].last().unwrap());
        check_sil(&m, &format!("msl15_{solver}"));
    }
}

/// Round 16: sources that read `time` (sine and step voltage, current, force and torque) in
/// generated C, with a step between the steps and one on a step.
#[test]
fn generated_c_matches_simulation_time_sources() {
    for solver in ["rk4", "ros2"] {
        let json = r#"{"name":"time16","dt":0.001,"t_end":0.5,"solver":"SOLVER",
          "blocks":[{"id":"V","type":"SineVoltage","V":3,"f":5,"phase":0.3,"offset":0.5,"startTime":0.0125},{"id":"R","type":"Resistor","R":100},{"id":"C","type":"Capacitor","C":1e-3},
            {"id":"I","type":"StepCurrent","I":0.01,"offset":-0.002,"startTime":0.2},{"id":"GND","type":"Ground"},{"id":"VM","type":"VoltageSensor"},
            {"id":"FS","type":"StepForce","F":4,"startTime":0.1},{"id":"FW","type":"SineForce","F":1,"f":3},{"id":"M","type":"Mass","m":2},{"id":"D","type":"Damper","d":1},{"id":"FX","type":"Fixed"},{"id":"P","type":"PositionSensor"},
            {"id":"TS","type":"StepTorque","tau0":1,"offset":0.2,"startTime":0.3},{"id":"TW","type":"SineTorque","tau0":0.5,"f":2},{"id":"J","type":"Inertia","J":0.25},{"id":"W","type":"AngularSpeedSensor"},
            {"id":"vc","type":"outport"},{"id":"s","type":"outport"},{"id":"w","type":"outport"}],
          "connections":[["VM","vc"],["P","s"],["W","w"]],
          "links":[["V.p","R.p"],["R.n","C.p"],["C.n","GND.p"],["V.n","GND.p"],["I.p","GND.p"],["I.n","C.p"],["VM.p","C.p"],["VM.n","GND.p"],
            ["FS.flange","M.flange_a"],["FW.flange","M.flange_a"],["M.flange_b","D.flange_a"],["D.flange_b","FX.flange"],["P.flange","M.flange_b"],
            ["TS.flange","J.flange_a"],["TW.flange","J.flange_a"],["W.flange","J.flange_b"]]}"#;
        let m = parse_model(&json.replace("SOLVER", solver)).unwrap();
        let r = simulate(&m).unwrap();
        assert!(r.signals["w"].last().unwrap().abs() > 0.5, "the inertia turns");
        check_sil(&m, &format!("time16_{solver}"));
    }
}

/// Round 16: a brake and a clutch on a motor's shafts, the force on and off by pulses (free
/// at zero force), in generated C.
#[test]
fn generated_c_matches_simulation_brake_and_clutch() {
    for solver in ["rk4", "ros2"] {
        let json = r#"{"name":"brake16","dt":0.0005,"t_end":3,"solver":"SOLVER",
          "blocks":[{"id":"tq","type":"constant","value":2},{"id":"T","type":"Torque"},{"id":"J1","type":"Inertia","J":0.5},
            {"id":"K","type":"Clutch","mu":0.5,"cgeo":0.1,"fn_max":100},{"id":"J2","type":"Inertia","J":0.2},
            {"id":"B","type":"Brake","mu":0.4,"cgeo":0.1,"fn_max":50},{"id":"pc","type":"pulse","amplitude":1,"period":1,"duty":0.6},
            {"id":"pb","type":"pulse","amplitude":0.8,"period":0.75,"duty":0.3,"delay":0.2},
            {"id":"W1","type":"AngularSpeedSensor"},{"id":"W2","type":"AngularSpeedSensor"},{"id":"w1","type":"outport"},{"id":"w2","type":"outport"}],
          "connections":[["tq","T"],["pc","K"],["pb","B"],["W1","w1"],["W2","w2"]],
          "links":[["T.flange","J1.flange_a"],["J1.flange_b","K.flange_a"],["K.flange_b","J2.flange_a"],["J2.flange_b","B.flange_a"],["W1.flange","J1.flange_a"],["W2.flange","B.flange_b"]]}"#;
        let m = parse_model(&json.replace("SOLVER", solver)).unwrap();
        let r = simulate(&m).unwrap();
        assert!(r.signals["w1"].last().unwrap() > &1.0, "the motor turns");
        check_sil(&m, &format!("brake16_{solver}"));
    }
}

/// The pneumatic example (a 5/2 valve, a double-acting cylinder, end stops): gas chambers with
/// choked and subsonic orifices, temperatures that follow compression, in generated C.
#[test]
fn generated_c_matches_simulation_pneumatic_cylinder() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/pneumatic_cylinder.nsim")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["solver"] = serde_json::json!("ros2");
    v["dt"] = serde_json::json!(1e-4);
    v["t_end"] = serde_json::json!(1.5);
    // the generated C's outputs are its outports
    for b in v["blocks"].as_array_mut().unwrap() {
        if b["type"] == "scope" {
            b["type"] = serde_json::json!("outport");
        }
    }
    let m = parse_model(&v.to_string()).unwrap();
    let r = simulate(&m).unwrap();
    // the rod reaches its end stop and starts back
    let s = &r.signals["rod"];
    assert!(s.iter().cloned().fold(f64::MIN, f64::max) > 0.099, "the rod runs out");
    assert!(*s.last().unwrap() < 0.09, "and back");
    // Windows' C library rounds `pow` differently from Rust's, and the stiff gas chambers grow
    // that: the last bit of every `pow` turned at random moved these signals by up to 3e-8
    check_sil_within(&m, "pneumatic_cylinder", if cfg!(windows) { 1e-7 } else { 1e-9 });
}

/// A 4/3 valve (closed centre) driven both ways by a 2 Hz sine, a cylinder whose chamber A
/// exchanges heat with the room through a wall, a mass and a damper.
#[test]
fn generated_c_matches_simulation_pneumatic_four_three_valve_and_heat() {
    let m = parse_model(
        r#"{"name":"valve43_heat","dt":1e-4,"t_end":1.0,"solver":"ros2",
  "blocks":[{"id":"cmd","type":"sine","amplitude":1,"frequency":12.566370614359172},
    {"id":"valve","type":"GasValve43","A_max":3e-6},
    {"id":"supply","type":"GasReservoir","p0":6e5},{"id":"exhaust","type":"GasReservoir"},
    {"id":"cyl","type":"GasCylinder"},{"id":"wall","type":"ThermalConductor","G":0.05},{"id":"room","type":"FixedTemperature","T":293.15},
    {"id":"load","type":"Mass","m":1},{"id":"fr","type":"Damper","d":400},{"id":"ground","type":"Fixed"},
    {"id":"stops","type":"HardStop","s_min":0,"s_max":0.1},{"id":"pos","type":"PositionSensor"},{"id":"pa","type":"GasPressureSensor"},
    {"id":"rod","type":"outport"},{"id":"p_a","type":"outport"},{"id":"T_a","type":"outport"}],
  "connections":[["cmd","valve"],["pos","rod"],["pa:1","p_a"],["pa:2","T_a"]],
  "links":[["supply.port","valve.P"],["valve.E","exhaust.port"],["valve.A","cyl.port_a"],["valve.B","cyl.port_b"],
    ["cyl.heat_a","wall.port_a"],["wall.port_b","room.port"],
    ["cyl.flange","load.flange_a"],["load.flange_b","fr.flange_a"],["fr.flange_b","ground.flange"],["pos.flange","load.flange_a"],["stops.flange","load.flange_a"],["pa.port","cyl.port_a"]]}"#,
    )
    .unwrap();
    let r = simulate(&m).unwrap();
    // the rod moves out, stepping back when the spool swaps (chamber A's larger area makes it
    // creep outwards over the cycles)
    let s = &r.signals["rod"];
    assert!(*s.last().unwrap() > 0.02, "the rod moves");
    assert!(s.windows(2).any(|w| w[1] < w[0] - 1e-6), "and steps back");
    check_sil(&m, "pneumatic_valve43_heat");
}
