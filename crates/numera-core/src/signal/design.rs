//! IIR and FIR filter design and frequency responses.
//!
//! IIR filters follow MATLAB's recipe: an analog low-pass prototype with its pass band
//! edge at 1 rad/s (`buttap`, `cheb1ap`, `cheb2ap`, `ellipap`), a frequency transformation
//! to low/high/band pass/band stop in zero-pole-gain form, then (for digital filters) the
//! bilinear transform with prewarped edges and fs = 2. The elliptic prototype uses
//! Orfanidis' Landen-transformation method ("Lecture Notes on Elliptic Filter Design").

use super::{arg, col, cpoly, csqrt, is_default, real_vec, row, scale, split_opts, CMat, ZERO};
use crate::control::poly::{self, C};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Figure, PlotKind, Series};
use crate::value::Value;
use std::f64::consts::PI;

/// Zeros, poles and gain.
#[derive(Clone, Debug)]
pub struct Zpk {
    pub z: Vec<C>,
    pub p: Vec<C>,
    pub k: f64,
}

fn prod_neg(v: &[C]) -> C {
    v.iter().fold(C::new(1.0, 0.0), |acc, &r| acc * -r)
}

pub fn buttap(n: usize) -> Zpk {
    let p = (1..=n).map(|k| C::new(0.0, PI * (2 * k + n - 1) as f64 / (2 * n) as f64).exp()).map(clean_real).collect();
    Zpk { z: vec![], p, k: 1.0 }
}

fn clean_real(z: C) -> C {
    if z.im.abs() < 1e-15 { C::new(z.re, 0.0) } else { z }
}

pub fn cheb1ap(n: usize, rp: f64) -> Zpk {
    let eps = (10f64.powf(rp / 10.0) - 1.0).sqrt();
    let mu = (1.0 / eps).asinh() / n as f64;
    let p: Vec<C> = (1..=n)
        .map(|k| {
            let t = PI * (2 * k - 1) as f64 / (2 * n) as f64;
            clean_real(C::new(-mu.sinh() * t.sin(), mu.cosh() * t.cos()))
        })
        .collect();
    let mut k = prod_neg(&p).re;
    if n.is_multiple_of(2) {
        k /= (1.0 + eps * eps).sqrt();
    }
    Zpk { z: vec![], p, k }
}

pub fn cheb2ap(n: usize, rs: f64) -> Zpk {
    let delta = 1.0 / (10f64.powf(0.1 * rs) - 1.0).sqrt();
    let mu = (1.0 / delta).asinh() / n as f64;
    let mut z = Vec::new();
    for m in (1..2 * n).step_by(2) {
        if n % 2 == 1 && m == n {
            continue; // the zero at infinity
        }
        let c = (m as f64 * PI / (2 * n) as f64).cos();
        z.push(C::new(0.0, 1.0 / c));
    }
    let p: Vec<C> = (1..=n)
        .map(|k| {
            let t = PI * (2 * k - 1) as f64 / (2 * n) as f64 + PI / 2.0;
            let q = C::new(mu.sinh() * t.cos(), mu.cosh() * t.sin());
            clean_real(C::new(1.0, 0.0) / q)
        })
        .collect();
    let k = (prod_neg(&p) / prod_neg(&z)).re;
    Zpk { z, p, k }
}

// ---- elliptic functions (Orfanidis) ----

/// Descending Landen moduli of k.
fn landen(k: f64) -> Vec<f64> {
    let mut v = Vec::new();
    let mut k = k;
    if k == 0.0 || k == 1.0 {
        return vec![k];
    }
    while k > 1e-16 && v.len() < 20 {
        k = (k / (1.0 + (1.0 - k * k).sqrt())).powi(2);
        v.push(k);
    }
    v
}

fn ellipk(k: f64) -> (f64, f64) {
    let kk = |k: f64| PI / 2.0 * landen(k).iter().map(|v| 1.0 + v).product::<f64>();
    (kk(k), kk((1.0 - k * k).sqrt()))
}

