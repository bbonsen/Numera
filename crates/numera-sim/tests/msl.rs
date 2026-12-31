//! Round 15's Modelica Standard Library components against hand calculations: a Zener diode,
//! a conductor with potential and power sensors, a flexible coupling, bearing friction,
//! speed-dependent loads, and a thermal resistor with a fixed heat flow.

use numera_sim::*;

fn sim(json: &str) -> SimResult {
    let m = parse_model(json).unwrap_or_else(|e| panic!("{e}"));
    simulate(&m).unwrap_or_else(|e| panic!("{e}"))
}

fn last(r: &SimResult, s: &str) -> f64 {
    *r.signals[s].last().unwrap()
}

/// The worst difference between a signal and f(t).
fn max_err(r: &SimResult, s: &str, f: impl Fn(f64) -> f64) -> f64 {
    r.t.iter().zip(&r.signals[s]).map(|(&t, &y)| (y - f(t)).abs()).fold(0.0, f64::max)
}

const ZENER: &str = r#"{"name":"zener","dt":0.001,"t_end":0.01,"solver":"rodas4",
  "blocks":[{"id":"V","type":"ConstantVoltage","V":VS},{"id":"R","type":"Resistor","R":1000},{"id":"Z","type":"ZDiode","Vz":5.1,"Vf":0.6},
    {"id":"G","type":"Ground"},{"id":"VM","type":"VoltageSensor"},{"id":"v","type":"scope"}],
  "connections":[["VM","v"]],
  "links":[["V.p","R.p"],["R.n","Z.n"],["Z.p","G.p"],["V.n","G.p"],["VM.p","R.n"],["VM.n","G.p"]]}"#;

/// A Zener diode across the output of a 1 kΩ resistor, its cathode up: 12 V puts it into
/// breakdown (the output is Vz plus Ron times the current), 3 V leaves it blocking (a divider
/// with its leakage), and −12 V makes it conduct forward (the output is −Vf).
#[test]
fn a_zener_diode_clamps_blocks_and_conducts() {
    let (ron, goff, vz, vf) = (1e-5, 1e-5, 5.1, 0.6);
    // breakdown: v = Vz + Ron i_z (the cathode is the node), i = (12 − v) / R less the leak
    let v = last(&sim(&ZENER.replace("VS", "12")), "v");
    let i = (12.0 - v) / 1000.0;
    assert!((v - (vz + ron * (i - goff * vz))).abs() < 1e-9, "breakdown: {v}");
    // blocking: a leak of Goff times the diode's voltage (−v), as for the plain diode
    let v = last(&sim(&ZENER.replace("VS", "3")), "v");
    let want = 3.0 / (1.0 + 1000.0 * goff);
    assert!((v - want).abs() < 1e-9, "blocking: {v}, expected {want}");
    // forward: −v = Vf + Ron i
    let v = last(&sim(&ZENER.replace("VS", "-12")), "v");
    let i = (-12.0 - v) / 1000.0;
    assert!((-v - (vf + ron * (-i - goff * vf))).abs() < 1e-9, "forward: {v}");
}

/// 10 V across a 0.5 S conductor: the potential sensor reads 10 V and the power sensor 50 W.
#[test]
fn a_conductor_with_potential_and_power_sensors() {
    let r = sim(r#"{"name":"power","dt":0.01,"t_end":0.1,"solver":"rk4",
      "blocks":[{"id":"V","type":"ConstantVoltage","V":10},{"id":"G","type":"Conductor","G":0.5},{"id":"GND","type":"Ground"},
        {"id":"PS","type":"PowerSensor"},{"id":"PH","type":"PotentialSensor"},{"id":"p","type":"scope"},{"id":"phi","type":"scope"}],
      "connections":[["PS","p"],["PH","phi"]],
      "links":[["V.p","PS.pc"],["PS.nc","G.p"],["G.n","GND.p"],["V.n","GND.p"],["PS.pv","G.p"],["PS.nv","GND.p"],["PH.p","G.p"]]}"#);
    assert!((last(&r, "p") - 50.0).abs() < 1e-9 && (last(&r, "phi") - 10.0).abs() < 1e-12);
}

