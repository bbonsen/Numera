//! Solver tests against analytic or reference solutions: adaptive and stiff solvers,
//! zero-crossing events, multirate discrete blocks and subsystems.

use numera_sim::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

fn at(r: &SimResult, sig: &str, t: f64) -> f64 {
    let k = r.t.iter().rposition(|&x| (x - t).abs() < 1e-9).unwrap_or_else(|| panic!("no sample at t = {t}"));
    r.signals[sig][k]
}

#[test]
fn dopri45_harmonic_oscillator_matches_analytic() {
    // x'' = -w² x, x(0) = 1  =>  x = cos(w t)
    let r = sim(r#"{"name":"osc","dt":0.05,"t_end":10,"solver":"dopri45","rtol":1e-9,"atol":1e-12,
      "blocks":[{"id":"v","type":"integrator"},{"id":"x","type":"integrator","x0":1},
                {"id":"w2","type":"gain","k":-4},{"id":"y","type":"outport"}],
      "connections":[["x","w2"],["w2","v"],["v","x"],["x","y"]]}"#);
    assert_eq!(r.t.len(), 201);
    for (t, v) in r.t.iter().zip(&r.signals["y"]) {
        assert!((v - (2.0 * t).cos()).abs() < 1e-7, "t={t}: {v}");
    }
    // far fewer steps than output points: the step size adapts
    assert!(r.stats.steps < 600, "{:?}", r.stats);
}

#[test]
fn dopri45_tolerance_controls_error() {
    let model = |rtol: f64| {
        format!(
            r#"{{"name":"lag","dt":0.1,"t_end":3,"solver":"ode45","rtol":{rtol},"atol":1e-14,
          "blocks":[{{"id":"u","type":"sine","frequency":0.5}},{{"id":"g","type":"transfer_fn","num":[1],"den":[0.2,1]}},{{"id":"y","type":"outport"}}],
          "connections":[["u","g"],["g","y"]]}}"#
        )
    };
    // exact response of 1/(τs+1) to sin(ωt), x(0) = 0
    let (tau, w) = (0.2f64, std::f64::consts::PI);
    let exact = |t: f64| {
        let d = 1.0 + (w * tau).powi(2);
        ((w * t).sin() - w * tau * (w * t).cos() + w * tau * (-t / tau).exp()) / d
    };
    let err = |rtol: f64| {
        let r = sim(&model(rtol));
        r.t.iter().zip(&r.signals["y"]).map(|(t, v)| (v - exact(*t)).abs()).fold(0.0, f64::max)
    };
    let (e1, e2) = (err(1e-4), err(1e-9));
    assert!(e1 < 1e-3 && e2 < 1e-8, "{e1} {e2}");
    assert!(e2 < e1 / 100.0);
}

/// x' = -1000 (x - cos t) - sin t, x(0) = 1, has the exact solution x = cos t.
const STIFF: &str = r#"{"name":"stiff","dt":0.1,"t_end":30,"solver":"SOLVER","rtol":1e-3,"atol":1e-6,
  "blocks":[{"id":"cos","type":"sine","frequency":0.15915494309189535,"phase":1.5707963267948966},
            {"id":"sin","type":"sine","frequency":0.15915494309189535},
            {"id":"e","type":"sum","signs":"+-"},{"id":"k","type":"gain","k":1000},
            {"id":"d","type":"sum","signs":"+-"},{"id":"x","type":"integrator","x0":1},{"id":"y","type":"outport"}],
  "connections":[["cos","e:1"],["x","e:2"],["e","k"],["k","d:1"],["sin","d:2"],["d","x"],["x","y"]]}"#;

/// x'' = -4x, x(0) = 1: x = cos 2t.
const OSCILLATOR: &str = r#"{"name":"osc","dt":0.05,"t_end":20,"solver":"dopri45","rtol":RTOL,"atol":1e-12,
  "blocks":[{"id":"v","type":"integrator"},{"id":"x","type":"integrator","x0":1},
            {"id":"w2","type":"gain","k":-4},{"id":"y","type":"outport"}],
  "connections":[["x","w2"],["w2","v"],["v","x"],["x","y"]]}"#;