fn csin(z: C) -> C {
    C::new(z.re.sin() * z.im.cosh(), z.re.cos() * z.im.sinh())
}
fn ccos(z: C) -> C {
    C::new(z.re.cos() * z.im.cosh(), -z.re.sin() * z.im.sinh())
}
fn cacos(z: C) -> C {
    // acos z = -i ln(z + i sqrt(1 - z²))
    let one = C::new(1.0, 0.0);
    let w = (z + C::new(0.0, 1.0) * csqrt(one - z * z)).ln();
    C::new(w.im, -w.re)
}

/// Ascending Landen recursion from w = trig(u·π/2) at modulus 0.
fn landen_up(mut w: C, k: f64) -> C {
    for &v in landen(k).iter().rev() {
        w = scale(w, 1.0 + v) / (C::new(1.0, 0.0) + scale(w * w, v));
    }
    w
}
/// cd(uK, k)
fn cde(u: C, k: f64) -> C {
    landen_up(ccos(scale(u, PI / 2.0)), k)
}
/// sn(uK, k)
fn sne(u: C, k: f64) -> C {
    landen_up(csin(scale(u, PI / 2.0)), k)
}

fn srem(x: f64, y: f64) -> f64 {
    let z = x % y;
    if z.abs() > y / 2.0 { z - y * z.signum() } else { z }
}

/// u with cd(uK, k) = w.
fn acde(mut w: C, k: f64) -> C {
    let v = landen(k);
    let one = C::new(1.0, 0.0);
    for n in 0..v.len() {
        let v1 = if n == 0 { k } else { v[n - 1] };
        w = scale(w / (one + csqrt(one - scale(w * w, v1 * v1))), 2.0 / (1.0 + v[n]));
    }
    let u = scale(cacos(w), 2.0 / PI);
    let (kk, kp) = ellipk(k);
    let r = kp / kk;
    C::new(srem(u.re, 4.0), srem(u.im, 2.0 * r))
}
fn asne(w: C, k: f64) -> C {
    C::new(1.0, 0.0) - acde(w, k)
}

/// Solve the degree equation for the modulus k given order n and k1 = ε_p/ε_s.
fn ellipdeg(n: usize, k1: f64) -> f64 {
    let l = n / 2;
    let k1p = (1.0 - k1 * k1).sqrt();
    let mut kp = k1p.powi(n as i32);
    for i in 1..=l {
        let ui = (2 * i - 1) as f64 / n as f64;
        kp *= sne(C::new(ui, 0.0), k1p).re.powi(4);
    }
    (1.0 - kp * kp).sqrt()
}

pub fn ellipap(n: usize, rp: f64, rs: f64) -> Zpk {
    let ep = (10f64.powf(rp / 10.0) - 1.0).sqrt();
    let es = (10f64.powf(rs / 10.0) - 1.0).sqrt();
    let k1 = ep / es;
    let k = ellipdeg(n, k1);
    let l = n / 2;
    let i = C::new(0.0, 1.0);
    let v0 = (-i * asne(C::new(0.0, 1.0 / ep), k1)).re / n as f64;
    let (mut z, mut p) = (Vec::new(), Vec::new());
    for m in 1..=l {
        let ui = (2 * m - 1) as f64 / n as f64;
        let zeta = cde(C::new(ui, 0.0), k);
        let zz = i / scale(zeta, k);
        z.push(C::new(0.0, zz.im));
        z.push(C::new(0.0, -zz.im));
        let pp = i * cde(C::new(ui, -v0), k);
        p.push(pp);
        p.push(pp.conj());
    }
    if n % 2 == 1 {
        let p0 = i * sne(C::new(0.0, v0), k);
        p.push(C::new(p0.re, 0.0));
    }
    let h0 = if n.is_multiple_of(2) { 10f64.powf(-rp / 20.0) } else { 1.0 };
    let k = h0 * (prod_neg(&p) / prod_neg(&z)).re;
    Zpk { z, p, k }
}

