//! Fixed-point C of a subsystem against the floating-point simulation of its test bench.

use numera_sim::firmware::fixed::{generate_fixed, FixedOptions};
use numera_sim::parse_model;
use std::process::Command;

/// A PI controller with limits, a comparison and a product, controlling a first-order plant
/// that follows a sine.
const LOOP: &str = r#"{"name":"loop","dt":0.001,"t_end":3,"solver":"rk4","blocks":[
    {"id":"ref","type":"sine","amplitude":1.5,"frequency":0.7,"bias":0.5},
    {"id":"ctrl","type":"subsystem","blocks":[
        {"id":"r","type":"inport"},{"id":"y","type":"inport"},
        {"id":"e","type":"sum","signs":"+-"},
        {"id":"kp","type":"gain","k":2.5},
        {"id":"i","type":"discrete_integrator","k":8},
        {"id":"pi","type":"sum","signs":"++"},
        {"id":"lim","type":"saturation","lower":-4,"upper":4},
        {"id":"pos","type":"relational","op":">"},
        {"id":"zero","type":"constant","value":0},
        {"id":"sq","type":"product"},
        {"id":"mag","type":"abs"},
        {"id":"big","type":"min_max","function":"max","inputs":2},
        {"id":"old","type":"unit_delay"},
        {"id":"pick","type":"switch","threshold":0.5},
        {"id":"u","type":"outport"},{"id":"above","type":"outport"},{"id":"energy","type":"outport"},{"id":"held","type":"outport"}],
     "connections":[["r","e:1"],["y","e:2"],["e","kp"],["e","i"],["kp","pi:1"],["i","pi:2"],["pi","lim"],["lim","u"],
        ["e","pos:1"],["zero","pos:2"],["pos","above"],["e","sq:1"],["e","sq:2"],["sq","energy"],
        ["e","mag"],["mag","big:1"],["old","big:2"],["big","old"],["e","pick:1"],["pos","pick:2"],["zero","pick:3"],["pick","held"]]},
    {"id":"plant","type":"transfer_fn","num":[1],"den":[0.2,1]},
    {"id":"view","type":"scope"}],
  "connections":[["ref","ctrl:1"],["plant","ctrl:2"],["ctrl:1","plant"],["ctrl:1","view"]]}"#;

fn host_cc() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    if cc.is_none() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "no C compiler");
    }
    cc
}

