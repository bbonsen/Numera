//! Frequency-response data models (`frd`): a complex p×m response at each of a list of
//! frequencies. They combine with each other and with LTI systems point by point (the LTI
//! system is evaluated at the data's frequencies), plot like any system, and `tfest` fits a
//! transfer function to them.

#![allow(clippy::needless_range_loop)]

use super::la;
use super::lti::{Lti, Model};
use super::poly::{self, C};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

#[derive(Clone, Debug, PartialEq)]
pub struct Frd {
    /// frequencies in rad/s, increasing
    pub w: Vec<f64>,
    /// response at each frequency: real and imaginary parts, each p×m
    pub re: Vec<Matrix>,
    pub im: Vec<Matrix>,
}

impl Frd {
    pub fn io(&self) -> (usize, usize) {
        (self.re[0].rows, self.re[0].cols)
    }
    pub fn at(&self, k: usize, i: usize, j: usize) -> C {
        C::new(self.re[k].get(i, j), self.im[k].get(i, j))
    }
    /// Response of entry (i, j) at w by interpolating log magnitude and unwrapped phase in log ω;
    /// NaN outside the measured range.
    pub fn interp(&self, i: usize, j: usize, w: f64) -> C {
        let n = self.w.len();
        if n == 1 {
            return if (w - self.w[0]).abs() <= 1e-12 * w.abs().max(1.0) { self.at(0, i, j) } else { C::new(f64::NAN, f64::NAN) };
        }
        let tol = 1e-12 * self.w[n - 1].abs().max(1.0);
        if w < self.w[0] - tol || w > self.w[n - 1] + tol || w.is_nan() {
            return C::new(f64::NAN, f64::NAN);
        }
        let k = match self.w.iter().position(|x| *x >= w) {
            Some(0) => return self.at(0, i, j),
            Some(k) => k,
            None => return self.at(n - 1, i, j),
        };
        let (a, b) = (self.at(k - 1, i, j), self.at(k, i, j));
        // log magnitude and phase are smooth in log ω for rational responses
        let t = if self.w[k - 1] > 0.0 { (w.ln() - self.w[k - 1].ln()) / (self.w[k].ln() - self.w[k - 1].ln()) } else { (w - self.w[k - 1]) / (self.w[k] - self.w[k - 1]) };
        let (ma, mb) = (a.abs(), b.abs());
        let (pa, mut pb) = (a.arg(), b.arg());
        while pb - pa > std::f64::consts::PI {
            pb -= 2.0 * std::f64::consts::PI;
        }
        while pb - pa < -std::f64::consts::PI {
            pb += 2.0 * std::f64::consts::PI;
        }
        let m = if ma > 0.0 && mb > 0.0 { (ma.ln() + t * (mb.ln() - ma.ln())).exp() } else { ma + t * (mb - ma) };
        let p = pa + t * (pb - pa);
        C::new(m * p.cos(), m * p.sin())
    }
    /// Unwrapped phase of entry (i, j) at the data points (degrees).
    pub fn phases(&self, i: usize, j: usize) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::with_capacity(self.w.len());
        for k in 0..self.w.len() {
            let mut p = self.at(k, i, j).arg().to_degrees();
            if let Some(&prev) = out.last() {
                p -= 360.0 * ((p - prev) / 360.0).round();
            }
            out.push(p);
        }
        out
    }
    /// (magnitude, phase in degrees) at w, the phase continuous along the data (`ph` from `phases`).
    pub fn mag_phase(&self, ph: &[f64], w: f64) -> (f64, f64) {
        let h = self.interp(0, 0, w);
        let n = self.w.len();
        let k = match self.w.iter().position(|x| *x >= w) {
            Some(0) => return (h.abs(), ph[0]),
            Some(k) => k,
            None => return (h.abs(), ph[n - 1]),
        };
        let t = if self.w[k - 1] > 0.0 { (w.ln() - self.w[k - 1].ln()) / (self.w[k].ln() - self.w[k - 1].ln()) } else { (w - self.w[k - 1]) / (self.w[k] - self.w[k - 1]) };
        (h.abs(), ph[k - 1] + t * (ph[k] - ph[k - 1]))
    }
    pub fn matrix_at(&self, w: f64) -> (Matrix, Matrix) {
        if let Some(k) = self.w.iter().position(|x| (x - w).abs() <= 1e-12 * w.abs().max(1.0)) {
            return (self.re[k].clone(), self.im[k].clone());
        }
        let (p, m) = self.io();
        let (mut re, mut im) = (Matrix::zeros(p, m), Matrix::zeros(p, m));
        for i in 0..p {
            for j in 0..m {
                let v = self.interp(i, j, w);
                re.set(i, j, v.re);
                im.set(i, j, v.im);
            }
        }
        (re, im)
    }
}

