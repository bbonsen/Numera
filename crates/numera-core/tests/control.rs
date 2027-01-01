//! Control toolbox checks against textbook results.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
/// Values in column order; a complex value gives its real parts, then its imaginary parts.
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    match it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")) {
        Value::Complex(z) => z.re.data.iter().chain(&z.im.data).copied().collect(),
        v => v.to_matrix().unwrap().data.into_vec(),
    }
}
fn scalar(it: &Interpreter, n: &str) -> f64 {
    let v = num(it, n);
    assert_eq!(v.len(), 1, "{n} = {v:?}");
    v[0]
}
fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= tol * y.abs().max(1.0), "{a:?} vs {b:?}");
    }
}
fn shown(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}

#[test]
fn model_display_and_conversions() {
    let mut it = Interpreter::new();
    assert_eq!(shown(&mut it, "G = tf([1 2], [1 3 2])"), "G(s) = (s + 2) / (s^2 + 3 s + 2)\n");
    assert_eq!(shown(&mut it, "s = tf(\"s\"); H = 4 / (s^2 + 2*s + 4)"), "H(s) = 4 / (s^2 + 2 s + 4)\n");
    assert_eq!(shown(&mut it, "Z = zpk(G)"), "Z(s) = (s + 2) / ((s + 1) (s + 2))\n");
    assert_eq!(shown(&mut it, "P = zpk([], [-1 2; -1 -2; 0 0], -3)"), "P(s) = -3 / (s (s^2 + 2 s + 5))\n");
    assert_eq!(shown(&mut it, "D = tf(1, [1 -0.5], 0.1)"), "D(z) = 1 / (z - 0.5)\n  Sample time: 0.1 s\n");
    assert_eq!(shown(&mut it, "M = minreal(G)"), "M(s) = 1 / (s + 1)\n");
    assert!(shown(&mut it, "S = ss(H)").starts_with("S = state-space model: 2 states, 1 input, 1 output (continuous)"));
    // round trips
    let it = run("G = tf([2 3], [1 4 5 6]); [n, d] = tfdata(tf(ss(G))); [n2, d2] = tfdata(tf(zpk(G))); c = class(zpk(G));");
    close(&num(&it, "n"), &[2.0, 3.0], 1e-9);
    close(&num(&it, "d"), &[1.0, 4.0, 5.0, 6.0], 1e-9);
    close(&num(&it, "n2"), &[2.0, 3.0], 1e-9);
    close(&num(&it, "d2"), &[1.0, 4.0, 5.0, 6.0], 1e-9);
    assert_eq!(it.get_var("c"), Some(&Value::Char("zpk".into())));
    // poles and zeros: a column, complex when needed
    let it = run("p = pole(tf(1, [1 3 2])); q = pole(tf(1, [1 2 5])); z = zero(tf([1 -1], [1 2 5]));");
    close(&num(&it, "p"), &[-1.0, -2.0], 1e-12);
    close(&num(&it, "q"), &[-1.0, -1.0, 2.0, -2.0], 1e-12);
    close(&num(&it, "z"), &[1.0], 1e-12);
}

#[test]
fn interconnection_and_operators() {
    let it = run(
        "s = tf(\"s\"); G = 1 / (s * (s + 1)); \
         [n1, d1] = tfdata(feedback(G, 1)); \
         [n2, d2] = tfdata(G / (1 + G)); \
         [n3, d3] = tfdata(series(tf(1, [1 1]), tf(2, [1 2]))); \
         [n4, d4] = tfdata(parallel(tf(1, [1 1]), tf(1, [1 2]))); \
         [n5, d5] = tfdata(feedback(G, 1, +1)); \
         [n6, d6] = tfdata(-G^2); \
         [n7, d7] = tfdata(tf(feedback(ss(G), 1)));",
    );
    close(&num(&it, "n1"), &[1.0], 1e-12);
    close(&num(&it, "d1"), &[1.0, 1.0, 1.0], 1e-12);
    // G/(1+G) without cancellation has the same poles plus the extra factor
    let d2 = num(&it, "d2");
    assert_eq!(d2.len(), 5);
    close(&num(&it, "n3"), &[2.0], 1e-12);
    close(&num(&it, "d3"), &[1.0, 3.0, 2.0], 1e-12);
    close(&num(&it, "n4"), &[2.0, 3.0], 1e-12);
    close(&num(&it, "d4"), &[1.0, 3.0, 2.0], 1e-12);
    close(&num(&it, "d5"), &[1.0, 1.0, -1.0], 1e-12);
    close(&num(&it, "n6"), &[-1.0], 1e-12);
    close(&num(&it, "d6"), &[1.0, 2.0, 1.0, 0.0, 0.0], 1e-12);
    close(&num(&it, "n7"), &[1.0], 1e-9);
    close(&num(&it, "d7"), &[1.0, 1.0, 1.0], 1e-9);

    // a MIMO state-space feedback loop: closed-loop A matrix is A - B K C
    let it = run("A = [0 1; -2 -3]; B = eye(2); C = eye(2); sys = feedback(ss(A, B, C, 0), 2 * eye(2)); [Ac, Bc] = ssdata(sys);");
    close(&num(&it, "Ac"), &[-2.0, -2.0, 1.0, -5.0], 1e-12);

    let mut it = Interpreter::new();
    let err = it.eval("tf(1, [1 1]) * tf(1, [1 1], 0.1)").unwrap_err();
    assert!(err.message.contains("different sample times"), "{err}");
    let err = it.eval("x = tf(1, [1 1]) + [1 2]").unwrap_err();
    assert!(err.to_string().contains("system") || err.to_string().contains("size"), "{err}");
}

#[test]
fn second_order_step_overshoot() {
    // ζ = 0.5, ωn = 2: overshoot e^(-πζ/√(1-ζ²)) = 16.30 %, peak time π/(ωn √(1-ζ²))
    let z: f64 = 0.5;
    let wn: f64 = 2.0;
    let it = run(
        "G = tf(4, [1 2 4]); [y, t] = step(G, 0:0.001:8); pk = max(y); yend = y(end); \
         S = stepinfo(G); os = S.Overshoot; ts = S.SettlingTime; tp = S.PeakTime; yf = S.SettlingMax; pkS = S.Peak;",
    );
    let os_exact = (-std::f64::consts::PI * z / (1.0 - z * z).sqrt()).exp();
    let tp_exact = std::f64::consts::PI / (wn * (1.0 - z * z).sqrt());
    close(&[scalar(&it, "pk")], &[1.0 + os_exact], 1e-6);
    close(&[scalar(&it, "yend")], &[1.0], 1e-3);
    close(&[scalar(&it, "os")], &[100.0 * os_exact], 1e-3);
    assert!((scalar(&it, "tp") - tp_exact).abs() < 1e-4);
    close(&[scalar(&it, "yf"), scalar(&it, "pkS")], &[1.0 + os_exact, 1.0 + os_exact], 1e-6);
    // 2 % settling time is about 4 / (ζ ωn) = 4 s
    let ts = scalar(&it, "ts");
    assert!((3.0..4.5).contains(&ts), "settling time {ts}");
}

#[test]
fn stepinfo_returns_matlab_s_struct() {
    // a first-order lag: rise (10 % to 90 %) ln 9, 2 % settling ln 50, no overshoot
    let it = run(
        "S = stepinfo(tf(1, [1 1])); names = isequal(fieldnames(S)', {'RiseTime', 'TransientTime', 'SettlingTime', 'SettlingMin', 'SettlingMax', 'Overshoot', 'Undershoot', 'Peak', 'PeakTime'}); \
         tr = S.RiseTime; ts = S.SettlingTime; tt = S.TransientTime; os = S.Overshoot; us = S.Undershoot; smin = S.SettlingMin; \
         S5 = stepinfo(tf(1, [1 1]), \"SettlingTimeThreshold\", 0.05, \"RiseTimeLimits\", [0.05 0.95]); ts5 = S5.SettlingTime; tr5 = S5.RiseTime; \
         N = stepinfo(tf([-1 1], [1 2 1])); un = N.Undershoot; \
         M = stepinfo([tf(1, [1 1]) tf(2, [1 3]); tf(4, [1 2 4]) tf(1, [1 1])]); msize = size(M); mos = M(2, 1).Overshoot; \
         U = stepinfo(tf(1, [1 -1])); upk = U.Peak; urt = U.RiseTime; \
         t = 0:0.001:10; D = stepinfo(2 + (1 - exp(-t)), t, 3, 2); dtr = D.RiseTime; dos = D.Overshoot; \
         Y = stepinfo([1 - exp(-t); 1 - exp(-2*t)]', t, 1); ysize = size(Y); y2 = Y(2).RiseTime; \
         Z = stepinfo(c2d(tf(1, [1 1]), 0.1)); zst = Z.SettlingTime;",
    );
    assert_eq!(scalar(&it, "names"), 1.0, "the fields in MATLAB's order");
    close(&[scalar(&it, "tr"), scalar(&it, "ts"), scalar(&it, "tt")], &[9f64.ln(), 50f64.ln(), 50f64.ln()], 1e-4);
    close(&[scalar(&it, "os"), scalar(&it, "us")], &[0.0, 0.0], 1e-9);
    // the smallest sample once it has reached 90 %
    close(&[scalar(&it, "smin")], &[0.9], 1e-3);
    close(&[scalar(&it, "ts5"), scalar(&it, "tr5")], &[20f64.ln(), 19f64.ln()], 1e-4);
    // (1 - s)/(s + 1)²: y = 1 - (1 + 2t) e^-t dips to 1 - 2/√e at t = 0.5
    close(&[scalar(&it, "un")], &[100.0 * (2.0 / 0.5f64.exp() - 1.0)], 1e-4);
    // one struct per output and input; (2, 1) is ζ = 0.5
    assert_eq!(num(&it, "msize"), [2.0, 2.0]);
    close(&[scalar(&it, "mos")], &[100.0 * (-std::f64::consts::PI * 0.5 / 0.75f64.sqrt()).exp()], 1e-4);
    assert!(scalar(&it, "upk").is_infinite() && scalar(&it, "urt").is_nan());
    // data from 2 to 3, and one struct per column
    close(&[scalar(&it, "dtr"), scalar(&it, "dos")], &[9f64.ln(), 0.0], 1e-4);
    assert_eq!(num(&it, "ysize"), [2.0, 1.0]);
    close(&[scalar(&it, "y2")], &[9f64.ln() / 2.0], 1e-3);
    // a discrete system settles at a sample: e^(-0.1 k) ≤ 0.02 from k = 40 (k ≥ 10 ln 50 = 39.1)
    close(&[scalar(&it, "zst")], &[4.0], 1e-9);
    let mut it = Interpreter::new();
    assert!(it.eval("[a, b] = stepinfo(tf(1, [1 1]))").unwrap_err().message.contains("one struct"));
    assert!(it.eval("stepinfo(tf(1, [1 1]), \"SettlingTime\", 0.1)").unwrap_err().message.contains("unknown option"));
    assert!(it.eval("stepinfo(tf(1, [1 1]), \"RiseTimeLimits\", [0.9 0.1])").unwrap_err().message.contains("RiseTimeLimits"));
}

