//! Signal processing checks against known answers: FFT against a direct DFT, filter
//! designs against published coefficients and their defining edge gains, zero-phase
//! filtering, spectra against Parseval's theorem.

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
fn size(it: &Interpreter, n: &str) -> (usize, usize) {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).size()
}
fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() <= tol * y.abs().max(1.0), "{a:?} vs {b:?}");
    }
}
fn scalar(it: &Interpreter, n: &str) -> f64 {
    let v = num(it, n);
    assert_eq!(v.len(), 1, "{n} = {v:?}");
    v[0]
}

#[test]
fn fft_matches_direct_dft() {
    for n in [1, 5, 7, 8, 12, 64, 97, 100, 257] {
        let it = run(&format!(
            "n = {n}; x = sin(0.3*(1:n)) + 0.2*(1:n) + 1i*cos(1.7*(1:n)); \
             k = (0:n-1)'; D = exp(-2i*pi*k*k'/n); X1 = (D * x.').'; X2 = fft(x); \
             err = max(abs(X1 - X2)); back = max(abs(ifft(X2) - x));"
        ));
        assert!(scalar(&it, "err") < 1e-9 * n as f64, "n = {n}");
        assert!(scalar(&it, "back") < 1e-12 * n as f64, "n = {n}");
    }
}

#[test]
fn fft_shapes_padding_and_dimensions() {
    let it = run("a = fft([1 2 3]); b = fft([1; 2; 3]); c = fft([1 2 3], 5); d = fft([1 2 3 4 5], 2); \
                  M = [1 2; 3 4; 5 6]; e = fft(M); f = fft(M, [], 2); g = fft(M, 4, 1); h = fft([]);");
    assert_eq!(size(&it, "a"), (1, 3));
    assert_eq!(size(&it, "b"), (3, 1));
    assert_eq!(size(&it, "c"), (1, 5));
    close(&num(&it, "d"), &[3.0, -1.0], 1e-12);
    assert_eq!(size(&it, "e"), (3, 2));
    assert_eq!(size(&it, "f"), (3, 2));
    assert_eq!(size(&it, "g"), (4, 2));
    assert_eq!(size(&it, "h"), (0, 0));
    // column sums in the first row; along rows: [3 -1; 7 -1; 11 -1]
    let e = num(&it, "e");
    close(&[e[0], e[3]], &[9.0, 12.0], 1e-12);
    close(&num(&it, "f")[..6], &[3.0, 7.0, 11.0, -1.0, -1.0, -1.0], 1e-12);
    // padding with zeros: fft([1 2 3], 5)(1) is still the sum
    assert!((num(&it, "c")[0] - 6.0).abs() < 1e-12);
}

#[test]
fn ifft_of_conjugate_symmetric_data_is_real() {
    let it = run("x = [1 4 2 8 5 7]; y = ifft(fft(x)); z = ifft([1 2i 3], 'symmetric'); w = ifft([1 2i 3]);");
    assert!(matches!(it.get_var("y"), Some(Value::Num(_))));
    close(&num(&it, "y"), &[1.0, 4.0, 2.0, 8.0, 5.0, 7.0], 1e-12);
    assert!(matches!(it.get_var("z"), Some(Value::Num(_))));
    assert!(matches!(it.get_var("w"), Some(Value::Complex(_))));
}

#[test]
fn fft2_and_shifts() {
    let it = run("X = [16 2 3 13; 5 11 10 8; 9 7 6 12; 4 14 15 1]; \
                  e = max(max(abs(fft2(X) - fft(fft(X).').'))); back = max(max(abs(ifft2(fft2(X)) - X))); \
                  p = size(fft2(X, 2, 6)); s1 = fftshift(1:6); s2 = ifftshift(fftshift(1:7)); s3 = fftshift([1 2; 3 4]); s4 = fftshift([1 2 3; 4 5 6], 2);")
    ;
    assert!(scalar(&it, "e") < 1e-12);
    assert!(scalar(&it, "back") < 1e-12);
    close(&num(&it, "p"), &[2.0, 6.0], 0.0);
    close(&num(&it, "s1"), &[4.0, 5.0, 6.0, 1.0, 2.0, 3.0], 0.0);
    close(&num(&it, "s2"), &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], 0.0);
    close(&num(&it, "s3"), &[4.0, 2.0, 3.0, 1.0], 0.0);
    close(&num(&it, "s4"), &[3.0, 6.0, 1.0, 4.0, 2.0, 5.0], 0.0);
}