/// Compile the code and its test, and run the test: its output, and whether it passed.
fn replay(word: u32) -> Option<(String, bool, numera_sim::firmware::fixed::FixedCode)> {
    let cc = host_cc()?;
    let code = generate_fixed(&parse_model(LOOP).unwrap(), "ctrl", &FixedOptions { word, ..Default::default() }).unwrap();
    let d = std::env::temp_dir().join(format!("numera_fixed_{word}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let exe = d.join("replay");
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-O2"])
        .arg(d.join("ctrl_fx.c"))
        .arg(d.join("ctrl_fx_test.c"))
        .arg("-o")
        .arg(&exe)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&exe).output().unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    Some((String::from_utf8(run.stdout).unwrap(), run.status.success(), code))
}

#[test]
fn sixteen_bit_code_follows_the_simulation() {
    let Some((out, passed, code)) = replay(16) else { return };
    assert!(passed, "{out}");
    let u = code.outputs.iter().find(|p| p.name == "u").unwrap();
    // the stated tolerance is a small part of the range
    assert!(u.tolerance < 0.02, "{}", u.tolerance);
    let e = code.signals.iter().find(|s| s.name == "e").unwrap();
    assert_eq!(e.format.word, 16);
    assert!(e.range.0 < 0.0 && e.range.1 > 0.0);
    // the header names every format; the code uses no floating point
    let h = &code.files[0].1;
    assert!(h.contains("int32_t u;") && h.contains("#define CTRL_FX_IN_R_FRAC"), "{h}");
    let c = &code.files[1].1;
    assert!(!c.contains("double") && !c.contains("float"), "{c}");
    println!("{out}");
}

#[test]
fn thirty_two_bit_code_is_closer() {
    let Some((out, passed, code)) = replay(32) else { return };
    assert!(passed, "{out}");
    let largest = |text: &str, name: &str| -> f64 {
        text.lines().find(|l| l.starts_with(&format!("{name}:"))).unwrap().split_whitespace().nth(3).unwrap().trim_end_matches(',').parse().unwrap()
    };
    assert!(largest(&out, "u") < 1e-4, "{out}");
    assert_eq!(largest(&out, "above"), 0.0, "{out}");
    let _ = code;
}

#[test]
fn what_has_no_fixed_point_code_is_refused() {
    let m = |inner: &str, conn: &str| {
        parse_model(&format!(
            r#"{{"name":"m","dt":0.01,"t_end":1,"blocks":[{{"id":"c","type":"constant","value":1}},
            {{"id":"s","type":"subsystem","blocks":[{{"id":"x","type":"inport"}},{inner},{{"id":"y","type":"outport"}}],"connections":[{conn}]}}],
            "connections":[["c","s"]]}}"#
        ))
        .unwrap()
    };
    let refused = |model, want: &str| {
        let e = generate_fixed(&model, "s", &FixedOptions::default()).err().unwrap();
        assert!(e.contains(want), "{e}");
    };
    refused(m(r#"{"id":"k","type":"integrator"}"#, r#"["x","k"],["k","y"]"#), "`integrator` block has no fixed-point code");
    refused(m(r#"{"id":"k","type":"dead_zone","start":-0.1,"end":0.1}"#, r#"["x","k"],["k","y"]"#), "`dead_zone` block");
    refused(m(r#"{"id":"k","type":"gain","k":[1,2]},{"id":"t","type":"discrete_tf","num":[1],"den":[1,-0.5]}"#, r#"["x","k"],["k","t"],["t","y"]"#), "scalar input");
    let ok = m(r#"{"id":"k","type":"gain","k":3}"#, r#"["x","k"],["k","y"]"#);
    assert!(generate_fixed(&ok, "c", &FixedOptions::default()).err().unwrap().contains("not a subsystem"));
    assert!(generate_fixed(&ok, "s", &FixedOptions { word: 40, ..Default::default() }).is_err());
    generate_fixed(&ok, "s", &FixedOptions::default()).unwrap();
}

/// Vectors, lookup tables, a discrete transfer function and blocks at four sample rates.
const RICH: &str = r#"{"name":"rich","dt":0.001,"t_end":2,"solver":"rk4","blocks":[
    {"id":"a","type":"sine","amplitude":1.8,"frequency":1},
    {"id":"b","type":"sine","amplitude":0.7,"frequency":3,"phase":1},
    {"id":"v","type":"mux","inputs":2},
    {"id":"dsp","type":"subsystem","fixed_point":{"word":16,"signals":{"g":{"word":24},"st":{"frac":10}}},"blocks":[
        {"id":"x","type":"inport"},{"id":"vec","type":"inport"},
        {"id":"g","type":"gain","k":[1.5,-0.5]},
        {"id":"tot","type":"sum","signs":"+"},
        {"id":"peak","type":"min_max","function":"max","inputs":1},
        {"id":"lk","type":"lookup1d","breakpoints":[-2,-1,0,1,2],"table":[4,1,0,1,4]},
        {"id":"st","type":"lookup1d","breakpoints":[-1,0,1],"table":[-3,0,3],"interp":"previous"},
        {"id":"nr","type":"lookup1d","breakpoints":[-1,1],"table":[-0.5,0.5],"interp":"nearest"},
        {"id":"tf","type":"discrete_tf","num":[0.05],"den":[1,-0.95],"ts":0.005},
        {"id":"dl","type":"unit_delay","ts":0.01},
        {"id":"zh","type":"zoh","ts":0.004},
        {"id":"di","type":"discrete_integrator","k":2,"ts":0.002},
        {"id":"l2","type":"lookup2d","row_breakpoints":[-2,-1,0,1,2],"col_breakpoints":[-1,0,1],"extrap":"linear",
         "table":[[1,0,2],[0.5,-1,1],[0,0,0],[-1,0.5,1.5],[2,1,-2]]},
        {"id":"l2n","type":"lookup2d","row_breakpoints":[-1,0,1],"col_breakpoints":[-2,0,2],"interp":"nearest","table":[[1,2,3],[4,5,6],[7,8,9]]},
        {"id":"o_vec","type":"outport"},{"id":"o_tot","type":"outport"},{"id":"o_peak","type":"outport"},{"id":"o_lk","type":"outport"},
        {"id":"o_st","type":"outport"},{"id":"o_nr","type":"outport"},{"id":"o_tf","type":"outport"},{"id":"o_zh","type":"outport"},{"id":"o_di","type":"outport"},
        {"id":"o_l2","type":"outport"},{"id":"o_l2n","type":"outport"}],
     "connections":[["vec","g"],["g","tot"],["vec","peak"],["x","lk"],["x","st"],["x","nr"],["x","tf"],["tot","dl"],["x","zh"],["x","di"],
        ["g","o_vec"],["dl","o_tot"],["peak","o_peak"],["lk","o_lk"],["st","o_st"],["nr","o_nr"],["tf","o_tf"],["zh","o_zh"],["di","o_di"],
        ["x","l2:1"],["tot","l2:2"],["x","l2n:1"],["tot","l2n:2"],["l2","o_l2"],["l2n","o_l2n"]]},
    {"id":"y_vec","type":"outport"},{"id":"y_tot","type":"outport"},{"id":"y_peak","type":"outport"},{"id":"y_lk","type":"outport"},
    {"id":"y_st","type":"outport"},{"id":"y_nr","type":"outport"},{"id":"y_tf","type":"outport"},{"id":"y_zh","type":"outport"},{"id":"y_di","type":"outport"},
    {"id":"y_l2","type":"outport"},{"id":"y_l2n","type":"outport"}],
  "connections":[["a","v:1"],["b","v:2"],["a","dsp:1"],["v","dsp:2"],
    ["dsp:1","y_vec"],["dsp:2","y_tot"],["dsp:3","y_peak"],["dsp:4","y_lk"],["dsp:5","y_st"],["dsp:6","y_nr"],["dsp:7","y_tf"],["dsp:8","y_zh"],["dsp:9","y_di"],["dsp:10","y_l2"],["dsp:11","y_l2n"]]}"#;

#[test]
fn vectors_lookups_filters_and_rates_follow_the_simulation() {
    let Some(cc) = host_cc() else { return };
    let model = parse_model(RICH).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "dsp").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let code = generate_fixed(&model, "dsp", &FixedOptions::of(&fx, false)).unwrap();
    let d = std::env::temp_dir().join(format!("numera_fixed_rich_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-Wshadow", "-O2"])
        .arg(d.join("dsp_fx.c"))
        .arg(d.join("dsp_fx_test.c"))
        .arg("-o")
        .arg(d.join("replay"))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stderr), code.files[1].1);
    let run = Command::new(d.join("replay")).output().unwrap();
    let text = String::from_utf8(run.stdout).unwrap();
    assert!(run.status.success(), "{text}");
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!(code.outputs.iter().map(|p| p.width).collect::<Vec<_>>(), [2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    // the formats given for single signals
    let f = |n: &str| code.signals.iter().find(|s| s.name == n).unwrap().format;
    assert_eq!((f("g").word, f("st").frac, f("tot").word), (24, 10, 16));
    let c = &code.files[1].1;
    // counters for the slower blocks, no division in the step
    assert!(c.contains("dsp_fx_R5 == 0u") && c.contains("dsp_fx_R10") && !c.contains(" % "), "{c}");
    assert!(!c.contains("double") && !c.contains("float"));
    println!("{text}");
}

/// Sample-time offsets in the stand-alone code: blocks of one rate at different offsets sample at
/// their own steps, and put out their initial value until the first.
#[test]
fn sample_time_offsets_follow_the_simulation() {
    let json = r#"{"name":"off","dt":0.01,"t_end":1,"solver":"rk4","blocks":[
 {"id":"r","type":"ramp","slope":2},
 {"id":"fx","type":"subsystem","blocks":[
   {"id":"u","type":"inport"},
   {"id":"z0","type":"zoh","ts":0.1},{"id":"z","type":"zoh","ts":0.1,"ts_offset":0.03},
   {"id":"d","type":"unit_delay","ts":0.1,"ts_offset":0.04,"x0":0.75},
   {"id":"i","type":"discrete_integrator","ts":0.2,"ts_offset":0.07,"x0":0.5},
   {"id":"a","type":"outport"},{"id":"b","type":"outport"},{"id":"c","type":"outport"},{"id":"e","type":"outport"}],
  "connections":[["u","z0"],["u","z"],["u","d"],["u","i"],["z0","a"],["z","b"],["d","c"],["i","e"]]},
 {"id":"oa","type":"outport"},{"id":"ob","type":"outport"},{"id":"oc","type":"outport"},{"id":"oe","type":"outport"}],
 "connections":[["r","fx"],["fx:1","oa"],["fx:2","ob"],["fx:3","oc"],["fx:4","oe"]]}"#;
    let code = generate_fixed(&parse_model(json).unwrap(), "fx", &FixedOptions::default()).unwrap();
    let c = &code.files[1].1;
    for line in ["fx_fx_R10 = 0u;", "fx_fx_R10_3 = 7u;", "fx_fx_R10_4 = 6u;", "fx_fx_R20_7 = 13u;"] {
        assert!(c.contains(line), "{line}: {c}");
    }
    let Some(cc) = host_cc() else { return };
    let d = std::env::temp_dir().join(format!("numera_fixed_off_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-O2"])
        .arg(d.join("fx_fx.c"))
        .arg(d.join("fx_fx_test.c"))
        .arg("-o")
        .arg(d.join("replay"))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(d.join("replay")).output().unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
}

/// The rows of the generated C's test program (`main.c`): names and values.
fn run_model_c(model: &numera_sim::model::Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    run_model_c_with(model, tag, None)
}

/// [`run_model_c`] with C put after the call of `<name>_init()` in the test program.
fn run_model_c_with(model: &numera_sim::model::Model, tag: &str, after_init: Option<&str>) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let cc = host_cc()?;
    let mut code = numera_sim::generate_c(model).unwrap();
    if let Some(extra) = after_init {
        let main = code.files.iter_mut().find(|(n, _)| n == "main.c").unwrap();
        let call = format!("{}_init();", model.name);
        assert!(main.1.contains(&call));
        main.1 = main.1.replacen(&call, &format!("{call} {extra}"), 1);
    }
    let d = std::env::temp_dir().join(format!("numera_fixed_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wshadow", "-O2", "-o"])
        .arg(d.join("model_test"))
        .arg(d.join("main.c"))
        .arg(d.join(&src))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stderr), code.files.iter().find(|(n, _)| *n == src).unwrap().1);
    let csv = String::from_utf8(Command::new(d.join("model_test")).output().unwrap().stdout).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    let header: Vec<String> = csv.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
    Some((header, csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect()))
}

