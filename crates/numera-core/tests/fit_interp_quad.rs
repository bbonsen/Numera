//! Polynomial fitting, interpolation and integration (roadmap phase 1b): known answers and
//! the results MATLAB and Octave give (from their documentation and worked by hand).
//!
//! Each case is `(code, variable, expected, tolerance)`; values are column-major.

use numera_core::{Interpreter, Value};

enum Want {
    /// Values, compared to the case's tolerance (NaN matches NaN).
    N(&'static [f64]),
    /// Size, then values.
    S((usize, usize), &'static [f64]),
}
use Want::*;

const T: f64 = 1e-9;
const Q: f64 = 1e-7;

const CASES: &[(&str, &str, Want, f64)] = &[
    // ---- polyfit / polyval ----
    ("p = polyfit([1 2 3], [2 4 6], 1);", "p", S((1, 2), &[2.0, 0.0]), T),
    ("x = 0:4; p = polyfit(x, x.^2 + 1, 2);", "p", N(&[1.0, 0.0, 1.0]), T),
    ("p = polyfit((1:5)', [1 3 2 5 4]', 1);", "p", S((1, 2), &[0.8, 0.6]), T),
    ("[p, S] = polyfit(1:5, [1 3 2 5 4], 1); n = S.normr;", "n", N(&[1.897_366_596_101_028]), T),
    ("[p, S] = polyfit(1:5, [1 3 2 5 4], 1); d = S.df;", "d", N(&[3.0]), T),
    ("[p, S] = polyfit(1:5, [1 3 2 5 4], 1); r = size(S.R);", "r", N(&[2.0, 2.0]), T),
    ("[p, S, mu] = polyfit(1:5, [1 3 2 5 4], 1);", "mu", S((2, 1), &[3.0, 1.581_138_830_084_19]), T),
    ("[p, S, mu] = polyfit(1:5, [1 3 2 5 4], 1);", "p", N(&[1.264_911_064_067_352, 3.0]), T),
    // prediction interval: s * sqrt(1 + 1/n + (x - xbar)^2 / Sxx) with s^2 = 3.6/3
    ("[p, S] = polyfit(1:5, [1 3 2 5 4], 1); [y, d] = polyval(p, 3, S);", "d", N(&[1.2]), T),
    ("[p, S] = polyfit(1:5, [1 3 2 5 4], 1); [y, d] = polyval(p, [1 5], S);", "d", N(&[1.385_640_646_055_102, 1.385_640_646_055_102]), T),
    ("[p, S, mu] = polyfit(1:5, [1 3 2 5 4], 1); y = polyval(p, 4, [], mu);", "y", N(&[3.8]), T),
    ("[p, S, mu] = polyfit(1:5, [1 3 2 5 4], 1); [y, d] = polyval(p, 3, S, mu);", "d", N(&[1.2]), T),
    ("y = polyval([1 2 3], [1 2; 3 4]);", "y", S((2, 2), &[6.0, 18.0, 11.0, 27.0]), T),
    // ---- polynomial algebra ----
    ("[q, r] = deconv([1 5 6], [1 2]);", "q", N(&[1.0, 3.0]), T),
    ("[q, r] = deconv([1 5 7], [1 2]);", "r", N(&[0.0, 0.0, 1.0]), T),
    ("[q, r] = deconv([1 2], [1 2 3]);", "q", N(&[0.0]), T),
    ("d = polyder([1 2 3]);", "d", N(&[2.0, 2.0]), T),
    ("d = polyder(5);", "d", N(&[0.0]), T),
    ("d = polyder([1 1], [1 -1]);", "d", N(&[2.0, 0.0]), T),
    ("[q, d] = polyder(1, [1 0]);", "q", N(&[-1.0]), T),
    ("[q, d] = polyder(1, [1 0]);", "d", N(&[1.0, 0.0, 0.0]), T),
    ("p = polyint([3 2 1]);", "p", N(&[1.0, 1.0, 1.0, 0.0]), T),
    ("p = polyint([3 2 1], 5);", "p", N(&[1.0, 1.0, 1.0, 5.0]), T),
    ("[r, p, k] = residue([-4 8], [1 6 8]);", "r", S((2, 1), &[-12.0, 8.0]), T),
    ("[r, p, k] = residue([-4 8], [1 6 8]);", "p", N(&[-4.0, -2.0]), T),
    ("[r, p, k] = residue([-4 8], [1 6 8]); k = size(k);", "k", N(&[0.0, 0.0]), T),
    ("[r, p, k] = residue([2 0 0 1 0], [1 0 1]);", "k", N(&[2.0, 0.0, -2.0]), T),
    ("[r, p, k] = residue([2 0 0 1 0], [1 0 1]); r = sort(imag(r));", "r", N(&[-1.0, 1.0]), T),
    ("[r, p, k] = residue([2 0 0 1 0], [1 0 1]); p = imag(p);", "p", N(&[1.0, -1.0]), T),
    ("[r, p, k] = residue([2 0 0 1 0], [1 0 1]); r = real(r);", "r", N(&[0.5, 0.5]), T),
    ("[r, p, k] = residue([1 0], [1 2 1]);", "r", N(&[1.0, -1.0]), 1e-6),
    ("[r, p, k] = residue([1 0], [1 2 1]);", "p", N(&[-1.0, -1.0]), 1e-6),
    ("[b, a] = residue([-12; 8], [-4; -2], []);", "b", N(&[-4.0, 8.0]), T),
    ("[b, a] = residue([-12; 8], [-4; -2], []);", "a", N(&[1.0, 6.0, 8.0]), T),
    ("[b, a] = residue([1; -1], [-1; -1], []);", "b", N(&[1.0, 0.0]), T),
    ("[b, a] = residue([1; -1], [-1; -1], [1]);", "b", N(&[1.0, 3.0, 1.0]), T),
    ("[r, p, k] = residue([1 2], [1 3 2]); [b, a] = residue(r, p, k);", "b", N(&[1.0, 2.0]), T),
    // ---- interp1 ----
    ("v = interp1([1 2 3], [10 20 30], 2.5);", "v", N(&[25.0]), T),
    ("v = interp1([10 20 30], 2.5);", "v", N(&[25.0]), T),
    ("v = interp1([3 1 2], [30 10 20], [1.5; 2.5]);", "v", S((2, 1), &[15.0, 25.0]), T),
    ("v = interp1([1 2 3], [10 20 30], [0 4]);", "v", N(&[f64::NAN, f64::NAN]), T),
    ("v = interp1([1 2 3], [10 20 30], [0 4], 'linear', 'extrap');", "v", N(&[0.0, 40.0]), T),
    ("v = interp1([1 2 3], [10 20 30], [0 4], 'linear', -1);", "v", N(&[-1.0, -1.0]), T),
    ("v = interp1([1 2 3], [10 20 30], [1.4 1.5 2.9], 'nearest');", "v", N(&[10.0, 20.0, 30.0]), T),
    ("v = interp1([1 2 3], [10 20 30], [1.5 3 3.5 0.5], 'previous');", "v", N(&[10.0, 30.0, f64::NAN, f64::NAN]), T),
    ("v = interp1([1 2 3], [10 20 30], [0.5 1 1.5 3.5], 'next');", "v", N(&[f64::NAN, 10.0, 20.0, f64::NAN]), T),
    ("x = 0:3; v = interp1(x, x.^3, [1.5 4], 'spline');", "v", N(&[3.375, 64.0]), T),
    ("v = interp1([1 2 3], [1 2 4], 2.5, 'pchip');", "v", N(&[2.854_166_666_666_667]), T),
    ("v = interp1([1 2 3], [1 2 4], 2.5, 'cubic');", "v", N(&[2.854_166_666_666_667]), T),
    ("v = interp1(1:5, 2*(1:5), [2.5 6], 'makima');", "v", N(&[5.0, 12.0]), T),
    ("v = interp1([1 2 3], [1 10; 2 20; 3 30], [1.5 2.5]);", "v", S((2, 2), &[1.5, 2.5, 15.0, 25.0]), T),
    ("v = interp1([1 2], [1 3], 1.5, 'spline');", "v", N(&[2.0]), T),
    ("v = interp1([0 1 3], [0 1 9], 2, 'spline');", "v", N(&[4.0]), T),
    // ---- spline / pchip / makima / pp ----
    ("x = 0:4; v = spline(x, x.^3 - 2*x, 2.5);", "v", N(&[10.625]), T),
    // clamped with slopes 0: the cubic 3x^2 - 2x^3 on [0, 1]
    ("v = spline([0 1], [0 0 1 0], 0.25);", "v", N(&[0.15625]), T),
    ("pp = spline(0:3, (0:3).^2); v = ppval(pp, [0.5 5]);", "v", N(&[0.25, 25.0]), T),
    ("pp = spline(0:3, (0:3).^2); n = [pp.pieces pp.order pp.dim];", "n", N(&[3.0, 4.0, 1.0]), T),
    ("pp = mkpp([0 1 2], [1 0; 2 1]); v = ppval(pp, [0.5 1.5]);", "v", N(&[0.5, 2.0]), T),
    ("[b, c, l, k, d] = unmkpp(mkpp([0 1 2], [1 0; 2 1]));", "k", N(&[2.0]), T),
    ("v = spline(0:3, [0:3; (0:3).^2], 1.5);", "v", S((2, 1), &[1.5, 2.25]), T),
    ("v = pchip([1 2 3], [1 2 4], 2.5);", "v", N(&[2.854_166_666_666_667]), T),
    // monotone data stays monotone, without overshoot
    ("v = pchip([0 1 2 3], [0 0 1 1], 0.5:1:2.5);", "v", N(&[0.0, 0.5, 1.0]), T),
    // a flat run of three or more points stays flat
    ("v = makima(0:5, [0 0 0 1 1 1], [0.5 1.5 2.5 3.5 4.5]);", "v", N(&[0.0, 0.0, 0.5, 1.0, 1.0]), T),
    ("pp = interp1([1 2 3], [2 4 8], 'linear', 'pp'); v = ppval(pp, 2.5);", "v", N(&[6.0]), T),
    // ---- interp2 ----
    ("V = [1 2; 3 4]; v = interp2(V, 1.5, 1.5);", "v", N(&[2.5]), T),
    ("V = [1 2; 3 4]; v = interp2([1 2], [1 2], V, 1.5, 1);", "v", N(&[1.5]), T),
    ("V = [1 2; 3 4]; v = interp2(V, [1 1.5 2], [1; 2]);", "v", S((2, 3), &[1.0, 3.0, 1.5, 3.5, 2.0, 4.0]), T),
    ("V = [1 2; 3 4]; v = interp2(V, 3, 1);", "v", N(&[f64::NAN]), T),
    ("V = [1 2; 3 4]; v = interp2(V, 3, 1, 'linear', 0);", "v", N(&[0.0]), T),
    ("V = [1 2; 3 4]; v = interp2(V, 1.4, 1.6, 'nearest');", "v", N(&[3.0]), T),
    ("[X, Y] = meshgrid(1:4, 1:5); V = X.^2 + 10*Y; v = interp2(X, Y, V, 2.5, 3.5, 'cubic');", "v", N(&[41.25]), T),
    ("[X, Y] = meshgrid(1:4, 1:5); V = X.^3 + Y.^2; v = interp2(X, Y, V, 2.5, 3.5, 'spline');", "v", N(&[27.875]), T),
    ("[X, Y] = meshgrid([1 2 4 5], 1:5); V = X + 10*Y; v = interp2(X, Y, V, 3, 2.5, 'cubic');", "v", N(&[28.0]), T),
    ("[X, Y] = meshgrid(1:4, 1:5); V = X + 10*Y; v = interp2(X, Y, V, [1.5 2.5], [2 3], 'makima');", "v", N(&[21.5, 32.5]), T),
    ("v = size(interp2(ones(4)));", "v", N(&[7.0, 7.0]), T),
    ("F = griddedInterpolant([1 2 3], [10 20 30]); v = F([2.5 4]);", "v", N(&[25.0, 40.0]), T),
    ("F = griddedInterpolant([1 2 3], [10 20 30], 'linear', 'none'); v = F(4);", "v", N(&[f64::NAN]), T),
    ("F = griddedInterpolant({1:3, 1:2}, [1 2; 3 4; 5 6]); v = F(2.5, 1.5);", "v", N(&[4.5]), T),
    ("[X2, X1] = meshgrid(1:2, 1:3); F = griddedInterpolant(X1, X2, X1 + 10*X2); v = F(1.5, 2);", "v", N(&[21.5]), T),
    // ---- integration ----
    ("q = integral(@(x) x.^2, 0, 1);", "q", N(&[1.0 / 3.0]), Q),
    ("q = integral(@(x) exp(-x.^2), -Inf, Inf);", "q", N(&[1.772_453_850_905_516]), Q),
    ("q = integral(@(x) 1 ./ x.^2, 1, Inf);", "q", N(&[1.0]), Q),
    ("q = integral(@(x) exp(x), -Inf, 0);", "q", N(&[1.0]), Q),
    ("q = integral(@(x) log(x), 0, 1);", "q", N(&[-1.0]), 1e-6),
    ("q = integral(@(x) 1 ./ sqrt(x), 0, 1);", "q", N(&[2.0]), 1e-6),
    ("q = integral(@(x) x, 1, 0);", "q", N(&[-0.5]), Q),
    ("q = integral(@(x) x, 2, 2);", "q", N(&[0.0]), Q),
    ("q = integral(@(x) abs(x - 1), 0, 3, 'Waypoints', 1);", "q", N(&[2.5]), Q),
    ("q = integral(@(x) sin(x), 0, pi, 'RelTol', 1e-12, 'AbsTol', 1e-14);", "q", N(&[2.0]), 1e-12),
    ("q = integral(@(x) [x, x.^2; 1, 2*x], 0, 1, 'ArrayValued', true);", "q", S((2, 2), &[0.5, 1.0, 1.0 / 3.0, 1.0]), Q),
    ("[q, e] = quadgk(@(x) sin(x), 0, pi);", "q", N(&[2.0]), Q),
    ("[q, e] = quadgk(@(x) sin(x), 0, pi); e = e < 1e-6;", "e", N(&[1.0]), T),
    ("q = quadgk(@(x) exp(-x), 0, Inf);", "q", N(&[1.0]), Q),
    ("q = integral2(@(x, y) x .* y, 0, 1, 0, 2);", "q", N(&[1.0]), Q),
    ("q = integral2(@(x, y) ones(size(x)), 0, 1, 0, @(x) x);", "q", N(&[0.5]), Q),
    ("q = integral2(@(x, y) exp(-x.^2 - y.^2), -Inf, Inf, -Inf, Inf);", "q", N(&[std::f64::consts::PI]), 1e-6),
    ("q = integral3(@(x, y, z) x + y + z, 0, 1, 0, 1, 0, 1);", "q", N(&[1.5]), Q),
    ("q = integral3(@(x, y, z) ones(size(x)), 0, 1, 0, @(x) 1 - x, 0, @(x, y) 1 - x - y);", "q", N(&[1.0 / 6.0]), Q),
    ("c = cumtrapz([1 2 3]);", "c", S((1, 3), &[0.0, 1.5, 4.0]), T),
    ("c = cumtrapz([0 1 3], [1 2 3]);", "c", N(&[0.0, 1.5, 6.5]), T),
    ("c = cumtrapz([1 2; 3 4]);", "c", S((2, 2), &[0.0, 2.0, 0.0, 3.0]), T),
    ("c = cumtrapz([1 2; 3 4], 2);", "c", S((2, 2), &[0.0, 0.0, 1.5, 3.5]), T),
    ("c = cumtrapz(0.5, [1 2 3]);", "c", N(&[0.0, 0.75, 2.0]), T),
    ("c = trapz([1 2; 3 4]);", "c", S((1, 2), &[2.0, 3.0]), T),
    ("c = trapz([1 2; 3 4], 2);", "c", S((2, 1), &[1.5, 3.5]), T),
    ("c = trapz(0.5, [1 2 3]);", "c", N(&[2.0]), T),
    ("c = trapz([0 1 3], [1 2 3]');", "c", N(&[6.5]), T),
];

fn check(code: &str, var: &str, want: &Want, tol: f64) -> Result<(), String> {
    let mut it = Interpreter::new();
    it.eval(code).map_err(|e| e.to_string())?;
    let v = it.get_var(var).ok_or_else(|| format!("`{var}` was not set"))?;
    let close = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y || (x - y).abs() <= tol * y.abs().max(1.0));
    let ok = match (want, v) {
        (N(w), Value::Num(m) | Value::Bool(m)) => close(&m.data, w),
        (S(shape, w), Value::Num(m) | Value::Bool(m)) => (m.rows, m.cols) == *shape && close(&m.data, w),
        _ => false,
    };
    if ok { Ok(()) } else { Err(format!("got {}", v.display(var).trim_end())) }
}

#[test]
fn fitting_interpolation_and_integration() {
    let failures: Vec<String> = CASES
        .iter()
        .filter_map(|(code, var, want, tol)| check(code, var, want, *tol).err().map(|e| format!("  {code:?}\n    {e}")))
        .collect();
    assert!(failures.is_empty(), "{} of {} cases failed:\n{}", failures.len(), CASES.len(), failures.join("\n"));
}

#[test]
fn errors_explain_the_problem() {
    for (code, needle) in [
        ("integral(@(x) x^2, 0, 1)", ""),
        ("integral(@(x) 1, 0, 1)", "values for"),
        ("interp1([1 1 2], [1 2 3], 1.5)", "distinct"),
        ("interp1([1 2], [1 2 3], 1.5)", "points"),
        ("interp1([1 2], [1 2], 1.5, 'bogus')", "unknown interpolation method"),
        ("polyfit([1 2], [1 2 3], 1)", "same number"),
        ("deconv([1 2], [0 1])", "non-zero"),
        ("interp2([1 2; 3 4], [1 2], [1 2 3])", "Yq"),
    ] {
        let mut it = Interpreter::new();
        let e = it.eval(code).expect_err(code).to_string();
        assert!(e.contains(needle), "{code}: {e}");
    }
}

#[test]
fn polyfit_warns_when_underdetermined() {
    let mut it = Interpreter::new();
    let out = it.eval("p = polyfit([1 2], [1 2], 3);").unwrap();
    assert!(out.contains("warning: polyfit"), "{out}");
}