#[test]
fn butterworth_matches_published_coefficients() {
    let it = run("[b1, a1] = butter(2, 0.5); [b2, a2] = butter(3, 0.2); [b3, a3] = butter(3, 1, 's'); [b4, a4] = butter(2, 0.3, 'high');");
    close(&num(&it, "b1"), &[0.292893218813452, 0.585786437626905, 0.292893218813452], 1e-12);
    close(&num(&it, "a1"), &[1.0, 0.0, 0.171572875253810], 1e-12);
    close(&num(&it, "b2"), &[0.018098933007514, 0.054296799022543, 0.054296799022543, 0.018098933007514], 1e-11);
    close(&num(&it, "a2"), &[1.0, -1.760041880343169, 1.182893262037831, -0.278059917634546], 1e-11);
    close(&num(&it, "b3"), &[0.0, 0.0, 0.0, 1.0], 1e-12);
    close(&num(&it, "a3"), &[1.0, 2.0, 2.0, 1.0], 1e-12);
    // second-order high pass from the bilinear transform: K = tan(π·Wn/2)
    let k = (std::f64::consts::PI * 0.3 / 2.0).tan();
    let d = 1.0 + 2f64.sqrt() * k + k * k;
    close(&num(&it, "b4"), &[1.0 / d, -2.0 / d, 1.0 / d], 1e-12);
    close(&num(&it, "a4"), &[1.0, 2.0 * (k * k - 1.0) / d, (1.0 - 2f64.sqrt() * k + k * k) / d], 1e-12);
}

#[test]
fn iir_designs_meet_their_edge_specifications() {
    let it = run(
        "db = @(b, a, w) 20*log10(abs(freqz(b, a, w*pi)))'; \
         [b, a] = butter(5, 0.4); bu = db(b, a, [0 0.4]); \
         [b, a] = cheby1(4, 1, 0.3); c1 = db(b, a, [0 0.3]); \
         [b, a] = cheby2(4, 40, 0.3); c2 = db(b, a, [0 0.3]); \
         [b, a] = ellip(4, 1, 40, 0.3); [h, w] = freqz(b, a, 4096); g = 20*log10(abs(h)); \
         el = [g(1), max(g(w < 0.3*pi)), min(g(w <= 0.3*pi)), max(g(w > 0.45*pi))]; \
         [b, a] = butter(3, [0.2 0.5]); bp = db(b, a, [0.2 0.5]); n_bp = numel(a); \
         [b, a] = ellip(3, 1, 40, [0.2 0.5], 'stop'); bs = db(b, a, [0 0.2 0.5 1]); \
         [b, a] = cheby2(3, 30, 0.6, 'high'); hp = db(b, a, [0.6 1]); \
         [b, a] = ellip(5, 0.5, 60, 0.25); stable = max(abs(roots(a)));",
    );
    close(&num(&it, "bu"), &[0.0, -3.010299956639812], 1e-9);
    close(&num(&it, "c1"), &[-1.0, -1.0], 1e-9); // even order: DC at the bottom of the ripple
    close(&num(&it, "c2"), &[0.0, -40.0], 1e-9);
    let el = num(&it, "el");
    close(&[el[0], el[2], el[3]], &[-1.0, -1.0, -40.0], 1e-6);
    assert!(el[1].abs() < 1e-4, "pass band peak {el:?}");
    close(&num(&it, "bp"), &[-3.010299956639812, -3.010299956639812], 1e-9);
    assert_eq!(scalar(&it, "n_bp"), 7.0);
    close(&num(&it, "bs"), &[0.0, -1.0, -1.0, 0.0], 1e-9);
    close(&num(&it, "hp"), &[-30.0, 0.0], 1e-9);
    assert!(scalar(&it, "stable") < 1.0);
}

#[test]
fn zpk_outputs_and_bilinear() {
    let it = run("[z, p, k] = butter(2, 0.5); [zs, ps, ks] = butter(2, 1, 's'); \
                  [bd, ad] = bilinear(1, [1 1], 10); [zd, pd, kd] = bilinear([], -1, 1, 10); \
                  [bw, aw] = bilinear(1, [1 1], 10, 1);");
    close(&num(&it, "z"), &[-1.0, -1.0], 1e-12);
    assert_eq!(size(&it, "p"), (2, 1));
    assert!((scalar(&it, "k") - 0.292893218813452).abs() < 1e-12);
    assert_eq!(size(&it, "zs"), (0, 1));
    let r = std::f64::consts::FRAC_1_SQRT_2;
    close(&num(&it, "ps"), &[-r, -r, r, -r], 1e-12);
    close(&num(&it, "bd"), &[1.0 / 21.0, 1.0 / 21.0], 1e-12);
    close(&num(&it, "ad"), &[1.0, -19.0 / 21.0], 1e-12);
    close(&num(&it, "zd"), &[-1.0], 1e-12);
    close(&num(&it, "pd"), &[19.0 / 21.0], 1e-12);
    // prewarped at 1 Hz: |H| at 1 Hz equals the analog |H(j·2π)|
    let it2 = run("[b, a] = bilinear(1, [1 1], 10, 1); h = abs(freqz(b, a, [1 1], 10)); h = h(1); ha = abs(1/(2i*pi + 1));");
    assert!((scalar(&it2, "h") - scalar(&it2, "ha")).abs() < 1e-12);
    let _ = it;
}

