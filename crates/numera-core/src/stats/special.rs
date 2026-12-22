//! Special functions: `gamma`, `gammaln`, `gammainc`, `beta`, `betaln`, `betainc`, `psi`,
//! `erfinv`, `erfcinv`, `factorial`, `nchoosek` and the Bessel functions.
//!
//! Each is accurate to about 1e-14 relative over the usual range; the tests compare them
//! with tabulated values (Abramowitz & Stegun, DLMF).

use super::{arg, mat, opts_and_rest, scal, zip2, zip3};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::f64::consts::PI;

const LANCZOS_G: f64 = 7.0;
const LANCZOS: [f64; 9] = [
    0.999_999_999_999_809_9,
    676.520_368_121_885_1,
    -1_259.139_216_722_402_8,
    771.323_428_777_653_1,
    -176.615_029_162_140_6,
    12.507_343_278_686_905,
    -0.138_571_095_265_720_12,
    9.984_369_578_019_572e-6,
    1.505_632_735_149_311_6e-7,
];

/// Γ(x) for real x: exact for whole numbers up to 170, Lanczos otherwise, with the
/// reflection formula below 1/2. Inf at 0 and the negative whole numbers (as MATLAB).
pub fn gamma(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x == f64::INFINITY {
        return f64::INFINITY;
    }
    if x.fract() == 0.0 {
        if x <= 0.0 {
            return f64::INFINITY;
        }
        if x <= 171.0 {
            return (2..x as u64).fold(1.0, |p, k| p * k as f64);
        }
        return f64::INFINITY;
    }
    if x < 0.5 {
        return PI / ((PI * x).sin() * gamma(1.0 - x));
    }
    if x > 171.7 {
        return f64::INFINITY;
    }
    let x = x - 1.0;
    let t = x + LANCZOS_G + 0.5;
    let s = LANCZOS[1..].iter().enumerate().fold(LANCZOS[0], |s, (i, c)| s + c / (x + (i + 1) as f64));
    // split the power to avoid overflow near the top of the range
    let p = t.powf((x + 0.5) / 2.0);
    (2.0 * PI).sqrt() * p * (p * (-t).exp()) * s
}

/// ln Γ(x) for x > 0 (Inf at 0, NaN below).
pub fn gammaln(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return if x == f64::NEG_INFINITY || x.fract() == 0.0 { f64::INFINITY } else { f64::NAN };
    }
    if x == 0.0 || x == f64::INFINITY {
        return f64::INFINITY;
    }
    if x < 15.0 {
        // ln Γ is 0 at 1 and 2: compute near there from Γ directly
        return gamma(x).ln();
    }
    // Stirling's series
    let z = 1.0 / (x * x);
    let series = (1.0 / 12.0 + z * (-1.0 / 360.0 + z * (1.0 / 1260.0 + z * (-1.0 / 1680.0 + z * (1.0 / 1188.0))))) / x;
    (x - 0.5) * x.ln() - x + 0.5 * (2.0 * PI).ln() + series
}

/// The digamma function ψ(x) = Γ'(x)/Γ(x).
pub fn psi(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return f64::NAN;
    }
    if x <= 0.0 && x.fract() == 0.0 {
        return f64::NAN;
    }
    if x < 0.0 {
        return psi(1.0 - x) - PI / (PI * x).tan();
    }
    let mut x = x;
    let mut acc = 0.0;
    while x < 10.0 {
        acc -= 1.0 / x;
        x += 1.0;
    }
    let z = 1.0 / (x * x);
    acc + x.ln() - 0.5 / x - z * (1.0 / 12.0 - z * (1.0 / 120.0 - z * (1.0 / 252.0 - z * (1.0 / 240.0 - z / 132.0))))
}