pub fn new(w: Vec<f64>, re: Vec<Matrix>, im: Vec<Matrix>, ts: f64) -> Result<Lti> {
    if w.is_empty() {
        return Err(Error::msg("an frd model needs at least one frequency"));
    }
    if w.len() != re.len() {
        return Err(Error::msg(format!("{} frequencies but {} responses", w.len(), re.len())));
    }
    if w.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return Err(Error::msg("frd frequencies must be finite and not negative (rad/s)"));
    }
    if ts > 0.0 && w.iter().any(|x| *x > std::f64::consts::PI / ts * (1.0 + 1e-9)) {
        return Err(Error::msg("a discrete frd model cannot have frequencies above the Nyquist frequency π/Ts"));
    }
    let (p, m) = (re[0].rows, re[0].cols);
    if re.iter().chain(&im).any(|x| x.rows != p || x.cols != m) {
        return Err(Error::msg("every frd response must have the same size"));
    }
    // sort by frequency
    let mut idx: Vec<usize> = (0..w.len()).collect();
    idx.sort_by(|a, b| w[*a].total_cmp(&w[*b]));
    if idx.windows(2).any(|p| w[p[0]] == w[p[1]]) {
        return Err(Error::msg("frd frequencies must be distinct"));
    }
    let f = Frd { w: idx.iter().map(|&k| w[k]).collect(), re: idx.iter().map(|&k| re[k].clone()).collect(), im: idx.iter().map(|&k| im[k].clone()).collect() };
    Ok(Lti { model: Model::Frd(Box::new(f)), ts, in_delay: Vec::new(), out_delay: Vec::new(), noise: None, io_delay: Vec::new() })
}

pub fn data(g: &Lti) -> Option<&Frd> {
    match &g.model {
        Model::Frd(f) => Some(f),
        _ => None,
    }
}

/// The response of an LTI system at the frequencies w, as an frd model.
pub fn from_sys(g: &Lti, w: &[f64]) -> Result<Lti> {
    if let Some(f) = data(g) {
        return resample(g, f, w);
    }
    if g.is_unc() {
        return Err(Error::msg("frd of an uncertain system is not supported").hint("use frd(G.NominalValue, w) or frd(usample(G), w)"));
    }
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for &x in w {
        let (r, i) = super::analysis::freq_matrix(g, x)?;
        re.push(r);
        im.push(i);
    }
    new(w.to_vec(), re, im, g.ts)
}

fn resample(g: &Lti, f: &Frd, w: &[f64]) -> Result<Lti> {
    let (lo, hi) = (f.w[0], f.w[f.w.len() - 1]);
    if w.iter().any(|x| *x < lo * (1.0 - 1e-12) || *x > hi * (1.0 + 1e-12)) {
        return Err(Error::msg(format!("the frd data covers {} to {} rad/s; it cannot be evaluated outside that range", super::lti::fmt_c(lo), super::lti::fmt_c(hi))));
    }
    let (re, im) = w.iter().map(|&x| f.matrix_at(x)).unzip();
    new(w.to_vec(), re, im, g.ts)
}

