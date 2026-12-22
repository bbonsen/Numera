//! Regression tests for the findings of the 0.5.0 review (the IDs are those of the review's
//! list of bugs and gaps): each failed before its fix.

use numera_sim::*;
use numera_sim::{library, unknown_keys, FORMAT_VERSION};

fn model(json: &str) -> Model {
    parse_model(json).unwrap()
}

fn sim_err(json: &str) -> String {
    match Compiled::new(&model(json)) {
        Err(e) => e,
        Ok(c) => simulate(&c.model).err().unwrap_or_else(|| panic!("no error for {json}")),
    }
}

/// SIM-1: a sine into a sign block into an integrator. The derivative is piecewise constant,
/// so the error estimate is 0 and the step used to grow past many crossings.
#[test]
fn sim1_adaptive_solver_sees_every_crossing_of_a_sine() {
    for solver in ["dopri45", "rodas4"] {
        let r = simulate(&model(&format!(
            r#"{{"name":"e2","dt":0.001,"t_end":10,"solver":"{solver}",
             "blocks":[{{"id":"s","type":"sine","frequency":7.3}},{{"id":"sg","type":"sign"}},
                       {{"id":"i","type":"integrator"}},{{"id":"y","type":"outport"}}],
             "connections":[["s","sg"],["sg","i"],["i","y"]]}}"#
        )))
        .unwrap();
        // 2 crossings per period of 1/7.3 s; the integral of sign(sin) stays in [0, 1/14.6]
        assert_eq!(r.events.len(), 146, "{solver}: {} events", r.events.len());
        let max = r.signals["y"].iter().fold(0.0f64, |a, v| a.max(v.abs()));
        assert!((max - 1.0 / 14.6).abs() < 1e-6, "{solver}: max {max}");
    }
}

/// SIM-1: a crossing that goes and comes back between two steps (a sine that just exceeds
/// a threshold) is found by the interior sample points.
#[test]
fn sim1_short_excursion_above_a_threshold_is_seen() {
    let r = simulate(&model(
        r#"{"name":"peak","dt":0.01,"t_end":20,"solver":"dopri45",
         "blocks":[{"id":"s","type":"sine","frequency":0.05,"amplitude":1},{"id":"c","type":"constant","value":0.999},
                   {"id":"r","type":"relational","op":">"},{"id":"i","type":"integrator"},{"id":"y","type":"outport"}],
         "connections":[["s","r:1"],["c","r:2"],["r","i"],["i","y"]]}"#,
    ))
    .unwrap();
    // sin(2π·0.05·t) > 0.999 for t in 5 ± acos(0.999)/(2π·0.05)
    let width = 2.0 * (0.999f64).acos() / (2.0 * std::f64::consts::PI * 0.05);
    let y = *r.signals["y"].last().unwrap();
    assert!((y - width).abs() < 1e-6, "time above the threshold {y}, expected {width}");
}

/// SIM-2: an unstable fixed-step run ends with an error that names the block.
#[test]
fn sim2_fixed_step_blow_up_is_an_error_naming_the_block() {
    let e = sim_err(
        r#"{"name":"e1","dt":0.1,"t_end":100,"solver":"euler",
         "blocks":[{"id":"u","type":"constant","value":1},{"id":"g","type":"transfer_fn","num":[1],"den":[0.001,1]},{"id":"y","type":"outport"}],
         "connections":[["u","g"],["g","y"]]}"#,
    );
    assert!(e.contains("block `g`") && e.contains("smaller dt"), "{e}");
}

/// SIM-3: a step size that gives more steps than the limit is refused at once.
#[test]
fn sim3_tiny_fixed_step_is_refused() {
    for dt in ["1e-320", "1e-9"] {
        let e = sim_err(&format!(
            r#"{{"name":"f","dt":{dt},"t_end":1,"solver":"rk4","blocks":[{{"id":"u","type":"constant","value":1}},{{"id":"y","type":"outport"}}],"connections":[["u","y"]]}}"#
        ));
        assert!(e.contains("more than the limit"), "{e}");
    }
}

/// SIM-4: a NaN pressure into two orifices in series ended in an endless line search.
#[test]
fn sim4_network_with_a_nan_input_is_an_error() {
    let e = sim_err(
        r#"{"name":"n","dt":0.001,"t_end":0.02,"solver":"rk4","blocks":[
         {"id":"big","type":"constant","value":1e200},{"id":"g","type":"gain","k":1e200},{"id":"d","type":"sum","signs":"+-"},
         {"id":"p0","type":"constant","value":1e6},{"id":"pp","type":"sum","signs":"++"},
         {"id":"src","type":"SignalPressure"},{"id":"t1","type":"Tank"},{"id":"t2","type":"Tank"},
         {"id":"o1","type":"Orifice"},{"id":"o2","type":"Orifice"},{"id":"q","type":"FlowSensor"},{"id":"s","type":"scope"}],
         "connections":[["big","g"],["g","d:1"],["g","d:2"],["p0","pp:1"],["d","pp:2"],["pp","src"],["q","s"]],
         "links":[["src.port_a","t1.port"],["src.port_b","o1.port_a"],["o1.port_b","o2.port_a"],["o2.port_b","q.port_a"],["q.port_b","t2.port"]]}"#,
    );
    assert!(e.contains("could not be solved") && e.contains("NaN"), "{e}");
}

