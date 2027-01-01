//! Round 16: `time` in component equations, and the sine and step sources built on it
//! (voltage, current, force, torque), against hand calculations. The variable-step solvers
//! land on a step's time to rounding, as on the Step block's.

use numera_sim::physical::modelica;
use numera_sim::*;

fn sim(json: &str) -> SimResult {
    let m = parse_model(json).unwrap_or_else(|e| panic!("{e}"));
    simulate(&m).unwrap_or_else(|e| panic!("{e}"))
}

/// The worst difference between a signal and f(t), leaving out the points at events (each
/// is recorded just before and just after it).
fn max_err(r: &SimResult, s: &str, f: impl Fn(f64) -> f64) -> f64 {
    let at_event = |t: f64| r.events.contains(&t);
    r.t.iter().zip(&r.signals[s]).filter(|(&t, _)| !at_event(t)).map(|(&t, &y)| (y - f(t)).abs()).fold(0.0, f64::max)
}

const RC_STEP: &str = r#"{"name":"rcstep","dt":0.001,"t_end":0.05,"solver":"SOLVER","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"V","type":"StepVoltage","V":2,"offset":0.5,"startTime":0.0137},{"id":"R","type":"Resistor","R":1000},{"id":"C","type":"Capacitor","C":1e-5},
    {"id":"G","type":"Ground"},{"id":"VM","type":"VoltageSensor"},{"id":"v","type":"scope"}],
  "connections":[["VM","v"]],
  "links":[["V.p","R.p"],["R.n","C.p"],["C.n","G.p"],["V.n","G.p"],["VM.p","C.p"],["VM.n","G.p"]]}"#;

/// An RC (τ = 10 ms) charging toward the step's offset (0.5 V), then stepped to 2.5 V at
/// 13.7 ms, between the output points: each variable-step solver has an event at the step's
/// time (to rounding) and follows v = 2.5 − (2.5 − v(ts)) e^(−(t − ts)/τ) after it.
#[test]
fn a_step_voltage_is_hit_exactly_by_the_variable_step_solvers() {
    let ts = 0.0137;
    for solver in ["rodas4", "dopri45", "ode23s", "rosenbrock"] {
        let r = sim(&RC_STEP.replace("SOLVER", solver));
        let hit = r.events.iter().map(|&e| (e - ts).abs()).fold(f64::INFINITY, f64::min);
        assert!(hit <= 4.0 * f64::EPSILON * ts, "{solver}: nearest event {hit} from the step");
        let vs = 0.5 * (1.0 - (-ts / 0.01_f64).exp());
        let e = max_err(&r, "v", |t| if t < ts { 0.5 * (1.0 - (-t / 0.01_f64).exp()) } else { 2.5 - (2.5 - vs) * (-(t - ts) / 0.01).exp() });
        assert!(e < 1e-6, "{solver}: {e}");
    }
}

/// 3 V at 50 Hz (phase 0.4, offset 1) across 100 Ω, from 5 ms: the current sensor reads
/// v / R at every point, offset / R before the start.
#[test]
fn a_sine_voltage_drives_a_resistor() {
    let r = sim(r#"{"name":"sinev","dt":0.0005,"t_end":0.04,"solver":"rodas4",
      "blocks":[{"id":"V","type":"SineVoltage","V":3,"f":50,"phase":0.4,"offset":1,"startTime":0.005},{"id":"R","type":"Resistor","R":100},
        {"id":"G","type":"Ground"},{"id":"A","type":"CurrentSensor"},{"id":"i","type":"scope"}],
      "connections":[["A","i"]],
      "links":[["V.p","A.p"],["A.n","R.p"],["R.n","G.p"],["V.n","G.p"]]}"#);
    let w = 2.0 * std::f64::consts::PI * 50.0;
    let e = max_err(&r, "i", |t| (1.0 + if t < 0.005 { 0.0 } else { 3.0 * (w * (t - 0.005) + 0.4).sin() }) / 100.0);
    assert!(e < 1e-12, "{e}");
}

