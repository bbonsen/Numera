//! Control toolbox: conversions at every time scale, margins against closed-loop
//! poles, and regression tests for the review findings CT-1 to CT-5 and GF-3.
//!
//! The round-trip tests build random systems with poles and zeros at time scales from
//! 1e-6 to 1e6 and gains from 1e-8 to 1e8, convert them between zpk, tf and ss, and
//! compare the DC gain, the poles and the frequency response. They need nothing but
//! the mathematics: a conversion must not change the system.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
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

/// xorshift: the same systems on every run.
struct Rng(u64);
impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// A stable system with poles and zeros near `scale` rad/s, as script text for zpk.
fn random_system(r: &mut Rng, scale: f64) -> (String, String, String) {
    let mut poles = Vec::new();
    let pairs = (r.unit() * 2.0) as usize;
    let reals = 1 + (r.unit() * 3.0) as usize;
    for _ in 0..reals {
        poles.push(format!("{:e}", -scale * r.between(0.3, 3.0)));
    }
    for _ in 0..pairs {
        let (zeta, wn) = (r.between(0.15, 0.9), scale * r.between(0.3, 3.0));
        let (re, im) = (-zeta * wn, wn * (1.0 - zeta * zeta).sqrt());
        poles.push(format!("{re:e}+{im:e}i"));
        poles.push(format!("{re:e}-{im:e}i"));
    }
    let nz = (r.unit() * (poles.len() + 1) as f64) as usize; // up to biproper (D ≠ 0)
    let zeros: Vec<String> = (0..nz)
        .map(|_| {
            let sign = if r.unit() < 0.3 { 1.0 } else { -1.0 };
            format!("{:e}", sign * scale * r.between(0.2, 5.0))
        })
        .collect();
    let gain = if r.unit() < 0.3 { -1.0 } else { 1.0 } * 10f64.powf(r.between(-8.0, 8.0));
    (format!("[{}]", zeros.join("; ")), format!("[{}]", poles.join("; ")), format!("{gain:e}"))
}

#[test]
fn conversions_keep_the_system_at_every_time_scale() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for scale in [1e-6, 1e-3, 1.0, 1e3, 1e6] {
        for case in 0..12 {
            let (z, p, k) = random_system(&mut r, scale);
            let src = format!(
                "G = zpk({z}, {p}, {k}); S = ss(G); T = tf(G); TS = tf(S); ZS = zpk(S); ZT = zpk(T); S2 = ss(T); \
                 w = {scale:e} * [0.3 1 3]; [m0, p0] = bode(G, w); \
                 em = 0; ep = 0; \
                 for H = {{S, T, TS, ZS, ZT, S2}}, [m, ph] = bode(H{{1}}, w); em = max(em, max(abs(m(:) ./ m0(:) - 1))); ep = max(ep, max(abs(ph(:) - p0(:)))); end; \
                 dc = [dcgain(G) dcgain(S) dcgain(T) dcgain(TS) dcgain(ZS) dcgain(S2)]; edc = max(abs(dc / dc(1) - 1)); \
                 pt = sort(abs({p})); ps = sort(abs(pole(S))); pts = sort(abs(pole(TS))); epole = max(abs([ps; pts] ./ [pt; pt] - 1)); \
                 n = [numel(pole(TS)) numel(pole(ZS)) size(minreal(S).A, 1)];"
            );
            let it = run(&src);
            let what = format!("scale {scale:e}, case {case}: zpk({z}, {p}, {k})");
            assert!(scalar(&it, "em") < 1e-6, "{what}: magnitude off by {}", scalar(&it, "em"));
            assert!(scalar(&it, "ep") < 1e-4, "{what}: phase off by {}°", scalar(&it, "ep"));
            assert!(scalar(&it, "edc") < 1e-6, "{what}: DC gain off by {}", scalar(&it, "edc"));
            assert!(scalar(&it, "epole") < 1e-6, "{what}: poles off by {}", scalar(&it, "epole"));
            let order = p.split(';').count() as f64;
            close(&num(&it, "n"), &[order, order, order], 0.0);
        }
    }
}

#[test]
fn margins_agree_with_closed_loop_poles_at_every_time_scale() {
    // loops k / ((s/a + 1)(s/b + 1)(s/c + 1)): the phase crosses -180°, and the gain
    // margin is the gain that puts closed-loop poles on the imaginary axis
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    for scale in [1e-6, 1e-3, 1.0, 1e3, 1e6] {
        for _ in 0..4 {
            let (a, b, c) = (scale * r.between(0.2, 5.0), scale * r.between(0.2, 5.0), scale * r.between(0.2, 5.0));
            let k = r.between(0.5, 4.0);
            let src = format!(
                "L = zpk([], [{:e} {:e} {:e}], {:e}); [gm, pm, wg, wp] = margin(L); \
                 below = isstable(feedback(0.98 * gm * L, 1)); above = isstable(feedback(1.02 * gm * L, 1)); \
                 cl = pole(feedback(gm * L, 1)); edge = min(abs(real(cl))) / abs(wg); at = min(abs(abs(imag(cl)) - wg)) / wg; \
                 stable = isstable(feedback(L, 1)); predicted = gm > 1 && pm > 0;",
                -a,
                -b,
                -c,
                k * a * b * c
            );
            let it = run(&src);
            let what = format!("scale {scale:e}: poles {a:e}, {b:e}, {c:e}, gain {k}");
            assert_eq!(scalar(&it, "below"), 1.0, "{what}");
            assert_eq!(scalar(&it, "above"), 0.0, "{what}");
            assert!(scalar(&it, "edge") < 1e-6, "{what}: no closed-loop pole on the axis");
            assert!(scalar(&it, "at") < 1e-6, "{what}: the axis crossing is not at Wcg");
            assert_eq!(scalar(&it, "stable"), scalar(&it, "predicted"), "{what}");
        }
    }
}