// ---- frequency transformations ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Band {
    Low,
    High,
    Pass,
    Stop,
}

fn lp2lp(f: Zpk, w0: f64) -> Zpk {
    let d = f.p.len() as i32 - f.z.len() as i32;
    Zpk { z: f.z.iter().map(|&r| scale(r, w0)).collect(), p: f.p.iter().map(|&r| scale(r, w0)).collect(), k: f.k * w0.powi(d) }
}

fn lp2hp(f: Zpk, w0: f64) -> Zpk {
    let d = f.p.len() - f.z.len();
    let k = f.k * (prod_neg(&f.z) / prod_neg(&f.p)).re;
    let w = C::new(w0, 0.0);
    let mut z: Vec<C> = f.z.iter().map(|&r| w / r).collect();
    z.extend(std::iter::repeat_n(ZERO, d));
    Zpk { z, p: f.p.iter().map(|&r| w / r).collect(), k }
}

fn lp2bp(f: Zpk, w0: f64, bw: f64) -> Zpk {
    let d = f.p.len() - f.z.len();
    let split = |v: &[C]| {
        let mut out = Vec::with_capacity(2 * v.len());
        for &r in v {
            let t = scale(r, bw / 2.0);
            let s = csqrt(t * t - C::new(w0 * w0, 0.0));
            out.push(t + s);
            out.push(t - s);
        }
        out
    };
    let mut z = split(&f.z);
    z.extend(std::iter::repeat_n(ZERO, d));
    Zpk { z, p: split(&f.p), k: f.k * bw.powi(d as i32) }
}

fn lp2bs(f: Zpk, w0: f64, bw: f64) -> Zpk {
    let d = f.p.len() - f.z.len();
    let k = f.k * (prod_neg(&f.z) / prod_neg(&f.p)).re;
    let split = |v: &[C]| {
        let mut out = Vec::with_capacity(2 * v.len());
        for &r in v {
            let t = C::new(bw / 2.0, 0.0) / r;
            let s = csqrt(t * t - C::new(w0 * w0, 0.0));
            out.push(t + s);
            out.push(t - s);
        }
        out
    };
    let mut z = split(&f.z);
    for _ in 0..d {
        z.push(C::new(0.0, w0));
        z.push(C::new(0.0, -w0));
    }
    Zpk { z, p: split(&f.p), k }
}

/// Bilinear transform s = 2·fs·(z − 1)/(z + 1) in zero-pole-gain form.
pub fn bilinear_zpk(f: &Zpk, fs: f64) -> Zpk {
    let f2 = C::new(2.0 * fs, 0.0);
    let d = f.p.len().saturating_sub(f.z.len());
    let num = f.z.iter().fold(C::new(1.0, 0.0), |acc, &r| acc * (f2 - r));
    let den = f.p.iter().fold(C::new(1.0, 0.0), |acc, &r| acc * (f2 - r));
    let mut z: Vec<C> = f.z.iter().map(|&r| (f2 + r) / (f2 - r)).collect();
    z.extend(std::iter::repeat_n(C::new(-1.0, 0.0), d));
    Zpk { z, p: f.p.iter().map(|&r| (f2 + r) / (f2 - r)).collect(), k: f.k * (num / den).re }
}

/// Transform a normalized analog low-pass prototype into the requested filter.
pub fn transform(proto: Zpk, wn: &[f64], band: Band, analog: bool) -> Result<Zpk> {
    let warp = |w: f64| if analog { w } else { 4.0 * (PI * w / 2.0).tan() };
    let f = match band {
        Band::Low => lp2lp(proto, warp(wn[0])),
        Band::High => lp2hp(proto, warp(wn[0])),
        Band::Pass | Band::Stop => {
            let (u1, u2) = (warp(wn[0]), warp(wn[1]));
            let (w0, bw) = ((u1 * u2).sqrt(), u2 - u1);
            if band == Band::Pass { lp2bp(proto, w0, bw) } else { lp2bs(proto, w0, bw) }
        }
    };
    Ok(if analog { f } else { bilinear_zpk(&f, 2.0) })
}