/// An inertia (J = 1) on a flexible coupling (c = 100, d = 2) to a fixed shaft, set spinning at
/// 1 rad/s: a damped oscillator, φ = (w0/ωd) e^(−ζ ωn t) sin(ωd t) with ωn = 10, ζ = 0.1.
#[test]
fn a_flexible_coupling_is_a_damped_oscillator() {
    let r = sim(r#"{"name":"coupling","dt":0.001,"t_end":3,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"J","type":"Inertia","J":1,"w0":1},{"id":"K","type":"RotationalSpringDamper","c":100,"d":2},{"id":"F","type":"RotationalFixed"},
        {"id":"A","type":"AngleSensor"},{"id":"phi","type":"scope"}],
      "connections":[["A","phi"]],
      "links":[["J.flange_b","K.flange_a"],["K.flange_b","F.flange"],["A.flange","J.flange_a"]]}"#);
    let (wn, zeta) = (10.0_f64, 0.1_f64);
    let wd = wn * (1.0 - zeta * zeta).sqrt();
    let e = max_err(&r, "phi", |t| (1.0 / wd) * (-zeta * wn * t).exp() * (wd * t).sin());
    assert!(e < 1e-7, "{e}");
}

/// An inertia (J = 1) spinning at 10 rad/s against bearing friction (τc = 0.8) to a fixed
/// shaft: it slows at 0.8 rad/s² and sticks at 12.5 s. A torque below the break-away torque
/// (0.5 < τs = 1) does not move a stuck one.
#[test]
fn bearing_friction_slows_an_inertia_and_holds_it() {
    let r = sim(r#"{"name":"bearing","dt":0.001,"t_end":15,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"J","type":"Inertia","J":1,"w0":10},{"id":"B","type":"RotationalFriction","tau_s":1,"tau_c":0.8},{"id":"F","type":"RotationalFixed"},
        {"id":"W","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
      "connections":[["W","w"]],
      "links":[["J.flange_b","B.flange_a"],["B.flange_b","F.flange"],["W.flange","J.flange_a"]]}"#);
    let e = max_err(&r, "w", |t| (10.0 - 0.8 * t).max(0.0));
    assert!(e < 1e-6, "{e}");
    let r = sim(r#"{"name":"held","dt":0.001,"t_end":2,"solver":"rodas4",
      "blocks":[{"id":"u","type":"constant","value":0.5},{"id":"T","type":"Torque"},{"id":"J","type":"Inertia","J":1},
        {"id":"B","type":"RotationalFriction","tau_s":1,"tau_c":0.8},{"id":"F","type":"RotationalFixed"},{"id":"W","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
      "connections":[["u","T"],["W","w"]],
      "links":[["T.flange","J.flange_a"],["J.flange_b","B.flange_a"],["B.flange_b","F.flange"],["W.flange","J.flange_a"]]}"#);
    assert!(r.signals["w"].iter().all(|w| w.abs() < 1e-12), "held");
}

/// An inertia (J = 1) coasting from 100 rad/s against a load of 1 N·m at 100 rad/s:
/// proportional to the speed, w = 100 e^(−t/100); with its square, w = 10⁴ / (100 + t).
#[test]
fn speed_dependent_loads_slow_an_inertia() {
    let json = r#"{"name":"load","dt":0.01,"t_end":50,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"J","type":"Inertia","J":1,"w0":100},{"id":"L","type":"LOAD","tau_nominal":-1,"w_nominal":100},
        {"id":"W","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
      "connections":[["W","w"]],
      "links":[["J.flange_b","L.flange"],["W.flange","J.flange_a"]]}"#;
    let r = sim(&json.replace("LOAD", "LinearSpeedDependentTorque"));
    let e = max_err(&r, "w", |t| 100.0 * (-t / 100.0).exp());
    assert!(e < 1e-6, "linear: {e}");
    let r = sim(&json.replace("LOAD", "QuadraticSpeedDependentTorque"));
    let e = max_err(&r, "w", |t| 1e4 / (100.0 + t));
    assert!(e < 1e-6, "quadratic: {e}");
}

/// 10 W into a heat capacity (C = 100 J/K, from 300 K) behind a 2 K/W resistance to 300 K
/// surroundings: T = 300 + 20 (1 − e^(−t/200)); the relative sensor reads T − 300.
#[test]
fn a_thermal_resistor_with_a_fixed_heat_flow() {
    let r = sim(r#"{"name":"thermal","dt":0.5,"t_end":600,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"Q","type":"FixedHeatFlow","Q_flow":10},{"id":"C","type":"HeatCapacitor","C":100,"T0":300},
        {"id":"R","type":"ThermalResistor","R":2},{"id":"A","type":"FixedTemperature","T":300},
        {"id":"S","type":"RelativeTemperatureSensor"},{"id":"dT","type":"scope"}],
      "connections":[["S","dT"]],
      "links":[["Q.port","C.port"],["C.port","R.port_a"],["R.port_b","A.port"],["S.port_a","C.port"],["S.port_b","A.port"]]}"#);
    let e = max_err(&r, "dT", |t| 20.0 * (1.0 - (-t / 200.0).exp()));
    assert!(e < 1e-6, "{e}");
}
