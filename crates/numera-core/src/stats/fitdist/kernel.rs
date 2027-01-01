//! Kernel distributions (`fitdist(x, "Kernel")`) and truncated distributions (`truncate`).
//!
//! A [`Law`] is what `pdf`, `cdf`, `icdf`, `random`, `mean` and `var` evaluate: a parametric
//! distribution or a kernel density, optionally truncated to an interval.
//!
//! The kernels have unit variance, as MATLAB's: the box kernel is uniform on ±√3, the
//! triangle kernel reaches ±√6 and the Epanechnikov kernel ±√5. The default bandwidth is
//! Silverman's rule with a robust spread, σ·(4/(3n))^(1/5) with σ = MAD/0.6745 (MATLAB's
//! ksdensity rule). Positive or bounded support works on log(x) or log((x − L)/(U − x)),
//! where the bandwidth is chosen and the kernels are placed; the density is mapped back.

use super::{Dist, Fam};
use crate::error::{Error, Result};
use crate::everyday_numeric::{std_normal, uniform};
use crate::interp::Interpreter;
use crate::numeric::quad::integrate;
use crate::stats::dist::normcdf;
use std::f64::consts::PI;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Normal,
    Box,
    Triangle,
    Epanechnikov,
}

impl Shape {
    pub(super) fn parse(s: &str) -> Result<Shape> {
        Ok(match s.to_lowercase().as_str() {
            "normal" => Shape::Normal,
            "box" => Shape::Box,
            "triangle" => Shape::Triangle,
            "epanechnikov" => Shape::Epanechnikov,
            other => return Err(Error::msg(format!("unknown kernel \"{other}\"")).hint("kernels: \"normal\", \"box\", \"triangle\", \"epanechnikov\"")),
        })
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Shape::Normal => "normal",
            Shape::Box => "box",
            Shape::Triangle => "triangle",
            Shape::Epanechnikov => "epanechnikov",
        }
    }
    /// Half the width of the kernel (infinite for the normal kernel).
    fn reach(self) -> f64 {
        match self {
            Shape::Normal => f64::INFINITY,
            Shape::Box => 3f64.sqrt(),
            Shape::Triangle => 6f64.sqrt(),
            Shape::Epanechnikov => 5f64.sqrt(),
        }
    }
    fn pdf(self, z: f64) -> f64 {
        let a = self.reach();
        match self {
            Shape::Normal => (-0.5 * z * z).exp() / (2.0 * PI).sqrt(),
            _ if z.abs() > a => 0.0,
            Shape::Box => 0.5 / a,
            Shape::Triangle => (1.0 - z.abs() / a) / a,
            Shape::Epanechnikov => 0.75 * (1.0 - z * z / (a * a)) / a,
        }
    }
    fn cdf(self, z: f64) -> f64 {
        let a = self.reach();
        if self == Shape::Normal {
            return normcdf(z, 0.0, 1.0);
        }
        if z <= -a {
            return 0.0;
        }
        if z >= a {
            return 1.0;
        }
        let u = z / a;
        match self {
            Shape::Box => (u + 1.0) / 2.0,
            Shape::Triangle => if u < 0.0 { (1.0 + u) * (1.0 + u) / 2.0 } else { 1.0 - (1.0 - u) * (1.0 - u) / 2.0 },
            _ => 0.5 + 0.75 * (u - u * u * u / 3.0),
        }
    }
    fn sample(self, it: &mut Interpreter) -> f64 {
        let a = self.reach();
        let mut u = || 2.0 * uniform(it) - 1.0;
        match self {
            Shape::Normal => std_normal(it),
            Shape::Box => a * u(),
            Shape::Triangle => a * (u() + u()) / 2.0,
            Shape::Epanechnikov => {
                // the median of three uniforms on [−1, 1] is Epanechnikov-distributed
                let (v1, v2, v3) = (u(), u(), u());
                a * if v3.abs() >= v2.abs() && v3.abs() >= v1.abs() { v2 } else { v3 }
            }
        }
    }
}