#[test]
fn a_fixed_point_subsystem_runs_in_the_generated_c_of_the_model() {
    let model = parse_model(RICH).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "dsp").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let plan = numera_sim::firmware::fixed::plan_fixed(&model, "dsp", &FixedOptions::of(&fx, false)).unwrap();
    let c = numera_sim::generate_c(&model).unwrap();
    let src = &c.files.iter().find(|(n, _)| n == "rich.c").unwrap().1;
    assert!(src.contains("static int32_t dsp_fx_S[") && src.contains("nm_fx_mul(") && src.contains("dsp_fx_L"), "{src}");
    let Some((names, rows)) = run_model_c(&model, "model") else { return };
    let sim = numera_sim::simulate(&model).unwrap();
    assert_eq!(rows.len(), sim.t.len() - 1);
    // each column against the simulation, within the tolerance of its output
    let mut worst = Vec::new();
    for (col, name) in names.iter().enumerate() {
        let base = name.split('[').next().unwrap();
        let k = ["y_vec", "y_tot", "y_peak", "y_lk", "y_st", "y_nr", "y_tf", "y_zh", "y_di", "y_l2", "y_l2n"].iter().position(|n| *n == base).unwrap();
        let port = &plan.outputs[k];
        let errors: Vec<f64> = rows.iter().enumerate().map(|(s, row)| (row[col + 1] - sim.signals[name][s]).abs()).collect();
        // an output that jumps may land on the other side of a threshold now and then
        let flips = errors.iter().filter(|e| **e > port.tolerance).count();
        assert!(flips <= port.flips.unwrap_or(0), "{name}: {flips} steps off by more than {}", port.tolerance);
        let err = errors.iter().copied().filter(|e| *e <= port.tolerance).fold(0.0, f64::max);
        worst.push(format!("{name} {err:.2e}/{:.2e}", port.tolerance));
    }
    assert_eq!(names.len(), 12);
    println!("{}", worst.join(", "));
    // with live tuning: the parameters are integers set from the parameter struct
    let mut tuned = model.clone();
    tuned.target = Some(serde_json::from_value(serde_json::json!({ "board": "nucleo_f446re", "tuning": true })).unwrap());
    let c = numera_sim::generate_c(&tuned).unwrap();
    let src = &c.files.iter().find(|(n, _)| n == "rich.c").unwrap().1;
    assert!(src.contains("static int32_t dsp_fx_K[") && src.contains("void rich_params_changed(void)") && src.contains("rich_P.dsp__g__k[1]"), "{src}");
    // an override that names no signal
    let mut wrong = fx.clone();
    wrong.signals.insert("nothing".into(), Default::default());
    let e = numera_sim::firmware::fixed::plan_fixed(&model, "dsp", &FixedOptions::of(&wrong, false)).err().unwrap();
    assert!(e.contains("no signal `nothing`"), "{e}");
}