#[test]
fn impulse_and_lsim() {
    let it = run("[y, t] = impulse(tf(1, [1 1]), 0:0.01:3); e = max(abs(y - exp(-t)));");
    assert!(scalar(&it, "e") < 1e-12);
    // steady-state sine response amplitude equals |G(jw)|
    let it = run(
        "G = tf(1, [1 1]); t = 0:0.001:30; u = sin(2 * t); [y, tt] = lsim(G, u, t); \
         amp = max(abs(y(end-4000:end))); [m, p, w] = bode(G, [2 3 4]);",
    );
    close(&[scalar(&it, "amp")], &[1.0 / 5f64.sqrt()], 1e-3);
    close(&num(&it, "m")[..1], &[1.0 / 5f64.sqrt()], 1e-12);
    close(&num(&it, "p")[..1], &[-(2f64.atan().to_degrees())], 1e-12);
    // lsim from an initial state with zero input: x' = -x
    let it = run("sys = ss(-1, 1, 1, 0); t = 0:0.1:1; [y, tt] = lsim(sys, zeros(size(t)), t, 2); e = max(abs(y' - 2 * exp(-t)));");
    assert!(scalar(&it, "e") < 1e-12);
    // discrete step of a first-order lag: y[k] = 1 - 0.5^k
    let it = run("[y, t] = step(tf([0.5], [1 -0.5], 1), 5);");
    close(&num(&it, "y"), &[0.0, 0.5, 0.75, 0.875, 0.9375, 0.96875], 1e-12);
    close(&num(&it, "t"), &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], 1e-12);
}

#[test]
fn margins_of_a_known_loop() {
    // L(s) = 1 / (s (s + 1) (s + 2)): phase crossover at √2, |L(j√2)| = 1/6.
    let it = run("[Gm, Pm, Wcg, Wcp] = margin(tf(1, [1 3 2 0]));");
    close(&[scalar(&it, "Gm")], &[6.0], 1e-9);
    close(&[scalar(&it, "Wcg")], &[2f64.sqrt()], 1e-9);
    let wcp = scalar(&it, "Wcp");
    let mag = 1.0 / (wcp * (wcp * wcp + 1.0).sqrt() * (wcp * wcp + 4.0).sqrt());
    close(&[mag], &[1.0], 1e-9);
    let pm = 180.0 - 90.0 - wcp.atan().to_degrees() - (wcp / 2.0).atan().to_degrees();
    close(&[scalar(&it, "Pm")], &[pm], 1e-9);
    assert!((pm - 53.41).abs() < 0.01);
    // a loop that never crosses -180°: infinite gain margin
    let it = run("[Gm, Pm, Wcg, Wcp] = margin(tf(10, [1 1]));");
    assert!(scalar(&it, "Gm").is_infinite());
    close(&[scalar(&it, "Pm")], &[180.0 - 99f64.sqrt().atan().to_degrees()], 1e-9);
    // discrete: c2d keeps the gain margin close for a fast sample rate
    let it = run("[Gm, Pm] = margin(c2d(tf(1, [1 3 2 0]), 0.01));");
    assert!((scalar(&it, "Gm") - 6.0).abs() < 0.15);
}

#[test]
fn discretization_known_values() {
    // ZOH of 1/(s+1): (1 - e^-T) / (z - e^-T)
    let it = run("[n, d] = tfdata(c2d(tf(1, [1 1]), 0.1)); [n2, d2] = tfdata(c2d(tf(1, [1 1]), 0.1, \"tustin\"));");
    let a = (-0.1f64).exp();
    close(&num(&it, "n"), &[1.0 - a], 1e-12);
    close(&num(&it, "d"), &[1.0, -a], 1e-12);
    // Tustin: T/(2+T) (z + 1) / (z - (2-T)/(2+T))
    close(&num(&it, "n2"), &[0.1 / 2.1, 0.1 / 2.1], 1e-12);
    close(&num(&it, "d2"), &[1.0, -1.9 / 2.1], 1e-12);
    // round trips
    let it = run(
        "G = tf([1 3], [1 2 5]); [n, d] = tfdata(d2c(c2d(G, 0.05))); [n2, d2] = tfdata(d2c(c2d(G, 0.05, \"tustin\"), \"tustin\")); \
         g = dcgain(c2d(G, 0.2));",
    );
    close(&num(&it, "n"), &[1.0, 3.0], 1e-7);
    close(&num(&it, "d"), &[1.0, 2.0, 5.0], 1e-7);
    close(&num(&it, "n2"), &[1.0, 3.0], 1e-9);
    close(&num(&it, "d2"), &[1.0, 2.0, 5.0], 1e-9);
    close(&[scalar(&it, "g")], &[0.6], 1e-9);
}

#[test]
fn lqr_solves_the_riccati_equation() {
    // double integrator, Q = I, R = 1: K = [1 √3]
    let it = run("[K, S, e] = lqr([0 1; 0 0], [0; 1], eye(2), 1);");
    close(&num(&it, "K"), &[1.0, 3f64.sqrt()], 1e-10);
    close(&num(&it, "S"), &[3f64.sqrt(), 1.0, 1.0, 3f64.sqrt()], 1e-10);
    close(&num(&it, "e"), &[-3f64.sqrt() / 2.0, -3f64.sqrt() / 2.0, 0.5, -0.5], 1e-10);
    // CARE residual for an unstable, multi-input system
    let it = run(
        "A = [1 2 0; -1 0.5 1; 0 3 -2]; B = [1 0; 0 0; 0 1]; Q = diag([1 2 3]); R = [2 0.5; 0.5 1]; \
         [K, X] = lqr(A, B, Q, R); res = norm(A'*X + X*A - X*B*inv(R)*B'*X + Q); \
         k2 = norm(K - inv(R)*B'*X); ev = eig(A - B*K, \"parts\"); cl = max(ev(:, 1)); sym = norm(X - X');",
    );
    assert!(scalar(&it, "res") < 1e-9, "CARE residual {}", scalar(&it, "res"));
    assert!(scalar(&it, "k2") < 1e-9);
    assert!(scalar(&it, "cl") < 0.0);
    assert!(scalar(&it, "sym") < 1e-12);
    // DARE residual
    let it = run(
        "A = [1.1 0.2; 0 0.9]; B = [0; 1]; Q = eye(2); R = 1; [K, X] = dlqr(A, B, Q, R); \
         res = norm(A'*X*A - X - A'*X*B*inv(R + B'*X*B)*B'*X*A + Q); r = max(abs(eig(A - B*K)));",
    );
    assert!(scalar(&it, "res") < 1e-9);
    assert!(scalar(&it, "r") < 1.0);
    // lyap
    let it = run("A = [-1 2; 0 -3]; Q = [1 0; 0 2]; X = lyap(A, Q); r = norm(A*X + X*A' + Q);");
    assert!(scalar(&it, "r") < 1e-12);
    // not stabilizable
    let mut it = Interpreter::new();
    assert!(it.eval("lqr([1 0; 0 1], [1; 0], eye(2), 1)").unwrap_err().message.contains("stabilizing"));
}

#[test]
fn pole_placement_hits_its_targets() {
    // SISO (Ackermann), complex targets
    let it = run(
        "A = [0 1 0; 0 0 1; -1 -2 -3]; B = [0; 0; 1]; K = place(A, B, [-2 1; -2 -1; -5 0]); p = eig(A - B*K, \"parts\");",
    );
    let p = num(&it, "p");
    let mut got: Vec<(f64, f64)> = (0..3).map(|i| (p[i], p[i + 3])).collect();
    got.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let want = [(-5.0, 0.0), (-2.0, -1.0), (-2.0, 1.0)];
    for (g, w) in got.iter().zip(want) {
        assert!((g.0 - w.0).abs() < 1e-8 && (g.1 - w.1).abs() < 1e-8, "{got:?}");
    }
    // ctrl canonical: K = desired coefficients - open-loop coefficients
    close(&num(&it, "K"), &[25.0 - 1.0, 25.0 - 2.0, 9.0 - 3.0], 1e-9);
    // multi-input
    let it = run(
        "A = [0 1 0 0; 0 0 1 0; 0 0 0 1; 1 -2 3 -1]; B = [0 0; 1 0; 0 0; 0 1]; \
         K = place(A, B, [-1 -2 -3 -4]); p = sort(eig(A - B*K));",
    );
    close(&num(&it, "p"), &[-4.0, -3.0, -2.0, -1.0], 1e-7);
    // controllability / observability
    let it = run("A = [0 1; -2 -3]; Wc = ctrb(A, [0; 1]); Wo = obsv(A, [1 0]); r = rank(ctrb(ss(A, [0; 1], [1 0], 0)));");
    close(&num(&it, "Wc"), &[0.0, 1.0, 1.0, -3.0], 1e-12);
    close(&num(&it, "Wo"), &[1.0, 0.0, 0.0, 1.0], 1e-12);
    close(&[scalar(&it, "r")], &[2.0], 0.0);
    let mut it = Interpreter::new();
    assert!(it.eval("place([1 0; 0 2], [1; 0], [-1 -2])").unwrap_err().message.contains("not controllable"));
}

#[test]
fn root_locus_starts_at_the_open_loop_poles() {
    let it = run("[re, im, k] = rlocus(tf(1, [1 3 2 0]), [0 6]);");
    let re = num(&it, "re");
    let im = num(&it, "im");
    // k = 0: poles 0, -1, -2 (column-major: the first column holds the k = 0 poles)
    let mut k0: Vec<f64> = re[..3].to_vec();
    k0.sort_by(f64::total_cmp);
    close(&k0, &[-2.0, -1.0, 0.0], 1e-9);
    // k = 6 is the gain margin: a pair on the imaginary axis at ±j√2
    let w: Vec<f64> = im[3..].iter().map(|v| v.abs()).collect();
    assert!(w.iter().filter(|v| (**v - 2f64.sqrt()).abs() < 1e-6).count() == 2, "{re:?} {im:?}");
}

#[test]
fn plots_when_no_output_is_requested() {
    let mut it = Interpreter::new();
    it.eval("G = tf(1, [1 0.8 1]); step(G); bode(G); margin(G); nyquist(G); rlocus(G); impulse(G, c2d(G, 0.2)); lsim(G, ones(1, 101), 0:0.1:10)")
        .unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 7);
    assert_eq!(figs[1].panels.len(), 2);
    assert!(figs[1].panels.iter().all(|p| p.xlog));
    assert!(figs[2].title.as_deref().unwrap().starts_with("Gm = Inf, Pm = "));
    assert_eq!(figs[5].series[1].kind, numera_core::plot::PlotKind::Stairs);
    for f in &figs {
        assert!(f.to_svg().starts_with("<svg"));
    }
    // with an output: values, no figure
    it.eval("[y, t] = step(G);").unwrap();
    assert!(it.take_figures().is_empty());
}

// ------------------------------------------------------------ MIMO, delays, PID, Kalman

#[test]
fn mimo_transfer_matrices_index_and_convert() {
    let mut it = Interpreter::new();
    let d = shown(&mut it, "s = tf(\"s\"); G = [1/(s+1), 2/(s+2); (s+3)/(s^2+3*s+2), 1/(s+4)]");
    assert!(d.starts_with("G = 2×2 transfer function matrix (continuous)\n  G(1,1) = 1 / (s + 1)\n"), "{d}");
    assert_eq!(shown(&mut it, "G12 = G(1, 2)"), "G12(s) = 2 / (s + 2)\n");
    // transmission zeros: det G = -(s^2 + 10 s + 20) / ((s+1)(s+2)^2(s+4))
    let it = run(
        "s = tf(\"s\"); G = [1/(s+1), 2/(s+2); (s+3)/(s^2+3*s+2), 1/(s+4)]; z = tzero(G); \
         S = ss(G); [A, B, C, D] = ssdata(S); n = size(A, 1); \
         [n21, d21] = tfdata(tf(S)(2, 1)); col2 = G(:, 2); [p2, m2] = size(ssdata(ss(col2))); \
         k = dcgain(G); M = 2 * G; [nm, dm] = tfdata(M(2, 2));",
    );
    let r5 = 5f64.sqrt();
    close(&num(&it, "z"), &[-5.0 + r5, -5.0 - r5], 1e-8);
    assert_eq!(scalar(&it, "n"), 4.0); // McMillan degree
    close(&num(&it, "n21"), &[1.0, 3.0], 1e-8);
    close(&num(&it, "d21"), &[1.0, 3.0, 2.0], 1e-8);
    close(&num(&it, "k"), &[1.0, 1.5, 1.0, 0.25], 1e-9);
    close(&num(&it, "nm"), &[2.0], 1e-12);
    close(&num(&it, "dm"), &[1.0, 4.0], 1e-12);
    // tzero of a non-square state-space system: (s+1)/(s+2)^2 and (s+1)/(s+3) share the zero -1
    let it = run("s = tf(\"s\"); z = tzero(ss([(s+1)/(s+2)^2; (s+1)/(s+3)]));");
    close(&num(&it, "z"), &[-1.0], 1e-6);
}