/// Both operands as frd data on a common frequency grid.
fn pair(g1: &Lti, g2: &Lti) -> Result<(Frd, Frd, f64)> {
    let ts = match (g1.ts, g2.ts) {
        (a, b) if a == b => a,
        (a, b) if data(g1).is_none() && g1.is_static() => b.max(a * 0.0 + b),
        (a, _) if data(g2).is_none() && g2.is_static() => a,
        _ => return Err(Error::msg("cannot combine systems with different sample times")),
    };
    let w = match (data(g1), data(g2)) {
        (Some(a), Some(b)) => {
            if a.w.len() != b.w.len() || a.w.iter().zip(&b.w).any(|(x, y)| (x - y).abs() > 1e-9 * x.abs().max(1.0)) {
                return Err(Error::msg("the two frd models have different frequencies").hint("resample one onto the other's grid with frd(G, w)"));
            }
            a.w.clone()
        }
        (Some(a), None) => a.w.clone(),
        (None, Some(b)) => b.w.clone(),
        (None, None) => return Err(Error::msg("internal: no frd operand")),
    };
    let f1 = from_sys(g1, &w)?;
    let f2 = from_sys(g2, &w)?;
    Ok((data(&f1).cloned().unwrap(), data(&f2).cloned().unwrap(), ts))
}

// complex matrices as (re, im)
fn cmul(a: &(Matrix, Matrix), b: &(Matrix, Matrix)) -> Result<(Matrix, Matrix)> {
    let re = la::sub(&la::mm(&a.0, &b.0)?, &la::mm(&a.1, &b.1)?);
    let im = la::add(&la::mm(&a.0, &b.1)?, &la::mm(&a.1, &b.0)?);
    Ok((re, im))
}
fn csolve(a: &(Matrix, Matrix), b: &(Matrix, Matrix)) -> Result<(Matrix, Matrix)> {
    // [[Ar, -Ai], [Ai, Ar]] [Xr; Xi] = [Br; Bi]
    let n = a.0.rows;
    let big = la::blocks(&[&[&a.0, &la::scale(&a.1, -1.0)], &[&a.1, &a.0]]);
    let rhs = la::blocks(&[&[&b.0], &[&b.1]]);
    match la::solve(&big, &rhs) {
        Ok(x) => Ok((la::part(&x, 0, n, 0, b.0.cols), la::part(&x, n, 2 * n, 0, b.0.cols))),
        Err(_) => Ok((Matrix::filled(n, b.0.cols, f64::INFINITY), Matrix::filled(n, b.0.cols, f64::INFINITY))),
    }
}

fn pointwise(f1: &Frd, f2: &Frd, ts: f64, op: impl Fn((Matrix, Matrix), (Matrix, Matrix)) -> Result<(Matrix, Matrix)>) -> Result<Lti> {
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for k in 0..f1.w.len() {
        let (r, i) = op((f1.re[k].clone(), f1.im[k].clone()), (f2.re[k].clone(), f2.im[k].clone()))?;
        re.push(r);
        im.push(i);
    }
    new(f1.w.clone(), re, im, ts)
}

/// g2 · g1
pub fn series(g1: &Lti, g2: &Lti) -> Result<Lti> {
    let (f1, f2, ts) = pair(g1, g2)?;
    if f2.io().1 != f1.io().0 {
        return Err(Error::msg(format!("series: the first system has {} outputs but the second has {} inputs", f1.io().0, f2.io().1)));
    }
    pointwise(&f1, &f2, ts, |a, b| cmul(&b, &a))
}

pub fn parallel(g1: &Lti, g2: &Lti, sign: f64) -> Result<Lti> {
    let (f1, f2, ts) = pair(g1, g2)?;
    if f1.io() != f2.io() {
        return Err(Error::msg("parallel: the systems must have the same numbers of inputs and outputs"));
    }
    pointwise(&f1, &f2, ts, |a, b| Ok((la::add(&a.0, &la::scale(&b.0, sign)), la::add(&a.1, &la::scale(&b.1, sign)))))
}