/// Real polynomial coefficients `[b, a]` (b padded to the length of a).
pub fn zpk2tf(f: &Zpk) -> (Vec<f64>, Vec<f64>) {
    let mut b: Vec<f64> = cpoly(&f.z).iter().map(|c| c.re * f.k).collect();
    let a: Vec<f64> = cpoly(&f.p).iter().map(|c| c.re).collect();
    while b.len() < a.len() {
        b.insert(0, 0.0);
    }
    (b, a)
}

/// Shared argument handling of butter, cheby1, cheby2 and ellip: `nparams` numbers
/// (ripples) follow the order, then Wn and the options.
fn iir(name: &str, a: &[Value], nargout: usize, nparams: usize, proto: impl Fn(usize, &[f64]) -> Result<Zpk>) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most(name, 2 + nparams, nums.len())?;
    let n = super::count(arg(&nums, 0)?, "the filter order n")?;
    if n == 0 {
        return Err(Error::msg(format!("{name}: the order must be at least 1")));
    }
    let params: Vec<f64> = (1..=nparams).map(|i| arg(&nums, i)?.as_scalar()).collect::<Result<_>>()?;
    let wn = real_vec(arg(&nums, 1 + nparams)?, "the cutoff frequency Wn")?;
    let analog = opts.iter().any(|o| o == "s");
    let mut band = if wn.len() == 2 { Band::Pass } else { Band::Low };
    for o in &opts {
        band = match o.as_str() {
            "s" => continue,
            "low" => Band::Low,
            "high" => Band::High,
            "bandpass" => Band::Pass,
            "stop" | "bandstop" => Band::Stop,
            other => return Err(Error::msg(format!("{name}: unknown option \"{other}\"")).hint("use \"low\", \"high\", \"bandpass\", \"stop\" or \"s\" (analog)")),
        };
    }
    let want = if matches!(band, Band::Pass | Band::Stop) { 2 } else { 1 };
    if wn.len() != want {
        return Err(Error::msg(format!("{name}: {} filters need {want} cutoff frequenc{}, got {}", match band {
            Band::Low => "low-pass",
            Band::High => "high-pass",
            Band::Pass => "band-pass",
            Band::Stop => "band-stop",
        }, if want == 1 { "y" } else { "ies [w1 w2]" }, wn.len())));
    }
    if analog {
        if wn.iter().any(|&w| w <= 0.0) {
            return Err(Error::msg(format!("{name}: analog cutoff frequencies must be positive (rad/s)")));
        }
    } else if wn.iter().any(|&w| w <= 0.0 || w >= 1.0) {
        return Err(Error::msg(format!("{name}: cutoff frequencies must be between 0 and 1, where 1 is the Nyquist frequency"))
            .hint("divide a frequency in Hz by fs/2, e.g. butter(4, 100/(fs/2))"));
    }
    if want == 2 && wn[0] >= wn[1] {
        return Err(Error::msg(format!("{name}: band edges must be increasing, got [{} {}]", wn[0], wn[1])));
    }
    let f = transform(proto(n, &params)?, &wn, band, analog)?;
    zpk_outputs(&f, nargout)
}

fn zpk_outputs(f: &Zpk, nargout: usize) -> Result<Vec<Value>> {
    if nargout >= 3 {
        let z = CMat::from_c(f.z.len(), 1, f.z.iter().map(|&c| clean_real(c)).collect());
        let p = CMat::from_c(f.p.len(), 1, f.p.iter().map(|&c| clean_real(c)).collect());
        let z = if f.z.is_empty() { Value::Num(Matrix::zeros(0, 1)) } else { z.into_value() };
        return Ok(vec![z, p.into_value(), Value::scalar(f.k)]);
    }
    let (b, a) = zpk2tf(f);
    Ok(vec![row(b), row(a)])
}