#[test]
fn minreal_removes_hidden_states() {
    // mode -2 is unreachable, mode -3 unobservable
    let it = run(
        "H = ss([-1 0 0; 0 -2 0; 0 0 -3], [1; 0; 1], [1 1 0], 0); M = minreal(H); [A, B, C, D] = ssdata(M); \
         [n, d] = tfdata(M);",
    );
    close(&num(&it, "A"), &[-1.0], 1e-9);
    close(&num(&it, "n"), &[1.0], 1e-9);
    close(&num(&it, "d"), &[1.0, 1.0], 1e-9);
    // a two-input system with a duplicated mode keeps one copy
    let it = run("S = ss(-eye(2), eye(2), [1 1], [0 0]); M = minreal(S); n = size(ssdata(M), 1);");
    assert_eq!(scalar(&it, "n"), 1.0);
}

#[test]
fn time_delays_exact_and_pade() {
    let mut it = Interpreter::new();
    assert_eq!(shown(&mut it, "s = tf(\"s\"); D = exp(-0.5*s) / (s + 1)"), "D(s) = exp(-0.5 s) * 1 / (s + 1)\n");
    let it = run(
        "s = tf(\"s\"); D = exp(-0.5*s) / (s + 1); d = D.InputDelay; \
         t = 0:0.01:3; y = step(D, t); \
         E = tf(1, [1 1], \"InputDelay\", 0.537); y2 = step(E, t); \
         [mag, ph, w] = bode(D, [2 2.0001]); \
         [num, den] = pade(0.5, 2); P = pade(D, 3); [np, dp] = tfdata(P); \
         [Gm, Pm, Wcg, Wcp] = margin(2 * exp(-0.2*s) / (s + 1)); \
         F = tf(1, [1 1]); F.InputDelay = 0.25; f = F.InputDelay; \
         Dz = tf(1, [1 -0.5], 0.1, \"InputDelay\", 0.3); yz = step(Dz, 0:0.1:0.6);",
    );
    assert_eq!(scalar(&it, "d"), 0.5);
    assert_eq!(scalar(&it, "f"), 0.25);
    let t: Vec<f64> = (0..=300).map(|k| k as f64 * 0.01).collect();
    let y = num(&it, "y");
    let y2 = num(&it, "y2");
    for (k, tk) in t.iter().enumerate() {
        let want = if *tk > 0.5 { 1.0 - (-(tk - 0.5)).exp() } else { 0.0 };
        assert!((y[k] - want).abs() < 1e-9, "t = {tk}: {} vs {want}", y[k]);
        // a delay that is not a whole number of steps is exact too
        let want2 = if *tk > 0.537 { 1.0 - (-(tk - 0.537)).exp() } else { 0.0 };
        assert!((y2[k] - want2).abs() < 1e-9, "t = {tk}: {} vs {want2}", y2[k]);
    }
    // phase of exp(-0.5 jw)/(jw + 1) at w = 2: -atan(2) - 1 rad
    let ph = num(&it, "ph")[0];
    assert!((ph - (-(2f64.atan()) - 1.0).to_degrees()).abs() < 1e-6, "{ph}");
    close(&num(&it, "num"), &[0.25 / 12.0, -0.25, 1.0], 1e-12);
    close(&num(&it, "den"), &[0.25 / 12.0, 0.25, 1.0], 1e-12);
    assert_eq!(num(&it, "dp").len(), 5);
    // margins with delay: |G| = 1 at w = √3; Pm = 180 - atan(√3)·180/π - 0.2√3·180/π
    let w3 = 3f64.sqrt();
    close(&[scalar(&it, "Wcp")], &[w3], 1e-6);
    close(&[scalar(&it, "Pm")], &[180.0 - 60.0 - (0.2 * w3).to_degrees()], 1e-6);
    // discrete delay of 3 samples
    let yz = num(&it, "yz");
    close(&yz, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.5, 1.75], 1e-12);
}

#[test]
fn delay_errors_are_friendly() {
    let mut it = Interpreter::new();
    let e = it.eval("s = tf(\"s\"); T = feedback(exp(-s)/(s+1), 1); pole(T)").unwrap_err();
    assert!(e.hint.as_deref().unwrap_or("").contains("pade"), "{e:?}");
    let e = it.eval("tf(T)").unwrap_err();
    assert!(e.message.contains("internal time delays"), "{e:?}");
    let e = it.eval("exp(s + 1)").unwrap_err();
    assert!(e.message.contains("time delay"), "{e:?}");
}

#[test]
fn pid_objects_and_tuning() {
    let mut it = Interpreter::new();
    assert_eq!(
        shown(&mut it, "C = pid(2, 1, 0.5, 0.05)"),
        "C(s) = Kp + Ki 1/s + Kd s/(Tf s + 1)\n  with Kp = 2, Ki = 1, Kd = 0.5, Tf = 0.05\n  (parallel-form PID controller)\n"
    );
    let it = run(
        "C = pid(2, 1, 0.5, 0.05); [n, d] = tfdata(C); S = pidstd(C); [kp, ti, td, nf] = pidstddata(S); \
         [a, b, c, e] = piddata(pidstd(4, 2, 0.5)); ti2 = S.Ti; \
         s = tf(\"s\"); P = 1/(s+1)^3; \
         [C1, wc1, pm1] = pidtune(P, \"PID\", 1); [Gm, Pm, Wcg, Wcp] = margin(C1 * P); \
         [C2, wc2, pm2] = pidtune(P, \"PIDF\"); [Gm2, Pm2, x, Wcp2] = margin(C2 * P); \
         [C3, wc3] = pidtune(exp(-0.3*s)/(s+1), \"PI\"); [x, Pm3] = margin(C3 * exp(-0.3*s)/(s+1)); \
         st = isstable(feedback(pade(C3 * exp(-0.3*s)/(s+1), 4), 1));",
    );
    close(&num(&it, "n"), &[0.6 / 0.05, 2.05 / 0.05, 1.0 / 0.05], 1e-9);
    close(&num(&it, "d"), &[1.0, 20.0, 0.0], 1e-9);
    close(&[scalar(&it, "kp"), scalar(&it, "ti"), scalar(&it, "td"), scalar(&it, "nf")], &[2.0, 2.0, 0.25, 5.0], 1e-12);
    close(&[scalar(&it, "a"), scalar(&it, "b"), scalar(&it, "c"), scalar(&it, "e")], &[4.0, 2.0, 2.0, 0.0], 1e-12);
    assert_eq!(scalar(&it, "ti2"), 2.0);
    close(&[scalar(&it, "Wcp"), scalar(&it, "Pm")], &[1.0, 60.0], 1e-6);
    close(&[scalar(&it, "Wcp2"), scalar(&it, "Pm2")], &[scalar(&it, "wc2"), 60.0], 1e-4);
    close(&[scalar(&it, "Pm3")], &[60.0], 1e-4);
    assert_eq!(scalar(&it, "st"), 1.0);
}

#[test]
fn kalman_and_lqe_solve_the_filter_riccati_equation() {
    let it = run(
        "A = [0 1; -2 -3]; G = [0; 1]; C = [1 0]; Q = 1; R = 0.1; \
         [L, P, E] = lqe(A, G, C, Q, R); \
         res = A*P + P*A' - P*C'*inv(R)*C*P + G*Q*G'; \
         sys = ss(A, [[0; 1] G], C, [0 0]); [kest, L2, P2] = kalman(sys, Q, R); \
         [Ae, Be, Ce, De] = ssdata(kest); \
         Ad = [1 0.1; 0 0.9]; Cd = [1 0]; dsys = ss(Ad, [0 0; 0.1 0.1], Cd, [0 0], 0.1); \
         [kd, Ld, Pd] = kalman(dsys, 2, 0.5); Gd = [0; 0.1]; \
         resd = Ad*Pd*Ad' - Ad*Pd*Cd'*inv(Cd*Pd*Cd' + 0.5)*Cd*Pd*Ad' + Gd*2*Gd' - Pd;",
    );
    assert!(num(&it, "res").iter().all(|v| v.abs() < 1e-9), "{:?}", num(&it, "res"));
    assert!(num(&it, "resd").iter().all(|v| v.abs() < 1e-9), "{:?}", num(&it, "resd"));
    close(&num(&it, "L"), &num(&it, "L2"), 1e-12);
    assert!(num(&it, "E").iter().step_by(1).take(2).all(|re| *re < 0.0));
    // estimator: A - LC, inputs [u y], outputs [ŷ; x̂]
    let (a, l) = (num(&it, "Ae"), num(&it, "L"));
    close(&a, &[-l[0], -2.0 - l[1], 1.0, -3.0], 1e-12);
    assert_eq!(num(&it, "Ce").len(), 6);
    assert_eq!(num(&it, "Be").len(), 4);
}

#[test]
fn sigma_nichols_pzmap() {
    let mut it = Interpreter::new();
    it.eval(
        "s = tf(\"s\"); G = [1/(s+1), 2/(s+2); (s+3)/(s^2+3*s+2), 1/(s+4)]; sigma(G); \
         nichols(1/(s*(s+1)*(s+2))); pzmap(G, tf(1, [1 -0.5], 0.1))",
    )
    .unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 3);
    assert!(figs[0].xlog && figs[0].series.len() == 2);
    assert_eq!(figs[1].xlabel.as_deref(), Some("open-loop phase [deg]"));
    assert!(figs[2].series.iter().any(|s| s.label.as_deref() == Some("unit circle")));
    for f in &figs {
        assert!(f.to_svg().starts_with("<svg"));
    }
    // sigma of a SISO system is its gain; of a static gain matrix its singular values
    let it = run("s = tf(\"s\"); [sv, w] = sigma(1/(s+1), [1 1 1]); sk = sigma(ss([3 0; 0 4]), [1 2]); [p, z] = pzmap(tf([1 1], [1 3 2]));");
    close(&num(&it, "sv"), &[0.5f64.sqrt(); 3], 1e-12);
    close(&num(&it, "sk")[..2], &[4.0, 3.0], 1e-12);
    close(&num(&it, "p"), &[-1.0, -2.0], 1e-12);
    close(&num(&it, "z"), &[-1.0], 1e-12);
}

#[test]
fn control_plots_zoom_and_hover() {
    let mut it = Interpreter::new();
    it.eval(
        "s = tf(\"s\"); G = 4 / (s * (s + 2)); G2 = exp(-0.3*s) * G; \
         bode(G, G2); step(feedback(G, 1)); nichols(G); sigma([G, 1/(s+1); 0, G]); pzmap(G, c2d(G, 0.1)); margin(G); nyquist(G)",
    )
    .unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 7);
    let names = ["bode", "step", "nichols", "sigma", "pzmap", "margin", "nyquist"];
    for (f, name) in figs.iter().zip(names) {
        let path = if f.panels.is_empty() { "" } else { "0" };
        let p = f.panel(path).unwrap();
        // hover on the first finite sample of the first series reads that sample back
        let ser = &p.series[0];
        let k = (0..ser.x.len()).find(|&k| ser.x[k].is_finite() && ser.y[k].is_finite()).unwrap();
        let (x, y) = (ser.x[k], ser.y[k]);
        let span = |v: &[f64], log: bool| {
            let v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).map(|x| if log { x.log10() } else { x }).collect();
            v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
        };
        let pick = f.pick(path, x, y, span(&ser.x, p.xlog).max(1.0), span(&ser.y, p.ylog).max(1.0), 0.08).unwrap_or_else(|| panic!("{name}: no pick"));
        assert!((pick.x - x).abs() <= 1e-9 * x.abs().max(1.0) && (pick.y - y).abs() <= 1e-9 * y.abs().max(1.0), "{name}: {pick:?} vs ({x}, {y})");
        // zooming keeps the axes and renders
        let orig = f.view_state();
        let mut g = f.clone();
        let (lo, hi) = if p.xlog { (x, x * 10.0) } else { (x - 1.0, x + 1.0) };
        assert!(g.set_view(&orig, path, Some((lo, hi)), None), "{name}: not zoomable");
        assert!(g.to_svg().contains("nm-axes"), "{name}");
    }
}

