//! FMU exchange: models exported as FMUs (FMI 2.0 and 3.0), loaded back and compared with
//! the simulation they came from.

use numera_sim::fmu::{self, ExportOptions, Version};
use numera_sim::*;

fn model(json: &str) -> Model {
    parse_model(json).unwrap()
}

/// A first-order lag with an input: y' = (u - y)/tau, exported and stepped directly.
const LAG: &str = r#"{"name":"lag","dt":0.01,"t_end":2,"solver":"rk4",
  "blocks":[{"id":"u","type":"inport","value":1},{"id":"G","type":"transfer_fn","num":[1],"den":[0.5,1]},{"id":"y","type":"outport"}],
  "connections":[["u","G"],["G","y"]]}"#;

fn write(bytes: &[u8], name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera_fmu_test_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn exported_fmu_steps_like_the_simulation() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    for v in [Version::V2, Version::V3] {
        let e = fmu::export(&model(LAG), &ExportOptions { version: v, model_exchange: true, binary: true }).unwrap();
        assert!(e.notes.is_empty(), "{:?}", e.notes);
        let p = write(&e.bytes, &format!("lag_{v:?}.fmu"));
        let f = fmu::get(&p).unwrap();
        assert_eq!((f.inputs.len(), f.outputs.len()), (1, 1));
        let mut it = fmu::Instance::new(&f, false, 0.0, &[], &[1.0]).unwrap();
        let mut t = 0.0;
        for _ in 0..100 {
            t += 0.01;
            it.step_to(t).unwrap();
        }
        let y = it.outputs().unwrap()[0];
        assert!((y - (1.0 - (-t / 0.5f64).exp())).abs() < 1e-6, "{v:?}: {y}");
        drop(it);
        // communication steps that are not whole numbers of the model's 10 ms steps: the model
        // runs on its own grid, and the outputs between two of its steps are those of a
        // shorter RK4 step from the earlier one
        let lag = |t: f64| 1.0 - (-t / 0.5f64).exp();
        let mut it = fmu::Instance::new(&f, false, 0.0, &[], &[1.0]).unwrap();
        for to in [0.0137, 0.015, 0.0333, 0.05, 0.0731, 0.0732, 0.09] {
            it.step_to(to).unwrap_or_else(|e| panic!("{v:?} to {to}: {e}"));
            let y = it.outputs().unwrap()[0];
            assert!((y - lag(to)).abs() < 1e-8, "{v:?} at {to}: {y} vs {}", lag(to));
        }
        drop(it);
        // the same with Euler and ROS2 (their own shorter step), within their own error
        for (solver, tol) in [("euler", 2e-3), ("ros2", 1e-4)] {
            let e = fmu::export(&model(&LAG.replace("rk4", solver)), &ExportOptions { version: v, model_exchange: false, binary: true }).unwrap();
            let p = write(&e.bytes, &format!("lag_{solver}_{v:?}.fmu"));
            let f = fmu::get(&p).unwrap();
            let mut it = fmu::Instance::new(&f, false, 0.0, &[], &[1.0]).unwrap();
            let mut last = 0.0;
            for to in [0.0137, 0.015, 0.0333, 0.05, 0.0731, 0.09] {
                it.step_to(to).unwrap_or_else(|e| panic!("{v:?} {solver} to {to}: {e}"));
                let y = it.outputs().unwrap()[0];
                assert!((y - lag(to)).abs() < tol && y > last, "{v:?} {solver} at {to}: {y} vs {}", lag(to));
                last = y;
            }
        }
        // Model Exchange: the derivative at a point
        let mut me = fmu::Instance::new(&f, true, 0.0, &[], &[1.0]).unwrap();
        let x0 = me.states().unwrap();
        assert_eq!(x0.len(), 1);
        me.set_point(0.0, &[0.0], &[1.0]).unwrap();
        let d = me.derivatives().unwrap();
        assert!(d[0].abs() > 0.0, "{d:?}");
    }
}