/// The regularized lower incomplete gamma function P(a, x), and the upper Q = 1 − P,
/// each computed directly so a small tail keeps its digits.
pub fn gammainc_pq(x: f64, a: f64) -> (f64, f64) {
    if x.is_nan() || a.is_nan() || x < 0.0 || a < 0.0 {
        return (f64::NAN, f64::NAN);
    }
    if a == 0.0 {
        return if x == 0.0 { (0.0, 1.0) } else { (1.0, 0.0) };
    }
    if x == 0.0 {
        return (0.0, 1.0);
    }
    if x == f64::INFINITY {
        return (1.0, 0.0);
    }
    let front = (-x + a * x.ln() - gammaln(a)).exp();
    if x < a + 1.0 {
        // series: P = e^-x x^a / Γ(a+1) Σ x^n / ((a+1)…(a+n))
        let mut term = 1.0 / a;
        let mut sum = term;
        let mut n = a;
        for _ in 0..100_000 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term.abs() < sum.abs() * 1e-17 {
                break;
            }
        }
        let p = (sum * front).min(1.0);
        (p, 1.0 - p)
    } else {
        // continued fraction for Q (modified Lentz)
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..100_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < tiny {
                d = tiny;
            }
            c = b + an / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        let q = (front * h).min(1.0);
        (1.0 - q, q)
    }
}

/// ln B(a, b).
pub fn betaln(a: f64, b: f64) -> f64 {
    gammaln(a) + gammaln(b) - gammaln(a + b)
}

pub fn beta(a: f64, b: f64) -> f64 {
    if a <= 0.0 || b <= 0.0 {
        return gamma(a) * gamma(b) / gamma(a + b);
    }
    if a + b < 171.0 {
        return gamma(a) * gamma(b) / gamma(a + b);
    }
    betaln(a, b).exp()
}

/// Continued fraction of the incomplete beta function (modified Lentz).
fn betacf(x: f64, a: f64, b: f64) -> f64 {
    let tiny = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < tiny {
        d = tiny;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..100_000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = 1.0 + aa / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = 1.0 + aa / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-16 {
            break;
        }
    }
    h
}

/// The regularized incomplete beta function I_x(a, b) and its complement 1 − I_x(a, b).
pub fn betainc_pq(x: f64, a: f64, b: f64) -> (f64, f64) {
    if x.is_nan() || a.is_nan() || b.is_nan() || !(0.0..=1.0).contains(&x) || a < 0.0 || b < 0.0 {
        return (f64::NAN, f64::NAN);
    }
    if x == 0.0 {
        return (0.0, 1.0);
    }
    if x == 1.0 {
        return (1.0, 0.0);
    }
    if a == 0.0 {
        return (1.0, 0.0);
    }
    if b == 0.0 {
        return (0.0, 1.0);
    }
    let front = (a * x.ln() + b * (-x).ln_1p() - betaln(a, b)).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        let p = front * betacf(x, a, b) / a;
        (p, 1.0 - p)
    } else {
        let q = front * betacf(1.0 - x, b, a) / b;
        (1.0 - q, q)
    }
}

/// The complementary error function, accurate in the far tail too.
pub fn erfc(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x < 1.25 {
        if x < -6.0 {
            return 2.0;
        }
        return 1.0 - numera_sym::eval::erf(x);
    }
    if x > 27.3 {
        return 0.0;
    }
    gammainc_pq(x * x, 0.5).1
}

pub fn erf(x: f64) -> f64 {
    numera_sym::eval::erf(x)
}

/// Giles' approximation of erfinv, from w = −ln((1 − y)(1 + y)).
fn erfinv_start(w: f64) -> f64 {
    if w < 5.0 {
        let w = w - 2.5;
        [3.43273939e-07, -3.5233877e-06, -4.39150654e-06, 0.00021858087, -0.00125372503, -0.00417768164, 0.246640727, 1.50140941].iter().fold(2.81022636e-08, |p, c| c + p * w)
    } else {
        let w = w.sqrt() - 3.0;
        [0.000100950558, 0.00134934322, -0.00367342844, 0.00573950773, -0.0076224613, 0.00943887047, 1.00167406, 2.83297682].iter().fold(-0.000200214257, |p, c| c + p * w)
    }
}