#[test]
fn filter_with_initial_and_final_conditions() {
    let it = run("b = [1 2]; a = [1 -0.5]; x = [1 1 1 2 0 -1]; [y, zf] = filter(b, a, x); \
                  [y1, z1] = filter(b, a, x(1:3)); y2 = filter(b, a, x(4:end), z1); split = max(abs([y1 y2] - y)); \
                  yc = filter(b, a, x'); M = filter(1, [1 -0.5], [1 1; 1 1]); R = filter(1, [1 -0.5], [1 1; 1 1], [], 2); \
                  yi = filter(2, 4, [2 4]);");
    close(&num(&it, "y")[..3], &[1.0, 3.5, 4.75], 1e-12);
    assert!(scalar(&it, "split") < 1e-12);
    assert_eq!(size(&it, "zf"), (1, 1));
    assert_eq!(size(&it, "yc"), (6, 1));
    close(&num(&it, "M"), &[1.0, 1.5, 1.0, 1.5], 1e-12);
    close(&num(&it, "R"), &[1.0, 1.0, 1.5, 1.5], 1e-12);
    close(&num(&it, "yi"), &[1.0, 2.0], 1e-12);
}

#[test]
fn filtfilt_has_zero_phase() {
    // a sine in the pass band comes out with |H|² gain and no delay
    let it = run("[b, a] = butter(4, 0.2); n = (0:399)'; w = 0.05*pi; x = sin(w*n); y = filtfilt(b, a, x); \
                  hg = abs(freqz(b, a, [w w])); g = hg(1)^2; mid = 100:300; err = max(abs(y(mid) - g*x(mid))); \
                  yr = filtfilt(b, a, x'); same = max(abs(yr' - y));");
    assert!(scalar(&it, "err") < 1e-6, "err = {}", scalar(&it, "err"));
    assert_eq!(size(&it, "yr"), (1, 400));
    assert!(scalar(&it, "same") < 1e-12);
    let mut it = Interpreter::new();
    assert!(it.eval("[b, a] = butter(4, 0.2); filtfilt(b, a, 1:12)").is_err());
}

#[test]
fn conv_deconv_and_xcorr() {
    let it = run("c = conv([1 2 3], [1 1 1]); s = conv([1 2 3], [1 1 1], 'same'); v = conv([1 2 3 4], [1 1], 'valid'); \
                  cc = conv([1; 2], [1; 1]); [q, r] = deconv([1 5 6 1], [1 2]); back = conv([1 2], q) + r; \
                  [r1, l1] = xcorr([1 2 3]); [r2, l2] = xcorr([1 2 3], [1 1 1]); r3 = xcorr([1 2 3], 1); \
                  r4 = xcorr([1 2 3], 'biased'); r5 = xcorr([1 2 3], 'normalized'); r6 = xcorr([1; 2; 3]); \
                  zc = conv([1 1i], [1 -1i]);");
    close(&num(&it, "c"), &[1.0, 3.0, 6.0, 5.0, 3.0], 0.0);
    close(&num(&it, "s"), &[3.0, 6.0, 5.0], 0.0);
    close(&num(&it, "v"), &[3.0, 5.0, 7.0], 0.0);
    assert_eq!(size(&it, "cc"), (3, 1));
    close(&num(&it, "q"), &[1.0, 3.0, 0.0], 1e-12);
    close(&num(&it, "r"), &[0.0, 0.0, 0.0, 1.0], 1e-12);
    close(&num(&it, "back"), &[1.0, 5.0, 6.0, 1.0], 1e-12);
    close(&num(&it, "r1"), &[3.0, 8.0, 14.0, 8.0, 3.0], 1e-12);
    close(&num(&it, "l1"), &[-2.0, -1.0, 0.0, 1.0, 2.0], 0.0);
    close(&num(&it, "r2"), &[1.0, 3.0, 6.0, 5.0, 3.0], 1e-12);
    close(&num(&it, "r3"), &[8.0, 14.0, 8.0], 1e-12);
    close(&num(&it, "r4"), &[1.0, 8.0 / 3.0, 14.0 / 3.0, 8.0 / 3.0, 1.0], 1e-12);
    close(&num(&it, "r5")[2..3], &[1.0], 1e-12);
    assert_eq!(size(&it, "r6"), (5, 1));
    close(&num(&it, "zc"), &[1.0, 0.0, 1.0], 1e-12); // (1 + i x)(1 − i x) = 1 + x²
}

