//! Components added after the first libraries: the ideal op-amp, the ideal transformer, the
//! variable resistor and the speed sources, checked against exact answers.

use numera_sim::*;

fn run(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

/// An inverting amplifier: v_out = -(R2 / R1) v_in, and an integrator: v_out = -(1 / RC) ∫ v_in.
#[test]
fn ideal_opamp_amplifies_and_integrates() {
    let r = run(r#"{"name":"amp","dt":0.001,"t_end":0.5,"solver":"rodas4","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"u","type":"sine","amplitude":0.3,"frequency":5},{"id":"src","type":"SignalVoltage"},{"id":"G","type":"Ground"},
        {"id":"R1","type":"Resistor","R":1000},{"id":"R2","type":"Resistor","R":10000},{"id":"op","type":"IdealOpAmp"},
        {"id":"RL","type":"Resistor","R":500},{"id":"vm","type":"VoltageSensor"},{"id":"y","type":"scope"},{"id":"x","type":"scope"}],
      "connections":[["u","src"],["vm","y"],["u","x"]],
      "links":[["src.p","R1.p"],["src.n","G.p"],["R1.n","op.in_n"],["R2.p","op.in_n"],["R2.n","op.out"],["op.in_p","G.p"],
        ["RL.p","op.out"],["RL.n","G.p"],["vm.p","op.out"],["vm.n","G.p"]]}"#);
    for k in 0..r.t.len() {
        assert!((r.signals["y"][k] + 10.0 * r.signals["x"][k]).abs() < 1e-9, "t = {}", r.t[k]);
    }
    let r = run(r#"{"name":"int","dt":0.001,"t_end":0.01,"solver":"rodas4","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"V","type":"ConstantVoltage","V":1},{"id":"G","type":"Ground"},{"id":"R","type":"Resistor","R":1000},
        {"id":"C","type":"Capacitor","C":1e-6,"v0":0},{"id":"op","type":"IdealOpAmp"},{"id":"vm","type":"VoltageSensor"},{"id":"y","type":"scope"}],
      "connections":[["vm","y"]],
      "links":[["V.p","R.p"],["V.n","G.p"],["R.n","op.in_n"],["C.p","op.in_n"],["C.n","op.out"],["op.in_p","G.p"],["vm.p","op.out"],["vm.n","G.p"]]}"#);
    for k in 0..r.t.len() {
        assert!((r.signals["y"][k] + 1000.0 * r.t[k]).abs() < 1e-7, "t = {}: {}", r.t[k], r.signals["y"][k]);
    }
}

/// A transformer with turns ratio 2 feeding a resistor: v2 = v1 / 2 and i1 = i2 / 2.
#[test]
fn ideal_transformer_steps_down() {
    let r = run(r#"{"name":"tr","dt":0.001,"t_end":0.2,"solver":"rodas4","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"u","type":"sine","amplitude":10,"frequency":50},{"id":"src","type":"SignalVoltage"},{"id":"G1","type":"Ground"},{"id":"G2","type":"Ground"},
        {"id":"T","type":"IdealTransformer","n":2},{"id":"am","type":"CurrentSensor"},{"id":"RL","type":"Resistor","R":100},
        {"id":"vm","type":"VoltageSensor"},{"id":"v2","type":"scope"},{"id":"i1","type":"scope"},{"id":"x","type":"scope"}],
      "connections":[["u","src"],["vm","v2"],["am","i1"],["u","x"]],
      "links":[["src.p","am.p"],["am.n","T.p1"],["src.n","G1.p"],["T.n1","G1.p"],["T.p2","RL.p"],["RL.n","G2.p"],["T.n2","G2.p"],["vm.p","T.p2"],["vm.n","G2.p"]]}"#);
    for k in 0..r.t.len() {
        let u = r.signals["x"][k];
        assert!((r.signals["v2"][k] - u / 2.0).abs() < 1e-9, "t = {}", r.t[k]);
        assert!((r.signals["i1"][k] - u / 2.0 / 100.0 / 2.0).abs() < 1e-9, "t = {}", r.t[k]);
    }
}