/// A plant with a physical network and a transfer function: an RC filter driven by the
/// voltage `u`, and an oscillator driven by `u` too.
const PLANT: &str = r#"{"name":"plant","dt":0.0005,"t_end":0.2,"solver":"rk4",
  "blocks":[{"id":"u","type":"inport","value":0},
    {"id":"V1","type":"SignalVoltage"},{"id":"G1","type":"Ground"},{"id":"R1","type":"Resistor","R":1000},
    {"id":"C1","type":"Capacitor","C":1e-5},{"id":"G2","type":"Ground"},{"id":"Vm","type":"VoltageSensor"},{"id":"G3","type":"Ground"},
    {"id":"vc","type":"outport"},
    {"id":"osc","type":"transfer_fn","num":[400],"den":[1,8,400]},{"id":"z","type":"outport"}],
  "connections":[["u","V1"],["Vm","vc"],["u","osc"],["osc","z"]],
  "links":[["V1.n","G1.p"],["V1.p","R1.p"],["R1.n","C1.p"],["C1.n","G2.p"],["Vm.p","C1.p"],["Vm.n","G3.p"]]}"#;

/// The same drive as the host models below, straight into the plant.
fn reference(source: &str) -> SimResult {
    let mut v: serde_json::Value = serde_json::from_str(PLANT).unwrap();
    let blocks = v["blocks"].as_array_mut().unwrap();
    blocks[0] = serde_json::from_str(source).unwrap();
    blocks[0]["id"] = "u".into();
    blocks.push(serde_json::json!({"id":"vc_s","type":"scope"}));
    blocks.push(serde_json::json!({"id":"z_s","type":"scope"}));
    let c = v["connections"].as_array_mut().unwrap();
    c.push(serde_json::json!(["Vm","vc_s"]));
    c.push(serde_json::json!(["osc","z_s"]));
    simulate(&model(&v.to_string())).unwrap()
}

fn host(fmu: &std::path::Path, source: &str, extra: &str) -> SimResult {
    let json = format!(
        r#"{{"name":"host","dt":0.0005,"t_end":0.2,"solver":"rk4",
      "blocks":[{source},{{"id":"P","type":"fmu","file":{:?}{extra}}},{{"id":"vc_s","type":"scope"}},{{"id":"z_s","type":"scope"}}],
      "connections":[["u","P"],["P:1","vc_s"],["P:2","z_s"]]}}"#,
        fmu.to_string_lossy()
    );
    simulate(&model(&json)).unwrap()
}

