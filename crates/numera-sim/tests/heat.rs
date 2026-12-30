//! The `heat1d` block: against the heat equation's exact solutions, its energy balance, its
//! outputs at points, linearization and its errors (the C is checked in `sil.rs`).

use numera_sim::engine::Compiled;
use numera_sim::linearize::{initial_op, linearize, LinOptions};
use numera_sim::model::{LinKind, LinPoint};
use numera_sim::*;

fn model(heat: &str, inputs: &str, extra: &str, t_end: f64, solver: &str) -> Model {
    try_model(heat, inputs, extra, t_end, solver).unwrap()
}

fn try_model(heat: &str, inputs: &str, extra: &str, t_end: f64, solver: &str) -> Result<Model, String> {
    parse_model(&format!(
        r#"{{"name":"heat","dt":0.001,"t_end":{t_end},"solver":"{solver}","blocks":[{inputs},
        {{"id":"h","type":"heat1d",{heat}}},{{"id":"T","type":"outport"}}{extra}],
        "connections":[["a","h:1"],["b","h:2"],["h","T"]{conn}]}}"#,
        conn = if heat.contains("\"source\":true") { r#",["q","h:3"]"# } else { "" }
    ))
}

fn last(r: &SimResult, name: &str) -> f64 {
    *r.signals[name].last().unwrap()
}