/// (I - sign·G H)⁻¹ G
pub fn feedback(g: &Lti, h: &Lti, sign: f64) -> Result<Lti> {
    let (f1, f2, ts) = pair(g, h)?;
    let (p, m) = f1.io();
    if f2.io() != (m, p) {
        return Err(Error::msg(format!("feedback: the feedback path must be {m}×{p} for a {p}×{m} forward path")));
    }
    pointwise(&f1, &f2, ts, |a, b| {
        let gh = cmul(&a, &b)?;
        let lhs = (la::sub(&la::eye(p), &la::scale(&gh.0, sign)), la::scale(&gh.1, -sign));
        csolve(&lhs, &a)
    })
}

pub fn inverse(g: &Lti) -> Result<Lti> {
    let f = data(g).ok_or_else(|| Error::msg("internal: not frd"))?;
    let (p, m) = f.io();
    if p != m {
        return Err(Error::msg("only a square frd model can be inverted"));
    }
    pointwise(f, f, g.ts, |a, _| csolve(&a, &(la::eye(p), Matrix::zeros(p, p))))
}

pub fn index(g: &Lti, rows: &[usize], cols: &[usize]) -> Result<Lti> {
    let f = data(g).ok_or_else(|| Error::msg("internal: not frd"))?;
    let pick = |x: &Matrix| {
        let mut out = Matrix::zeros(rows.len(), cols.len());
        for (a, &r) in rows.iter().enumerate() {
            for (b, &c) in cols.iter().enumerate() {
                out.set(a, b, x.get(r, c));
            }
        }
        out
    };
    new(f.w.clone(), f.re.iter().map(pick).collect(), f.im.iter().map(pick).collect(), g.ts)
}

/// [G11 G12; G21 G22] with frd blocks (other blocks are evaluated on the frd grid).
pub fn concat(blocks: &[Vec<Lti>]) -> Result<Lti> {
    let first = blocks.iter().flatten().find(|g| data(g).is_some()).ok_or_else(|| Error::msg("internal: no frd block"))?;
    let w = data(first).unwrap().w.clone();
    let ts = first.ts;
    let mut rows = Vec::new();
    for row in blocks {
        let mut fs = Vec::new();
        for g in row {
            if g.ts != ts && !g.is_static() {
                return Err(Error::msg("cannot combine systems with different sample times"));
            }
            let fg = from_sys(g, &w)?;
            if let Some(d) = data(g) {
                if d.w.len() != w.len() || d.w.iter().zip(&w).any(|(x, y)| (x - y).abs() > 1e-9 * x.abs().max(1.0)) {
                    return Err(Error::msg("the frd models have different frequencies").hint("resample them onto one grid with frd(G, w)"));
                }
            }
            fs.push(data(&fg).cloned().unwrap());
        }
        rows.push(fs);
    }
    let (mut re, mut im) = (Vec::new(), Vec::new());
    for k in 0..w.len() {
        let join = |part: &dyn Fn(&Frd) -> &Matrix| -> Result<Matrix> {
            let row_blocks: Vec<Matrix> = rows
                .iter()
                .map(|r| {
                    let h = r[0].io().0;
                    if r.iter().any(|f| f.io().0 != h) {
                        return Err(Error::msg("blocks in a row must have the same number of outputs"));
                    }
                    let refs: Vec<&Matrix> = r.iter().map(part).collect();
                    Ok(la::blocks(&[&refs]))
                })
                .collect::<Result<_>>()?;
            let wdt = row_blocks[0].cols;
            if row_blocks.iter().any(|b| b.cols != wdt) {
                return Err(Error::msg("block rows must have the same number of inputs"));
            }
            let refs: Vec<Vec<&Matrix>> = row_blocks.iter().map(|b| vec![b]).collect();
            let slices: Vec<&[&Matrix]> = refs.iter().map(|v| v.as_slice()).collect();
            Ok(la::blocks(&slices))
        };
        re.push(join(&|f: &Frd| &f.re[k])?);
        im.push(join(&|f: &Frd| &f.im[k])?);
    }
    new(w, re, im, ts)
}