fn positive(v: f64, what: &str) -> Result<f64> {
    if v > 0.0 && v.is_finite() { Ok(v) } else { Err(Error::msg(format!("{what} must be a positive number of dB, got {v}"))) }
}

/// `bilinear(b, a, fs [, fp])` or `bilinear(z, p, k, fs [, fp])`.
fn bilinear(a: &[Value]) -> Result<Vec<Value>> {
    // zero-pole-gain form when p is a column (as MATLAB decides), tf form for rows
    let zpk_form = a.len() >= 4 && arg(a, 1)?.size().1 == 1 && arg(a, 0)?.size().1 < 2;
    let (f, rest) = if zpk_form {
        let z = CMat::from_value(arg(a, 0)?)?.data;
        let p = CMat::from_value(arg(a, 1)?)?.data;
        (Zpk { z, p, k: arg(a, 2)?.as_scalar()? }, &a[3..])
    } else {
        let b = real_vec(arg(a, 0)?, "b")?;
        let den = real_vec(arg(a, 1)?, "a")?;
        let b = poly::trim(&b);
        let den = poly::trim(&den);
        if den == [0.0] {
            return Err(Error::msg("bilinear: the denominator must not be zero"));
        }
        let rz: Vec<C> = poly::roots(&b)?.into_iter().map(C::from).collect();
        let rp: Vec<C> = poly::roots(&den)?.into_iter().map(C::from).collect();
        (Zpk { z: rz, p: rp, k: b[0] / den[0] }, &a[2..])
    };
    let mut fs = arg(rest, 0)?.as_scalar()?;
    if let Some(fp) = rest.get(1) {
        let fp = fp.as_scalar()?;
        fs = PI * fp / (PI * fp / fs).tan();
    }
    if fs <= 0.0 {
        return Err(Error::msg("bilinear: the sample rate fs must be positive"));
    }
    if f.p.len() < f.z.len() {
        return Err(Error::msg("bilinear: the system must be proper (no more zeros than poles)"));
    }
    let d = bilinear_zpk(&f, fs);
    if zpk_form {
        return zpk_outputs(&d, 3);
    }
    let (b, a) = zpk2tf(&d);
    Ok(vec![row(b), row(a)])
}