/// A nonvirtual bus (a C struct) into a fixed-point subsystem, through a delay inside it (numbers,
/// with its own format) and out into a delay outside that keeps its state as a struct.
const BUS_FX: &str = r#"{"name":"busfx","dt":0.01,"t_end":2,"solver":"rk4",
 "bus_types":{"Pair":[{"name":"a"},{"name":"n","type":"int8"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":3},
 {"id":"r","type":"ramp","slope":20},
 {"id":"bc","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},
 {"id":"fx","type":"subsystem","fixed_point":{"word":16,"signals":{"d":{"frac":8}}},"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","ts":0.05},{"id":"y","type":"outport"},
   {"id":"g","type":"gain","k":0.5},{"id":"z","type":"outport"}],
  "connections":[["u","d"],["d","y"],["u","g"],["g","z"]]},
 {"id":"d2","type":"unit_delay","ts":0.05},
 {"id":"sel","type":"bus_selector","select":["a","n"]},
 {"id":"oa","type":"outport"},{"id":"on","type":"outport"},{"id":"og","type":"outport"}],
 "connections":[["s","bc:1"],["r","bc:2"],["bc","fx"],["fx:1","d2"],["d2","sel"],["sel:1","oa"],["sel:2","on"],["fx:2","og"]]}"#;