#[test]
fn adaptive_solvers_limit_steps_so_dense_output_meets_tolerance() {
    // Rodas4 takes very long steps here at rtol 1e-3; without the automatic cap from the
    // dense-output error, grid points between steps were off by 0.16.
    for solver in ["rodas4", "rosenbrock"] {
        let r = sim(&STIFF.replace("SOLVER", solver));
        let max_err = r.t.iter().zip(&r.signals["y"]).map(|(t, v)| (v - t.cos()).abs()).fold(0.0, f64::max);
        assert!(max_err < 3e-3, "{solver}: grid error {max_err} ({:?})", r.stats);
        assert!(r.stats.dense_rejected > 0 && r.stats.dense_rejected < 50, "{solver}: {:?}", r.stats);
    }
    // dopri45 too: the check costs one evaluation per step and stays within the tolerance
    let r = sim(&OSCILLATOR.replace("RTOL", "1e-3"));
    let max_err = r.t.iter().zip(&r.signals["y"]).map(|(t, v)| (v - (2.0 * t).cos()).abs()).fold(0.0, f64::max);
    assert!(max_err < 1e-2, "dopri45: grid error {max_err} ({:?})", r.stats);
    assert!(r.stats.rhs_evals <= 8 * (r.stats.steps + r.stats.rejected) + 2, "{:?}", r.stats);
    // the cap relaxes again and does not cause repeated rejections
    let r = sim(&ROBERTSON.replace("SOLVER", "rosenbrock").replace("RTOL", "1e-4").replace("1e-12", "1e-9"));
    assert!(r.stats.rejected < 20 && r.stats.steps < 200, "{:?}", r.stats);
}

#[test]
fn rosenbrock_solves_stiff_problem_with_few_steps() {
    let ros = sim(&STIFF.replace("SOLVER", "rosenbrock"));
    for (t, v) in ros.t.iter().zip(&ros.signals["y"]) {
        assert!((v - t.cos()).abs() < 1e-3, "t={t}: {v}");
    }
    let dp = sim(&STIFF.replace("SOLVER", "dopri45"));
    for (t, v) in dp.t.iter().zip(&dp.signals["y"]) {
        assert!((v - t.cos()).abs() < 1e-3, "t={t}: {v}");
    }
    // the explicit method is limited by stability (h < ~3.3e-3), the implicit one is not
    assert!(ros.stats.steps * 10 < dp.stats.steps, "rosenbrock {:?} vs dopri {:?}", ros.stats, dp.stats);
    assert!(ros.stats.jacobians > 0);
}

/// Robertson's chemical kinetics problem (stiff):
/// y1' = -0.04 y1 + 1e4 y2 y3, y2' = 0.04 y1 - 1e4 y2 y3 - 3e7 y2², y3' = 3e7 y2².
const ROBERTSON: &str = r#"{"name":"robertson","dt":1,"t_end":40,"solver":"SOLVER","rtol":RTOL,"atol":1e-12,
      "blocks":[{"id":"y1","type":"integrator","x0":1},{"id":"y2","type":"integrator"},{"id":"y3","type":"integrator"},
        {"id":"p23","type":"product"},{"id":"p22","type":"product"},
        {"id":"a","type":"gain","k":0.04},{"id":"b","type":"gain","k":1e4},{"id":"c","type":"gain","k":3e7},
        {"id":"d1","type":"sum","signs":"-+"},{"id":"d2","type":"sum","signs":"+--"},
        {"id":"o1","type":"outport"},{"id":"o2","type":"outport"},{"id":"o3","type":"outport"}],
      "connections":[["y2","p23:1"],["y3","p23:2"],["y2","p22:1"],["y2","p22:2"],
        ["y1","a"],["p23","b"],["p22","c"],
        ["a","d1:1"],["b","d1:2"],["d1","y1"],
        ["a","d2:1"],["b","d2:2"],["c","d2:3"],["d2","y2"],["c","y3"],
        ["y1","o1"],["y2","o2"],["y3","o3"]]}"#;

/// Reference solution at t = 40 (Hairer & Wanner).
const ROBERTSON_40: [f64; 3] = [0.715_827_068_719_368_5, 9.185_534_764_557_138e-6, 0.284_163_745_745_866_8];

#[test]
fn rodas4_reaches_tight_tolerances_in_few_steps() {
    let tight = |solver: &str| sim(&ROBERTSON.replace("SOLVER", solver).replace("RTOL", "1e-8").replace("1e-12", "1e-13"));
    let rodas = tight("rodas4");
    for (k, name) in ["o1", "o2", "o3"].iter().enumerate() {
        let rel = (at(&rodas, name, 40.0) - ROBERTSON_40[k]).abs() / ROBERTSON_40[k];
        assert!(rel < 1e-8, "{name}: relative error {rel}");
    }
    // 4th order against 2nd order: an order of magnitude fewer steps at rtol 1e-8
    let ros = tight("rosenbrock");
    assert!(rodas.stats.steps * 8 < ros.stats.steps, "rodas4 {:?} vs rosenbrock {:?}", rodas.stats, ros.stats);
}