#[test]
fn temperatures_at_both_ends_settle_to_a_straight_line() {
    let m = model(r#""length":2,"nodes":9,"k":3,"rho":2,"cp":0.5"#, r#"{"id":"a","type":"constant","value":10},{"id":"b","type":"constant","value":30}"#, "", 20.0, "dopri45");
    let r = simulate(&m).unwrap();
    for i in 0..9 {
        let want = 10.0 + 20.0 * i as f64 / 8.0;
        assert!((last(&r, &format!("T[{}]", i + 1)) - want).abs() < 1e-4, "node {i}: {} against {want}", last(&r, &format!("T[{}]", i + 1)));
    }
    // the ends are the inputs themselves, from the start
    assert_eq!(r.signals["T[1]"][0], 10.0);
    assert_eq!(r.signals["T[9]"][0], 30.0);
}

#[test]
fn the_first_mode_decays_at_the_heat_equations_rate() {
    // T(x, 0) = sin(πx/L), ends at 0: T(L/2, t) = exp(−α π² t / L²), α = k/(ρ cp)
    let (n, len, alpha) = (41usize, 1.0, 0.5);
    let t0: Vec<String> = (0..n).map(|i| format!("{}", (std::f64::consts::PI * i as f64 / (n - 1) as f64).sin())).collect();
    let heat = format!(r#""length":{len},"nodes":{n},"k":1,"rho":1,"cp":2,"t0":[{}],"points":[0.5]"#, t0.join(","));
    let zero = r#"{"id":"a","type":"constant","value":0},{"id":"b","type":"constant","value":0}"#;
    for solver in ["rodas4", "rk4"] {
        let mut m = model(&heat, zero, "", 0.4, solver);
        // 41 nodes are stiff: rk4 needs dt ≤ 2.785·h²/(4α) = 8.7e-4
        m.dt = 2e-4;
        let r = simulate(&m).unwrap();
        let k = std::f64::consts::PI.powi(2) * alpha / (len * len);
        // the scheme's own rate is (4α/h²)·sin²(πh/2L): within (πh)²/12 of the exact one
        let h = len / (n - 1) as f64;
        let k_disc = 4.0 * alpha / (h * h) * (std::f64::consts::PI * h / (2.0 * len)).sin().powi(2);
        for (t, v) in r.t.iter().zip(&r.signals["T"]).step_by(100) {
            assert!((v - (-k_disc * t).exp()).abs() < 2e-6, "{solver} at {t}: {v} against {}", (-k_disc * t).exp());
            assert!((v - (-k * t).exp()).abs() < 1e-3, "{solver} at {t}: {v} against the PDE's {}", (-k * t).exp());
        }
    }
}

#[test]
fn heat_flows_in_through_flux_ends_and_the_source_without_loss() {
    // both ends fluxes (2 in at the left, 0.5 out at the right) and a source of 1 W/m³ over
    // L = 1.5: the energy ρ·cp·Σ Vᵢ·Tᵢ grows by 2 − 0.5 + 1.5 = 3 per second
    let (n, len, rho, cp) = (7usize, 1.5, 2.0, 3.0);
    let heat = format!(r#""length":{len},"nodes":{n},"rho":{rho},"cp":{cp},"left":"flux","right":"flux","source":true,"t0":20"#);
    let ins = r#"{"id":"a","type":"constant","value":2},{"id":"b","type":"constant","value":-0.5},{"id":"q","type":"constant","value":1}"#;
    let r = simulate(&model(&heat, ins, "", 2.0, "rk4")).unwrap();
    let h = len / (n - 1) as f64;
    let energy = |s: usize| -> f64 { (0..n).map(|i| rho * cp * if i == 0 || i == n - 1 { h / 2.0 } else { h } * r.signals[&format!("T[{}]", i + 1)][s]).sum() };
    let e0 = energy(0);
    for s in (0..r.t.len()).step_by(100) {
        assert!((energy(s) - e0 - 3.0 * r.t[s]).abs() < 1e-9, "at {}: {} against {}", r.t[s], energy(s) - e0, 3.0 * r.t[s]);
    }
    // more heat comes in at the left, so it is warmer there
    assert!(last(&r, "T[1]") > last(&r, &format!("T[{n}]")));
}

#[test]
fn outputs_at_points_interpolate_and_a_temperature_end_feeds_through() {
    let heat = r#""length":1,"nodes":5,"right":"flux","t0":[0,1,2,3,4],"points":[0,0.125,1]"#;
    let ins = r#"{"id":"a","type":"sine","amplitude":3,"frequency":2},{"id":"b","type":"constant","value":0}"#;
    let m = model(heat, ins, "", 0.5, "rk4");
    let r = simulate(&m).unwrap();
    // point 0 is the left temperature, the input itself at every time
    for (s, t) in r.t.iter().enumerate() {
        assert!((r.signals["T[1]"][s] - 3.0 * (2.0 * std::f64::consts::PI * 2.0 * t).sin()).abs() < 1e-12);
    }
    // at the start, 0.125 lies halfway between nodes 0 (the input, 0 at t = 0) and 1 (1): 0.5
    assert!((r.signals["T[2]"][0] - 0.5).abs() < 1e-12);
    assert_eq!(r.signals["T[3]"][0], 4.0);
}

#[test]
fn it_linearizes_to_its_own_state_space_system() {
    // ends at temperatures a and b, output at the middle: the DC gain from each end is 1/2,
    // and the poles are the scheme's −(4α/h²)·sin²(jπ/2(n−1)), j = 1 … n − 2
    let mut m = model(r#""length":1,"nodes":6,"k":2,"points":[0.5]"#, r#"{"id":"a","type":"constant","value":0},{"id":"b","type":"constant","value":0}"#, "", 1.0, "rk4");
    m.linearization = vec![
        LinPoint { signal: "a".into(), kind: LinKind::Input },
        LinPoint { signal: "b".into(), kind: LinKind::Input },
        LinPoint { signal: "h".into(), kind: LinKind::Output },
    ];
    let c = Compiled::new(&m).unwrap();
    let r = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    assert!(r.notes.iter().all(|n| !n.contains("finite differences")), "{:?}", r.notes);
    assert_eq!(r.states.len(), 4);
    let dc = r.sys.dcgain().unwrap();
    assert!((dc.data[0] - 0.5).abs() < 1e-12 && (dc.data[1] - 0.5).abs() < 1e-12, "{dc:?}");
    let mut poles: Vec<f64> = r.sys.poles().unwrap().into_iter().map(|p| p.0).collect();
    poles.sort_by(f64::total_cmp);
    let h: f64 = 0.2;
    let mut want: Vec<f64> = (1..5).map(|j| -(4.0 * 2.0 / (h * h)) * (j as f64 * std::f64::consts::PI / 10.0).sin().powi(2)).collect();
    want.sort_by(f64::total_cmp);
    for (p, w) in poles.iter().zip(&want) {
        assert!((p - w).abs() < 1e-9 * w.abs(), "{poles:?} against {want:?}");
    }
}

#[test]
fn bad_settings_are_errors_that_say_what_is_wrong() {
    let ins = r#"{"id":"a","type":"constant","value":0},{"id":"b","type":"constant","value":0}"#;
    for (heat, want) in [
        (r#""nodes":2"#, "at least 3 nodes"),
        (r#""nodes":4,"t0":[1,2]"#, "one per node (4)"),
        (r#""length":2,"points":[2.5]"#, "outside the rod"),
        (r#""k":0"#, "k must be > 0"),
        (r#""left":"insulated""#, "unknown variant"),
        (r#""nodes":41"#, "stable only up to dt = 0.0004"),
    ] {
        let e = try_model(heat, ins, "", 0.1, "rk4").and_then(|m| simulate(&m).map(|_| String::new())).unwrap_err();
        assert!(e.contains(want), "{heat}: {e}");
    }
}

#[test]
fn the_heat_rod_example_heats_its_left_end_and_holds_its_right_one() {
    let m = load_model(&format!("{}/../../examples/heat_rod.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let r = simulate(&m).unwrap();
    let at = |name: &str, t: f64| r.signals[name][r.t.iter().position(|x| (x - t).abs() < 1e-9).unwrap()];
    // heated for 300 s: the left end warms most, the far end stays at 20 °C
    assert!(at("T[1]", 300.0) > at("T[2]", 300.0) && at("T[2]", 300.0) > at("T[3]", 300.0) && at("T[3]", 300.0) > 20.0);
    assert_eq!(at("T[4]", 300.0), 20.0);
    // and it cools again between the pulses
    assert!(at("T[1]", 1199.0) < at("T[1]", 300.0));
}