/// A kernel density estimate.
#[derive(Debug)]
pub(super) struct Kernel {
    /// the data as given and their frequencies
    pub x: Vec<f64>,
    pub f: Vec<f64>,
    /// the data on the scale of the kernels, and their weights (summing to 1)
    y: Vec<f64>,
    w: Vec<f64>,
    pub h: f64,
    pub shape: Shape,
    /// (−∞, ∞), (0, ∞) or [L, U]
    pub support: (f64, f64),
}

impl Kernel {
    /// The kernel density of x (with frequencies f), the bandwidth given or by Silverman's rule.
    pub(super) fn new(x: Vec<f64>, f: Vec<f64>, shape: Shape, bandwidth: Option<f64>, support: (f64, f64)) -> Result<Kernel> {
        Kernel::weighted(x, f, shape, bandwidth, support, true)
    }

    /// As [`Kernel::new`]; with `counts` false, f are weights (any non-negative numbers) and
    /// the default bandwidth comes from the data alone, n being their number (ksdensity).
    pub(super) fn weighted(x: Vec<f64>, f: Vec<f64>, shape: Shape, bandwidth: Option<f64>, support: (f64, f64), counts: bool) -> Result<Kernel> {
        let (lo, hi) = support;
        if x.is_empty() {
            return Err(Error::msg("fitdist: a kernel distribution needs data"));
        }
        if x.iter().any(|&v| v <= lo || v >= hi) && (lo.is_finite() || hi.is_finite()) {
            return Err(Error::msg(format!("fitdist: the data must lie inside the support ({}, {})", lo, hi)));
        }
        let mut k = Kernel { x, f, y: Vec::new(), w: Vec::new(), h: 1.0, shape, support };
        k.y = k.x.iter().map(|&v| k.x_to_y(v)).collect();
        let total: f64 = k.f.iter().sum();
        if total.is_nan() || total <= 0.0 {
            return Err(Error::msg("the weights must not all be zero"));
        }
        k.w = k.f.iter().map(|v| v / total).collect();
        let n = if counts { total } else { k.y.len() as f64 };
        k.h = match bandwidth {
            Some(b) if b > 0.0 && b.is_finite() => b,
            Some(_) => return Err(Error::msg("fitdist: the bandwidth must be a positive number")),
            None => {
                let all: Vec<f64> = if counts { k.y.iter().zip(&k.f).flat_map(|(&y, &f)| std::iter::repeat_n(y, f as usize)).collect() } else { k.y.clone() };
                let med = |v: &mut Vec<f64>| {
                    v.sort_by(f64::total_cmp);
                    let n = v.len();
                    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
                };
                let m = med(&mut all.clone());
                let mut dev: Vec<f64> = all.iter().map(|v| (v - m).abs()).collect();
                let mut sig = med(&mut dev) / 0.6745;
                if sig.is_nan() || sig <= 0.0 {
                    let (a, b) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
                    sig = if b > a { b - a } else { 1.0 };
                }
                sig * (4.0 / (3.0 * n)).powf(0.2)
            }
        };
        Ok(k)
    }
    fn x_to_y(&self, x: f64) -> f64 {
        match self.support {
            (l, u) if l.is_finite() && u.is_finite() => ((x - l) / (u - x)).ln(),
            (l, _) if l.is_finite() => (x - l).ln(),
            _ => x,
        }
    }
    fn y_to_x(&self, y: f64) -> f64 {
        match self.support {
            (l, u) if l.is_finite() && u.is_finite() => {
                let e = (-y.abs()).exp();
                if y >= 0.0 { (l * e + u) / (1.0 + e) } else { (l + u * e) / (1.0 + e) }
            }
            (l, _) if l.is_finite() => l + y.exp(),
            _ => y,
        }
    }
    /// dy/dx
    fn slope(&self, x: f64) -> f64 {
        match self.support {
            (l, u) if l.is_finite() && u.is_finite() => (u - l) / ((x - l) * (u - x)),
            (l, _) if l.is_finite() => 1.0 / (x - l),
            _ => 1.0,
        }
    }
    fn inside(&self, x: f64) -> bool {
        let (l, u) = self.support;
        if l.is_finite() || u.is_finite() { x > l && x < u } else { true }
    }
    pub(super) fn pdf(&self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        if !self.inside(x) {
            return 0.0;
        }
        let y = self.x_to_y(x);
        let s: f64 = self.y.iter().zip(&self.w).map(|(&yi, &w)| w * self.shape.pdf((y - yi) / self.h)).sum();
        s / self.h * self.slope(x)
    }
    pub(super) fn cdf(&self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        let (l, u) = self.support;
        if (l.is_finite() || u.is_finite()) && x <= l {
            return 0.0;
        }
        if u.is_finite() && x >= u {
            return 1.0;
        }
        let y = self.x_to_y(x);
        self.y.iter().zip(&self.w).map(|(&yi, &w)| w * self.shape.cdf((y - yi) / self.h)).sum::<f64>().clamp(0.0, 1.0)
    }
    pub(super) fn icdf(&self, q: f64) -> f64 {
        if !(0.0..=1.0).contains(&q) {
            return f64::NAN;
        }
        let bounded = self.support.0.is_finite() || self.support.1.is_finite();
        if q == 0.0 {
            return if bounded { self.support.0 } else if self.shape == Shape::Normal { f64::NEG_INFINITY } else { self.edge(-1.0) };
        }
        if q == 1.0 {
            return if bounded || self.shape == Shape::Normal { self.support.1 } else { self.edge(1.0) };
        }
        // bisect on the kernels' scale
        let reach = if self.shape == Shape::Normal { 40.0 } else { self.shape.reach() };
        let (mut a, mut b) = self.y.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        a -= reach * self.h;
        b += reach * self.h;
        let fy = |y: f64| self.y.iter().zip(&self.w).map(|(&yi, &w)| w * self.shape.cdf((y - yi) / self.h)).sum::<f64>();
        for _ in 0..200 {
            let m = 0.5 * (a + b);
            if m <= a || m >= b {
                break;
            }
            if fy(m) < q { a = m } else { b = m }
        }
        self.y_to_x(0.5 * (a + b))
    }
    /// The end of a finite kernel's reach, below (−1) or above (+1) the data.
    fn edge(&self, side: f64) -> f64 {
        let y = self.y.iter().fold(side * f64::NEG_INFINITY, |m, &v| if side > 0.0 { m.max(v) } else { m.min(v) });
        y + side * self.shape.reach() * self.h
    }
    pub(super) fn random(&self, it: &mut Interpreter) -> f64 {
        let u = uniform(it);
        let mut acc = 0.0;
        let mut i = self.w.len() - 1;
        for (k, w) in self.w.iter().enumerate() {
            acc += w;
            if u < acc {
                i = k;
                break;
            }
        }
        self.y_to_x(self.y[i] + self.h * self.shape.sample(it))
    }
    /// n points from 3 bandwidths below the data to 3 above, on the kernels' scale (so
    /// inside a bounded support), as ksdensity's default.
    pub(super) fn default_points(&self, n: usize) -> Vec<f64> {
        let (a, b) = self.y.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        let (a, b) = (a - 3.0 * self.h, b + 3.0 * self.h);
        (0..n).map(|i| self.y_to_x(if n == 1 { (a + b) / 2.0 } else { a + (b - a) * i as f64 / (n - 1) as f64 })).collect()
    }