pub fn erfinv(y: f64) -> f64 {
    if y.is_nan() || y.abs() > 1.0 {
        return f64::NAN;
    }
    if y.abs() == 1.0 {
        return f64::INFINITY.copysign(y);
    }
    if y.abs() > 0.5 {
        // through erfc, which keeps the digits of 1 − |y|
        return erfcinv(1.0 - y.abs()).copysign(y);
    }
    let mut x = erfinv_start(-((1.0 - y) * (1.0 + y)).ln()) * y;
    for _ in 0..3 {
        let f = erf(x) - y;
        let d = f / (2.0 / PI.sqrt() * (-x * x).exp());
        x -= d / (1.0 + x * d);
    }
    x
}

pub fn erfcinv(z: f64) -> f64 {
    if z.is_nan() || !(0.0..=2.0).contains(&z) {
        return f64::NAN;
    }
    if z == 0.0 {
        return f64::INFINITY;
    }
    if z == 2.0 {
        return f64::NEG_INFINITY;
    }
    if z > 1.0 {
        return -erfcinv(2.0 - z);
    }
    if z > 0.5 {
        return erfinv(1.0 - z);
    }
    // start: Giles' approximation, or for tiny z the asymptote erfc x ≈ e^(−x²)/(x√π)
    let mut x = if z > 1e-12 {
        erfinv_start(-(z * (2.0 - z)).ln()) * (1.0 - z)
    } else {
        let t = (-z.ln()).sqrt();
        t - (t.ln() + 0.5 * PI.ln()) / (2.0 * t)
    };
    // Newton on ln erfc(x) = ln z, which stays well-scaled in the far tail
    let lz = z.ln();
    for _ in 0..20 {
        let e = erfc(x);
        if e <= 0.0 {
            break;
        }
        let g = e.ln() - lz;
        let gp = -2.0 / PI.sqrt() * (-x * x).exp() / e;
        let d = g / gp;
        x -= d;
        if d.abs() <= 1e-16 * x.abs() {
            break;
        }
    }
    x
}

/// n choose k for whole n ≥ k ≥ 0 (rounded when exact in doubles).
pub fn nchoosek(n: f64, k: f64) -> f64 {
    if k < 0.0 || k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    let mut r = 1.0;
    for i in 1..=k as u64 {
        r = r * (n - k + i as f64) / i as f64;
    }
    if r < 9.007e15 { r.round() } else { r }
}

// ---------------------------------------------------------------- Bessel functions

/// Gauss–Legendre nodes and weights (10 points) on [-1, 1].
const GL_X: [f64; 5] = [0.148_874_338_981_631_2, 0.433_395_394_129_247_2, 0.679_409_568_299_024_4, 0.865_063_366_688_984_5, 0.973_906_528_517_171_7];
const GL_W: [f64; 5] = [0.295_524_224_714_752_9, 0.269_266_719_309_996_4, 0.219_086_362_515_982_04, 0.149_451_349_150_580_6, 0.066_671_344_308_688_14];

/// ∫ f over [a, b] with `panels` 10-point Gauss–Legendre panels.
fn quad(f: impl Fn(f64) -> f64, a: f64, b: f64, panels: usize) -> f64 {
    let h = (b - a) / panels as f64;
    let mut s = 0.0;
    for p in 0..panels {
        let mid = a + (p as f64 + 0.5) * h;
        let half = h / 2.0;
        for (x, w) in GL_X.iter().zip(GL_W) {
            s += w * (f(mid - half * x) + f(mid + half * x));
        }
    }
    s * h / 2.0
}

/// Where e^(−x sinh t − c t) has dropped below e^−745: the end of the tail integrals.
fn tail_end(x: f64, c: f64) -> f64 {
    let mut t = 1.0f64;
    while x * t.sinh() + c * t < 745.0 && t < 750.0 {
        t *= 1.5;
    }
    t
}

