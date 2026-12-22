//! Linearizing block diagrams: operating points, exact block derivatives against finite
//! differences of the whole model, delays, multirate models and the language functions.

use numera_core::control::{analysis, la, Lti};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_sim::engine::{Compiled, Upd};
use numera_sim::linearize::{initial_op, linearize, snapshot, trim, LinOptions, OpPoint, TrimSpec};
use numera_sim::model::{LinKind, LinPoint};
use numera_sim::parse_model;

fn pts(inputs: &[&str], outputs: &[&str]) -> Vec<LinPoint> {
    let mut v: Vec<LinPoint> = inputs.iter().map(|s| LinPoint { signal: s.to_string(), kind: LinKind::Input }).collect();
    v.extend(outputs.iter().map(|s| LinPoint { signal: s.to_string(), kind: LinKind::Output }));
    v
}

fn sorted_poles(g: &Lti) -> Vec<(f64, f64)> {
    let mut p = g.poles().unwrap();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    p
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + b.abs())
}

/// x'' = (u - c x' - k x) / m, as integrators and gains.
const MASS_SPRING: &str = r#"{
  "name": "mass_spring", "dt": 0.01, "t_end": 5, "solver": "rk4",
  "blocks": [
    { "id": "u", "type": "inport", "value": 0 },
    { "id": "sum", "type": "sum", "signs": "+--" },
    { "id": "inv_m", "type": "gain", "k": 0.5 },
    { "id": "v", "type": "integrator" },
    { "id": "x", "type": "integrator", "x0": 0.1 },
    { "id": "damp", "type": "gain", "k": 0.6 },
    { "id": "spring", "type": "gain", "k": 8 },
    { "id": "out", "type": "outport" }
  ],
  "connections": [["u", "sum:1"], ["damp", "sum:2"], ["spring", "sum:3"], ["sum", "inv_m"], ["inv_m", "v"],
                  ["v", "x"], ["v", "damp"], ["x", "spring"], ["x", "out"]],
  "linearization": [{ "signal": "u", "type": "input" }, { "signal": "x", "type": "output" }]
}"#;

#[test]
fn mass_spring_matches_its_transfer_function() {
    let c = Compiled::new(&parse_model(MASS_SPRING).unwrap()).unwrap();
    let r = linearize(&c, &c.model.linearization, &initial_op(&c), &LinOptions::default()).unwrap();
    assert_eq!(r.sys.ts, 0.0);
    assert_eq!(r.states, vec!["v", "x"]);
    assert_eq!((r.inputs.clone(), r.outputs.clone()), (vec!["u".to_string()], vec!["x".to_string()]));
    // 1 / (m s^2 + c s + k) with m = 2, c = 0.6, k = 8
    let (num, den) = r.sys.to_kind(numera_core::control::Kind::Tf).unwrap().tf_data().unwrap();
    let k = num.last().unwrap() / den.last().unwrap();
    assert!(close(k, 1.0 / 8.0, 1e-12), "dc gain {k}");
    assert!(close(den[1] / den[0], 0.3, 1e-12) && close(den[2] / den[0], 4.0, 1e-12), "{den:?}");
}

/// A pendulum with a script block for the gravity torque: m L² θ'' = u - b θ' - m g L sin θ.
const PENDULUM: &str = r#"{
  "name": "pendulum", "dt": 0.01, "t_end": 5, "solver": "dopri45",
  "init": "g = 9.81; L = 0.5; m = 0.2; b = 0.05;",
  "blocks": [
    { "id": "torque", "type": "inport", "value": 0 },
    { "id": "grav", "type": "script", "inputs": ["th"], "outputs": ["tg"], "params": { "k": "m*g*L" }, "code": "tg = k * sin(th);" },
    { "id": "fric", "type": "gain", "k": "b" },
    { "id": "sum", "type": "sum", "signs": "+--" },
    { "id": "inertia", "type": "gain", "k": "1 / (m * L^2)" },
    { "id": "w", "type": "integrator" },
    { "id": "th", "type": "integrator" },
    { "id": "out", "type": "outport" }
  ],
  "connections": [["torque", "sum:1"], ["fric", "sum:2"], ["grav", "sum:3"], ["sum", "inertia"], ["inertia", "w"],
                  ["w", "th"], ["w", "fric"], ["th", "grav"], ["th", "out"]]
}"#;

