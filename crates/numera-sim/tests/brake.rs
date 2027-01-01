//! Round 16: stick/slip friction that stays sound when its normal force is zero, and the Brake
//! and Clutch built on it, against hand calculations. While stuck the curve parameter is the
//! friction torque itself (scaled by a unit torque), not a fraction of the break-away torque,
//! so the equations keep their rank when that torque is zero; with no normal force the brake
//! is free (no torque) and the clutch open.

use numera_sim::*;

fn sim(json: &str) -> SimResult {
    let m = parse_model(json).unwrap_or_else(|e| panic!("{e}"));
    simulate(&m).unwrap_or_else(|e| panic!("{e}"))
}

fn at(r: &SimResult, s: &str, t: f64) -> f64 {
    let k = r.t.iter().position(|&x| x >= t - 1e-12).unwrap();
    r.signals[s][k]
}

/// The worst difference between a signal and f(t), leaving out the points at events.
fn max_err(r: &SimResult, s: &str, f: impl Fn(f64) -> f64) -> f64 {
    r.t.iter().zip(&r.signals[s]).filter(|(&t, _)| !r.events.contains(&t)).map(|(&t, &y)| (y - f(t)).abs()).fold(0.0, f64::max)
}

/// An inertia (J = 0.5, w0) on a brake (μ = 0.5, cgeo = 0.1 m, fn_max = 100 N: 5 N·m sliding,
/// 5.5 N·m to break away) with a torque TAU on it and the brake's signal from FN.
const BRAKE: &str = r#"{"name":"brake","dt":0.001,"t_end":3,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"J","type":"Inertia","J":0.5,"w0":W0},{"id":"B","type":"Brake","mu":0.5,"peak":1.1,"cgeo":0.1,"fn_max":100},
    {"id":"fn","type":"FN"},{"id":"T","type":"Torque"},{"id":"tau","type":"constant","value":TAU},
    {"id":"W","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
  "connections":[["fn","B"],["tau","T"],["W","w"]],
  "links":[["T.flange","J.flange_a"],["J.flange_b","B.flange_a"],["W.flange","B.flange_b"]]}"#;