/// Hankel's asymptotic expansion for large x: (P, Q) with J = √(2/πx)(P cos χ − Q sin χ).
fn hankel_pq(nu: f64, x: f64) -> (f64, f64) {
    let mu = 4.0 * nu * nu;
    let (mut p, mut q) = (1.0, 0.0);
    let mut term = 1.0;
    let mut last = f64::INFINITY;
    for k in 1..60 {
        let k = k as f64;
        term *= (mu - (2.0 * k - 1.0).powi(2)) / (k * 8.0 * x);
        if term.abs() > last || term.abs() < 1e-17 {
            break;
        }
        last = term.abs();
        // terms alternate between Q (odd k) and P (even k), with signs + − − + + − …
        let sign = if (k as i64 / 2) % 2 == 0 { 1.0 } else { -1.0 };
        if k as i64 % 2 == 1 { q += sign * term } else { p += sign * term }
    }
    (p, q)
}

fn use_hankel(nu: f64, x: f64) -> bool {
    x > 25.0 + nu * nu / 2.0
}

/// The power series Σ (−1)^k (x/2)^(2k+ν) / (k! Γ(k+ν+1)) (sign = −1 for J, +1 for I),
/// with an estimate of its rounding error.
fn bessel_series(nu: f64, x: f64, sign: f64) -> (f64, f64) {
    let h = x / 2.0;
    let mut term = if nu == 0.0 { 1.0 } else { (nu * h.ln() - gammaln_abs(nu + 1.0)).exp() * rgamma_sign(nu + 1.0) };
    if !term.is_finite() {
        return (f64::NAN, f64::INFINITY);
    }
    let mut sum = term;
    let mut big = term.abs();
    for k in 1..500 {
        let k = k as f64;
        term *= sign * h * h / (k * (k + nu));
        sum += term;
        big = big.max(term.abs());
        if term.abs() <= sum.abs() * 1e-17 && k > nu.abs() {
            break;
        }
    }
    (sum, big * 4e-16)
}

/// ln |Γ(x)| for any real x that is not a pole.
fn gammaln_abs(x: f64) -> f64 {
    if x > 0.0 {
        gammaln(x)
    } else {
        // reflection: Γ(x) Γ(1−x) = π / sin(πx)
        (PI / (PI * x).sin().abs()).ln() - gammaln(1.0 - x)
    }
}
/// The sign of 1/Γ(x) (0 at the poles).
fn rgamma_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x.fract() == 0.0 {
        0.0
    } else if (x.floor() as i64) % 2 == 0 {
        1.0
    } else {
        -1.0
    }
}

pub fn besselj(nu: f64, x: f64) -> f64 {
    if nu.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    let whole = nu.fract() == 0.0;
    if whole && nu < 0.0 {
        let s = if (nu as i64) % 2 == 0 { 1.0 } else { -1.0 };
        return s * besselj(-nu, x);
    }
    if x < 0.0 {
        if whole {
            let s = if (nu as i64) % 2 == 0 { 1.0 } else { -1.0 };
            return s * besselj(nu, -x);
        }
        return f64::NAN;
    }
    if x == 0.0 {
        return if nu == 0.0 { 1.0 } else if nu > 0.0 || whole { 0.0 } else { f64::INFINITY };
    }
    if x == f64::INFINITY {
        return 0.0;
    }
    if use_hankel(nu, x) {
        let (p, q) = hankel_pq(nu, x);
        let chi = x - (nu / 2.0 + 0.25) * PI;
        return (2.0 / (PI * x)).sqrt() * (p * chi.cos() - q * chi.sin());
    }
    let (s, err) = bessel_series(nu, x, -1.0);
    if err <= 1e-15 * s.abs().max(1e-300) || err < 1e-17 {
        return s;
    }
    // Bessel's integral (any real order, x > 0)
    let panels = ((x + nu.abs()) / 2.0).ceil() as usize + 8;
    let mut j = quad(|t| (nu * t - x * t.sin()).cos(), 0.0, PI, panels) / PI;
    if !whole {
        let end = tail_end(x, nu);
        j -= (nu * PI).sin() / PI * quad(|t| (-x * t.sinh() - nu * t).exp(), 0.0, end, 200);
    }
    j
}