fn pendulum() -> Compiled {
    let mut it = Interpreter::new();
    let model = numera_sim::load_model_with(PENDULUM, Some(&mut it)).unwrap();
    Compiled::new(&model).unwrap()
}

#[test]
fn trim_finds_the_torque_that_holds_the_pendulum_and_linearize_its_dynamics() {
    let c = pendulum();
    let (g, l, m, b) = (9.81, 0.5, 0.2, 0.05);
    let th0 = 0.3;
    let spec = TrimSpec {
        inputs: [("torque".to_string(), vec![f64::NAN])].into(),
        outputs: [("th".to_string(), vec![th0])].into(),
        ..Default::default()
    };
    let op = trim(&c, &spec).unwrap();
    assert!(op.residual < 1e-9, "residual {}", op.residual);
    assert!(close(op.inputs["torque"][0], m * g * l * th0.sin(), 1e-8), "{:?}", op.inputs);
    assert!(op.x.iter().zip([0.0, th0]).all(|(a, b)| close(*a, b, 1e-8)), "{:?}", op.x);

    let r = linearize(&c, &pts(&["torque"], &["th"]), &op, &LinOptions::default()).unwrap();
    assert!(r.notes.iter().any(|n| n.contains("grav") && n.contains("finite differences")), "{:?}", r.notes);
    // m L² s² + b s + m g L cos θ0
    let j = m * l * l;
    let (re, disc) = (-b / (2.0 * j), (b / j).powi(2) / 4.0 - m * g * l * th0.cos() / j);
    let p = sorted_poles(&r.sys);
    assert!(disc < 0.0);
    assert!(close(p[0].0, re, 1e-6) && close(p[0].1.abs(), (-disc).sqrt(), 1e-6), "{p:?}");
}

/// Linearize the whole model numerically: derivatives and outputs perturbed in the
/// states and the inport, with every mode frozen.
fn numeric_ss(c: &Compiled, op: &OpPoint, input: &str, output: &str) -> (Matrix, Matrix, Matrix, Matrix) {
    let n = c.n_states;
    let out_at = numera_sim::linearize::signal_range(c, output).unwrap().0;
    let mut rs0 = c.initial_run_state();
    rs0.inports.insert(input.to_string(), op.inputs[input].clone());
    let mut y = vec![0.0; c.ny];
    c.outputs(op.t, &op.x, &mut rs0, Upd::ALL, &mut y);
    let f = |x: &[f64], u: f64| {
        let mut rs = rs0.clone();
        rs.inports.insert(input.to_string(), vec![u]);
        let mut y = vec![0.0; c.ny];
        c.outputs(op.t, x, &mut rs, Upd::FROZEN, &mut y);
        let mut dx = vec![0.0; n];
        c.derivatives(x, &y, &rs, &mut dx);
        dx.push(y[out_at]);
        dx
    };
    let u0 = op.inputs[input][0];
    let mut jac = Matrix::zeros(n + 1, n + 1);
    for q in 0..=n {
        let h = 1e-6;
        let (mut xp, mut xm) = (op.x.clone(), op.x.clone());
        let (mut up, mut um) = (u0, u0);
        if q < n {
            xp[q] += h;
            xm[q] -= h;
        } else {
            up += h;
            um -= h;
        }
        let (fp, fm) = (f(&xp, up), f(&xm, um));
        for e in 0..=n {
            jac.set(e, q, (fp[e] - fm[e]) / (2.0 * h));
        }
    }
    (la::part(&jac, 0, n, 0, n), la::part(&jac, 0, n, n, n + 1), la::part(&jac, n, n + 1, 0, n), la::part(&jac, n, n + 1, n, n + 1))
}