    /// A copy with another bandwidth (2-D estimates use their own rule).
    pub(super) fn with_bandwidth(&self, h: f64) -> Kernel {
        Kernel { x: self.x.clone(), f: self.f.clone(), y: self.y.clone(), w: self.w.clone(), h, shape: self.shape, support: self.support }
    }

    /// The interval where the density is not zero, for integration.
    fn range(&self) -> (f64, f64) {
        let bounded = self.support.0.is_finite() || self.support.1.is_finite();
        if bounded {
            self.support
        } else if self.shape == Shape::Normal {
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            (self.edge(-1.0), self.edge(1.0))
        }
    }
}

/// What the distribution functions evaluate.
#[derive(Clone, Debug)]
pub(super) enum Base {
    Param(Dist),
    Kernel(Rc<Kernel>),
}

#[derive(Clone, Debug)]
pub(super) struct Law {
    pub base: Base,
    pub trunc: Option<(f64, f64)>,
}

impl Law {
    pub(super) fn param(d: Dist) -> Law {
        Law { base: Base::Param(d), trunc: None }
    }
    fn discrete(&self) -> bool {
        matches!(&self.base, Base::Param(d) if matches!(d.fam, Fam::Poisson | Fam::Binomial))
    }
    fn raw_pdf(&self, x: f64) -> f64 {
        match &self.base {
            Base::Param(d) => d.pdf(x),
            Base::Kernel(k) => k.pdf(x),
        }
    }
    fn raw_cdf(&self, x: f64) -> f64 {
        match &self.base {
            Base::Param(d) => d.cdf(x),
            Base::Kernel(k) => k.cdf(x),
        }
    }
    fn raw_icdf(&self, q: f64) -> f64 {
        match &self.base {
            Base::Param(d) => d.icdf(q),
            Base::Kernel(k) => k.icdf(q),
        }
    }
    /// The probability below the truncation interval [l, u] and the probability inside it.
    fn mass(&self, l: f64, u: f64) -> (f64, f64) {
        let below = if self.discrete() { self.raw_cdf(l.ceil() - 1.0) } else { self.raw_cdf(l) };
        (below, self.raw_cdf(u) - below)
    }
    pub(super) fn pdf(&self, x: f64) -> f64 {
        match self.trunc {
            None => self.raw_pdf(x),
            Some(_) if x.is_nan() => f64::NAN,
            Some((l, u)) if x < l || x > u => 0.0,
            Some((l, u)) => self.raw_pdf(x) / self.mass(l, u).1,
        }
    }
    pub(super) fn cdf(&self, x: f64) -> f64 {
        match self.trunc {
            None => self.raw_cdf(x),
            Some(_) if x.is_nan() => f64::NAN,
            Some((l, _)) if x < l => 0.0,
            Some((_, u)) if x >= u => 1.0,
            Some((l, u)) => {
                let (below, inside) = self.mass(l, u);
                ((self.raw_cdf(x) - below) / inside).clamp(0.0, 1.0)
            }
        }
    }
    pub(super) fn icdf(&self, q: f64) -> f64 {
        match self.trunc {
            None => self.raw_icdf(q),
            Some(_) if !(0.0..=1.0).contains(&q) => f64::NAN,
            Some((l, u)) => {
                let (below, inside) = self.mass(l, u);
                let lo = if self.discrete() { l.ceil() } else { l };
                let hi = if self.discrete() { u.floor() } else { u };
                if q == 0.0 {
                    return lo;
                }
                self.raw_icdf((below + q * inside).min(1.0)).clamp(lo, hi)
            }
        }
    }
    pub(super) fn random(&self, it: &mut Interpreter) -> f64 {
        match (&self.base, self.trunc) {
            (Base::Param(d), None) => d.random(it),
            (Base::Kernel(k), None) => k.random(it),
            _ => self.icdf(uniform(it)),
        }
    }
    /// E[g(X)], by summing (discrete) or by adaptive quadrature over the support.
    fn expect(&self, g: impl Fn(f64) -> f64) -> f64 {
        let (mut a, mut b) = match &self.base {
            Base::Kernel(k) => k.range(),
            Base::Param(d) => match d.fam {
                Fam::Normal => (f64::NEG_INFINITY, f64::INFINITY),
                Fam::Beta => (0.0, 1.0),
                Fam::Uniform => (d.p[0], d.p[1]),
                _ => (0.0, f64::INFINITY),
            },
        };
        if let Some((l, u)) = self.trunc {
            a = a.max(l);
            b = b.min(u);
        }
        if self.discrete() {
            let hi = b.min(self.raw_icdf(1.0 - 1e-17)).floor();
            let mut s = 0.0;
            let mut k = a.ceil().max(0.0);
            while k <= hi {
                s += g(k) * self.pdf(k);
                k += 1.0;
            }
            return s;
        }
        // split at the median, where most of the mass is
        let m = self.icdf(0.5);
        integrate(|x| { let p = self.pdf(x); if p == 0.0 { 0.0 } else { g(x) * p } }, a, b, &[m])
    }
    pub(super) fn mean(&self) -> f64 {
        match (&self.base, self.trunc) {
            (Base::Param(d), None) => d.mean(),
            (Base::Kernel(k), None) if !(k.support.0.is_finite() || k.support.1.is_finite()) => k.x.iter().zip(&k.w).map(|(x, w)| x * w).sum(),
            _ => self.expect(|x| x),
        }
    }
    pub(super) fn var(&self) -> f64 {
        match (&self.base, self.trunc) {
            (Base::Param(d), None) => d.var(),
            (Base::Kernel(k), None) if !(k.support.0.is_finite() || k.support.1.is_finite()) => {
                let m = self.mean();
                k.x.iter().zip(&k.w).map(|(x, w)| w * (x - m) * (x - m)).sum::<f64>() + k.h * k.h
            }
            _ => {
                let m = self.mean();
                self.expect(|x| (x - m) * (x - m))
            }
        }
    }
}