/// `fir1(n, Wn, ftype, window, scaleopt)`.
fn fir1(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("fir1", 3, nums.len())?;
    let mut n = super::count(arg(&nums, 0)?, "the filter order n")?;
    let wn = real_vec(arg(&nums, 1)?, "the cutoff frequency Wn")?;
    if wn.is_empty() || wn.len() > 2 || wn.iter().any(|&w| w <= 0.0 || w >= 1.0) {
        return Err(Error::msg("fir1: Wn must be one or two frequencies between 0 and 1 (1 is the Nyquist frequency)"));
    }
    let mut band = if wn.len() == 2 { Band::Pass } else { Band::Low };
    let mut scaled = true;
    for o in &opts {
        match o.as_str() {
            "low" => band = Band::Low,
            "high" => band = Band::High,
            "bandpass" => band = Band::Pass,
            "stop" | "bandstop" => band = Band::Stop,
            "scale" => scaled = true,
            "noscale" => scaled = false,
            other => return Err(Error::msg(format!("fir1: unknown option \"{other}\""))),
        }
    }
    if (wn.len() == 2) != matches!(band, Band::Pass | Band::Stop) {
        return Err(Error::msg("fir1: band-pass and band-stop filters need Wn = [w1 w2]; low- and high-pass filters one frequency"));
    }
    if matches!(band, Band::High | Band::Stop) && n % 2 == 1 {
        n += 1;
        it.print(&format!("Warning: fir1: a high-pass or band-stop filter needs an even order; using order {n}\n"));
    }
    let win = match nums.get(2) {
        Some(w) if !is_default(Some(w)) => {
            let w = real_vec(w, "the window")?;
            if w.len() != n + 1 {
                return Err(Error::msg(format!("fir1: the window must have n + 1 = {} points, got {}", n + 1, w.len())));
            }
            w
        }
        _ => super::spectral::hamming(n + 1, false),
    };
    let m = n as f64 / 2.0;
    let sinc = |x: f64| if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
    let lp = |c: f64, k: usize| c * sinc(c * (k as f64 - m));
    let delta = |k: usize| if 2 * k == n { 1.0 } else { 0.0 };
    let h: Vec<f64> = (0..=n)
        .map(|k| {
            let ideal = match band {
                Band::Low => lp(wn[0], k),
                Band::High => delta(k) - lp(wn[0], k),
                Band::Pass => lp(wn[1], k) - lp(wn[0], k),
                Band::Stop => delta(k) - lp(wn[1], k) + lp(wn[0], k),
            };
            ideal * win[k]
        })
        .collect();
    let h = if scaled {
        // unit gain at the centre of the first pass band
        let f0 = match band {
            Band::Low | Band::Stop => 0.0,
            Band::High => 1.0,
            Band::Pass => (wn[0] + wn[1]) / 2.0,
        };
        let g = h.iter().enumerate().fold(ZERO, |acc, (k, &v)| acc + scale(C::new(0.0, -PI * f0 * k as f64).exp(), v)).abs();
        h.iter().map(|v| v / g).collect()
    } else {
        h
    };
    Ok(vec![row(h)])
}

/// Frequencies of `freqz`/`freqs`: a count or explicit values.
enum Freqs {
    Count(usize),
    Values(Vec<f64>),
}

fn freqs_arg(v: Option<&Value>, default: usize) -> Result<Freqs> {
    match v {
        None => Ok(Freqs::Count(default)),
        Some(v) if is_default(Some(v)) => Ok(Freqs::Count(default)),
        Some(v) => {
            let m = v.to_matrix()?;
            if m.is_scalar() {
                Ok(Freqs::Count(super::count(v, "the number of points")?.max(1)))
            } else {
                Ok(Freqs::Values(m.data.to_vec()))
            }
        }
    }
}

/// Σ c[k] e^{−iωk}
fn eval_zinv(c: &[f64], w: f64) -> C {
    c.iter().enumerate().fold(ZERO, |acc, (k, &v)| {
        let t = w * k as f64;
        acc + C::new(v * t.cos(), -v * t.sin())
    })
}

fn unwrap(ph: &mut [f64]) {
    for i in 1..ph.len() {
        let d = ph[i] - ph[i - 1];
        if d.abs() > PI {
            let k = (d / (2.0 * PI)).round();
            for v in ph[i..].iter_mut() {
                *v -= k * 2.0 * PI;
            }
        }
    }
}

fn response_figure(title: &str, x: Vec<f64>, h: &[C], xlabel: &str, xlog: bool, mag_db: bool) -> Figure {
    let mut ph: Vec<f64> = h.iter().map(|z| z.arg()).collect();
    unwrap(&mut ph);
    let mag: Vec<f64> = h.iter().map(|z| if mag_db { 20.0 * z.abs().log10() } else { z.abs() }).collect();
    let panel = |ylabel: &str, y: Vec<f64>, xl: Option<String>, ylog: bool| Figure {
        xlabel: xl,
        ylabel: Some(ylabel.into()),
        grid: true,
        xlog,
        ylog,
        series: vec![Series { x: x.clone(), y, label: None, kind: PlotKind::Line }],
        ..Default::default()
    };
    Figure {
        title: Some(title.into()),
        panels: vec![
            panel(if mag_db { "Magnitude (dB)" } else { "Magnitude" }, mag, None, !mag_db),
            panel("Phase (degrees)", ph.iter().map(|p| p.to_degrees()).collect(), Some(xlabel.into()), false),
        ],
        ..Default::default()
    }
}