const NONLINEAR: &str = r#"{
  "name": "nonlinear", "dt": 0.01, "t_end": 2, "solver": "rk4",
  "blocks": [
    { "id": "u", "type": "inport", "value": 0.7 },
    { "id": "x1", "type": "integrator", "x0": 0.4 },
    { "id": "x2", "type": "integrator", "x0": -1.3 },
    { "id": "x3", "type": "transfer_fn", "num": [2, 1], "den": [1, 3, 2] },
    { "id": "prod", "type": "product" },
    { "id": "sat", "type": "saturation", "lower": -1, "upper": 1 },
    { "id": "lut", "type": "lookup1d", "breakpoints": [-2, 0, 1, 3], "table": [4, 0, 1, -2] },
    { "id": "lut2", "type": "lookup2d", "row_breakpoints": [-2, 0, 2], "col_breakpoints": [-1, 1], "table": [[1, 2], [0, 3], [5, -1]] },
    { "id": "mx", "type": "min_max", "function": "max", "inputs": 2 },
    { "id": "ab", "type": "abs" },
    { "id": "sw", "type": "switch", "threshold": 0 },
    { "id": "dz", "type": "dead_zone", "start": -0.5, "end": 0.5 },
    { "id": "pid", "type": "pid", "kp": 1.5, "ki": 0.4, "kd": 0.2, "n": 20 },
    { "id": "s1", "type": "sum", "signs": "+-+" },
    { "id": "s2", "type": "sum", "signs": "-+" },
    { "id": "g", "type": "gain", "k": -0.8 },
    { "id": "out", "type": "outport" }
  ],
  "connections": [
    ["u", "prod:1"], ["x1", "prod:2"], ["prod", "sat"], ["x2", "lut"], ["x2", "lut2:1"], ["x1", "lut2:2"],
    ["lut", "mx:1"], ["sat", "mx:2"], ["x2", "ab"], ["x1", "sw:1"], ["x2", "sw:2"], ["u", "sw:3"],
    ["mx", "s1:1"], ["ab", "s1:2"], ["sw", "s1:3"], ["s1", "g"], ["g", "x1"],
    ["lut2", "dz"], ["dz", "s2:1"], ["x3", "s2:2"], ["s2", "x2"], ["x1", "pid"], ["pid", "x3"], ["x2", "out"]
  ]
}"#;

#[test]
fn exact_block_derivatives_match_finite_differences_of_the_whole_model() {
    let c = Compiled::new(&parse_model(NONLINEAR).unwrap()).unwrap();
    // a few points in different segments and branches
    for (x1, x2, u) in [(0.4, -1.3, 0.7), (-0.2, 0.6, 2.5), (0.9, 1.7, -0.3)] {
        let mut op = initial_op(&c);
        op.x[0] = x1;
        op.x[1] = x2;
        op.x[3] = 0.25;
        op.inputs.insert("u".into(), vec![u]);
        let opts = LinOptions { reduce: false, ..Default::default() };
        let r = linearize(&c, &pts(&["u"], &["x2"]), &op, &opts).unwrap();
        assert!(r.notes.is_empty(), "{:?}", r.notes);
        let (a, b, cm, d) = r.sys.ss_data().unwrap();
        let (an, bn, cn, dn) = numeric_ss(&c, &op, "u", "x2");
        // the input enters after the inport, so it adds to u: same as perturbing u
        for (name, x, y) in [("A", &a, &an), ("B", &b, &bn), ("C", &cm, &cn), ("D", &d, &dn)] {
            assert_eq!((x.rows, x.cols), (y.rows, y.cols), "{name}");
            for (p, q) in x.data.iter().zip(&y.data) {
                assert!((p - q).abs() < 1e-6, "{name} at ({x1}, {x2}, {u}): exact {x:?} vs numeric {y:?}");
            }
        }
    }
}

const DELAY_LOOP: &str = r#"{
  "name": "delay_loop", "dt": 0.001, "t_end": 10, "solver": "rk4",
  "blocks": [
    { "id": "r", "type": "inport" },
    { "id": "e", "type": "sum", "signs": "+-" },
    { "id": "k", "type": "gain", "k": 3 },
    { "id": "dly", "type": "transport_delay", "delay": 0.2 },
    { "id": "p", "type": "transfer_fn", "num": [1], "den": [1, 1] },
    { "id": "y", "type": "outport" }
  ],
  "connections": [["r", "e:1"], ["p", "e:2"], ["e", "k"], ["k", "dly"], ["dly", "p"], ["p", "y"]]
}"#;

