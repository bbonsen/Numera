//! Physical networks (electrical, translational, rotational) against their exact solutions,
//! and the messages for networks that cannot be solved.

use numera_sim::physical::{self, lang, library, network};
use numera_sim::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

fn sim_err(json: &str) -> String {
    match parse_model(json) {
        Ok(m) => simulate(&m).unwrap_err(),
        Err(e) => e,
    }
}

/// The largest difference between a recorded signal and `f(t)`.
fn max_err(r: &SimResult, name: &str, f: impl Fn(f64) -> f64) -> f64 {
    r.t.iter().zip(&r.signals[name]).map(|(&t, &y)| (y - f(t)).abs()).fold(0.0, f64::max)
}

/// RC: a 10 V source charges 1 µF through 1 kΩ (τ = 1 ms).
#[test]
fn rc_circuit_charges_exponentially() {
    for solver in ["dopri45", "rodas4", "rk4"] {
        let r = sim(&r#"{"name":"rc","dt":1e-5,"t_end":5e-3,"solver":"SOLVER",
          "blocks":[{"id":"V1","type":"ConstantVoltage","V":10},{"id":"R1","type":"Resistor","R":"1e3"},
            {"id":"C1","type":"Capacitor","C":1e-6},{"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},
            {"id":"vc","type":"scope"}],
          "connections":[["VS","vc"]],
          "links":[["V1.p","R1.p"],["R1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","G.p"]]}"#
            .replace("SOLVER", solver));
        let e = max_err(&r, "vc", |t| 10.0 * (1.0 - (-t / 1e-3).exp()));
        assert!(e < 1e-4, "{solver}: error {e}");
    }
}

/// Series RLC (R = L = C = 1) driven by a unit step: ωn = 1, ζ = 0.5.
#[test]
fn series_rlc_step_response() {
    let r = sim(r#"{"name":"rlc","dt":0.01,"t_end":12,"solver":"dopri45","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"u","type":"step","time":0},{"id":"V1","type":"SignalVoltage"},{"id":"R1","type":"Resistor","R":1},
        {"id":"L1","type":"Inductor","L":1},{"id":"C1","type":"Capacitor","C":1},{"id":"G","type":"Ground"},
        {"id":"VS","type":"VoltageSensor"},{"id":"AM","type":"CurrentSensor"},{"id":"vc","type":"scope"},{"id":"i","type":"scope"}],
      "connections":[["u","V1"],["VS","vc"],["AM","i"]],
      "links":[["V1.p","AM.p"],["AM.n","R1.p"],["R1.n","L1.p"],["L1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","C1.n"]]}"#);
    let (z, wd) = (0.5_f64, 0.75_f64.sqrt());
    let vc = |t: f64| 1.0 - (-z * t).exp() * ((wd * t).cos() + z / wd * (wd * t).sin());
    let i = |t: f64| (-z * t).exp() * (wd * t).sin() / wd;
    let (ev, ei) = (max_err(&r, "vc", vc), max_err(&r, "i", i));
    assert!(ev < 1e-6 && ei < 1e-6, "errors {ev} {ei}");
}

/// A mass on a spring and a damper to a fixed point, released from s = 1:
/// s'' + 0.4 s' + 4 s = 0.
#[test]
fn mass_spring_damper_oscillates() {
    let r = sim(r#"{"name":"msd","dt":0.01,"t_end":10,"solver":"dopri45","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"F","type":"Fixed"},{"id":"S","type":"Spring","c":4},{"id":"D","type":"Damper","d":0.4},
        {"id":"M","type":"Mass","m":1,"s0":1},{"id":"P","type":"PositionSensor"},{"id":"V","type":"SpeedSensor"},
        {"id":"s","type":"scope"},{"id":"v","type":"scope"}],
      "connections":[["P","s"],["V","v"]],
      "links":[["F.flange","S.flange_a"],["S.flange_b","M.flange_a"],["F.flange","D.flange_a"],["D.flange_b","M.flange_a"],
        ["M.flange_b","P.flange"],["M.flange_b","V.flange"]]}"#);
    let (a, wd) = (0.2_f64, (4.0_f64 - 0.04).sqrt());
    let s = |t: f64| (-a * t).exp() * ((wd * t).cos() + a / wd * (wd * t).sin());
    let v = |t: f64| -(-a * t).exp() * (4.0 / wd) * (wd * t).sin();
    let (es, ev) = (max_err(&r, "s", s), max_err(&r, "v", v));
    assert!(es < 1e-6 && ev < 1e-6, "errors {es} {ev}");
}

/// A constant torque spins up an inertia against a damper: w = τ/d (1 - e^(-d t / J)).
#[test]
fn inertia_with_damper_spins_up() {
    let r = sim(r#"{"name":"rot","dt":0.01,"t_end":10,"solver":"rodas4",
      "blocks":[{"id":"tau","type":"constant","value":1},{"id":"T","type":"Torque"},{"id":"J","type":"Inertia","J":2},
        {"id":"D","type":"RotationalDamper","d":0.5},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},
        {"id":"TS","type":"TorqueSensor"},{"id":"w","type":"scope"},{"id":"td","type":"scope"}],
      "connections":[["tau","T"],["W","w"],["TS","td"]],
      "links":[["T.flange","J.flange_a"],["J.flange_b","TS.flange_a"],["TS.flange_b","D.flange_a"],["D.flange_b","F.flange"],["W.flange","J.flange_a"]]}"#);
    let w = |t: f64| 2.0 * (1.0 - (-0.25 * t).exp());
    let e = max_err(&r, "w", w);
    assert!(e < 1e-5, "error {e}");
    // the torque passed on to the damper is d·w
    let e = max_err(&r, "td", |t| 0.5 * w(t));
    assert!(e < 1e-5, "error {e}");
}

/// A DC motor (EMF) in a speed loop: the sensor output does not depend on the voltage input
/// at the same instant, so the loop is not algebraic, and the speed settles at
/// Kp·ref / (Kp + R·d/k + k).
#[test]
fn dc_motor_in_a_speed_loop() {
    let r = sim(r#"{"name":"motor","dt":0.001,"t_end":10,"solver":"rodas4",
      "blocks":[{"id":"ref","type":"constant","value":100},{"id":"e","type":"sum","signs":"+-"},{"id":"Kp","type":"gain","k":10},
        {"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1},{"id":"L","type":"Inductor","L":0.01},
        {"id":"M","type":"EMF","k":0.1},{"id":"G","type":"Ground"},{"id":"J","type":"Inertia","J":0.01},
        {"id":"D","type":"RotationalDamper","d":0.001},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},
        {"id":"w","type":"scope"}],
      "connections":[["ref","e:1"],["W","e:2"],["e","Kp"],["Kp","V"],["W","w"]],
      "links":[["V.p","R.p"],["R.n","L.p"],["L.n","M.p"],["M.n","G.p"],["V.n","G.p"],
        ["M.flange","J.flange_a"],["J.flange_b","D.flange_a"],["D.flange_b","F.flange"],["W.flange","J.flange_b"]]}"#);
    let want = 1000.0 / (10.0 + 1.0 * 0.001 / 0.1 + 0.1);
    let last = *r.signals["w"].last().unwrap();
    assert!((last - want).abs() < 1e-6 * want, "{last} vs {want}");
}

/// Resistors only: the node voltages are a linear system solved at every step.
#[test]
fn resistor_bridge_is_a_linear_system() {
    // a Wheatstone bridge: 10 V over (1k + 2k) and (3k + 1k), 5k between the midpoints
    let r = sim(r#"{"name":"bridge","dt":0.1,"t_end":0.2,"solver":"rk4",
      "blocks":[{"id":"V","type":"ConstantVoltage","V":10},{"id":"G","type":"Ground"},
        {"id":"R1","type":"Resistor","R":1000},{"id":"R2","type":"Resistor","R":2000},{"id":"R3","type":"Resistor","R":3000},
        {"id":"R4","type":"Resistor","R":1000},{"id":"R5","type":"Resistor","R":5000},{"id":"A","type":"CurrentSensor"},
        {"id":"i5","type":"scope"}],
      "connections":[["A","i5"]],
      "links":[["V.p","R1.p"],["V.p","R3.p"],["R1.n","R2.p"],["R3.n","R4.p"],["R2.n","G.p"],["R4.n","G.p"],["V.n","G.p"],
        ["R1.n","A.p"],["A.n","R5.p"],["R5.n","R3.n"]]}"#);
    // nodal analysis: (a, b) the midpoints
    // (a-10)/1k + a/2k + (a-b)/5k = 0 ; (b-10)/3k + b/1k + (b-a)/5k = 0
    let m = [[1.0 / 1000.0 + 1.0 / 2000.0 + 1.0 / 5000.0, -1.0 / 5000.0], [-1.0 / 5000.0, 1.0 / 3000.0 + 1.0 / 1000.0 + 1.0 / 5000.0]];
    let rhs = [10.0 / 1000.0, 10.0 / 3000.0];
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let a = (rhs[0] * m[1][1] - m[0][1] * rhs[1]) / det;
    let b = (m[0][0] * rhs[1] - m[1][0] * rhs[0]) / det;
    let want = (a - b) / 5000.0;
    for y in &r.signals["i5"] {
        assert!((y - want).abs() < 1e-12, "{y} vs {want}");
    }
}

#[test]
fn a_circuit_without_ground_is_an_error() {
    let e = sim_err(r#"{"name":"x","dt":0.1,"t_end":1,
      "blocks":[{"id":"V","type":"ConstantVoltage"},{"id":"R","type":"Resistor"}],
      "connections":[],"links":[["V.p","R.p"],["V.n","R.n"]]}"#);
    assert!(e.contains("no Ground"), "{e}");
}

/// Capacitors in parallel are merged by alias elimination (one state) and behave as one
/// capacitor of C1 + C2, but they must start at the same voltage.
#[test]
fn capacitors_in_parallel_act_as_one() {
    let model = |v2: f64| {
        format!(
            r#"{{"name":"x","dt":1e-4,"t_end":3e-3,"solver":"dopri45",
          "blocks":[{{"id":"C1","type":"Capacitor","C":1e-6,"v0":1}},{{"id":"C2","type":"Capacitor","C":2e-6,"v0":{v2}}},{{"id":"R","type":"Resistor","R":1000}},
            {{"id":"G","type":"Ground"}},{{"id":"S","type":"VoltageSensor"}},{{"id":"v","type":"scope"}}],
          "connections":[["S","v"]],"links":[["C1.p","C2.p"],["C1.p","R.p"],["C1.n","G.p"],["C2.n","G.p"],["R.n","G.p"],["S.p","C1.p"],["S.n","G.p"]]}}"#
        )
    };
    let r = sim(&model(1.0));
    let e = max_err(&r, "v", |t| (-t / 3e-3).exp());
    assert!(e < 1e-5, "error {e}");
    let e = sim_err(&model(2.0));
    assert!(e.contains("start at different values"), "{e}");
}

/// Three capacitors in a loop (index 2): their voltages add up to zero, so only two are
/// states. C1 and C2 start at 1 V, which makes C3 start at -2 V; the loop law holds throughout.
#[test]
fn a_loop_of_capacitors_is_reduced() {
    let r = sim(r#"{"name":"x","dt":1e-4,"t_end":5e-3,"solver":"rodas4",
      "blocks":[{"id":"C1","type":"Capacitor","C":1e-6,"v0":1},{"id":"C2","type":"Capacitor","C":2e-6,"v0":1},{"id":"C3","type":"Capacitor","C":1e-6},
        {"id":"R1","type":"Resistor","R":1000},{"id":"R2","type":"Resistor","R":2000},{"id":"G","type":"Ground"},
        {"id":"S1","type":"VoltageSensor"},{"id":"S2","type":"VoltageSensor"},{"id":"S3","type":"VoltageSensor"},
        {"id":"v1","type":"scope"},{"id":"v2","type":"scope"},{"id":"v3","type":"scope"}],
      "connections":[["S1","v1"],["S2","v2"],["S3","v3"]],
      "links":[["C1.n","C2.p"],["C2.n","C3.p"],["C3.n","C1.p"],["C3.p","G.p"],["C1.p","R1.p"],["R1.n","G.p"],["C2.p","R2.p"],["R2.n","G.p"],
        ["S1.p","C1.p"],["S1.n","C1.n"],["S2.p","C2.p"],["S2.n","C2.n"],["S3.p","C3.p"],["S3.n","C3.n"]]}"#);
    let (v1, v2, v3) = (&r.signals["v1"], &r.signals["v2"], &r.signals["v3"]);
    assert!((v1[0] - 1.0).abs() < 1e-12 && (v2[0] - 1.0).abs() < 1e-12 && (v3[0] + 2.0).abs() < 1e-12, "{} {} {}", v1[0], v2[0], v3[0]);
    for k in 0..r.t.len() {
        assert!((v1[k] + v2[k] + v3[k]).abs() < 1e-9, "loop law at t = {}", r.t[k]);
    }
    // the capacitors discharge through the resistors
    assert!(v1.last().unwrap().abs() < 0.5 && v2.last().unwrap().abs() < 0.9);
}