fn worst(a: &SimResult, b: &SimResult, key: &str) -> f64 {
    assert_eq!(a.t.len(), b.t.len());
    a.signals[key].iter().zip(&b.signals[key]).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

/// Export, import back, compare: a co-simulation with a constant input matches the plant
/// exactly; a sine input is held over each communication step; Model Exchange matches the
/// plant run by the host's own solver.
#[test]
fn exported_plant_imported_back_matches() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    let constant = r#"{"id":"u","type":"constant","value":5}"#;
    let sine = r#"{"id":"u","type":"sine","amplitude":5,"frequency":20}"#;
    let (r_const, r_sine) = (reference(constant), reference(sine));
    for v in [Version::V2, Version::V3] {
        let e = fmu::export(&model(PLANT), &ExportOptions { version: v, model_exchange: true, binary: true }).unwrap();
        let p = write(&e.bytes, &format!("plant_{v:?}.fmu"));
        let f = fmu::get(&p).unwrap();
        assert_eq!(f.outputs.iter().map(|&i| f.desc.vars[i].name.as_str()).collect::<Vec<_>>(), ["vc", "z"]);
        // Co-Simulation, constant input: the same steps of the same solver
        let r = host(&p, constant, "");
        for key in ["vc_s", "z_s"] {
            assert!(worst(&r, &r_const, key) < 1e-9, "{v:?} {key}: {}", worst(&r, &r_const, key));
        }
        // Co-Simulation, sine input held for each step of 0.5 ms: on average a quarter of a
        // millisecond late, so v_C (slope up to about 390 V/s) is off by up to about 0.1 V
        let r = host(&p, sine, "");
        assert!(worst(&r, &r_sine, "vc_s") < 0.12 && worst(&r, &r_sine, "z_s") < 0.05, "{v:?}: {} {}", worst(&r, &r_sine, "vc_s"), worst(&r, &r_sine, "z_s"));
        // a longer communication step: several model steps each
        let r = host(&p, constant, r#","ts":0.005"#);
        let k = r.t.iter().position(|&t| (t - 0.1).abs() < 1e-9).unwrap();
        let kr = r_const.t.iter().position(|&t| (t - 0.1).abs() < 1e-9).unwrap();
        assert!((r.signals["vc_s"][k] - r_const.signals["vc_s"][kr]).abs() < 1e-9);
        // Model Exchange: the host's RK4 on the FMU's derivatives
        let r = host(&p, sine, r#","interface":"me""#);
        for key in ["vc_s", "z_s"] {
            assert!(worst(&r, &r_sine, key) < 1e-9, "{v:?} ME {key}: {}", worst(&r, &r_sine, key));
        }
    }
}

/// An FMU with only its C sources is compiled when it is first run; two blocks of the same
/// FMU run side by side (each loads its own copy of the binary, so the generated C's static
/// state is not shared).
#[test]
fn sources_only_and_two_instances() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    for v in [Version::V2, Version::V3] {
        let e = fmu::export(&model(LAG), &ExportOptions { version: v, model_exchange: false, binary: false }).unwrap();
        let p = write(&e.bytes, &format!("lag_src_{v:?}.fmu"));
        let json = format!(
            r#"{{"name":"two","dt":0.01,"t_end":1,"solver":"rk4",
          "blocks":[{{"id":"a","type":"constant","value":1}},{{"id":"b","type":"constant","value":-2}},
            {{"id":"F1","type":"fmu","file":{f:?}}},{{"id":"F2","type":"fmu","file":{f:?}}},{{"id":"y1","type":"scope"}},{{"id":"y2","type":"scope"}}],
          "connections":[["a","F1"],["b","F2"],["F1","y1"],["F2","y2"]]}}"#,
            f = p.to_string_lossy()
        );
        let r = simulate(&model(&json)).unwrap();
        let n = r.t.len() - 1;
        let exact = 1.0 - (-r.t[n] / 0.5f64).exp();
        assert!((r.signals["y1"][n] - exact).abs() < 1e-6 && (r.signals["y2"][n] + 2.0 * exact).abs() < 1e-6, "{v:?}: {} {}", r.signals["y1"][n], r.signals["y2"][n]);
    }
}

