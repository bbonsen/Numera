//! Planar mechanics: bodies, joints, bars and springs in the x-y plane, checked against
//! known solutions (a pendulum's equation, a double pendulum's energy, a slider-crank's
//! kinematics).

use numera_sim::*;

fn run(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

/// A rigid pendulum: (m L² + J) φ'' = -m g L cos φ, φ from the horizontal.
#[test]
fn pendulum_follows_its_equation() {
    let r = run(r#"{"name":"pendulum","dt":0.01,"t_end":4,"solver":"rodas4","rtol":1e-9,"atol":1e-11,
      "blocks":[{"id":"world","type":"PlanarFixed"},{"id":"joint","type":"Revolute","phi0":0.3},
        {"id":"rod","type":"FixedTranslation","rx":0.8},{"id":"bob","type":"Body","m":2,"J":0.05},
        {"id":"angle","type":"probe","signal":"joint.phi"},{"id":"phi","type":"scope"},
        {"id":"S","type":"FrameSensor"},{"id":"x","type":"scope"},{"id":"y","type":"scope"}],
      "connections":[["angle","phi"],["S:1","x"],["S:2","y"]],
      "links":[["world.frame","joint.frame_a"],["joint.frame_b","rod.frame_a"],["rod.frame_b","bob.frame"],["S.frame","bob.frame"]]}"#);
    let (m, l, j, g) = (2.0, 0.8, 0.05, 9.81);
    let f = |s: &[f64; 2]| [s[1], -m * g * l * s[0].cos() / (m * l * l + j)];
    let mut s = [0.3, 0.0];
    let mut t = 0.0;
    let mut worst = 0.0f64;
    for (k, &tk) in r.t.iter().enumerate() {
        while t < tk - 1e-12 {
            let h = (tk - t).min(1e-3);
            let k1 = f(&s);
            let k2 = f(&[s[0] + h / 2.0 * k1[0], s[1] + h / 2.0 * k1[1]]);
            let k3 = f(&[s[0] + h / 2.0 * k2[0], s[1] + h / 2.0 * k2[1]]);
            let k4 = f(&[s[0] + h * k3[0], s[1] + h * k3[1]]);
            for i in 0..2 {
                s[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
            }
            t += h;
        }
        worst = worst.max((r.signals["phi"][k] - s[0]).abs());
        assert!((r.signals["x"][k] - l * s[0].cos()).abs() < 1e-5 && (r.signals["y"][k] - l * s[0].sin()).abs() < 1e-5);
    }
    assert!(worst < 1e-6, "error {worst}");
    // it swings through the bottom (φ = -π/2) to the other side
    assert!(r.signals["phi"].iter().any(|&p| p < -3.0), "{:?}", r.signals["phi"].iter().cloned().fold(0.0, f64::min));
}

const DOUBLE: &str = r#"{"name":"double_pendulum","dt":0.01,"t_end":5,"solver":"rodas4","rtol":1e-9,"atol":1e-11,
  "blocks":[{"id":"world","type":"PlanarFixed"},
    {"id":"j1","type":"Revolute","phi0":0.5},{"id":"bar1","type":"FixedTranslation","rx":1},{"id":"b1","type":"Body","m":1,"J":0.1},
    {"id":"j2","type":"Revolute","phi0":1.0},{"id":"bar2","type":"FixedTranslation","rx":0.7},{"id":"b2","type":"Body","m":0.5,"J":0.02},
    {"id":"p1x","type":"probe","signal":"b1.vx"},{"id":"p1y","type":"probe","signal":"b1.vy"},{"id":"p1w","type":"probe","signal":"b1.w"},{"id":"p1h","type":"probe","signal":"b1.y"},
    {"id":"p2x","type":"probe","signal":"b2.vx"},{"id":"p2y","type":"probe","signal":"b2.vy"},{"id":"p2w","type":"probe","signal":"b2.w"},{"id":"p2h","type":"probe","signal":"b2.y"},
    {"id":"v1x","type":"scope"},{"id":"v1y","type":"scope"},{"id":"w1","type":"scope"},{"id":"h1","type":"scope"},
    {"id":"v2x","type":"scope"},{"id":"v2y","type":"scope"},{"id":"w2","type":"scope"},{"id":"h2","type":"scope"}],
  "connections":[["p1x","v1x"],["p1y","v1y"],["p1w","w1"],["p1h","h1"],["p2x","v2x"],["p2y","v2y"],["p2w","w2"],["p2h","h2"]],
  "links":[["world.frame","j1.frame_a"],["j1.frame_b","bar1.frame_a"],["bar1.frame_b","b1.frame"],
    ["b1.frame","j2.frame_a"],["j2.frame_b","bar2.frame_a"],["bar2.frame_b","b2.frame"]]}"#;

/// A double pendulum is chaotic, but keeps its energy.
#[test]
fn double_pendulum_keeps_its_energy() {
    let r = run(DOUBLE);
    let s = |n: &str, k: usize| r.signals[n][k];
    let energy = |k: usize| {
        0.5 * 1.0 * (s("v1x", k).powi(2) + s("v1y", k).powi(2)) + 0.5 * 0.1 * s("w1", k).powi(2) + 1.0 * 9.81 * s("h1", k)
            + 0.5 * 0.5 * (s("v2x", k).powi(2) + s("v2y", k).powi(2)) + 0.5 * 0.02 * s("w2", k).powi(2) + 0.5 * 9.81 * s("h2", k)
    };
    let e0 = energy(0);
    // starting at rest: the potential energy of the start angles
    let want = 9.81 * (1.0 * 0.5f64.sin() + 0.5 * (0.5f64.sin() + 0.7 * 1.5f64.sin()));
    assert!((e0 - want).abs() < 1e-9, "{e0} vs {want}");
    let drift = (0..r.t.len()).map(|k| (energy(k) - e0).abs()).fold(0.0, f64::max);
    assert!(drift < 1e-5, "energy drifts by {drift}");
    // and it moves a lot: the lower body's height ranges over more than a metre
    let lo = r.signals["h2"].iter().cloned().fold(f64::MAX, f64::min);
    let hi = r.signals["h2"].iter().cloned().fold(f64::MIN, f64::max);
    assert!(hi - lo > 1.0, "{lo} {hi}");
}

/// A slider-crank: a crank of radius r turns a rod of length l whose end slides along x.
/// The slider's travel is r cos θ + √(l² − r² sin² θ) at every crank angle θ.
#[test]
fn slider_crank_follows_its_kinematics() {
    let r = run(r#"{"name":"slider_crank","dt":0.005,"t_end":3,"solver":"rodas4","rtol":1e-9,"atol":1e-11,
      "blocks":[{"id":"world","type":"PlanarFixed"},
        {"id":"crank_joint","type":"Revolute","phi0":0.3,"w0":6},{"id":"crank","type":"FixedTranslation","rx":0.1},
        {"id":"flywheel","type":"Body","m":1,"J":0.05,"g":0},
        {"id":"pin","type":"Revolute"},{"id":"rod","type":"FixedTranslation","rx":0.3},
        {"id":"wrist","type":"Revolute"},{"id":"slider","type":"Body","m":0.5,"J":0.001,"g":0},
        {"id":"guide","type":"Prismatic","s0":0.39},
        {"id":"crank_body","type":"Body","m":0.01,"J":0.0001,"g":0},
        {"id":"rod_mid","type":"FixedTranslation","rx":0.15},{"id":"rod_body","type":"Body","m":0.2,"J":0.0015,"g":0},
        {"id":"th","type":"probe","signal":"crank_joint.phi"},{"id":"theta","type":"scope"},
        {"id":"sp","type":"probe","signal":"guide.s"},{"id":"s","type":"scope"}],
      "connections":[["th","theta"],["sp","s"]],
      "links":[["world.frame","crank_joint.frame_a"],["crank_joint.frame_b","flywheel.frame"],["crank_joint.frame_b","crank.frame_a"],
        ["crank.frame_b","crank_body.frame"],["crank.frame_b","pin.frame_a"],["pin.frame_b","rod.frame_a"],["pin.frame_b","rod_mid.frame_a"],["rod_mid.frame_b","rod_body.frame"],
        ["rod.frame_b","wrist.frame_a"],["wrist.frame_b","slider.frame"],
        ["world.frame","guide.frame_a"],["guide.frame_b","slider.frame"]]}"#);
    let (rc, l) = (0.1, 0.3);
    let mut worst = 0.0f64;
    for k in 0..r.t.len() {
        let th = r.signals["theta"][k];
        let want = rc * th.cos() + (l * l - (rc * th.sin()).powi(2)).sqrt();
        worst = worst.max((r.signals["s"][k] - want).abs());
    }
    assert!(worst < 1e-7, "slider off by {worst}");
    // it turns: several revolutions without gravity or friction
    let last = *r.signals["theta"].last().unwrap();
    assert!(last > 0.3 + 2.0 * std::f64::consts::TAU, "{last}");
}


fn example(name: &str) -> SimResult {
    let m = load_model(&format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    simulate(&m).unwrap()
}

/// examples/double_pendulum.nsim runs, and its tip stays within reach of the pivot.
#[test]
fn example_double_pendulum() {
    let r = example("double_pendulum");
    let n = r.t.len();
    assert!(n > 900);
    for k in 0..n {
        let (a, b) = (r.signals["joint_angles[1]"][k], r.signals["joint_angles[2]"][k]);
        assert!(a.is_finite() && b.is_finite());
        // the tip at the end of both bars, as the angles place it
        let (x, y) = (r.signals["path:x"][k], r.signals["path:y"][k]);
        assert!((x - (a.cos() + 0.7 * (a + b).cos())).abs() < 1e-6 && (y - (a.sin() + 0.7 * (a + b).sin())).abs() < 1e-6, "{x} {y}");
    }
}

/// examples/slider_crank.nsim: the slider stays on the crank's kinematics and the motor
/// speeds the crank up against the spring.
#[test]
fn example_slider_crank() {
    let r = example("slider_crank");
    let mut worst = 0.0f64;
    for k in 0..r.t.len() {
        let th = r.signals["crank_angle"][k];
        worst = worst.max((r.signals["slider_travel"][k] - (0.1 * th.cos() + (0.09 - (0.1 * th.sin()).powi(2)).sqrt())).abs());
    }
    assert!(worst < 1e-6, "{worst}");
    assert!(*r.signals["crank_angle"].last().unwrap() > 15.0);
}

/// The same compiled slider crank simulated twice gives the same numbers: each run starts the
/// network's Newton iterations from the guesses it was built with, not from where the last run
/// left them (which moved the crank's angle by whole turns and the signals by 2e-7).
#[test]
fn a_compiled_model_simulates_the_same_twice() {
    let m = load_model(&format!("{}/../../examples/slider_crank.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let c = Compiled::new(&m).unwrap();
    let (a, xa, _) = numera_sim::engine::simulate_final(&c).unwrap();
    let (b, xb, _) = numera_sim::engine::simulate_final(&c).unwrap();
    assert_eq!(a.t, b.t);
    assert_eq!(xa, xb);
    for (k, v) in &a.signals {
        assert_eq!(v, &b.signals[k], "{k}");
    }
}

/// A wheel rolling down a slope without slipping: s'' = -g sin α / (1 + J / (m R²)), and the
/// ground holds it with the normal force m g cos α.
#[test]
fn rolling_wheel_rolls_down_a_slope() {
    let (m, j, r, alpha, g) = (2.0, 0.05, 0.25, -0.3f64, 9.81);
    let res = run(&format!(
        r#"{{"name":"wheel","dt":0.01,"t_end":2,"solver":"rodas4","rtol":1e-9,"atol":1e-11,
      "blocks":[{{"id":"wheel","type":"RollingWheel","R":{r},"alpha":{alpha},"s0":0.5}},{{"id":"disc","type":"Body","m":{m},"J":{j}}},
        {{"id":"ps","type":"probe","signal":"wheel.s"}},{{"id":"pn","type":"probe","signal":"wheel.fn"}},{{"id":"S","type":"FrameSensor"}},
        {{"id":"s","type":"scope"}},{{"id":"fn","type":"scope"}},{{"id":"phi","type":"scope"}}],
      "connections":[["ps","s"],["pn","fn"],["S:3","phi"]],
      "links":[["wheel.frame","disc.frame"],["S.frame","disc.frame"]]}}"#
    ));
    let a = -g * alpha.sin() / (1.0 + j / (m * r * r));
    for (k, &t) in res.t.iter().enumerate() {
        let s = 0.5 + 0.5 * a * t * t;
        assert!((res.signals["s"][k] - s).abs() < 1e-6, "t = {t}: s {} vs {s}", res.signals["s"][k]);
        assert!((res.signals["fn"][k] - m * g * alpha.cos()).abs() < 1e-6, "t = {t}: fn {}", res.signals["fn"][k]);
        // rolling: the angle turns back as the wheel travels
        assert!((res.signals["phi"][k] + (s - 0.5) / r).abs() < 1e-6, "t = {t}: phi");
    }
}

/// A body tied to the world by a damper alone (no gravity): its speed and angular speed
/// decay as e^(-d t / m) and e^(-dr t / J).
#[test]
fn planar_damper_slows_a_body() {
    let (m, j, d, dr) = (2.0, 0.1, 4.0, 0.3);
    let res = run(&format!(
        r#"{{"name":"damper","dt":0.01,"t_end":2,"solver":"rodas4","rtol":1e-9,"atol":1e-11,
      "blocks":[{{"id":"world","type":"PlanarFixed"}},{{"id":"damp","type":"PlanarDamper","d":{d},"dr":{dr}}},
        {{"id":"b","type":"Body","m":{m},"J":{j},"g":0,"vx0":1,"vy0":-0.5,"w0":2}},
        {{"id":"V","type":"FrameSpeedSensor"}},{{"id":"P","type":"FrameSensor"}},{{"id":"vx","type":"scope"}},{{"id":"vy","type":"scope"}},{{"id":"w","type":"scope"}},{{"id":"x","type":"scope"}}],
      "connections":[["V:1","vx"],["V:2","vy"],["V:3","w"],["P:1","x"]],
      "links":[["world.frame","damp.frame_a"],["damp.frame_b","b.frame"],["V.frame","b.frame"],["P.frame","b.frame"]]}}"#
    ));
    for (k, &t) in res.t.iter().enumerate() {
        let e = (-d * t / m).exp();
        assert!((res.signals["vx"][k] - e).abs() < 1e-6, "t = {t}: vx");
        assert!((res.signals["vy"][k] + 0.5 * e).abs() < 1e-6, "t = {t}: vy");
        assert!((res.signals["x"][k] - m / d * (1.0 - e)).abs() < 1e-6, "t = {t}: x");
        assert!((res.signals["w"][k] - 2.0 * (-dr * t / j).exp()).abs() < 1e-6, "t = {t}: w");
    }
}