#[test]
fn fir1_windows_and_freqz() {
    let it = run("h = fir1(20, 0.3); dc = sum(h); sym = max(abs(h - h(end:-1:1))); \
                  hh = fir1(20, 0.3, 'high'); ny = abs(sum(hh .* (-1).^(0:20))); \
                  hb = fir1(30, [0.3 0.5]); [H, w] = freqz(hb, 1, [0.4*pi 0.4*pi]); bc = abs(H(1)); \
                  hs = fir1(30, [0.3 0.5], 'stop'); sdc = sum(hs); \
                  w1 = hamming(5); w2 = hann(4, 'periodic'); w3 = blackman(3); w4 = kaiser(4, 2); w5 = rectwin(3); \
                  [Hz, wz] = freqz([1 1], 1, 4); [Hw, ww] = freqz([1 1], 1, 4, 'whole'); [Hf, f] = freqz([1 1], 1, 4, 100);");
    assert!((scalar(&it, "dc") - 1.0).abs() < 1e-12);
    assert!(scalar(&it, "sym") < 1e-15);
    assert!((scalar(&it, "ny") - 1.0).abs() < 1e-12);
    assert!((scalar(&it, "bc") - 1.0).abs() < 1e-12);
    assert!((scalar(&it, "sdc") - 1.0).abs() < 1e-12);
    close(&num(&it, "w1"), &[0.08, 0.54, 1.0, 0.54, 0.08], 1e-12);
    close(&num(&it, "w2"), &[0.0, 0.5, 1.0, 0.5], 1e-12);
    close(&num(&it, "w3"), &[0.0, 1.0, 0.0], 1e-12);
    // I0 by its power series: w(k) = I0(β·sqrt(1 − r²))/I0(β), r = −1, −1/3, 1/3, 1
    let i0 = |x: f64| (0..40).fold((1.0, 1.0, 0.0), |(t, _, s), k: i32| (t * (x * x / 4.0) / ((k + 1) * (k + 1)) as f64, 0.0, s + t)).2;
    let (e, m) = (1.0 / i0(2.0), i0(2.0 * (8.0f64 / 9.0).sqrt()) / i0(2.0));
    close(&num(&it, "w4"), &[e, m, m, e], 1e-12);
    close(&num(&it, "w5"), &[1.0, 1.0, 1.0], 0.0);
    assert_eq!(size(&it, "w1"), (5, 1));
    let pi = std::f64::consts::PI;
    close(&num(&it, "wz"), &[0.0, pi / 4.0, pi / 2.0, 3.0 * pi / 4.0], 1e-12);
    close(&num(&it, "ww"), &[0.0, pi / 2.0, pi, 3.0 * pi / 2.0], 1e-12);
    close(&num(&it, "f"), &[0.0, 12.5, 25.0, 37.5], 1e-12);
    // H(e^{iω}) = 1 + e^{−iω}
    close(&num(&it, "Hz")[..2], &[2.0, 1.0 + (pi / 4.0).cos()], 1e-12);
}

#[test]
fn freqs_of_an_analog_filter() {
    let it = run("[h, w] = freqs(1, [1 1], [0 1 10]); m = abs(h); [h2, w2] = freqs([1 0], [1 2 1]); n2 = numel(w2);");
    close(&num(&it, "m"), &[1.0, 1.0 / 2f64.sqrt(), 1.0 / 101f64.sqrt()], 1e-12);
    assert_eq!(scalar(&it, "n2"), 200.0);
}