/// A sine current (2 mA, 20 Hz) into 100 µF: v = (I / (C ω)) (1 − cos ωt); and a step
/// current (1 mA at 10 ms) into the same: a ramp of I / C from the step.
#[test]
fn sine_and_step_currents_charge_a_capacitor() {
    let model = |src: &str| {
        format!(
            r#"{{"name":"ic","dt":0.001,"t_end":0.1,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
          "blocks":[{src},{{"id":"C","type":"Capacitor","C":1e-4}},{{"id":"G","type":"Ground"}},{{"id":"VM","type":"VoltageSensor"}},{{"id":"v","type":"scope"}}],
          "connections":[["VM","v"]],
          "links":[["S.n","C.p"],["S.p","G.p"],["C.n","G.p"],["VM.p","C.p"],["VM.n","G.p"]]}}"#
        )
    };
    let w = 2.0 * std::f64::consts::PI * 20.0;
    let r = sim(&model(r#"{"id":"S","type":"SineCurrent","I":0.002,"f":20}"#));
    let e = max_err(&r, "v", |t| 0.002 / (1e-4 * w) * (1.0 - (w * t).cos()));
    assert!(e < 1e-7, "sine: {e}");
    let r = sim(&model(r#"{"id":"S","type":"StepCurrent","I":0.001,"startTime":0.01}"#));
    let e = max_err(&r, "v", |t| if t < 0.01 { 0.0 } else { 10.0 * (t - 0.01) });
    assert!(e < 1e-9, "step: {e}");
    assert!(r.events.iter().any(|&t| (t - 0.01).abs() <= 4.0 * f64::EPSILON * 0.01), "the step is an event");
}

/// A step force (4 N at 0.3 s, no offset) on a 2 kg mass: s = (F / 2m) (t − ts)²; a sine
/// force on it: v = (F / (m ω)) (1 − cos ωt).
#[test]
fn sine_and_step_forces_push_a_mass() {
    let model = |src: &str| {
        format!(
            r#"{{"name":"fm","dt":0.01,"t_end":1,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
          "blocks":[{src},{{"id":"M","type":"Mass","m":2}},{{"id":"P","type":"PositionSensor"}},{{"id":"W","type":"SpeedSensor"}},{{"id":"s","type":"scope"}},{{"id":"v","type":"scope"}}],
          "connections":[["P","s"],["W","v"]],
          "links":[["S.flange","M.flange_a"],["P.flange","M.flange_b"],["W.flange","M.flange_b"]]}}"#
        )
    };
    let r = sim(&model(r#"{"id":"S","type":"StepForce","F":4,"startTime":0.3}"#));
    let e = max_err(&r, "s", |t| if t < 0.3 { 0.0 } else { (t - 0.3) * (t - 0.3) });
    assert!(e < 1e-8, "step: {e}");
    let w = 2.0 * std::f64::consts::PI * 2.0;
    let r = sim(&model(r#"{"id":"S","type":"SineForce","F":3,"f":2}"#));
    let e = max_err(&r, "v", |t| 3.0 / (2.0 * w) * (1.0 - (w * t).cos()));
    assert!(e < 1e-8, "sine: {e}");
}

/// A sine torque (0.5 N·m at 1 Hz, phase π/2, from 0.2 s) and a constant 0.1 N·m offset on an
/// inertia of 0.25: w = 0.4 t + (2 / ω) (cos(π/2) − cos(ω (t − ts) + π/2)) after ts; a step torque
/// of 1 N·m at 0.5 s: w = 4 (t − ts).
#[test]
fn sine_and_step_torques_turn_an_inertia() {
    let model = |src: &str| {
        format!(
            r#"{{"name":"tj","dt":0.01,"t_end":2,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
          "blocks":[{src},{{"id":"J","type":"Inertia","J":0.25}},{{"id":"W","type":"AngularSpeedSensor"}},{{"id":"w","type":"scope"}}],
          "connections":[["W","w"]],
          "links":[["S.flange","J.flange_a"],["W.flange","J.flange_b"]]}}"#
        )
    };
    let (ts, w) = (0.2, 2.0 * std::f64::consts::PI);
    let half = std::f64::consts::FRAC_PI_2;
    let r = sim(&model(&format!(r#"{{"id":"S","type":"SineTorque","tau0":0.5,"f":1,"phase":{half},"offset":0.1,"startTime":{ts}}}"#)));
    let e = max_err(&r, "w", |t| 0.4 * t + if t < ts { 0.0 } else { 2.0 / w * (half.cos() - (w * (t - ts) + half).cos()) });
    assert!(e < 1e-8, "sine: {e}");
    let r = sim(&model(r#"{"id":"S","type":"StepTorque","tau0":1,"startTime":0.5}"#));
    let e = max_err(&r, "w", |t| if t < 0.5 { 0.0 } else { 4.0 * (t - 0.5) });
    assert!(e < 1e-8, "step: {e}");
}

/// A fixed-step solver takes the step at the first step on or after its time.
#[test]
fn a_fixed_step_solver_takes_the_step_at_its_step() {
    let r = sim(&RC_STEP.replace("SOLVER", "rk4").replace("0.0137", "0.014"));
    let vs = 0.5 * (1.0 - (-0.014 / 0.01_f64).exp());
    let e = max_err(&r, "v", |t| if t < 0.014 - 1e-12 { 0.5 * (1.0 - (-t / 0.01_f64).exp()) } else { 2.5 - (2.5 - vs) * (-(t - 0.014) / 0.01).exp() });
    assert!(e < 1e-6, "{e}");
}

/// A source that reads `time` in a triggered subsystem is refused with the reason.
#[test]
fn a_time_source_in_a_triggered_subsystem_is_refused() {
    let m = parse_model(
        r#"{"name":"trig","dt":0.001,"t_end":0.01,"solver":"rodas4",
      "blocks":[{"id":"P","type":"pulse","period":0.002},
        {"id":"S","type":"subsystem","control":"triggered","inputs":["trig"],"outputs":["out"],"blocks":[
          {"id":"trig","type":"inport"},{"id":"V","type":"StepVoltage","startTime":0.003},{"id":"R","type":"Resistor"},{"id":"G","type":"Ground"},{"id":"VM","type":"VoltageSensor"},{"id":"out","type":"outport"}],
          "connections":[["VM","out"]],
          "links":[["V.p","R.p"],["R.n","G.p"],["V.n","G.p"],["VM.p","R.p"],["VM.n","G.p"]]},
        {"id":"y","type":"scope"}],
      "connections":[["P","S:1"],["S","y"]]}"#,
    );
    let e = m.and_then(|m| simulate(&m).map(|_| ())).unwrap_err();
    assert!(e.contains("S/V") && e.contains("`time`") && e.contains("triggered subsystem"), "{e}");
}

/// The standard library's StepVoltage and TorqueStep come in as the library's StepVoltage and
/// StepTorque, with their parameters.
#[test]
fn modelica_step_sources_are_imported() {
    let mo = r#"
model Steps
  Modelica.Electrical.Analog.Sources.StepVoltage V(V = 2, offset = 0.5, startTime = 0.01);
  Modelica.Electrical.Analog.Basic.Resistor R(R = 10);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.CurrentSensor A;
  Modelica.Mechanics.Rotational.Sources.TorqueStep T(stepTorque = 1, offsetTorque = 0.5, startTime = 0.02);
  Modelica.Mechanics.Rotational.Components.Inertia J(J = 0.5);
  Modelica.Mechanics.Rotational.Sensors.SpeedSensor W;
equation
  connect(V.p, A.p);
  connect(A.n, R.p);
  connect(R.n, G.p);
  connect(V.n, G.p);
  connect(T.flange, J.flange_a);
  connect(W.flange, J.flange_b);
  annotation(experiment(StopTime = 0.05, Interval = 1e-3));
end Steps;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["solver"] = serde_json::json!("rodas4");
    let blocks = json["blocks"].as_array_mut().unwrap();
    blocks.push(serde_json::json!({"id":"i","type":"scope"}));
    blocks.push(serde_json::json!({"id":"w","type":"scope"}));
    json["connections"].as_array_mut().unwrap().extend([serde_json::json!(["A","i"]), serde_json::json!(["W","w"])]);
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let e = max_err(&r, "i", |t| if t < 0.01 { 0.05 } else { 0.25 });
    assert!(e < 1e-12, "current: {e}");
    let e = max_err(&r, "w", |t| t + if t < 0.02 { 0.0 } else { 2.0 * (t - 0.02) });
    assert!(e < 1e-8, "speed: {e}");
}