// ------------------------------------------------------------ CT-1

#[test]
fn state_space_models_far_from_unit_scale_keep_their_dynamics() {
    let it = run(
        "S = ss(tf(1, poly(-(1:10)))); [n1, d1] = tfdata(tf(S)); \
         r = dcgain(ss(-1e9, 1, 1, 0)); \
         [small, d] = tfdata(tf(ss(tf(1e-8, [1 2 1])))); \
         k = size(minreal(S).A, 1); [m, ph] = bode(S, 10); \
         slow = dcgain(ss(tf(1, [1 2e-6 1e-12]))); fast = dcgain(ss(tf(1e12, [1 2e6 1e12])));",
    );
    close(&[*num(&it, "n1").last().unwrap()], &[1.0], 1e-9);
    close(&[*num(&it, "d1").last().unwrap()], &[3_628_800.0], 1e-9);
    close(&[scalar(&it, "r")], &[1e-9], 1e-9);
    close(&[*num(&it, "small").last().unwrap() * 1e8], &[1.0], 1e-9);
    assert_eq!(scalar(&it, "k"), 10.0);
    // |G(10j)| = 1 / prod(|10j + k|), phase = -sum(atan(10/k))
    let mag: f64 = (1..=10).map(|k| 1.0 / (100.0 + (k * k) as f64).sqrt()).product();
    let phase: f64 = -(1..=10).map(|k| (10.0 / k as f64).atan().to_degrees()).sum::<f64>();
    close(&[scalar(&it, "m") / mag], &[1.0], 1e-9);
    close(&[scalar(&it, "ph")], &[phase], 1e-9);
    close(&[scalar(&it, "slow") * 1e-12], &[1.0], 1e-9);
    close(&[scalar(&it, "fast")], &[1.0], 1e-9);
}

// ------------------------------------------------------------ CT-2

#[test]
fn margin_finds_the_phase_crossover_at_zero_frequency() {
    let it = run(
        "[g1, p1, w1] = margin(tf(0.5, [1 -1])); [g2, p2, w2] = margin(tf(2, [1 -1])); [g3, p3, w3] = margin(tf(-0.5, [1 1])); \
         [g4, p4, w4] = margin(tf(-0.5, [1 0.5], 0.1)); [g5, p5, w5] = margin(tf(0.5, [1 0.5], 0.1)); \
         S = allmargin(tf(0.5, [1 -1])); s1 = S.Stable; S = allmargin(tf(2, [1 -1])); s2 = S.Stable;",
    );
    close(&[scalar(&it, "g1"), scalar(&it, "w1")], &[2.0, 0.0], 1e-9);
    close(&[scalar(&it, "g2"), scalar(&it, "w2")], &[0.5, 0.0], 1e-9);
    close(&[scalar(&it, "g3"), scalar(&it, "w3")], &[2.0, 0.0], 1e-9);
    close(&[scalar(&it, "g4"), scalar(&it, "w4")], &[3.0, 0.0], 1e-9); // G(z = 1) = -1/3
    close(&[scalar(&it, "g5"), scalar(&it, "w5")], &[1.0, std::f64::consts::PI / 0.1], 1e-9); // G(z = -1) = -1
    assert_eq!(scalar(&it, "s1"), 0.0);
    assert_eq!(scalar(&it, "s2"), 1.0);
}

#[test]
fn margin_warns_when_the_closed_loop_is_unstable() {
    let mut it = Interpreter::new();
    let out = it.eval("[gm, pm] = margin(tf(0.5, [1 -1]));").unwrap();
    assert!(out.contains("closed loop is unstable"), "{out}");
    let out = it.eval("[gm, pm] = margin(tf(2, [1 -1]));").unwrap();
    assert!(!out.contains("unstable"), "{out}");
}

// ------------------------------------------------------------ CT-3

#[test]
fn bode_phase_of_a_delay_keeps_falling() {
    let it = run("[m, p] = bode(tf(1, [1 1], \"InputDelay\", 0.5), [0.1 1 10 100]); p = p(:)';");
    let want: Vec<f64> = [0.1f64, 1.0, 10.0, 100.0].iter().map(|w| -w.atan().to_degrees() - (0.5 * w).to_degrees()).collect();
    close(&num(&it, "p"), &want, 1e-9);
}