#[test]
fn fmu_errors_are_clear() {
    // a model with a sampled block has no Model Exchange
    let sampled = r#"{"name":"s","dt":0.01,"t_end":1,"solver":"rk4",
      "blocks":[{"id":"u","type":"inport"},{"id":"D","type":"unit_delay","ts":0.1},{"id":"y","type":"outport"}],"connections":[["u","D"],["D","y"]]}"#;
    let e = fmu::export(&model(sampled), &ExportOptions { version: Version::V2, model_exchange: true, binary: false }).err().unwrap();
    assert!(e.contains("Model Exchange") && e.contains("D"), "{e}");
    // an adaptive solver has no generated C
    let e = fmu::export(&model(&LAG.replace("rk4", "rodas4")), &ExportOptions::default()).err().unwrap();
    assert!(e.contains("fixed-step"), "{e}");
    // a missing file, a wrong interface, an unknown parameter
    let missing = r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[{"id":"F","type":"fmu","file":"/no/such.fmu"}],"connections":[]}"#;
    let e = simulate(&model(missing)).err().unwrap();
    assert!(e.contains("F:") && e.contains("such.fmu"), "{e}");
    if fmu::export::c_compiler().is_none() {
        return;
    }
    let ex = fmu::export(&model(LAG), &ExportOptions { version: Version::V3, model_exchange: false, binary: true }).unwrap();
    let p = write(&ex.bytes, "lag_cs_only.fmu");
    let with = |extra: &str| {
        format!(
            r#"{{"name":"h","dt":0.01,"t_end":0.1,"solver":"rk4","blocks":[{{"id":"c","type":"constant","value":1}},{{"id":"F","type":"fmu","file":{:?}{extra}}},{{"id":"y","type":"scope"}}],"connections":[["c","F"],["F","y"]]}}"#,
            p.to_string_lossy()
        )
    };
    let e = simulate(&model(&with(r#","interface":"me""#))).err().unwrap();
    assert!(e.contains("no Model Exchange"), "{e}");
    let e = simulate(&model(&with(r#","params":{"gain":2}"#))).err().unwrap();
    assert!(e.contains("no variable `gain`"), "{e}");
    // no generated C for a model with an FMU block
    let e = generate_c(&model(&with(""))).err().unwrap();
    assert!(e.contains("FMU"), "{e}");
}

/// The exported description is what the FMI standard asks for, read back by the parser.
#[test]
fn exported_description_reads_back() {
    for v in [Version::V2, Version::V3] {
        let e = fmu::export(&model(PLANT), &ExportOptions { version: v, model_exchange: true, binary: false }).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(e.bytes)).unwrap();
        let mut names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
        names.sort();
        let mut want = vec!["modelDescription.xml", "sources/plant.c", "sources/plant.h", if v == Version::V2 { "sources/fmi2.c" } else { "sources/fmi3.c" }];
        if v == Version::V3 {
            want.push("sources/buildDescription.xml");
        }
        want.sort();
        assert_eq!(names, want);
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("modelDescription.xml").unwrap(), &mut xml).unwrap();
        let d = fmu::Desc::parse(&xml).unwrap();
        assert_eq!(d.version, v);
        assert!(d.cs.is_some() && d.me.is_some());
        // states: the capacitor's voltage and the oscillator's two
        assert_eq!(d.derivatives.len(), 3, "{xml}");
        assert_eq!(d.step_size, Some(0.0005));
        // every output, state and derivative is an initial unknown (2 + 3 + 3; FMI 3's
        // validators check the set)
        let n = if v == Version::V3 { xml.matches("<InitialUnknown ").count() } else { xml.matches("<Unknown index").count() - 2 - 3 };
        assert_eq!(n, 8, "{xml}");
    }
}

/// FMU blocks in conditional subsystems: a co-simulation steps only while its subsystem runs
/// and catches up over the time it was off (one step per trigger in a triggered subsystem);
/// Model Exchange integrates only while it runs, and between the triggers of a triggered one.
#[test]
fn fmus_in_conditional_subsystems() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    let ex = fmu::export(&model(LAG), &ExportOptions { version: Version::V2, model_exchange: true, binary: true }).unwrap();
    let p = write(&ex.bytes, "lag_cond.fmu");
    let host = |control: &str, period: f64, extra: &str| {
        format!(
            r#"{{"name":"h","dt":0.01,"t_end":0.6,"solver":"rk4","blocks":[
              {{"id":"c","type":"constant","value":1}},{{"id":"p","type":"pulse","period":{period},"duty":0.5}},
              {{"id":"S","type":"subsystem","control":"{control}","blocks":[
                {{"id":"u","type":"inport"}},{{"id":"F","type":"fmu","file":{:?}{extra}}},{{"id":"y","type":"outport"}}],
               "connections":[["u","F"],["F","y"]]}},
              {{"id":"y","type":"outport"}}],
             "connections":[["c","S:1"],["p","S:2"],["S","y"]]}}"#,
            p.to_string_lossy()
        )
    };
    let lag = |t: f64| 1.0 - (-t / 0.5f64).exp();
    let at = |r: &SimResult, t: f64| r.signals["y"][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()];
    // enabled on [0, 0.2) and [0.4, 0.6)
    let cs = simulate(&model(&host("enabled", 0.4, ""))).unwrap();
    assert!((at(&cs, 0.19) - lag(0.19)).abs() < 1e-9);
    assert_eq!(at(&cs, 0.3), at(&cs, 0.19), "held while off");
    assert!((at(&cs, 0.5) - lag(0.5)).abs() < 1e-9, "caught up: {}", at(&cs, 0.5));
    let me = simulate(&model(&host("enabled", 0.4, r#","interface":"me""#))).unwrap();
    assert!((at(&me, 0.19) - lag(0.19)).abs() < 1e-9);
    assert_eq!(at(&me, 0.3), at(&me, 0.19), "held while off");
    assert!((at(&me, 0.5) - lag(0.3)).abs() < 1e-9, "integrated 0.3 s in all: {}", at(&me, 0.5));
    // triggered every 0.1 s: one co-simulation step each, with the input taken at the trigger
    // before (the first, at 0.1, only takes it), so at 0.4 it has had the input for 0.3 s
    let tr = simulate(&model(&host("triggered", 0.1, ""))).unwrap();
    assert_eq!(at(&tr, 0.15), 0.0);
    assert!((at(&tr, 0.45) - lag(0.3)).abs() < 1e-9, "{}", at(&tr, 0.45));
    assert_eq!(at(&tr, 0.45), at(&tr, 0.4), "held between triggers");
    // Model Exchange in a triggered subsystem integrates between triggers like an integrator,
    // with the input held from the trigger before (0 until the first, at 0.1); its outputs
    // are taken at the triggers
    let me = simulate(&model(&host("triggered", 0.1, r#","interface":"me""#))).unwrap();
    assert_eq!(at(&me, 0.15), 0.0);
    assert!((at(&me, 0.45) - lag(0.3)).abs() < 1e-6, "{}", at(&me, 0.45));
    assert_eq!(at(&me, 0.45), at(&me, 0.4), "held between triggers");
}

/// A bouncing ball (an integrator reset by the height falling through zero) exported and
/// hosted again: at the bounces the outputs are those after the reset, as in the simulation
/// (the reset at a step's end is applied before the outputs are read at that time).
#[test]
fn exported_resets_show_at_the_communication_point() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    let ball = r#"{"name":"ball","dt":0.001,"t_end":4,"solver":"rk4",
      "blocks":[{"id":"g","type":"constant","value":-9.81},{"id":"v","type":"integrator","x0":0,"reset":"falling"},
        {"id":"h","type":"integrator","x0":10},{"id":"e","type":"gain","k":-0.8},{"id":"hy","type":"outport"},{"id":"vy","type":"outport"}],
      "connections":[["g","v:1"],["h","v:2"],["e","v:3"],["v","e"],["v","h"],["h","hy"],["v","vy"]]}"#;
    let direct = simulate(&model(ball)).unwrap();
    for ver in [Version::V2, Version::V3] {
        let e = fmu::export(&model(ball), &ExportOptions { version: ver, ..Default::default() }).unwrap();
        let p = write(&e.bytes, &format!("ball_{ver:?}.fmu"));
        let host = format!(
            r#"{{"name":"host","dt":0.001,"t_end":4,"solver":"rk4",
          "blocks":[{{"id":"B","type":"fmu","file":{:?}}},{{"id":"hs","type":"scope"}},{{"id":"vs","type":"scope"}}],
          "connections":[["B:1","hs"],["B:2","vs"]]}}"#,
            p.to_string_lossy()
        );
        let r = simulate(&model(&host)).unwrap();
        assert_eq!(r.t.len(), direct.t.len());
        // the bounces: v jumps up
        let ups = direct.signals["vy"].windows(2).filter(|w| w[1] > w[0] + 1.0).count();
        assert!(ups >= 2, "{ups} bounces");
        for (key, want) in [("hs", "hy"), ("vs", "vy")] {
            let d = r.signals[key].iter().zip(&direct.signals[want]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(d < 1e-12, "{ver:?} {key}: {d}");
        }
    }
}
