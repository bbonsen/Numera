//! `simfit`: the inertia and friction of a DC motor fitted to a measured speed (data from the
//! model itself with known values and a little noise), their uncertainty against the spread
//! the noise gives, and two inertias on one shaft that the data cannot tell apart.

use numera_core::interp::Interpreter;
use numera_core::value::Value;

/// A DC motor driven by the voltage `Vin` (rows [t v] from the workspace): R = 1 Ω,
/// L = 1 mH, k = 0.05 N·m/A, an inertia J and viscous friction b; the speed is `w`.
const MOTOR: &str = r#"{"name":"motor","dt":0.01,"t_end":1.2,"solver":"rodas4","rtol":1e-9,"atol":1e-12,"init":"J = 1e-3; b = 1e-3; J2 = 0; w0 = 0;",
  "blocks":[{"id":"src","type":"from_workspace","data":"Vin"},
    {"id":"SV","type":"SignalVoltage"},{"id":"Rm","type":"Resistor","R":1},{"id":"La","type":"Inductor","L":1e-3},
    {"id":"M","type":"EMF","k":0.05},{"id":"G","type":"Ground"},
    {"id":"J1","type":"Inertia","J":"J","w0":"w0"},{"id":"J2","type":"Inertia","J":"J2"},
    {"id":"D","type":"RotationalDamper","d":"b"},{"id":"F","type":"RotationalFixed"},
    {"id":"S","type":"AngularSpeedSensor"},{"id":"w","type":"scope"}],
  "connections":[["src","SV"],["S","w"]],
  "links":[["SV.p","Rm.p"],["Rm.n","La.p"],["La.n","M.p"],["M.n","G.p"],["SV.n","G.p"],
    ["M.flange","J1.flange_a"],["J1.flange_b","J2.flange_a"],["J2.flange_b","D.flange_a"],["D.flange_b","F.flange"],["S.flange","J1.flange_a"]]}"#;

fn setup(noise: f64) -> (Interpreter, String) {
    let file = std::env::temp_dir().join(format!("numera_simfit_{}_{}.nsim", std::process::id(), (noise * 1e6) as u64));
    std::fs::write(&file, MOTOR).unwrap();
    let path = file.display().to_string().replace('\\', "/");
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it.eval("Vin = [0 0; 0.1 12; 0.6 12; 0.7 -6; 1.2 -6];").unwrap();
    // the measurement: the model with J = 2e-3, b = 4e-4, sampled every 10 ms, plus noise
    let v: serde_json::Value = serde_json::from_str(MOTOR).unwrap();
    let m = numera_sim::prepare_model_setting(&v, &mut it, None, &[("J".into(), 2e-3), ("b".into(), 4e-4)]).unwrap();
    let r = numera_sim::simulate(&m).unwrap();
    // one sample per time (an adaptive solver reports both sides of an event)
    let keep: Vec<usize> = (0..r.t.len()).filter(|&k| k + 1 == r.t.len() || r.t[k + 1] > r.t[k]).collect();
    let t: Vec<f64> = keep.iter().map(|&k| r.t[k]).collect();
    let w: Vec<f64> = keep.iter().map(|&k| r.signals["w"][k]).collect();
    let wmax = w.iter().cloned().fold(0.0, f64::max);
    // deterministic noise of standard deviation `noise` × the largest speed
    let mut seed = 12345u64;
    let mut gauss = || {
        let mut u = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        let (a, b) = (u(), u());
        (-2.0 * a.ln()).sqrt() * (2.0 * std::f64::consts::PI * b).cos()
    };
    let wm: Vec<f64> = w.iter().map(|x| x + noise * wmax * gauss()).collect();
    let col = |v: &[f64]| Value::Num(numera_core::matrix::Matrix::new(v.len(), 1, v.to_vec()));
    it.set_var("tt", col(&t));
    it.set_var("wm", col(&wm));
    it.eval("data = struct(\"t\", tt, \"w\", wm);").unwrap();
    (it, path)
}