#[test]
fn stiff_solvers_robertson_chemical_kinetics() {
    for (solver, max_steps) in [("ode23s", 5000), ("rodas", 500)] {
    let r = sim(&ROBERTSON.replace("SOLVER", solver).replace("RTOL", "1e-7"));
    // reference solution (Hairer & Wanner) at t = 40
    let (y1, y2, y3) = (at(&r, "o1", 40.0), at(&r, "o2", 40.0), at(&r, "o3", 40.0));
    assert!((y1 - ROBERTSON_40[0]).abs() < 1e-5 * ROBERTSON_40[0], "{solver}: y1 = {y1}");
    assert!((y2 - ROBERTSON_40[1]).abs() < 1e-3 * ROBERTSON_40[1], "{solver}: y2 = {y2}");
    assert!((y3 - ROBERTSON_40[2]).abs() < 1e-5, "{solver}: y3 = {y3}");
    for k in 0..r.t.len() {
        let s = r.signals["o1"][k] + r.signals["o2"][k] + r.signals["o3"][k];
        assert!((s - 1.0).abs() < 1e-8, "mass not conserved at t = {}: {s}", r.t[k]);
    }
    assert!(r.stats.steps < max_steps, "{solver}: {:?}", r.stats);
    }
}

const BALL: &str = r#"{"name":"ball","dt":0.01,"t_end":9,"solver":"SOLVER","rtol":1e-9,"atol":1e-10,
  "blocks":[{"id":"g","type":"constant","value":-9.81},
    {"id":"v","type":"integrator","reset":"falling"},
    {"id":"bounce","type":"gain","k":-0.8},
    {"id":"h","type":"integrator","x0":10},
    {"id":"height","type":"scope"}],
  "connections":[["g","v:1"],["h","v:2"],["bounce","v:3"],["v","bounce"],["v","h"],["h","height"]]}"#;

#[test]
fn bouncing_ball_events_match_analytic_impact_times() {
    let (h0, g, e): (f64, f64, f64) = (10.0, 9.81, 0.8);
    let t1 = (2.0 * h0 / g).sqrt();
    let mut expected = vec![t1];
    for k in 1..5 {
        expected.push(expected[k - 1] + 2.0 * e.powi(k as i32) * t1);
    }
    for solver in ["dopri45", "rosenbrock", "rodas4"] {
        let r = sim(&BALL.replace("SOLVER", solver));
        assert!(r.events.len() >= 5, "{solver}: {:?}", r.events);
        let tol = if solver == "rosenbrock" { 1e-4 } else { 1e-7 };
        for (k, te) in expected.iter().enumerate() {
            assert!((r.events[k] - te).abs() < tol, "{solver}: impact {k} at {} expected {te}", r.events[k]);
        }
        // the ball never goes (noticeably) below the floor
        assert!(r.signals["height"].iter().all(|&y| y > -1e-6), "{solver}");
        // between the first two bounces the height follows the parabola
        let (tm, v1) = (2.0, e * g * t1);
        let exact = v1 * (tm - t1) - 0.5 * g * (tm - t1).powi(2);
        assert!((at(&r, "height", tm) - exact).abs() < tol * 100.0, "{solver}: {} vs {exact}", at(&r, "height", tm));
    }
}

#[test]
fn fixed_step_reset_integrator_bounces_too() {
    let r = sim(&BALL.replace("SOLVER", "rk4").replace("\"dt\":0.01", "\"dt\":0.001"));
    // the bounce is detected one step late at most
    let k = r.signals["height"].iter().position(|&y| y < 0.0).unwrap();
    let t1 = (2.0 * 10.0f64 / 9.81).sqrt();
    assert!((r.t[k] - t1).abs() < 0.002, "{}", r.t[k]);
    assert!(r.signals["height"][k + 2] > r.signals["height"][k + 1], "ball moves up after the bounce");
}