pub fn bessely(nu: f64, x: f64) -> f64 {
    if nu.is_nan() || x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if nu.fract() == 0.0 && nu < 0.0 {
        let s = if (nu as i64) % 2 == 0 { 1.0 } else { -1.0 };
        return s * bessely(-nu, x);
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x == f64::INFINITY {
        return 0.0;
    }
    if use_hankel(nu, x) {
        let (p, q) = hankel_pq(nu, x);
        let chi = x - (nu / 2.0 + 0.25) * PI;
        return (2.0 / (PI * x)).sqrt() * (p * chi.sin() + q * chi.cos());
    }
    if nu.fract() != 0.0 && x < 1.0 + nu.abs() {
        // from J: Y = (J_ν cos νπ − J_−ν) / sin νπ, accurate where both series are
        let (a, ea) = bessel_series(nu, x, -1.0);
        let (b, eb) = bessel_series(-nu, x, -1.0);
        let y = (a * (nu * PI).cos() - b) / (nu * PI).sin();
        if (ea + eb) <= 1e-14 * y.abs() {
            return y;
        }
    }
    let panels = ((x + nu.abs()) / 2.0).ceil() as usize + 8;
    let first = quad(|t| (x * t.sin() - nu * t).sin(), 0.0, PI, panels) / PI;
    let end = tail_end(x, -nu.abs());
    let c = (nu * PI).cos();
    let tail = quad(|t| (nu * t - x * t.sinh()).exp() + (-nu * t - x * t.sinh()).exp() * c, 0.0, end, 400) / PI;
    first - tail
}

pub fn besseli(nu: f64, x: f64) -> f64 {
    if nu.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    let whole = nu.fract() == 0.0;
    if whole && nu < 0.0 {
        return besseli(-nu, x);
    }
    if x < 0.0 {
        if whole {
            let s = if (nu as i64) % 2 == 0 { 1.0 } else { -1.0 };
            return s * besseli(nu, -x);
        }
        return f64::NAN;
    }
    if x == 0.0 {
        return if nu == 0.0 { 1.0 } else if nu > 0.0 { 0.0 } else { f64::INFINITY };
    }
    if nu < 0.0 {
        return besseli(-nu, x) + 2.0 / PI * (-nu * PI).sin() * besselk(-nu, x);
    }
    if x > 30.0 + nu * nu / 2.0 {
        let mu = 4.0 * nu * nu;
        let mut term = 1.0;
        let mut s = 1.0;
        let mut last = f64::INFINITY;
        for k in 1..60 {
            let k = k as f64;
            term *= -(mu - (2.0 * k - 1.0).powi(2)) / (k * 8.0 * x);
            if term.abs() > last || term.abs() < 1e-17 {
                break;
            }
            last = term.abs();
            s += term;
        }
        // e^x overflows past 709: split it
        return (x / 2.0).exp() * ((x / 2.0).exp() / (2.0 * PI * x).sqrt() * s);
    }
    bessel_series(nu, x, 1.0).0
}

pub fn besselk(nu: f64, x: f64) -> f64 {
    if nu.is_nan() || x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::INFINITY;
    }
    let nu = nu.abs();
    if x > 30.0 + nu * nu / 2.0 {
        let mu = 4.0 * nu * nu;
        let mut term = 1.0;
        let mut s = 1.0;
        let mut last = f64::INFINITY;
        for k in 1..60 {
            let k = k as f64;
            term *= (mu - (2.0 * k - 1.0).powi(2)) / (k * 8.0 * x);
            if term.abs() > last || term.abs() < 1e-17 {
                break;
            }
            last = term.abs();
            s += term;
        }
        return (PI / (2.0 * x)).sqrt() * (-x).exp() * s;
    }
    // K_ν(x) = ∫₀^∞ e^(−x cosh t) cosh(νt) dt, all terms positive
    let mut end = 1.0f64;
    while x * end.cosh() - nu * end < 745.0 + x && end < 750.0 {
        end *= 1.5;
    }
    // scale by e^x so small x does not underflow early
    quad(|t| (-x * (t.cosh() - 1.0) + nu * t).exp() * 0.5 + (-x * (t.cosh() - 1.0) - nu * t).exp() * 0.5, 0.0, end, 400) * (-x).exp()
}