fn num(it: &Interpreter, e: &str) -> f64 {
    it.get_var(e).unwrap_or_else(|| panic!("no {e}")).as_scalar().unwrap()
}

#[test]
fn the_inertia_and_friction_of_a_motor_from_its_speed() {
    // without noise: the true values, a perfect fit
    let (mut it, path) = setup(0.0);
    it.eval(&format!(
        r#"[p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1]));
           J = p.J; b = p.b; fit = info.fit.w; ok = all(info.determined.J) && info.determined.b;"#
    ))
    .unwrap();
    let (j, b, fit) = (num(&it, "J"), num(&it, "b"), num(&it, "fit"));
    assert!((j / 2e-3 - 1.0).abs() < 1e-5 && (b / 4e-4 - 1.0).abs() < 1e-4, "J = {j}, b = {b}");
    assert!(fit > 99.99, "fit {fit}");
    assert_eq!(num(&it, "ok"), 1.0);

    // with 1% noise: near the true values, within a few standard deviations, which are small
    let (mut it, path) = setup(0.01);
    it.eval(&format!(
        r#"[p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1]));
           J = p.J; b = p.b; sJ = info.std.J; sb = info.std.b; fit = info.fit.w; n = numel(info.notes);
           ciJ = info.ci95.J; rJb = info.correlation(1, 2);"#
    ))
    .unwrap();
    let (j, b, sj, sb, fit) = (num(&it, "J"), num(&it, "b"), num(&it, "sJ"), num(&it, "sb"), num(&it, "fit"));
    assert!((j - 2e-3).abs() < 4.0 * sj && (b - 4e-4).abs() < 4.0 * sb, "J = {j} ± {sj}, b = {b} ± {sb}");
    assert!(sj < 0.02 * j && sb < 0.2 * b && sj > 0.0 && sb > 0.0, "σJ = {sj}, σb = {sb}");
    assert!(fit > 95.0 && fit < 100.0, "fit {fit}");
    assert_eq!(num(&it, "n"), 0.0, "no notes for a well-posed fit");
    let r = num(&it, "rJb");
    assert!(r.abs() < 1.0, "correlation {r}");
}

#[test]
fn two_inertias_on_one_shaft_cannot_be_told_apart() {
    let (mut it, path) = setup(0.0);
    it.eval(&format!(
        r#"[p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "J2", [5e-4 0 1e-1], "b", [1e-3 0 1e-1]));
           dJ = info.determined.J; dJ2 = info.determined.J2; db = info.determined.b; total = p.J + p.J2; b = p.b;
           notes = join(info.notes, " | ");"#
    ))
    .unwrap();
    assert_eq!((num(&it, "dJ"), num(&it, "dJ2"), num(&it, "db")), (0.0, 0.0, 1.0));
    // what the data does fix: their sum, and the friction
    let (total, b) = (num(&it, "total"), num(&it, "b"));
    assert!((total / 2e-3 - 1.0).abs() < 1e-4 && (b / 4e-4 - 1.0).abs() < 1e-3, "J + J2 = {total}, b = {b}");
    let notes = it.get_var("notes").unwrap().as_str().unwrap().to_string();
    assert!(notes.contains("cannot determine J and J2 apart") || notes.contains("cannot determine J2 and J apart"), "{notes}");
}