#[test]
fn saturation_and_relay_events_are_located() {
    let r = sim(r#"{"name":"disc","dt":0.01,"t_end":1,"solver":"dopri45",
      "blocks":[{"id":"one","type":"constant","value":1},{"id":"ramp","type":"integrator"},
        {"id":"sat","type":"saturation","lower":-1,"upper":0.5},
        {"id":"s","type":"sine"},
        {"id":"r","type":"relay","on_point":0.5,"off_point":-0.5,"on_value":1,"off_value":-1},
        {"id":"ys","type":"outport"},{"id":"yr","type":"outport"}],
      "connections":[["one","ramp"],["ramp","sat"],["sat","ys"],["s","r"],["r","yr"]]}"#);
    let near = |t: f64| r.events.iter().any(|e| (e - t).abs() < 1e-9);
    assert!(near(0.5), "saturation at 0.5: {:?}", r.events);
    assert!(near(1.0 / 12.0), "relay on when sin = 0.5: {:?}", r.events);
    assert!(near(7.0 / 12.0), "relay off when sin = -0.5: {:?}", r.events);
    assert!((at(&r, "ys", 0.3) - 0.3).abs() < 1e-12);
    assert_eq!(at(&r, "ys", 0.8), 0.5);
    assert_eq!(at(&r, "yr", 0.05), -1.0);
    assert_eq!(at(&r, "yr", 0.3), 1.0); // hysteresis: stays on while sin > -0.5
    assert_eq!(at(&r, "yr", 0.7), -1.0);
}

#[test]
fn switch_sign_abs_and_step_time_event() {
    let r = sim(r#"{"name":"sw","dt":0.01,"t_end":2,"solver":"dopri45",
      "blocks":[{"id":"s","type":"sine","frequency":0.5},{"id":"st","type":"step","time":0.73,"after":3},
        {"id":"a","type":"abs"},{"id":"sg","type":"sign"},{"id":"m","type":"constant","value":-5},
        {"id":"sw","type":"switch","threshold":0},{"id":"x","type":"integrator"},
        {"id":"ya","type":"outport"},{"id":"ysg","type":"outport"},{"id":"ysw","type":"outport"},{"id":"yx","type":"outport"}],
      "connections":[["s","a"],["s","sg"],["st","sw:1"],["s","sw:2"],["m","sw:3"],["sw","x"],
        ["a","ya"],["sg","ysg"],["sw","ysw"],["x","yx"]]}"#);
    assert!(r.events.iter().any(|e| (e - 0.73).abs() < 1e-9), "{:?}", r.events);
    assert!(r.events.iter().any(|e| (e - 1.0).abs() < 1e-9), "{:?}", r.events);
    assert!((at(&r, "ya", 1.5) - (std::f64::consts::PI * 1.5).sin().abs()).abs() < 1e-12);
    assert_eq!(at(&r, "ysg", 1.5), -1.0);
    // ∫ switch: 0 until 0.73, 3 until 1.0, -5 after
    let exact = 3.0 * (1.0 - 0.73) - 5.0 * 1.0;
    assert!((at(&r, "yx", 2.0) - exact).abs() < 1e-9, "{}", at(&r, "yx", 2.0));
}

const MULTIRATE: &str = r#"{"name":"multirate","dt":0.01,"t_end":1,"solver":"SOLVER",
  "blocks":[{"id":"ramp","type":"ramp"},
    {"id":"hold","type":"zoh","ts":0.1},
    {"id":"x","type":"integrator"},
    {"id":"one","type":"constant","value":1},
    {"id":"di","type":"discrete_integrator","ts":0.05},
    {"id":"tf","type":"discrete_tf","num":[1],"den":[1,-0.5],"ts":0.2},
    {"id":"dl","type":"unit_delay","x0":7},
    {"id":"yh","type":"outport"},{"id":"yx","type":"outport"},{"id":"ydi","type":"outport"},{"id":"ytf","type":"outport"},{"id":"ydl","type":"outport"}],
  "connections":[["ramp","hold"],["hold","x"],["one","di"],["one","tf"],["hold","dl"],
    ["hold","yh"],["x","yx"],["di","ydi"],["tf","ytf"],["dl","ydl"]]}"#;