fn brake(w0: f64, tau: f64, fn_block: &str) -> SimResult {
    sim(&BRAKE.replace("W0", &w0.to_string()).replace("TAU", &tau.to_string()).replace(r#""type":"FN""#, fn_block))
}

/// Full force on a shaft at 10 rad/s: it slows at 5 / 0.5 = 10 rad/s² and is held from 1 s.
#[test]
fn a_brake_stops_a_shaft_and_holds_it() {
    let r = brake(10.0, 0.0, r#""type":"constant","value":1"#);
    let e = max_err(&r, "w", |t| if t < 1.0 { 10.0 - 10.0 * t } else { 0.0 });
    assert!(e < 1e-7, "{e}");
}

/// No normal force: the brake is free, whether the shaft turns (it keeps its speed) or stands
/// with a torque on it (it speeds up at τ / J) — the equations stay sound at fn = 0.
#[test]
fn a_brake_without_normal_force_is_free() {
    let r = brake(10.0, 0.0, r#""type":"constant","value":0"#);
    assert!(max_err(&r, "w", |_| 10.0) < 1e-9);
    let r = brake(0.0, 1.0, r#""type":"constant","value":0"#);
    assert!(max_err(&r, "w", |t| 2.0 * t) < 1e-8);
    // a negative signal is no force either
    let r = brake(0.0, 1.0, r#""type":"constant","value":-0.3"#);
    assert!(max_err(&r, "w", |t| 2.0 * t) < 1e-8);
}

/// Held with full force, a torque below the break-away torque (5 < 5.5 N·m) does not turn the
/// shaft; one above it (6 N·m) turns it against the sliding torque, at (6 − 5) / 0.5 rad/s².
#[test]
fn a_held_brake_breaks_away_above_its_static_torque() {
    let r = brake(0.0, 5.0, r#""type":"constant","value":1"#);
    assert!(max_err(&r, "w", |_| 0.0) < 1e-12);
    let r = brake(0.0, 6.0, r#""type":"constant","value":1"#);
    assert!(max_err(&r, "w", |t| 2.0 * t) < 1e-8);
}

/// The force comes on at 0.5 s (a step from 0 to 0.4: 2 N·m sliding) on a free-running shaft
/// at 10 rad/s: free until then, then slowing at 4 rad/s² until it stops at 3 s.
#[test]
fn a_brake_applied_while_turning() {
    let r = sim(&BRAKE.replace("W0", "10").replace("TAU", "0").replace(r#""type":"FN""#, r#""type":"step","time":0.5,"before":0,"after":0.4"#).replace(r#""t_end":3"#, r#""t_end":4"#));
    let e = max_err(&r, "w", |t| if t < 0.5 { 10.0 } else if t < 3.0 { 10.0 - 4.0 * (t - 0.5) } else { 0.0 });
    assert!(e < 1e-7, "{e}");
}

/// A brake released: held with a 1 N·m torque on it until the force goes at 1 s, then free.
#[test]
fn a_brake_released_lets_the_shaft_go() {
    let r = brake(0.0, 1.0, r#""type":"step","time":1,"before":1,"after":0"#);
    let e = max_err(&r, "w", |t| if t < 1.0 { 0.0 } else { 2.0 * (t - 1.0) });
    assert!(e < 1e-8, "{e}");
}

/// Two inertias (1 kg·m² each, at 10 and 0 rad/s) through a clutch with full force (5 N·m
/// sliding): one slows and the other speeds up at 5 rad/s² until both turn at 5 rad/s at 1 s,
/// then they stay together. Open (no force), they keep their speeds.
#[test]
fn a_clutch_brings_two_shafts_together() {
    let model = |f: f64| {
        format!(
            r#"{{"name":"clutch","dt":0.001,"t_end":2,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
          "blocks":[{{"id":"J1","type":"Inertia","J":1,"w0":10}},{{"id":"K","type":"Clutch","mu":0.5,"cgeo":0.1,"fn_max":100}},{{"id":"J2","type":"Inertia","J":1}},
            {{"id":"fn","type":"constant","value":{f}}},{{"id":"W1","type":"AngularSpeedSensor"}},{{"id":"W2","type":"AngularSpeedSensor"}},{{"id":"w1","type":"scope"}},{{"id":"w2","type":"scope"}}],
          "connections":[["fn","K"],["W1","w1"],["W2","w2"]],
          "links":[["J1.flange_b","K.flange_a"],["K.flange_b","J2.flange_a"],["W1.flange","J1.flange_a"],["W2.flange","J2.flange_b"]]}}"#
        )
    };
    let r = sim(&model(1.0));
    assert!(max_err(&r, "w1", |t| if t < 1.0 { 10.0 - 5.0 * t } else { 5.0 }) < 1e-7);
    assert!(max_err(&r, "w2", |t| if t < 1.0 { 5.0 * t } else { 5.0 }) < 1e-7);
    let r = sim(&model(0.0));
    assert!(max_err(&r, "w1", |_| 10.0) < 1e-9 && max_err(&r, "w2", |_| 0.0) < 1e-9);
    assert!((at(&r, "w1", 1.5) - 10.0).abs() < 1e-9);
}

/// Friction with no break-away force at all (F_s = F_c = 0) used to leave the stuck equations
/// without a solution; now a mass on it is simply free.
#[test]
fn friction_of_zero_is_no_friction() {
    let r = sim(r#"{"name":"nofric","dt":0.01,"t_end":1,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
      "blocks":[{"id":"M","type":"Mass","m":2},{"id":"Fr","type":"Friction","F_s":0,"F_c":0},{"id":"X","type":"Fixed"},{"id":"F","type":"Force"},{"id":"f","type":"constant","value":1},
        {"id":"V","type":"SpeedSensor"},{"id":"v","type":"scope"}],
      "connections":[["f","F"],["V","v"]],
      "links":[["F.flange","M.flange_a"],["M.flange_b","Fr.flange_b"],["Fr.flange_a","X.flange"],["V.flange","M.flange_a"]]}"#);
    assert!(max_err(&r, "v", |t| 0.5 * t) < 1e-8);
}