/// The UI session's case: J and J2 fitted with b fixed by the model's init code, from two
/// start values close together. With lsqnonlin's own Jacobian (forward differences of about
/// 1e-8) one start reported J2 alone as undetermined and the other told them apart; now both
/// say that only their sum is determined.
#[test]
fn two_inertias_are_not_told_apart_from_any_start() {
    let (mut it, _) = setup(0.01);
    let file = std::env::temp_dir().join(format!("numera_simfit_b_{}.nsim", std::process::id()));
    std::fs::write(&file, MOTOR.replace("J = 1e-3; b = 1e-3;", "J = 1e-3; b = 4e-4;")).unwrap();
    let path = file.display().to_string().replace('\\', "/");
    for j0 in ["0.001999", "0.00199888", "1e-3"] {
        it.eval(&format!(
            r#"[p, info] = simfit("{path}", data, struct("J", [{j0} 1e-6 Inf], "J2", [1e-4 0 Inf]));
               dJ = info.determined.J; dJ2 = info.determined.J2; total = p.J + p.J2; nn = numel(info.notes); notes = join(info.notes, " | ");"#
        ))
        .unwrap();
        let notes = it.get_var("notes").unwrap().as_str().unwrap().to_string();
        assert_eq!((num(&it, "dJ"), num(&it, "dJ2")), (0.0, 0.0), "start {j0}: {notes}");
        assert!(notes.contains("cannot determine J and J2 apart") || notes.contains("cannot determine J2 and J apart"), "start {j0}: {notes}");
        assert!(!notes.contains("do not change"), "start {j0}: {notes}");
        assert!((num(&it, "total") / 2e-3 - 1.0).abs() < 1e-2, "start {j0}: sum {}", num(&it, "total"));
    }
    // the notes are a list even with one note
    it.eval("c = iscell(info.notes);").unwrap();
    assert_eq!(num(&it, "c"), 1.0);
}

/// The editor's progress: an OutputFcn sees each iteration with the parameters in their own
/// units and the resnorm, and returning true stops the fit with the values so far.
#[test]
fn an_output_function_sees_each_iteration_and_can_stop_the_fit() {
    let (mut it, path) = setup(0.0);
    it.eval(&format!(
        r#"function stop = progress(x, ov, state)
             global seen
             seen(end + 1, :) = [ov.iteration ov.fval x'];
             stop = ov.iteration >= 2;
           end
           global seen
           seen = zeros(0, 4);
           [p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1]), struct("OutputFcn", @progress));
           ns = size(seen, 1); it2 = seen(end, 1); x1 = seen(1, 3); flag = info.exitflag; J = p.J;
           stopped = any(contains(string(info.notes), "stopped by OutputFcn"));"#
    ))
    .unwrap();
    // init, then iterations 1 and 2, where it stops
    assert!(num(&it, "ns") >= 3.0 && num(&it, "it2") == 2.0, "{} calls, last iteration {}", num(&it, "ns"), num(&it, "it2"));
    // the start, in the parameter's own units
    assert_eq!(num(&it, "x1"), 1e-3);
    assert_eq!((num(&it, "flag"), num(&it, "stopped")), (-1.0, 1.0));
    // the values so far are better than the start, short of the optimum
    assert!((num(&it, "J") - 2e-3).abs() < 1e-3, "J = {}", num(&it, "J"));
}