#[test]
fn multirate_discrete_blocks() {
    for solver in ["rk4", "euler", "dopri45", "rosenbrock", "rodas4"] {
        let r = sim(&MULTIRATE.replace("SOLVER", solver));
        // the zero-order hold samples the ramp every 0.1 s
        assert!((at(&r, "yh", 0.35) - 0.3).abs() < 1e-12, "{solver}");
        assert!((at(&r, "yh", 0.4) - 0.4).abs() < 1e-12, "{solver}");
        // ∫ of the held ramp is a sum of rectangles: Σ 0.1 · 0.1k
        assert!((at(&r, "yx", 1.0) - 0.45).abs() < 1e-9, "{solver}: {}", at(&r, "yx", 1.0));
        // forward-Euler discrete integrator of 1 at 0.05 s: k·0.05 at t = k·0.05
        assert!((at(&r, "ydi", 0.5) - 0.5).abs() < 1e-12, "{solver}");
        assert!((at(&r, "ydi", 0.52) - 0.5).abs() < 1e-12, "{solver}");
        // 1/(z - 0.5) step response: y[k] = 2(1 - 0.5^k) at t = 0.2k
        for k in 0..=5 {
            let t = 0.2 * k as f64;
            assert!((at(&r, "ytf", t) - 2.0 * (1.0 - 0.5f64.powi(k))).abs() < 1e-12, "{solver} k={k}");
        }
        // the unit delay (default ts = dt) gives the held value one base step late
        assert_eq!(at(&r, "ydl", 0.0), 7.0, "{solver}");
        assert!((at(&r, "ydl", 0.41) - 0.4).abs() < 1e-12 && (at(&r, "ydl", 0.4) - 0.3).abs() < 1e-12, "{solver}");
    }
}

#[test]
fn fixed_step_rejects_sample_time_not_multiple_of_dt() {
    let m = parse_model(&MULTIRATE.replace("SOLVER", "rk4").replace("\"ts\":0.05", "\"ts\":0.055")).unwrap();
    let e = simulate(&m).unwrap_err();
    assert!(e.contains("whole multiple"), "{e}");
    // the adaptive solvers handle any sample time
    let m = parse_model(&MULTIRATE.replace("SOLVER", "dopri45").replace("\"ts\":0.05", "\"ts\":0.055")).unwrap();
    let r = simulate(&m).unwrap();
    assert!((at(&r, "ydi", 0.5) - 0.495).abs() < 1e-12, "{}", at(&r, "ydi", 0.5));
}

#[test]
fn subsystem_flattens_to_the_same_result() {
    let flat = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/motor_speed.nmodel.json")).unwrap();
    let flat = parse_model(&flat).unwrap();
    // the controller (sum, PID, limiter) in a subsystem, itself holding a nested subsystem
    let nested = parse_model(
        r#"{"name":"motor_speed","dt":0.001,"t_end":3,"solver":"rk4",
      "blocks":[{"id":"setpoint","type":"step","time":0.2,"after":100},
        {"id":"speed_meas","type":"inport"},
        {"id":"ctrl","type":"subsystem","blocks":[
            {"id":"r","type":"inport"},{"id":"y","type":"inport"},
            {"id":"error","type":"sum","signs":"+-"},
            {"id":"inner","type":"subsystem","blocks":[
                {"id":"e","type":"inport"},
                {"id":"controller","type":"pid","kp":0.08,"ki":0.6,"kd":0},
                {"id":"limiter","type":"saturation","lower":-12,"upper":12},
                {"id":"u","type":"outport"}],
             "connections":[["e","controller"],["controller","limiter"],["limiter","u"]]},
            {"id":"u","type":"outport"},{"id":"err","type":"outport"}],
         "connections":[["r","error:1"],["y","error:2"],["error","inner"],["inner","u"],["error","err"]]},
        {"id":"motor","type":"transfer_fn","num":[25],"den":[0.1,1]},
        {"id":"voltage","type":"outport"},{"id":"speed","type":"scope"},{"id":"e_out","type":"scope"}],
      "connections":[["setpoint","ctrl:1"],["motor","ctrl:2"],["ctrl:1","motor"],["ctrl:1","voltage"],
        ["motor","speed"],["ctrl:2","e_out"]]}"#,
    )
    .unwrap();
    let a = simulate(&flat).unwrap();
    let b = simulate(&nested).unwrap();
    assert_eq!(a.signals["voltage"], b.signals["voltage"]);
    assert_eq!(a.signals["speed"], b.signals["speed"]);
    let f = flatten(&nested).unwrap();
    assert!(f.blocks.iter().any(|b| b.id == "ctrl__inner__limiter"));
    // bad port numbers are reported
    let mut bad = nested.clone();
    bad.connections.push(("ctrl:3".into(), "speed".into()));
    assert!(Compiled::new(&bad).unwrap_err().contains("port 3"));
}

#[test]
fn bouncing_ball_example_runs() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/bouncing_ball.nmodel.json")).unwrap();
    let r = simulate(&parse_model(&text).unwrap()).unwrap();
    assert_eq!(r.events.len(), 4);
    assert!((r.events[0] - (20.0f64 / 9.81).sqrt()).abs() < 1e-9);
}