#[test]
fn bode_phase_hover_names_the_system() {
    let mut it = Interpreter::new();
    it.eval("s = tf(\"s\"); bode(1/(s+1), 2/(s+3))").unwrap();
    let f = &it.take_figures()[0];
    let ph = f.panel("1").unwrap();
    assert_eq!(ph.legend_loc, numera_core::plot::LegendLoc::Hidden);
    let s1 = &ph.series[1];
    let k = s1.x.len() / 2;
    let p = f.pick("1", s1.x[k], s1.y[k], 4.0, 90.0, 0.08).unwrap();
    assert_eq!(p.label.as_deref(), Some("system 2"));
    assert!(!f.to_svg().is_empty());
}

// ------------------------------------------------------------ internal delays, identification, reduction

#[test]
fn delays_inside_loops_are_exact() {
    let mut it = Interpreter::new();
    let d = shown(&mut it, "s = tf(\"s\"); T = feedback(exp(-s)/(s+1), 1)");
    assert!(d.starts_with("T = state-space model with internal delays: 1 state, 1 input, 1 output"), "{d}");
    let it = run(
        "s = tf(\"s\"); T = feedback(exp(-s)/(s+1), 1); tau = T.InternalDelay; t = 0:0.01:3; y = step(T, t); k = dcgain(T); \
         [mag, ph] = bode(T, [0.5 0.5 0.5]); [Gm, Pm, Wcg] = margin(exp(-s)/(s+1)); \
         P = exp(-s)/(s+1) + exp(-2*s)/(s+2); y2 = step(P, t); st = isstable(T); \
         Tp = pade(T, 6); yp = step(Tp, t);",
    );
    assert_eq!(scalar(&it, "tau"), 1.0);
    let y = num(&it, "y");
    for (k, &yk) in y.iter().enumerate() {
        let t = k as f64 * 0.01;
        // method of steps: the loop's first two delay intervals
        let e1 = if t >= 1.0 { 1.0 - (-(t - 1.0)).exp() } else { 0.0 };
        let e2 = if t >= 2.0 { 1.0 - (-(t - 2.0)).exp() * (1.0 + t - 2.0) } else { 0.0 };
        assert!((yk - (e1 - e2)).abs() < 1e-5, "t = {t}: {yk} vs {}", e1 - e2);
    }
    // a sum of differently delayed systems is exact as well
    for (k, &yk) in num(&it, "y2").iter().enumerate() {
        let t = k as f64 * 0.01;
        let want = if t >= 1.0 { 1.0 - (-(t - 1.0)).exp() } else { 0.0 } + if t >= 2.0 { 0.5 * (1.0 - (-2.0 * (t - 2.0)).exp()) } else { 0.0 };
        assert!((yk - want).abs() < 1e-5, "t = {t}: {yk} vs {want}");
    }
    assert!((scalar(&it, "k") - 0.5).abs() < 1e-12);
    // |T(j/2)| with G = e^{-jw}/(1 + jw)
    let w: f64 = 0.5;
    let (gr, gi) = ((-w).cos(), (-w).sin());
    let (dr, di) = (1.0, w);
    let den2 = dr * dr + di * di;
    let (re, im) = ((gr * dr + gi * di) / den2, (gi * dr - gr * di) / den2);
    let t_abs = re.hypot(im) / (1.0 + re).hypot(im);
    assert!((num(&it, "mag")[0] - t_abs).abs() < 1e-12);
    // phase crossover of e^{-s}/(s+1): atan(w) + w = π, Gm = sqrt(1 + w²)
    let wcg = scalar(&it, "Wcg");
    assert!((wcg.atan() + wcg - std::f64::consts::PI).abs() < 1e-8);
    assert!((scalar(&it, "Gm") - (1.0 + wcg * wcg).sqrt()).abs() < 1e-8);
    assert_eq!(scalar(&it, "st"), 1.0);
    let yp = num(&it, "yp");
    // Padé converges to the exact response (it rings briefly at each delay edge)
    assert!(y.iter().zip(&yp).all(|(a, b)| (a - b).abs() < 0.03));
    assert!(y[150..].iter().zip(&yp[150..]).all(|(a, b)| (a - b).abs() < 0.002));
    // discrete loops with delays become exact shift registers
    let it = run("s = tf(\"s\"); Pd = c2d(1/(s+1), 0.1); Pd.InputDelay = 0.3; [n, d] = tfdata(feedback(Pd, 1));");
    let a = (-0.1f64).exp();
    close(&num(&it, "d"), &[1.0, -a, 0.0, 0.0, 1.0 - a], 1e-9);
}

#[test]
fn discrete_pidtune_and_correlated_kalman() {
    let it = run(
        "s = tf(\"s\"); Pz = c2d(1/(s+1)^2, 0.1); [C, wc, pm] = pidtune(Pz, \"PI\"); [Gm, Pm, Wcg, Wcp] = margin(C*Pz); \
         [C2, wc2] = pidtune(Pz, \"PIDF\", 1.5); [x, Pm2, y, Wcp2] = margin(C2*Pz); ts = C2.Ts; \
         Ad = [1 0.1; 0 0.9]; Cd = [1 0]; Gd = [0; 0.1]; dsys = ss(Ad, [0 0; 0.1 0.1], Cd, [0 0], 0.1); \
         [kd, L, P] = kalman(dsys, 2, 0.5, 0.3); Nb = Gd*0.3; \
         res = Ad*P*Ad' + Gd*2*Gd' - (Ad*P*Cd' + Nb)*inv(Cd*P*Cd' + 0.5)*(Ad*P*Cd' + Nb)' - P;",
    );
    close(&[scalar(&it, "Pm"), scalar(&it, "Wcp")], &[60.0, scalar(&it, "wc")], 1e-4);
    close(&[scalar(&it, "Pm2"), scalar(&it, "Wcp2")], &[60.0, 1.5], 1e-4);
    assert_eq!(scalar(&it, "ts"), 0.1);
    assert!(num(&it, "res").iter().all(|v| v.abs() < 1e-10), "{:?}", num(&it, "res"));
}

#[test]
fn identification_recovers_known_models() {
    let it = run(
        "s = tf(\"s\"); G = (2*s + 3) / (s^2 + 1.2*s + 4); Ts = 0.05; t = 0:Ts:20; \
         u = sign(sin(0.7*t)) + 0.5*sign(sin(2.3*t + 1)); y = lsim(G, u, t); \
         [Ge, fit] = tfest(y, u, Ts, 2, 1); [ne, de] = tfdata(Ge); \
         Gd = c2d(G, Ts); yd = lsim(Gd, u, t); [Ga, fa] = arx(yd, u, Ts, [2 2 1]); [na, da] = tfdata(Ga); [nd, dd] = tfdata(Gd);",
    );
    close(&num(&it, "ne"), &[2.0, 3.0], 1e-5);
    close(&num(&it, "de"), &[1.0, 1.2, 4.0], 1e-5);
    assert!(scalar(&it, "fit") > 99.99);
    close(&num(&it, "da"), &num(&it, "dd"), 1e-8);
    close(&num(&it, "na")[1..], &num(&it, "nd")[1..], 1e-8);
    assert!(scalar(&it, "fa") > 99.999);
}

/// MIMO data: arx with diagonal and coupled A, name-value orders, tfest of a 2×2 continuous
/// system with per-entry orders, and iddata selection.
#[test]
fn identification_of_mimo_data() {
    let it = run(
        "rng(3); N = 300; Ts = 0.1; u = randn(N, 2); t = (0:N-1)'*Ts; z = tf(\"z\", Ts); \
         G = [(0.5*z + 0.2)/(z^2 - 0.7*z), 0.3/(z - 0.7); -0.4/(z^2 + 0.2*z + 0.1), (z^2 + 0.1*z)/(z^2 + 0.2*z + 0.1)]; \
         y = lsim(G, u, t); data = iddata(y, u, Ts); \
         [M, fit] = arx(data, [1 0 2 1 1 1; 0 2 1 2 2 0]); f = freqresp(M - G, [0.3 1 2]); e = max(abs(f(:))); \
         [M2, fit2] = arx(data, \"na\", [1 0; 0 2], \"nb\", [2 1; 1 2], \"nk\", [1 1; 2 0]); f = freqresp(M2 - G, [0.3 1 2]); e2 = max(abs(f(:))); \
         y2 = zeros(200, 2); v = randn(200, 2); \
         for k = 2:200, y2(k, :) = ([0.5 0.2; -0.3 0.4] * y2(k-1, :)' + [1 0; 0.1 0.7] * v(k-1, :)')'; end; \
         [C, fc] = arx(iddata(y2, v, 1), [1 1 1 0 1 1; 1 1 1 1 1 1]); dc = dcgain(C) - inv(eye(2) - [0.5 0.2; -0.3 0.4]) * [1 0; 0.1 0.7]; \
         s = tf(\"s\"); Gc = [2/(s + 2), (s + 3)/(s^2 + 3*s + 2); 1/(s + 1), 0.5/(s + 4)]; yc = lsim(c2d(Gc, Ts), u, t); \
         [H, fh] = tfest(iddata(yc, u, Ts), [1 2; 1 1], [0 1; 0 0]); f = freqresp(H - Gc, [0.3 1 2]); eh = max(abs(f(:))); \
         d2 = data(1:100, 2, 1); sz = size(d2.OutputData); ts2 = d2.Ts;",
    );
    assert!(num(&it, "fit").iter().chain(&num(&it, "fit2")).chain(&num(&it, "fc")).all(|f| *f > 99.999999));
    assert!(scalar(&it, "e") < 1e-9 && scalar(&it, "e2") < 1e-9, "{} {}", scalar(&it, "e"), scalar(&it, "e2"));
    assert!(num(&it, "dc").iter().all(|v| v.abs() < 1e-9));
    assert!(num(&it, "fh").iter().all(|f| *f > 99.99));
    assert!(scalar(&it, "eh") < 1e-5, "{}", scalar(&it, "eh"));
    assert_eq!(num(&it, "sz"), vec![100.0, 1.0]);
    assert_eq!(scalar(&it, "ts2"), 0.1);
}

#[test]
fn balanced_reduction() {
    let it = run(
        "h1 = hsvd(tf(1, [1 1])); H = ss(tf(1, [1 1]) + tf(0.01, [1 10]) + tf(1, [1 2])); h = hsvd(H); \
         R = balred(H, 2); n = size(ssdata(R), 1); dc = dcgain(H) - dcgain(R); \
         R1 = balred(H, 1, \"truncate\"); [mag, ph] = bode(H - R1, [100 100 100]);",
    );
    close(&num(&it, "h1"), &[0.5], 1e-10);
    let h = num(&it, "h");
    assert!(h.len() == 3 && h[0] > h[1] && h[1] > h[2] && h[2] > 0.0);
    assert_eq!(scalar(&it, "n"), 2.0);
    assert!(scalar(&it, "dc").abs() < 1e-12);
    // truncation is accurate at high frequency (error bound: twice the discarded singular values)
    assert!(num(&it, "mag")[0] <= 2.0 * (h[1] + h[2]));
}