pub fn display(f: &Frd, ts: f64, name: &str) -> String {
    let (p, m) = f.io();
    let n = f.w.len();
    let fmt = super::lti::fmt_c;
    let mut s = format!(
        "{name} = frequency-response data: {n} frequencies from {} to {} rad/s, {p} output{} × {m} input{}{}\n",
        fmt(f.w[0]),
        fmt(f.w[n - 1]),
        if p == 1 { "" } else { "s" },
        if m == 1 { "" } else { "s" },
        if ts > 0.0 { format!(" (discrete, Ts = {})", fmt(ts)) } else { String::new() }
    );
    if p == 1 && m == 1 {
        let show: Vec<usize> = if n <= 8 { (0..n).collect() } else { vec![0, 1, 2, usize::MAX, n - 3, n - 2, n - 1] };
        s.push_str("    frequency [rad/s]   response\n");
        for k in show {
            if k == usize::MAX {
                s.push_str("    ...\n");
                continue;
            }
            s.push_str(&format!("    {:<19} {}\n", fmt(f.w[k]), crate::complex::fmt_complex(f.re[k].get(0, 0), f.im[k].get(0, 0))));
        }
    }
    s.push_str(&format!("  ({name}.ResponseData and {name}.Frequency hold the data; tfest({name}, np) fits a model)\n"));
    s
}

// ------------------------------------------------------------ fitting a transfer function