/// The bivariate product-kernel estimate (ksdensity with two columns) at the points (x1, x2):
/// the density, or with `cdf` the distribution function. k1 and k2 hold the two columns, with
/// the same weights.
pub(super) fn density2(k1: &Kernel, k2: &Kernel, pts: &[(f64, f64)], cdf: bool) -> Vec<f64> {
    pts.iter()
        .map(|&(a, b)| {
            if a.is_nan() || b.is_nan() {
                return f64::NAN;
            }
            if cdf {
                let (l1, l2) = (k1.support.0, k2.support.0);
                let low = |k: &Kernel, v: f64, l: f64| (k.support.0.is_finite() || k.support.1.is_finite()) && v <= l;
                if low(k1, a, l1) || low(k2, b, l2) {
                    return 0.0;
                }
                let top = |k: &Kernel, v: f64| k.support.1.is_finite() && v >= k.support.1;
                let y1 = if top(k1, a) { f64::INFINITY } else { k1.x_to_y(a) };
                let y2 = if top(k2, b) { f64::INFINITY } else { k2.x_to_y(b) };
                let c = |k: &Kernel, y: f64, yi: f64| if y.is_infinite() { 1.0 } else { k.shape.cdf((y - yi) / k.h) };
                return (0..k1.y.len()).map(|i| k1.w[i] * c(k1, y1, k1.y[i]) * c(k2, y2, k2.y[i])).sum::<f64>().clamp(0.0, 1.0);
            }
            if !k1.inside(a) || !k2.inside(b) {
                return 0.0;
            }
            let (y1, y2) = (k1.x_to_y(a), k2.x_to_y(b));
            let s: f64 = (0..k1.y.len()).map(|i| k1.w[i] * k1.shape.pdf((y1 - k1.y[i]) / k1.h) * k2.shape.pdf((y2 - k2.y[i]) / k2.h)).sum();
            s / (k1.h * k2.h) * k1.slope(a) * k2.slope(b)
        })
        .collect()
}