/// Two inertias joined rigidly (index 2): one speed, as one inertia of J1 + J2.
#[test]
fn rigidly_joined_inertias_turn_together() {
    let r = sim(r#"{"name":"rot2","dt":0.01,"t_end":10,"solver":"dopri45","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"tau","type":"constant","value":1},{"id":"T","type":"Torque"},{"id":"J1","type":"Inertia","J":1.5},
        {"id":"J2","type":"Inertia","J":0.5},{"id":"D","type":"RotationalDamper","d":0.5},{"id":"F","type":"RotationalFixed"},
        {"id":"W","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
      "connections":[["tau","T"],["W","w"]],
      "links":[["T.flange","J1.flange_a"],["J1.flange_b","J2.flange_a"],["J2.flange_b","D.flange_a"],["D.flange_b","F.flange"],["W.flange","J2.flange_b"]]}"#);
    let e = max_err(&r, "w", |t| 2.0 * (1.0 - (-0.25 * t).exp()));
    assert!(e < 1e-6, "error {e}");
}

/// A capacitor directly across a driven voltage source would need the input's derivative.
#[test]
fn a_capacitor_across_a_driven_source_is_explained() {
    let e = sim_err(r#"{"name":"x","dt":0.1,"t_end":1,
      "blocks":[{"id":"u","type":"sine"},{"id":"V","type":"SignalVoltage"},{"id":"C","type":"Capacitor"},{"id":"G","type":"Ground"}],
      "connections":[["u","V"]],"links":[["V.p","C.p"],["V.n","G.p"],["C.n","G.p"]]}"#);
    assert!(e.contains("derivative of the input"), "{e}");
}

/// A steady start: the capacitor starts charged to the source voltage, with a constant or a
/// driven source (whose value is known only when the simulation starts).
#[test]
fn steady_start_charges_the_capacitor_first() {
    for source in [r#"{"id":"V","type":"ConstantVoltage","V":5}"#, r#"{"id":"V","type":"SignalVoltage"}"#] {
        let r = sim(&format!(
            r#"{{"name":"x","dt":1e-4,"t_end":2e-3,"solver":"rodas4","steady_start":true,
          "blocks":[{source},{{"id":"five","type":"constant","value":5}},{{"id":"R","type":"Resistor","R":1000}},{{"id":"C","type":"Capacitor","C":1e-6}},
            {{"id":"G","type":"Ground"}},{{"id":"S","type":"VoltageSensor"}},{{"id":"v","type":"scope"}}],
          "connections":[{}["S","v"]],
          "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["S.p","C.p"],["S.n","G.p"]]}}"#,
            if source.contains("Signal") { r#"["five","V"],"# } else { "" }
        ));
        let e = max_err(&r, "v", |_| 5.0);
        assert!(e < 1e-9, "{source}: error {e}");
    }
}

#[test]
fn two_voltage_sources_in_parallel_contradict() {
    let e = sim_err(r#"{"name":"x","dt":0.1,"t_end":1,
      "blocks":[{"id":"V1","type":"ConstantVoltage","V":1},{"id":"V2","type":"ConstantVoltage","V":2},{"id":"G","type":"Ground"}],
      "connections":[],"links":[["V1.p","V2.p"],["V1.n","G.p"],["V2.n","G.p"]]}"#);
    assert!(e.contains("contradicts"), "{e}");
}

#[test]
fn bad_links_and_parameters_are_named() {
    let base = |links: &str, extra: &str| {
        format!(
            r#"{{"name":"x","dt":0.1,"t_end":1,"blocks":[{{"id":"R","type":"Resistor"{extra}}},{{"id":"G","type":"Ground"}},{{"id":"M","type":"Mass"}},{{"id":"k","type":"gain","k":1}}],
            "connections":[],"links":[{links}]}}"#
        )
    };
    assert!(sim_err(&base(r#"["R.q","G.p"]"#, "")).contains("R has no port `q`"));
    assert!(sim_err(&base(r#"["R.p","M.flange_a"]"#, "")).contains("cannot be connected"));
    assert!(sim_err(&base(r#"["R.p","k.x"]"#, "")).contains("not a physical component"));
    assert!(sim_err(&base(r#"["R.p","G.p"],["R.n","G.p"]"#, r#","Q":3"#)).contains("has no parameter `Q`"));
}

/// Components written in the component language, compiled directly.
fn custom(src: &str) -> HashMap<String, library::Component> {
    let mut lib: HashMap<String, lang::Class> = library::classes().clone();
    for c in lang::parse(src).unwrap() {
        lib.insert(c.name.clone(), c);
    }
    lang::parse(src).unwrap().iter().filter(|c| c.kind == lang::ClassKind::Model).map(|c| (c.name.clone(), library::resolve(c, &lib).unwrap())).collect()
}

#[test]
fn an_unconstrained_variable_is_under_determined() {
    let comps = custom("model Loose Pin p; Real x(unit = \"V\"); equation p.i = 0; end Loose;");
    let p = BTreeMap::new();
    let insts = [network::Instance { id: "L", comp: &comps["Loose"], params: &p }, network::Instance { id: "G", comp: library::component("Ground").unwrap(), params: &p }];
    let e = network::build(&insts, &[("L.p".into(), "G.p".into())], Default::default()).unwrap_err();
    assert!(e.contains("under-determined") && e.contains("L.x"), "{e}");
}

/// A diode (exponential law) in series with a resistor: one nonlinear equation, solved by
/// Newton's method.
#[test]
fn nonlinear_diode_is_solved_by_newton() {
    let comps = custom(
        r#"model Diode
             extends OnePort(v(start = 0.6));
             parameter Real Is(unit = "A") = 1e-12;
             parameter Real Vt(unit = "V") = 0.025;
           equation
             i = Is * (exp(v / Vt) - 1);
           end Diode;"#,
    );
    let none = BTreeMap::new();
    let r = BTreeMap::from([("R".to_string(), 1000.0)]);
    let v = BTreeMap::from([("V".to_string(), 5.0)]);
    let lib = |n: &str| library::component(n).unwrap();
    let insts = [
        network::Instance { id: "V", comp: lib("ConstantVoltage"), params: &v },
        network::Instance { id: "R", comp: lib("Resistor"), params: &r },
        network::Instance { id: "D", comp: &comps["Diode"], params: &none },
        network::Instance { id: "G", comp: lib("Ground"), params: &none },
        network::Instance { id: "S", comp: lib("VoltageSensor"), params: &none },
    ];
    let links: Vec<(String, String)> = [("V.p", "R.p"), ("R.n", "D.p"), ("D.n", "G.p"), ("V.n", "G.p"), ("S.p", "D.p"), ("S.n", "G.p")]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    let net = network::build(&insts, &links, Default::default()).unwrap();
    assert_eq!(net.n_states(), 0);
    let mut y = [0.0];
    net.outputs(&[], &[], &mut y);
    let vd = y[0];
    // the current through R equals the diode current
    let res = (5.0 - vd) / 1000.0 - 1e-12 * ((vd / 0.025).exp() - 1.0);
    assert!(vd > 0.4 && vd < 0.7 && res.abs() < 1e-12, "vd = {vd}, residual {res}");
}

/// Linearizing a series RLC from the source voltage to the capacitor voltage gives
/// 1 / (L C s² + R C s + 1).
#[test]
fn linearized_rlc_matches_its_transfer_function() {
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let m = parse_model(r#"{"name":"rlc","dt":0.01,"t_end":1,"solver":"rk4",
      "blocks":[{"id":"u","type":"inport","value":0},{"id":"V1","type":"SignalVoltage"},{"id":"R1","type":"Resistor","R":2},
        {"id":"L1","type":"Inductor","L":0.5},{"id":"C1","type":"Capacitor","C":0.25},{"id":"G","type":"Ground"},
        {"id":"VS","type":"VoltageSensor"},{"id":"y","type":"outport"}],
      "connections":[["u","V1"],["VS","y"]],
      "links":[["V1.p","R1.p"],["R1.n","L1.p"],["L1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","C1.n"]],
      "linearization":[{"signal":"u","type":"input"},{"signal":"y","type":"output"}]}"#)
    .unwrap();
    let c = Compiled::new(&m).unwrap();
    let r = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    assert_eq!(r.states.len(), 2);
    let (num, den) = r.sys.to_kind(numera_core::control::Kind::Tf).unwrap().tf_data().unwrap();
    // L C = 0.125, R C = 0.5
    let (a1, a0) = (den[1] / den[0], den[2] / den[0]);
    let k = num.last().unwrap() / den[0];
    assert!((a1 - 4.0).abs() < 1e-6 && (a0 - 8.0).abs() < 1e-6 && (k - 8.0).abs() < 1e-6, "{num:?} / {den:?}");
}

#[test]
fn physical_networks_are_generated_to_c() {
    let m = parse_model(r#"{"name":"x","dt":0.01,"t_end":1,"solver":"rk4",
      "blocks":[{"id":"V","type":"ConstantVoltage"},{"id":"R","type":"Resistor"},{"id":"G","type":"Ground"}],
      "connections":[],"links":[["V.p","R.p"],["V.n","G.p"],["R.n","G.p"]]}"#)
    .unwrap();
    let code = generate_c(&m).unwrap();
    let c = &code.files.iter().find(|f| f.0 == "x.c").unwrap().1;
    assert!(c.contains("physical network of V, R, G") && c.contains("N0_values("), "{c}");
    // adaptive solvers still have no C
    let e = generate_c(&Model { solver: Solver::Rodas4, ..m }).unwrap_err();
    assert!(e.contains("fixed-step"), "{e}");
}

/// The Cartesian pendulum (index 3): x² + y² = L², with the rod force as a multiplier.
/// Compared with θ'' = -(g/L) sin θ.
#[test]
fn cartesian_pendulum_follows_the_angle_equation() {
    let comps = custom(
        r#"model Pendulum
             parameter Real m(unit = "kg") = 1;
             parameter Real L(unit = "m") = 1;
             parameter Real g(unit = "m/s2") = 9.81;
             parameter Real theta0(unit = "rad") = 0.5;
             Real x(unit = "m", start = L * sin(theta0));
             Real y(unit = "m", start = -L * cos(theta0));
             Real vx(unit = "m/s", start = 0);
             Real vy(unit = "m/s", start = 0);
             Real lam(unit = "N/m");
             output Real px(unit = "m");
             output Real py(unit = "m");
           equation
             der(x) = vx;
             der(y) = vy;
             m * der(vx) = -lam * x;
             m * der(vy) = -lam * y - m * g;
             x^2 + y^2 = L^2;
             px = x;
             py = y;
           end Pendulum;"#,
    );
    let none = BTreeMap::new();
    let net = network::build(&[network::Instance { id: "P", comp: &comps["Pendulum"], params: &none }], &[], Default::default()).unwrap();
    assert_eq!(net.n_states(), 2, "states {:?}", net.state_names);
    // RK4 on the network and on the angle equation
    let f = |x: &[f64]| {
        let mut dx = vec![0.0; x.len()];
        net.derivatives(&[], x, &mut dx);
        dx
    };
    let rk4 = |f: &dyn Fn(&[f64]) -> Vec<f64>, x: &mut Vec<f64>, h: f64| {
        let k1 = f(x);
        let k2 = f(&x.iter().zip(&k1).map(|(a, b)| a + h / 2.0 * b).collect::<Vec<_>>());
        let k3 = f(&x.iter().zip(&k2).map(|(a, b)| a + h / 2.0 * b).collect::<Vec<_>>());
        let k4 = f(&x.iter().zip(&k3).map(|(a, b)| a + h * b).collect::<Vec<_>>());
        for i in 0..x.len() {
            x[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
        }
    };
    let mut x = net.x0.clone();
    let mut th = vec![0.5, 0.0];
    let angle = |s: &[f64]| vec![s[1], -9.81 * s[0].sin()];
    let h = 1e-3;
    let mut worst: f64 = 0.0;
    for _ in 0..3000 {
        rk4(&f, &mut x, h);
        rk4(&angle, &mut th, h);
        let mut y = [0.0, 0.0];
        net.outputs(&[], &x, &mut y);
        worst = worst.max((y[0] - th[0].sin()).abs()).max((y[1] + th[0].cos()).abs());
        assert!((y[0] * y[0] + y[1] * y[1] - 1.0).abs() < 1e-10, "the rod length drifts");
    }
    assert!(worst < 1e-8, "error {worst}");
}

/// M8: released from 2 rad the pendulum passes the horizontal and the bottom, where either
/// coordinate alone is a poor state (x does not give y near the horizontal, nor y x at the
/// bottom). The network switches between its two choices of states at the selection's
/// crossing, as the engine does at events, and follows the angle equation through it.
#[test]
fn cartesian_pendulum_switches_its_states() {
    let comps = custom(
        r#"model Pendulum
             parameter Real L(unit = "m") = 1;
             parameter Real g(unit = "m/s2") = 9.81;
             parameter Real theta0(unit = "rad") = 2;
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
             der(vx) = -lam * x;
             der(vy) = -lam * y - g;
             x^2 + y^2 = L^2;
             px = x;
             py = y;
           end Pendulum;"#,
    );
    let none = BTreeMap::new();
    let net = network::build(&[network::Instance { id: "P", comp: &comps["Pendulum"], params: &none }], &[], Default::default()).unwrap();
    assert!(net.selects_states());
    assert_eq!((net.n_states(), net.n_modes(), net.n_crossings()), (2, 1, 1));
    let mut m = net.m0.clone();
    let mut x = net.x0.clone();
    let rk4 = |f: &dyn Fn(&[f64]) -> Vec<f64>, x: &mut Vec<f64>, h: f64| {
        let k1 = f(x);
        let k2 = f(&x.iter().zip(&k1).map(|(a, b)| a + h / 2.0 * b).collect::<Vec<_>>());
        let k3 = f(&x.iter().zip(&k2).map(|(a, b)| a + h / 2.0 * b).collect::<Vec<_>>());
        let k4 = f(&x.iter().zip(&k3).map(|(a, b)| a + h * b).collect::<Vec<_>>());
        for i in 0..x.len() {
            x[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
        }
    };
    let mut th = vec![2.0, 0.0];
    let angle = |s: &[f64]| vec![s[1], -9.81 * s[0].sin()];
    let h = 1e-4;
    let (mut worst, mut switches, mut names) = (0.0f64, 0, BTreeSet::new());
    for _ in 0..30000 {
        let mm = m.clone();
        let f = |x: &[f64]| {
            let mut dx = vec![0.0; x.len()];
            net.derivatives_at(&[], x, &mm, &mut dx);
            dx
        };
        rk4(&f, &mut x, h);
        rk4(&angle, &mut th, h);
        if net.crossings(&[], &x, &m)[0] < 0.0 {
            assert!(net.update_modes(&[], &mut x, &mut m).unwrap());
            switches += 1;
        }
        names.insert(net.state_names_at(&m).to_vec());
        let mut y = [0.0, 0.0];
        net.outputs_at(&[], &x, &m, &mut y);
        assert!(y.iter().all(|v| v.is_finite()), "lost the solution at angle {}", th[0]);
        worst = worst.max((y[0] - th[0].sin()).abs()).max((y[1] + th[0].cos()).abs());
        assert!((y[0] * y[0] + y[1] * y[1] - 1.0).abs() < 1e-9, "the rod length drifts");
    }
    // 3 s is about 1.3 swings: through the bottom twice and the horizontal four times
    assert!(switches >= 4, "{switches} switches");
    assert!(names.iter().any(|n| n[0] == "P.x") && names.iter().any(|n| n[0] == "P.y"), "{names:?}");
    eprintln!("{switches} switches, error {worst:e}, {names:?}");
    assert!(worst < 1e-6, "error {worst}");

    // the same through the engine, which locates the selection's crossings as events
    for solver in ["rodas4", "dopri45"] {
        let mut model = parse_model(&r#"{"name":"pend","dt":0.01,"t_end":3,"solver":"SOLVER","rtol":1e-8,"atol":1e-10,
          "blocks":[{"id":"px","type":"scope"},{"id":"py","type":"scope"}],"connections":[]}"#.replace("SOLVER", solver)).unwrap();
        let net = network::build(&[network::Instance { id: "P", comp: &comps["Pendulum"], params: &none }], &[], Default::default()).unwrap();
        model.blocks.push(Block::new("P", BlockKind::PhysicalNetwork(std::sync::Arc::new(net))));
        model.connections.push(("P:1".into(), "px".into()));
        model.connections.push(("P:2".into(), "py".into()));
        let r = simulate(&model).unwrap();
        let mut th = vec![2.0, 0.0];
        let (mut t, mut worst) = (0.0, 0.0f64);
        for (k, &tk) in r.t.iter().enumerate() {
            while t < tk - 1e-12 {
                let h = (tk - t).min(1e-4);
                rk4(&angle, &mut th, h);
                t += h;
            }
            worst = worst.max((r.signals["px"][k] - th[0].sin()).abs()).max((r.signals["py"][k] + th[0].cos()).abs());
        }
        assert!(worst < 1e-4, "{solver}: error {worst}");
    }
}

/// `initial equation` in a component, and `fixed = true`.
#[test]
fn initial_equations_and_fixed_start_values() {
    let comps = custom(
        r#"model Charged
             extends OnePort;
             parameter Real C(unit = "F") = 1;
           equation
             C * der(v) = i;
           initial equation
             v = 3;
           end Charged;
           model FixedCap
             extends OnePort(v(start = 2, fixed = true));
             parameter Real C(unit = "F") = 1;
           equation
             C * der(v) = i;
           end FixedCap;"#,
    );
    let none = BTreeMap::new();
    let lib = |n: &str| library::component(n).unwrap();
    for (name, want) in [("Charged", 3.0), ("FixedCap", 2.0)] {
        let insts = [
            network::Instance { id: "C", comp: &comps[name], params: &none },
            network::Instance { id: "R", comp: lib("Resistor"), params: &none },
            network::Instance { id: "G", comp: lib("Ground"), params: &none },
        ];
        let links: Vec<(String, String)> = [("C.p", "R.p"), ("C.n", "G.p"), ("R.n", "G.p")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let net = network::build(&insts, &links, Default::default()).unwrap();
        assert_eq!(net.x0, vec![want], "{name}");
    }
}

fn example(name: &str) -> SimResult {
    let m = load_model(&format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    simulate(&m).unwrap()
}

/// The value of a signal at the sample nearest to `t`.
fn at(r: &SimResult, name: &str, t: f64) -> f64 {
    let k = r.t.iter().enumerate().min_by(|a, b| (a.1 - t).abs().total_cmp(&(b.1 - t).abs())).unwrap().0;
    r.signals[name][k]
}

/// examples/rc_filter.nsim: a square wave through R into C (τ = 10 ms).
#[test]
fn example_rc_filter_charges_and_discharges() {
    let r = example("rc_filter");
    let high = 5.0 * (1.0 - (-2.0f64).exp()); // after 20 ms high
    assert!((at(&r, "v_C", 0.02) - high).abs() < 0.02, "{}", at(&r, "v_C", 0.02));
    assert!((at(&r, "v_C", 0.04) - high * (-2.0f64).exp()).abs() < 0.02, "{}", at(&r, "v_C", 0.04));
}

/// examples/dc_motor.nsim: the PI controller brings the physical motor to 100 rad/s.
#[test]
fn example_dc_motor_reaches_its_setpoint() {
    let r = example("dc_motor");
    let last = *r.signals["speed"].last().unwrap();
    assert!((last - 100.0).abs() < 1.0, "{last}");
    // the probe: the current settles near where the torque balances friction, d w / k
    let i = *r.signals["current"].last().unwrap();
    assert!((i - 0.001 * last / 0.1).abs() < 0.1, "{i}");
    // the loop at the controller output: PI · motor, stable with a phase margin
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let m = load_model(&format!("{}/../../examples/dc_motor.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let c = Compiled::new(&m).unwrap();
    let l = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    let mg = numera_core::control::analysis::margins(&l.sys).unwrap();
    assert!(mg.pm > 30.0 && mg.pm < 180.0 && mg.wcp > 0.0, "pm {} at {}", mg.pm, mg.wcp);
}

/// examples/quarter_car.nsim: the body follows the 5 cm bump with some overshoot and comes back.
#[test]
fn example_quarter_car_rides_over_the_bump() {
    let r = example("quarter_car");
    let body = "body_and_road[1]";
    let peak = r.signals[body].iter().cloned().fold(f64::MIN, f64::max);
    assert!(peak > 0.05 && peak < 0.08, "peak {peak}");
    assert!(at(&r, body, 3.0).abs() < 0.015, "end {}", at(&r, body, 3.0));
}

/// The editor's catalog: every component with its symbol, ports and parameters.
#[test]
fn catalog_lists_the_components_for_the_editor() {
    let c = physical::catalog();
    let list = c["components"].as_array().unwrap();
    let cap = list.iter().find(|x| x["name"] == "Capacitor").unwrap();
    assert_eq!(cap["icon"], "capacitor");
    assert_eq!(cap["label"], "C");
    assert_eq!(cap["ports"][0]["domain"], "electrical");
    assert_eq!(cap["params"][0]["default"], 1e-6);
    let emf = list.iter().find(|x| x["name"] == "EMF").unwrap();
    assert_eq!(emf["ports"].as_array().unwrap().len(), 3);
    let force = list.iter().find(|x| x["name"] == "Force").unwrap();
    assert_eq!(force["inputs"][0]["name"], "f");
    for x in list {
        assert!(x["icon"].is_string() && x["domain"].is_string(), "{x}");
    }
}

// ---- M4: events ----

/// The mean and the spread (max - min) of a signal over `[t0, t1]`.
fn window(r: &SimResult, name: &str, t0: f64, t1: f64) -> (f64, f64) {
    let v: Vec<f64> = r.t.iter().zip(&r.signals[name]).filter(|(t, _)| **t >= t0 && **t <= t1).map(|(_, y)| *y).collect();
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let (lo, hi) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &y| (a.min(y), b.max(y)));
    (mean, hi - lo)
}

const BUCK: &str = r#"{"name":"buck","dt":1e-5,"t_end":0.03,"solver":"SOLVER",
  "blocks":[{"id":"V1","type":"ConstantVoltage","V":12},{"id":"S1","type":"IdealSwitch"},{"id":"D1","type":"Diode"},
    {"id":"L1","type":"Inductor","L":1e-3},{"id":"C1","type":"Capacitor","C":1e-4},{"id":"R1","type":"Resistor","R":10},
    {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"AM","type":"CurrentSensor"},
    {"id":"pwm","type":"pulse","period":1e-4,"duty":DUTY},{"id":"vo","type":"scope"},{"id":"iL","type":"scope"}],
  "connections":[["pwm","S1"],["VS","vo"],["AM","iL"]],
  "links":[["V1.p","S1.p"],["S1.n","D1.n"],["D1.p","G.p"],["S1.n","AM.p"],["AM.n","L1.p"],["L1.n","C1.p"],["C1.n","G.p"],
    ["R1.p","C1.p"],["R1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","G.p"]]}"#;

/// A buck converter: an ideal switch driven by a 10 kHz PWM, a freewheeling diode and an LC
/// filter. In continuous conduction the output is the duty cycle times the input.
#[test]
fn buck_converter_steps_the_voltage_down() {
    for (solver, duty) in [("dopri45", 0.5), ("rodas4", 0.5), ("dopri45", 0.25)] {
        let r = sim(&BUCK.replace("SOLVER", solver).replace("DUTY", &duty.to_string()));
        let (v, ripple) = window(&r, "vo", 0.025, 0.03);
        assert!((v - 12.0 * duty).abs() < 0.05, "{solver} D = {duty}: output {v}");
        assert!(ripple < 0.05, "{solver} D = {duty}: ripple {ripple}");
        // the inductor current never goes negative: the diode blocks
        let (lo, _) = r.signals["iL"].iter().fold((f64::INFINITY, 0.0), |(a, b), &y| (a.min(y), b));
        assert!(lo > -1e-3, "{solver} D = {duty}: inductor current {lo}");
        assert!(r.events.len() > 500, "{solver}: only {} events", r.events.len());
    }
}

/// A mass dropped from 1 m onto a hard stop at 0 bounces back, a little lower each time.
#[test]
fn a_mass_bounces_on_a_hard_stop() {
    let r = sim(r#"{"name":"bounce","dt":1e-3,"t_end":2,"solver":"dopri45","rtol":1e-8,"atol":1e-10,
      "blocks":[{"id":"M","type":"Mass","m":1,"s0":1},{"id":"H","type":"HardStop","s_min":0,"s_max":100,"c":1e5,"d":20},
        {"id":"F","type":"Force"},{"id":"g","type":"constant","value":-9.81},{"id":"PS","type":"PositionSensor"},{"id":"s","type":"scope"}],
      "connections":[["g","F"],["PS","s"]],
      "links":[["M.flange_a","H.flange"],["M.flange_b","F.flange"],["PS.flange","M.flange_b"]]}"#);
    let s = &r.signals["s"];
    // free fall until the impact at sqrt(2/g)
    let t_hit = r.t.iter().zip(s).find(|(_, &y)| y < 0.0).map(|(t, _)| *t).unwrap();
    assert!((t_hit - (2.0 / 9.81_f64).sqrt()).abs() < 2e-3, "impact at {t_hit}");
    // it goes in about v/ω = 4.43 / 316 m
    let lowest = s.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(lowest < -0.01 && lowest > -0.02, "lowest {lowest}");
    // rebound: restitution e ≈ exp(-πζ) with ζ = 0.0316, so the next apex is e² ≈ 0.82 m
    let (_, apex) = r.t.iter().zip(s).filter(|(t, _)| **t > t_hit + 0.05 && **t < t_hit + 1.0).fold((0.0, f64::NEG_INFINITY), |(_, m), (_, &y)| (0.0, m.max(y)));
    assert!(apex > 0.75 && apex < 0.9, "apex {apex}");
    // each contact begins and ends with an event
    assert!(r.events.len() >= 4, "events {:?}", r.events);
}

/// Stick–slip: a mass with dry friction pulled through a spring by a point moving at constant
/// speed sticks until the spring force reaches the static friction, slides, and sticks again.
#[test]
fn stick_slip_alternates() {
    let r = sim(r#"{"name":"stickslip","dt":1e-3,"t_end":5,"solver":"dopri45","rtol":1e-8,"atol":1e-10,
      "blocks":[{"id":"M","type":"Mass","m":1},{"id":"Fr","type":"Friction","F_s":10,"F_c":6},{"id":"Fx","type":"Fixed"},
        {"id":"K","type":"Spring","c":100},{"id":"P","type":"Position"},{"id":"pull","type":"ramp","slope":0.1},
        {"id":"SS","type":"SpeedSensor"},{"id":"v","type":"scope"}],
      "connections":[["pull","P"],["SS","v"]],
      "links":[["Fx.flange","Fr.flange_a"],["Fr.flange_b","M.flange_a"],["M.flange_b","K.flange_a"],["K.flange_b","P.flange"],["SS.flange","M.flange_b"]]}"#);
    let v = &r.signals["v"];
    // stuck until the spring holds 10 N: 0.1 m of stretch at t = 1 s
    assert!(at(&r, "v", 0.5).abs() < 1e-9 && at(&r, "v", 0.99).abs() < 1e-9, "moved before breaking loose");
    assert!(at(&r, "v", 1.1) > 0.05, "does not slide at 1.1 s");
    // never slides backwards
    let lo = v.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(lo > -1e-6, "slides back: {lo}");
    // slides and sticks again, several times
    let mut slips = 0;
    let mut moving = false;
    for &y in v {
        if !moving && y > 0.05 {
            slips += 1;
            moving = true;
        } else if moving && y.abs() < 1e-9 {
            moving = false;
        }
    }
    assert!(slips >= 3, "{slips} slips");
}

/// A component of the user's with an if-equation: a conductance that rises above 1 V. The
/// modes settle at the start (event iteration) for each source voltage.
#[test]
fn an_if_equation_in_a_component() {
    let comps = custom(
        r#"model Knee "Conductance G1 below V1, G2 above"
             extends OnePort;
             parameter Real G1(unit = "S") = 1;
             parameter Real G2(unit = "S") = 2;
             parameter Real V1(unit = "V") = 1;
           equation
             if v > V1 then
               i = G2 * (v - V1) + G1 * V1;
             else
               i = G1 * v;
             end if;
           end Knee;"#,
    );
    let none = BTreeMap::new();
    let lib = |n: &str| library::component(n).unwrap();
    for (vs, want) in [(0.5, 0.5), (2.0, 3.0), (-1.0, -1.0)] {
        let v = BTreeMap::from([("V".to_string(), vs)]);
        let insts = [
            network::Instance { id: "V", comp: lib("ConstantVoltage"), params: &v },
            network::Instance { id: "K", comp: &comps["Knee"], params: &none },
            network::Instance { id: "A", comp: lib("CurrentSensor"), params: &none },
            network::Instance { id: "G", comp: lib("Ground"), params: &none },
        ];
        let links: Vec<(String, String)> = [("V.p", "A.p"), ("A.n", "K.p"), ("K.n", "G.p"), ("V.n", "G.p")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let net = network::build(&insts, &links, Default::default()).unwrap();
        assert_eq!((net.n_modes(), net.n_crossings()), (1, 1));
        let mut y = [0.0];
        net.outputs(&[], &[], &mut y);
        assert!((y[0] - want).abs() < 1e-9, "V = {vs}: i = {}", y[0]);
    }
}

#[test]
fn mistakes_with_conditions_are_explained() {
    let lib = |n: &str| library::component(n).unwrap();
    let none = BTreeMap::new();
    let build = |src: &str| {
        let comps = custom(src);
        let c = comps.values().next().unwrap();
        let insts = [network::Instance { id: "X", comp: c, params: &none }, network::Instance { id: "G", comp: lib("Ground"), params: &none }];
        network::build(&insts, &[("X.p".into(), "G.p".into()), ("X.n".into(), "G.p".into())], Default::default()).unwrap_err()
    };
    let e = build("model A extends OnePort; Boolean on; equation v = 0; end A;");
    assert!(e.contains("X.on") && e.contains("needs an equation"), "{e}");
    let e = build("model A extends OnePort; Boolean on; equation on = v == 0; v = if on then 0 else 1; end A;");
    assert!(e.contains("not with =="), "{e}");
    let e = build("model A extends OnePort; equation v = (i > 0) * 2; end A;");
    assert!(e.contains("is a condition"), "{e}");
    let e = build("model A extends OnePort; equation v = if i then 0 else 1; end A;");
    assert!(e.contains("not a condition"), "{e}");
}

#[test]
fn example_buck_converter_gives_six_volts() {
    let r = example("buck_converter");
    let (v, ripple) = window(&r, "v_out", 0.025, 0.03);
    assert!((v - 6.0).abs() < 0.05 && ripple < 0.05, "{v} ± {ripple}");
}

#[test]
fn example_hard_stop_bounces() {
    let r = example("hard_stop");
    let lowest = r.signals["height"].iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(lowest < -0.005 && lowest > -0.02, "lowest {lowest}");
    assert!(r.events.len() >= 6, "events {:?}", r.events);
}

#[test]
fn example_stick_slip_sticks_and_slides() {
    let r = example("stick_slip");
    assert!(at(&r, "speed", 0.5).abs() < 1e-9 && at(&r, "speed", 1.1) > 0.05);
}

// ---- M5: analysis ----

const MOTOR_LOOP: &str = r#"{"name":"motor","dt":0.001,"t_end":1,"solver":"rodas4",
  "blocks":[{"id":"ref","type":"constant","value":100},{"id":"e","type":"sum","signs":"+-"},{"id":"Kp","type":"gain","k":10},
    {"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1},{"id":"L","type":"Inductor","L":0.01},
    {"id":"M","type":"EMF","k":0.1},{"id":"G","type":"Ground"},{"id":"J","type":"Inertia","J":0.01},
    {"id":"D","type":"RotationalDamper","d":0.001},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},
    {"id":"w","type":"scope"}],
  "connections":[["ref","e:1"],["W","e:2"],["e","Kp"],["Kp","V"],["W","w"]],
  "links":[["V.p","R.p"],["R.n","L.p"],["L.n","M.p"],["M.n","G.p"],["V.n","G.p"],
    ["M.flange","J.flange_a"],["J.flange_b","D.flange_a"],["D.flange_b","F.flange"],["W.flange","J.flange_b"]],
  "linearization":LIN}"#;

/// The motor from voltage to speed: k / ((L s + R)(J s + d) + k²) = 1000 / (s² + 100.1 s + 110),
/// exactly (the network's own Jacobian, no finite differences).
#[test]
fn linearized_motor_matches_its_transfer_function() {
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let m = parse_model(&MOTOR_LOOP.replace("LIN", r#"[{"signal":"Kp","type":"open_input"},{"signal":"W","type":"output"}]"#)).unwrap();
    let c = Compiled::new(&m).unwrap();
    let r = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    assert!(r.notes.iter().all(|n| !n.contains("finite differences")), "{:?}", r.notes);
    assert_eq!(r.states.len(), 2, "{:?}", r.states);
    let (num, den) = r.sys.to_kind(numera_core::control::Kind::Tf).unwrap().tf_data().unwrap();
    let (a1, a0, k) = (den[1] / den[0], den[2] / den[0], num.last().unwrap() / den[0]);
    assert!((a1 - 100.1).abs() < 1e-9 && (a0 - 110.0).abs() < 1e-9 && (k - 1000.0).abs() < 1e-8, "{num:?} / {den:?}");
}

/// The loop transfer at the controller output of a speed loop around the motor, and its
/// margins against those of Kp · 1000 / (s² + 100.1 s + 110).
#[test]
fn margins_of_a_loop_around_a_physical_plant() {
    use numera_core::control::{analysis::margins, Lti};
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let m = parse_model(&MOTOR_LOOP.replace("LIN", r#"[{"signal":"Kp","type":"loop"}]"#)).unwrap();
    let c = Compiled::new(&m).unwrap();
    let r = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    let got = margins(&r.sys).unwrap();
    let want = margins(&Lti::tf(&[10.0 * 1000.0], &[1.0, 100.1, 110.0], 0.0).unwrap()).unwrap();
    assert!((got.pm - want.pm).abs() < 1e-6 && (got.wcp - want.wcp).abs() < 1e-6 * want.wcp, "pm {} at {} vs {} at {}", got.pm, got.wcp, want.pm, want.wcp);
    assert!(got.pm > 30.0 && got.pm < 90.0, "pm {}", got.pm);
}

/// The exact Jacobian agrees with finite differences away from the start point.
#[test]
fn exact_network_jacobian_matches_finite_differences() {
    let m = parse_model(&MOTOR_LOOP.replace("LIN", "[]")).unwrap();
    let c = Compiled::new(&m).unwrap();
    let BlockKind::PhysicalNetwork(net) = &c.model.blocks.iter().find(|b| matches!(b.kind, BlockKind::PhysicalNetwork(_))).unwrap().kind else { unreachable!() };
    let ns = net.n_states();
    let u = vec![3.0];
    let x: Vec<f64> = (0..ns).map(|k| 0.5 + 7.0 * k as f64).collect();
    let l = net.linearize(&u, &x, &net.m0).unwrap();
    let f = |u: &[f64], x: &[f64]| {
        let (mut dx, mut y) = (vec![0.0; ns], vec![0.0; net.n_outputs()]);
        net.derivatives(u, x, &mut dx);
        net.outputs(u, x, &mut y);
        (dx, y)
    };
    for q in 0..=ns {
        let h = 1e-6;
        let (mut up, mut um, mut xp, mut xm) = (u.clone(), u.clone(), x.clone(), x.clone());
        if q < ns { xp[q] += h; xm[q] -= h } else { up[0] += h; um[0] -= h }
        let ((dp, yp), (dm, ym)) = (f(&up, &xp), f(&um, &xm));
        for r in 0..ns {
            let fd = (dp[r] - dm[r]) / (2.0 * h);
            let ex = if q < ns { l.a[r][q] } else { l.b[r][0] };
            assert!((fd - ex).abs() < 1e-5 * (1.0 + ex.abs()), "A/B[{r}][{q}]: {ex} vs {fd}");
        }
        let fd = (yp[0] - ym[0]) / (2.0 * h);
        let ex = if q < ns { l.c[0][q] } else { l.d[0][0] };
        assert!((fd - ex).abs() < 1e-5 * (1.0 + ex.abs()), "C/D[{q}]: {ex} vs {fd}");
    }
}

/// A probe gives a network variable as a signal: the inductor current equals what a current
/// sensor measures, and a node voltage equals a voltmeter's.
#[test]
fn probes_read_network_variables() {
    let r = sim(r#"{"name":"rlc","dt":0.01,"t_end":5,"solver":"rodas4",
      "blocks":[{"id":"u","type":"step","time":0},{"id":"V1","type":"SignalVoltage"},{"id":"R1","type":"Resistor","R":1},
        {"id":"L1","type":"Inductor","L":1},{"id":"C1","type":"Capacitor","C":1},{"id":"G","type":"Ground"},
        {"id":"AM","type":"CurrentSensor"},{"id":"VS","type":"VoltageSensor"},
        {"id":"iL","type":"probe","signal":"L1.i"},{"id":"vn","type":"probe","signal":"C1.p.v"},
        {"id":"i_sensor","type":"scope"},{"id":"i_probe","type":"scope"},{"id":"v_sensor","type":"scope"},{"id":"v_probe","type":"scope"}],
      "connections":[["u","V1"],["AM","i_sensor"],["iL","i_probe"],["VS","v_sensor"],["vn","v_probe"]],
      "links":[["V1.p","AM.p"],["AM.n","R1.p"],["R1.n","L1.p"],["L1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"],["VS.p","C1.p"],["VS.n","G.p"]]}"#);
    for (a, b) in [("i_sensor", "i_probe"), ("v_sensor", "v_probe")] {
        let e = r.signals[a].iter().zip(&r.signals[b]).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        assert!(e < 1e-12, "{a} vs {b}: {e}");
    }
    assert!(r.signals["i_probe"].iter().cloned().fold(0.0, f64::max) > 0.3);
    let e = sim_err(r#"{"name":"x","dt":0.01,"t_end":1,"solver":"rk4",
      "blocks":[{"id":"R1","type":"Resistor"},{"id":"G","type":"Ground"},{"id":"p","type":"probe","signal":"R1.q"},{"id":"s","type":"scope"}],
      "connections":[["p","s"]],"links":[["R1.p","G.p"],["R1.n","G.p"]]}"#);
    assert!(e.contains("R1 has no variable `q`") && e.contains("its variables"), "{e}");
    let e = sim_err(r#"{"name":"x","dt":0.01,"t_end":1,"solver":"rk4",
      "blocks":[{"id":"R1","type":"Resistor"},{"id":"G","type":"Ground"},{"id":"p","type":"probe","signal":"X9.v"},{"id":"s","type":"scope"}],
      "connections":[["p","s"]],"links":[["R1.p","G.p"],["R1.n","G.p"]]}"#);
    assert!(e.contains("no physical component X9"), "{e}");
}

/// `trim` finds the voltage that holds the motor at a speed, naming the speed by the sensor
/// and fixing the inertia's state by the component: V = (R d / k + k) w.
#[test]
fn trim_a_physical_plant() {
    use numera_sim::linearize::{trim, TrimSpec};
    let m = parse_model(r#"{"name":"motor","dt":0.001,"t_end":1,"solver":"rodas4",
      "blocks":[{"id":"u","type":"inport","value":0},
        {"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1},{"id":"L","type":"Inductor","L":0.01},
        {"id":"M","type":"EMF","k":0.1},{"id":"G","type":"Ground"},{"id":"J","type":"Inertia","J":0.01},
        {"id":"D","type":"RotationalDamper","d":0.001},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},
        {"id":"w","type":"outport"}],
      "connections":[["u","V"],["W","w"]],
      "links":[["V.p","R.p"],["R.n","L.p"],["L.n","M.p"],["M.n","G.p"],["V.n","G.p"],
        ["M.flange","J.flange_a"],["J.flange_b","D.flange_a"],["D.flange_b","F.flange"],["W.flange","J.flange_b"]]}"#).unwrap();
    let c = Compiled::new(&m).unwrap();
    let want_v = (1.0 * 0.001 / 0.1 + 0.1) * 50.0;
    // by the output
    let mut spec = TrimSpec::default();
    spec.inputs.insert("u".into(), vec![f64::NAN]);
    spec.outputs.insert("W".into(), vec![50.0]);
    let op = trim(&c, &spec).unwrap();
    assert!(op.residual < 1e-9 && (op.inputs["u"][0] - want_v).abs() < 1e-7, "{op:?}");
    // by the state, named by the component; its angle stays free
    let mut spec = TrimSpec::default();
    spec.inputs.insert("u".into(), vec![f64::NAN]);
    let j = numera_sim::linearize::state_indices(&c, "J.w").unwrap();
    assert_eq!(j.len(), 1);
    spec.states.insert("J.w".into(), vec![50.0]);
    let op = trim(&c, &spec).unwrap();
    assert!(op.residual < 1e-9 && (op.inputs["u"][0] - want_v).abs() < 1e-7, "{op:?}");
    assert!(numera_sim::linearize::state_indices(&c, "X9").unwrap_err().contains("no block, component or state"));
}

/// ROS2 at a fixed step: the motor in its speed loop settles where rodas4 does, and a stiff
/// network (a 1 µH inductor) that makes rk4 blow up at this step stays stable.
#[test]
fn ros2_runs_stiff_networks_at_a_fixed_step() {
    let m = MOTOR_LOOP.replace("LIN", "[]").replace("\"rodas4\"", "\"ros2\"").replace("\"t_end\":1", "\"t_end\":5");
    let r = sim(&m);
    let want = 1000.0 / (10.0 + 1.0 * 0.001 / 0.1 + 0.1);
    let last = *r.signals["w"].last().unwrap();
    assert!((last - want).abs() < 1e-6 * want, "{last} vs {want}");
    let stiff = |solver: &str| {
        numera_sim::simulate(&parse_model(&format!(r#"{{"name":"rl","dt":0.001,"t_end":0.1,"solver":"{solver}",
          "blocks":[{{"id":"u","type":"constant","value":1}},{{"id":"V1","type":"SignalVoltage"}},{{"id":"R1","type":"Resistor","R":10}},
            {{"id":"L1","type":"Inductor","L":1e-6}},{{"id":"G","type":"Ground"}},{{"id":"i","type":"probe","signal":"L1.i"}},{{"id":"s","type":"scope"}}],
          "connections":[["u","V1"],["i","s"]],
          "links":[["V1.p","R1.p"],["R1.n","L1.p"],["L1.n","G.p"],["V1.n","G.p"]]}}"#)).unwrap())
    };
    let r = stiff("ros2").unwrap();
    let last = *r.signals["s"].last().unwrap();
    assert!((last - 0.1).abs() < 1e-9, "{last}");
    let rk = stiff("rk4").map(|r| *r.signals["s"].last().unwrap());
    assert!(rk.as_ref().map_or(true, |v| !v.is_finite() || v.abs() > 1e3), "{rk:?}");
}

/// A physical model runs in real time, and a changed resistance is taken over while it runs.
#[test]
fn physical_models_run_in_real_time_and_retune() {
    use numera_sim::realtime::{Control, RealTime};
    let src = |r: f64| format!(r#"{{"name":"rc","dt":0.001,"t_end":0.4,"solver":"ros2",
      "blocks":[{{"id":"u","type":"constant","value":1}},{{"id":"V1","type":"SignalVoltage"}},{{"id":"R1","type":"Resistor","R":{r}}},
        {{"id":"C1","type":"Capacitor","C":0.001}},{{"id":"G","type":"Ground"}},{{"id":"v","type":"probe","signal":"C1.v"}},{{"id":"s","type":"scope"}}],
      "connections":[["u","V1"],["v","s"]],
      "links":[["V1.p","R1.p"],["R1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"]]}}"#);
    let m = parse_model(&src(100.0)).unwrap();
    let faster = parse_model(&src(10.0)).unwrap();
    let mut sent = false;
    let opts = RealTime { speed: 20.0, ..RealTime::default() };
    let (r, _) = numera_sim::simulate_realtime(&m, &opts, &mut |r, _| {
        if !sent && *r.t.last().unwrap() >= 0.2 {
            sent = true;
            return Control::Update(Box::new(faster.clone()));
        }
        Control::Go
    })
    .unwrap();
    assert!(sent);
    // R C = 0.1 for 0.2 s, then 0.01: fully charged at the end
    let at = |t: f64| r.signals["s"][r.t.iter().position(|&x| x >= t - 1e-9).unwrap()];
    assert!((at(0.2) - (1.0 - (-2.0f64).exp())).abs() < 2e-3, "{}", at(0.2));
    assert!((at(0.4) - 1.0).abs() < 1e-6, "{}", at(0.4));
    // a change of structure is refused
    let other = parse_model(&src(10.0).replace(r#"{"id":"v","type":"probe","signal":"C1.v"}"#, r#"{"id":"v","type":"probe","signal":"R1.v"}"#)).unwrap();
    let mut sent = false;
    let res = numera_sim::simulate_realtime(&m, &opts, &mut |_, _| {
        if !sent {
            sent = true;
            return Control::Update(Box::new(other.clone()));
        }
        Control::Go
    });
    let msg = match res { Ok((_, st)) => format!("{st:?}"), Err(e) => e };
    assert!(msg.contains("structure") || msg.contains("stop and simulate again"), "{msg}");
}

/// Every variable the editor offers for a probe (the catalog's `variables`) can be probed.
#[test]
fn every_offered_variable_can_be_probed() {
    let cat = numera_sim::physical::catalog();
    let mut m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/../../examples/dc_motor.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
    let blocks = m["blocks"].as_array().unwrap().clone();
    let mut n = 0;
    for b in &blocks {
        let ty = b["type"].as_str().unwrap();
        let Some(c) = cat["components"].as_array().unwrap().iter().find(|c| c["name"] == ty) else { continue };
        for v in c["variables"].as_array().unwrap() {
            let sig = format!("{}.{}", b["id"].as_str().unwrap(), v["name"].as_str().unwrap());
            let id = format!("p{n}");
            m["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": id, "type": "probe", "signal": sig}));
            m["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": format!("s{n}"), "type": "scope"}));
            m["connections"].as_array_mut().unwrap().push(serde_json::json!([id, format!("s{n}")]));
            n += 1;
        }
    }
    assert!(n > 40, "{n}");
    m["t_end"] = serde_json::json!(0.2);
    let r = sim(&m.to_string());
    for k in 0..n {
        assert!(r.signals[&format!("s{k}")].iter().all(|x| x.is_finite()), "probe {k}");
    }
}

/// An output that follows an input at once (the source voltage) comes from the network's
/// tap: it makes no algebraic loop with the speed feedback, and it linearizes to its gain.
#[test]
fn outputs_that_follow_inputs_at_once() {
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let src = MOTOR_LOOP
        .replace(r#"{"id":"w","type":"scope"}]"#, r#"{"id":"w","type":"scope"},{"id":"vp","type":"probe","signal":"V.p.v"},{"id":"vs","type":"scope"}]"#)
        .replace(r#"["W","w"]]"#, r#"["W","w"],["vp","vs"]]"#);
    let m = parse_model(&src.replace("LIN", r#"[{"signal":"Kp","type":"open_input"},{"signal":"vp","type":"output"},{"signal":"W","type":"output"}]"#)).unwrap();
    let c = Compiled::new(&m).unwrap();
    assert!(c.model.blocks.iter().any(|b| matches!(b.kind, BlockKind::PhysicalTap { .. })));
    let l = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    let g = l.sys.to_kind(numera_core::control::Kind::Ss).unwrap();
    let dc = g.dcgain().unwrap();
    // V.p.v = u; the speed: 1000 / 110
    assert!((dc.get(0, 0) - 1.0).abs() < 1e-12 && (dc.get(1, 0) - 1000.0 / 110.0).abs() < 1e-9, "{dc:?}");
    let r = sim(&src.replace("LIN", "[]"));
    let (v, w) = (*r.signals["vs"].last().unwrap(), *r.signals["w"].last().unwrap());
    assert!((v - 10.0 * (100.0 - w)).abs() < 1e-9, "{v} {w}");
}

/// The C of a network that needs Newton's method (an own exponential diode, driven by an
/// input) gives the simulator's values, and its consistent start.
#[test]
fn a_newton_network_in_c() {
    let Some(cc) = ["cc", "gcc", "clang"].into_iter().find(|c| std::process::Command::new(c).arg("--version").output().is_ok()) else { return };
    let comps = custom(
        r#"model Diode
             extends OnePort(v(start = 0.6));
             parameter Real Is(unit = "A") = 1e-12;
             parameter Real Vt(unit = "V") = 0.025;
           equation
             i = Is * (exp(v / Vt) - 1);
           end Diode;"#,
    );
    let none = BTreeMap::new();
    let r = BTreeMap::from([("R".to_string(), 1000.0)]);
    let lib = |n: &str| library::component(n).unwrap();
    let insts = [
        network::Instance { id: "V", comp: lib("SignalVoltage"), params: &none },
        network::Instance { id: "R", comp: lib("Resistor"), params: &r },
        network::Instance { id: "D", comp: &comps["Diode"], params: &none },
        network::Instance { id: "G", comp: lib("Ground"), params: &none },
        network::Instance { id: "S", comp: lib("VoltageSensor"), params: &none },
    ];
    let links: Vec<(String, String)> = [("V.p", "R.p"), ("R.n", "D.p"), ("D.n", "G.p"), ("V.n", "G.p"), ("S.p", "D.p"), ("S.n", "G.p")]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    let net = network::build(&insts, &links, Default::default()).unwrap();
    let funcs = net.c_functions("N0");
    assert!(funcs.contains("Newton"), "{funcs}");
    let inputs = [5.0, 2.0, 12.0, 0.3, -1.0];
    let main = format!(
        "#include <stdio.h>\n#include <math.h>\n#include <string.h>\ntypedef double real_t;\n{}\n{funcs}\nint main(void)\n{{\n    const real_t us[] = {{ {} }};\n    int k;\n    signed char m[1];\n    real_t x[1];\n    memcpy(N0_G, N0_G0, sizeof N0_G);\n    printf(\"%d\\n\", N0_initial(us, m, x));\n    for (k = 0; k < {}; ++k) {{ N0_values(us + k, x, m); printf(\"%.17g\\n\", {}); }}\n    return 0;\n}}\n",
        numera_sim::codegen::network_helpers_c(),
        inputs.map(|u| format!("{u:?}")).join(", "),
        inputs.len(),
        net.c_output("N0", 0)
    );
    let d = std::env::temp_dir().join(format!("numera_newton_c_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("n.c"), &main).unwrap();
    let st = std::process::Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wno-unused-function", "-O2", "-o"]).arg(d.join("n")).arg(d.join("n.c")).arg("-lm").output().unwrap();
    assert!(st.status.success(), "{}\n{main}", String::from_utf8_lossy(&st.stderr));
    let out = String::from_utf8(std::process::Command::new(d.join("n")).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some("1"));
    for u in inputs {
        let c: f64 = lines.next().unwrap().parse().unwrap();
        let mut y = [0.0];
        net.outputs(&[u], &[], &mut y);
        assert!((c - y[0]).abs() < 1e-12, "u = {u}: C {c} vs {}", y[0]);
    }
}

// ---------------------------------------------------------------- M7: hydraulic, thermal, converters

/// A hot mass cools through a conductor to the surroundings: T = 293.15 + 80 e^(-t/100).
#[test]
fn a_thermal_mass_cools_exponentially() {
    let r = sim(r#"{"name":"cool","dt":0.5,"t_end":300,"solver":"dopri45","rtol":1e-9,"atol":1e-9,
      "blocks":[{"id":"M","type":"HeatCapacitor","C":1000,"T0":373.15},{"id":"K","type":"ThermalConductor","G":10},
        {"id":"A","type":"FixedTemperature","T":293.15},{"id":"TS","type":"TemperatureSensor"},{"id":"Q","type":"HeatFlowSensor"},
        {"id":"T","type":"scope"},{"id":"q","type":"scope"}],
      "connections":[["TS","T"],["Q","q"]],
      "links":[["M.port","Q.port_a"],["Q.port_b","K.port_a"],["K.port_b","A.port"],["TS.port","M.port"]]}"#);
    let e = max_err(&r, "T", |t| 293.15 + 80.0 * (-t / 100.0).exp());
    let eq = max_err(&r, "q", |t| 800.0 * (-t / 100.0).exp());
    assert!(e < 1e-5 && eq < 1e-4, "errors {e} {eq}");
}

/// A heating resistor on 10 V (10 Ω, 10 W) warms a thermal mass of 100 J/K at 0.1 K/s; with a
/// temperature coefficient the power falls as it warms.
#[test]
fn a_heating_resistor_turns_power_into_heat() {
    let model = |alpha: f64| {
        sim(&format!(r#"{{"name":"heat","dt":0.1,"t_end":50,"solver":"rodas4","rtol":1e-9,"atol":1e-9,
          "blocks":[{{"id":"V","type":"ConstantVoltage","V":10}},{{"id":"R","type":"HeatingResistor","R":10,"alpha":{alpha}}},
            {{"id":"G","type":"Ground"}},{{"id":"M","type":"HeatCapacitor","C":100}},{{"id":"TS","type":"TemperatureSensor"}},
            {{"id":"AM","type":"CurrentSensor"}},{{"id":"T","type":"scope"}},{{"id":"i","type":"scope"}}],
          "connections":[["TS","T"],["AM","i"]],
          "links":[["V.p","AM.p"],["AM.n","R.p"],["R.n","G.p"],["V.n","G.p"],["R.heat","M.port"],["TS.port","M.port"]]}}"#))
    };
    let r = model(0.0);
    assert!(max_err(&r, "T", |t| 293.15 + 0.1 * t) < 1e-8);
    // R = 10 (1 + α (T − T_ref)), C dT/dt = V² / R: (T − T_ref) + α/2 (T − T_ref)² = V² t / (10 C)
    let a = 0.004;
    let r = model(a);
    let exact = |t: f64| 293.15 + (-1.0 + (1.0 + 2.0 * a * 0.1 * t).sqrt()) / a;
    let e = max_err(&r, "T", exact);
    let last = *r.signals["i"].last().unwrap();
    assert!(e < 1e-6 && (last - 10.0 / (10.0 * (1.0 + a * (exact(50.0) - 293.15)))).abs() < 1e-8, "error {e}, i {last}");
}

/// A 100 W heater against radiation to 0 K settles where σ T⁴ = 100 W/m².
#[test]
fn radiation_balances_a_heater() {
    let r = sim(r#"{"name":"rad","dt":1,"t_end":200,"solver":"rodas4",
      "blocks":[{"id":"P","type":"constant","value":100},{"id":"H","type":"Heater"},{"id":"M","type":"HeatCapacitor","C":10,"T0":150},
        {"id":"R","type":"Radiation","eps":1,"A":1},{"id":"S","type":"FixedTemperature","T":0},{"id":"TS","type":"TemperatureSensor"},
        {"id":"T","type":"scope"}],
      "connections":[["P","H"],["TS","T"]],
      "links":[["H.port","M.port"],["M.port","R.port_a"],["R.port_b","S.port"],["TS.port","M.port"]]}"#);
    let t = *r.signals["T"].last().unwrap();
    let exact = (100.0 / 5.670374419e-8_f64).powf(0.25);
    assert!((t - exact).abs() < 1e-6, "{t} vs {exact}");
}

/// A pressure source fills an accumulator through a laminar pipe: p = 1 bar (1 − e^(−t/RC)).
#[test]
fn an_accumulator_fills_through_a_pipe() {
    let r = sim(r#"{"name":"acc","dt":1e-4,"t_end":0.05,"solver":"dopri45","rtol":1e-10,"atol":1e-6,
      "blocks":[{"id":"ps","type":"constant","value":1e5},{"id":"T","type":"Tank"},{"id":"S","type":"SignalPressure"},
        {"id":"P","type":"Pipe","R":1e9},{"id":"A","type":"Accumulator","C":1e-11},{"id":"PS","type":"PressureSensor"},
        {"id":"FS","type":"FlowSensor"},{"id":"p","type":"scope"},{"id":"q","type":"scope"}],
      "connections":[["ps","S"],["PS","p"],["FS","q"]],
      "links":[["T.port","S.port_a"],["S.port_b","FS.port_a"],["FS.port_b","P.port_a"],["P.port_b","A.port"],["PS.port","A.port"]]}"#);
    let (ep, eq) = (max_err(&r, "p", |t| 1e5 * (1.0 - (-t / 0.01).exp())), max_err(&r, "q", |t| 1e-4 * (-t / 0.01).exp()));
    assert!(ep < 1e-3 && eq < 1e-12, "errors {ep} {eq}");
}

/// 10 bar across an orifice (solved by Newton's method in the network): the flow of the
/// orifice formula, and the reverse flow when the pressure is reversed.
#[test]
fn an_orifice_passes_the_turbulent_flow() {
    for dp in [1e6, -1e6, 2e3] {
        let r = sim(&format!(r#"{{"name":"orifice","dt":0.01,"t_end":0.05,"solver":"rk4",
          "blocks":[{{"id":"ps","type":"constant","value":{dp}}},{{"id":"T","type":"Tank"}},{{"id":"S","type":"SignalPressure"}},
            {{"id":"O","type":"Orifice","A":1e-5,"Cd":0.7,"rho":850}},{{"id":"FS","type":"FlowSensor"}},{{"id":"q","type":"scope"}}],
          "connections":[["ps","S"],["FS","q"]],
          "links":[["T.port","S.port_a"],["S.port_b","FS.port_a"],["FS.port_b","O.port_a"],["O.port_b","T.port"]]}}"#));
        let q = *r.signals["q"].last().unwrap();
        let exact = 0.7 * 1e-5 * dp * (2.0 / (850.0 * (dp * dp + 1e8_f64).sqrt())).sqrt();
        assert!((q - exact).abs() < 1e-12 * exact.abs().max(1e-6), "dp {dp}: {q} vs {exact}");
    }
    // for a large drop it is the turbulent law
    let big = 0.7 * 1e-5 * (2.0 * 1e6 / 850.0_f64).sqrt();
    assert!((big - 0.7 * 1e-5 * 1e6 * (2.0 / (850.0 * (1e12 + 1e8_f64).sqrt())).sqrt()).abs() < 1e-4 * big);
}

/// A torque turns a pump that pushes oil through a pipe to the tank: the shaft settles at
/// w = τ / (D² R), the flow is D w and the pressure R q.
#[test]
fn a_pump_loads_its_shaft() {
    let r = sim(r#"{"name":"pump","dt":0.01,"t_end":8,"solver":"rodas4","rtol":1e-9,"atol":1e-9,
      "blocks":[{"id":"tau","type":"constant","value":0.1},{"id":"Tq","type":"Torque"},{"id":"J","type":"Inertia","J":1e-3},
        {"id":"Pu","type":"Pump","D":1e-6},{"id":"Pi","type":"Pipe","R":1e9},{"id":"T","type":"Tank"},
        {"id":"W","type":"AngularSpeedSensor"},{"id":"FS","type":"FlowSensor"},{"id":"PS","type":"PressureSensor"},
        {"id":"w","type":"scope"},{"id":"q","type":"scope"},{"id":"p","type":"scope"}],
      "connections":[["tau","Tq"],["W","w"],["FS","q"],["PS","p"]],
      "links":[["Tq.flange","J.flange_a"],["J.flange_b","Pu.flange"],["W.flange","J.flange_a"],["Pu.port_a","T.port"],
        ["Pu.port_b","FS.port_a"],["FS.port_b","Pi.port_a"],["Pi.port_b","T.port"],["PS.port","Pi.port_a"]]}"#);
    let w = |t: f64| 100.0 * (1.0 - (-t).exp());
    let (ew, eq, ep) = (max_err(&r, "w", w), max_err(&r, "q", |t| 1e-6 * w(t)), max_err(&r, "p", |t| 1e3 * w(t)));
    assert!(ew < 1e-6 && eq < 1e-12 && ep < 1e-3, "errors {ew} {eq} {ep}");
}

/// A gear and a rack and pinion: the inertias and the mass add up as seen from the shaft.
#[test]
fn gears_and_racks_reflect_inertia() {
    let r = sim(r#"{"name":"gear","dt":0.01,"t_end":1,"solver":"rodas4","rtol":1e-9,"atol":1e-9,
      "blocks":[{"id":"tau","type":"constant","value":1},{"id":"Tq","type":"Torque"},{"id":"J1","type":"Inertia","J":1},
        {"id":"G","type":"IdealGear","ratio":2},{"id":"J2","type":"Inertia","J":0.75},{"id":"RP","type":"RackPinion","r":0.5},
        {"id":"M","type":"Mass","m":1},{"id":"W","type":"AngularSpeedSensor"},{"id":"V","type":"SpeedSensor"},
        {"id":"w","type":"scope"},{"id":"v","type":"scope"}],
      "connections":[["tau","Tq"],["W","w"],["V","v"]],
      "links":[["Tq.flange","J1.flange_a"],["J1.flange_b","G.flange_a"],["G.flange_b","J2.flange_a"],["J2.flange_b","RP.flange_a"],
        ["RP.flange_b","M.flange_a"],["W.flange","J1.flange_a"],["V.flange","M.flange_b"]]}"#);
    // at the motor: J1 + (J2 + m r²) / ratio² = 1 + (0.75 + 0.25) / 4 = 1.25
    let (ew, ev) = (max_err(&r, "w", |t| t / 1.25), max_err(&r, "v", |t| 0.5 * t / 2.5));
    assert!(ew < 1e-8 && ev < 1e-8, "errors {ew} {ev}");
}

/// 10 bar into a cylinder (10 cm²) against a spring of 10 kN/m: the rod settles at 0.1 m.
#[test]
fn a_cylinder_pushes_against_a_spring() {
    let r = sim(r#"{"name":"cyl","dt":0.001,"t_end":3,"solver":"rodas4",
      "blocks":[{"id":"ps","type":"constant","value":1e6},{"id":"T","type":"Tank"},{"id":"S","type":"SignalPressure"},
        {"id":"P","type":"Pipe","R":1e9},{"id":"C","type":"Cylinder","A":1e-3},{"id":"M","type":"Mass","m":10},
        {"id":"K","type":"Spring","c":1e4},{"id":"F","type":"Fixed"},{"id":"PS","type":"PositionSensor"},{"id":"s","type":"scope"}],
      "connections":[["ps","S"],["PS","s"]],
      "links":[["T.port","S.port_a"],["S.port_b","P.port_a"],["P.port_b","C.port"],["C.flange","M.flange_a"],
        ["M.flange_b","K.flange_a"],["K.flange_b","F.flange"],["PS.flange","M.flange_a"]]}"#);
    let s = &r.signals["s"];
    let last = *s.last().unwrap();
    assert!((last - 0.1).abs() < 1e-4 && s.iter().all(|x| *x > -1e-6 && *x < 0.2), "{last}");
}

/// The new connectors cannot be linked to other domains.
#[test]
fn a_heat_port_does_not_join_a_pin() {
    let m = parse_model(r#"{"name":"x","dt":0.01,"t_end":1,
      "blocks":[{"id":"M","type":"HeatCapacitor"},{"id":"R","type":"Resistor"},{"id":"G","type":"Ground"}],
      "connections":[],"links":[["M.port","R.p"],["R.n","G.p"]]}"#)
    .unwrap();
    let e = simulate(&m).unwrap_err();
    assert!(e.contains("a heat port") && e.contains("an electrical pin"), "{e}");
}

/// The hydraulic cylinder example follows its setpoint; the chamber pressure stays between
/// the tank and the supply.
#[test]
fn the_hydraulic_cylinder_example_follows_its_setpoint() {
    let r = simulate(&load_model(&format!("{}/../../examples/hydraulic_cylinder.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
    let at = |name: &str, t: f64| r.signals[name][r.t.iter().position(|&x| x >= t).unwrap()];
    assert!(at("position", 0.19).abs() < 1e-4 && (at("position", 3.0) - 0.1).abs() < 1e-3);
    // no cavitation: the chamber stays above the tank pressure
    assert!(r.signals["pressure_bar"].iter().all(|p| *p > -0.01 && *p < 100.0));
}

/// The heated room example: after warming up, the thermostat holds the room near 20 °C.
#[test]
fn the_heated_room_example_holds_its_temperature() {
    let r = simulate(&load_model(&format!("{}/../../examples/heated_room.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
    let late: Vec<f64> = r.t.iter().zip(&r.signals["room"]).filter(|(t, _)| **t > 43200.0).map(|(_, y)| *y).collect();
    let (lo, hi) = late.iter().fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
    let on = r.signals["heat"].iter().filter(|p| **p > 0.0).count() as f64 / r.t.len() as f64;
    assert!(lo > 19.3 && hi < 20.7 && on > 0.1 && on < 0.9, "room {lo}..{hi}, on {on}");
}

/// The series RLC of `series_rlc_step_response`, split over nested subsystems: R1 and L1 in
/// `plant`, C1 (with a probe) in `cap` inside it. Connection ports join the network across
/// the levels, so the result is that of the flat circuit.
pub const NESTED_RLC: &str = r#"{"name":"nested","dt":0.01,"t_end":12,"solver":"SOLVER","rtol":1e-9,"atol":1e-12,
  "blocks":[{"id":"u","type":"step","time":0},{"id":"V1","type":"SignalVoltage"},{"id":"G","type":"Ground"},
    {"id":"AM","type":"CurrentSensor"},{"id":"i","type":"scope"},{"id":"vc","type":"scope"},{"id":"vc2","type":"scope"},
    {"id":"plant","type":"subsystem",
     "blocks":[{"id":"p","type":"connection_port"},{"id":"n","type":"connection_port","side":"left"},{"id":"R1","type":"Resistor","R":1},
       {"id":"L1","type":"Inductor","L":1},{"id":"VS","type":"VoltageSensor"},{"id":"y","type":"outport"},{"id":"y2","type":"outport"},
       {"id":"cap","type":"subsystem",
        "blocks":[{"id":"a","type":"connection_port"},{"id":"b","type":"connection_port"},{"id":"C1","type":"Capacitor","C":1},
          {"id":"pr","type":"probe","signal":"C1.v"},{"id":"z","type":"outport"}],
        "connections":[["pr","z"]],
        "links":[["a.p","C1.p"],["C1.n","b.p"]]}],
     "connections":[["VS","y"],["cap","y2"]],
     "links":[["p.p","R1.p"],["R1.n","L1.p"],["L1.n","cap.a"],["cap.b","n.p"],["VS.p","cap.a"],["VS.n","n.p"]]}],
  "connections":[["u","V1"],["AM","i"],["plant:1","vc"],["plant:2","vc2"]],
  "links":[["V1.p","AM.p"],["AM.n","plant.p"],["plant.n","G.p"],["V1.n","G.p"]]}"#;

#[test]
fn a_network_spans_nested_subsystems() {
    let (z, wd) = (0.5_f64, 0.75_f64.sqrt());
    let vc = |t: f64| 1.0 - (-z * t).exp() * ((wd * t).cos() + z / wd * (wd * t).sin());
    let i = |t: f64| (-z * t).exp() * (wd * t).sin() / wd;
    let r = sim(&NESTED_RLC.replace("SOLVER", "dopri45"));
    for (name, e) in [("vc", max_err(&r, "vc", vc)), ("vc2", max_err(&r, "vc2", vc)), ("i", max_err(&r, "i", i))] {
        assert!(e < 1e-6, "{name}: error {e}");
    }
    // one network, whatever the level of its components
    let lin = r#""linearization":[{"signal":"u","type":"input"},{"signal":"plant__y","type":"output"}],"blocks""#;
    let c = Compiled::new(&parse_model(&NESTED_RLC.replace("SOLVER", "rk4").replacen(r#""blocks""#, lin, 1)).unwrap()).unwrap();
    assert_eq!(c.model.blocks.iter().filter(|b| matches!(b.kind, BlockKind::PhysicalNetwork(_))).count(), 1);
    // the same model linearized: 1 / (s² + s + 1) from u to vc
    use numera_sim::linearize::{initial_op, linearize, LinOptions};
    let l = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    let (num, den) = l.sys.to_kind(numera_core::control::Kind::Tf).unwrap().tf_data().unwrap();
    let (a1, a0, k) = (den[1] / den[0], den[2] / den[0], num.last().unwrap() / den[0]);
    assert!((a1 - 1.0).abs() < 1e-6 && (a0 - 1.0).abs() < 1e-6 && (k - 1.0).abs() < 1e-6, "{num:?} / {den:?}");
}

#[test]
fn connection_port_mistakes_are_explained() {
    let m = NESTED_RLC.replace("SOLVER", "rk4");
    let e = sim_err(&m.replace(r#"["AM.n","plant.p"]"#, r#"["AM.n","plant.q"]"#));
    assert!(e.contains("subsystem `plant` has no connection port `q`"), "{e}");
    // a network executes as a whole: not partly in a conditional subsystem
    let e = sim_err(&m.replace(r#""id":"cap","type":"subsystem","#, r#""id":"cap","type":"subsystem","control":"enabled","#)
        .replace(r#"["cap","y2"]"#, r#"["cap","y2"],["VS","cap"]"#));
    assert!(e.contains("plant/cap/C1 and V1 are joined") && e.contains("put all of it in one conditional subsystem"), "{e}");
    // components are named by their path
    let e = sim_err(&m.replace(r#"{"id":"C1","type":"Capacitor","C":1}"#, r#"{"id":"C1","type":"Mass","m":1}"#));
    assert!(e.contains("plant/cap/C1 has no port `p`") && !e.contains("__"), "{e}");
}

/// A double-acting cylinder held by a spring: with 10 bar in chamber A and 4 bar in B, the
/// rod settles where the spring takes p_a A_a - p_b A_b = 1000 - 200 = 800 N (s = 0.08 m).
#[test]
fn a_double_acting_cylinder_balances_its_two_chambers() {
    let r = sim(r#"{"name":"dcyl","dt":0.001,"t_end":3,"solver":"rodas4",
      "blocks":[{"id":"pa","type":"constant","value":1e6},{"id":"pb","type":"constant","value":4e5},{"id":"T","type":"Tank"},
        {"id":"SA","type":"SignalPressure"},{"id":"SB","type":"SignalPressure"},{"id":"RA","type":"Pipe","R":1e9},{"id":"RB","type":"Pipe","R":1e9},
        {"id":"C","type":"DoubleActingCylinder","A_a":1e-3,"A_b":5e-4,"L":0.2},{"id":"M","type":"Mass","m":10},
        {"id":"K","type":"Spring","c":1e4},{"id":"D","type":"Damper","d":2000},{"id":"F","type":"Fixed"},{"id":"PS","type":"PositionSensor"},{"id":"s","type":"scope"}],
      "connections":[["pa","SA"],["pb","SB"],["PS","s"]],
      "links":[["T.port","SA.port_a"],["T.port","SB.port_a"],["SA.port_b","RA.port_a"],["SB.port_b","RB.port_a"],["RA.port_b","C.port_a"],["RB.port_b","C.port_b"],
        ["C.flange","M.flange_a"],["M.flange_b","K.flange_a"],["K.flange_b","F.flange"],["M.flange_b","D.flange_a"],["D.flange_b","F.flange"],["PS.flange","M.flange_a"]]}"#);
    let last = *r.signals["s"].last().unwrap();
    assert!((last - 0.08).abs() < 1e-4, "{last}");
}

/// A 4/3 valve drives a double-acting cylinder both ways: u = +1 opens P to A and B to T,
/// so the rod goes out; u = -1 then brings it back in, and at u = 0 (closed centre) it stops.
#[test]
fn a_directional_valve_moves_a_cylinder_out_and_in() {
    let r = sim(r#"{"name":"dv","dt":0.001,"t_end":3,"solver":"rodas4",
      "blocks":[{"id":"u","type":"signal_builder","time":[0,0.999,1,1.999,2,3],"values":[1,1,-1,-1,0,0]},{"id":"ps","type":"constant","value":1e7},{"id":"T","type":"Tank"},
        {"id":"S","type":"SignalPressure"},{"id":"V","type":"DirectionalValve","A_max":1e-6},
        {"id":"C","type":"DoubleActingCylinder","A_a":1e-3,"A_b":5e-4,"L":1},{"id":"M","type":"Mass","m":10},{"id":"D","type":"Damper","d":1e3},{"id":"F","type":"Fixed"},
        {"id":"PS","type":"PositionSensor"},{"id":"s","type":"scope"}],
      "connections":[["ps","S"],["u","V"],["PS","s"]],
      "links":[["T.port","S.port_a"],["S.port_b","V.P"],["V.T","T.port"],["V.A","C.port_a"],["V.B","C.port_b"],
        ["C.flange","M.flange_a"],["M.flange_b","D.flange_a"],["D.flange_b","F.flange"],["PS.flange","M.flange_a"]]}"#);
    let at = |t: f64| r.signals["s"][r.t.iter().position(|&x| x >= t).unwrap()];
    let (s1, s2, s3) = (at(1.0), at(2.0), at(3.0));
    // out: about Cd A_max sqrt(2 p_s / rho) / A_a = 0.107 m/s (the damper needs little)
    assert!(s1 > 0.095 && s1 < 0.108, "out: {s1}");
    assert!(s2 < s1 - 0.005, "back in: {s1} -> {s2}");
    assert!((s3 - s2).abs() < 0.1 * (s1 - s2), "stops: {s2} -> {s3}");
}

/// An RC circuit (τ = 0.25 s) in an enabled subsystem, on from 0 to 1 s, off to 2 s and on
/// again to 3 s. While it is off the network pauses: the capacitor keeps its charge and the
/// output holds. With `reset_states` it starts again from an empty capacitor at 2 s.
pub const ENABLED_RC: &str = r#"{"name":"enabled_rc","dt":0.001,"t_end":3,"solver":"SOLVER","rtol":1e-9,"atol":1e-12,
  "blocks":[{"id":"en","type":"pulse","amplitude":1,"period":2,"duty":0.5},
    {"id":"rc","type":"subsystem","control":"enabled"RESET,
     "blocks":[{"id":"V","type":"ConstantVoltage","V":1},{"id":"R","type":"Resistor","R":1},{"id":"C","type":"Capacitor","C":0.25},
       {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v","type":"outport"}],
     "connections":[["VS","v"]],
     "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
    {"id":"v","type":"scope"},
    {"id":"tf","type":"subsystem","control":"enabled"RESET,
     "blocks":[{"id":"one","type":"constant","value":1},{"id":"G","type":"transfer_fn","num":[1],"den":[0.25,1]},{"id":"y","type":"outport"}],
     "connections":[["one","G"],["G","y"]]},
    {"id":"w","type":"scope"}],
  "connections":[["en","rc"],["rc","v"],["en","tf"],["tf","w"]]}"#;

/// An RC circuit (τ = 0.25 s) in a triggered subsystem, driven through an inport by a ramp
/// sampled at the triggers (rising edges every 0.1 s, the first at 0.05 s), next to the same
/// RC as a transfer function in the same kind of subsystem. Between triggers the network runs
/// with its input held, so at the triggers the capacitor voltage is the exact zero-order-hold
/// discretization, v(k+1) = u(k) + (v(k) − u(k)) e^(−T/τ); the output holds in between.
pub const TRIGGERED_RC: &str = r#"{"name":"triggered_rc","dt":0.001,"t_end":2,"solver":"SOLVER","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"tr","type":"pulse","amplitude":1,"period":0.1,"duty":0.5,"delay":0.05},{"id":"ramp","type":"ramp","slope":1},
    {"id":"rc","type":"subsystem","control":"triggered","trigger":"rising",
     "blocks":[{"id":"u","type":"inport"},{"id":"V","type":"SignalVoltage"},{"id":"R","type":"Resistor","R":1},{"id":"C","type":"Capacitor","C":0.25},
       {"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v","type":"outport"}],
     "connections":[["u","V"],["VS","v"]],
     "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["VS.p","C.p"],["VS.n","G.p"]]},
    {"id":"v","type":"scope"},
    {"id":"tf","type":"subsystem","control":"triggered","trigger":"rising",
     "blocks":[{"id":"u","type":"inport"},{"id":"G","type":"transfer_fn","num":[1],"den":[0.25,1]},{"id":"y","type":"outport"}],
     "connections":[["u","G"],["G","y"]]},
    {"id":"w","type":"scope"}],
  "connections":[["ramp","rc:1"],["tr","rc:2"],["ramp","tf:1"],["tr","tf:2"],["rc","v"],["tf","w"]]}"#;

#[test]
fn a_network_in_a_triggered_subsystem_is_sampled_at_its_triggers() {
    let (tau, period, first) = (0.25_f64, 0.1, 0.05);
    let a = (-period / tau).exp();
    // the capacitor voltage at trigger k (time 0.05 + 0.1 k): until the first trigger the
    // input is 0 and v stays 0; from trigger j to j + 1 the input is the ramp's value at j
    let at_trigger = |k: usize| (0..k).fold(0.0, |v, j| {
        let u = first + period * j as f64;
        u + (v - u) * a
    });
    for solver in ["rk4", "dopri45", "rodas4"] {
        let r = sim(&TRIGGERED_RC.replace("SOLVER", solver));
        let same = r.signals["v"].iter().zip(&r.signals["w"]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(same < 1e-7, "{solver}: {same} from the transfer function");
        // fixed steps take the triggers at the steps (as for the transfer function): only the
        // adaptive solvers, which locate them, are held to the exact discretization
        if solver == "rk4" {
            continue;
        }
        let mut worst: f64 = 0.0;
        for (k, &t) in r.t.iter().enumerate() {
            // the output holds the value taken at the latest trigger
            let n = ((t - first) / period + 1e-9).floor();
            if n < 0.0 || ((t - first) / period - n.round()).abs() < 1e-6 {
                continue;
            }
            worst = worst.max((r.signals["v"][k] - at_trigger(n as usize)).abs());
        }
        assert!(worst < 1e-8, "{solver}: {worst} from the exact discretization");
    }
}

#[test]
fn a_network_in_an_enabled_subsystem_pauses_and_resets() {
    let tau = 0.25;
    let held = |t: f64| {
        let on = t.min(1.0) + (t - 2.0).max(0.0);
        1.0 - (-on / tau).exp()
    };
    let reset = |t: f64| if t < 2.0 { held(t) } else { 1.0 - (-(t - 2.0) / tau).exp() };
    for solver in ["rk4", "dopri45", "rodas4"] {
        for (flag, want) in [("", &held as &dyn Fn(f64) -> f64), (r#","reset_states":true"#, &reset)] {
            let r = sim(&ENABLED_RC.replace("SOLVER", solver).replace("RESET", flag));
            // as the same RC written as a transfer function in the same kind of subsystem
            let same = r.signals["v"].iter().zip(&r.signals["w"]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(same < 1e-12, "{solver}{flag}: {same} from the blocks");
            let mut worst: f64 = 0.0;
            for (k, &t) in r.t.iter().enumerate() {
                // away from the switching instants, where a point may sit on either side
                if [1.0, 2.0].iter().any(|s| (t - s).abs() < 2e-3) {
                    continue;
                }
                worst = worst.max((r.signals["v"][k] - want(t)).abs());
            }
            // fixed steps sample the enable signal at the steps: one step of charging at most
            let tol = if solver == "rk4" { 1e-4 } else { 1e-8 };
            assert!(worst < tol, "{solver}{flag}: {worst}");
        }
    }
}

/// A library block with connection ports: an RC stage (R and C inside, ports `a` and `b`)
/// used by its copy, linked from the model like a subsystem: τ = R C = 0.5 s.
pub const LIBRARY_RC: &str = r#"{"name":"lib_rc","dt":0.001,"t_end":2,"solver":"rk4",
  "blocks":[{"id":"V","type":"ConstantVoltage","V":2},{"id":"G","type":"Ground"},{"id":"VS","type":"VoltageSensor"},{"id":"v","type":"scope"},
    {"id":"stage","type":"library_block","library":"absent_lib","block":"rc","params":{"R":5},
     "copy":{"name":"rc","mask":{"params":[{"name":"R","default":1},{"name":"C","default":0.1}]},
       "blocks":[{"id":"a","type":"connection_port"},{"id":"b","type":"connection_port","side":"right"},
         {"id":"R1","type":"Resistor","R":"R"},{"id":"C1","type":"Capacitor","C":"C"}],
       "connections":[],
       "links":[["a.p","R1.p"],["R1.n","C1.p"],["C1.n","b.p"]]}}],
  "connections":[["VS","v"]],
  "links":[["V.p","stage.a"],["stage.b","G.p"],["V.n","G.p"],["VS.p","stage.a"],["VS.n","G.p"]]}"#;

#[test]
fn a_library_block_has_connection_ports() {
    // the sensor reads the source (2 V); a second sensor across C shows the charge
    let json = LIBRARY_RC.replace(r#""connections":[["VS","v"]],"#, r#""connections":[["VS","v"],["PS","w"]],"#)
        .replace(r#"{"id":"v","type":"scope"},"#, r#"{"id":"v","type":"scope"},{"id":"w","type":"scope"},{"id":"AM","type":"CurrentSensor"},{"id":"PS","type":"probe","signal":"AM.i"},"#)
        .replace(r#"["V.p","stage.a"]"#, r#"["V.p","AM.p"],["AM.n","stage.a"]"#);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    // a connection port's side is a known key, in a library block's copy as in a subsystem
    assert!(unknown_keys(&v).is_empty(), "{:?}", unknown_keys(&v));
    let m = prepare_model(&v, None, None).unwrap();
    let r = simulate(&m).unwrap();
    // the current into the stage: 2/5 e^(-t/0.5)
    let e = max_err(&r, "w", |t| 0.4 * (-t / 0.5).exp());
    assert!(e < 1e-6, "{e}");
    assert!((r.signals["v"].last().unwrap() - 2.0).abs() < 1e-12);
}