#[test]
fn loop_sensitivities_and_all_margins() {
    let it = run(
        "s = tf(\"s\"); [S, T, L, PS, CS] = loopsens(1/(s*(s+1)), 2); [ns, ds] = tfdata(S); [n1, d1] = tfdata(minreal(S + T)); \
         [nps, dps] = tfdata(PS); \
         [Gm, Wcg, Pm, Wcp, Dm, Wdm, st] = allmargin(exp(-0.5*s)*4/(s*(s+2))); \
         [Gm0, Wcg0, Pm0, Wcp0, Dm0] = allmargin(4/(s*(s+2)));",
    );
    close(&num(&it, "ns"), &[1.0, 1.0, 0.0], 1e-12);
    close(&num(&it, "ds"), &[1.0, 1.0, 2.0], 1e-12);
    close(&num(&it, "n1"), &[1.0], 1e-9);
    close(&num(&it, "d1"), &[1.0], 1e-9);
    close(&num(&it, "nps"), &[1.0], 1e-12);
    close(&num(&it, "dps"), &[1.0, 1.0, 2.0], 1e-12);
    let w = (-2.0 + 20f64.sqrt()).sqrt();
    let pm0 = 90.0 - (w / 2.0).atan().to_degrees();
    close(&num(&it, "Wcp"), &[w], 1e-8);
    close(&num(&it, "Pm"), &[pm0 - (0.5 * w).to_degrees()], 1e-6);
    close(&num(&it, "Dm0"), &[pm0.to_radians() / w], 1e-8);
    assert!(num(&it, "Gm0").is_empty());
    assert!(num(&it, "Gm").len() >= 2);
    assert_eq!(scalar(&it, "st"), 1.0);
}

#[test]
fn complex_zeros_of_a_small_state_space_system() {
    // (s^2 + 1) / (s + 1)^2 has zeros at +-i
    let it = run("z = tzero([0 1; -1 -2], [0; 1], [0 -2], 1); z = sort(abs(z));");
    let z = num(&it, "z");
    assert!(z.len() == 2 && z.iter().all(|x| (x - 1.0).abs() < 1e-9), "{z:?}");
    // zeros of (s^2 + 2s + 5)(s^2 + s + 3) / (s + 1)^5, through a 5-state realization
    let it = run(
        "z = tzero(ss(tf(conv([1 2 5], [1 1 3]), poly([-1 -1 -1 -1 -1]))));\n\
         r = max(abs((z.^2 + 2*z + 5) .* (z.^2 + z + 3))); n = length(z); s = abs(sum(z) + 3);",
    );
    assert!(scalar(&it, "n") == 4.0 && scalar(&it, "r") < 1e-6 && scalar(&it, "s") < 1e-6, "{:?}", num(&it, "z"));
}