#[test]
fn delays_stay_exact_in_loop_transfers_and_closed_loops() {
    let c = Compiled::new(&parse_model(DELAY_LOOP).unwrap()).unwrap();
    let op = initial_op(&c);
    let (k, tau) = (3.0, 0.2);
    // loop transfer at the plant output: L = k e^{-s tau} / (s + 1)
    let lp = vec![LinPoint { signal: "p".into(), kind: LinKind::Loop }];
    let l = linearize(&c, &lp, &op, &LinOptions::default()).unwrap().sys;
    let m = analysis::margins(&l).unwrap();
    let wc = (k * k - 1.0f64).sqrt();
    let pm = 180.0 - wc.atan().to_degrees() - (wc * tau).to_degrees();
    assert!(close(m.wcp, wc, 1e-6) && close(m.pm, pm, 1e-6), "pm {} at {} vs pm {pm} at {wc}", m.pm, m.wcp);
    // closed loop r -> y: T = L / (1 + L), an internal delay
    let t = linearize(&c, &pts(&["r"], &["y"]), &op, &LinOptions::default()).unwrap().sys;
    assert!(t.is_lft());
    for w in [0.1, 1.0, 4.0] {
        use numera_core::control::poly::C;
        let s = C::new(0.0, w);
        let lj = C::new(k, 0.0) * (C::new(0.0, -w * tau)).exp() / (s + C::new(1.0, 0.0));
        let want = lj / (lj + C::new(1.0, 0.0));
        let got = t.eval(s).unwrap();
        assert!((got - want).abs() < 1e-9, "w = {w}: {got:?} vs {want:?}");
    }
    // in discrete time the delay becomes whole samples
    let opts = LinOptions { ts: Some(0.05), ..Default::default() };
    let d = linearize(&c, &pts(&["r"], &["y"]), &op, &opts).unwrap();
    assert_eq!(d.sys.ts, 0.05);
    assert_eq!(d.states.iter().filter(|s| s.starts_with("dly")).count(), 4);
    let bad = LinOptions { ts: Some(0.03), ..Default::default() };
    assert!(linearize(&c, &pts(&["r"], &["y"]), &op, &bad).unwrap_err().contains("whole number of samples"));
}

const SAMPLED: &str = r#"{
  "name": "sampled", "dt": 0.01, "t_end": 5, "solver": "rk4",
  "blocks": [
    { "id": "r", "type": "inport" },
    { "id": "e", "type": "sum", "signs": "+-" },
    { "id": "ctrl", "type": "discrete_integrator", "k": 2, "ts": 0.1 },
    { "id": "fast", "type": "unit_delay", "ts": 0.05 },
    { "id": "p", "type": "transfer_fn", "num": [1], "den": [1, 1] },
    { "id": "y", "type": "outport" }
  ],
  "connections": [["r", "e:1"], ["p", "e:2"], ["e", "ctrl"], ["ctrl", "fast"], ["fast", "p"], ["p", "y"]]
}"#;

#[test]
fn multirate_models_become_one_sample_time() {
    let c = Compiled::new(&parse_model(SAMPLED).unwrap()).unwrap();
    let op = initial_op(&c);
    let r = linearize(&c, &pts(&["r"], &["y"]), &op, &LinOptions::default()).unwrap();
    // the slowest rate; the plant held over 0.1 s, the fast delay lifted to the slow rate
    assert_eq!(r.sys.ts, 0.1);
    let a = (-0.1f64).exp();
    // fast delay at 0.1 s: x+ = 0 x + 1 u (the delay is absorbed by a held input)
    let want = Lti::ss(
        Matrix::from_rows(&[vec![1.0, 0.0, -0.2], vec![1.0, 0.0, 0.0], vec![0.0, 1.0 - a, a]]),
        Matrix::from_rows(&[vec![0.2], vec![0.0], vec![0.0]]),
        Matrix::from_rows(&[vec![0.0, 0.0, 1.0]]),
        Matrix::from_rows(&[vec![0.0]]),
        0.1,
    )
    .unwrap();
    let (pa, pb) = (sorted_poles(&r.sys), sorted_poles(&want));
    assert_eq!(pa.len(), pb.len());
    for (x, y) in pa.iter().zip(&pb) {
        assert!((x.0 - y.0).abs() < 1e-9 && (x.1 - y.1).abs() < 1e-9, "{pa:?} vs {pb:?}");
    }
    // continuous: the unit delay becomes an exact delay, the integrator a d2c equivalent
    let opts = LinOptions { ts: Some(0.0), ..Default::default() };
    let r = linearize(&c, &pts(&["r"], &["y"]), &op, &opts).unwrap();
    assert_eq!(r.sys.ts, 0.0);
    assert!(r.sys.is_lft() && r.sys.internal_delays() == vec![0.05]);
}