#[test]
fn a_nonvirtual_bus_goes_through_a_fixed_point_subsystem() {
    let model = parse_model(BUS_FX).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    // the bus is logged by its elements' names; the delay has its own format
    let plan = numera_sim::firmware::fixed::plan_fixed(&model, "fx", &FixedOptions::of(&fx, false)).unwrap();
    let d = plan.signals.iter().find(|s| s.name == "d").unwrap();
    assert_eq!(d.format.frac, 8);
    let c = numera_sim::generate_c(&model).unwrap();
    let src = &c.files.iter().find(|(n, _)| n == "busfx.c").unwrap().1;
    // the delay outside keeps a struct, filled from the fixed-point delay's values
    assert!(src.contains("static Pair D") && src.lines().any(|l| l.contains("/* fx__d: its nonvirtual bus */")), "{src}");
    let Some((names, rows)) = run_model_c(&model, "bus") else { return };
    let sim = numera_sim::simulate(&model).unwrap();
    for (col, name) in names.iter().enumerate() {
        let tol = plan.outputs[if name.starts_with("og") { 1 } else { 0 }].tolerance;
        let worst = rows.iter().enumerate().map(|(s, row)| (row[col + 1] - sim.signals[name][s]).abs()).fold(0.0, f64::max);
        assert!(worst <= tol, "{name}: {worst:e} > {tol:e}");
    }
    assert_eq!(names.len(), 4);
    // the same on a board, whose project generates the flattened model: the host harness of
    // its project, and the bus ports converted by their functions there too
    let mut board = model.clone();
    board.target = Some(serde_json::from_value(serde_json::json!({ "board": "nucleo_f446re" })).unwrap());
    let Some((names_b, rows_b)) = run_board_c(&board, "bus_board") else { return };
    assert_eq!(names_b, names);
    assert_eq!(rows_b, rows, "the board's model computes what the desktop's does");
}