/// SIM-5: malformed blocks are refused with an error instead of a panic or a hang.
#[test]
fn sim5_bad_port_counts_and_periods_are_errors() {
    let one = |block: &str| {
        sim_err(&format!(
            r#"{{"name":"f","dt":0.01,"t_end":0.1,"solver":"rk4","blocks":[{{"id":"u","type":"constant","value":1}},{block},{{"id":"y","type":"outport"}}],"connections":[["u","g"],["g","y"]]}}"#
        ))
    };
    for b in [
        r#"{"id":"g","type":"min_max","function":"min","inputs":0}"#,
        r#"{"id":"g","type":"multiport_switch","inputs":0}"#,
        r#"{"id":"g","type":"mux","inputs":0}"#,
        r#"{"id":"g","type":"demux","outputs":0}"#,
    ] {
        let e = one(b);
        assert!(e.contains("must be between 1 and 10000"), "{b}: {e}");
    }
    let e = sim_err(
        r#"{"name":"f","dt":0.01,"t_end":0.1,"solver":"rk4","blocks":[{"id":"g","type":"pulse","period":1e-320,"duty":0.5},{"id":"y","type":"outport"}],"connections":[["g","y"]]}"#,
    );
    assert!(e.contains("too short"), "{e}");
}

/// GA-3: a model from a newer Numera is refused, and unknown keys are named.
#[test]
fn ga3_format_version_and_unknown_keys() {
    let typo = r#"{"name":"t","dt":0.01,"t_end":0.02,"format_version":99,
     "blocks":[{"id":"u","type":"integrator","x_0":5,"uper":1,"pos":[1,2]},{"id":"c","type":"constant","value":0},{"id":"y","type":"outport"},
       {"id":"s","type":"subsystem","blocks":[{"id":"g","type":"gain","k":1,"kk":2}],"connections":[]}],
     "connections":[["c","u"],["u","y"]],"notes":[],"tend":3}"#;
    let e = parse_model(typo).unwrap_err();
    assert!(e.contains("newer Numera") && e.contains("99"), "{e}");
    let json: serde_json::Value = serde_json::from_str(typo).unwrap();
    let mut w = unknown_keys(&json);
    w.sort();
    assert_eq!(w, ["block s/g: unknown key \"kk\"", "block u: unknown key \"uper\"", "block u: unknown key \"x_0\"", "model: unknown key \"tend\""]);
    // the current version and older files are read
    assert!(parse_model(&typo.replace("99", "1")).is_ok());
    // no example has an unknown key
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples")).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_some_and(|e| e == "nsim") {
            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            assert_eq!(unknown_keys(&json), Vec::<String>::new(), "{}", p.display());
        }
    }
    // saving writes the version
    let dir = std::env::temp_dir().join(format!("numera_ga3_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.nsim");
    library::write_document(path.to_str().unwrap(), &serde_json::json!({"name":"m","t_end":1,"blocks":[],"connections":[]})).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["format_version"], FORMAT_VERSION);
    let _ = std::fs::remove_dir_all(&dir);
}

/// GF-1: with `adc`, an analog input measures as the board's converter (clipped to 0..3.3 V,
/// 12-bit steps); a PWM output's duty cycle is clipped to 0..1 in simulation as on the board.
#[test]
fn gf1_converter_and_duty_clip_in_simulation() {
    let r = simulate(&model(
        r#"{"name":"io","dt":0.01,"t_end":1,"solver":"rk4","target":{"board":"nucleo_f446re"},
         "blocks":[{"id":"v","type":"ramp","slope":5,"start":0},{"id":"off","type":"constant","value":-1},{"id":"vin","type":"sum","signs":"++"},
           {"id":"a","type":"analog_in","pin":"PA0","sim_input":true,"adc":true},{"id":"raw","type":"analog_in","pin":"PA1","sim_input":true},
           {"id":"ya","type":"outport"},{"id":"yr","type":"outport"},
           {"id":"pwm","type":"pwm_out","pin":"PA8"}],
         "connections":[["v","vin:1"],["off","vin:2"],["vin","a"],["vin","raw"],["a","ya"],["raw","yr"],["vin","pwm"]]}"#,
    ))
    .unwrap();
    let step = 3.3 / 4095.0;
    for (k, &t) in r.t.iter().enumerate() {
        let v = 5.0 * t - 1.0;
        let ya = r.signals["ya"][k];
        assert_eq!(r.signals["yr"][k], v, "without adc the voltage itself");
        assert!((0.0..=3.3).contains(&ya) && (ya / step - (ya / step).round()).abs() < 1e-6, "t {t}: {ya}");
        assert!((ya - v.clamp(0.0, 3.3)).abs() <= step / 2.0 + 1e-12, "t {t}: {ya} for {v}");
        assert_eq!(r.signals["pwm"][k], v.clamp(0.0, 1.0), "t {t}");
    }
}
