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
    // ---- qz eigenvectors: A*V*diag(BB) = B*V*diag(AA), diag(BB)*W'*A = diag(AA)*W'*B ----
    ("A = [1 2 3; 4 5 6; 7 8 10]; B = [2 0 1; 1 3 0; 0 1 4]; [AA, BB, Q, Z, V, W] = qz(A, B); x = max(max(abs(A*V*diag(diag(BB)) - B*V*diag(diag(AA))))) < 1e-12;", "x", B(&[1.0])),
    ("A = [1 2 3; 4 5 6; 7 8 10]; B = [2 0 1; 1 3 0; 0 1 4]; [AA, BB, Q, Z, V, W] = qz(A, B); x = max(max(abs(diag(diag(BB))*W'*A - diag(diag(AA))*W'*B))) < 1e-12;", "x", B(&[1.0])),
    ("[AA, BB, Q, Z, V] = qz([2 0; 0 3], eye(2)); x = abs(V);", "x", N(&[1.0, 0.0, 0.0, 1.0])), // largest component 1
    ("A = [0 1 0; -1 0 0; 0 0 2]; B = [1 0 0; 0 2 0; 1 0 1]; [AA, BB, Q, Z, V, W] = qz(A, B, 'real'); D = [eig(AA(1:2, 1:2), BB(1:2, 1:2)); AA(3, 3)/BB(3, 3)]; x = [max(max(abs(A*V - B*V*diag(D)))) max(max(abs(W'*A - diag(D)*W'*B)))] < 1e-12;", "x", B(&[1.0, 1.0])),
    // ---- ordqz ----
    ("[AA, BB, Q, Z] = qz([1 2; 0 3], eye(2)); [AAS, BBS] = ordqz(AA, BB, Q, Z, [0 1]); x = diag(AAS) ./ diag(BBS);", "x", N(&[3.0, 1.0])),
    ("A = [1 2 3; 4 5 6; 7 8 10]; B = [2 0 1; 1 3 0; 0 1 4]; [AA, BB, Q, Z] = qz(A, B); [AAS, BBS, QS, ZS] = ordqz(AA, BB, Q, Z, 'udi'); x = [abs(diag(AAS) ./ diag(BBS)) < 1; max(max(abs(QS*A*ZS - AAS))) < 1e-12; max(max(abs(QS*B*ZS - BBS))) < 1e-12];", "x", N(&[1.0, 1.0, 0.0, 1.0, 1.0])),
    // a real form: the 2×2 block (|λ| = 1.4036) moves ahead of 0.5085 and stays real
    ("A = [3 1 0 0; 0 0 1 0; 0 -2 0 0; 1 0 0 0.5]; B = eye(4) + 0.1*diag([1 1 1], 1); [AA, BB, Q, Z] = qz(A, B, 'real'); [AAS, BBS, QS, ZS] = ordqz(AA, BB, Q, Z, 'udo'); x = [isreal(AAS); AAS(2, 1) == 0; AAS(3, 2) ~= 0; AAS(4, 3) == 0; BBS(3, 2) == 0; max(max(abs(QS*A*ZS - AAS))) < 1e-12; max(max(abs(QS*B*ZS - BBS))) < 1e-12; max(max(abs(QS*QS' - eye(4)))) < 1e-12];", "x", N(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0])),
    ("A = [3 1 0 0; 0 0 1 0; 0 -2 0 0; 1 0 0 0.5]; B = eye(4) + 0.1*diag([1 1 1], 1); [AA, BB, Q, Z] = qz(A, B, 'real'); [AAS, BBS] = ordqz(AA, BB, Q, Z, [1 2 3 3]); e = eig(AAS(1:2, 1:2), BBS(1:2, 1:2)); x = round(1e4*[abs(e); AAS(3, 3)/BBS(3, 3); AAS(4, 4)/BBS(4, 4)])/1e4;", "x", N(&[1.4036, 1.4036, 0.5085, 2.9943])),
    // ---- intlinprog ----
    ("x = intlinprog([-1; -2], [1 2], [2 1; 1 2], [4; 4], [], [], [0; 0], []);", "x", N(&[0.0, 2.0])),
    ("[x, f] = intlinprog(-[10; 13; 7; 8; 9], 1:5, [5 6 3 4 4], 12, [], [], zeros(5, 1), ones(5, 1));", "x", N(&[1.0, 0.0, 1.0, 0.0, 1.0])), // knapsack
    ("[x, x] = intlinprog(-[10; 13; 7; 8; 9], 1:5, [5 6 3 4 4], 12, [], [], zeros(5, 1), ones(5, 1));", "x", N(&[-26.0])),
    ("[x, f] = intlinprog([-3; -2; -1], 3, [1 1 1], 7, [4 2 1], 12, zeros(3, 1), [Inf; Inf; 1]); x = f;", "x", N(&[-12.0])), // MATLAB's example
    ("[x, f, x] = intlinprog([1; 1], [1 2], [-1 0; 0 -1], [-0.5; -0.5], [1 1], 1.5, [], [], [], optimoptions('intlinprog', 'Display', 'off'));", "x", N(&[-2.0])),
    ("[x, f, e, o] = intlinprog([-1; -2], [1 2], [2 1; 1 2], [4; 4], [], [], [0; 0], []); x = [e o.absolutegap];", "x", N(&[1.0, 0.0])),
    // ---- fminimax, fgoalattain (SQP: compared after rounding) ----
    ("fun = @(x) [2*x(1)^2+x(2)^2-48*x(1)-40*x(2)+304; -x(1)^2-3*x(2)^2; x(1)+3*x(2)-18; -x(1)-x(2); x(1)+x(2)-8]; x = round(1e6*fminimax(fun, [0.1; 0.1]))/1e6;", "x", N(&[4.0, 4.0])), // MATLAB's example
    ("fun = @(x) [2*x(1)^2+x(2)^2-48*x(1)-40*x(2)+304; -x(1)^2-3*x(2)^2; x(1)+3*x(2)-18; -x(1)-x(2); x(1)+x(2)-8]; [x, f, m] = fminimax(fun, [0.1; 0.1]); x = round(1e4*[f; m])/1e4;", "x", N(&[0.0, -64.0, -2.0, -8.0, 0.0, 0.0])),
    ("x = round(1e8*fminimax(@(x) [x^2; (x - 2)^2], 0))/1e8;", "x", N(&[1.0])),
    ("o = optimoptions('fminimax', 'AbsoluteMaxObjectiveCount', 2); x = round(1e6*fminimax(@(x) [x - 3; 1 - x], 0, [], [], [], [], [], [], [], o))/1e6;", "x", N(&[2.0])),
    ("x = round(1e6*fminimax(@(x) [x^2; (x - 2)^2], 0, [], [], [], [], 1.5, []))/1e6;", "x", N(&[1.5])), // a bound
    ("[x, f, x] = fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0], [0; 0], [1; 1]); x = round(1e6*x)/1e6;", "x", N(&[1.0])),
    ("x = round(1e6*fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0.5], [0; 0], [1; 2]))/1e6;", "x", N(&[0.828427, 0.0])), // x(1) = 2*sqrt(2) - 2
    ("[x, f, x] = fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0.5], [0; 0], [1; 2]); x = round(1e6*x)/1e6;", "x", N(&[0.686292])), // (2*sqrt(2) - 2)^2
    ("[x, f, x] = fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0], [2; 2], [1; 1]); x = round(1e6*x)/1e6;", "x", N(&[-1.0])), // goals overachieved
    // ---- norm without overflow or underflow (review LA-5) ----
    ("x = norm([1e200 1e200]) / 1e200;", "x", N(&[std::f64::consts::SQRT_2])),
    ("x = norm([1e-200 1e-200]) / 1e-200;", "x", N(&[std::f64::consts::SQRT_2])),
    ("x = norm([1e200; 1e200], 'fro') / 1e200;", "x", N(&[std::f64::consts::SQRT_2])),
    ("x = norm([3e300 4e300], 3) / 1e300;", "x", N(&[4.497_941_445_275_415])), // (27 + 64)^(1/3)
    ("x = norm([1 NaN]);", "x", N(&[NAN])),
    ("x = norm([Inf 1]);", "x", N(&[f64::INFINITY])),
    // ---- "omitnan" and "includenan" on reductions (review GL-4, LA-6) ----
    ("x = [sum([1 NaN 3]) sum([1 NaN 3], 'omitnan') sum([1 NaN 3], \"includenan\")];", "x", N(&[NAN, 4.0, NAN])),
    ("x = [mean([1 NaN 3], 'omitnan') median([1 NaN 3], 'omitnan') median([3 1 2 NaN])];", "x", N(&[2.0, 2.0, NAN])), // MATLAB's median keeps NaN
    ("x = [std([1 NaN 3], 'omitnan') var([1 NaN 3], 0, 'omitnan') var([1 NaN 3], 1, 'omitnan')];", "x", N(&[std::f64::consts::SQRT_2, 2.0, 1.0])),
    ("x = [max([1 NaN 3]) max([1 NaN 3], [], 'includenan') min([1 NaN 3], [], 2, 'omitnan')];", "x", N(&[3.0, NAN, 1.0])),
    ("[m, x] = max([1 NaN 3], [], 'includenan');", "x", N(&[2.0])),
    ("x = max([1 5], [NaN 2], 'includenan');", "x", N(&[NAN, 5.0])),
    ("x = sum([1 NaN; 3 4], 'omitnan');", "x", N(&[4.0, 4.0])),
    ("x = mean([1 NaN; 3 4], 2, 'omitnan');", "x", S(&[2, 1], &[1.0, 3.5])),
    ("x = sum([1 NaN; 3 4], 'all', 'omitmissing');", "x", N(&[8.0])),
    ("x = mean([NaN NaN], 'omitnan');", "x", N(&[NAN])),
    ("x = double(sum(int8([100 100]), 'omitnan'));", "x", N(&[127.0])),
    ("x = 1 / sum([]);", "x", N(&[f64::INFINITY])), // +0, not -0
    // ---- N-D complex arrays keep their shape ----
    ("w = reshape(1:8, 2, 2, 2) * 1i + 1; x = size(w);", "x", N(&[2.0, 2.0, 2.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i + 1; x = imag(w(:, :, 2));", "x", S(&[2, 2], &[5.0, 6.0, 7.0, 8.0])),
    ("w = complex(ones(2, 1, 2), reshape(1:4, 2, 1, 2)); x = imag(w + [10 20]);", "x", S(&[2, 2, 2], &[1.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 4.0])), // N-D broadcasting
    ("w = exp(1i * pi * reshape(0:3, 1, 2, 2) / 2); x = round(real(w));", "x", S(&[1, 2, 2], &[1.0, 0.0, -1.0, 0.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i; x = imag(sum(w, 3));", "x", S(&[2, 2], &[6.0, 8.0, 10.0, 12.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i; x = imag(permute(w, [3 1 2]));", "x", S(&[2, 2, 2], &[1.0, 5.0, 2.0, 6.0, 3.0, 7.0, 4.0, 8.0])),
    ("x = imag(cat(3, [1i 2], [3 4i]));", "x", S(&[1, 2, 2], &[1.0, 0.0, 0.0, 4.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i; w(:, :, 3) = 1; x = size(w);", "x", N(&[2.0, 2.0, 3.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i; x = imag(squeeze(w(1, 2, :)));", "x", S(&[2, 1], &[3.0, 7.0])),
    ("w = reshape(1:8, 2, 2, 2) * 1i; x = abs(flip(w, 3));", "x", S(&[2, 2, 2], &[5.0, 6.0, 7.0, 8.0, 1.0, 2.0, 3.0, 4.0])),
    // ---- everyday 1b functions (round 4); values from MATLAB's documentation or by hand ----
    ("x = range([4 1 7]);", "x", N(&[6.0])),
    ("[s, l] = bounds([4 NaN 1 7]); x = [s l];", "x", N(&[1.0, 7.0])),
    ("x = [mad([1 2 3 4 100], 1) mad([1 2 3 4])];", "x", N(&[1.0, 1.0])),
    ("x = rescale([2 4 6], -1, 1);", "x", N(&[-1.0, 0.0, 1.0])),
    ("x = normalize([1 2 3]);", "x", N(&[-1.0, 0.0, 1.0])),
    ("x = normalize([1 2; 3 6], 'range');", "x", S(&[2, 2], &[0.0, 1.0, 0.0, 1.0])),
    ("x = normalize([3 4], 'norm');", "x", N(&[0.6, 0.8])),
    ("x = normalize([1 2 3], 'center', 'median');", "x", N(&[-1.0, 0.0, 1.0])),
    ("x = vecnorm([3 1; 4 1]);", "x", N(&[5.0, std::f64::consts::SQRT_2])),
    ("x = vecnorm([1 2; 3 4], 1, 2);", "x", S(&[2, 1], &[3.0, 7.0])),
    ("[b, i] = maxk([3 9 1 7], 2); x = [b i];", "x", N(&[9.0, 7.0, 2.0, 4.0])),
    ("x = mink([3 NaN 1 7]', 3);", "x", S(&[3, 1], &[1.0, 3.0, 7.0])),
    ("x = maxk([1 5; 4 2; 3 9], 2);", "x", S(&[2, 2], &[4.0, 3.0, 9.0, 5.0])),
    ("x = [issorted([1 2 2 5]) issorted([3 2 1], 'descend') issorted([1 2; 0 3]) issorted([1 2; 1 3; 2 0], 'rows')];", "x", B(&[1.0, 1.0, 0.0, 1.0])),
    ("x = perms([1 2 3]);", "x", S(&[6, 3], &[3.0, 3.0, 2.0, 2.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0, 3.0, 2.0, 1.0, 2.0, 1.0, 3.0, 2.0, 3.0])),
    ("x = ismissing([1 NaN 3]);", "x", B(&[0.0, 1.0, 0.0])),
    ("[r, tf] = rmmissing([1 2; NaN 3; 4 5]); x = [r(:); tf(:)];", "x", N(&[1.0, 4.0, 2.0, 5.0, 0.0, 1.0, 0.0])),
    ("x = fillmissing([NaN 1 NaN NaN 4 NaN], 'linear');", "x", N(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0])),
    ("x = fillmissing([NaN 1 NaN 4 NaN], 'previous');", "x", N(&[NAN, 1.0, 1.0, 4.0, 4.0])),
    ("x = fillmissing([1 NaN; NaN 2], 'constant', [7 8]);", "x", S(&[2, 2], &[1.0, 7.0, 8.0, 2.0])),
    ("x = islocalmax([1 3 2 5 4]);", "x", B(&[0.0, 1.0, 0.0, 1.0, 0.0])),
    ("x = islocalmax([1 2 2 2 1]);", "x", B(&[0.0, 0.0, 1.0, 0.0, 0.0])), // a flat top counts at its middle
    ("x = islocalmin([3 1 2 0 4]);", "x", B(&[0.0, 1.0, 0.0, 1.0, 0.0])),
    ("x = detrend([1 2 4]);", "x", N(&[1.0 / 6.0, -1.0 / 3.0, 1.0 / 6.0])),
    ("x = detrend([1 2 4], 0);", "x", N(&[-4.0 / 3.0, -1.0 / 3.0, 5.0 / 3.0])),
    ("x = max(abs(detrend((1:5)'.^2, 2)));", "x", N(&[0.0])),
    ("x = discretize([1 2.5 4 5 -1], [0 2 4]);", "x", N(&[1.0, 2.0, 2.0, NAN, NAN])),
    ("x = discretize([0.5 3], [0 2 4], [10 20]);", "x", N(&[10.0, 20.0])),
    ("x = pdist([0 0; 3 4; 6 8]);", "x", N(&[5.0, 10.0, 5.0])),
    ("x = squareform([5 10 5]);", "x", S(&[3, 3], &[0.0, 5.0, 10.0, 5.0, 0.0, 5.0, 10.0, 5.0, 0.0])),
    ("x = squareform(squareform([1 2 3 4 5 6]));", "x", N(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])),
    ("x = pdist([1 0; 0 1; 1 1], 'cityblock');", "x", N(&[2.0, 1.0, 1.0])),
    ("x = pdist2([0 0], [3 4; 6 8]);", "x", N(&[5.0, 10.0])),
    ("x = pagemtimes(reshape(1:8, 2, 2, 2), [1; 1]);", "x", S(&[2, 1, 2], &[4.0, 6.0, 12.0, 14.0])),
    ("x = size(pagemtimes(ones(2, 3, 4), ones(3, 5)));", "x", N(&[2.0, 5.0, 4.0])),
    ("x = pagetranspose(reshape(1:12, 2, 3, 2));", "x", S(&[3, 2, 2], &[1.0, 3.0, 5.0, 2.0, 4.0, 6.0, 7.0, 9.0, 11.0, 8.0, 10.0, 12.0])),
    ("x = [cbrt(-27) sinc(0) sinc(0.5)];", "x", N(&[-3.0, 1.0, 2.0 / std::f64::consts::PI])),
    ("x = polyvalm([1 0 -1], [1 2; 0 3]);", "x", S(&[2, 2], &[0.0, 0.0, 8.0, 8.0])),
    ("x = kruskalwallis([1 2 3 4 5 6], [1 1 2 2 3 3], 'off');", "x", N(&[0.10170139230422684])), // exp(-16/7)
    ("[p, t] = kruskalwallis([1 2 3; 2 4 6; 3 5 9], [], 'off'); x = [t{2, 2} t{2, 5}];", "x", N(&[30.5, 30.5 / (59.0 / 8.0)])),
    ("x = imag(evalfr(tf(1, [1 1]), 1i));", "x", N(&[-0.5])),
    ("H = freqresp([tf(1, [1 1]) tf(2, [1 2])], [0 1]); x = [size(H) real(H(1, 2, 2)) imag(H(1, 2, 2))];", "x", N(&[1.0, 2.0, 2.0, 0.8, -0.4])),
    // ---- round 5: peaks, smoothing, outliers, 2-D counts, clusters, components, scattered data, comparisons ----
    ("[p, l, w, r] = findpeaks([1 3 2 5 4]); x = [p l w r];", "x", N(&[3.0, 5.0, 2.0, 4.0, 0.75, 2.0 / 3.0, 1.0, 1.0])),
    ("[p, l] = findpeaks([0 2 0 1 0 3 0 1 0], 'MinPeakDistance', 2); x = [p l];", "x", N(&[2.0, 3.0, 2.0, 6.0])),
    ("[p, l] = findpeaks([0 1 1 0 2 0]', 'SortStr', 'descend'); x = [p l];", "x", S(&[2, 2], &[2.0, 1.0, 5.0, 2.0])),
    ("[p, l, w, r] = findpeaks([0 4 1 3 0 5 2], 'MinPeakProminence', 2.5); x = [l r w(1)];", "x", N(&[2.0, 6.0, 4.0, 3.0, 7.0 / 6.0])),
    ("[p, l] = findpeaks([0 4 1 3 0 5 2], 'MinPeakHeight', 3.5, 'NPeaks', 1); x = [p l];", "x", N(&[4.0, 2.0])),
    ("[p, l] = findpeaks([0 2 0 1.5 0], 'Threshold', 1.6); x = [p l];", "x", N(&[2.0, 2.0])),
    ("[p, l] = findpeaks([0 1 0 1 0], [0 10 20 30 40]); x = l;", "x", N(&[10.0, 30.0])),
    ("x = smoothdata([1 5 3], 'movmean', 3);", "x", N(&[3.0, 3.0, 4.0])),
    ("x = smoothdata([1 5 NaN 3 9], 'movmedian', 3);", "x", N(&[3.0, 3.0, 4.0, 6.0, 6.0])),
    ("x = smoothdata([1 5 NaN 3 9], 'movmean', 3, 'includenan');", "x", N(&[3.0, NAN, NAN, NAN, 6.0])),
    ("x = smoothdata([1 2; 3 4; 5 9], 'movmean', 3);", "x", S(&[3, 2], &[2.0, 3.0, 4.0, 3.0, 5.0, 6.5])),
    ("x = smoothdata([1 2 3 4 5], 'sgolay', 5);", "x", N(&[1.0, 2.0, 3.0, 4.0, 5.0])),
    ("x = smoothdata([1 4 9 16 25 36], 'loess', 5);", "x", N(&[1.0, 4.0, 9.0, 16.0, 25.0, 36.0])),
    // the default window removes a quarter of the energy: for a cosine at f = 0.1 the 4-point
    // mean keeps (sin(0.4π) / (4 sin(0.1π)))² = 0.59 of it, the 3-point mean 0.76
    ("[~, x] = smoothdata(cos(2*pi*(0:99)/10));", "x", N(&[4.0])),
    ("[~, x] = smoothdata(cos(2*pi*(0:99)/10), 'SmoothingFactor', 0);", "x", N(&[1.0])),
    ("[~, x] = smoothdata([1 2 3], 'movmean', [1 0]);", "x", N(&[1.0, 0.0])),
    // isoutlier and filloutliers with SamplePoints: moving windows in their units, fills at t
    ("y = [1 2 1.5 9 2 1 2.2 1.8 -6 2 1]; x = isequal(isoutlier(y, 'movmedian', 4), isoutlier(y, 'movmedian', 40, 'SamplePoints', 10:10:110));", "x", N(&[1.0])),
    ("y = [1 2 1.5 9 2 1 2.2 1.8 -6 2 1]; t = [0 1 2 3 3.5 4 8 9 10 11 12]; x = round(filloutliers(y, 'linear', 'SamplePoints', t) * 1e4) / 1e4;", "x", N(&[1.0, 2.0, 1.5, 1.8333, 2.0, 1.0, 2.2, 1.8, 1.9, 2.0, 1.0])),
    ("y = [1 2 1.5 9 2 1 2.2 1.8 -6 2 1]; t = [0 1 2 3 3.5 4 8 9 10 11 12]; [x, ~, l] = filloutliers(y, 'nearest', 'movmedian', [2 1], 'SamplePoints', t); x = [x round(l(1) * 1e4) / 1e4];", "x", N(&[1.0, 2.0, 1.5, 2.0, 2.0, 1.0, 2.2, 1.8, 2.0, 2.0, 1.0, -0.7239])),
    // SamplePoints: the window [t - k/2, t + k/2) in their units; equal steps give the plain windows
    ("x = smoothdata([1 5 3 4 2 6 8 7], 'movmean', 2, 'SamplePoints', [0 1 1.5 4 5 5.2 9 10]);", "x", N(&[1.0, 3.0, 4.0, 4.0, 4.0, 4.0, 8.0, 7.5])),
    ("y = [1 5 3 4 2 6 8 7]; x = max(abs(smoothdata(y, 'loess', 4) - smoothdata(y, 'loess', 8, 'SamplePoints', 2:2:16)));", "x", N(&[0.0])),
    ("[~, x] = smoothdata([1 5 3 4 2 6 8 7], 'SamplePoints', 2:2:16);", "x", N(&[4.0])),
    ("x = smoothdata([1 4 9 16 25], 'sgolay', 5, 'Degree', 1);", "x", N(&[2.0 / 3.0, 5.0, 11.0, 17.0, 74.0 / 3.0])),
    ("[tf, l, u, c] = isoutlier([1 2 3 2 50]); x = [tf l u c];", "x", N(&[0.0, 0.0, 0.0, 0.0, 1.0, 2.0 - 3.0 * 1.482602218505602, 2.0 + 3.0 * 1.482602218505602, 2.0])),
    ("x = isoutlier([1 2 3 2 50], 'quartiles');", "x", B(&[0.0, 0.0, 0.0, 0.0, 1.0])),
    ("x = isoutlier([1 2 3 2 9], 'mean', 'ThresholdFactor', 1.5);", "x", B(&[0.0, 0.0, 0.0, 0.0, 1.0])),
    ("x = isoutlier([1 2 3 2 50 2 3 1], 'grubbs');", "x", B(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0])),
    ("x = isoutlier([1 2 3 4 50 6 7 8 9], 'movmedian', 5);", "x", B(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0])),
    // a window with no spread (MAD 0) marks any other value, as in MATLAB
    ("x = isoutlier([1 2 3 2 3], 'movmedian', 3);", "x", B(&[0.0, 0.0, 1.0, 1.0, 0.0])),
    ("x = filloutliers([1 2 3 2 50], 'linear');", "x", N(&[1.0, 2.0, 3.0, 2.0, 1.0])),
    ("x = filloutliers([1 2 3 2 50], 'center');", "x", N(&[1.0, 2.0, 3.0, 2.0, 2.0])),
    ("x = filloutliers([1 2 3 2 50], 'previous');", "x", N(&[1.0, 2.0, 3.0, 2.0, 2.0])),
    ("x = filloutliers([1 2 3 2 50], 0);", "x", N(&[1.0, 2.0, 3.0, 2.0, 0.0])),
    ("x = histcounts2([1 2 2], [1 1 2], [0 1.5 3], [0 1.5 3]);", "x", S(&[2, 2], &[1.0, 1.0, 0.0, 1.0])),
    ("[n, ex, ey, bx, by] = histcounts2([1 2 3 4 9], [1 1 4 4 1], [0 2 4], [0 2 4]); x = [bx by];", "x", N(&[1.0, 2.0, 2.0, 2.0, 0.0, 1.0, 1.0, 2.0, 2.0, 0.0])),
    ("[idx, c, s] = kmeans([0; 0.1; 10; 10.2], 2, 'Start', [0; 10]); x = [idx' c' s'];", "x", N(&[1.0, 1.0, 2.0, 2.0, 0.05, 10.1, 0.005, 0.02])),
    ("[idx, c] = kmeans([0 0; 0 1; 5 5; 6 5; 5 6], 2, 'Distance', 'cityblock', 'Start', [0 0; 5 5]); x = [idx' c(:)'];", "x", N(&[1.0, 1.0, 2.0, 2.0, 2.0, 0.0, 5.0, 0.5, 5.0])),
    ("[c, s, l, t, e, mu] = pca([1 0; -1 0; 0 2; 0 -2]); x = [c(:)' l' e' mu];", "x", N(&[0.0, 1.0, 1.0, 0.0, 8.0 / 3.0, 2.0 / 3.0, 80.0, 20.0, 0.0, 0.0])),
    ("[c, s, l, t] = pca([1 2; 2 4; 3 6.5; 4 7]); x = [sum(t) norm(s * c' - ([1 2; 2 4; 3 6.5; 4 7] - [2.5 4.875]))];", "x", N(&[6.0, 0.0])),
    ("c = pca([1 2 3; 2 1 0]); x = size(c);", "x", N(&[3.0, 1.0])),
    ("c = pca([1 2; 2 1; 3 5], 'NumComponents', 1); x = size(c);", "x", N(&[2.0, 1.0])),
    ("x = mvnpdf([0 0; 1 2], [1 1], [2 0.5; 0.5 1]);", "x", S(&[2, 1], &[0.06794114034470021, 0.06794114034470021])),
    ("x = mvnpdf([0 0]);", "x", N(&[1.0 / (2.0 * std::f64::consts::PI)])),
    ("x = mvnpdf([1; 2], 0, 4);", "x", S(&[2, 1], &[0.17603266338214976, 0.12098536225957168])),
    ("x = griddata([0 1 0.1 0.9 0.5], [0 0.1 1 0.9 0.4], [0 1.1 1.01 1.71 0.65], [0.5 0.6 3], [0.4 0.5 3]);", "x", N(&[0.65, 0.65 + 0.45 / 37.0 + 8.0 * 1.06 / 37.0, NAN])),
    ("x = griddata([0 1 0 1], [0 0 1 1], [0 1 1 2], 0.5, 0.25);", "x", N(&[0.75])),
    ("x = griddata([0 1 0 1], [0 0 1 1], [1 2 3 4], [0.2 5], [0.1 5], 'nearest');", "x", N(&[1.0, NAN])), // NaN outside the hull, as MATLAB's griddata
    ("x = griddata([0 1 0 1 0.5], [0 0 1 1 0.5], [0 1 1 2 1], [0 0.5], [1 0.5], 'v4');", "x", N(&[1.0, 1.0])),
    ("[p, t, st] = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off'); c = multcompare(st, 'CriticalValueType', 'lsd'); x = c(1, :);", "x", N(&[1.0, 2.0, -1.0 - 2.446911851144979 * 0.816496580927726, -1.0, -1.0 + 2.446911851144979 * 0.816496580927726, 0.2665697033800691])),
    ("[p, t, st] = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off'); c = multcompare(st); x = round(c(2, 3:5) * 1e4) / 1e4;", "x", N(&[-4.5052, -2.0, 0.5052])),
    ("[p, t, st] = anova1([1 2 3; 2 3 4; 3 4 5], [], 'off'); [c, m, h, g] = multcompare(st); x = [m(:)' numel(g)];", "x", N(&[2.0, 3.0, 4.0, 0.5773502691896258, 0.5773502691896258, 0.5773502691896258, 3.0])),
    // round 6: scattered data (values checked against SciPy's CloughTocher2DInterpolator and by hand)
    ("x = sortrows(sort(delaunay([0 1 0 1 0.4], [0 0 1 1 0.6]), 2));", "x", S(&[4, 3], &[1.0, 1.0, 2.0, 3.0, 2.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0, 5.0])),
    ("x = size(delaunay([0 1 0 1 0 1]', [0 0 1 1 0 0]'));", "x", N(&[2.0, 3.0])),
    ("x = delaunay([0 1 2], [0 1 2]);", "x", S(&[0, 3], &[])),
    ("x0 = [0 1 0 1 0.3 0.7 0.45 0.2 0.85]; y0 = [0 0 1 1 0.4 0.2 0.75 0.9 0.6]; x = griddata(x0, y0, sin(3*x0) + y0.^2, [0.5 0.1 5], [0.5 0.8 5], 'cubic');", "x", N(&[1.1352658336400807, 1.0769578809010314, NAN])),
    ("x0 = [0 1 0 1 0.3 0.7]; y0 = [0 0 1 1 0.4 0.2]; x = griddata(x0, y0, 2 + 3*x0 - y0, [0.5 0.2], [0.5 0.7], 'natural');", "x", N(&[3.0, 1.9])),
    ("x = griddata([0 1 0 1], [0 0 1 1], [1 2 3 4], 0.5, 0.5, 'natural');", "x", N(&[2.5])),
    // 3-D natural neighbours: by symmetry the centre of a cube takes the mean of its corners;
    // Sibson's coordinates reproduce affine functions
    ("[x0, y0, z0] = ndgrid([0 1]); x = griddata(x0(:), y0(:), z0(:), (1:8)', 0.5, 0.5, 0.5, 'natural');", "x", N(&[4.5])),
    ("rng(2); P = rand(50, 3); F = scatteredInterpolant(P, P*[2; -1; 3] + 1, 'natural'); q = [0.5 0.5 0.5; 0.4 0.55 0.6]; x = round((F(q) - (q*[2; -1; 3] + 1))' * 1e9);", "x", N(&[0.0, 0.0])),
    ("F = scatteredInterpolant([0 1 0 1 0.4]', [0 0 1 1 0.6]', [0 1 1 2 1.2]'); x = F([0.5 2], [0.5 0.5]);", "x", N(&[7.0 / 6.0, 13.0 / 6.0])),
    ("F = scatteredInterpolant([0 1 0 1 0.4]', [0 0 1 1 0.6]', [0 1 1 2 1.2]', 'linear', 'none'); x = F(2, 0.5);", "x", N(&[NAN])),
    ("F = scatteredInterpolant([0 0; 1 0; 0 1; 1 1], [1 2 3 4]', 'nearest'); x = F([0.1 0.2; 5 5]);", "x", S(&[2, 1], &[1.0, 4.0])),
    ("F = scatteredInterpolant([0 1 0 1]', [0 0 1 1]', [1 2 3 4]'); F.Values = [2 4 6 8]'; x = [F(0.5, 0.5) size(F.Points)];", "x", N(&[5.0, 4.0, 2.0])),
    ("F = scatteredInterpolant([0 1 0 1]', [0 0 1 1]', [0 1 1 2]'); x = F({[0 0.5], [0 1]});", "x", S(&[2, 2], &[0.0, 0.5, 1.0, 1.5])),
    // round 6: distribution objects (checked against SciPy)
    ("pd = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Normal'); ci = paramci(pd); x = [pd.mu ci(1, 1) ci(1, 2)];", "x", N(&[16.3 / 7.0, 1.1325556460001651, 0.8333332206734241])),
    ("pd = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Gamma'); x = [pd.ParameterValues negloglik(pd)];", "x", N(&[3.7561685698282457, 0.6199326215750494, 10.553768602907962])),
    ("g = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Gamma'); x = [mean(g) median(g) std(g) iqr(g) icdf(g, 0.3)];", "x", N(&[2.3285714285714283, 2.125507776906385, 1.2014813316231938, 1.5414972994842857, 1.5834879582553236])),
    ("b = fitdist([0.2 0.35 0.5 0.62 0.41 0.15]', 'Beta'); x = b.ParameterValues;", "x", N(&[3.049783973734349, 5.177480304997107])),
    ("x = [pdf('Normal', 0, 0, 1) cdf('Exponential', 1, 2) icdf('Normal', 0.975, 0, 1)];", "x", N(&[0.3989422804014327, 0.3934693402873666, 1.959963984540054])),
    ("p = makedist('Poisson', 'lambda', 3); x = [pdf(p, 2) cdf(p, 2) icdf(p, 0.5) var(p)];", "x", N(&[0.22404180765538775, 0.4231900811268435, 3.0, 3.0])),
    ("pd = makedist('Normal', 'mu', 2, 'sigma', 0.5); pd.mu = 3; x = [pd.ParameterValues mean(pd) std(pd)];", "x", N(&[3.0, 0.5, 3.0, 0.5])),
    ("pd = fitdist([3 5 4 6]', 'Binomial', 'NTrials', 10); x = pd.ParameterValues;", "x", N(&[10.0, 0.45])),
    ("pd = fitdist([1 2 3 4]', 'Exponential'); x = [pd.mu pd.ParameterCovariance];", "x", N(&[2.5, 6.25 / 4.0])),
    ("rng(3); pd = makedist('Weibull', 'A', 2, 'B', 3); x = size(random(pd, 2, 4));", "x", N(&[2.0, 4.0])),
    // round 6: rank-deficient fitlm, multcompare after kruskalwallis, resample, gesd, rlowess
    ("X = [1 2 3 4 5 6; 2 4 6 8 10 12; 1 0 1 0 1 1]'; m = fitlm(X, [1.1 2.3 2.9 4.2 5.1 5.8]'); x = [m.Coefficients.Estimate' m.DFE m.NumEstimatedCoefficients];", "x", N(&[0.36194029850746245, 0.0, 0.48134328358209, -0.2470149253731333, 3.0, 3.0])),
    ("X = [1 2 3 4 5 6; 2 4 6 8 10 12; 1 0 1 0 1 1]'; m = fitlm(X, [1.1 2.3 2.9 4.2 5.1 5.8]'); x = [m.Coefficients.SE(2) isnan(m.Coefficients.pValue(2))];", "x", N(&[0.0, 1.0])),
    ("[~, ~, st] = kruskalwallis(1:9, [1 1 1 2 2 2 3 3 3], 'off'); c = multcompare(st); x = c(2, :);", "x", N(&[1.0, 3.0, -11.24067383004824, -6.0, -0.7593261699518, 0.019945177821606097])),
    ("x0 = sin(0.3*(1:20)) + 0.1*(1:20); y = resample(x0, 3, 2); x = [numel(y) y([1 2 7 30])];", "x", N(&[30.0, 0.39575996055060, 0.65967319122340, 1.49840272846185, 1.22532619314734])),
    ("x = isoutlier([2 3 2.5 2.8 30 2.9 3.1 -20 2.7 2.6 2.4 3.0], 'gesd');", "x", B(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0])),
    ("x = round(smoothdata([1 2 3 50 5 6 7 8 9 10], 'rlowess', 5) * 1e9) / 1e9;", "x", N(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0])),
    // the numeric gradient (MATLAB's documented differences; the symbolic one stays for sym input)
    ("x = gradient([1 4 9 16]);", "x", N(&[3.0, 4.0, 6.0, 7.0])),
    ("x = gradient([1 4 9 16]', 2);", "x", S(&[4, 1], &[1.5, 2.0, 3.0, 3.5])),
    ("x = gradient([1 4 9 16], [0 1 3 4]);", "x", N(&[3.0, 8.0 / 3.0, 4.0, 7.0])),
    ("[x, y] = gradient(magic(3));", "x", S(&[3, 3], &[-7.0, 2.0, 5.0, -1.0, 2.0, -1.0, 5.0, 2.0, -7.0])),
    ("[x, y] = gradient(magic(3));", "y", S(&[3, 3], &[-5.0, -2.0, 1.0, 4.0, 4.0, 4.0, 1.0, -2.0, -5.0])),
    ("[x, y] = gradient([1 2 4; 3 5 9], 2, [0; 4]);", "x", S(&[2, 3], &[0.5, 1.0, 0.75, 1.5, 1.0, 2.0])),
    ("[x, y] = gradient([1 2 4; 3 5 9], 2, [0; 4]);", "y", S(&[2, 3], &[0.5, 0.5, 0.75, 0.75, 1.25, 1.25])),
    ("A = cat(3, [1 2; 3 4], [5 7; 9 11]); [p, q, x] = gradient(A);", "x", S(&[2, 2, 2], &[4.0, 6.0, 5.0, 7.0, 4.0, 6.0, 5.0, 7.0])),
    ("A = cat(3, [1 2; 3 4], [5 7; 9 11]); [x, q, r] = gradient(A, 1, 1, [0 2]);", "x", S(&[2, 2, 2], &[1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0])),
    ("x = gradient(5);", "x", N(&[0.0])),
    ("v = -2:0.5:2; [X, Y] = meshgrid(v); Z = X .* exp(-X.^2 - Y.^2); [px, py] = gradient(Z, 0.5); x = [px(3, 4) py(3, 4)];", "x", N(&[0.1353352832366127, -0.2622228305443673])),
    // the older fit functions (values from SciPy with MATLAB's interval formulas)
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [m, s, mc, sc] = normfit(x); x = [m s mc' sc'];", "x", N(&[2.328571428571428, 1.29320568835006, 1.13255564600017, 3.524587211142687, 0.8333332206734241, 2.847724423223744])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [m, c] = expfit(x); x = [m c'];", "x", N(&[2.328571428571428, 1.248136025378481, 5.79171901478644])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [p, c] = gamfit(x); x = [p c(:)'];", "x", N(&[3.7561685698282425, 0.6199326215750499, 1.375482910261991, 10.257344689421265, 0.2116124979522701, 1.816133068754748])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [p, c] = wblfit(x); x = [p c(:)'];", "x", N(&[2.6401338179271274, 2.0789400906588416, 1.8110106641433799, 3.8488489960711925, 1.1781154068432507, 3.6685641113287275])),
    ("[p, c] = betafit([0.2 0.35 0.5 0.62 0.41 0.15]); x = [p c(:)'];", "x", N(&[3.0497839736531662, 5.177480305428579, 1.0334084458426205, 9.00048990635808, 1.690653351072711, 15.85558760232685])),
    ("[l, c] = poissfit([2 3 1 4 0 2]); x = [l c'];", "x", N(&[2.0, 1.033429184787036, 3.4935975080294903])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [p, c] = raylfit(x); x = [p c'];", "x", N(&[1.8514473103108129, 1.355493796084783, 2.9199157244729825])),
    ("p = binofit([7; 0], 20); q = binofit(3, [10 20 30]); x = [size(p) size(q) q];", "x", N(&[2.0, 1.0, 1.0, 3.0, 0.3, 0.15, 0.1])),
    ("[p, c] = binofit([7 0 20], 20); x = [p c(:)'];", "x", N(&[0.35, 0.0, 1.0, 0.15390920478454118, 0.0, 0.8315665290169146, 0.5921885345328282, 0.16843347098308528, 1.0])),
    // censored fits with frequencies: SciPy's optimizer on the same likelihood (to 7 digits, 6 for the
    // Weibull fit, where Numera solves the likelihood equation and SciPy stops earlier);
    // the exponential and Rayleigh fits are closed forms: sum(f.*x)/r and sqrt(sum(f.*x.^2)/(2r))
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; [m, s] = normfit(x, 0.05, c, f); x = round([m s] * 1e7) / 1e7;", "x", N(&[4.3788825, 2.0328853])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; p = lognfit(x, 0.05, c, f); x = round(p * 1e7) / 1e7;", "x", N(&[1.4049544, 0.5049105])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; p = wblfit(x, 0.05, c, f); x = round(p * 1e6) / 1e6;", "x", N(&[5.069303, 2.156358])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; p = gamfit(x, 0.05, c, f); x = round(p * 1e7) / 1e7;", "x", N(&[4.4154404, 1.0232192])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; [p, ci] = expfit(x, 0.05, c, f); x = [p ci'];", "x", N(&[5.38, 3.148997303538253, 11.2191114024585])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; x = raylfit(x, 0.05, c, f);", "x", N(&[3.5814801409473147])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; pd = fitdist(x', 'Weibull', 'Censoring', c', 'Frequency', f'); x = round([pd.A pd.B] * 1e6) / 1e6;", "x", N(&[5.069303, 2.156358])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; f = [1 2 1 1 1 1 3 1 1 1]; p = mle(x, 'Distribution', 'Normal', 'Censoring', c, 'Frequency', f); x = round(p * 1e7) / 1e7;", "x", N(&[4.3788825, 2.0328853])),
    // left censoring (-1) in mle, and intervals [lower upper] as an n×2 matrix: SciPy's
    // optimizer on the same likelihoods, to 6 digits
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 -1 0 1 0 1 0 -1 1 0]; x = round(mle(x, 'Censoring', c) * 1e6) / 1e6;", "x", N(&[4.404537, 3.196257])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 -1 0 1 0 1 0 -1 1 0]; x = round(mle(x, 'Distribution', 'Weibull', 'Censoring', c) * 1e6) / 1e6;", "x", N(&[5.426233, 1.388929])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 -1 0 1 0 1 0 -1 1 0]; x = round(mle(x, 'Distribution', 'Exponential', 'Censoring', c) * 1e6) / 1e6;", "x", N(&[5.601848])),
    ("I = [1 2.5; 2 2; -Inf 1.5; 3 Inf; 4.5 6; 0.5 3; 6 Inf]; x = round(mle(I) * 1e6) / 1e6;", "x", N(&[3.340063, 2.592682])),
    ("I = [1 2.5; 2 2; -Inf 1.5; 3 Inf; 4.5 6; 0.5 3; 6 Inf]; x = round(mle(I, 'Distribution', 'Weibull') * 1e6) / 1e6;", "x", N(&[4.00936, 1.273634])),
    ("I = [1 2.5; 2 2; -Inf 1.5; 3 Inf; 4.5 6; 0.5 3; 6 Inf]; x = round(mle(I, 'Distribution', 'Exponential') * 1e6) / 1e6;", "x", N(&[4.046684])),
    // ksdensity: sums of normal kernels (the bandwidth by Silverman's rule with MAD/0.6745)
    ("x = ksdensity([1 2 2 3], 2, 'Bandwidth', 1);", "x", N(&[0.320456502460288])),
    // Logistic, Nakagami, Rician and tLocationScale fits (SciPy; Nakagami's omega is mean(x.^2))
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6 3.3 5.1]; pd = fitdist(x, 'Logistic'); x = round(pd.ParameterValues * 1e8) / 1e8;", "x", N(&[4.15559248, 0.99565507])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6 3.3 5.1]; pd = fitdist(x, 'Nakagami'); x = round([pd.ParameterValues -negloglik(pd)] * 1e5) / 1e5;", "x", N(&[1.7033, 20.955, -22.99021])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6 3.3 5.1]; pd = fitdist(x, 'Rician'); x = round([pd.ParameterValues -negloglik(pd)] * 1e4) / 1e4;", "x", N(&[3.7337, 1.8728, -23.2028])),
    ("x = [0.3 -1.2 0.8 4.9 -0.4 0.1 -6.2 1.1 0.6 -0.9 0.2 2.4]; pd = fitdist(x, 'tLocationScale'); x = round(pd.ParameterValues * 1e7) / 1e7;", "x", N(&[0.2777742, 0.8155855, 1.2417713])),
    ("x = [pdf('Logistic', 1, 0, 2) cdf('Nakagami', 1.5, 2, 3) icdf('Rician', 0.9, 2, 1)]; x = round(x * 1e12) / 1e12;", "x", N(&[0.117501856101, 0.442174599629, 3.473382265595])),
    ("pd = makedist('Rician', 's', 3, 'sigma', 1); x = round([mean(pd) var(pd)] * 1e10) / 1e10;", "x", N(&[3.1725772879, 0.9347533523])),
    ("pd = fitdist([2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6], 'Logistic', 'Censoring', [0 0 0 1 0 1 0 0 1 0]); x = round(pd.ParameterValues * 1e7) / 1e7;", "x", N(&[4.4239711, 1.4736249])),
    // censored: Kaplan–Meier weights (SciPy's stats.ecdf with CensoredData)
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6 3.4]; c = [0 1 0 1 0 0 1 0 0 1 0]; w = [1 1 2 1 1 1 1 1 3 1 1]; x = round(ksdensity(x, [3 5 8], 'Censoring', c, 'Weights', w, 'Bandwidth', 0.8, 'Function', 'cdf') * 1e8) / 1e8;", "x", N(&[0.26847741, 0.43460978, 0.88087428])),
    ("x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6]; c = [0 0 0 1 0 1 0 0 1 0]; x = round(ksdensity(x, [3 5 8], 'Censoring', c, 'Bandwidth', 1, 'Function', 'survivor') * 1e8) / 1e8;", "x", N(&[0.70030936, 0.37631517, 0.30004321])),
    ("x = [4.2 5.1 3.9 6.3 5.5 4.8 5.0 7.1 4.4 5.9]; [f, xi, bw] = ksdensity(x); x = round([numel(f) xi(1) bw] * 1e12) / 1e12;", "x", N(&[100.0, 1.670598384869, 0.74313387171])),
    ("x = [4.2 5.1 3.9 6.3 5.5 4.8 5.0 7.1 4.4 5.9]; x = ksdensity(x, [5 6], 'Function', 'cdf');", "x", N(&[0.4538521136082262, 0.7434572775761861])),
    ("x = [4.2 5.1 3.9 6.3 5.5 4.8 5.0 7.1 4.4 5.9]; x = ksdensity(x, 5, 'Weights', [1 1 1 1 1 1 1 1 1 3]);", "x", N(&[0.31517332210676113])),
    // frequencies alone repeat the values
    ("[m, s] = normfit([1 2 4], 0.05, [], [2 1 3]); [m2, s2] = normfit([1 1 2 4 4 4]); x = [m - m2, s - s2];", "x", N(&[0.0, 0.0])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; [p, c] = lognfit(x); [m, s] = normfit(log(x)); x = [p - [m s]];", "x", N(&[0.0, 0.0])),
    ("x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2]; p = mle(x); q = mle(x, 'Distribution', 'Gamma'); x = [p q];", "x", N(&[2.328571428571428, 1.1972758194146835, 3.7561685698282425, 0.6199326215750499])),
    ("[m, s] = normfit([1 2; 3 5; 4 9]); x = [m s];", "x", N(&[8.0 / 3.0, 16.0 / 3.0, 1.5275252316519468, 3.5118845842842465])),
    // medfilt1, sgolay, sgolayfilt (SciPy's medfilt and savgol_filter in mode "interp")
    ("x = medfilt1([2 5 3 8 7 4 9 1 6 3 5 2]);", "x", N(&[2.0, 3.0, 5.0, 7.0, 7.0, 7.0, 4.0, 6.0, 3.0, 5.0, 3.0, 2.0])),
    ("x = medfilt1([2 5 3 8 7 4 9 1 6 3 5 2], 5);", "x", N(&[2.0, 3.0, 5.0, 5.0, 7.0, 7.0, 6.0, 4.0, 5.0, 3.0, 3.0, 2.0])),
    ("x = medfilt1([2 5 3 8 7 4 9 1 6 3 5 2], 4);", "x", N(&[1.0, 2.5, 4.0, 6.0, 5.5, 7.5, 5.5, 5.0, 4.5, 4.0, 4.0, 2.5])),
    ("x = medfilt1([2 5 3 8 7 4 9 1 6 3 5 2], 5, 'truncate');", "x", N(&[3.0, 4.0, 5.0, 5.0, 7.0, 7.0, 6.0, 4.0, 5.0, 3.0, 4.0, 3.0])),
    ("x = [medfilt1([1 NaN 3 4 2], 3, 'omitnan') medfilt1([1 NaN 3 4 2])];", "x", N(&[0.5, 2.0, 3.5, 3.0, 2.0, f64::NAN, f64::NAN, f64::NAN, 3.0, 2.0])),
    ("x = medfilt1([1 9 2; 3 8 4; 5 1 6; 7 2 8], 3, [], 2);", "x", N(&[1.0, 3.0, 1.0, 2.0, 2.0, 4.0, 5.0, 7.0, 2.0, 4.0, 1.0, 2.0])),
    ("x = sgolayfilt([2 5 3 8 7 4 9 1 6 3 5 2], 2, 5);", "x", N(&[2.257142857142857, 3.771428571428571, 5.142857142857143, 6.542857142857143, 6.485714285714286, 6.657142857142857, 4.971428571428571, 5.028571428571428, 3.085714285714285, 4.971428571428572, 4.285714285714286, 2.028571428571429])),
    ("x = sgolayfilt([2 5 3 8 7 4 9 1 6 3 5 2]', 3, 7)';", "x", N(&[1.880952380952384, 4.452380952380952, 5.523809523809524, 5.761904761904762, 6.904761904761904, 6.333333333333333, 5.238095238095238, 4.476190476190475, 4.571428571428571, 4.071428571428571, 3.428571428571427, 2.642857142857145])),
    ("x = sgolayfilt([2 5 3 8 7 4 9 1 6 3 5 2], 2, 5, [1 2 3 2 1]);", "x", N(&[2.666666666666665, 3.5, 4.666666666666665, 6.866666666666666, 6.6, 6.066666666666665, 5.866666666666665, 4.133333333333331, 3.733333333333332, 4.533333333333333, 3.966666666666666, 2.266666666666666])),
    ("[b, g] = sgolay(2, 5); x = [b(3, :) g(:, 2)'];", "x", N(&[-3.0 / 35.0, 12.0 / 35.0, 17.0 / 35.0, 12.0 / 35.0, -3.0 / 35.0, -0.2, -0.1, 0.0, 0.1, 0.2])),
    ("x = sgolayfilt([1 4 9 16 25 36 49], 2, 5);", "x", N(&[1.0, 4.0, 9.0, 16.0, 25.0, 36.0, 49.0])),
    // findpeaks with a sample rate, and an infinite peak's width
    ("[p, l] = findpeaks([1 3 2 5 4], 10); x = [p l];", "x", N(&[3.0, 5.0, 0.1, 0.3])),
    ("[p, l, w] = findpeaks([1 3 2 5 4 Inf 2 6 1]); x = w(3);", "x", N(&[1.0])),
    // constrained and 3-D triangulations
    ("[x, y] = meshgrid(0:6, 0:3); D = delaunayTriangulation(x(:), y(:), [1 24]); x = any(all(edges(D) == [1 24], 2));", "x", B(&[1.0])),
    ("[x, y] = meshgrid(0:4, 0:2); D = delaunayTriangulation(x(:), y(:), [1 15]); x = D.Constraints;", "x", N(&[1.0, 8.0, 8.0, 15.0])),
    ("P = [0 0; 3 0; 3 3; 0 3; 1 1; 2 1; 2 2; 1 2; 1.5 0.2; 0.3 1.5]; D = delaunayTriangulation(P, [1 2; 2 3; 3 4; 4 1; 5 6; 6 7; 7 8; 8 5]); T = D.ConnectivityList(isInterior(D), :); a = 0; for k = 1:size(T, 1), a = a + polyarea(P(T(k, :), 1), P(T(k, :), 2)); end; x = a;", "x", N(&[8.0])),
    ("[a, b, c] = meshgrid(0:2); D = delaunayTriangulation(a(:), b(:), c(:)); [K, v] = convexHull(D); x = [size(D.ConnectivityList) size(K) v];", "x", N(&[48.0, 4.0, 48.0, 3.0, 8.0])),
    ("[a, b, c] = meshgrid(linspace(0, 1, 5)); x = size(delaunay(a(:), b(:), c(:)));", "x", N(&[384.0, 4.0])),
    ("D = delaunayTriangulation([0 0 0; 1 0 0; 0 1 0; 0 0 1]); [t, b] = pointLocation(D, [0.1 0.2 0.3; 2 2 2]); [c, r] = circumcenter(D); x = [t' sort(b(1, :)) c r];", "x", N(&[1.0, f64::NAN, 0.1, 0.2, 0.3, 0.4, 0.5, 0.5, 0.5, 0.8660254037844386])),
    // 3-D scattered data, against SciPy's griddata (LinearNDInterpolator, NearestNDInterpolator)
    ("i = (1:30)'; px = mod(i*0.618034, 1); py = mod(i*0.414214, 1); pz = mod(i*0.732051, 1); pv = sin(3*px) + py.^2 - pz; qx = [0.5 0.3 0.7 0.2]; qy = [0.5 0.6 0.2 0.4]; qz = [0.5 0.4 0.6 0.3]; x = griddata(px, py, pz, pv, qx, qy, qz);", "x", N(&[0.623446533767616, 0.744113573059829, 0.279337464057721, 0.349059149589292])),
    ("i = (1:30)'; px = mod(i*0.618034, 1); py = mod(i*0.414214, 1); pz = mod(i*0.732051, 1); pv = sin(3*px) + py.^2 - pz; qx = [0.5 0.3 0.7 0.2]; qy = [0.5 0.6 0.2 0.4]; qz = [0.5 0.4 0.6 0.3]; x = griddata(px, py, pz, pv, qx, qy, qz, 'nearest');", "x", N(&[0.652641200879009, 0.652641200879009, 0.150750131189183, 0.396072216232158])),
    ("i = (1:30)'; px = mod(i*0.618034, 1); py = mod(i*0.414214, 1); pz = mod(i*0.732051, 1); pv = sin(3*px) + py.^2 - pz; qx = [0.5 0.3 0.7 0.2]; qy = [0.5 0.6 0.2 0.4]; qz = [0.5 0.4 0.6 0.3]; x = isnan(griddata(px, py, pz, pv, 0.9, 0.95, 0.05));", "x", B(&[1.0])),
    ("i = (1:30)'; px = mod(i*0.618034, 1); py = mod(i*0.414214, 1); pz = mod(i*0.732051, 1); pv = sin(3*px) + py.^2 - pz; qx = [0.5 0.3 0.7 0.2]; qy = [0.5 0.6 0.2 0.4]; qz = [0.5 0.4 0.6 0.3]; F = scatteredInterpolant(px, py, pz, pv); x = [F(0.9, 0.95, 0.05) F([0.5 0.5 0.5])];", "x", N(&[1.12524823006161, 0.623446533767616])),
    ("i = (1:30)'; px = mod(i*0.618034, 1); py = mod(i*0.414214, 1); pz = mod(i*0.732051, 1); pv = sin(3*px) + py.^2 - pz; qx = [0.5 0.3 0.7 0.2]; qy = [0.5 0.6 0.2 0.4]; qz = [0.5 0.4 0.6 0.3]; F = scatteredInterpolant([px py pz], pv, 'nearest'); e = F({[0.1 0.9], [0.2 0.8], 0.5}); x = [size(e) e(:)'];", "x", N(&[2.0, 2.0, -0.2654635702689, 0.410149249943316, 0.872661653726044, 0.916227768221156])),
    ("p = [0 0 0; 1 0 0; 0 1 0; 0 0 1; 1 1 1]; F = scatteredInterpolant(p, 1 + 2*p(:,1) - p(:,2) + 3*p(:,3)); x = F(2, -1, 0.5);", "x", N(&[7.5])),
    ("x = betaln(50, 60);", "x", N(&[-76.52272335335051])),
    // crossing constraints: the crossing point is added after the given points, both edges split there
    ("D = delaunayTriangulation([0 0; 1 0; 1 1; 0 1], [1 3; 2 4]); x = [D.Points(5, :) size(D.Constraints, 1) size(D.ConnectivityList, 1)];", "x", N(&[0.5, 0.5, 4.0, 4.0])),
    ("D = delaunayTriangulation([0 0; 4 0; 4 4; 0 4; 1 1; 3 3; 3 1; 1 3; 2 0.5; 2 3.5], [1 2; 2 3; 3 4; 4 1; 5 6; 7 8; 9 10]); x = [size(D.Points, 1) D.Points(11, :) size(D.Constraints, 1) sum(isInterior(D))];", "x", N(&[11.0, 2.0, 2.0, 10.0, 16.0])),
    ("x = sortrows(sort(delaunayn([0 0 0; 1 0 0; 0 1 0; 0 0 1; 0.8 0.8 0.9]), 2));", "x", N(&[1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0])),
    ("D = delaunayTriangulation([0 0 0; 1 0 0; 0 1 0; 0 0 1; 0.8 0.8 0.9]); n = neighbors(D); a = vertexAttachments(D, 2); x = [size(n) sum(isnan(n(:))) numel(a{1})];", "x", N(&[3.0, 4.0, 6.0, 2.0])),
    // del2: MATLAB's examples (a quadratic gives ∇²U/4) and uneven spacing with linear extrapolation
    ("x = del2([1 4 9 16 25]);", "x", N(&[0.5, 0.5, 0.5, 0.5, 0.5])),
    ("[X, Y] = meshgrid(-2:2); x = del2(X.^2 + Y.^2); x = [min(x(:)) max(x(:))];", "x", N(&[1.0, 1.0])),
    ("[X, Y] = meshgrid(0:0.5:2, 0:3); x = del2(X.^2 + 3*Y.^2, 0.5, 1); x = [min(x(:)) max(x(:))];", "x", N(&[2.0, 2.0])),
    ("x = del2([1 4 9 16 25], [0 1 3 4 6]);", "x", N(&[-0.5, -1.0 / 12.0, 0.75, -5.0 / 12.0, -2.75])),
    ("x = del2([1 2 4]);", "x", N(&[0.25, 0.25, 0.25])),
    // delaunayTriangulation and its queries
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); x = size(DT.ConnectivityList);", "x", N(&[4.0, 3.0])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); [t, bc] = pointLocation(DT, 0.5, 0.2); x = [sort(DT.ConnectivityList(t, :)) sort(bc)];", "x", N(&[1.0, 2.0, 5.0, 0.3, 1.0 / 3.0, 11.0 / 30.0])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); x = pointLocation(DT, [3 3]);", "x", N(&[f64::NAN])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); [v, d] = nearestNeighbor(DT, [0.9 0.9; 0.1 0.2]); x = [v' d'];", "x", N(&[4.0, 1.0, 0.1414213562373095, 0.22360679774997896])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); x = convexHull(DT)';", "x", N(&[1.0, 2.0, 4.0, 3.0, 1.0])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); x = [size(edges(DT), 1) sum(isnan(neighbors(DT)(:)))];", "x", N(&[8.0, 4.0])),
    ("DT = delaunayTriangulation([0 1 0]', [0 0 1]'); [c, r] = circumcenter(DT); x = [c r];", "x", N(&[0.5, 0.5, std::f64::consts::FRAC_1_SQRT_2])),
    ("DT = delaunayTriangulation([0 1 0 1 0.4]', [0 0 1 1 0.6]'); a = vertexAttachments(DT, 5); x = numel(a{1});", "x", N(&[4.0])),
    // multcompare after anovan: population marginal means (unbalanced two-way, checked against cell means)
    ("y = [1 2 3 5 6 4 8 9 10 7]'; g1 = [1 1 1 1 1 2 2 2 2 2]'; g2 = [1 1 2 2 2 1 2 2 2 2]'; [~, ~, st] = anovan(y, {g1, g2}, 'Model', 'full', 'Display', 'off'); [c, m] = multcompare(st, 'Display', 'off'); x = [c m(:)'];", "x", N(&[1.0, 2.0, -5.465361804157272, -19.0 / 6.0, -0.8679715291760606, 0.015026675753947274, 37.0 / 12.0, 6.25, 0.5941458232279844, 0.7276770498572075])),
    ("y = [1 2 3 5 6 4 8 9 10 7]'; g1 = [1 1 1 1 1 2 2 2 2 2]'; g2 = [1 1 2 2 2 1 2 2 2 2]'; [~, ~, st] = anovan(y, {g1, g2}, 'Model', 'full', 'Display', 'off'); [~, m] = multcompare(st, 'Dimension', [1 2], 'Display', 'off'); x = m(:, 1)';", "x", N(&[1.5, 4.0, 14.0 / 3.0, 8.5])),
    ("y = [1 2 3 5 6 4 8 9 10 7]'; g = [1 1 1 2 2 2 3 3 3 3]'; [~, ~, s1] = anovan(y, {g}, 'Display', 'off'); [~, ~, s2] = anova1(y, g, 'off'); x = max(max(abs(multcompare(s1, 'Display', 'off') - multcompare(s2, 'Display', 'off')))) < 1e-12;", "x", B(&[1.0])),
    ("y = [1 2 3 5 6 4 8 9 10 7]'; g1 = [1 1 1 1 1 2 2 2 2 2]'; g2 = [1 1 2 2 2 1 2 2 2 2]'; [~, ~, st] = anovan(y, {g1, g2}, 'Model', 'full', 'Display', 'off'); [~, ~, ~, g] = multcompare(st, 'Dimension', [1 2], 'Display', 'off'); x = strcmp(g{3}, 'X1=1,X2=2');", "x", B(&[1.0])),
    // coordinates, polygons, nearest points
    ("[t, r] = cart2pol([1 0 -1], [1 2 0]); x = [t r];", "x", N(&[std::f64::consts::FRAC_PI_4, std::f64::consts::FRAC_PI_2, std::f64::consts::PI, std::f64::consts::SQRT_2, 2.0, 1.0])),
    ("[a, b] = pol2cart(pi/2, 2); x = [a b];", "x", N(&[1.2246467991473532e-16, 2.0])),
    ("[p, q, r] = sph2cart(pi/4, pi/6, 2); [a, e, s] = cart2sph(p, q, r); x = [a e s r];", "x", N(&[std::f64::consts::FRAC_PI_4, std::f64::consts::FRAC_PI_6, 2.0, 1.0])),
    ("x = polyarea([0 0; 2 1; 2 1; 0 0], [0 0; 0 0; 2 3; 2 3]);", "x", N(&[4.0, 3.0])),
    ("[a, b] = inpolygon([0.5 1 2 0.5], [0.5 0.5 2 1], [0 1 1 0], [0 0 1 1]); x = double([a b]);", "x", N(&[1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0])),
    ("x = inpolygon(0.5, 0.5, [0 3 3 0 NaN 0.2 0.8 0.8 0.2], [0 0 3 3 NaN 0.2 0.2 0.8 0.8]);", "x", B(&[0.0])),
    ("[k, a] = convhull([0 1 0 1 0.5 0.5], [0 0 1 1 0.5 0]); x = [k' a];", "x", N(&[1.0, 2.0, 4.0, 3.0, 1.0, 1.0])),
    ("[k, d] = dsearchn([0 0; 1 1; 2 0], [0.9 0.8; 2 2]); x = [k' d'];", "x", N(&[2.0, 2.0, 0.22360679774997896, std::f64::consts::SQRT_2])),
    // signals
    ("x = unwrap([0 3 -3 -0.5]);", "x", N(&[0.0, 3.0, 3.2831853071795862, 5.783185307179586])),
    ("x = [rms([3 4; 0 0]) peak2peak([1 5 -2]) peak2rms([1 -3 1 1])];", "x", N(&[2.1213203435596424, 2.8284271247461903, 7.0, 1.7320508075688772])),
    ("x = [mag2db(10) db2mag(20) pow2db(100) db2pow(-10)];", "x", N(&[20.0, 10.0, 20.0, 0.1])),
    ("x = imag(hilbert([1 2 3 4 5]));", "x", N(&[1.701301616704079, -1.376381920471173, -0.6498393924658127, -1.376381920471173, 1.701301616704079])),
    ("x = interpft([1 2 3 4 5 6]', 4)';", "x", N(&[1.0, 2.767949192431123, 4.0, 6.232050807568877])),
    ("[f, v] = ecdf([3 1 2 2]); x = [f' v'];", "x", N(&[0.0, 0.25, 0.75, 1.0, 1.0, 1.0, 2.0, 3.0])),
    ("x = bsxfun(@minus, [1 2; 3 4], [1 2]);", "x", N(&[0.0, 2.0, 0.0, 2.0])),
    ("x = [quad(@(t) t.^2, 0, 1) dblquad(@(a, b) a.*b, 0, 1, 0, 2) triplequad(@(a, b, c) a + b + c, 0, 1, 0, 1, 0, 1)];", "x", N(&[1.0 / 3.0, 1.0, 1.5])),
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