/// Fit G = B/A (A monic of degree np, B of degree nz) to SISO frequency data, continuous
/// (s = jω) or discrete (z = e^{jωT}): Sanathanan–Koerner iterations, unstable poles
/// reflected, then Levenberg–Marquardt on the complex error. Returns the model and the fit (%).
pub fn tfest(g: &Lti, np: usize, nz: usize) -> Result<(Lti, f64)> {
    let f = data(g).ok_or_else(|| Error::msg("internal: not frd"))?;
    if f.io() != (1, 1) {
        return Err(Error::msg("tfest of frd data needs a single-input single-output response").hint("fit each channel: tfest(G(i, j), np)"));
    }
    if nz > np {
        return Err(Error::msg("tfest needs no more zeros than poles (a proper model)"));
    }
    let ts = g.ts;
    let pts: Vec<(f64, C)> = f.w.iter().enumerate().filter(|(_, w)| **w > 0.0 || ts > 0.0).map(|(k, &w)| (w, f.at(k, 0, 0))).collect();
    let npar = np + nz + 1;
    if 2 * pts.len() < npar {
        return Err(Error::msg(format!("tfest needs at least {} frequencies for {np} poles and {nz} zeros", npar.div_ceil(2))));
    }
    if pts.iter().any(|(_, h)| !h.re.is_finite() || !h.im.is_finite()) {
        return Err(Error::msg("the frd data contains Inf or NaN"));
    }
    // normalized variable: s/ws (continuous) keeps the powers of s well scaled
    let wsc = if ts > 0.0 { 1.0 } else { (pts.iter().map(|p| p.0.ln()).sum::<f64>() / pts.len() as f64).exp() };
    let var = |w: f64| if ts > 0.0 { C::new(0.0, w * ts).exp() } else { C::new(0.0, w / wsc) };
    let xs: Vec<C> = pts.iter().map(|p| var(p.0)).collect();
    let hs: Vec<C> = pts.iter().map(|p| p.1).collect();
    let powers = |x: C, n: usize| -> Vec<C> {
        let mut v = vec![C::new(1.0, 0.0)];
        for i in 1..=n {
            v.push(v[i - 1] * x);
        }
        v
    };
    let xp: Vec<Vec<C>> = xs.iter().map(|&x| powers(x, np)).collect();
    // coefficient vectors lowest power first: a (np, monic leading 1 implied), b (nz + 1)
    let eval_a = |a: &[f64], k: usize| -> C {
        let mut v = xp[k][np];
        for i in 0..np {
            v = v + xp[k][i] * C::new(a[i], 0.0);
        }
        v
    };
    let eval_b = |b: &[f64], k: usize| -> C {
        let mut v = C::new(0.0, 0.0);
        for i in 0..=nz {
            v = v + xp[k][i] * C::new(b[i], 0.0);
        }
        v
    };
    let solve_ls = |rows: Vec<Vec<f64>>, rhs: Vec<f64>, ncol: usize| -> Result<Vec<f64>> {
        let a = Matrix::new(rows.len(), ncol, (0..ncol).flat_map(|j| rows.iter().map(move |r| r[j])).collect::<Vec<f64>>());
        let b = Matrix::new(rhs.len(), 1, rhs);
        Ok(a.solve(&b).map_err(|_| Error::msg("tfest: the frequency data do not determine a model of this order").hint("use fewer poles or zeros, or more frequencies"))?.data.to_vec())
    };
    // SK iterations: minimize Σ |B(x) - H (A(x) - x^np) - H x^np|² / |A_prev(x)|²
    let mut a = vec![0.0; np];
    let mut b = vec![0.0; nz + 1];
    let mut wts = vec![1.0; xs.len()];
    for _ in 0..30 {
        let mut rows = Vec::new();
        let mut rhs = Vec::new();
        for k in 0..xs.len() {
            let wk = wts[k];
            let h = hs[k];
            let mut rr = Vec::with_capacity(npar);
            let mut ri = Vec::with_capacity(npar);
            for i in 0..np {
                let v = -(h * xp[k][i]);
                rr.push(v.re * wk);
                ri.push(v.im * wk);
            }
            for i in 0..=nz {
                rr.push(xp[k][i].re * wk);
                ri.push(xp[k][i].im * wk);
            }
            let t = h * xp[k][np];
            rows.push(rr);
            rhs.push(t.re * wk);
            rows.push(ri);
            rhs.push(t.im * wk);
        }
        let th = solve_ls(rows, rhs, npar)?;
        let (na, nb) = (th[..np].to_vec(), th[np..].to_vec());
        let change = na.iter().zip(&a).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        a = na;
        b = nb;
        for k in 0..xs.len() {
            wts[k] = 1.0 / eval_a(&a, k).abs().max(1e-12);
        }
        if change < 1e-10 {
            break;
        }
    }
    let refit_b = |a: &[f64]| -> Result<Vec<f64>> {
        let mut rows = Vec::new();
        let mut rhs = Vec::new();
        for k in 0..xs.len() {
            let av = eval_a(a, k);
            let wk = 1.0 / av.abs().max(1e-12);
            let t = hs[k] * av;
            rows.push((0..=nz).map(|i| xp[k][i].re * wk).collect());
            rhs.push(t.re * wk);
            rows.push((0..=nz).map(|i| xp[k][i].im * wk).collect());
            rhs.push(t.im * wk);
        }
        solve_ls(rows, rhs, nz + 1)
    };
    let monic_high = |a: &[f64]| -> Vec<f64> {
        let mut v = vec![1.0];
        v.extend(a.iter().rev());
        v
    };
    let stabilize = |a: &[f64]| -> Result<Vec<f64>> {
        let r = poly::roots(&monic_high(a))?;
        let r: Vec<(f64, f64)> = r
            .into_iter()
            .map(|(re, im)| {
                if ts > 0.0 {
                    let m = re.hypot(im);
                    if m > 1.0 { (re / (m * m), im / (m * m)) } else { (re, im) }
                } else if re > 0.0 {
                    (-re, im)
                } else {
                    (re, im)
                }
            })
            .collect();
        let p = poly::from_roots(&r);
        Ok(p[1..].iter().rev().copied().collect())
    };
    let is_stable = |a: &[f64]| -> bool {
        poly::roots(&monic_high(a)).map(|r| r.iter().all(|&(re, im)| if ts > 0.0 { re.hypot(im) < 1.0 } else { re < 0.0 })).unwrap_or(false)
    };
    if np > 0 && !is_stable(&a) {
        a = stabilize(&a)?;
        b = refit_b(&a)?;
    }
    // Levenberg–Marquardt on r_k = H_k - B/A (real and imaginary parts)
    let resid = |th: &[f64]| -> Vec<f64> {
        let mut r = Vec::with_capacity(2 * xs.len());
        for k in 0..xs.len() {
            let e = hs[k] - eval_b(&th[np..], k) / eval_a(&th[..np], k);
            r.push(e.re);
            r.push(e.im);
        }
        r
    };
    let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    let mut th: Vec<f64> = a.iter().chain(&b).copied().collect();
    let mut r = resid(&th);
    let mut c = cost(&r);
    let mut lam = 1e-3;
    for _ in 0..200 {
        let mut jac = vec![vec![0.0; npar]; r.len()];
        for j in 0..npar {
            let h = 1e-7 * th[j].abs().max(1e-4);
            let mut t2 = th.clone();
            t2[j] += h;
            let r2 = resid(&t2);
            for i in 0..r.len() {
                jac[i][j] = (r2[i] - r[i]) / h;
            }
        }
        let mut jtj = Matrix::zeros(npar, npar);
        let mut jtr = Matrix::zeros(npar, 1);
        for i in 0..r.len() {
            for p in 0..npar {
                jtr.set(p, 0, jtr.get(p, 0) - jac[i][p] * r[i]);
                for q in 0..npar {
                    jtj.set(p, q, jtj.get(p, q) + jac[i][p] * jac[i][q]);
                }
            }
        }
        let mut improved = false;
        for _ in 0..12 {
            let mut m = jtj.clone();
            for p in 0..npar {
                m.set(p, p, m.get(p, p) * (1.0 + lam) + 1e-14);
            }
            let Ok(step) = la::solve(&m, &jtr) else {
                lam *= 10.0;
                continue;
            };
            let t2: Vec<f64> = th.iter().zip(&step.data).map(|(x, d)| x + d).collect();
            if np > 0 && !is_stable(&t2[..np]) {
                lam *= 10.0;
                continue;
            }
            let r2 = resid(&t2);
            let c2 = cost(&r2);
            if c2.is_finite() && c2 < c {
                let rel = (c - c2) / c.max(1e-300);
                th = t2;
                r = r2;
                c = c2;
                lam = (lam / 3.0).max(1e-12);
                improved = rel > 1e-12;
                break;
            }
            lam *= 10.0;
        }
        if !improved {
            break;
        }
    }
    // back to the physical variable: x = s/wsc ⇒ coefficient of s^i is c_i / wsc^i, then make A monic
    let (a, b) = (&th[..np], &th[np..]);
    let mut den: Vec<f64> = monic_high(a);
    let mut num: Vec<f64> = b.iter().rev().copied().collect();
    if ts == 0.0 {
        for (i, v) in den.iter_mut().enumerate() {
            *v /= wsc.powi((np - i) as i32);
        }
        for (i, v) in num.iter_mut().enumerate() {
            *v /= wsc.powi((nz - i) as i32);
        }
        let lead = den[0];
        den.iter_mut().for_each(|v| *v /= lead);
        num.iter_mut().for_each(|v| *v /= lead);
    } else {
        // in z: B(z)/A(z) with B of degree nz, A of degree np, as written
    }
    let model = Lti::tf(&num, &den, ts)?;
    let mean = hs.iter().fold(C::new(0.0, 0.0), |s, h| s + *h) / C::new(hs.len() as f64, 0.0);
    let den_norm: f64 = hs.iter().map(|h| (*h - mean).abs().powi(2)).sum::<f64>().sqrt();
    let fit = 100.0 * (1.0 - c.sqrt() / den_norm.max(1e-300));
    Ok((model, fit))
}