#[test]
fn simfit_explains_its_mistakes() {
    let (mut it, path) = setup(0.0);
    for (call, says) in [
        (format!(r#"simfit("{path}", data, struct("J", [1 2 3]))"#), "within its bounds"),
        (format!(r#"simfit("{path}", struct("t", tt, "speed", wm), struct("J", 1e-3))"#), "records no signal `speed`"),
        (format!(r#"simfit("{path}", struct("w", wm), struct("J", 1e-3))"#), "column t"),
    ] {
        let e = it.eval(&call).unwrap_err();
        assert!(e.to_string().contains(says), "{call}: {e}");
    }
    // a parameter the model does not use: found out, not an error
    it.eval(&format!(r#"[p, info] = simfit("{path}", data, struct("b", [1e-3 0 1], "K", 2)); dK = info.determined.K; notes = join(info.notes, " | ");"#)).unwrap();
    assert_eq!(num(&it, "dK"), 0.0);
    let notes = it.get_var("notes").unwrap().as_str().unwrap().to_string();
    assert!(notes.contains("cannot determine K: the outputs do not change with it"), "{notes}");
}

/// Two experiments: the motor driven by two different voltages, the second one starting at
/// 100 rad/s. J and b are shared, the initial speed w0 is fitted per experiment.
#[test]
fn several_experiments_share_parameters_and_fit_their_initial_conditions() {
    let file = std::env::temp_dir().join(format!("numera_simfit_multi_{}.nsim", std::process::id()));
    std::fs::write(&file, MOTOR).unwrap();
    let path = file.display().to_string().replace('\\', "/");
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    let v: serde_json::Value = serde_json::from_str(MOTOR).unwrap();
    let col = |v: &[f64]| Value::Num(numera_core::matrix::Matrix::new(v.len(), 1, v.to_vec()));
    for (e, (vin, w0)) in [("[0 0; 0.1 12; 0.6 12; 0.7 -6; 1.2 -6]", 0.0), ("[0 6; 1.2 6]", 100.0)].iter().enumerate() {
        it.eval(&format!("Vin = {vin};")).unwrap();
        let m = numera_sim::prepare_model_setting(&v, &mut it, None, &[("J".into(), 2e-3), ("b".into(), 4e-4), ("w0".into(), *w0)]).unwrap();
        let r = numera_sim::simulate(&m).unwrap();
        let keep: Vec<usize> = (0..r.t.len()).filter(|&k| k + 1 == r.t.len() || r.t[k + 1] > r.t[k]).collect();
        let t: Vec<f64> = keep.iter().map(|&k| r.t[k]).collect();
        let w: Vec<f64> = keep.iter().map(|&k| r.signals["w"][k]).collect();
        it.set_var("tt", col(&t));
        it.set_var("ww", col(&w));
        // the measured column has its own name; opts.outputs maps the model's w to it
        it.eval(&format!("run{} = struct(\"t\", tt, \"speed\", ww, \"vars\", struct(\"Vin\", {vin}));", e + 1)).unwrap();
    }
    it.eval("clear Vin").unwrap();
    it.eval(&format!(
        r#"[p, info] = simfit("{path}", {{run1, run2}}, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1], "w0", struct("start", 0, "lower", -500, "upper", 500, "each", true)), struct("outputs", struct("w", "speed")));
           J = p.J; b = p.b; w01 = p.w0(1); w02 = p.w0(2); f1 = info.fit.w(1); f2 = info.fit.w(2); ns = numel(info.sim); nw = numel(p.w0);
           d = all(info.determined.w0) && info.determined.J && info.determined.b; s2 = size(info.ci95.w0, 1); vin = exist("Vin");"#
    ))
    .unwrap();
    let n = |e: &str| it.get_var(e).unwrap_or_else(|| panic!("no {e}")).as_scalar().unwrap();
    assert!((n("J") / 2e-3 - 1.0).abs() < 1e-4 && (n("b") / 4e-4 - 1.0).abs() < 1e-3, "J = {}, b = {}", n("J"), n("b"));
    assert!(n("w01").abs() < 1e-3 && (n("w02") - 100.0).abs() < 1e-2, "w0 = {} {}", n("w01"), n("w02"));
    assert!(n("f1") > 99.99 && n("f2") > 99.99, "fits {} {}", n("f1"), n("f2"));
    assert_eq!((n("ns"), n("nw"), n("d"), n("s2")), (2.0, 2.0, 1.0, 2.0));
    // the experiments' workspace values are not left behind
    assert_eq!(n("vin"), 0.0);
}

/// Missing samples (NaN, as a recorded point has before its first message) are left out of the
/// fit and of the fit percentage; an infinite one is still refused.
#[test]
fn missing_samples_are_left_out() {
    let (mut it, path) = setup(0.0);
    it.eval("wm(1:5) = NaN; wm(40:44) = NaN; data = struct(\"t\", tt, \"w\", wm);").unwrap();
    it.eval(&format!(r#"[p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1])); J = p.J; b = p.b; fit = info.fit.w;"#)).unwrap();
    let (j, b, fit) = (num(&it, "J"), num(&it, "b"), num(&it, "fit"));
    assert!((j / 2e-3 - 1.0).abs() < 1e-5 && (b / 4e-4 - 1.0).abs() < 1e-4, "J = {j}, b = {b}");
    assert!(fit > 99.99, "fit {fit}");
    it.eval("wm(7) = Inf; data = struct(\"t\", tt, \"w\", wm);").unwrap();
    let e = it.eval(&format!(r#"p = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1]));"#)).unwrap_err().to_string();
    assert!(e.contains("infinite"), "{e}");
}

/// A parameter that fits to 0 with a tiny standard deviation is not called poorly determined
/// (the test compares the deviation with the parameter's scale there, not with 0).
#[test]
fn a_parameter_that_fits_to_zero_is_not_poorly_determined() {
    let (mut it, path) = setup(0.0);
    it.eval(&format!(
        r#"[p, info] = simfit("{path}", data, struct("J", [1e-3 1e-5 1e-1], "b", [1e-3 0 1e-1], "w0", [0 -10 10])); w0 = p.w0;
           poor = any(cellfun(@(s) ~isempty(strfind(s, "poorly")), info.notes));"#
    ))
    .unwrap();
    assert!(num(&it, "w0").abs() < 1e-6, "w0 = {}", num(&it, "w0"));
    assert_eq!(num(&it, "poor"), 0.0);
}

/// A recorded live run: the knob was moved during it, and its column drives the knob in the
/// fit (held between samples), so the gain behind it is found.
#[test]
fn a_recorded_control_drives_its_block_in_the_fit() {
    let model = r#"{"name":"knobfit","dt":0.01,"t_end":2,"solver":"rk4","init":"k = 1;",
      "blocks":[{"id":"u","type":"knob","value":0,"min":-5,"max":5},{"id":"g","type":"gain","k":"k"},{"id":"I","type":"integrator","x0":0},{"id":"y","type":"scope"}],
      "connections":[["u","g"],["g","I"],["I","y"]]}"#;
    let file = std::env::temp_dir().join(format!("numera_simfit_knob_{}.nsim", std::process::id()));
    std::fs::write(&file, model).unwrap();
    let path = file.display().to_string().replace('\\', "/");
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    // u: 0, then 1 from 0.5 s, then −2 from 1.2 s (its first sample missing); y from the same
    // model with k = 3 and u played from a table, as the knob was moved
    let t: Vec<f64> = (0..=200).map(|k| k as f64 * 0.01).collect();
    let u: Vec<f64> = t.iter().map(|&t| if t >= 1.2 - 1e-9 { -2.0 } else if t >= 0.5 - 1e-9 { 1.0 } else { 0.0 }).collect();
    let rows: Vec<serde_json::Value> = t.iter().zip(&u).skip(1).map(|(t, u)| serde_json::json!([t, u])).collect();
    let mut played: serde_json::Value = serde_json::from_str(model).unwrap();
    played["blocks"][0] = serde_json::json!({"id": "u", "type": "from_workspace", "data": rows, "interp": "previous"});
    let m = numera_sim::prepare_model_setting(&played, &mut it, None, &[("k".into(), 3.0)]).unwrap();
    let r = numera_sim::simulate(&m).unwrap();
    let col = |v: &[f64]| Value::Num(numera_core::matrix::Matrix::new(v.len(), 1, v.to_vec()));
    let mut um = u.clone();
    um[0] = f64::NAN;
    it.set_var("t", col(&t));
    it.set_var("u", col(&um));
    it.set_var("y", col(&r.signals["y"]));
    it.eval(r#"data = struct("t", t, "u", u, "y", y);"#).unwrap();
    it.eval(&format!(r#"[p, info] = simfit("{path}", data, struct("k", [1 0.1 10]), struct("outputs", {{"y"}})); k = p.k; fit = info.fit.y;"#)).unwrap();
    let (k, fit) = (num(&it, "k"), num(&it, "fit"));
    assert!((k - 3.0).abs() < 1e-6, "k = {k}");
    assert_eq!(r.t.len(), t.len());
    assert!(fit > 99.99, "fit {fit}");
    let _ = std::fs::remove_file(&file);
}