/// A variable resistor stepped from 5 to 10 Ω on 10 V: 2 A, then 1 A.
#[test]
fn variable_resistor_follows_its_signal() {
    let r = run(r#"{"name":"vr","dt":0.01,"t_end":1,"solver":"rodas4",
      "blocks":[{"id":"V","type":"ConstantVoltage","V":10},{"id":"G","type":"Ground"},{"id":"Rs","type":"step","time":0.5,"before":5,"after":10},
        {"id":"R","type":"VariableResistor"},{"id":"am","type":"CurrentSensor"},{"id":"i","type":"scope"}],
      "connections":[["Rs","R"],["am","i"]],
      "links":[["V.p","am.p"],["am.n","R.p"],["R.n","G.p"],["V.n","G.p"]]}"#);
    for (k, &t) in r.t.iter().enumerate() {
        if (t - 0.5).abs() > 1e-9 {
            assert!((r.signals["i"][k] - if t < 0.5 { 2.0 } else { 1.0 }).abs() < 1e-9, "t = {t}: {}", r.signals["i"][k]);
        }
    }
}

/// Speed sources driving a mass and an inertia with a ramp of speed, followed through their
/// first-order filter (time constant τ = 1 / (2π f_crit)): the acceleration is 1 − e^(−t/τ)
/// times the ramp's slope, the force and torque m a and J α, the position its double integral.
#[test]
fn speed_sources_drive_their_loads() {
    let r = run(r#"{"name":"drive","dt":0.01,"t_end":1,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"ramp","type":"ramp","slope":1},{"id":"src","type":"SpeedSource","s0":0.5,"f_crit":10},{"id":"fs","type":"ForceSensor"},{"id":"m","type":"Mass","m":3,"s0":0.5},
        {"id":"ps","type":"PositionSensor"},{"id":"wr","type":"ramp","slope":2},{"id":"rsrc","type":"AngularSpeedSource","f_crit":10},{"id":"ts","type":"TorqueSensor"},
        {"id":"J","type":"Inertia","J":0.25},{"id":"as","type":"AngleSensor"},{"id":"f","type":"scope"},{"id":"s","type":"scope"},{"id":"tau","type":"scope"},{"id":"phi","type":"scope"}],
      "connections":[["ramp","src"],["fs","f"],["ps","s"],["wr","rsrc"],["ts","tau"],["as","phi"]],
      "links":[["src.flange","fs.flange_a"],["fs.flange_b","m.flange_a"],["ps.flange","m.flange_b"],["rsrc.flange","ts.flange_a"],["ts.flange_b","J.flange_a"],["as.flange","J.flange_b"]]}"#);
    let tc = 1.0 / (2.0 * std::f64::consts::PI * 10.0);
    // the double integral of a ramp of slope 1 through the filter, from rest
    let pos = |t: f64| 0.5 * t * t - tc * t + tc * tc * (1.0 - (-t / tc).exp());
    let acc = |t: f64| 1.0 - (-t / tc).exp();
    for k in 0..r.t.len() {
        let t = r.t[k];
        assert!((r.signals["s"][k] - (0.5 + pos(t))).abs() < 1e-7, "t = {t}: s {}", r.signals["s"][k]);
        assert!((r.signals["phi"][k] - 2.0 * pos(t)).abs() < 1e-7, "t = {t}: phi");
        assert!((r.signals["f"][k].abs() - 3.0 * acc(t)).abs() < 1e-6, "t = {t}: f {}", r.signals["f"][k]);
        assert!((r.signals["tau"][k].abs() - 0.25 * 2.0 * acc(t)).abs() < 1e-6, "t = {t}: tau {}", r.signals["tau"][k]);
    }
}