#[test]
fn uncertain_systems_arithmetic_and_sampling() {
    let mut it = run(
        "k = ureal(\"k\", 2, \"Percentage\", 20); s = tf(\"s\");
         G = tf(k, [1 k]); p0 = pole(G); pn = pole(G.NominalValue);
         H = 1/(s + k); ph = pole(usubs(H, \"k\", 2.4));
         G2 = tf([1 k], [1 3*k k^2]); p2 = pole(usubs(G2, \"k\", 2.4));
         U = uss([-k 1; 0 -3], [0; 1], [1 0], 0); pu = sort(pole(usubs(U, \"k\", 1.7)));
         rng(1); [S, v] = usample(G); ps = pole(S); kv = v.k;
         rng(1); [S2, v2] = usample(G); same = isequal(v, v2);
         C = usample(G, 3); n = numel(C);
         D = ultidyn(\"D\", [1 1], \"Bound\", 0.5); P = (1 + D)/(s + 1); u = P.Uncertainty; isd = isstruct(u);",
    );
    close(&num(&it, "p0"), &[-2.0], 1e-9);
    close(&num(&it, "pn"), &[-2.0], 1e-9);
    close(&num(&it, "ph"), &[-2.4], 1e-9);
    close(&num(&it, "p2"), &[-0.91668, -6.28332], 1e-4);
    close(&num(&it, "pu"), &[-3.0, -1.7], 1e-9);
    let kv = scalar(&it, "kv");
    assert!((1.6..=2.4).contains(&kv));
    close(&num(&it, "ps"), &[-kv], 1e-9);
    assert_eq!(scalar(&it, "same"), 1.0);
    assert_eq!(scalar(&it, "n"), 3.0);
    let shown = shown(&mut it, "G");
    assert!(shown.contains("k: real, nominal = 2, range [1.6, 2.4]"), "{shown}");
    let err = it.eval("x = usubs(G, \"q\", 1)").unwrap_err().to_string();
    assert!(err.contains("no uncertain element \"q\""), "{err}");
}

#[test]
fn structured_singular_value_bounds() {
    let it = run(
        "M = [1 2; 3 4];
         full = mussv(M, [2 2]); nrm = norm(M);
         rep = mussv(M, [2 0]); rho = max(abs(eig(M)));
         rl = mussv([0.5 1; 0.2 0.3], [-1 0; -1 0]);",
    );
    let (full, nrm) = (num(&it, "full"), scalar(&it, "nrm"));
    close(&full, &[nrm, nrm], 1e-3);
    let (rep, rho) = (num(&it, "rep"), scalar(&it, "rho"));
    close(&rep, &[rho, rho], 1e-3);
    let rl = num(&it, "rl");
    assert!(rl[0] >= rl[1] - 1e-9 && (rl[0] - rl[1]).abs() < 0.02, "{rl:?}");
}

#[test]
fn robust_stability_and_worst_case_gain() {
    // s^3 + 3 s^2 + 2 s + k is stable for 0 < k < 6: with k = 4 ± 1 the margin is 2 (k = 6 at √2 rad/s)
    let it = run(
        "k = ureal(\"k\", 4, \"PlusMinus\", 1); s = tf(\"s\");
         [m, wcu] = robstab(feedback(k/(s*(s+1)*(s+2)), 1));
         lo = m.LowerBound; hi = m.UpperBound; w = m.CriticalFrequency; kw = wcu.k;
         [g, gu] = wcgain(1/(s + ureal(\"a\", 2, \"Range\", [1 3]))); glo = g.LowerBound; ghi = g.UpperBound; aw = gu.a;
         D = ultidyn(\"D\", [1 1]);
         [g2, ~] = wcgain((1 + 0.5*D)/(s + 2)); g2lo = g2.LowerBound; g2hi = g2.UpperBound;
         [m3, ~] = robstab(feedback(3*(1 + 0.5*D)/(s + 2), 1)); m3lo = m3.LowerBound; m3hi = m3.UpperBound;
         [r, ru] = robgain(1/(s + ureal(\"a\", 2, \"Range\", [1 3])), 0.8); rlo = r.LowerBound; rhi = r.UpperBound;",
    );
    close(&[scalar(&it, "lo"), scalar(&it, "hi")], &[2.0, 2.0], 0.01);
    close(&[scalar(&it, "w")], &[2f64.sqrt()], 0.01);
    close(&[scalar(&it, "kw")], &[6.0], 0.01);
    close(&[scalar(&it, "glo"), scalar(&it, "ghi"), scalar(&it, "aw")], &[1.0, 1.0, 1.0], 0.01);
    close(&[scalar(&it, "g2lo"), scalar(&it, "g2hi")], &[0.75, 0.75], 0.01);
    close(&[scalar(&it, "m3lo"), scalar(&it, "m3hi")], &[10.0 / 3.0, 10.0 / 3.0], 0.01);
    close(&[scalar(&it, "rlo"), scalar(&it, "rhi")], &[0.75, 0.75], 0.01);
}

#[test]
fn finite_horizon_lqr_and_noise() {
    let it = run(
        "A = [0 1; 0 0]; B = [0; 1]; Q = eye(2); R = 1;
         [K, P, t] = lqrfinite(A, B, Q, R, zeros(2), 20); k0 = K{1}; kT = K{end}; kinf = lqr(A, B, Q, R);
         Ad = [1 0.1; 0 1]; Bd = [0.005; 0.1];
         [Kd, Pd] = dlqrfinite(Ad, Bd, Q, R, eye(2), 300); kd0 = Kd{1}; kdinf = dlqr(Ad, Bd, Q, R);
         rng(7); a = randn(1, 3); rng(7); b = randn(1, 3); same = isequal(a, b);
         w = wgn(40000, 1, 3); vw = var(w);
         x = sin(0.01*(1:40000))'; y = awgn(x, 10, \"measured\"); snr = 10*log10(var(x)/var(y - x));
         c = colorednoise(8192, \"brown\"); vc = var(c);
         X = mvnrnd([1 2], [2 0.5; 0.5 1], 40000); mx = mean(X); Xc = X - mx; C = (Xc'*Xc)/40000;
         s = tf(\"s\"); y2 = lsim(1/(s+1), ones(201,1), 0:0.05:10, \"MeasurementNoise\", 0.01); sd = std(y2(100:end));",
    );
    close(&num(&it, "k0"), &num(&it, "kinf"), 1e-6);
    close(&num(&it, "kT"), &[0.0, 0.0], 1e-12);
    close(&num(&it, "kd0"), &num(&it, "kdinf"), 1e-6);
    assert_eq!(scalar(&it, "same"), 1.0);
    close(&[scalar(&it, "vw")], &[10f64.powf(0.3)], 0.05);
    close(&[scalar(&it, "snr")], &[10.0], 0.05);
    close(&[scalar(&it, "vc")], &[1.0], 1e-6);
    close(&num(&it, "mx"), &[1.0, 2.0], 0.05);
    close(&num(&it, "C"), &[2.0, 0.5, 0.5, 1.0], 0.05);
    close(&[scalar(&it, "sd")], &[0.1], 0.15);
}

#[test]
fn frequency_response_data_models() {
    let mut it = run(
        "s = tf(\"s\"); G = 10/((s+1)*(s^2 + 0.8*s + 9)); w = logspace(-2, 2, 200);
         H = frd(G, w); [r, ww] = frdata(H); n = numel(r);
         [gm, pm, wg, wp] = margin(H); [gm0, pm0, wg0, wp0] = margin(G);
         T = feedback(2*H, 1); [mt, pt] = bode(T, w(120)); [mg, pg] = bode(feedback(2*G, 1), w(120));
         [Ge, fit] = tfest(H, 3, 0); pe = sort(abs(pole(Ge)));
         Gd = c2d(G, 0.1); Hd = frd(Gd, logspace(-2, log10(pi/0.1), 100)); [Gde, fd] = tfest(Hd, 3, 2); pd = sort(abs(pole(Gde))); p0 = sort(abs(pole(Gd)));
         M = frd([G 2*G; 0 G], w); sz = size(M); sv = sigma(M, w(50)); sv0 = sigma([G 2*G; 0 G], w(50));
         [a1, b1] = bode(M(1, 2), w(80)); [a2, b2] = bode(2*G, w(80));
         hz = frd([1 2 3], [1 2 3], \"Hz\"); fq = hz.Frequency';",
    );
    assert_eq!(scalar(&it, "n"), 200.0);
    close(&[scalar(&it, "gm"), scalar(&it, "wg")], &[scalar(&it, "gm0"), scalar(&it, "wg0")], 0.02);
    close(&[scalar(&it, "pm"), scalar(&it, "wp")], &[scalar(&it, "pm0"), scalar(&it, "wp0")], 0.06);
    close(&[scalar(&it, "mt"), scalar(&it, "pt")], &[scalar(&it, "mg"), scalar(&it, "pg")], 1e-9);
    close(&num(&it, "pe"), &[1.0, 3.0, 3.0], 1e-4);
    assert!(scalar(&it, "fit") > 99.9);
    close(&num(&it, "pd"), &num(&it, "p0"), 1e-4);
    assert_eq!(num(&it, "sz"), vec![2.0, 2.0]);
    close(&num(&it, "sv"), &num(&it, "sv0"), 1e-9);
    close(&[scalar(&it, "a1"), scalar(&it, "b1")], &[scalar(&it, "a2"), scalar(&it, "b2")], 1e-9);
    close(&num(&it, "fq"), &[std::f64::consts::TAU, 2.0 * std::f64::consts::TAU, 3.0 * std::f64::consts::TAU], 1e-12);
    let shown = shown(&mut it, "H");
    assert!(shown.contains("frequency-response data: 200 frequencies"), "{shown}");
    let err = it.eval("p = pole(H)").unwrap_err().to_string();
    assert!(err.contains("frequency-response data"), "{err}");
    let err = it.eval("x = frd(G, [0.1 1]) * frd(G, [0.2 2])").unwrap_err().to_string();
    assert!(err.contains("different frequencies"), "{err}");
}

#[test]
fn disk_margins() {
    // L = 25/(s^3 + 10 s^2 + 10 s + 10): balanced disk margin 0.4581, gains [0.6273, 1.5942], phase ±25.8°
    let it = run(
        "s = tf(\"s\"); L = 25/(s^3 + 10*s^2 + 10*s + 10);
         DM = diskmargin(L); a = DM.DiskMargin; g = DM.GainMargin; p = DM.PhaseMargin(2);
         Df = diskmargin(frd(L, logspace(-2, 2, 400))); af = Df.DiskMargin;
         P = ss([0 10; -10 0], eye(2), [1 10; -10 1], 0);
         [DMI, DMO, MMI, MMO] = diskmargin(P, eye(2)); li = DMI(1).DiskMargin; mi = MMI.DiskMargin; mu = MMI.UpperBound;
         k = ureal(\"k\", 25, \"Percentage\", 20);
         W = wcdiskmargin(k/(s^3 + 10*s^2 + 10*s + 10)); wl = W.LowerBound; wu = W.UpperBound; wk = W.WorstPerturbation.k;
         D30 = diskmargin(30/(s^3 + 10*s^2 + 10*s + 10)); a30 = D30.DiskMargin;",
    );
    close(&[scalar(&it, "a")], &[0.4581], 1e-3);
    close(&num(&it, "g"), &[0.6273, 1.5942], 1e-3);
    close(&[scalar(&it, "p")], &[25.80], 1e-3);
    close(&[scalar(&it, "af")], &[0.4581], 2e-3);
    // the spinning body: each loop alone tolerates anything, both together only about 10%
    close(&[scalar(&it, "li")], &[2.0], 1e-6);
    close(&[scalar(&it, "mi"), scalar(&it, "mu")], &[0.0998, 0.0998], 0.02);
    close(&[scalar(&it, "wl"), scalar(&it, "wu")], &[scalar(&it, "a30"), scalar(&it, "a30")], 0.01);
    close(&[scalar(&it, "wk")], &[30.0], 1e-6);
}

#[test]
fn repeated_uncertainty_and_mu_synthesis() {
    let mut it = run(
        "s = tf(\"s\"); P = 1/(s+1); F = 10/(s+10); D = ultidyn(\"D\", [1 1]);
         Trep = feedback(4*P*(1 + 0.4*D)*(1 - 0.4*D)*F, 1); mr = robstab(Trep); rl = mr.LowerBound; ru = mr.UpperBound;
         Wd = (s + 0.2)/(0.5*s + 2); G = 1/(s + 1)*(1 + Wd*D); Wp = (0.5*s + 1)/(s + 0.01);
         Pg = [Wp, -Wp*G; 0, 0.1; 1, -G];
         [K, perf, info] = musyn(Pg, 1, 1, \"MaxIter\", 3, \"Display\", \"off\"); mp = info.MuPeak;
         ms = robstab(feedback(G*K, 1)); sl = ms.LowerBound;",
    );
    // (1 + 0.4tD)(1 - 0.4tD) with D(0) = ±1: 4(1 - 0.16 t²) = -1 at t = 2.7951 (as independent blocks: 1.80)
    close(&[scalar(&it, "rl"), scalar(&it, "ru")], &[2.7951, 2.7951], 2e-3);
    let pg = shown(&mut it, "Pg");
    assert!(pg.contains("D: 1×1 LTI dynamics, gain ≤ 1, 1 occurrence"), "{pg}");
    let mp = num(&it, "mp");
    assert!(mp.windows(2).all(|w| w[1] <= w[0] * 1.001), "{mp:?}");
    let perf = scalar(&it, "perf");
    assert!(perf < 1.0 && perf > 0.9, "{perf}");
    assert!(scalar(&it, "sl") > 1.0);
}

#[test]
fn discretizing_internal_delays_and_reducing_unstable_systems() {
    let it = run(
        "s = tf(\"s\"); T = feedback(2*exp(-0.3*s)/(s + 1), 1); t = 0:0.05:6;
         e = max(abs(step(T, t) - step(c2d(T, 0.05), t))); dc = dcgain(c2d(T, 0.05));
         G = (s + 3)/((s - 1)*(s + 2)) * 400/(s^2 + 4*s + 400) * 10/(s + 10);
         h = hsvd(G); Gr = balred(G, 3); pr = sort(real(pole(Gr))); dg = dcgain(G); dr = dcgain(Gr);
         Gdr = balred(c2d(G, 0.01), 3); pd = max(abs(pole(Gdr)));",
    );
    assert!(scalar(&it, "e") < 0.03);
    close(&[scalar(&it, "dc")], &[2.0 / 3.0], 1e-9);
    let h = num(&it, "h");
    assert!(h[0].is_infinite() && h[1..].iter().all(|v| v.is_finite()), "{h:?}");
    let pr = num(&it, "pr");
    assert_eq!(pr.len(), 3);
    close(&[pr[2]], &[1.0], 1e-6);
    close(&[scalar(&it, "dr")], &[scalar(&it, "dg")], 1e-6);
    close(&[scalar(&it, "pd")], &[0.01f64.exp()], 1e-6);
}

/// oe and armax: exact recovery from noise-free data, and estimates near the truth from noisy
/// data (white noise from a fixed seed; the tolerances are many standard errors wide).
#[test]
fn oe_and_armax_estimates() {
    let it = run(
        "rng(11); N = 600; Ts = 0.1; u = sign(randn(N, 1)); \
         x = filter([0 0.4 0.2], [1 -1.2 0.5], u); [m, f] = oe(iddata(x, u, Ts), [2 2 1]); [nm, dm] = tfdata(m); \
         e = 0.3*randn(N, 1); y = filter([0 0.5], [1 -0.7], u) + filter([1 0.5], [1 -0.7], e); \
         [ma, fa] = armax(iddata(y, u, Ts), [1 1 1 1]); [na, da] = tfdata(ma); [nh, dh] = tfdata(ma.NoiseModel); \
         [mo, fo] = oe(y, u, Ts, \"nb\", 1, \"nf\", 1, \"nk\", 1); [no, dmo] = tfdata(mo); \
         u2 = sign(randn(N, 2)); y2 = filter([0 0.5], [1 -0.6], u2(:, 1)) + filter([0 0 -0.3], [1 -0.2], u2(:, 2)) + 0.05*randn(N, 1); \
         [m2, f2] = oe(iddata(y2, u2, 1), [1 1 1 1 1 2]); p2 = sort(abs(pole(m2)));",
    );
    close(&num(&it, "nm"), &[0.4, 0.2], 1e-8);
    close(&num(&it, "dm"), &[1.0, -1.2, 0.5], 1e-8);
    assert!(scalar(&it, "f") > 99.9999);
    let (na, da, nh) = (num(&it, "na"), num(&it, "da"), num(&it, "nh"));
    assert!((na[na.len() - 1] - 0.5).abs() < 0.05 && (da[1] + 0.7).abs() < 0.05, "{na:?} {da:?}");
    assert!((nh[1] - 0.5).abs() < 0.1, "C = {nh:?}");
    assert_eq!(num(&it, "dh"), da);
    // an output-error fit of ARMAX data still finds G
    let (no, d_o) = (num(&it, "no"), num(&it, "dmo"));
    assert!((no[no.len() - 1] - 0.5).abs() < 0.1 && (d_o[1] + 0.7).abs() < 0.1, "{no:?} {d_o:?}");
    assert!(scalar(&it, "f2") > 90.0, "noise 0.05 on a signal of std 0.7 allows about 93 %");
    close(&num(&it, "p2"), &[0.0, 0.2, 0.6], 0.05); // 0: the second input's extra delay
}

/// compare, predict and resid: the fit is MATLAB's NRMSE, a model without a noise model
/// predicts by simulation, the one- and two-step predictions of an ARMAX model match the
/// textbook predictors (1 − H̄ₖ/H) y + (H̄ₖ/H) G u, residuals of the right model are white.
#[test]
fn compare_predict_and_resid() {
    let mut it = run(
        "rng(12); N = 500; Ts = 0.1; t = (0:N-1)'*Ts; u = sign(randn(N, 1)); e = 0.3*randn(N, 1); \
         y = filter([0 0.5], [1 -0.7], u) + filter([1 0.5], [1 -0.7], e); d = iddata(y, u, Ts); \
         ma = armax(d, [1 1 1 1]); mo = oe(d, [1 1 1]); mx = arx(d, [1 1 1]); \
         [yc, fit] = compare(d, mo, \"InitialCondition\", \"z\"); ys = lsim(mo, u, t); \
         fit0 = 100*(1 - norm(y - ys)/norm(y - mean(y))); dsim = max(abs(yc.OutputData - ys)); \
         [yk, fk] = compare(d, mo, 3, \"InitialCondition\", \"z\"); dk = max(abs(yk.OutputData - ys)); \
         [ye, fe, x0] = compare(d, mo); \
         z = tf(\"z\", Ts); [nh, dh] = tfdata(ma.NoiseModel); H = ma.NoiseModel; G = tf(ma); \
         W1 = 1/H; W2 = (1 + (nh(2) - dh(2))/z)/H; \
         p1 = lsim(1 - W1, y, t) + lsim(W1*G, u, t); p2 = lsim(1 - W2, y, t) + lsim(W2*G, u, t); \
         yp1 = predict(ma, d, 1, \"InitialCondition\", \"z\"); yp2 = predict(ma, d, 2, \"InitialCondition\", \"z\"); \
         d1 = max(abs(yp1.OutputData - p1)); d2 = max(abs(yp2.OutputData - p2)); \
         [nx, dx] = tfdata(mx); px = predict(mx, d, \"InitialCondition\", \"z\"); px = px.OutputData; \
         dx1 = max(abs(px(2:end) - (-dx(2)*y(1:end-1) + nx(end)*u(1:end-1)))); \
         [E, R] = resid(d, ma); r = R(:, 1, 1)/R(1, 1, 1); white = max(abs(r(2:11))); sr = size(R); \
         [Ex, Rx] = resid(d, mx); rx = Rx(:, 1, 1)/Rx(1, 1, 1); \
         pe = predict(ma, d); de = max(abs(E.OutputData - (y - pe.OutputData))); \
         [yy, ff] = compare(d, ma, mo); nf = numel(ff);",
    );
    close(&[scalar(&it, "fit")], &[scalar(&it, "fit0")], 1e-10);
    assert!(scalar(&it, "dsim") < 1e-12 && scalar(&it, "dk") < 1e-12);
    assert!(scalar(&it, "fe") >= scalar(&it, "fit") - 1e-9, "an estimated initial state cannot fit worse");
    assert!(scalar(&it, "d1") < 1e-9 && scalar(&it, "d2") < 1e-9, "{} {}", scalar(&it, "d1"), scalar(&it, "d2"));
    assert!(scalar(&it, "dx1") < 1e-9, "{}", scalar(&it, "dx1"));
    assert!(scalar(&it, "white") < 0.15, "{}", scalar(&it, "white"));
    assert!(num(&it, "rx")[1].abs() > 0.2, "an ARX model leaves the MA part in its residuals: {:?}", &num(&it, "rx")[..3]);
    assert_eq!(num(&it, "sr"), vec![26.0, 2.0, 2.0]);
    assert!(scalar(&it, "de") < 1e-12);
    assert_eq!(scalar(&it, "nf"), 2.0);
    it.eval("compare(d, ma, mo); predict(ma, d, 5); resid(d, ma);").unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 3);
    assert_eq!(figs[0].series.len(), 3);
    assert!(figs[0].series[1].label.as_deref().is_some_and(|l| l.ends_with('%')));
    assert_eq!(figs[2].panels.len(), 2, "autocorrelation and cross-correlation");
}

/// tfest with input delays: a given delay, an estimated one, and one per input.
#[test]
fn tfest_with_input_delays() {
    let it = run(
        "Ts = 0.1; N = 250; t = (0:N-1)'*Ts; rng(4); u = sign(randn(N/5, 1)); u = kron(u, ones(5, 1)); \
         G = tf(2, [1 3 2]); G.InputDelay = 0.37; y = lsim(G, u, t); d = iddata(y, u, Ts); \
         [g1, f1] = tfest(d, 2, 0, 0.37); [n1, d1] = tfdata(g1); t1 = g1.InputDelay; \
         [g2, f2] = tfest(d, 2, 0, NaN); t2 = g2.InputDelay; [n2, d2] = tfdata(g2); \
         v = sign(randn(N/5, 1)); v = kron(v, ones(5, 1)); H = tf(1, [1 1]); H.InputDelay = 0.2; \
         y3 = y + lsim(H, v, t); [g3, f3] = tfest(iddata(y3, [u v], Ts), [2 1], [0 0], \"InputDelay\", [NaN 0.2]); t3 = g3.InputDelay;",
    );
    close(&num(&it, "n1"), &[2.0], 1e-5);
    close(&num(&it, "d1"), &[1.0, 3.0, 2.0], 1e-5);
    assert_eq!(scalar(&it, "t1"), 0.37);
    assert!(scalar(&it, "f1") > 99.99);
    assert!((scalar(&it, "t2") - 0.37).abs() < 2e-3, "{}", scalar(&it, "t2"));
    close(&num(&it, "d2"), &[1.0, 3.0, 2.0], 1e-2);
    let t3 = num(&it, "t3");
    assert!((t3[0] - 0.37).abs() < 2e-3 && t3[1] == 0.2, "{t3:?}");
    assert!(scalar(&it, "f3") > 99.9);
}

/// Multiloop worst-case disk margins: for one loop they equal the loop-at-a-time margins; for
/// a 2×2 loop the bounds bracket the smallest multiloop margin found over a grid of the
/// uncertain parameter, and the nominal margin bounds them from above.
#[test]
fn wcdiskmargin_multiloop() {
    let it = run(
        // one loop: the multiloop bounds bracket the exact worst margin (the smallest over a grid of k,
        // as the loop-at-a-time wcdiskmargin test above finds); two loops: a small plant with integral
        // control keeps the test quick in debug builds
        "s = tf(\"s\"); k = ureal(\"k\", 2, \"Percentage\", 40); L1 = k/(s^3 + 10*s^2 + 10*s + 10); \
         W2 = wcdiskmargin(L1, \"mimo\"); b2 = [W2.LowerBound W2.UpperBound]; \
         m1 = Inf; for v = linspace(1.2, 2.8, 17), [~, M] = diskmargin(usubs(L1, \"k\", v)); m1 = min(m1, M.DiskMargin); end; \
         a = ureal(\"a\", 1, \"Percentage\", 30); P = [a/(s + 1), 0.4; 0.3, 2/(s + 1)]; \
         C = [3/s + 1, 0; 0, 1/s + 0.5]; L = P*C; Wm = wcdiskmargin(L, \"mimo\", 0); bm = [Wm.LowerBound Wm.UpperBound]; \
         wa = Wm.WorstPerturbation.a; [~, MM] = diskmargin(L.NominalValue); nom = MM.DiskMargin; \
         mins = Inf; for v = linspace(0.7, 1.3, 13), [~, M] = diskmargin(usubs(L, \"a\", v)); mins = min(mins, M.DiskMargin); end",
    );
    let (b2, m1) = (num(&it, "b2"), scalar(&it, "m1"));
    assert!(b2[0] <= b2[1] && b2[0] > 0.99 * m1 && (b2[1] - m1).abs() < 5e-3 * m1, "{b2:?} vs {m1}");
    let bm = num(&it, "bm");
    let mins = scalar(&it, "mins");
    assert!(bm[0] > 0.8 * mins && bm[0] <= mins + 1e-9 && bm[1] <= mins + 1e-6 && bm[1] >= bm[0], "{bm:?} vs {mins}");
    assert!(bm[1] <= scalar(&it, "nom") + 1e-9);
    let wa = scalar(&it, "wa");
    assert!((0.7 - 1e-9..=1.3 + 1e-9).contains(&wa), "{wa}");
}

/// Box–Jenkins, time-series AR and ARMA models, and compare legends with the models' names.
#[test]
fn bj_ar_arma_and_compare_names() {
    let mut it = run(
        "rng(21); N = 3000; e = randn(N, 1); y = filter(1, [1 -1.5 0.7], e); \
         [m, f] = ar(y, 2); [~, a1] = tfdata(m.NoiseModel); \
         r = zeros(3, 1); for l = 0:2, r(l + 1) = sum(y(l + 1:end).*y(1:end - l))/N; end; ayw = (toeplitz(r(1:2)) \\ -r(2:3))'; \
         [~, a2] = tfdata(ar(y, 2, \"yw\").NoiseModel); dyw = max(abs(a2(2:3) - ayw)); \
         [~, a3] = tfdata(ar(y, 2, \"burg\").NoiseModel); [~, a4] = tfdata(ar(y, 2, \"ls\").NoiseModel); \
         y2 = filter([1 0.5], [1 -0.8], e); ma = armax(iddata(y2, [], 1), [1 1]); [c2, d2] = tfdata(ma.NoiseModel); \
         u = sign(randn(N, 1)); yb = filter([0 0.5 0.3], [1 -0.6], u) + filter([1 0.4], [1 -0.9], 0.3*e); d = iddata(yb, u, 1); \
         bj1 = bj(d, [2 1 1 1 1]); [nb, fb] = tfdata(bj1); [ch, dh] = tfdata(bj1.NoiseModel); oe1 = oe(d, [2 1 1]); \
         yp = predict(m, iddata(y, [], 1), 1, \"InitialCondition\", \"z\"); yp = yp.OutputData; \
         dp = max(abs(yp(3:end) - (-a1(2)*y(2:end-1) - a1(3)*y(1:end-2))));",
    );
    let near = |got: &[f64], want: &[f64], tol: f64| assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < tol), "{got:?} vs {want:?}");
    near(&num(&it, "a1"), &[1.0, -1.5, 0.7], 0.03);
    assert!(scalar(&it, "dyw") < 1e-10, "Yule–Walker is the Toeplitz solve");
    near(&num(&it, "a3"), &[1.0, -1.5, 0.7], 0.03);
    near(&num(&it, "a4"), &[1.0, -1.5, 0.7], 0.03);
    near(&num(&it, "c2"), &[1.0, 0.5], 0.05);
    near(&num(&it, "d2"), &[1.0, -0.8], 0.03);
    // tfdata trims leading zeros: B/F = (0.5 z + 0.3)/(z² − 0.6 z)
    near(&num(&it, "nb"), &[0.5, 0.3], 0.03);
    near(&num(&it, "fb"), &[1.0, -0.6, 0.0], 0.05);
    near(&num(&it, "ch"), &[1.0, 0.4], 0.08);
    near(&num(&it, "dh"), &[1.0, -0.9], 0.03);
    assert!(scalar(&it, "dp") < 1e-9, "the one-step AR prediction is the regression");
    assert!(scalar(&it, "f") > 60.0);
    it.eval("compare(d, oe1, bj1); compare(d, oe(d, [2 1 1]));").unwrap();
    let figs = it.take_figures();
    let label = |k: usize, s: usize| figs[k].series[s].label.clone().unwrap_or_default();
    assert!(label(0, 1).starts_with("oe1: ") && label(0, 2).starts_with("bj1: "), "{} {}", label(0, 1), label(0, 2));
    assert!(label(1, 1).starts_with("model"), "{}", label(1, 1));
    let shown = it.run("m").0;
    assert!(shown.contains("time-series model"), "{shown}");
}

/// IODelay matrices: one delay per input-output pair, exact in lsim, step, freqresp and c2d.
#[test]
fn io_delay_matrices() {
    let mut it = run(
        "s = tf(\"s\"); G = [exp(-1*s)/(s+1), exp(-2*s)/(s+2); exp(-0.5*s)/(s+3), 1/(s+4)]; io = G.IODelay; \
         t = (0:0.25:5)'; y1 = step(G(:, 1), t); y2 = step(G(:, 2), t); \
         r1 = [(t >= 1).*(1 - exp(-(t - 1))), (t >= 0.5).*(1 - exp(-3*(t - 0.5)))/3]; \
         r2 = [(t >= 2).*(1 - exp(-2*(t - 2)))/2, (1 - exp(-4*t))/4]; ds = max(max(abs([y1 - r1, y2 - r2]))); \
         yl = lsim(G, ones(numel(t), 2), t); dl = max(max(abs(yl - r1 - r2))); \
         H = freqresp(G, 2); dh = abs(H(1, 2) - exp(-4i)/(2i + 2)); \
         Gd = c2d(G, 0.5); dd = abs(freqresp(c2d(exp(-2*s)/(s+2), 0.5), 1.1) - freqresp(Gd(1, 2), 1.1)); \
         W = G + G; D = [exp(-1*s)/(s+1), 0; 0, exp(-2*s)/(s+2)]; dio = D.InputDelay'; dz = D.IODelay; \
         P = [1/(s+1), 2/(s+2); 3/(s+3), 4/(s+4)]; P.IODelay = [1 2; 0.5 0]; pio = P.IODelay; \
         F = feedback(G, 0.1*eye(2)); w = 1.3; HF = freqresp(F, w); HG = freqresp(G, w); df = max(max(abs(HF - (eye(2) + 0.1*HG) \\ HG))); \
         rng(3); N = 600; Ts = 0.1; tt = (0:N-1)'*Ts; u = [sign(randn(N, 1)), sign(randn(N, 1))]; \
         Gt = [exp(-0.3*s)*2/(s+1), exp(-0.8*s)/(s+2); exp(-0.5*s)*3/(s+3), exp(-0.1*s)/(s+0.5)]; dat = iddata(lsim(Gt, u, tt), u, Ts); \
         [Gg, fg] = tfest(dat, 1, 0, [0.3 0.8; 0.5 0.1]); Ge = tfest(dat, 1, 0, nan(2, 2)); est = Ge.IODelay;",
    );
    assert_eq!(num(&it, "io"), vec![1.0, 0.5, 2.0, 0.0]);
    assert!(scalar(&it, "ds") < 1e-12 && scalar(&it, "dl") < 1e-12, "{} {}", scalar(&it, "ds"), scalar(&it, "dl"));
    assert!(scalar(&it, "dh") < 1e-14 && scalar(&it, "dd") < 1e-12 && scalar(&it, "df") < 1e-12);
    // equal delays stay outside a sum; delays that reduce to input delays become input delays
    let shown = it.run("W").0;
    assert!(shown.contains("transfer function matrix") && shown.contains("exp(-2 s) * 2 / (s + 2)"), "{shown}");
    assert_eq!(num(&it, "dio"), vec![1.0, 2.0]);
    assert_eq!(num(&it, "dz"), vec![0.0; 4]);
    assert_eq!(num(&it, "pio"), vec![1.0, 0.5, 2.0, 0.0], "an IODelay set by hand stays as given");
    assert!(num(&it, "fg").iter().all(|f| *f > 99.99));
    let est = num(&it, "est");
    assert!(est.iter().zip([0.3, 0.5, 0.8, 0.1]).all(|(e, w)| (e - w).abs() < 0.01), "{est:?}");
    assert!(it.eval("balred(G, 2)").is_err());
}

#[test]
fn mimo_response_grids() {
    let mut it = run(
        "s = tf(\"s\"); G = [exp(-1*s)/(s+1), exp(-2*s)/(s+2); exp(-0.5*s)/(s+3), 1/(s+4)]; \
         [y, t] = step(G, 0:0.5:4); sz = size(y); \
         e1 = max(abs(y(:, 2, 1) - (t >= 0.5).*(1 - exp(-3*(t - 0.5)))/3)); e2 = max(abs(y(:, 1, 2) - (t >= 2).*(1 - exp(-2*(t - 2)))/2)); \
         [yi, ti] = impulse([1/(s+1), 2/(s+2)], 0:1:3); szi = size(yi); ei = max(abs(squeeze(yi(:, 1, 2)) - 2*exp(-2*ti))); \
         [mag, ph, w] = bode(G, [0.5 1 2]); szb = size(mag); \
         em = abs(mag(1, 2, 2) - abs(1/(1i + 2))); ep = abs(ph(1, 2, 2) - (rad2deg(angle(1/(1i + 2))) - rad2deg(2))); \
         [re, im] = nyquist(G, [0.5 1 2]); en = abs(re(2, 1, 3) + 1i*im(2, 1, 3) - exp(-1i)/(2i + 3));",
    );
    assert_eq!(num(&it, "sz"), vec![9.0, 2.0, 2.0]);
    assert_eq!(num(&it, "szi"), vec![4.0, 1.0, 2.0]);
    assert_eq!(num(&it, "szb"), vec![2.0, 2.0, 3.0]);
    for v in ["e1", "e2", "ei", "em", "ep", "en"] {
        assert!(scalar(&it, v) < 1e-12, "{v} = {}", scalar(&it, v));
    }
    // without outputs: one panel per output and input, row by row; bode stacks magnitude over phase
    it.eval("step(G); bode(G); nyquist(G); P = [1/(s+1), 2/(s+2); 3/(s+3), 4/(s+4)]; impulse(P, 2*P)").unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 4);
    for f in &figs {
        assert_eq!(f.grid_layout, Some((2, 2)));
        assert_eq!(f.panels.len(), 4);
        assert!(f.to_svg().starts_with("<svg"));
    }
    assert_eq!(figs[0].panels[1].title.as_deref(), Some("From u2 to y1"));
    assert_eq!(figs[1].panels[2].panels.len(), 2);
    assert_eq!(figs[3].panels[0].series.len(), 2, "two systems overlay in each panel");
    assert!(it.eval("step(G, tf(1, [1 1]))").is_err(), "systems of different sizes do not share a grid");
}

#[test]
fn uncertain_frd_models() {
    // reference bounds from the state-space analysis of the same systems: robstab(S) 1.7403;
    // wcgain(D) 6.4184 (the gain of a perturbation found; its grid misses the peak near 1.64 rad/s,
    // where the frd grid gives 6.7186); robgain(D, 4) 0.7209
    let mut it = run(
        "rng(1); k = ureal(\"k\", 2, \"Percentage\", 40); d = ultidyn(\"d\", [1 1], \"Bound\", 0.3); \
         w = logspace(-1, 1, 100); G = tf(k, [1 1 k]) * (1 + d); Gf = frd(G, w); \
         Gn = Gf.NominalValue; e0 = max(abs(squeeze(Gn.ResponseData) - squeeze(freqresp(G.NominalValue, w)))); \
         v = struct(\"k\", 2.5, \"d\", tf(0.2, [1 1])); H = usubs(Gf, v); e1 = max(abs(squeeze(freqresp(usubs(G, v), w)) - squeeze(H.ResponseData))); \
         S = feedback(1, tf(k, [1 1 0]) * (1 + d)); Sf = frd(S, w); \
         [mf, wv] = robstab(Sf); Hs = usubs(Sf, wv); r = abs(squeeze(Hs.ResponseData)); singular = any(isinf(r)); \
         a = ureal(\"a\", -1, \"Range\", [-1.6 -0.4]); b = ureal(\"b\", 1, \"Percentage\", 50); T = feedback(1, tf(1, [1 -a]) * tf(3, [1 b])); \
         Tf = frd(T, logspace(-0.1, 0.5, 30)); sr = robstab(Tf); \
         e = ultidyn(\"e\", [1 1], \"Bound\", 0.4); D = feedback(1, tf(3, [1 1 0]) * (1 + e)); \
         Df = frd(D, logspace(0, 0.6, 40)); gf = wcgain(Df); rf = robgain(Df, 4); \
         n = numel(usample(Gf, 3));",
    );
    assert!(scalar(&it, "e0") < 1e-12 && scalar(&it, "e1") < 1e-12);
    let field = |it: &mut Interpreter, s: &str| -> f64 {
        it.eval(&format!("x__ = {s};")).unwrap();
        scalar(it, "x__")
    };
    // μ on the data's frequencies: the state-space bounds, up to the grid
    let lo = field(&mut it, "mf.LowerBound");
    assert!((lo - 1.7403).abs() < 2e-3 * 1.7403, "{lo}");
    assert!(scalar(&it, "singular") == 1.0, "the perturbation found makes the loop singular at a data frequency");
    let (fl, fu) = (field(&mut it, "gf.LowerBound"), field(&mut it, "gf.UpperBound"));
    assert!(fl >= 6.4184 && (fu - 6.7186).abs() < 1e-3 * 6.72 && fu - fl < 1e-3 * fu, "{fl} {fu}");
    let (rl, ru) = (field(&mut it, "rf.LowerBound"), field(&mut it, "rf.UpperBound"));
    assert!((rl - 0.7209).abs() < 0.005 * 0.72 && rl <= ru, "{rl} {ru}");
    // with real parameters only, μ's lower bound gives no perturbation at single frequencies
    assert!(field(&mut it, "sr.UpperBound").is_infinite());
    assert_eq!(scalar(&it, "n"), 3.0);
    let shown = it.run("Gf").0;
    assert!(shown.starts_with("Gf = uncertain frequency-response data: 100 frequencies"), "{shown}");
    for bad in ["Gf * 2", "feedback(Gf, 1)", "wcdiskmargin(Sf)", "usubs(Gf, struct(\"k\", 2))"] {
        assert!(it.eval(bad).is_err(), "{bad}");
    }
}

#[test]
fn recursive_estimators() {
    let it = run(
        "rng(0); N = 400; u = randn(N, 1); y = filter([0 0.5 0.3], [1 -0.6 0.2], u) + 0.01*randn(N, 1); \
         obj = recursiveARX([2 2 1]); for t = 1:N, [A, B, yh] = obj(y(t), u(t)); end; \
         obj2 = recursiveARX([2 2 1]); [A2, B2, yh2] = step(obj2, y, u); dab = max(abs([A2 - A, B2 - B])); \
         m = arx(y, u, 1, [2 2 1]); [nm, dn] = tfdata(m); dls = max(abs([dn - A, nm - B(2:3)])); \
         [thm, yhat] = rarx([y u], [2 2 1], \"ff\", 1); dr = max(abs(thm(end, :) - [A(2:3) B(2:3)])); dy = max(abs(yhat - yh2)); \
         H = randn(50, 2); z = H * [2; -3]; ls = recursiveLS(2); [th, zh] = ls(z, H); p = ls.Parameters; reset(ls); p0 = ls.Parameters; \
         kk = [ones(200, 1); 3*ones(200, 1)]; yv = kk .* u; f = recursiveLS(1, \"ForgettingFactor\", 0.9); f(yv(1:200), u(1:200)); tf2 = f(yv(201:end), u(201:end)); \
         kf = recursiveLS(1, \"EstimationMethod\", \"KalmanFilter\", \"ProcessNoiseCovariance\", 0.01, \"NoiseCovariance\", 0.01); tk = kf(yv, u); \
         g = recursiveLS(1, \"EstimationMethod\", \"NormalizedGradient\", \"AdaptationGain\", 0.5); tg = g(yv(1:200), u(1:200)); \
         obj.EstimationEnabled = false; Af = obj.A; A3 = obj(1, 1); frozen = isequal(Af, A3); c = class(obj);",
    );
    close(&num(&it, "A"), &[1.0, -0.6, 0.2], 2e-3);
    close(&num(&it, "B"), &[0.0, 0.5, 0.3], 2e-3);
    assert_eq!(scalar(&it, "dab"), 0.0, "one sample at a time or all at once give the same");
    assert!(scalar(&it, "dls") < 1e-4, "recursive least squares approaches the batch fit: {}", scalar(&it, "dls"));
    assert!(scalar(&it, "dr") < 1e-14 && scalar(&it, "dy") < 1e-14);
    close(&num(&it, "p"), &[2.0, -3.0], 1e-5);
    assert_eq!(num(&it, "p0"), vec![0.0, 0.0]);
    for v in ["tf2", "tk"] {
        assert!((scalar(&it, v) - 3.0).abs() < 1e-3, "{v} tracks the new gain: {}", scalar(&it, v));
    }
    assert!((scalar(&it, "tg") - 1.0).abs() < 1e-3);
    assert_eq!(scalar(&it, "frozen"), 1.0);
    assert!(matches!(it.get_var("c"), Some(Value::Char(s)) if s == "recursiveARX"));
}

#[test]
fn nonlinear_arx() {
    let mut it = run(
        "rng(0); N = 800; u = 2*randn(N, 1); y = zeros(N, 1); \
         for t = 3:N, y(t) = 0.5*y(t-1) + tanh(u(t-1)) + 0.1*u(t-2)*y(t-2); end; y = y + 0.005*randn(N, 1); \
         ze = iddata(y(1:500), u(1:500), 0.1); zv = iddata(y(501:end), u(501:end), 0.1); \
         nl = nlarx(ze, [2 2 1]); lin = arx(ze, [2 2 1]); [~, fn] = compare(zv, nl); [~, fl] = compare(zv, lin); [~, f1] = compare(zv, nl, 1); \
         nll = nlarx(ze, [2 2 1], idLinear); [~, fll] = compare(zv, nll); nl5 = nlarx(ze, [2 2 1], idSigmoidNetwork(5)); u5 = nl5.NumberOfUnits; \
         yp = predict(nl, zv, 1); sp = size(yp.OutputData); r = nl.Regressors; nr = numel(r);",
    );
    let (fnl, flin, f1) = (scalar(&it, "fn"), scalar(&it, "fl"), scalar(&it, "f1"));
    assert!(fnl > 95.0 && flin < 70.0 && f1 > 95.0, "nonlinear {fnl}, linear {flin}, one-step {f1}");
    assert!((scalar(&it, "fll") - flin).abs() < 1.0, "a linear output function is the ARX model");
    assert_eq!(scalar(&it, "u5"), 5.0);
    assert_eq!(num(&it, "sp"), vec![300.0, 1.0]);
    assert_eq!(scalar(&it, "nr"), 4.0);
    let shown = it.run("nl").0;
    assert!(shown.contains("nonlinear ARX model") && shown.contains("y1(t-1), y1(t-2), u1(t-1), u1(t-2)"), "{shown}");
    assert!(it.eval("nlarx(ze, [2 2 1], \"wavenet\")").is_err());
}