#[test]
fn spectra_satisfy_parseval_and_find_tones() {
    let it = run("x = sin(0.25*pi*(0:255)) + 0.5; [p, w] = periodogram(x, [], 256); total = sum(p) * 2*pi/256; power = mean(x.^2); \
                  [~, i] = max(p(2:end)); peak = w(i + 1); np = numel(p); \
                  [p2, f2] = periodogram(x, hamming(256), 512, 1000); n2 = numel(p2); fmax = f2(end); \
                  [pt, wt] = periodogram(x, [], 256, 'twosided'); tt = sum(pt) * 2*pi/256; nt = numel(pt); \
                  [pc, wc] = periodogram(x, [], 8, 'centered'); wc1 = wc(1); wcn = wc(end);");
    assert!((scalar(&it, "total") - scalar(&it, "power")).abs() < 1e-10);
    assert!((scalar(&it, "tt") - scalar(&it, "power")).abs() < 1e-10);
    assert!((scalar(&it, "peak") - 0.25 * std::f64::consts::PI).abs() < 1e-12);
    assert_eq!(scalar(&it, "np"), 129.0);
    assert_eq!(scalar(&it, "n2"), 257.0);
    assert_eq!(scalar(&it, "fmax"), 500.0);
    assert_eq!(scalar(&it, "nt"), 256.0);
    let pi = std::f64::consts::PI;
    close(&[scalar(&it, "wc1"), scalar(&it, "wcn")], &[-3.0 * pi / 4.0, pi], 1e-12);

    // Welch: white noise of variance 1 has density 1/π per rad/sample (one-sided)
    let it = run("rng(1); x = randn(20000, 1); [p, w] = pwelch(x); m = mean(p); n = numel(p); \
                  [p2, f2] = pwelch(sin(2*pi*100*(0:999)/1000), 200, 100, 1000, 1000); [~, k] = max(p2); fpk = f2(k);");
    assert!((scalar(&it, "m") * std::f64::consts::PI - 1.0).abs() < 0.05, "mean {}", scalar(&it, "m"));
    assert_eq!(scalar(&it, "n"), 4097.0); // L = fix(20000/4.5) = 4444 → nfft = 8192
    assert_eq!(scalar(&it, "fpk"), 100.0);
}

#[test]
fn spectrogram_shapes_and_values() {
    let it = run("x = sin(0.25*pi*(0:999)); [s, f, t, p] = spectrogram(x); [s2, f2, t2] = spectrogram(x, 128, 64, 128, 1000); \
                  [~, k] = max(abs(s2(:, 1))); fpk = f2(k); \
                  [s3, f3, t3, p3] = spectrogram(x, 100, 50, 100); ref = periodogram(x(1:100), hamming(100), 100); dp = max(abs(p3(:, 1) - ref));");
    assert_eq!(size(&it, "s"), (129, 8));
    assert_eq!(size(&it, "f"), (129, 1));
    assert_eq!(size(&it, "t"), (1, 8));
    assert_eq!(size(&it, "p"), (129, 8));
    assert_eq!(size(&it, "s2"), (65, 14));
    close(&num(&it, "t2")[..2], &[0.064, 0.128], 1e-12);
    assert_eq!(scalar(&it, "fpk"), 125.0);
    assert!(scalar(&it, "dp") < 1e-12);
}

#[test]
fn plots_without_outputs() {
    let mut it = Interpreter::new();
    it.eval("[b, a] = butter(4, 0.3); freqz(b, a); freqs(1, [1 1]); periodogram(randn(1, 300)); pwelch(randn(1, 3000)); spectrogram(randn(1, 3000), 256, 128, 256, 1000);")
        .unwrap();
    let figs = it.take_figures();
    assert_eq!(figs.len(), 5);
    assert_eq!(figs[0].panels.len(), 2);
    for f in &figs {
        assert!(!f.to_svg().is_empty());
    }
}

#[test]
fn helpful_errors() {
    let mut it = Interpreter::new();
    for (src, want) in [
        ("butter(4, 1.2)", "between 0 and 1"),
        ("butter(4, [0.2 0.1])", "increasing"),
        ("butter(4, 0.2, 'stop')", "need 2 cutoff"),
        ("ellip(4, 40, 1, 0.3)", "larger than"),
        ("filter([1 1], 0, [1 2])", "a(1)"),
        ("conv([1 2], [1 2], 'middle')", "unknown shape"),
        ("fft([1 2], 2, 3)", "more than two dimensions"),
        ("pwelch([1 2 3], 10)", "longer than the signal"),
    ] {
        let e = it.eval(src).expect_err(src).to_string();
        assert!(e.contains(want), "{src}: {e}");
    }
}

#[test]
fn example_notebook_runs() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/signals.nmd")).unwrap();
    let dir = std::env::temp_dir().join(format!("numera-signals-nb-{}", std::process::id()));
    let mut it = Interpreter::new();
    let report = numera_core::notebook::run(&src, &mut it, &dir, "figs").unwrap();
    let svgs = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.failed, None, "{}", report.markdown);
    assert!(report.markdown.contains("strongest tone at 50 Hz"), "{}", report.markdown);
    assert_eq!(svgs, 7, "one figure per plotting cell");
}