#[test]
fn bode_phase_does_not_depend_on_where_the_grid_starts() {
    let it = run("[m, p] = bode(ss(tf(1, poly(-(1:10)))), 10); [m2, q] = bode(tf(-1, [1 1]), [0.01 1 100]); q = q(:)';");
    let phase: f64 = -(1..=10).map(|k| (10.0 / k as f64).atan().to_degrees()).sum::<f64>();
    close(&[scalar(&it, "p")], &[phase], 1e-9);
    let want: Vec<f64> = [0.01f64, 1.0, 100.0].iter().map(|w| 180.0 - w.atan().to_degrees()).collect();
    close(&num(&it, "q"), &want, 1e-9);
}

// ------------------------------------------------------------ CT-4

#[test]
fn state_space_poles_and_conversions_are_accurate() {
    let it = run(
        "p = sort(real(pole(ss(tf(1, poly(-(1:10))))))); e = max(abs(p - (-10:-1)')); \
         [n, d] = tfdata(tf(ss(tf(1, poly(-(1:9))))));",
    );
    assert!(scalar(&it, "e") < 1e-8, "pole error {}", scalar(&it, "e"));
    let n = num(&it, "n");
    close(&[*n.last().unwrap()], &[1.0], 1e-9);
    assert!(n[..n.len() - 1].iter().all(|v| v.abs() < 1e-9), "{n:?}");
}

// ------------------------------------------------------------ CT-5

#[test]
fn pidtune_handles_a_double_integrator_and_an_unstable_plant() {
    let it = run(
        "G1 = tf(1, [1 0 0]); [C1, w1, pm1] = pidtune(G1, \"PD\"); s1 = isstable(feedback(C1 * G1, 1)); [x, q1] = margin(C1 * G1); \
         G2 = tf(1, [1 -1]); [C2, w2, pm2] = pidtune(G2, \"PI\"); s2 = isstable(feedback(C2 * G2, 1)); [x, q2] = margin(C2 * G2);",
    );
    assert_eq!(scalar(&it, "s1"), 1.0);
    assert_eq!(scalar(&it, "s2"), 1.0);
    close(&[scalar(&it, "q1"), scalar(&it, "q2")], &[60.0, 60.0], 2e-2);
    // no natural speed for 1/s^2: 1 rad/s; 1/(s - 1): within a decade of its pole
    close(&[scalar(&it, "w1")], &[1.0], 1e-9);
    assert!(scalar(&it, "w2") <= 10.0 + 1e-9);
}

// ------------------------------------------------------------ GF-3

#[test]
fn c2d_first_order_hold_matched_prewarp_and_fractional_delays() {
    let it = run(
        "[fn1, fd1] = tfdata(c2d(tf(1, [1 1]), 0.1, \"foh\")); \
         [fn2, fd2] = tfdata(c2d(tf(1, [1 0]), 0.5, \"foh\")); \
         M = c2d(tf([1 4], [1 3 2]), 0.1, \"matched\"); [mz, p, k] = zpkdata(M); mp = sort(p); mdc = dcgain(M); \
         [m1, p1] = bode(c2d(tf(1, [1 1 4]), 0.2, \"prewarp\", 3), 3); [m0, p0] = bode(tf(1, [1 1 4]), 3); \
         [m2, p2] = bode(c2d(tf(1, [1 1 4]), 0.2, c2dOptions(\"Method\", \"tustin\", \"PrewarpFrequency\", 3)), 3); \
         y = step(c2d(tf(1, [1 1], \"InputDelay\", 0.25), 0.1), 0:0.1:1); y = y(:)';",
    );
    // scipy.signal.cont2discrete(([1], [1, 1]), 0.1, method="foh")
    close(&num(&it, "fn1"), &[0.048_374_180_359_595_04, 0.046_788_401_604_444_7], 1e-9);
    close(&num(&it, "fd1"), &[1.0, -0.904_837_418_035_959_6], 1e-9);
    close(&num(&it, "fn2"), &[0.25, 0.25], 1e-12); // the trapezoidal rule
    close(&num(&it, "fd2"), &[1.0, -1.0], 1e-12);
    close(&num(&it, "mz"), &[(-0.4f64).exp()], 1e-12);
    close(&num(&it, "mp"), &[(-0.2f64).exp(), (-0.1f64).exp()], 1e-12);
    close(&[scalar(&it, "mdc")], &[2.0], 1e-12);
    close(&[scalar(&it, "m1"), scalar(&it, "p1")], &[scalar(&it, "m0"), scalar(&it, "p0")], 1e-9);
    close(&[scalar(&it, "m2"), scalar(&it, "p2")], &[scalar(&it, "m0"), scalar(&it, "p0")], 1e-9);
    // a step through e^(-0.25 s)/(s + 1), sampled exactly: 1 - e^-(t - 0.25)
    let want: Vec<f64> = (0..=10).map(|k| k as f64 * 0.1).map(|t: f64| if t > 0.25 { 1.0 - (-(t - 0.25)).exp() } else { 0.0 }).collect();
    close(&num(&it, "y"), &want, 1e-9);
}
