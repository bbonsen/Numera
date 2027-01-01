//! Round 16: this round's networks as C on a single-precision board (`REAL_T=float`) against the
//! simulator in double: sources that read `time`, a brake and a clutch switching between held,
//! slipping and free, and round 15's library components (a Zener clamp, a flexible coupling,
//! bearing friction, fan loads, a thermal resistor).

use numera_sim::*;
use std::process::Command;

/// The C of `model` built in float and run on this computer: the outports' names and one row per
/// step (time first). `None` without a C compiler.
fn run_in_float(model: &Model, tag: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok()) else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return None;
    };
    // a single-precision board: the header makes real_t float itself
    let mut m = model.clone();
    m.target = Some(serde_json::from_value(serde_json::json!({"board": "nucleo_f446re", "precision": "single", "tuning": false})).unwrap());
    let code = generate_c(&m).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_float_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("model_test");
    // no float promoted to double anywhere in the network's C
    let st = Command::new(cc).args(["-std=c99", "-O2", "-c", "-Wdouble-promotion", "-Werror=double-promotion"]).arg(dir.join(&src)).arg("-o").arg(dir.join("model.o")).output().unwrap();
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

const TIME16: &str = r#"{"name":"time16","dt":0.001,"t_end":0.5,"solver":"SOLVER",
          "blocks":[{"id":"V","type":"SineVoltage","V":3,"f":5,"phase":0.3,"offset":0.5,"startTime":0.0125},{"id":"R","type":"Resistor","R":100},{"id":"C","type":"Capacitor","C":1e-3},
            {"id":"I","type":"StepCurrent","I":0.01,"offset":-0.002,"startTime":0.2},{"id":"GND","type":"Ground"},{"id":"VM","type":"VoltageSensor"},
            {"id":"FS","type":"StepForce","F":4,"startTime":0.1},{"id":"FW","type":"SineForce","F":1,"f":3},{"id":"M","type":"Mass","m":2},{"id":"D","type":"Damper","d":1},{"id":"FX","type":"Fixed"},{"id":"P","type":"PositionSensor"},
            {"id":"TS","type":"StepTorque","tau0":1,"offset":0.2,"startTime":0.3},{"id":"TW","type":"SineTorque","tau0":0.5,"f":2},{"id":"J","type":"Inertia","J":0.25},{"id":"W","type":"AngularSpeedSensor"},
            {"id":"vc","type":"outport"},{"id":"s","type":"outport"},{"id":"w","type":"outport"}],
          "connections":[["VM","vc"],["P","s"],["W","w"]],
          "links":[["V.p","R.p"],["R.n","C.p"],["C.n","GND.p"],["V.n","GND.p"],["I.p","GND.p"],["I.n","C.p"],["VM.p","C.p"],["VM.n","GND.p"],
            ["FS.flange","M.flange_a"],["FW.flange","M.flange_a"],["M.flange_b","D.flange_a"],["D.flange_b","FX.flange"],["P.flange","M.flange_b"],
            ["TS.flange","J.flange_a"],["TW.flange","J.flange_a"],["W.flange","J.flange_b"]]}"#;

const BRAKE16: &str = r#"{"name":"brake16","dt":0.0005,"t_end":3,"solver":"SOLVER",
          "blocks":[{"id":"tq","type":"constant","value":2},{"id":"T","type":"Torque"},{"id":"J1","type":"Inertia","J":0.5},
            {"id":"K","type":"Clutch","mu":0.5,"cgeo":0.1,"fn_max":100},{"id":"J2","type":"Inertia","J":0.2},
            {"id":"B","type":"Brake","mu":0.4,"cgeo":0.1,"fn_max":50},{"id":"pc","type":"pulse","amplitude":1,"period":1,"duty":0.6},
            {"id":"pb","type":"pulse","amplitude":0.8,"period":0.75,"duty":0.3,"delay":0.2},
            {"id":"W1","type":"AngularSpeedSensor"},{"id":"W2","type":"AngularSpeedSensor"},{"id":"w1","type":"outport"},{"id":"w2","type":"outport"}],
          "connections":[["tq","T"],["pc","K"],["pb","B"],["W1","w1"],["W2","w2"]],
          "links":[["T.flange","J1.flange_a"],["J1.flange_b","K.flange_a"],["K.flange_b","J2.flange_a"],["J2.flange_b","B.flange_a"],["W1.flange","J1.flange_a"],["W2.flange","B.flange_b"]]}"#;

const MSL15: &str = r#"{"name":"msl15","dt":0.0005,"t_end":3,"solver":"SOLVER",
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

/// Each outport within `tol` of its largest value, except those `looser` names with their own.
fn check(json: &str, solver: &str, tag: &str, tol: f64, looser: &[(&str, f64)]) {
    let m = parse_model(&json.replace("SOLVER", solver)).unwrap();
    let Some(err) = float_error(&m, tag) else { return };
    for (name, e) in &err {
        let tol = looser.iter().find(|(n, _)| n == name).map_or(tol, |l| l.1);
        assert!(*e < tol, "{tag} {name}: {e}");
    }
}

/// Sine and step sources of voltage, current, force and torque in float.
#[test]
fn time_sources_run_in_float() {
    for solver in ["rk4", "ros2"] {
        // measured: 8e-7 of the largest values
        check(TIME16, solver, &format!("time16_{solver}"), 1e-5, &[]);
    }
}

/// A clutch and a brake pulsed on and off (held, slipping, free) in float: the switching times
/// move by float's rounding, so the speeds follow to a few thousandths of their largest values
/// (measured: 3.5e-3).
#[test]
fn a_brake_and_a_clutch_run_in_float() {
    for solver in ["rk4", "ros2"] {
        check(BRAKE16, solver, &format!("brake16_{solver}"), 1e-2, &[]);
    }
}

/// Round 15's library components in float (measured: the clamp and the power 2e-7, the shaft
/// speed 1.3e-3). The temperature difference is the exception: the heat capacitor's state is
/// near 300 K, where float resolves 3e-5 K, and each step of 0.5 ms adds 5e-5 K to it, so most
/// of every increment is rounded away (23 % of the small difference after 3 s). No solver fixes
/// that: on a single-precision board take temperatures from a reference near the operating
/// point, or a longer step, or double.
#[test]
fn library_components_run_in_float() {
    for solver in ["rk4", "ros2"] {
        check(MSL15, solver, &format!("msl15_{solver}"), 5e-3, &[("dT", 0.5)]);
    }
}
