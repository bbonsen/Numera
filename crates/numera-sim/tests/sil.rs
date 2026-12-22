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
    // the same with parameters that live tuning can change
    if model.target.is_none() {
        let target = serde_json::from_value(serde_json::json!({ "board": "nucleo_f446re", "tuning": true })).unwrap();
        check_sil(&Model { target: Some(target), ..model.clone() }, &format!("{tag}_tuning"));
    }
    let sim = simulate(model).unwrap();
    let Some((outs, rows)) = run_generated_c(model, tag) else { return };
    assert!(!outs.is_empty());
    assert_eq!(rows.len(), sim.t.len() - 1);
    // the same arithmetic gives the same bits; another C library (Windows' against Rust's)
    // may round a function differently in the last bit, which a stiff model can grow: allow
    // 1e-9 of the signal's size
    let size: Vec<f64> = outs.iter().map(|name| sim.signals[name].iter().fold(1.0f64, |a, v| a.max(v.abs()))).collect();
    for (k, row) in rows.iter().enumerate() {
        for (c, name) in outs.iter().enumerate() {
            let v = sim.signals[name][k];
            assert!((row[c + 1] - v).abs() < 1e-9 * size[c], "{tag} step {k} `{name}`: C {} vs sim {v}", row[c + 1]);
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
            ("between", fixed(BETWEEN)),
            ("exact", EXACT.replace("SOLVER", solver).replace("EXACT", "true")),
            ("sampled", EXACT.replace("SOLVER", solver).replace("EXACT", "false")),
        ] {
            check_sil(&parse_model(&json).unwrap(), &format!("chart_{tag}_{solver}"));
        }
    }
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
        for (tag, m) in [("enabled", ENABLED), ("triggered", TRIGGERED), ("fcall", FUNCTION_CALL), ("ifmerge", IF_MERGE), ("bus", BUS)] {
            check_sil(&parse_model(&with_solver(m, solver)).unwrap(), &format!("{tag}_{solver}"));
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
