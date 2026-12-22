//! Octave/MATLAB compatibility of N-D interpolation, N-D array functions and more linear
//! algebra (roadmap phase 1b): small programs with the results MATLAB documents, worked
//! out by hand (exact polynomial reproduction, closed forms). Same format as
//! `octave_compat.rs`; a separate table so tracks that add cases at the same time do not
//! collide.

use numera_core::{Interpreter, Value};

enum Want {
    /// Values in column-major order, compared to 1e-9 (relative for large values; NaN matches NaN).
    N(&'static [f64]),
    /// Size, then values.
    S(&'static [usize], &'static [f64]),
    /// Logical with these values.
    B(&'static [f64]),
}
use Want::*;

const NAN: f64 = f64::NAN;

const CASES: &[(&str, &str, Want)] = &[
    // ---- ndgrid and 3-D meshgrid ----
    ("[X, Y] = ndgrid(1:3, 1:2); x = X;", "x", S(&[3, 2], &[1.0, 2.0, 3.0, 1.0, 2.0, 3.0])),
    ("[X, Y] = ndgrid(1:3, 1:2); x = Y;", "x", S(&[3, 2], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0])),
    ("[X, Y, Z] = ndgrid(1:2); x = size(Z);", "x", N(&[2.0, 2.0, 2.0])),
    ("[X, Y, Z] = ndgrid(1:2, 1:3, 1:4); x = squeeze(Z(1, 1, :))';", "x", N(&[1.0, 2.0, 3.0, 4.0])),
    ("[X, Y, Z] = meshgrid(1:2, 1:3, 1:4); x = size(X);", "x", N(&[3.0, 2.0, 4.0])),
    ("[X, Y, Z] = meshgrid(1:2, 1:3, 1:4); x = [X(1, 2, 1) Y(3, 1, 1) Z(1, 1, 4)];", "x", N(&[2.0, 3.0, 4.0])),
    // ---- interpn (ndgrid layout) ----
    ("[X, Y, Z] = ndgrid(0:3); V = X + 2*Y + 3*Z; x = interpn(X, Y, Z, V, 1.5, 0.5, 2);", "x", N(&[8.5])),
    ("[X, Y, Z] = ndgrid(0:3); V = X + 2*Y + 3*Z; x = interpn(0:3, 0:3, 0:3, V, [0.5 2.5], [1 1], [0 3]);", "x", N(&[2.5, 13.5])),
    // outside the grid: NaN, or the extrapolation value
    ("[X, Y, Z] = ndgrid(0:3); V = X + Y + Z; x = interpn(X, Y, Z, V, 4, 0, 0);", "x", N(&[NAN])),
    ("[X, Y, Z] = ndgrid(0:3); V = X + Y + Z; x = interpn(X, Y, Z, V, [4 1], [0 1], [0 1], 'spline', -1);", "x", N(&[-1.0, 3.0])),
    // nearest: ties go up, as in interp1
    ("[X, Y, Z] = ndgrid(0:3); V = X + 10*Y + 100*Z; x = interpn(X, Y, Z, V, 1.4, 1.5, 2.6, 'nearest');", "x", N(&[321.0])),
    // spline reproduces cubics; cubic convolution reproduces quadratics on a uniform grid
    ("[X, Y, Z] = ndgrid(0:4); V = X.^3 - 2*Y.^3 + Z.^3; x = interpn(X, Y, Z, V, 1.3, 2.6, 0.7, 'spline');", "x", N(&[1.3f64 * 1.3 * 1.3 - 2.0 * 2.6 * 2.6 * 2.6 + 0.7 * 0.7 * 0.7])),
    ("[X, Y, Z] = ndgrid(0:5); V = X.^2 + Y.^2 - Z.^2; x = interpn(X, Y, Z, V, 2.3, 1.6, 2.5, 'cubic');", "x", N(&[2.3f64 * 2.3 + 1.6 * 1.6 - 2.5 * 2.5])),
    // pchip and makima are the 1-D methods along each dimension
    ("x0 = [0 1 3 4 7]; v = [0 2 1 5 4]; V = repmat(v', 1, 3, 2); x = interpn(x0, 1:3, 1:2, V, 2.2, 2, 1, 'pchip') - interp1(x0, v, 2.2, 'pchip');", "x", N(&[0.0])),
    ("x0 = [0 1 3 4 7]; v = [0 2 1 5 4]; V = repmat(v', 1, 3, 2); x = interpn(x0, 1:3, 1:2, V, 5.5, 2.5, 1.5, 'makima') - interp1(x0, v, 5.5, 'makima');", "x", N(&[0.0])),
    // the grid 1:size(V, k), and grid vectors of mixed sizes
    ("x = interpn(magic(4), 2.5, 1.5);", "x", N(&[8.0])),
    ("x = interpn(magic(4), [1 2], [1; 2; 3]);", "x", S(&[2, 3], &[16.0, 5.0, 2.0, 11.0, 3.0, 10.0])),
    ("V = reshape(1:24, 2, 3, 4); x = interpn(V, 2, 3, 4);", "x", N(&[24.0])),
    ("x = size(interpn(rand(3, 4, 2)));", "x", N(&[5.0, 7.0, 3.0])),
    ("x = interpn([1 2 3], [10 20 30], 2.5);", "x", N(&[25.0])),
    ("x = interpn([10 20 30], 1.5);", "x", N(&[15.0])),
    // ---- interp3 (meshgrid layout) ----
    ("[X, Y, Z] = meshgrid(1:4, 1:3, 1:2); V = X + 10*Y + 100*Z; x = interp3(X, Y, Z, V, 2.5, 1.5, 1.25);", "x", N(&[142.5])),
    ("[X, Y, Z] = meshgrid(1:4, 1:3, 1:2); V = X + 10*Y + 100*Z; x = interp3(V, [1 2], [1; 2], [1 2]);", "x", S(&[2, 2, 2], &[111.0, 121.0, 112.0, 122.0, 211.0, 221.0, 212.0, 222.0])),
    ("[X, Y, Z] = meshgrid(0:4); V = X.^3 + Y.^2 .* Z; x = interp3(X, Y, Z, V, 1.5, 2.5, 3.5, 'spline');", "x", N(&[1.5f64 * 1.5 * 1.5 + 2.5 * 2.5 * 3.5])),
    ("[X, Y, Z] = meshgrid(1:4, 1:3, 1:2); V = X + 10*Y + 100*Z; x = interp3(X, Y, Z, V, 5, 1, 1);", "x", N(&[NAN])),
    ("[X, Y, Z] = meshgrid(1:4, 1:3, 1:2); V = X + 10*Y + 100*Z; x = interp3(X, Y, Z, V, 5, 1, 1, 'linear', 0);", "x", N(&[0.0])),
    ("V = rand(3, 4, 2); x = size(interp3(V));", "x", N(&[5.0, 7.0, 3.0])),
    // ---- N-D griddedInterpolant ----
    ("[X, Y, Z] = ndgrid(0:3, 0:4, 0:2); V = X.^2 + 2*Y + 3*Z; F = griddedInterpolant({0:3, 0:4, 0:2}, V); x = F(1.5, 0.5, 1);", "x", N(&[6.5])),
    ("[X, Y, Z] = ndgrid(0:3, 0:4, 0:2); V = X.^2 + 2*Y + 3*Z; F = griddedInterpolant(X, Y, Z, V, 'spline'); x = F([1.5 0.5 1; 2 2 2]);", "x", S(&[2, 1], &[6.25, 14.0])),
    ("[X, Y, Z] = ndgrid(0:3, 0:4, 0:2); V = X.^2 + 2*Y + 3*Z; F = griddedInterpolant(X, Y, Z, V); x = F({[1 2], [0 1], 1});", "x", S(&[2, 2], &[4.0, 7.0, 6.0, 9.0])),
    // extrapolation by the method (linear here), or none
    ("[X, Y, Z] = ndgrid(0:3, 0:4, 0:2); V = X.^2 + 2*Y + 3*Z; F = griddedInterpolant(X, Y, Z, V); x = F(4, 0, 0);", "x", N(&[14.0])),
    ("[X, Y, Z] = ndgrid(0:3, 0:4, 0:2); V = X.^2 + 2*Y + 3*Z; F = griddedInterpolant(X, Y, Z, V, 'linear', 'none'); x = F(4, 0, 0);", "x", N(&[NAN])),
    ("V = reshape(1:24, 2, 3, 4); F = griddedInterpolant(V); x = F(1.5, 2, 3);", "x", N(&[15.5])),
    // ---- N-D sort and circshift ----
    ("A = cat(3, [3 1; 2 4], [0 5; 9 -1]); x = sort(A, 3);", "x", S(&[2, 2, 2], &[0.0, 2.0, 1.0, -1.0, 3.0, 9.0, 5.0, 4.0])),
    ("A = cat(3, [3 1; 2 4], [0 5; 9 -1]); [s, x] = sort(A, 3, 'descend');", "x", S(&[2, 2, 2], &[1.0, 2.0, 2.0, 1.0, 2.0, 1.0, 1.0, 2.0])),
    ("A = cat(3, [3 1; 2 4], [0 5; 9 -1]); x = sort(A);", "x", S(&[2, 2, 2], &[2.0, 3.0, 1.0, 4.0, 0.0, 9.0, -1.0, 5.0])),
    ("x = sort([3 1 2; 6 5 4], 2);", "x", S(&[2, 3], &[1.0, 4.0, 2.0, 5.0, 3.0, 6.0])),
    ("[s, x] = sort([2 NaN 1 2]);", "x", N(&[3.0, 1.0, 4.0, 2.0])), // NaN last, ties keep their order
    ("x = sort([2 NaN 1], 'descend');", "x", N(&[NAN, 2.0, 1.0])),
    ("x = sort(reshape(4:-1:1, 1, 1, 4));", "x", S(&[1, 1, 4], &[1.0, 2.0, 3.0, 4.0])), // first non-singleton dimension
    ("x = sort([3 1 2], 3);", "x", N(&[3.0, 1.0, 2.0])),
    ("A = cat(3, [1 2; 3 4], [5 6; 7 8]); x = circshift(A, 1, 3);", "x", S(&[2, 2, 2], &[5.0, 7.0, 6.0, 8.0, 1.0, 3.0, 2.0, 4.0])),
    ("A = cat(3, [1 2; 3 4], [5 6; 7 8]); x = circshift(A, [1 0 1]);", "x", S(&[2, 2, 2], &[7.0, 5.0, 8.0, 6.0, 3.0, 1.0, 4.0, 2.0])),
    ("x = circshift(reshape(1:4, 1, 1, 4), 1);", "x", S(&[1, 1, 4], &[4.0, 1.0, 2.0, 3.0])),
    ("x = circshift([1 2; 3 4], 1, 2);", "x", S(&[2, 2], &[2.0, 4.0, 1.0, 3.0])),
    ("x = circshift(1:5, -2);", "x", N(&[3.0, 4.0, 5.0, 1.0, 2.0])),
    ("x = circshift([1 2 3], 1, 3);", "x", N(&[1.0, 2.0, 3.0])),
    // ---- rcond ----
    ("x = rcond([1 2; 3 4]);", "x", N(&[1.0 / 21.0])),
    ("x = rcond(hilb(4));", "x", N(&[1.0 / 28375.0])),
    ("x = rcond(eye(3));", "x", N(&[1.0])),
    ("x = rcond([1 2; 2 4]);", "x", N(&[0.0])),
    ("x = rcond([]);", "x", N(&[f64::INFINITY])),
    ("x = rcond([1 NaN; 0 1]);", "x", N(&[NAN])),
    ("x = rcond([1 1i; 2 3]);", "x", N(&[0.180_277_563_773_199_47])), // 1 / (4 · 5/√13)
    // ---- ordschur ----
    ("A = [1 2 3; 0 4 5; 0 0 6]; [U, T] = schur(A); [US, TS] = ordschur(U, T, [0 0 1]); x = diag(TS)';", "x", N(&[6.0, 1.0, 4.0])),
    ("A = [1 2 3; 0 4 5; 0 0 6]; [U, T] = schur(A); [US, TS] = ordschur(U, T, [0 0 1]); x = norm(US*TS*US' - A) < 1e-13 && norm(US'*US - eye(3)) < 1e-14;", "x", B(&[1.0])),
    ("A = [1 2 3; 0 4 5; 0 0 6]; [U, T] = schur(A); [US, TS] = ordschur(U, T, [1 3 2]); x = diag(TS)';", "x", N(&[4.0, 6.0, 1.0])), // clusters: highest first
    // a complex pair stays a standardized 2×2 block
    ("A = [1 -5 0 2; 5 1 0 1; 0 0 3 1; 0 0 0 -2]; [U, T] = schur(A); [US, TS] = ordschur(U, T, 'lhp'); x = [TS(1, 1) TS(4, 4) TS(2, 2) - TS(3, 3) TS(4, 3) TS(4, 2)];", "x", N(&[-2.0, 3.0, 0.0, 0.0, 0.0])),
    ("A = [1 -5 0 2; 5 1 0 1; 0 0 3 1; 0 0 0 -2]; [U, T] = schur(A); [US, TS] = ordschur(U, T, [0 0 1 1]); x = [TS(1, 1) TS(2, 2) TS(2, 1) TS(3, 3) - 1 abs(TS(4, 3) * TS(3, 4)) - 25];", "x", N(&[3.0, -2.0, 0.0, 0.0, 0.0])),
    ("A = [1 -5 0 2; 5 1 0 1; 0 0 3 1; 0 0 0 -2]; [U, T] = schur(A); [US, TS] = ordschur(U, T, 'lhp'); x = norm(US*TS*US' - A) < 1e-13 && norm(US'*US - eye(4)) < 1e-14;", "x", B(&[1.0])),
    ("A = magic(4); [U, T] = schur(A, 'complex'); [US, TS] = ordschur(U, T, abs(diag(T)) < 1); x = abs(TS(1, 1)) < 1e-12 && norm(US*TS*US' - A) < 1e-12;", "x", B(&[1.0])),
    // ---- expm of complex matrices ----
    ("E = expm([0 1i; 1i 0]); D = E - [cos(1) 1i*sin(1); 1i*sin(1) cos(1)]; x = max(abs(D(:))) < 1e-14;", "x", B(&[1.0])),
    ("E = expm([1i*pi 0; 0 2]); x = [real(E(1, 1)) imag(E(1, 1)) E(2, 2)];", "x", N(&[-1.0, 0.0, 7.389_056_098_930_65])),
    ("A = [1+2i 3; -1i 2]; D = expm(A) * expm(-A) - eye(2); x = max(abs(D(:))) < 1e-12;", "x", B(&[1.0])),
];

fn check(code: &str, var: &str, want: &Want) -> Result<(), String> {
    let mut it = Interpreter::new();
    it.eval(code).map_err(|e| e.to_string())?;
    let v = it.get_var(var).ok_or_else(|| format!("`{var}` was not set"))?;
    let close = |a: &[f64], b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y || (x - y).abs() < 1e-9 * y.abs().max(1.0))
    };
    let ok = match (want, v) {
        (N(w), Value::Num(m) | Value::Bool(m)) => close(&m.data, w),
        (S(shape, w), Value::Num(m) | Value::Bool(m)) => m.dims() == *shape && close(&m.data, w),
        (B(w), Value::Bool(m)) => close(&m.data, w),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("got {}", v.display(var).trim_end()))
    }
}

#[test]
fn octave_compatibility_of_nd_interpolation_arrays_and_linear_algebra() {
    let failures: Vec<String> = CASES
        .iter()
        .filter_map(|(code, var, want)| check(code, var, want).err().map(|e| format!("  {code:?}\n    {e}")))
        .collect();
    assert!(failures.is_empty(), "{} of {} cases differ from Octave:\n{}", failures.len(), CASES.len(), failures.join("\n"));
}