// ---------------------------------------------------------------- builtins

fn map1(a: &[Value], f: impl Fn(f64) -> f64) -> Result<Vec<Value>> {
    Ok(vec![Value::Num(mat(a, 0)?.map(f))])
}

/// The tail option of gammainc/betainc: "lower" (default) or "upper".
fn upper_tail(a: &[Value], i: usize, name: &str) -> Result<bool> {
    match a.get(i) {
        None => Ok(false),
        Some(v) => match v.text().map(str::to_lowercase).as_deref() {
            Some("lower") => Ok(false),
            Some("upper") => Ok(true),
            _ => Err(Error::msg(format!("{name}: the tail must be \"lower\" or \"upper\""))),
        },
    }
}

pub fn register(it: &mut Interpreter) {
    it.register("gamma", "gamma(x) — the gamma function Γ(x), element-wise; gamma(n + 1) = n!", |_, a, _| map1(&a, gamma));
    it.register("gammaln", "gammaln(x) — ln Γ(x) for x ≥ 0, without overflow", |_, a, _| map1(&a, gammaln));
    it.register("psi", "psi(x) — the digamma function Γ'(x)/Γ(x)", |_, a, _| map1(&a, psi));
    it.register("gammainc", "gammainc(x, a) — the regularized lower incomplete gamma function P(a, x); gammainc(x, a, \"upper\") — 1 − P(a, x) (accurate in the tail)", |_, a, _| {
        let upper = upper_tail(&a, 2, "gammainc")?;
        Ok(vec![Value::Num(zip2(&a, 0, 1, "gammainc", |x, s| {
            let (p, q) = gammainc_pq(x, s);
            if upper { q } else { p }
        })?)])
    });
    it.register("beta", "beta(a, b) — the beta function Γ(a)Γ(b)/Γ(a+b)", |_, a, _| Ok(vec![Value::Num(zip2(&a, 0, 1, "beta", beta)?)]));
    it.register("betaln", "betaln(a, b) — ln of the beta function, without overflow", |_, a, _| {
        Ok(vec![Value::Num(zip2(&a, 0, 1, "betaln", betaln)?)])
    });
    it.register("betainc", "betainc(x, a, b) — the regularized incomplete beta function I_x(a, b); betainc(x, a, b, \"upper\") — 1 − I_x(a, b)", |_, a, _| {
        let upper = upper_tail(&a, 3, "betainc")?;
        let m = zip3(&mat(&a, 0)?, &mat(&a, 1)?, &mat(&a, 2)?, "betainc", |x, p, q| {
            let (l, u) = betainc_pq(x, p, q);
            if upper { u } else { l }
        })?;
        Ok(vec![Value::Num(m)])
    });
    it.register("erfinv", "erfinv(y) — the inverse error function: erf(erfinv(y)) = y for −1 ≤ y ≤ 1", |_, a, _| map1(&a, erfinv));
    it.register("erfcinv", "erfcinv(z) — the inverse complementary error function, for 0 ≤ z ≤ 2", |_, a, _| map1(&a, erfcinv));
    it.register("factorial", "factorial(n) — n! for whole numbers n ≥ 0, element-wise (Inf above 170)", |_, a, _| {
        if a.iter().any(|v| matches!(v, Value::Sym(_))) {
            return crate::symbolic::combinatorial_sym("factorial", &a);
        }
        let m = mat(&a, 0)?;
        if m.data.iter().any(|&n| n < 0.0 || n.fract() != 0.0 || n.is_nan()) {
            return Err(Error::msg("factorial needs whole numbers n ≥ 0").hint("for other values use gamma(n + 1)"));
        }
        map1(&a, |n| gamma(n + 1.0))
    });
    it.register(
        "nchoosek",
        "nchoosek(n, k) — the binomial coefficient \"n choose k\"; nchoosek(v, k) — all combinations of k elements of the vector v, one per row",
        |_, a, _| {
            if a.iter().any(|v| matches!(v, Value::Sym(_))) {
                return crate::symbolic::combinatorial_sym("nchoosek", &a);
            }
            let v = arg(&a, 0)?;
            let k = scal(&a, 1)?;
            if k < 0.0 || k.fract() != 0.0 {
                return Err(Error::msg("k must be a whole number ≥ 0"));
            }
            let k = k as usize;
            let m = v.to_matrix()?;
            if m.is_scalar() {
                let n = m.data[0];
                if n < 0.0 || n.fract() != 0.0 {
                    return Err(Error::msg("n must be a whole number ≥ 0"));
                }
                if (k as f64) > n {
                    return Err(Error::msg(format!("k ({k}) must not exceed n ({n})")));
                }
                return Ok(vec![Value::scalar(nchoosek(n, k as f64))]);
            }
            if !m.is_vector() && !m.is_empty() {
                return Err(Error::msg("the first argument must be a number or a vector"));
            }
            let n = m.numel();
            if k > n {
                return Ok(vec![Value::Num(Matrix::zeros(0, k))]);
            }
            let count = nchoosek(n as f64, k as f64);
            if count * k as f64 > 5e7 {
                return Err(Error::msg(format!("nchoosek would make {count} combinations, too many to list")));
            }
            let rows = count as usize;
            let mut out = Matrix::zeros(rows, k);
            let mut idx: Vec<usize> = (0..k).collect();
            for r in 0..rows {
                for (c, &i) in idx.iter().enumerate() {
                    out.set(r, c, m.data[i]);
                }
                // next combination in lexicographic order
                let mut j = k;
                while j > 0 && idx[j - 1] == n - k + j - 1 {
                    j -= 1;
                }
                if j == 0 {
                    break;
                }
                idx[j - 1] += 1;
                for t in j..k {
                    idx[t] = idx[t - 1] + 1;
                }
            }
            Ok(vec![if matches!(v, Value::Bool(_)) { Value::Bool(out) } else { Value::Num(out) }])
        },
    );
    for (name, f, help) in [
        ("besselj", besselj as fn(f64, f64) -> f64, "besselj(nu, x) — Bessel function of the first kind J_ν(x), for real order ν (element-wise)"),
        ("bessely", bessely, "bessely(nu, x) — Bessel function of the second kind Y_ν(x), for real order ν and x ≥ 0"),
        ("besseli", besseli, "besseli(nu, x) — modified Bessel function of the first kind I_ν(x)"),
        ("besselk", besselk, "besselk(nu, x) — modified Bessel function of the second kind K_ν(x), x ≥ 0"),
    ] {
        it.register(name, help, move |_, a, _| {
            if a.iter().any(|v| matches!(v, Value::Sym(_))) {
                return crate::symbolic::bessel_sym(name, &a);
            }
            let (vals, opts) = opts_and_rest(&a, 2);
            if !opts.is_empty() || a.len() > 2 {
                return Err(Error::msg(format!("{name}(nu, x) takes two arguments")));
            }
            Ok(vec![Value::Num(zip2(&vals, 0, 1, name, f)?)])
        });
    }
}