#[test]
fn findop_at_a_time_takes_the_simulated_state() {
    let c = Compiled::new(&parse_model(DELAY_LOOP.replace("\"type\": \"inport\"", "\"type\": \"inport\", \"value\": 1").as_str()).unwrap()).unwrap();
    let op = snapshot(&c.model, 8.0).unwrap();
    // the loop settles at k / (1 + k)
    assert!(close(op.x[0], 0.75, 1e-4), "{:?}", op.x);
    assert!(close(op.delays[0], 0.75, 1e-3), "{:?}", op.delays);
    // a steady state found by trim agrees
    let t = trim(&c, &TrimSpec::default()).unwrap();
    assert!(close(t.x[0], 0.75, 1e-9) && close(t.delays[0], 3.0 * 0.25, 1e-9), "{t:?}");
}

#[test]
fn transport_delays_shift_signals_with_every_solver() {
    for solver in ["rk4", "euler", "dopri45", "rosenbrock", "rodas4"] {
        let m = parse_model(&format!(
            r#"{{ "name": "d", "dt": 0.01, "t_end": 2, "solver": "{solver}",
                "blocks": [ {{ "id": "s", "type": "sine", "frequency": 0.5 }},
                            {{ "id": "x", "type": "integrator" }},
                            {{ "id": "d", "type": "transport_delay", "delay": 0.3, "initial": 5 }},
                            {{ "id": "y", "type": "scope" }} ],
                "connections": [["s", "x"], ["x", "d"], ["d", "y"]] }}"#
        ))
        .unwrap();
        let r = numera_sim::engine::simulate(&m).unwrap();
        let w = std::f64::consts::PI;
        for (k, &t) in r.t.iter().enumerate() {
            let want = if t < 0.3 - 1e-9 { 5.0 } else { (1.0 - (w * (t - 0.3)).cos()) / w };
            let tol = if solver == "euler" { 2e-2 } else { 1e-4 };
            assert!((r.signals["y"][k] - want).abs() < tol, "{solver} t = {t}: {} vs {want}", r.signals["y"][k]);
        }
    }
}