/// On its own (`numera codegen --fixed`), a port with a nonvirtual bus is a struct of raw values
/// with a member per element; the replay test passes through them.
#[test]
fn on_its_own_a_bus_port_is_a_struct_of_raw_values() {
    let model = parse_model(BUS_FX).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let code = generate_fixed(&model, "fx", &FixedOptions::of(&fx, false)).unwrap();
    let h = &code.files[0].1;
    assert!(h.contains("} fx_fx_Pair_q;") && h.contains("fx_fx_Pair_q u;") && h.contains("fx_fx_Pair_q y;"), "{h}");
    assert_eq!(code.inputs[0].bus, Some(("fx_fx_Pair_q".to_string(), vec!["a".to_string(), "n".to_string()])));
    assert!(code.outputs[1].bus.is_none(), "z is a plain vector");
    assert!(code.files[2].1.contains("fx_fx_U.u.n = in_u[k * 2 + 1];"), "{}", code.files[2].1);
    // the typedef only once: in the header
    assert!(!code.files[1].1.contains("typedef"), "{}", code.files[1].1);
    let Some(cc) = host_cc() else { return };
    let d = std::env::temp_dir().join(format!("numera_fixed_alone_bus_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wshadow", "-O2", "-o"])
        .arg(d.join("replay"))
        .arg(d.join("fx_fx.c"))
        .arg(d.join("fx_fx_test.c"))
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(d.join("replay")).output().unwrap();
    let text = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert!(run.status.success(), "{text}");
    assert!(text.lines().any(|l| l.starts_with("y: largest error")), "{text}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// A bus whose elements have very different ranges, and an integer element.
const BUS_RANGES: &str = r#"{"name":"busr","dt":0.01,"t_end":2,"solver":"rk4",
 "bus_types":{"Mixed":[{"name":"small"},{"name":"big"},{"name":"n","type":"int8"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":0.01},
 {"id":"r","type":"ramp","slope":500},
 {"id":"c","type":"constant","value":-7},
 {"id":"bc","type":"bus_creator","inputs":3,"bus_type":"Mixed","nonvirtual":true},
 {"id":"fx","type":"subsystem","fixed_point":{"word":16,"signals":@SIGNALS@},"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"unit_delay","ts":0.02},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"sel","type":"bus_selector","select":["small","big","n"]},
 {"id":"os","type":"outport"},{"id":"ob","type":"outport"},{"id":"on","type":"outport"}],
 "connections":[["s","bc:1"],["r","bc:2"],["c","bc:3"],["bc","fx"],["fx","sel"],["sel:1","os"],["sel:2","ob"],["sel:3","on"]]}"#;

/// Each element of a bus has a format of its own: from its own range, whole numbers for an
/// integer type, or given by its dotted name.
#[test]
fn each_element_of_a_bus_has_its_own_format() {
    let model = parse_model(&BUS_RANGES.replace("@SIGNALS@", "{}")).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let plan = numera_sim::firmware::fixed::plan_fixed(&model, "fx", &FixedOptions::of(&fx, false)).unwrap();
    let d = plan.signals.iter().find(|s| s.name == "d").unwrap();
    let f: Vec<(String, i32, u32)> = d.elements.iter().map(|(n, _, f)| (n.clone(), f.frac, f.word)).collect();
    assert_eq!(f[0].0, "d.small");
    assert!(f[0].1 >= 20, "0.01 at most: {f:?}");
    assert!(f[1].1 <= 5, "1000 at most: {f:?}");
    assert_eq!((f[2].0.as_str(), f[2].1, f[2].2), ("d.n", 0, 8), "an int8 in whole numbers");
    // the outputs: each element within its own step of the simulation
    let y = &plan.outputs[0];
    assert!(y.tolerances[0] < 1e-4 && y.tolerances[1] > 1e-2, "{:?}", y.tolerances);
    let Some((names, rows)) = run_model_c(&model, "bus_ranges") else { return };
    let sim = numera_sim::simulate(&model).unwrap();
    for (col, name) in names.iter().enumerate() {
        let tol = y.tolerances[col];
        let worst = rows.iter().enumerate().map(|(s, row)| (row[col + 1] - sim.signals[name][s]).abs()).fold(0.0, f64::max);
        assert!(worst <= tol, "{name}: {worst:e} > {tol:e}");
    }
    // on its own: the members' own fraction bits, and the replay passes
    let code = generate_fixed(&model, "fx", &FixedOptions::of(&fx, false)).unwrap();
    assert!(code.files[0].1.contains("#define FX_FX_IN_U_N_FRAC 0"), "{}", code.files[0].1);
    let Some(cc) = host_cc() else { return };
    let dir = std::env::temp_dir().join(format!("numera_fixed_ranges_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let out = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(dir.join("replay")).arg(dir.join("fx_fx.c")).arg(dir.join("fx_fx_test.c")).arg("-lm").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(dir.join("replay")).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
    std::fs::remove_dir_all(&dir).unwrap();

    // one element's format given by its dotted name; an unknown one is refused
    let given = parse_model(&BUS_RANGES.replace("@SIGNALS@", r#"{"d.big":{"frac":2}}"#)).unwrap();
    let fx = match &given.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let plan = numera_sim::firmware::fixed::plan_fixed(&given, "fx", &FixedOptions::of(&fx, false)).unwrap();
    assert_eq!(plan.signals.iter().find(|s| s.name == "d").unwrap().elements[1].2.frac, 2);
    let wrong = parse_model(&BUS_RANGES.replace("@SIGNALS@", r#"{"d.huge":{"frac":2}}"#)).unwrap();
    let fx = match &wrong.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    assert!(numera_sim::firmware::fixed::plan_fixed(&wrong, "fx", &FixedOptions::of(&fx, false)).err().unwrap().contains("d.huge"));
}

/// A bus cannot go into a block that is not element-wise: a lookup table.
#[test]
fn a_bus_into_a_lookup_table_is_refused_in_fixed_point() {
    let json = BUS_RANGES
        .replace("@SIGNALS@", "{}")
        .replace(r#"{"id":"y","type":"outport"}],"#, r#"{"id":"y","type":"outport"},{"id":"lk","type":"lookup1d","breakpoints":[0,1000],"table":[0,1]},{"id":"z","type":"outport"}],"#)
        .replace(r#"["d","y"]]"#, r#"["d","y"],["u","lk"],["lk","z"]]"#)
        .replace(r#"{"id":"on","type":"outport"}]"#, r#"{"id":"on","type":"outport"},{"id":"oz","type":"outport"}]"#)
        .replace(r#"["bc","fx"],["fx","sel"]"#, r#"["bc","fx"],["fx:1","sel"],["fx:2","oz"]"#);
    let model = parse_model(&json).unwrap();
    let fx = match &model.blocks.iter().find(|b| b.id == "fx").unwrap().kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let e = numera_sim::firmware::fixed::plan_fixed(&model, "fx", &FixedOptions::of(&fx, false)).err().unwrap();
    assert!(e.contains("lk:") && e.contains("lookup"), "{e}");
}

/// The rows of a board project's host harness (`host_test/main.c`): names and values.
fn run_board_c(model: &numera_sim::model::Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let cc = host_cc()?;
    let code = numera_sim::generate(model).unwrap();
    let d = std::env::temp_dir().join(format!("numera_fixed_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    code.write_to(&d).unwrap();
    let src = d.join("src").join(format!("{}.c", model.name));
    let model_c = std::fs::read_to_string(&src).unwrap();
    assert!(model_c.contains("static void fx_fx_in1(const Pair *b)") && model_c.contains("fx_fx_out1(&"), "{model_c}");
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-I"])
        .arg(d.join("src"))
        .arg("-o")
        .arg(d.join("model_test"))
        .arg(d.join("host_test/main.c"))
        .arg(&src)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let csv = String::from_utf8(Command::new(d.join("model_test")).output().unwrap().stdout).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    let header: Vec<String> = csv.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
    Some((header, csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect()))
}

/// A filter in a fixed-point subsystem with live tuning: its coefficients are integers made from
/// `num` and `den` by `<model>_params_changed()`; written on the board, they give what a
/// simulation with them gives.
#[test]
fn the_coefficients_of_a_fixed_point_filter_are_tuned() {
    let make = |num: &str, den: &str| {
        let json = format!(
            r#"{{"name":"fxtf","dt":0.001,"t_end":2,"solver":"rk4","target":{{"board":"nucleo_f446re","tuning":true}},
             "blocks":[{{"id":"s","type":"sine","amplitude":1,"frequency":2}},
              {{"id":"fx","type":"subsystem","fixed_point":{{"word":16,"signals":{{"f":{{"frac":12}}}}}},"blocks":[
                {{"id":"u","type":"inport"}},{{"id":"f","type":"discrete_tf","ts":0.005,"num":{num},"den":{den}}},{{"id":"y","type":"outport"}}],
               "connections":[["u","f"],["f","y"]]}},
              {{"id":"o","type":"outport"}}],
             "connections":[["s","fx"],["fx","o"]]}}"#
        );
        parse_model(&json).unwrap()
    };
    let before = make("[0.2, 0.1]", "[0, 1, -0.7]");
    let after = make("[0.1, 0.25]", "[0, 2, -0.8]");
    let src = numera_sim::generate_c(&before).unwrap().files.into_iter().find(|(n, _)| n == "fxtf.c").unwrap().1;
    assert!(src.contains("/ (double)fxtf_P.fx__f__den[1]") && src.contains("fx_fx_K[2]"), "{src}");
    let fx = match &before.blocks[1].kind {
        numera_sim::model::BlockKind::Subsystem { fixed_point: Some(fx), .. } => fx.clone(),
        _ => unreachable!(),
    };
    let tol = numera_sim::firmware::fixed::plan_fixed(&before, "fx", &FixedOptions::of(&fx, false)).unwrap().outputs[0].tolerance;
    let mut writes = String::new();
    for (key, list) in [("num", "0.1,0.25"), ("den", "0,2,-0.8")] {
        for (k, v) in list.split(',').enumerate() {
            writes += &format!("fxtf_P.fx__f__{key}[{k}] = {v}; ");
        }
    }
    for (model, extra) in [(&before, None), (&after, Some(format!("{writes}fxtf_params_changed();")))] {
        let Some((names, rows)) = run_model_c_with(&before, "tf", extra.as_deref()) else { return };
        let sim = numera_sim::simulate(model).unwrap();
        let worst = rows.iter().enumerate().map(|(s, row)| (row[1] - sim.signals[&names[0]][s]).abs()).fold(0.0, f64::max);
        assert!(worst <= tol, "{}: {worst:e} > {tol:e}", if extra.is_some() { "after" } else { "before" });
    }
}