/// `[h, w] = freqz(b, a, n | w, ["whole"], fs)`.
fn freqz(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("freqz", 4, nums.len())?;
    let whole = match opts.first().map(String::as_str) {
        None => false,
        Some("whole") => true,
        Some(o) => return Err(Error::msg(format!("freqz: unknown option \"{o}\"")).hint("the only option is \"whole\"")),
    };
    let b = real_vec(arg(&nums, 0)?, "b")?;
    let den = if is_default(nums.get(1)) { vec![1.0] } else { real_vec(&nums[1], "a")? };
    if den.first().is_none_or(|&d| d == 0.0) {
        return Err(Error::msg("freqz: a(1) must not be zero"));
    }
    let fs = match nums.get(3) {
        Some(v) => Some(v.as_scalar()?),
        None => None,
    };
    let span = if whole { 2.0 * PI } else { PI };
    let (w, f): (Vec<f64>, Vec<f64>) = match freqs_arg(nums.get(2), 512)? {
        Freqs::Count(n) => {
            let w: Vec<f64> = (0..n).map(|k| span * k as f64 / n as f64).collect();
            let f = match fs {
                Some(fs) => w.iter().map(|w| w * fs / (2.0 * PI)).collect(),
                None => w.clone(),
            };
            (w, f)
        }
        Freqs::Values(v) => match fs {
            Some(fs) => (v.iter().map(|f| 2.0 * PI * f / fs).collect(), v),
            None => (v.clone(), v),
        },
    };
    let h: Vec<C> = w.iter().map(|&w| eval_zinv(&b, w) / eval_zinv(&den, w)).collect();
    if nargout == 0 {
        let (x, xl) = match fs {
            Some(_) => (f, "Frequency (Hz)"),
            None => (w.iter().map(|w| w / PI).collect(), "Normalized frequency (×π rad/sample)"),
        };
        it.push_figure(response_figure("Frequency response", x, &h, xl, false, true));
        return Ok(vec![]);
    }
    Ok(vec![CMat::from_c(h.len(), 1, h).into_value(), col(f)])
}