#[test]
fn the_language_functions_feed_the_control_toolbox() {
    let dir = std::env::temp_dir().join(format!("numera_lin_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ms.nsim");
    std::fs::write(&file, MASS_SPRING).unwrap();
    let pend = dir.join("pend.nsim");
    std::fs::write(&pend, PENDULUM).unwrap();
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    // forward slashes: the paths go into Numera strings, where a backslash escapes
    let f = file.display().to_string().replace('\\', "/");
    let p = pend.display().to_string().replace('\\', "/");
    it.eval(&format!(
        r#"[sys, info] = linearize("{f}");
           G = tf(sys);
           [Gm, Pm] = margin(10 * sys);
           K = lqr(sys, eye(2), 1);
           C = pidtune(sys, "PIDF", 4);
           spec.inputs.torque = NaN; spec.outputs.th = 0.3;
           op = findop("{p}", spec);
           P = linearize("{p}", "torque", "th", op);
           io.loops = "th"; io.reduce = false;
           [L, li] = linearize("{p}", io, op);
           op5 = findop("{p}", 1.5);
        "#
    ))
    .unwrap();
    let get = |n: &str| it.get_var(n).unwrap_or_else(|| panic!("no {n}")).clone();
    assert!(matches!(get("sys"), numera_core::value::Value::Sys(_)));
    assert_eq!(get("K").size(), (1, 2));
    assert!(matches!(get("C"), numera_core::value::Value::Sys(_)));
    let torque = it.eval("disp(op.inputs.torque)").unwrap();
    assert!(close(torque.trim().parse::<f64>().unwrap(), 0.2 * 9.81 * 0.5 * 0.3f64.sin(), 1e-4), "{torque}");
    let states = it.eval("disp(info.states)").unwrap();
    assert!(states.contains('v') && states.contains('x'), "{states}");
    let _ = std::fs::remove_dir_all(&dir);
    // errors are explained
    let e = it.eval(&format!(r#"linearize("{}")"#, PENDULUM.replace('"', "\\\"").replace('\n', " "))).unwrap_err().message;
    assert!(e.contains("linearization points"), "{e}");
}

const LAG_DELAY: &str = r#"{
  "name": "lagdelay", "dt": 0.002, "t_end": 1, "solver": "SOLVER",
  "linearization": [{ "signal": "u", "type": "input" }, { "signal": "y", "type": "output" }],
  "blocks": [
    { "id": "u", "type": "constant", "value": 0.5 },
    { "id": "g", "type": "transfer_fn", "num": [2], "den": [0.5, 1] },
    { "id": "d", "type": "transport_delay", "delay": 0.1 },
    { "id": "s", "type": "saturation", "lower": -100, "upper": 100 },
    { "id": "y", "type": "outport" }
  ],
  "connections": [["u", "g"], ["g", "d"], ["d", "s"], ["s", "y"]]
}"#;

#[test]
fn frestimate_matches_the_frequency_response_and_sees_saturation() {
    use numera_core::control::poly::C;
    use numera_sim::frest::{frestimate, FreOptions};
    let w = [1.0, 3.0, 8.0];
    let quick = FreOptions { periods: 2, settle_periods: 2, settle: 3.0, ..Default::default() };
    let exact = |w: f64| C::new(2.0, 0.0) / C::new(1.0, 0.5 * w) * C::new(0.0, -0.1 * w).exp();
    for solver in ["rk4", "dopri45"] {
        let c = Compiled::new(&parse_model(&LAG_DELAY.replace("SOLVER", solver)).unwrap()).unwrap();
        let h = frestimate(&c, "u", &["y".into()], &w, &quick).unwrap();
        for (k, &wk) in w.iter().enumerate() {
            let e = exact(wk);
            let d = h[k][0] - e;
            assert!(d.abs() < 2e-3 * e.abs(), "{solver} w={wk}: {:?} vs {:?}", (h[k][0].re, h[k][0].im), (e.re, e.im));
        }
    }
    // a large sine saturates: the first harmonic is smaller than the linear response
    let c = Compiled::new(&parse_model(&LAG_DELAY.replace("SOLVER", "rk4").replace("-100, \"upper\": 100", "-1, \"upper\": 1")).unwrap()).unwrap();
    let h = frestimate(&c, "u", &["y".into()], &[1.0], &FreOptions { amplitude: 3.0, ..quick.clone() }).unwrap();
    assert!(h[0][0].abs() < 0.8 * exact(1.0).abs(), "{}", h[0][0].abs());
    // from the language, at the model's linearization points
    let file = std::env::temp_dir().join(format!("numera_fre_{}.nsim", std::process::id()));
    std::fs::write(&file, LAG_DELAY.replace("SOLVER", "rk4")).unwrap();
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it.eval(&format!(
        r#"w = [1 3];
           H = frestimate("{f}", w, struct("periods", 2, "settle_periods", 2, "settle", 3));
           err = max(abs(H - (2 ./ (1 + 0.5i * w') .* exp(-0.1i * w'))));
           H2 = frestimate("{f}", 2, "u", "y");"#,
        f = file.display().to_string().replace('\\', "/")
    ))
    .unwrap();
    let _ = std::fs::remove_file(&file);
    let err = it.get_var("err").unwrap().as_scalar().unwrap();
    assert!(err < 5e-3, "{err}");
    let e = it.eval(&format!(r#"frestimate("{}", 1000)"#, "nope.nsim")).unwrap_err();
    assert!(!e.to_string().is_empty());
}

const SWEPT: &str = r#"{
  "name": "swept", "dt": 0.01, "t_end": 1, "init": "K = 2; tau = 0.5;",
  "linearization": [{ "signal": "u", "type": "input" }, { "signal": "y", "type": "output" }],
  "blocks": [
    { "id": "u", "type": "inport", "value": 1 },
    { "id": "g", "type": "transfer_fn", "num": ["K"], "den": "[tau 1]" },
    { "id": "y", "type": "outport" }
  ],
  "connections": [["u", "g"], ["g", "y"]]
}"#;

/// A chart switches a gain between 1 (state A, 0–1 s) and 3 (state B, 1–2 s) and back.
const CHART_GAIN: &str = r#"{
  "name": "chartgain", "dt": 0.01, "t_end": 3.5,
  "linearization": [{ "signal": "u", "type": "input" }, { "signal": "y", "type": "output" }],
  "blocks": [
    { "id": "u", "type": "inport", "value": 1 },
    { "id": "sw", "type": "chart", "outputs": ["g"], "ts": 0.01,
      "states": [{ "name": "A", "entry": "g = 1;" }, { "name": "B", "entry": "g = 3;" }],
      "transitions": [{ "from": "A", "to": "B", "after": 1 }, { "from": "B", "to": "A", "after": 1 }] },
    { "id": "p", "type": "product" },
    { "id": "lag", "type": "transfer_fn", "num": [1], "den": [0.2, 1] },
    { "id": "y", "type": "outport" }
  ],
  "connections": [["u", "p:1"], ["sw", "p:2"], ["p", "lag"], ["lag", "y"]]
}"#;

#[test]
fn parameter_sweeps_give_one_model_per_grid_point() {
    // the grid: the first parameter changes fastest
    let g = numera_sim::linearize::param_grid(&[("a".into(), vec![1.0, 2.0]), ("b".into(), vec![5.0, 6.0, 7.0])]);
    assert_eq!(g.len(), 6);
    assert_eq!(g[1], vec![("a".into(), 2.0), ("b".into(), 5.0)]);
    assert_eq!(g[2], vec![("a".into(), 1.0), ("b".into(), 6.0)]);
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    let m = SWEPT.replace('"', "\\\"").replace('\n', " ");
    it.eval(&format!(
        r#"K = 99;
           [S, info] = linearize("{m}", "params", struct("K", [1 2 4], "tau", [0.1 0.25]));
           n = numel(S);
           dc = zeros(n, 1); p = zeros(n, 1);
           for k = 1:n, dc(k) = dcgain(S{{k}}); p(k) = pole(S{{k}}); end
        "#
    ))
    .unwrap();
    let col = |it: &Interpreter, n: &str| it.get_var(n).unwrap().to_matrix().unwrap().data.clone();
    assert_eq!(col(&it, "n"), vec![6.0]);
    let (dc, p) = (col(&it, "dc"), col(&it, "p"));
    for (k, (kk, tau)) in [(1.0, 0.1), (2.0, 0.1), (4.0, 0.1), (1.0, 0.25), (2.0, 0.25), (4.0, 0.25)].iter().enumerate() {
        assert!(close(dc[k], *kk, 1e-9), "{k}: {}", dc[k]);
        assert!(close(p[k], -1.0 / tau, 1e-9), "{k}: {}", p[k]);
    }
    // the values in the info, and the workspace as it was (K kept, tau not left behind)
    let v = it.eval("disp(info.values(5, :))").unwrap();
    assert!(v.contains('2') && v.contains("0.25"), "{v}");
    assert_eq!(col(&it, "K"), vec![99.0]);
    assert!(it.get_var("tau").is_none());
    // without a sweep: the init code's values
    it.eval(&format!(r#"S1 = linearize("{m}");"#)).unwrap();
    let dc1 = it.eval("disp(dcgain(S1))").unwrap();
    assert!(close(dc1.trim().parse().unwrap(), 2.0, 1e-9), "{dc1}");
    // errors
    let e = it.eval(&format!(r#"linearize("{m}", "params", 3)"#)).unwrap_err().message;
    assert!(e.contains("struct of parameter values"), "{e}");
    let e = it.eval(&format!(r#"linearize("{m}", "params", struct("K", [1 2]), "charts")"#)).unwrap_err().message;
    assert!(e.contains("not both"), "{e}");
}

#[test]
fn chart_states_give_one_model_per_combination_visited() {
    let cfg = numera_sim::linearize::chart_configs(&parse_model(CHART_GAIN).unwrap()).unwrap();
    assert_eq!(cfg.len(), 2, "{cfg:?}");
    assert_eq!(cfg[0].active, vec!["sw.A".to_string()]);
    assert_eq!(cfg[1].active, vec!["sw.B".to_string()]);
    assert!(close(cfg[1].entered, 1.0, 0.011) && close(cfg[1].at, 1.5, 0.011), "{cfg:?}");
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    let m = CHART_GAIN.replace('"', "\\\"").replace('\n', " ");
    it.eval(&format!(r#"[S, info] = linearize("{m}", "charts"); a = dcgain(S{{1}}); b = dcgain(S{{2}}); n = numel(S);"#)).unwrap();
    let get = |n: &str| it.get_var(n).unwrap().to_matrix().unwrap().data[0];
    assert_eq!(get("n"), 2.0);
    assert!(close(get("a"), 1.0, 1e-9) && close(get("b"), 3.0, 1e-9), "{} {}", get("a"), get("b"));
    let act = it.eval("disp(info.active{2})").unwrap();
    assert!(act.contains("sw.B"), "{act}");
    let e = it.eval(&format!(r#"linearize("{}", "charts")"#, SWEPT.replace('"', "\\\"").replace('\n', " "))).unwrap_err().message;
    assert!(e.contains("no charts"), "{e}");
}