/// As [`density2`] with the reflection boundary correction: k1 and k2 work on the raw scale
/// (unbounded), and each datum is mirrored about the finite ends of its column's support
/// `sup`, so the estimate does not leak past them. Zero outside the support.
pub(super) fn density2_reflect(k1: &Kernel, k2: &Kernel, sup: [(f64, f64); 2], pts: &[(f64, f64)], cdf: bool) -> Vec<f64> {
    // one column's reflected kernel sum for datum yi at v: the density, or its integral from L
    let one = |k: &Kernel, (l, u): (f64, f64), v: f64, yi: f64| -> f64 {
        let h = k.h;
        let centres = [Some(yi), l.is_finite().then_some(2.0 * l - yi), u.is_finite().then_some(2.0 * u - yi)];
        if cdf {
            if v <= l {
                return 0.0;
            }
            let v = v.min(u);
            let g = |t: f64| centres.iter().flatten().map(|c| if t.is_infinite() { if t > 0.0 { 1.0 } else { 0.0 } } else { k.shape.cdf((t - c) / h) }).sum::<f64>();
            g(v) - g(l)
        } else {
            if v < l || v > u {
                return 0.0;
            }
            centres.iter().flatten().map(|c| k.shape.pdf((v - c) / h)).sum::<f64>() / h
        }
    };
    pts.iter()
        .map(|&(a, b)| {
            if a.is_nan() || b.is_nan() {
                return f64::NAN;
            }
            let s: f64 = (0..k1.y.len()).map(|i| k1.w[i] * one(k1, sup[0], a, k1.y[i]) * one(k2, sup[1], b, k2.y[i])).sum();
            if cdf { s.clamp(0.0, 1.0) } else { s }
        })
        .collect()
}