/// `[h, w] = freqs(b, a, n | w)`: analog frequency response B(jω)/A(jω).
fn freqs(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let b = real_vec(arg(a, 0)?, "b")?;
    let den = real_vec(arg(a, 1)?, "a")?;
    let w = match freqs_arg(a.get(2), 200)? {
        Freqs::Values(v) => v,
        Freqs::Count(n) => {
            // a decade below the slowest to a decade above the fastest root
            let mut mags: Vec<f64> = poly::roots(&b)?.into_iter().chain(poly::roots(&den)?).map(|r| r.0.hypot(r.1)).filter(|m| *m > 0.0).collect();
            mags.sort_by(f64::total_cmp);
            let (lo, hi) = match (mags.first(), mags.last()) {
                (Some(&l), Some(&h)) => ((l / 10.0).log10().floor(), (h * 10.0).log10().ceil()),
                _ => (-1.0, 1.0),
            };
            let hi = if hi <= lo { lo + 2.0 } else { hi };
            (0..n).map(|k| 10f64.powf(lo + (hi - lo) * k as f64 / (n.max(2) - 1) as f64)).collect()
        }
    };
    let h: Vec<C> = w.iter().map(|&w| poly::polyval(&b, C::new(0.0, w)) / poly::polyval(&den, C::new(0.0, w))).collect();
    if nargout == 0 {
        it.push_figure(response_figure("Frequency response", w, &h, "Frequency (rad/s)", true, false));
        return Ok(vec![]);
    }
    Ok(vec![CMat::from_c(h.len(), 1, h).into_value(), col(w)])
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "butter",
        "[b, a] = butter(n, Wn) — Butterworth filter of order n with cutoff Wn (0 < Wn < 1, 1 = Nyquist).\n  butter(n, Wn, \"high\"); butter(n, [w1 w2]) band pass (order 2n), butter(n, [w1 w2], \"stop\");\n  butter(..., \"s\") analog filter with Wn in rad/s; [z, p, k] = butter(...) zeros, poles and gain.",
        |_, a, nargout| iir("butter", &a, nargout, 0, |n, _| Ok(buttap(n))),
    );
    it.register(
        "cheby1",
        "[b, a] = cheby1(n, Rp, Wn) — Chebyshev type I filter: Rp dB of pass band ripple, steeper than Butterworth.\n  Options and outputs as for butter: \"high\", \"stop\", [w1 w2], \"s\", [z, p, k].",
        |_, a, nargout| iir("cheby1", &a, nargout, 1, |n, p| Ok(cheb1ap(n, positive(p[0], "the pass band ripple Rp")?))),
    );
    it.register(
        "cheby2",
        "[b, a] = cheby2(n, Rs, Wn) — Chebyshev type II filter: flat pass band, stop band Rs dB down from Wn on.\n  Options and outputs as for butter: \"high\", \"stop\", [w1 w2], \"s\", [z, p, k].",
        |_, a, nargout| iir("cheby2", &a, nargout, 1, |n, p| Ok(cheb2ap(n, positive(p[0], "the stop band attenuation Rs")?))),
    );
    it.register(
        "ellip",
        "[b, a] = ellip(n, Rp, Rs, Wn) — elliptic (Cauer) filter: Rp dB pass band ripple, Rs dB stop band attenuation,\n  the steepest transition for its order. Options and outputs as for butter.",
        |_, a, nargout| {
            iir("ellip", &a, nargout, 2, |n, p| {
                let (rp, rs) = (positive(p[0], "the pass band ripple Rp")?, positive(p[1], "the stop band attenuation Rs")?);
                if rs <= rp {
                    return Err(Error::msg("ellip: the stop band attenuation Rs must be larger than the pass band ripple Rp"));
                }
                Ok(ellipap(n, rp, rs))
            })
        },
    );
    it.register(
        "bilinear",
        "[bd, ad] = bilinear(b, a, fs) — analog to digital with the bilinear (Tustin) transform s = 2·fs·(z−1)/(z+1).\n  [zd, pd, kd] = bilinear(z, p, k, fs); a last argument fp prewarps so that frequency fp (Hz) matches exactly.",
        |_, a, _| bilinear(&a),
    );
    it.register(
        "fir1",
        "b = fir1(n, Wn) — windowed-sinc FIR low-pass filter of order n (n + 1 taps), Hamming window by default.\n  fir1(n, Wn, \"high\"), fir1(n, [w1 w2]) band pass, fir1(n, [w1 w2], \"stop\"); fir1(n, Wn, window)\n  with an n+1 point window; \"noscale\" skips normalizing the pass band gain to 1.",
        |it, a, _| fir1(it, &a),
    );
    it.register(
        "freqz",
        "[h, w] = freqz(b, a, n) — frequency response of a digital filter at n points (default 512) from 0 to π rad/sample.\n  freqz(b, a, w) at given frequencies; freqz(b, a, n, \"whole\") up to 2π; freqz(b, a, n, fs) with f in Hz.\n  Without outputs it plots magnitude (dB) and phase.",
        |it, a, nargout| freqz(it, &a, nargout),
    );
    it.register(
        "freqs",
        "[h, w] = freqs(b, a, w) — frequency response B(jω)/A(jω) of an analog filter (coefficients highest power first).\n  freqs(b, a, n) picks n frequencies (default 200); without outputs it plots magnitude and phase.",
        |it, a, nargout| freqs(it, &a, nargout),
    );
}