#[test]
fn nd_complex_arrays_display_page_by_page() {
    let mut it = Interpreter::new();
    let out = it.eval("w = cat(3, [1+2i 3], [4 5-6i])").unwrap();
    assert_eq!(out, "w =\n\nans(:,:,1) =\n\n   1 + 2i   3 + 0i\n\nans(:,:,2) =\n\n   4 + 0i   5 - 6i\n\n");
}

#[test]
fn random_numbers_from_distributions_have_the_right_moments() {
    let mut it = Interpreter::new();
    let code = "rng(7); n = 200000;
        a = normrnd(5, 2, 1, n); b = unifrnd(2, 4, [1 n]); e = exprnd(3, n, 1);
        k = binornd(20, 0.3, 1, n); k9 = binornd(10, 0.9, 1, n); p = poissrnd(4, 1, n); q = poissrnd(100, 1, n);
        m = [mean(a) std(a) mean(b) mean(e) mean(k) var(k) mean(k9) mean(p) var(p) mean(q) var(q)];
        ok = all(b >= 2 & b <= 4) && all(k == round(k)) && all(p >= 0);
        s = sort(randsample(6, 6))'; w = unique(randsample(3, 1000, true, [0 0 1]));
        g = gamrnd(2, 3, 1, n); g2 = gamrnd(0.5, 2, 1, n); be = betarnd(2, 5, 1, n); c2 = chi2rnd(4, 1, n);
        tt = trnd(6, 1, n); ln = lognrnd(0, 0.5, 1, n);
        m2 = [mean(g) var(g) mean(g2) var(g2) mean(be) 100*var(be) mean(c2) var(c2) var(tt) mean(ln)];";
    it.eval(code).unwrap();
    let m = it.get_var("m").unwrap().to_matrix().unwrap();
    let want = [5.0, 2.0, 3.0, 3.0, 6.0, 4.2, 9.0, 4.0, 4.0, 100.0, 100.0];
    for (k, (&got, &w)) in m.data.iter().zip(&want).enumerate() {
        assert!((got - w).abs() < 0.03 * w, "moment {k}: got {got}, want about {w}");
    }
    let m2 = it.get_var("m2").unwrap().to_matrix().unwrap();
    // gamma(2, 3), gamma(0.5, 2), beta(2, 5) (variance × 100), chi²(4), t(6), lognormal(0, 0.5)
    let want2 = [6.0, 18.0, 1.0, 2.0, 2.0 / 7.0, 1000.0 / 392.0, 4.0, 8.0, 1.5, (0.125f64).exp()];
    for (k, (&got, &w)) in m2.data.iter().zip(&want2).enumerate() {
        assert!((got - w).abs() < 0.03 * w, "moment {k} of the round 5 generators: got {got}, want about {w}");
    }
    assert!(it.get_var("ok").unwrap().is_true());
    assert_eq!(it.get_var("s").unwrap().to_matrix().unwrap().data, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(it.get_var("w").unwrap().to_matrix().unwrap().data, vec![3.0]);
}
