//! Probability distribution objects: `fitdist`, `makedist`, and the functions that take
//! them or a distribution name (`pdf`, `cdf`, `icdf`, `random`, `paramci`, `negloglik`;
//! `mean`, `median`, `std`, `var` and `iqr` of an object).
//!
//! Fits are maximum likelihood, except the normal and lognormal σ, which use n − 1 as
//! MATLAB does. The closed-form fits (normal, lognormal, exponential, Poisson, binomial,
//! Rayleigh) agree with MATLAB to rounding; gamma, Weibull and beta solve their likelihood
//! equations to full precision, where MATLAB's iterations stop a little earlier.
//! The logistic, Rician and t location-scale fits maximise the likelihood by Newton's
//! method (on the logarithms of the positive parameters); the Nakagami fit is the gamma
//! fit of x², so its omega is the mean of x². Their intervals are Wald intervals, on the
//! log scale for positive parameters.

use super::dist::{binocdf, binopdf, chi2inv, normcdf, norminv, normpdf, poisscdf, poisspdf, tcdf, tinv};
use super::special::{betainc_pq, gamma, gammainc_pq, gammaln, psi};
use crate::containers::{cell_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::everyday_numeric::{binomial, gamma_unit, num, poisson, size_args, std_normal, uniform};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::cell::RefCell;
use std::rc::Rc;

mod kernel;
use kernel::{Base, Kernel, Law, Shape};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fam {
    Normal,
    Lognormal,
    Exponential,
    Gamma,
    Weibull,
    Beta,
    Rayleigh,
    Poisson,
    Binomial,
    Uniform,
    Logistic,
    Nakagami,
    Rician,
    TLocationScale,
    Burr,
    BirnbaumSaunders,
    InverseGaussian,
    Gev,
    GeneralizedPareto,
}

const FAMILIES: [(Fam, &str, &[&str], &[f64]); 19] = [
    (Fam::Normal, "Normal", &["mu", "sigma"], &[0.0, 1.0]),
    (Fam::Lognormal, "Lognormal", &["mu", "sigma"], &[0.0, 1.0]),
    (Fam::Exponential, "Exponential", &["mu"], &[1.0]),
    (Fam::Gamma, "Gamma", &["a", "b"], &[1.0, 1.0]),
    (Fam::Weibull, "Weibull", &["A", "B"], &[1.0, 1.0]),
    (Fam::Beta, "Beta", &["a", "b"], &[1.0, 1.0]),
    (Fam::Rayleigh, "Rayleigh", &["B"], &[1.0]),
    (Fam::Poisson, "Poisson", &["lambda"], &[1.0]),
    (Fam::Binomial, "Binomial", &["N", "p"], &[1.0, 0.5]),
    (Fam::Uniform, "Uniform", &["Lower", "Upper"], &[0.0, 1.0]),
    (Fam::Logistic, "Logistic", &["mu", "sigma"], &[0.0, 1.0]),
    (Fam::Nakagami, "Nakagami", &["mu", "omega"], &[1.0, 1.0]),
    (Fam::Rician, "Rician", &["s", "sigma"], &[1.0, 1.0]),
    (Fam::TLocationScale, "tLocationScale", &["mu", "sigma", "nu"], &[0.0, 1.0, 5.0]),
    (Fam::Burr, "Burr", &["alpha", "c", "k"], &[1.0, 1.0, 1.0]),
    (Fam::BirnbaumSaunders, "BirnbaumSaunders", &["beta", "gamma"], &[1.0, 1.0]),
    (Fam::InverseGaussian, "InverseGaussian", &["mu", "lambda"], &[1.0, 1.0]),
    (Fam::Gev, "GeneralizedExtremeValue", &["k", "sigma", "mu"], &[0.0, 1.0, 0.0]),
    (Fam::GeneralizedPareto, "GeneralizedPareto", &["k", "sigma", "theta"], &[1.0, 1.0, 1.0]),
];

impl Fam {
    fn parse(s: &str) -> Result<Fam> {
        let l = s.to_lowercase();
        let l = match l.as_str() {
            "norm" => "normal",
            "logn" => "lognormal",
            "exp" => "exponential",
            "gam" => "gamma",
            "wbl" | "weib" => "weibull",
            "poiss" => "poisson",
            "bino" | "binom" => "binomial",
            "unif" => "uniform",
            "rayl" => "rayleigh",
            "gev" | "extreme value" => "generalizedextremevalue",
            "gp" => "generalizedpareto",
            "bisa" => "birnbaumsaunders",
            "ig" | "invgauss" => "inversegaussian",
            "pareto" => return Err(Error::msg("unknown distribution \"Pareto\"").hint("the Pareto family is \"GeneralizedPareto\" (k, sigma, theta): fitdist(x, \"GeneralizedPareto\", \"Theta\", xmin)")),
            other => other,
        };
        FAMILIES
            .iter()
            .find(|f| f.1.to_lowercase() == l)
            .map(|f| f.0)
            .ok_or_else(|| Error::msg(format!("unknown distribution \"{s}\"")).hint("use Normal, Lognormal, Exponential, Gamma, Weibull, Beta, Rayleigh, Logistic, Nakagami, Rician, tLocationScale, Burr,\n  BirnbaumSaunders, InverseGaussian, GeneralizedExtremeValue, GeneralizedPareto, Poisson, Binomial or Uniform"))
    }
    /// Whether parameter i may take any real value (a location); the others are positive.
    fn unbounded(self, i: usize) -> bool {
        (i == 0 && matches!(self, Fam::Normal | Fam::Lognormal | Fam::Logistic | Fam::TLocationScale | Fam::Gev | Fam::GeneralizedPareto))
            || (i == 2 && matches!(self, Fam::Gev | Fam::GeneralizedPareto))
    }
    /// Whether the data must be positive.
    fn positive_data(self) -> bool {
        !matches!(self, Fam::Normal | Fam::Logistic | Fam::TLocationScale | Fam::Gev | Fam::GeneralizedPareto)
    }
    fn info(self) -> &'static (Fam, &'static str, &'static [&'static str], &'static [f64]) {
        FAMILIES.iter().find(|f| f.0 == self).unwrap_or(&FAMILIES[0])
    }
    fn name(self) -> &'static str {
        self.info().1
    }
    fn names(self) -> &'static [&'static str] {
        self.info().2
    }
}

/// A distribution with its parameters.
#[derive(Clone, Debug)]
struct Dist {
    fam: Fam,
    p: Vec<f64>,
}

impl Dist {
    fn valid(&self) -> bool {
        let p = &self.p;
        match self.fam {
            Fam::Normal | Fam::Lognormal => p[1] > 0.0 && p[0].is_finite(),
            Fam::Exponential | Fam::Rayleigh | Fam::Poisson => p[0] > 0.0 || (self.fam == Fam::Poisson && p[0] == 0.0),
            Fam::Gamma | Fam::Weibull | Fam::Beta => p[0] > 0.0 && p[1] > 0.0,
            Fam::Binomial => p[0] >= 0.0 && p[0].fract() == 0.0 && (0.0..=1.0).contains(&p[1]),
            Fam::Uniform => p[0] < p[1],
            Fam::Logistic => p[1] > 0.0 && p[0].is_finite(),
            Fam::Nakagami => p[0] > 0.0 && p[1] > 0.0,
            Fam::Rician => p[0] >= 0.0 && p[1] > 0.0,
            Fam::TLocationScale => p[0].is_finite() && p[1] > 0.0 && p[2] > 0.0,
            Fam::Burr => p[0] > 0.0 && p[1] > 0.0 && p[2] > 0.0,
            Fam::BirnbaumSaunders | Fam::InverseGaussian => p[0] > 0.0 && p[1] > 0.0,
            Fam::Gev | Fam::GeneralizedPareto => p[0].is_finite() && p[1] > 0.0 && p[2].is_finite(),
        }
    }

    fn pdf(&self, x: f64) -> f64 {
        if !self.valid() || x.is_nan() {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
            Fam::Logistic | Fam::Nakagami | Fam::Rician | Fam::TLocationScale | Fam::Burr | Fam::BirnbaumSaunders | Fam::InverseGaussian | Fam::Gev | Fam::GeneralizedPareto => self.log_pdf(x).exp(),
            Fam::Normal => normpdf(x, p[0], p[1]),
            Fam::Lognormal => if x <= 0.0 { 0.0 } else { normpdf(x.ln(), p[0], p[1]) / x },
            Fam::Exponential => if x < 0.0 { 0.0 } else { (-x / p[0]).exp() / p[0] },
            Fam::Gamma => {
                let (a, b) = (p[0], p[1]);
                if x < 0.0 {
                    0.0
                } else if x == 0.0 {
                    if a < 1.0 { f64::INFINITY } else if a == 1.0 { 1.0 / b } else { 0.0 }
                } else {
                    ((a - 1.0) * x.ln() - x / b - gammaln(a) - a * b.ln()).exp()
                }
            }
            Fam::Weibull => {
                let (a, b) = (p[0], p[1]);
                if x < 0.0 {
                    0.0
                } else if x == 0.0 {
                    if b < 1.0 { f64::INFINITY } else if b == 1.0 { 1.0 / a } else { 0.0 }
                } else {
                    let z = x / a;
                    b / a * z.powf(b - 1.0) * (-z.powf(b)).exp()
                }
            }
            Fam::Beta => {
                let (a, b) = (p[0], p[1]);
                if !(0.0..=1.0).contains(&x) {
                    0.0
                } else if x == 0.0 || x == 1.0 {
                    let e = if x == 0.0 { a } else { b };
                    if e < 1.0 { f64::INFINITY } else if e == 1.0 { (gammaln(a + b) - gammaln(a) - gammaln(b)).exp() } else { 0.0 }
                } else {
                    ((a - 1.0) * x.ln() + (b - 1.0) * (-x).ln_1p() + gammaln(a + b) - gammaln(a) - gammaln(b)).exp()
                }
            }
            Fam::Rayleigh => if x < 0.0 { 0.0 } else { x / (p[0] * p[0]) * (-x * x / (2.0 * p[0] * p[0])).exp() },
            Fam::Poisson => poisspdf(x, p[0]),
            Fam::Binomial => binopdf(x, p[0], p[1]),
            Fam::Uniform => if x < p[0] || x > p[1] { 0.0 } else { 1.0 / (p[1] - p[0]) },
        }
    }

    fn cdf(&self, x: f64) -> f64 {
        if !self.valid() || x.is_nan() {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
            Fam::Normal => normcdf(x, p[0], p[1]),
            Fam::Lognormal => if x <= 0.0 { 0.0 } else { normcdf(x.ln(), p[0], p[1]) },
            Fam::Exponential => if x <= 0.0 { 0.0 } else { -(-x / p[0]).exp_m1() },
            Fam::Gamma => if x <= 0.0 { 0.0 } else { gammainc_pq(x / p[1], p[0]).0 },
            Fam::Weibull => if x <= 0.0 { 0.0 } else { -(-(x / p[0]).powf(p[1])).exp_m1() },
            Fam::Beta => if x <= 0.0 { 0.0 } else if x >= 1.0 { 1.0 } else { betainc_pq(x, p[0], p[1]).0 },
            Fam::Rayleigh => if x <= 0.0 { 0.0 } else { -(-x * x / (2.0 * p[0] * p[0])).exp_m1() },
            Fam::Poisson => poisscdf(x, p[0]),
            Fam::Binomial => binocdf(x, p[0], p[1]),
            Fam::Uniform => ((x - p[0]) / (p[1] - p[0])).clamp(0.0, 1.0),
            Fam::Logistic => 1.0 / (1.0 + (-(x - p[0]) / p[1]).exp()),
            Fam::Nakagami => if x <= 0.0 { 0.0 } else { gammainc_pq(p[0] * x * x / p[1], p[0]).0 },
            Fam::Rician => {
                if x <= 0.0 {
                    0.0
                } else if x <= p[0] + p[1] {
                    crate::numeric::quad::integrate(|t| self.pdf(t), 0.0, x, &[])
                } else {
                    1.0 - self.rician_sf(x)
                }
            }
            Fam::TLocationScale => tcdf((x - p[0]) / p[1], p[2]),
            Fam::Burr | Fam::Gev | Fam::GeneralizedPareto => -self.log_sf(x).exp_m1(),
            Fam::BirnbaumSaunders => if x <= 0.0 { 0.0 } else { normcdf(bisa_t(x, p[0], p[1]), 0.0, 1.0) },
            Fam::InverseGaussian => {
                if x <= 0.0 {
                    return 0.0;
                }
                let r = (p[1] / x).sqrt();
                let a = r * (x / p[0] - 1.0);
                let b = r * (x / p[0] + 1.0);
                (normcdf(a, 0.0, 1.0) + (2.0 * p[1] / p[0] + ln_upper_phi(b)).exp()).min(1.0)
            }
        }
    }

    /// The Rician survival function, integrated over the upper tail.
    fn rician_sf(&self, x: f64) -> f64 {
        let (s, sg) = (self.p[0], self.p[1]);
        let end = x.max(s) + 40.0 * sg;
        crate::numeric::quad::integrate(|t| self.pdf(t), x, end, &[])
    }

    fn icdf(&self, q: f64) -> f64 {
        if !self.valid() || !(0.0..=1.0).contains(&q) {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
            Fam::Logistic => p[0] + p[1] * (q / (1.0 - q)).ln(),
            Fam::Nakagami => Dist { fam: Fam::Gamma, p: vec![p[0], p[1] / p[0]] }.icdf(q).sqrt(),
            Fam::TLocationScale => p[0] + p[1] * tinv(q, p[2]),
            Fam::Burr => p[0] * ((-p[2].recip() * (-q).ln_1p()).exp_m1()).powf(1.0 / p[1]),
            Fam::BirnbaumSaunders => {
                let w = p[1] * norminv(q, 0.0, 1.0);
                p[0] / 4.0 * (w + (w * w + 4.0).sqrt()).powi(2)
            }
            Fam::Gev => {
                let l = -q.ln();
                if p[0].abs() < 1e-12 { p[2] - p[1] * l.ln() } else { p[2] + p[1] * (l.powf(-p[0]) - 1.0) / p[0] }
            }
            Fam::GeneralizedPareto => {
                let l = -(-q).ln_1p();
                if p[0].abs() < 1e-12 { p[2] + p[1] * l } else { p[2] + p[1] * (p[0] * l).exp_m1() / p[0] }
            }
            Fam::InverseGaussian => {
                if q == 0.0 {
                    return 0.0;
                }
                if q == 1.0 {
                    return f64::INFINITY;
                }
                let (mut lo, mut hi) = (0.0, p[0]);
                while self.cdf(hi) < q {
                    lo = hi;
                    hi *= 2.0;
                    if hi > 1e300 {
                        return f64::INFINITY;
                    }
                }
                for _ in 0..200 {
                    let mid = if lo > 0.0 && hi / lo > 4.0 { (lo * hi).sqrt() } else if lo == 0.0 && self.cdf(hi / 1024.0) > q { hi / 1024.0 } else { 0.5 * (lo + hi) };
                    if mid <= lo || mid >= hi {
                        break;
                    }
                    if self.cdf(mid) < q { lo = mid } else { hi = mid }
                }
                0.5 * (lo + hi)
            }
            Fam::Rician => {
                if q == 0.0 {
                    return 0.0;
                }
                if q == 1.0 {
                    return f64::INFINITY;
                }
                let (mut lo, mut hi) = (0.0, p[0] + p[1]);
                while self.cdf(hi) < q {
                    lo = hi;
                    hi += 2.0 * p[1];
                }
                for _ in 0..100 {
                    let mid = 0.5 * (lo + hi);
                    if mid <= lo || mid >= hi {
                        break;
                    }
                    if self.cdf(mid) < q { lo = mid } else { hi = mid }
                }
                0.5 * (lo + hi)
            }
            Fam::Normal => norminv(q, p[0], p[1]),
            Fam::Lognormal => norminv(q, p[0], p[1]).exp(),
            Fam::Exponential => -p[0] * (-q).ln_1p(),
            Fam::Weibull => p[0] * (-(-q).ln_1p()).powf(1.0 / p[1]),
            Fam::Rayleigh => p[0] * (-2.0 * (-q).ln_1p()).sqrt(),
            Fam::Uniform => p[0] + q * (p[1] - p[0]),
            Fam::Gamma | Fam::Beta => {
                if q == 0.0 {
                    return 0.0;
                }
                if q == 1.0 {
                    return if self.fam == Fam::Beta { 1.0 } else { f64::INFINITY };
                }
                let (mut lo, mut hi) = (0.0, 1.0);
                if self.fam == Fam::Gamma {
                    while self.cdf(hi) < q {
                        lo = hi;
                        hi *= 2.0;
                        if hi > 1e300 {
                            return f64::INFINITY;
                        }
                    }
                }
                for _ in 0..300 {
                    let mid = if lo > 0.0 && hi / lo > 4.0 { (lo * hi).sqrt() } else if lo == 0.0 && hi > 0.0 && self.cdf(hi / 1024.0) > q { hi / 1024.0 } else { 0.5 * (lo + hi) };
                    if mid <= lo || mid >= hi {
                        break;
                    }
                    if self.cdf(mid) < q { lo = mid } else { hi = mid }
                }
                0.5 * (lo + hi)
            }
            Fam::Poisson | Fam::Binomial => {
                // the smallest k with cdf(k) ≥ q
                if q == 1.0 {
                    return if self.fam == Fam::Binomial { p[0] } else { f64::INFINITY };
                }
                let mut k = (self.mean() - 10.0 * self.var().sqrt()).floor().max(0.0);
                while k > 0.0 && self.cdf(k) >= q {
                    k = (k - 1.0 - (self.var().sqrt())).floor().max(0.0);
                }
                while self.cdf(k) < q * (1.0 - 1e-14) {
                    k += 1.0;
                }
                k
            }
        }
    }

    fn mean(&self) -> f64 {
        if !self.valid() {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
            Fam::Normal => p[0],
            Fam::Lognormal => (p[0] + p[1] * p[1] / 2.0).exp(),
            Fam::Exponential | Fam::Poisson => p[0],
            Fam::Gamma => p[0] * p[1],
            Fam::Weibull => p[0] * gamma(1.0 + 1.0 / p[1]),
            Fam::Beta => p[0] / (p[0] + p[1]),
            Fam::Rayleigh => p[0] * (std::f64::consts::PI / 2.0).sqrt(),
            Fam::Binomial => p[0] * p[1],
            Fam::Uniform => (p[0] + p[1]) / 2.0,
            Fam::Logistic => p[0],
            Fam::Nakagami => (gammaln(p[0] + 0.5) - gammaln(p[0])).exp() * (p[1] / p[0]).sqrt(),
            Fam::Rician => {
                // σ √(π/2) L½(−s²/2σ²), with L½(x) = e^{x/2}((1 − x) I0(−x/2) − x I1(−x/2))
                let x = -p[0] * p[0] / (2.0 * p[1] * p[1]);
                let l = (1.0 - x) * bessel_ie(0.0, -x / 2.0) - x * bessel_ie(1.0, -x / 2.0);
                p[1] * (std::f64::consts::PI / 2.0).sqrt() * l
            }
            Fam::TLocationScale => if p[2] > 1.0 { p[0] } else { f64::NAN },
            Fam::Burr => {
                let (a, c, k) = (p[0], p[1], p[2]);
                if c * k > 1.0 { a * k * beta_fn(k - 1.0 / c, 1.0 + 1.0 / c) } else { f64::INFINITY }
            }
            Fam::BirnbaumSaunders => p[0] * (1.0 + p[1] * p[1] / 2.0),
            Fam::InverseGaussian => p[0],
            Fam::Gev => {
                let k = p[0];
                if k.abs() < 1e-12 {
                    p[2] + p[1] * std::f64::consts::EULER_GAMMA
                } else if k < 1.0 {
                    p[2] + p[1] * (gamma(1.0 - k) - 1.0) / k
                } else {
                    f64::INFINITY
                }
            }
            Fam::GeneralizedPareto => if p[0] < 1.0 { p[2] + p[1] / (1.0 - p[0]) } else { f64::INFINITY },
        }
    }

    fn var(&self) -> f64 {
        if !self.valid() {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
            Fam::Normal => p[1] * p[1],
            Fam::Lognormal => (p[1] * p[1]).exp_m1() * (2.0 * p[0] + p[1] * p[1]).exp(),
            Fam::Exponential => p[0] * p[0],
            Fam::Poisson => p[0],
            Fam::Gamma => p[0] * p[1] * p[1],
            Fam::Weibull => p[0] * p[0] * (gamma(1.0 + 2.0 / p[1]) - gamma(1.0 + 1.0 / p[1]).powi(2)),
            Fam::Beta => {
                let s = p[0] + p[1];
                p[0] * p[1] / (s * s * (s + 1.0))
            }
            Fam::Rayleigh => (4.0 - std::f64::consts::PI) / 2.0 * p[0] * p[0],
            Fam::Binomial => p[0] * p[1] * (1.0 - p[1]),
            Fam::Uniform => (p[1] - p[0]).powi(2) / 12.0,
            Fam::Logistic => (std::f64::consts::PI * p[1]).powi(2) / 3.0,
            Fam::Nakagami => p[1] * (1.0 - (2.0 * (gammaln(p[0] + 0.5) - gammaln(p[0]))).exp() / p[0]),
            Fam::Rician => 2.0 * p[1] * p[1] + p[0] * p[0] - self.mean().powi(2),
            Fam::TLocationScale => if p[2] > 2.0 { p[1] * p[1] * p[2] / (p[2] - 2.0) } else if p[2] > 1.0 { f64::INFINITY } else { f64::NAN },
            Fam::Burr => {
                let (a, c, k) = (p[0], p[1], p[2]);
                if c * k > 2.0 { a * a * k * beta_fn(k - 2.0 / c, 1.0 + 2.0 / c) - self.mean().powi(2) } else { f64::INFINITY }
            }
            Fam::BirnbaumSaunders => (p[0] * p[1]).powi(2) * (1.0 + 1.25 * p[1] * p[1]),
            Fam::InverseGaussian => p[0].powi(3) / p[1],
            Fam::Gev => {
                let k = p[0];
                if k.abs() < 1e-12 {
                    (std::f64::consts::PI * p[1]).powi(2) / 6.0
                } else if k < 0.5 {
                    p[1] * p[1] * (gamma(1.0 - 2.0 * k) - gamma(1.0 - k).powi(2)) / (k * k)
                } else {
                    f64::INFINITY
                }
            }
            Fam::GeneralizedPareto => if p[0] < 0.5 { p[1] * p[1] / ((1.0 - p[0]).powi(2) * (1.0 - 2.0 * p[0])) } else { f64::INFINITY },
        }
    }

    fn random(&self, it: &mut Interpreter) -> f64 {
        if !self.valid() {
            return f64::NAN;
        }
        let p = &self.p;
        let u = |it: &mut Interpreter| uniform(it).max(1e-300);
        match self.fam {
            Fam::Normal => p[0] + p[1] * std_normal(it),
            Fam::Lognormal => (p[0] + p[1] * std_normal(it)).exp(),
            Fam::Exponential => -p[0] * u(it).ln(),
            Fam::Gamma => p[1] * gamma_unit(it, p[0]),
            Fam::Weibull => p[0] * (-u(it).ln()).powf(1.0 / p[1]),
            Fam::Beta => {
                let g1 = gamma_unit(it, p[0]);
                let g2 = gamma_unit(it, p[1]);
                g1 / (g1 + g2)
            }
            Fam::Rayleigh => p[0] * (-2.0 * u(it).ln()).sqrt(),
            Fam::Poisson => poisson(it, p[0]),
            Fam::Binomial => binomial(it, p[0], p[1]),
            Fam::Uniform => p[0] + (p[1] - p[0]) * uniform(it),
            Fam::Logistic => {
                let v = u(it);
                p[0] + p[1] * (v / (1.0 - v)).ln()
            }
            Fam::Nakagami => (gamma_unit(it, p[0]) * p[1] / p[0]).sqrt(),
            Fam::Rician => (p[0] + p[1] * std_normal(it)).hypot(p[1] * std_normal(it)),
            Fam::TLocationScale => {
                let z = std_normal(it);
                let chi2 = 2.0 * gamma_unit(it, p[2] / 2.0);
                p[0] + p[1] * z / (chi2 / p[2]).sqrt()
            }
            Fam::Burr | Fam::Gev | Fam::GeneralizedPareto => {
                let v = u(it);
                self.icdf(v)
            }
            Fam::BirnbaumSaunders => {
                let w = p[1] * std_normal(it);
                p[0] / 4.0 * (w + (w * w + 4.0).sqrt()).powi(2)
            }
            Fam::InverseGaussian => {
                // Michael, Schucany and Haas
                let (mu, lam) = (p[0], p[1]);
                let nu = std_normal(it);
                let y = nu * nu;
                let x = mu + mu * mu * y / (2.0 * lam) - mu / (2.0 * lam) * (4.0 * mu * lam * y + mu * mu * y * y).sqrt();
                if uniform(it) <= mu / (mu + x) { x } else { mu * mu / x }
            }
        }
    }

    fn nll(&self, x: &[f64]) -> f64 {
        -x.iter().map(|&v| self.pdf(v).ln()).sum::<f64>()
    }
}

// ---------------------------------------------------------------- fitting

/// The Birnbaum–Saunders standardized value (√(x/β) − √(β/x))/γ.
fn bisa_t(x: f64, b: f64, g: f64) -> f64 {
    ((x / b).sqrt() - (b / x).sqrt()) / g
}

/// ln Φ(−b), the log of the upper normal tail, also far out in the tail.
fn ln_upper_phi(b: f64) -> f64 {
    if b < 30.0 {
        return normcdf(-b, 0.0, 1.0).ln();
    }
    let b2 = b * b;
    -0.5 * b2 - (b * (2.0 * std::f64::consts::PI).sqrt()).ln() + (-1.0 / b2 + 3.0 / (b2 * b2)).ln_1p()
}

fn beta_fn(a: f64, b: f64) -> f64 {
    (gammaln(a) + gammaln(b) - gammaln(a + b)).exp()
}

/// ln(1 + e^z) without overflow.
fn log1p_exp(z: f64) -> f64 {
    if z > 0.0 { z + (-z).exp().ln_1p() } else { z.exp().ln_1p() }
}

/// The scaled modified Bessel function e^{−z} I_ν(z) for z ≥ 0 (no overflow for large z).
fn bessel_ie(nu: f64, z: f64) -> f64 {
    if z < 700.0 {
        return super::special::besseli(nu, z) * (-z).exp();
    }
    let m = 4.0 * nu * nu;
    (1.0 - (m - 1.0) / (8.0 * z) + (m - 1.0) * (m - 9.0) / (2.0 * (8.0 * z).powi(2))) / (2.0 * std::f64::consts::PI * z).sqrt()
}

/// The trigamma function ψ′(x) for x > 0 (recurrence, then the asymptotic series).
fn trigamma(mut x: f64) -> f64 {
    let mut r = 0.0;
    while x < 8.0 {
        r += 1.0 / (x * x);
        x += 1.0;
    }
    let (x2, inv) = (x * x, 1.0 / x);
    r + inv + inv * inv / 2.0 + inv / x2 * (1.0 / 6.0 - 1.0 / x2 * (1.0 / 30.0 - 1.0 / x2 * (1.0 / 42.0 - 1.0 / (30.0 * x2))))
}

/// The root of an increasing function on (0, ∞), by bisection on the logarithm.
fn root_log(f: impl Fn(f64) -> f64, start: f64) -> f64 {
    let (mut lo, mut hi) = (start, start);
    while f(lo) > 0.0 && lo > 1e-300 {
        lo /= 2.0;
    }
    while f(hi) < 0.0 && hi < 1e300 {
        hi *= 2.0;
    }
    for _ in 0..200 {
        let mid = (lo * hi).sqrt();
        if mid <= lo || mid >= hi {
            break;
        }
        if f(mid) < 0.0 { lo = mid } else { hi = mid }
    }
    (lo * hi).sqrt()
}

/// Maximum-likelihood estimates (n − 1 for the normal σ, as MATLAB).
fn fit(fam: Fam, x: &[f64], ntrials: f64) -> Result<Vec<f64>> {
    let n = x.len() as f64;
    let mean = x.iter().sum::<f64>() / n;
    let sd = |v: &[f64], m: f64| (v.iter().map(|a| (a - m).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    let positive = |what: &str| -> Result<()> {
        if x.iter().any(|&v| v <= 0.0) {
            Err(Error::msg(format!("fitdist: the {what} distribution needs positive data")))
        } else {
            Ok(())
        }
    };
    let need = match fam {
        Fam::Normal | Fam::Lognormal | Fam::Logistic | Fam::Rician | Fam::BirnbaumSaunders | Fam::InverseGaussian | Fam::GeneralizedPareto => 2,
        Fam::TLocationScale | Fam::Burr | Fam::Gev => 3,
        _ => 1,
    };
    if x.len() < need {
        return Err(Error::msg(format!("fitdist needs at least {need} values for the {} distribution", fam.name())));
    }
    Ok(match fam {
        Fam::Normal => vec![mean, sd(x, mean)],
        Fam::Lognormal => {
            positive("lognormal")?;
            let l: Vec<f64> = x.iter().map(|v| v.ln()).collect();
            let m = l.iter().sum::<f64>() / n;
            vec![m, sd(&l, m)]
        }
        Fam::Exponential => {
            if x.iter().any(|&v| v < 0.0) {
                return Err(Error::msg("fitdist: the exponential distribution needs data ≥ 0"));
            }
            vec![mean]
        }
        Fam::Poisson => {
            if x.iter().any(|&v| v < 0.0 || v.fract() != 0.0) {
                return Err(Error::msg("fitdist: the Poisson distribution needs whole numbers ≥ 0"));
            }
            vec![mean]
        }
        Fam::Binomial => {
            if !(ntrials >= 0.0 && ntrials.fract() == 0.0) {
                return Err(Error::msg("fitdist: the binomial distribution needs \"NTrials\", the number of trials"));
            }
            if x.iter().any(|&v| v < 0.0 || v > ntrials || v.fract() != 0.0) {
                return Err(Error::msg("fitdist: binomial data are whole numbers from 0 to NTrials"));
            }
            vec![ntrials, mean / ntrials]
        }
        Fam::Rayleigh => {
            positive("Rayleigh")?;
            vec![(x.iter().map(|v| v * v).sum::<f64>() / (2.0 * n)).sqrt()]
        }
        Fam::Gamma => {
            positive("gamma")?;
            let s = mean.ln() - x.iter().map(|v| v.ln()).sum::<f64>() / n;
            if s <= 0.0 {
                return Err(Error::msg("fitdist: the gamma fit needs data that are not all equal"));
            }
            let a0 = (3.0 - s + ((s - 3.0).powi(2) + 24.0 * s).sqrt()) / (12.0 * s);
            // ln a − ψ(a) = s, decreasing in a
            let a = root_log(|a| s - (a.ln() - psi(a)), a0);
            vec![a, mean / a]
        }
        Fam::Weibull => {
            positive("Weibull")?;
            let mx = x.iter().cloned().fold(0.0, f64::max);
            let z: Vec<f64> = x.iter().map(|v| v / mx).collect();
            let ml = z.iter().map(|v| v.ln()).sum::<f64>() / n;
            let g = |b: f64| {
                let (mut s0, mut s1) = (0.0, 0.0);
                for &v in &z {
                    let w = v.powf(b);
                    s0 += w;
                    s1 += w * v.ln();
                }
                s1 / s0 - 1.0 / b - ml
            };
            let b = root_log(g, 1.0);
            let a = (z.iter().map(|v| v.powf(b)).sum::<f64>() / n).powf(1.0 / b) * mx;
            vec![a, b]
        }
        Fam::Beta => {
            if x.iter().any(|&v| v <= 0.0 || v >= 1.0) {
                return Err(Error::msg("fitdist: the beta distribution needs data between 0 and 1"));
            }
            let l1 = x.iter().map(|v| v.ln()).sum::<f64>() / n;
            let l2 = x.iter().map(|v| (-v).ln_1p()).sum::<f64>() / n;
            let v = x.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / n;
            let k = (mean * (1.0 - mean) / v - 1.0).max(1e-3);
            let (mut a, mut b) = (mean * k, (1.0 - mean) * k);
            // Newton's method on the log-parameters
            let tri = |z: f64| {
                let h = 1e-5 * z.max(1e-3);
                (psi(z + h) - psi(z - h)) / (2.0 * h)
            };
            for _ in 0..200 {
                let f1 = psi(a) - psi(a + b) - l1;
                let f2 = psi(b) - psi(a + b) - l2;
                let (ta, tb, tab) = (tri(a), tri(b), tri(a + b));
                let (j11, j12, j21, j22) = ((ta - tab) * a, -tab * b, -tab * a, (tb - tab) * b);
                let det = j11 * j22 - j12 * j21;
                let da = (j22 * f1 - j12 * f2) / det;
                let db = (-j21 * f1 + j11 * f2) / det;
                a *= (-da.clamp(-2.0, 2.0)).exp();
                b *= (-db.clamp(-2.0, 2.0)).exp();
                if da.abs().max(db.abs()) < 1e-15 {
                    break;
                }
            }
            vec![a, b]
        }
        Fam::Uniform => return Err(Error::msg("fitdist does not fit the uniform distribution").hint("use makedist(\"Uniform\", \"Lower\", min(x), \"Upper\", max(x))")),
        Fam::Nakagami => {
            positive("Nakagami")?;
            // x² is gamma with shape mu and scale omega/mu
            let sq: Vec<f64> = x.iter().map(|v| v * v).collect();
            let g = fit(Fam::Gamma, &sq, f64::NAN)?;
            vec![g[0], g[0] * g[1]]
        }
        Fam::InverseGaussian => {
            positive("inverse Gaussian")?;
            let s = x.iter().map(|v| 1.0 / v - 1.0 / mean).sum::<f64>();
            if s <= 0.0 {
                return Err(Error::msg("fitdist: the inverse Gaussian fit needs data that are not all equal"));
            }
            vec![mean, n / s]
        }
        Fam::BirnbaumSaunders => {
            positive("Birnbaum-Saunders")?;
            // start from the modified moment estimates, then maximum likelihood
            let r = n / x.iter().map(|v| 1.0 / v).sum::<f64>();
            if mean <= r * (1.0 + 1e-14) {
                return Err(Error::msg("fitdist: the Birnbaum-Saunders fit needs data that are not all equal"));
            }
            let start = vec![(mean * r).sqrt(), (2.0 * ((mean / r).sqrt() - 1.0)).sqrt()];
            fit_numeric(fam, &start, |d| d.nll(x))
        }
        Fam::Burr => {
            positive("Burr")?;
            // start from the log-logistic fit (k = 1): ln x is logistic
            let l: Vec<f64> = x.iter().map(|v| v.ln()).collect();
            let ml = l.iter().sum::<f64>() / n;
            let sl = sd(&l, ml);
            if sl.is_nan() || sl <= 0.0 {
                return Err(Error::msg("fitdist: the Burr fit needs data that are not all equal"));
            }
            let ll = fit_numeric(Fam::Logistic, &[ml, sl * 3f64.sqrt() / std::f64::consts::PI], |d| d.nll(&l));
            let start = vec![ll[0].exp(), 1.0 / ll[1], 1.0];
            fit_numeric(fam, &start, |d| d.nll(x))
        }
        Fam::Gev => {
            let sdv = sd(x, mean);
            if sdv.is_nan() || sdv <= 0.0 {
                return Err(Error::msg("fitdist: the generalized extreme value fit needs data that are not all equal"));
            }
            // Gumbel moments for the scale and location, the best of a few shapes to start from
            let sg = sdv * 6f64.sqrt() / std::f64::consts::PI;
            let mu0 = mean - std::f64::consts::EULER_GAMMA * sg;
            let (lo, hi) = x.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
            let mut best: Option<(f64, Vec<f64>)> = None;
            for k in [-0.4, -0.2, -0.05, 0.05, 0.2, 0.4] {
                // keep every value inside the support: 1 + k (x − mu)/sigma > 0
                let sig = if k > 0.0 { sg.max(1.01 * k * (mu0 - lo)) } else { sg.max(1.01 * -k * (hi - mu0)) };
                let st = vec![k, sig, mu0];
                let v = Dist { fam, p: st.clone() }.nll(x);
                if v.is_finite() && best.as_ref().is_none_or(|b| v < b.0) {
                    best = Some((v, st));
                }
            }
            let start = best.map_or(vec![0.0, sg, mu0], |b| b.1);
            fit_numeric(fam, &start, |d| d.nll(x))
        }
        Fam::GeneralizedPareto => {
            // ntrials carries the threshold theta here (0 when not given)
            let theta = if ntrials.is_nan() { 0.0 } else { ntrials };
            if x.iter().any(|&v| v < theta) {
                return Err(Error::msg(format!("fitdist: generalized Pareto data must be at least the threshold theta = {theta}")).hint("set the threshold with \"Theta\", e.g. fitdist(x, \"GeneralizedPareto\", \"Theta\", min(x))"));
            }
            let y: Vec<f64> = x.iter().map(|v| v - theta).collect();
            let m = y.iter().sum::<f64>() / n;
            let v = y.iter().map(|a| (a - m).powi(2)).sum::<f64>() / (n - 1.0);
            if v.is_nan() || v <= 0.0 {
                return Err(Error::msg("fitdist: the generalized Pareto fit needs data that are not all equal"));
            }
            // moments to start, kept inside the support (x − theta < −sigma/k when k < 0)
            let ymax = y.iter().cloned().fold(0.0, f64::max);
            let mut k0 = 0.5 * (1.0 - m * m / v);
            let mut s0 = 0.5 * m * (m * m / v + 1.0);
            if k0 < 0.0 && ymax >= -s0 / k0 {
                k0 = -0.9 * s0 / ymax;
                s0 = s0.max(1e-9);
            }
            if !s0.is_finite() || s0 <= 0.0 {
                k0 = 0.0;
                s0 = m;
            }
            let t = minimise(|t| Dist { fam, p: vec![t[0], t[1].exp(), theta] }.nll(x), vec![k0, s0.ln()]);
            vec![t[0], t[1].exp(), theta]
        }
        Fam::Logistic | Fam::Rician | Fam::TLocationScale => {
            if fam == Fam::Rician {
                positive("Rician")?;
            }
            let mut sorted = x.to_vec();
            sorted.sort_by(f64::total_cmp);
            let med = sorted[sorted.len() / 2];
            let sdv = sd(x, mean);
            if sdv.is_nan() || sdv <= 0.0 {
                return Err(Error::msg(format!("fitdist: the {} fit needs data that are not all equal", fam.name())));
            }
            let start = match fam {
                Fam::Logistic => vec![mean, sdv * 3f64.sqrt() / std::f64::consts::PI],
                Fam::Rician => {
                    let m2 = x.iter().map(|v| v * v).sum::<f64>() / n;
                    let s0 = (m2 - 2.0 * sdv * sdv).max(0.01 * m2).sqrt();
                    vec![s0, ((m2 - s0 * s0) / 2.0).max(1e-4 * m2).sqrt()]
                }
                _ => {
                    let mut dev: Vec<f64> = x.iter().map(|v| (v - med).abs()).collect();
                    dev.sort_by(f64::total_cmp);
                    let mad = 1.4826 * dev[dev.len() / 2];
                    vec![med, if mad > 0.0 { mad } else { sdv }, 5.0]
                }
            };
            fit_numeric(fam, &start, |d| d.nll(x))
        }
    })
}

/// A maximum-likelihood fit by Newton's method from `start`, on the logarithms of the
/// positive parameters.
fn fit_numeric(fam: Fam, start: &[f64], nll: impl Fn(&Dist) -> f64) -> Vec<f64> {
    let to = |p: &[f64]| -> Vec<f64> { p.iter().enumerate().map(|(i, v)| if fam.unbounded(i) { *v } else { v.ln() }).collect() };
    let from = |t: &[f64]| -> Vec<f64> { t.iter().enumerate().map(|(i, v)| if fam.unbounded(i) { *v } else { v.exp() }).collect() };
    from(&minimise(|t| nll(&Dist { fam, p: from(t) }), to(start)))
}

/// The covariance of the estimates (inverse Fisher information; the normal family with
/// n − 1 as MATLAB).
fn covariance(d: &Dist, x: &[f64]) -> Matrix {
    let n = x.len() as f64;
    let p = &d.p;
    match d.fam {
        Fam::Normal | Fam::Lognormal => Matrix::new(2, 2, vec![p[1] * p[1] / n, 0.0, 0.0, p[1] * p[1] / (2.0 * (n - 1.0))]),
        Fam::Exponential => Matrix::new(1, 1, vec![p[0] * p[0] / n]),
        Fam::Poisson => Matrix::new(1, 1, vec![p[0] / n]),
        Fam::Rayleigh => Matrix::new(1, 1, vec![p[0] * p[0] / (4.0 * n)]),
        Fam::Binomial => Matrix::new(2, 2, vec![0.0, 0.0, 0.0, p[1] * (1.0 - p[1]) / (n * p[0])]),
        Fam::Gamma | Fam::Weibull | Fam::Beta => {
            // the observed information: the exact Hessian of the negative log-likelihood
            let (a, b) = (p[0], p[1]);
            let (h11, h12, h22) = match d.fam {
                Fam::Gamma => {
                    let sx: f64 = x.iter().sum();
                    (n * trigamma(a), n / b, -n * a / (b * b) + 2.0 * sx / b.powi(3))
                }
                Fam::Weibull => {
                    let (mut s0, mut s1, mut s2) = (0.0, 0.0, 0.0);
                    for &v in x {
                        let lz = (v / a).ln();
                        let w = (b * lz).exp();
                        s0 += w;
                        s1 += w * lz;
                        s2 += w * lz * lz;
                    }
                    (-n * b / (a * a) + b * (b + 1.0) / (a * a) * s0, n / a - s0 / a - b / a * s1, n / (b * b) + s2)
                }
                _ => {
                    let t = trigamma(a + b);
                    (n * (trigamma(a) - t), -n * t, n * (trigamma(b) - t))
                }
            };
            let det = h11 * h22 - h12 * h12;
            Matrix::new(2, 2, vec![h22 / det, -h12 / det, -h12 / det, h11 / det])
        }
        Fam::GeneralizedPareto => {
            // the threshold theta is fixed: no variance
            let h = hessian_inverse(&p[..2], |q| Dist { fam: d.fam, p: vec![q[0], q[1], p[2]] }.nll(x));
            Matrix::new(3, 3, vec![h.get(0, 0), h.get(1, 0), 0.0, h.get(0, 1), h.get(1, 1), 0.0, 0.0, 0.0, 0.0])
        }
        _ => hessian_inverse(p, |q| Dist { fam: d.fam, p: q.to_vec() }.nll(x)),
    }
}

/// The inverse of the numerical Hessian of f at p (central differences, steps 1e-4 of each value).
fn hessian_inverse(p: &[f64], f: impl Fn(&[f64]) -> f64) -> Matrix {
    let k = p.len();
    let mut h = Matrix::zeros(k, k);
    // a parameter near 0 takes its step from the size of the others
    let big = p.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let step: Vec<f64> = p.iter().map(|v| 1e-4 * v.abs().max(1e-2 * big).max(1e-8)).collect();
    for i in 0..k {
        for j in 0..k {
            let at = |si: f64, sj: f64| {
                let mut q = p.to_vec();
                q[i] += si * step[i];
                q[j] += sj * step[j];
                f(&q)
            };
            let v = (at(1.0, 1.0) - at(1.0, -1.0) - at(-1.0, 1.0) + at(-1.0, -1.0)) / (4.0 * step[i] * step[j]);
            h.set(i, j, v);
        }
    }
    h.inv().unwrap_or_else(|_| Matrix::new(k, k, vec![f64::NAN; k * k]))
}

/// 100(1 − alpha)% confidence intervals of the parameters: exact for the normal,
/// lognormal, exponential and Poisson fits, otherwise normal approximations (on the log
/// scale for positive parameters).
fn intervals(d: &Dist, x: &[f64], alpha: f64) -> Matrix {
    let n = x.len() as f64;
    let p = &d.p;
    let z = -norminv(alpha / 2.0, 0.0, 1.0);
    let cols: Vec<[f64; 2]> = match d.fam {
        Fam::Normal | Fam::Lognormal => {
            let t = tinv(1.0 - alpha / 2.0, n - 1.0);
            let se = p[1] / n.sqrt();
            vec![
                [p[0] - t * se, p[0] + t * se],
                [p[1] * ((n - 1.0) / chi2inv(1.0 - alpha / 2.0, n - 1.0)).sqrt(), p[1] * ((n - 1.0) / chi2inv(alpha / 2.0, n - 1.0)).sqrt()],
            ]
        }
        Fam::Exponential => vec![[2.0 * n * p[0] / chi2inv(1.0 - alpha / 2.0, 2.0 * n), 2.0 * n * p[0] / chi2inv(alpha / 2.0, 2.0 * n)]],
        Fam::Poisson => {
            let s = p[0] * n;
            let lo = if s == 0.0 { 0.0 } else { chi2inv(alpha / 2.0, 2.0 * s) / (2.0 * n) };
            vec![[lo, chi2inv(1.0 - alpha / 2.0, 2.0 * (s + 1.0)) / (2.0 * n)]]
        }
        Fam::Binomial => {
            // Clopper–Pearson, as binofit
            let (k, m) = (p[1] * p[0] * n, p[0] * n);
            let beta_inv = |q: f64, a: f64, b: f64| Dist { fam: Fam::Beta, p: vec![a, b] }.icdf(q);
            let lo = if k == 0.0 { 0.0 } else { beta_inv(alpha / 2.0, k, m - k + 1.0) };
            let hi = if k == m { 1.0 } else { beta_inv(1.0 - alpha / 2.0, k + 1.0, m - k) };
            vec![[p[0], p[0]], [lo, hi]]
        }
        _ => {
            let c = covariance(d, x);
            p.iter()
                .enumerate()
                .map(|(i, &v)| {
                    let se = c.get(i, i).sqrt();
                    if d.fam.unbounded(i) {
                        return [v - z * se, v + z * se];
                    }
                    let ls = se / v;
                    [v * (-z * ls).exp(), v * (z * ls).exp()]
                })
                .collect()
        }
    };
    let k = cols.len();
    Matrix::new(2, k, cols.into_iter().flatten().collect())
}

// ---------------------------------------------------------------- censored data and frequencies

/// Data with censoring codes and frequencies (how often each value occurs). The code c is
/// 0 for an exact value x, 1 for a right-censored one (x is a lower bound, such as the time
/// of a unit still working when the test ended), −1 for a left-censored one (x is an upper
/// bound) and 2 for an interval [x, u]; u is x except for intervals.
#[derive(Clone, Debug)]
struct Sample {
    x: Vec<f64>,
    c: Vec<i8>,
    u: Vec<f64>,
    f: Vec<f64>,
}

impl Sample {
    fn censored(&self) -> bool {
        self.c.iter().any(|&c| c != 0)
    }
    /// Only exact and right-censored values (the closed forms hold).
    fn right_only(&self) -> bool {
        self.c.iter().all(|&c| c == 0 || c == 1)
    }
    /// The values repeated by their frequencies (for data without censoring).
    fn expand(&self) -> Vec<f64> {
        self.x.iter().zip(&self.f).flat_map(|(&x, &f)| std::iter::repeat_n(x, f as usize)).collect()
    }
    /// The number of uncensored values.
    fn observed(&self) -> f64 {
        self.c.iter().zip(&self.f).filter(|(c, _)| **c == 0).map(|(_, f)| f).sum()
    }
    /// Σ f·g(x) over all values.
    fn sum(&self, g: impl Fn(f64) -> f64) -> f64 {
        self.x.iter().zip(&self.f).map(|(&x, &f)| f * g(x)).sum()
    }
    /// Σ f·g(x) over the uncensored values.
    fn sum_observed(&self, g: impl Fn(f64) -> f64) -> f64 {
        self.x.iter().zip(&self.f).zip(&self.c).filter(|(_, c)| **c == 0).map(|((&x, &f), _)| f * g(x)).sum()
    }
}

/// The sample of a fit: the values of x with their censoring flags and frequencies (each
/// empty or missing for none). NaN values and zero frequencies are left out. A flag is
/// right-censoring when not 0; with `left`, −1 is left-censoring (mle).
fn sample(x: &[f64], cens: Option<&Value>, freq: Option<&Value>, fname: &str) -> Result<Sample> {
    sample_coded(x, None, cens, freq, fname, false)
}

/// The sample of mle: x a vector with censoring −1, 0 or 1, or an n×2 matrix of intervals
/// [lower upper] (equal for an exact value, −Inf for left- and Inf for right-censoring).
fn sample_mle(m: &Matrix, cens: Option<&Value>, freq: Option<&Value>) -> Result<Sample> {
    if m.cols == 2 && m.rows > 1 {
        let (lo, hi) = m.data.split_at(m.rows);
        return sample_coded(lo, Some(hi), None, freq, "mle", true);
    }
    sample_coded(&m.data, None, cens, freq, "mle", true)
}

fn sample_coded(x: &[f64], upper: Option<&[f64]>, cens: Option<&Value>, freq: Option<&Value>, fname: &str, left: bool) -> Result<Sample> {
    let flags = |v: Option<&Value>, what: &str| -> Result<Option<Vec<f64>>> {
        match v {
            None => Ok(None),
            Some(v) => {
                let m = v.to_matrix()?;
                if m.is_empty() {
                    Ok(None)
                } else if m.numel() != x.len() {
                    Err(Error::msg(format!("{fname}: the {what} must have one value for each data value")))
                } else {
                    Ok(Some(m.data.to_vec()))
                }
            }
        }
    };
    let c = flags(cens, "censoring")?;
    let f = flags(freq, "frequencies")?;
    if let Some(f) = &f {
        if f.iter().any(|v| !(*v >= 0.0 && v.fract() == 0.0)) {
            return Err(Error::msg(format!("{fname}: the frequencies must be whole numbers, 0 or more")));
        }
    }
    if left {
        if let Some(c) = &c {
            if c.iter().any(|&v| v != 0.0 && v != 1.0 && v != -1.0) {
                return Err(Error::msg(format!("{fname}: censoring values are 0 (exact), 1 (right-censored) or -1 (left-censored)")).hint("give intervals as an n×2 matrix [lower upper] of data"));
            }
        }
    }
    let mut s = Sample { x: Vec::new(), c: Vec::new(), u: Vec::new(), f: Vec::new() };
    for (i, &v) in x.iter().enumerate() {
        let fi = f.as_ref().map_or(1.0, |f| f[i]);
        let hi = upper.map_or(v, |u| u[i]);
        if v.is_nan() || hi.is_nan() || fi == 0.0 {
            continue;
        }
        let (x, code, u) = match upper {
            Some(_) => {
                if v > hi || (v.is_infinite() && v == hi) {
                    return Err(Error::msg(format!("{fname}: each interval needs lower ≤ upper, not both infinite")));
                }
                if v == hi { (v, 0, v) } else if v == f64::NEG_INFINITY { (hi, -1, hi) } else if hi == f64::INFINITY { (v, 1, v) } else { (v, 2, hi) }
            }
            None => {
                let ci = c.as_ref().map_or(0.0, |c| c[i]);
                (v, if ci == 0.0 { 0 } else if left && ci < 0.0 { -1 } else { 1 }, v)
            }
        };
        s.x.push(x);
        s.c.push(code);
        s.u.push(u);
        s.f.push(fi);
    }
    Ok(s)
}

impl Dist {
    fn log_pdf(&self, x: f64) -> f64 {
        let p = &self.p;
        match self.fam {
            Fam::Normal => {
                let z = (x - p[0]) / p[1];
                -0.5 * z * z - p[1].ln() - 0.5 * (2.0 * std::f64::consts::PI).ln()
            }
            Fam::Lognormal if x > 0.0 => {
                let z = (x.ln() - p[0]) / p[1];
                -0.5 * z * z - p[1].ln() - 0.5 * (2.0 * std::f64::consts::PI).ln() - x.ln()
            }
            _ if !self.valid() || x.is_nan() => f64::NAN,
            Fam::Logistic => {
                let z = ((x - p[0]) / p[1]).abs();
                -z - 2.0 * (-z).exp().ln_1p() - p[1].ln()
            }
            Fam::Nakagami => {
                if x <= 0.0 {
                    return if x == 0.0 && p[0] < 0.5 { f64::INFINITY } else { f64::NEG_INFINITY };
                }
                std::f64::consts::LN_2 + p[0] * (p[0] / p[1]).ln() - gammaln(p[0]) + (2.0 * p[0] - 1.0) * x.ln() - p[0] * x * x / p[1]
            }
            Fam::Rician => {
                if x <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                let v = p[1] * p[1];
                // ln I0(z) = z + ln of the scaled I0
                let z = x * p[0] / v;
                x.ln() - v.ln() - (x - p[0]).powi(2) / (2.0 * v) + bessel_ie(0.0, z).ln()
            }
            Fam::TLocationScale => {
                let (z, nu) = ((x - p[0]) / p[1], p[2]);
                gammaln((nu + 1.0) / 2.0) - gammaln(nu / 2.0) - p[1].ln() - 0.5 * (nu * std::f64::consts::PI).ln() - (nu + 1.0) / 2.0 * (z * z / nu).ln_1p()
            }
            Fam::Burr => {
                if x <= 0.0 {
                    return if x == 0.0 && p[1] < 1.0 { f64::INFINITY } else if x == 0.0 && p[1] == 1.0 { (p[2] / p[0]).ln() } else { f64::NEG_INFINITY };
                }
                let lz = (x / p[0]).ln();
                p[2].ln() + p[1].ln() - p[0].ln() + (p[1] - 1.0) * lz - (p[2] + 1.0) * log1p_exp(p[1] * lz)
            }
            Fam::BirnbaumSaunders => {
                if x <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                let (r, ir) = ((x / p[0]).sqrt(), (p[0] / x).sqrt());
                let t = (r - ir) / p[1];
                (r + ir).ln() - (2.0 * p[1] * x).ln() - 0.5 * t * t - 0.5 * (2.0 * std::f64::consts::PI).ln()
            }
            Fam::InverseGaussian => {
                if x <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                0.5 * (p[1] / (2.0 * std::f64::consts::PI * x.powi(3))).ln() - p[1] * (x - p[0]).powi(2) / (2.0 * p[0] * p[0] * x)
            }
            Fam::Gev => {
                let (k, z) = (p[0], (x - p[2]) / p[1]);
                if k.abs() < 1e-12 {
                    return -p[1].ln() - z - (-z).exp();
                }
                let t = 1.0 + k * z;
                if t <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                -p[1].ln() - (1.0 + 1.0 / k) * t.ln() - t.powf(-1.0 / k)
            }
            Fam::GeneralizedPareto => {
                let (k, z) = (p[0], (x - p[2]) / p[1]);
                if z < 0.0 {
                    return f64::NEG_INFINITY;
                }
                if k.abs() < 1e-12 {
                    return -p[1].ln() - z;
                }
                let t = 1.0 + k * z;
                if t <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                -p[1].ln() - (1.0 + 1.0 / k) * t.ln()
            }
            _ => self.pdf(x).ln(),
        }
    }

    /// The logarithm of the survival function 1 − cdf(x), accurate in the upper tail.
    fn log_sf(&self, x: f64) -> f64 {
        let p = &self.p;
        if !self.valid() {
            return f64::NAN;
        }
        match self.fam {
            Fam::Normal => normcdf(-(x - p[0]) / p[1], 0.0, 1.0).ln(),
            Fam::Lognormal => if x <= 0.0 { 0.0 } else { normcdf(-(x.ln() - p[0]) / p[1], 0.0, 1.0).ln() },
            Fam::Exponential => if x <= 0.0 { 0.0 } else { -x / p[0] },
            Fam::Weibull => if x <= 0.0 { 0.0 } else { -(x / p[0]).powf(p[1]) },
            Fam::Rayleigh => -x * x / (2.0 * p[0] * p[0]),
            Fam::Gamma => if x <= 0.0 { 0.0 } else { gammainc_pq(x / p[1], p[0]).1.ln() },
            Fam::Beta => if x <= 0.0 { 0.0 } else if x >= 1.0 { f64::NEG_INFINITY } else { betainc_pq(x, p[0], p[1]).1.ln() },
            Fam::Logistic => -log1p_exp((x - p[0]) / p[1]),
            Fam::Nakagami => if x <= 0.0 { 0.0 } else { gammainc_pq(p[0] * x * x / p[1], p[0]).1.ln() },
            Fam::Rician => if x <= 0.0 { 0.0 } else if x <= p[0] + p[1] { (1.0 - self.cdf(x)).ln() } else { self.rician_sf(x).ln() },
            Fam::TLocationScale => tcdf(-(x - p[0]) / p[1], p[2]).ln(),
            Fam::Burr => if x <= 0.0 { 0.0 } else { -p[2] * log1p_exp(p[1] * (x / p[0]).ln()) },
            Fam::BirnbaumSaunders => if x <= 0.0 { 0.0 } else { normcdf(-bisa_t(x, p[0], p[1]), 0.0, 1.0).ln() },
            Fam::Gev => {
                let (k, z) = (p[0], (x - p[2]) / p[1]);
                let e = if k.abs() < 1e-12 {
                    (-z).exp()
                } else {
                    let t = 1.0 + k * z;
                    if t <= 0.0 {
                        return if k > 0.0 { 0.0 } else { f64::NEG_INFINITY };
                    }
                    t.powf(-1.0 / k)
                };
                (-(-e).exp_m1()).ln()
            }
            Fam::GeneralizedPareto => {
                let (k, z) = (p[0], (x - p[2]) / p[1]);
                if z <= 0.0 {
                    return 0.0;
                }
                if k.abs() < 1e-12 {
                    return -z;
                }
                let t = 1.0 + k * z;
                if t <= 0.0 { f64::NEG_INFINITY } else { -(t.ln()) / k }
            }
            _ => (1.0 - self.cdf(x)).ln(),
        }
    }

    /// The logarithm of cdf(x), accurate in the lower tail.
    fn log_cdf(&self, x: f64) -> f64 {
        let p = &self.p;
        if !self.valid() {
            return f64::NAN;
        }
        match self.fam {
            Fam::Normal => normcdf((x - p[0]) / p[1], 0.0, 1.0).ln(),
            Fam::Lognormal => if x <= 0.0 { f64::NEG_INFINITY } else { normcdf((x.ln() - p[0]) / p[1], 0.0, 1.0).ln() },
            Fam::Exponential => (-(-x / p[0]).exp_m1()).ln(),
            Fam::Weibull => (-(-(x / p[0]).powf(p[1])).exp_m1()).ln(),
            Fam::Rayleigh => (-(-x * x / (2.0 * p[0] * p[0])).exp_m1()).ln(),
            Fam::Logistic => -log1p_exp(-(x - p[0]) / p[1]),
            Fam::TLocationScale => tcdf((x - p[0]) / p[1], p[2]).ln(),
            _ => self.cdf(x).ln(),
        }
    }

    /// The logarithm of the probability of [l, u], from the tail where it is accurate.
    fn log_between(&self, l: f64, u: f64) -> f64 {
        let m = self.icdf(0.5);
        if l >= m {
            // both in the upper tail: sf(l) − sf(u) = sf(l)·(1 − e^{log sf(u) − log sf(l)})
            let (a, b) = (self.log_sf(l), self.log_sf(u));
            a + (-(b - a).exp_m1()).ln()
        } else if u <= m {
            let (a, b) = (self.log_cdf(u), self.log_cdf(l));
            a + (-(b - a).exp_m1()).ln()
        } else {
            (1.0 - self.cdf(l) - (1.0 - self.cdf(u)).max(0.0)).ln()
        }
    }

    /// The negative log-likelihood of censored data with frequencies.
    fn nll_censored(&self, s: &Sample) -> f64 {
        (0..s.x.len())
            .map(|i| {
                let x = s.x[i];
                -s.f[i] * match s.c[i] {
                    0 => self.log_pdf(x),
                    1 => self.log_sf(x),
                    -1 => self.log_cdf(x),
                    _ => self.log_between(x, s.u[i]),
                }
            })
            .sum()
    }
}

/// The minimum of f near t: Newton's method with central-difference derivatives and a
/// halving line search (gradient descent where the Hessian is not positive definite).
fn minimise(f: impl Fn(&[f64]) -> f64, mut t: Vec<f64>) -> Vec<f64> {
    let k = t.len();
    let shifted = |t: &[f64], i: usize, d: f64| {
        let mut q = t.to_vec();
        q[i] += d;
        q
    };
    for _ in 0..200 {
        let f0 = f(&t);
        let hg: Vec<f64> = t.iter().map(|v| 1e-6 * v.abs().max(1.0)).collect();
        let g: Vec<f64> = (0..k).map(|i| (f(&shifted(&t, i, hg[i])) - f(&shifted(&t, i, -hg[i]))) / (2.0 * hg[i])).collect();
        let hinv = hessian_inverse(&t, &f);
        let mut d: Vec<f64> = (0..k).map(|i| -(0..k).map(|j| hinv.get(i, j) * g[j]).sum::<f64>()).collect();
        let slope = d.iter().zip(&g).map(|(a, b)| a * b).sum::<f64>();
        if slope.is_nan() || slope >= 0.0 {
            d = g.iter().map(|v| -v).collect();
        }
        let mut step = 1.0;
        let mut moved = false;
        while step > 1e-12 {
            let q: Vec<f64> = t.iter().zip(&d).map(|(a, b)| a + step * b).collect();
            let fq = f(&q);
            if fq.is_finite() && fq <= f0 {
                moved = q != t;
                t = q;
                break;
            }
            step /= 2.0;
        }
        if !moved || d.iter().map(|v| (step * v).abs()).fold(0.0, f64::max) < 1e-13 {
            break;
        }
    }
    t
}

/// Maximum-likelihood estimates from censored data with frequencies: closed forms for the
/// exponential and Rayleigh fits, the profile equation of the shape for the Weibull fit,
/// Newton's method on the log-likelihood otherwise.
fn fit_censored(fam: Fam, s: &Sample, theta: f64) -> Result<Vec<f64>> {
    let name = fam.name();
    if fam == Fam::GeneralizedPareto {
        return fit_censored_gp(s, if theta.is_nan() { 0.0 } else { theta });
    }
    if matches!(fam, Fam::Poisson | Fam::Binomial | Fam::Uniform) {
        return Err(Error::msg(format!("censored data cannot be fitted with the {name} distribution")));
    }
    let r = s.observed();
    if s.right_only() && r < 1.0 {
        return Err(Error::msg("a censored fit needs at least one value that is not censored"));
    }
    if s.c.iter().all(|&c| c == 1) || s.c.iter().all(|&c| c == -1) {
        return Err(Error::msg("a censored fit needs values that are not all censored on one side"));
    }
    let positive = fam.positive_data();
    // interval and left-censored bounds may be 0 for the positive families
    let bad = |i: usize| {
        let v = s.x[i];
        match s.c[i] {
            0 | 1 => v <= 0.0 && !(fam == Fam::Exponential && v == 0.0),
            _ => v < 0.0 || s.u[i] <= 0.0,
        }
    };
    if positive && (0..s.x.len()).any(bad) {
        return Err(Error::msg(format!("the {name} distribution needs positive data")));
    }
    if fam == Fam::Beta && s.u.iter().any(|&v| v >= 1.0) {
        return Err(Error::msg("the beta distribution needs data between 0 and 1"));
    }
    if !s.right_only() {
        return Ok(fit_by_newton(fam, s));
    }
    Ok(match fam {
        Fam::Exponential => vec![s.sum(|x| x) / r],
        Fam::Rayleigh => vec![(s.sum(|x| x * x) / (2.0 * r)).sqrt()],
        Fam::Weibull => {
            // Σ x^b ln x / Σ x^b − 1/b − mean of ln x over the uncensored values = 0, increasing in b
            let mx = s.x.iter().cloned().fold(0.0, f64::max);
            let ml = s.sum_observed(|x| (x / mx).ln()) / r;
            let g = |b: f64| s.sum(|x| (x / mx).powf(b) * (x / mx).ln()) / s.sum(|x| (x / mx).powf(b)) - 1.0 / b - ml;
            let b = root_log(g, 1.0);
            vec![(s.sum(|x| (x / mx).powf(b)) / r).powf(1.0 / b) * mx, b]
        }
        _ => fit_by_newton(fam, s),
    })
}

/// The censored generalized Pareto fit: the threshold theta stays fixed, k and sigma maximise
/// the likelihood, from the fit that takes each value at a representative point as exact.
fn fit_censored_gp(s: &Sample, theta: f64) -> Result<Vec<f64>> {
    let fam = Fam::GeneralizedPareto;
    let below = (0..s.x.len()).any(|i| match s.c[i] {
        -1 => s.x[i] <= theta,
        _ => s.x[i] < theta,
    });
    if below {
        return Err(Error::msg(format!("generalized Pareto data must be at least the threshold theta = {theta}")).hint("set the threshold with \"Theta\""));
    }
    if s.c.iter().all(|&c| c == 1) {
        return Err(Error::msg("a censored fit needs at least one value that is not censored"));
    }
    let rep: Vec<f64> = (0..s.x.len())
        .flat_map(|i| {
            let v = match s.c[i] {
                2 => (s.x[i] + s.u[i]) / 2.0,
                -1 => (s.x[i] + theta) / 2.0,
                _ => s.x[i],
            };
            std::iter::repeat_n(v, s.f[i] as usize)
        })
        .collect();
    let start = fit(fam, &rep, theta).unwrap_or_else(|_| vec![0.0, 1.0, theta]);
    // k > −1, where the likelihood is bounded: k = −1 + e^t
    let k0 = start[0].max(-0.9);
    let t = minimise(|t| Dist { fam, p: vec![t[0].exp() - 1.0, t[1].exp(), theta] }.nll_censored(s), vec![(k0 + 1.0).ln(), start[1].ln()]);
    let p = vec![t[0].exp() - 1.0, t[1].exp(), theta];
    if !(Dist { fam, p: p.clone() }).nll_censored(s).is_finite() {
        return Err(Error::msg("the censored generalized Pareto fit did not converge"));
    }
    Ok(p)
}

/// The censored fit by Newton's method on the log-likelihood (on the log of the positive
/// parameters), from the fit that takes each value at a representative point as exact: the
/// value, the finite end of a one-sided bound, or the middle of an interval.
fn fit_by_newton(fam: Fam, s: &Sample) -> Vec<f64> {
    let rep: Vec<f64> = (0..s.x.len())
        .flat_map(|i| {
            let v = match s.c[i] {
                2 if !fam.positive_data() || s.x[i] <= 0.0 => (s.x[i] + s.u[i]) / 2.0,
                2 => (s.x[i] * s.u[i]).sqrt(),
                -1 if fam.positive_data() => s.x[i] / 2.0,
                _ => s.x[i],
            };
            std::iter::repeat_n(v, s.f[i] as usize)
        })
        .collect();
    let start = fit(fam, &rep, f64::NAN).unwrap_or_else(|_| fam.info().3.to_vec());
    let start = if fam == Fam::Normal && (start[1].is_nan() || start[1] <= 0.0) { vec![start[0], 1.0] } else { start };
    fit_numeric(fam, &start, |d| d.nll_censored(s))
}

/// The covariance of censored estimates: the inverse of the observed information.
fn covariance_censored(d: &Dist, s: &Sample) -> Matrix {
    if d.fam == Fam::Exponential && s.right_only() {
        return Matrix::new(1, 1, vec![d.p[0] * d.p[0] / s.observed()]);
    }
    if d.fam == Fam::GeneralizedPareto {
        // the threshold theta is fixed: no variance
        let p = &d.p;
        let h = hessian_inverse(&p[..2], |q| Dist { fam: d.fam, p: vec![q[0], q[1], p[2]] }.nll_censored(s));
        return Matrix::new(3, 3, vec![h.get(0, 0), h.get(1, 0), 0.0, h.get(0, 1), h.get(1, 1), 0.0, 0.0, 0.0, 0.0]);
    }
    hessian_inverse(&d.p, |q| Dist { fam: d.fam, p: q.to_vec() }.nll_censored(s))
}

/// Intervals of censored estimates: for the exponential mean (and the Rayleigh B) the
/// chi-square interval with 2r degrees of freedom (r values not censored); otherwise normal approximations, on the
/// log scale for the positive parameters (all but the normal and lognormal mu).
fn intervals_censored(d: &Dist, s: &Sample, alpha: f64) -> Matrix {
    let p = &d.p;
    if d.fam == Fam::Exponential && s.right_only() {
        let (t, r) = (2.0 * s.sum(|x| x), s.observed());
        return Matrix::new(2, 1, vec![t / chi2inv(1.0 - alpha / 2.0, 2.0 * r), t / chi2inv(alpha / 2.0, 2.0 * r)]);
    }
    if d.fam == Fam::Rayleigh && s.right_only() {
        // x² is exponential with mean 2B²
        let (t, r) = (s.sum(|x| x * x), s.observed());
        return Matrix::new(2, 1, vec![(t / chi2inv(1.0 - alpha / 2.0, 2.0 * r)).sqrt(), (t / chi2inv(alpha / 2.0, 2.0 * r)).sqrt()]);
    }
    let z = -norminv(alpha / 2.0, 0.0, 1.0);
    let c = covariance_censored(d, s);
    let cols: Vec<f64> = p
        .iter()
        .enumerate()
        .flat_map(|(i, &v)| {
            let se = c.get(i, i).sqrt();
            if d.fam.unbounded(i) {
                [v - z * se, v + z * se]
            } else {
                [v * (-z * se / v).exp(), v * (z * se / v).exp()]
            }
        })
        .collect();
    Matrix::new(2, p.len(), cols)
}

// ---------------------------------------------------------------- the object

#[derive(Debug)]
struct PdData {
    d: Dist,
    /// the data of a fit (repeated by their frequencies when nothing is censored)
    x: Option<Vec<f64>>,
    /// the data of a fit with censoring or frequencies, as given
    s: Option<Sample>,
    /// a kernel density (d is then not used)
    kernel: Option<Rc<Kernel>>,
    /// the interval of a truncated distribution
    trunc: Option<(f64, f64)>,
}

impl PdData {
    fn new(d: Dist, x: Option<Vec<f64>>, s: Option<Sample>) -> PdData {
        PdData { d, x, s, kernel: None, trunc: None }
    }
    fn law(&self) -> Law {
        let base = match &self.kernel {
            Some(k) => Base::Kernel(k.clone()),
            None => Base::Param(self.d.clone()),
        };
        Law { base, trunc: self.trunc }
    }
    fn censored(&self) -> Option<&Sample> {
        self.s.as_ref().filter(|s| s.censored())
    }
    fn intervals(&self, alpha: f64) -> Option<Matrix> {
        match self.censored() {
            Some(s) => Some(intervals_censored(&self.d, s, alpha)),
            None => self.x.as_ref().map(|x| intervals(&self.d, x, alpha)),
        }
    }
    fn covariance(&self) -> Option<Matrix> {
        match self.censored() {
            Some(s) => Some(covariance_censored(&self.d, s)),
            None => self.x.as_ref().map(|x| covariance(&self.d, x)),
        }
    }
    fn nll(&self) -> Option<f64> {
        match self.censored() {
            Some(s) => Some(self.d.nll_censored(s)),
            None => self.x.as_ref().map(|x| self.d.nll(x)),
        }
    }
}

#[derive(Clone, Debug)]
struct ProbDist(Rc<RefCell<PdData>>);

fn class_name(f: Fam) -> &'static str {
    match f {
        Fam::Normal => "prob.NormalDistribution",
        Fam::Lognormal => "prob.LognormalDistribution",
        Fam::Exponential => "prob.ExponentialDistribution",
        Fam::Gamma => "prob.GammaDistribution",
        Fam::Weibull => "prob.WeibullDistribution",
        Fam::Beta => "prob.BetaDistribution",
        Fam::Rayleigh => "prob.RayleighDistribution",
        Fam::Logistic => "prob.LogisticDistribution",
        Fam::Nakagami => "prob.NakagamiDistribution",
        Fam::Rician => "prob.RicianDistribution",
        Fam::TLocationScale => "prob.tLocationScaleDistribution",
        Fam::Burr => "prob.BurrDistribution",
        Fam::BirnbaumSaunders => "prob.BirnbaumSaundersDistribution",
        Fam::InverseGaussian => "prob.InverseGaussianDistribution",
        Fam::Gev => "prob.GeneralizedExtremeValueDistribution",
        Fam::GeneralizedPareto => "prob.GeneralizedParetoDistribution",
        Fam::Poisson => "prob.PoissonDistribution",
        Fam::Binomial => "prob.BinomialDistribution",
        Fam::Uniform => "prob.UniformDistribution",
    }
}

fn texts(v: &[&str]) -> Value {
    cell_val(CellArray::new(1, v.len(), v.iter().map(|s| Value::Char(s.to_string())).collect()))
}

impl Object for ProbDist {
    fn class(&self) -> &'static str {
        let pd = self.0.borrow();
        if pd.kernel.is_some() { "prob.KernelDistribution" } else { class_name(pd.d.fam) }
    }
    fn display(&self, name: &str) -> String {
        let pd = self.0.borrow();
        let cut = pd.trunc.map_or(String::new(), |(l, u)| format!("\n  Truncated to the interval [{}, {}]\n", fmt_num(l), fmt_num(u)));
        if let Some(k) = &pd.kernel {
            return format!("{name} =\n  KernelDistribution\n\n    Kernel = {}\n    Bandwidth = {}\n    Support = {}\n{cut}", k.shape.name(), fmt_num(k.h), support_text(k.support));
        }
        let d = &pd.d;
        let short = &class_name(d.fam)[5..];
        let names = d.fam.names();
        let w = names.iter().map(|n| n.len()).max().unwrap_or(1) + 4;
        let ci = pd.intervals(0.05);
        let mut s = format!("{name} =\n  {short}\n\n  {} distribution\n", d.fam.name());
        for (i, n) in names.iter().enumerate() {
            s += &format!("{n:>w$} = {}", fmt_num(d.p[i]));
            if let Some(c) = &ci {
                if !(d.fam == Fam::Binomial && i == 0) {
                    s += &format!("   [{}, {}]", fmt_num(c.get(0, i)), fmt_num(c.get(1, i)));
                }
            }
            s.push('\n');
        }
        s + &cut
    }
    fn describe(&self) -> String {
        let pd = self.0.borrow();
        let cut = pd.trunc.map_or(String::new(), |(l, u)| format!(", truncated to [{}, {}]", fmt_num(l), fmt_num(u)));
        if let Some(k) = &pd.kernel {
            return format!("kernel distribution, {} kernel, bandwidth {}{cut}", k.shape.name(), fmt_num(k.h));
        }
        let d = &pd.d;
        let parts: Vec<String> = d.fam.names().iter().zip(&d.p).map(|(n, v)| format!("{n} = {}", fmt_num(*v))).collect();
        format!("{} distribution, {}{cut}", d.fam.name(), parts.join(", "))
    }
    fn property(&self, name: &str) -> Option<Value> {
        let pd = self.0.borrow();
        let trunc = || match pd.trunc {
            Some((l, u)) => (Value::boolean(true), Value::Num(Matrix::row_vec(vec![l, u]))),
            None => (Value::boolean(false), Value::Num(Matrix::empty())),
        };
        if let Some(k) = &pd.kernel {
            return Some(match name {
                "DistributionName" => Value::Char("Kernel".into()),
                "Kernel" => Value::Char(k.shape.name().into()),
                "BandWidth" | "Bandwidth" => Value::scalar(k.h),
                "Support" => crate::containers::struct_val(StructArray::scalar(vec![
                    ("range".into(), Value::Num(Matrix::row_vec(vec![k.support.0, k.support.1]))),
                    ("closedbound".into(), Value::Bool(Matrix::row_vec(vec![0.0, 0.0]))),
                    ("iscontinuous".into(), Value::boolean(true)),
                ])),
                "NumParameters" => Value::scalar(0.0),
                "ParameterNames" => texts(&[]),
                "ParameterValues" => Value::Num(Matrix::new(1, 0, vec![])),
                "IsTruncated" => trunc().0,
                "Truncation" => trunc().1,
                "InputData" => crate::containers::struct_val(StructArray::scalar(vec![
                    ("data".into(), Value::Num(Matrix::col_vec(k.x.clone()))),
                    ("cens".into(), Value::Num(Matrix::empty())),
                    ("freq".into(), Value::Num(Matrix::col_vec(k.f.clone()))),
                ])),
                _ => return None,
            });
        }
        let d = &pd.d;
        if let Some(i) = d.fam.names().iter().position(|n| *n == name) {
            return Some(Value::scalar(d.p[i]));
        }
        Some(match name {
            "DistributionName" => Value::Char(d.fam.name().to_string()),
            "NumParameters" => Value::scalar(d.p.len() as f64),
            "ParameterNames" => texts(d.fam.names()),
            "ParameterValues" => Value::Num(Matrix::row_vec(d.p.clone())),
            "ParameterIsFixed" => Value::Bool(Matrix::row_vec(d.fam.names().iter().map(|n| (pd.x.is_none() || (d.fam == Fam::Binomial && *n == "N")) as i32 as f64).collect())),
            "ParameterCovariance" => {
                let k = d.p.len();
                Value::Num(pd.covariance().unwrap_or_else(|| Matrix::zeros(k, k)))
            }
            "IsTruncated" => trunc().0,
            "Truncation" => trunc().1,
            "InputData" => match (&pd.s, &pd.x) {
                (Some(s), _) => crate::containers::struct_val(StructArray::scalar(vec![
                    ("data".into(), Value::Num(Matrix::col_vec(s.x.clone()))),
                    ("cens".into(), Value::Num(Matrix::col_vec(s.c.iter().map(|&c| c as f64).collect()))),
                    ("freq".into(), Value::Num(Matrix::col_vec(s.f.clone()))),
                ])),
                (None, Some(x)) => crate::containers::struct_val(StructArray::scalar(vec![
                    ("data".into(), Value::Num(Matrix::col_vec(x.clone()))),
                    ("cens".into(), Value::Num(Matrix::empty())),
                    ("freq".into(), Value::Num(Matrix::empty())),
                ])),
                _ => Value::Num(Matrix::empty()),
            },
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        let mut pd = self.0.borrow_mut();
        if pd.kernel.is_some() {
            return None;
        }
        let i = pd.d.fam.names().iter().position(|n| *n == name)?;
        Some((|| {
            let x = v.as_scalar()?;
            let mut d = pd.d.clone();
            d.p[i] = x;
            if !d.valid() {
                return Err(Error::msg(format!("{} is not a valid value of {name}", fmt_num(x))));
            }
            pd.d = d;
            // the object no longer holds the fit
            pd.x = None;
            pd.s = None;
            Ok(())
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn support_text(s: (f64, f64)) -> String {
    match s {
        (l, u) if l.is_infinite() && u.is_infinite() => "unbounded".into(),
        (l, u) if l == 0.0 && u.is_infinite() => "positive".into(),
        (l, u) => format!("[{}, {}]", fmt_num(l), fmt_num(u)),
    }
}

/// fitdist(x, "Kernel", …): the kernel, bandwidth, support and frequency options.
fn fit_kernel(x: &Matrix, opts: &[Value]) -> Result<Value> {
    let (mut shape, mut bw, mut support, mut freq) = (Shape::Normal, None, (f64::NEG_INFINITY, f64::INFINITY), None);
    let mut i = 0;
    while i < opts.len() {
        let opt = opts[i].text().ok_or_else(|| Error::msg(format!("fitdist: argument {} should be an option name", i + 3)))?.to_lowercase();
        let val = opts.get(i + 1).ok_or_else(|| Error::msg(format!("fitdist: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "kernel" => shape = Shape::parse(val.text().ok_or_else(|| Error::msg("fitdist: \"Kernel\" needs a kernel name"))?)?,
            "bandwidth" => bw = Some(val.as_scalar()?),
            "support" => {
                support = match val.text().map(str::to_lowercase).as_deref() {
                    Some("unbounded") => (f64::NEG_INFINITY, f64::INFINITY),
                    Some("positive") => (0.0, f64::INFINITY),
                    Some(other) => return Err(Error::msg(format!("fitdist: unknown support \"{other}\"")).hint("\"unbounded\", \"positive\" or [lower upper]")),
                    None => match val.to_matrix()?.data.as_slice() {
                        [l, u] if l < u => (*l, *u),
                        _ => return Err(Error::msg("fitdist: the support must be \"unbounded\", \"positive\" or [lower upper] with lower < upper")),
                    },
                }
            }
            "frequency" => freq = Some(val),
            "censoring" => {
                if !val.to_matrix().is_ok_and(|m| m.is_empty() || m.data.iter().all(|&c| c == 0.0)) {
                    return Err(Error::msg("fitdist: censored data are not supported for kernel distributions"));
                }
            }
            "options" => {}
            other => return Err(Error::msg(format!("fitdist: unknown option \"{other}\" for a kernel distribution")).hint("options: \"Kernel\", \"Bandwidth\", \"Support\", \"Frequency\"")),
        }
        i += 2;
    }
    if !x.is_vector() && !x.is_empty() {
        return Err(Error::msg("fitdist: the data must be a vector"));
    }
    let s = sample(&x.data, None, freq, "fitdist")?;
    let k = Kernel::new(s.x, s.f, shape, bw, support)?;
    let mut pd = PdData::new(Dist { fam: Fam::Normal, p: vec![0.0, 1.0] }, None, None);
    pd.kernel = Some(Rc::new(k));
    Ok(object_val(ProbDist(Rc::new(RefCell::new(pd)))))
}

/// [f, xi, bw] = ksdensity(x, pts, …): a kernel estimate of the pdf (or cdf, icdf,
/// survivor function, cumulative hazard) at pts; without outputs it plots it.
fn ksdensity(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let x = a.first().ok_or_else(|| Error::msg("ksdensity(x) needs the data"))?.to_matrix()?;
    if !x.is_vector() && !x.is_empty() {
        if x.cols == 2 {
            return ksdensity2(it, &x, &a, nargout);
        }
        return Err(Error::msg("ksdensity: the data must be a vector, or a matrix with two columns (a bivariate estimate)"));
    }
    let mut i = 1;
    let pts = match a.get(1) {
        Some(v) if v.text().is_none() => {
            i = 2;
            Some(v.to_matrix()?)
        }
        _ => None,
    };
    let (mut shape, mut bw, mut support, mut weights, mut func, mut npts) = (Shape::Normal, None, (f64::NEG_INFINITY, f64::INFINITY), None, "pdf".to_string(), 100usize);
    let mut cens: Option<Vec<bool>> = None;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("ksdensity: argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("ksdensity: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "kernel" => shape = Shape::parse(val.text().ok_or_else(|| Error::msg("ksdensity: \"Kernel\" needs a kernel name"))?)?,
            "bandwidth" => bw = Some(val.as_scalar()?),
            "support" => {
                support = match val.text().map(str::to_lowercase).as_deref() {
                    Some("unbounded") => (f64::NEG_INFINITY, f64::INFINITY),
                    Some("positive") => (0.0, f64::INFINITY),
                    Some(other) => return Err(Error::msg(format!("ksdensity: unknown support \"{other}\"")).hint("\"unbounded\", \"positive\" or [lower upper]")),
                    None => match val.to_matrix()?.data.as_slice() {
                        [l, u] if l < u => (*l, *u),
                        _ => return Err(Error::msg("ksdensity: the support must be \"unbounded\", \"positive\" or [lower upper] with lower < upper")),
                    },
                }
            }
            "weights" => {
                let w = val.to_matrix()?;
                if w.numel() != x.numel() || w.data.iter().any(|v| v.is_nan() || *v < 0.0) {
                    return Err(Error::msg("ksdensity: the weights must be one number (0 or more) for each data value"));
                }
                weights = Some(w.data);
            }
            "function" => {
                func = val.text().ok_or_else(|| Error::msg("ksdensity: \"Function\" needs a name"))?.to_lowercase();
                if !matches!(func.as_str(), "pdf" | "cdf" | "icdf" | "survivor" | "cumhazard") {
                    return Err(Error::msg(format!("ksdensity: unknown function \"{func}\"")).hint("\"pdf\", \"cdf\", \"icdf\", \"survivor\" or \"cumhazard\""));
                }
            }
            "numpoints" => {
                let n = val.as_scalar()?;
                if !(n >= 1.0 && n.fract() == 0.0) {
                    return Err(Error::msg("ksdensity: NumPoints must be a positive whole number"));
                }
                npts = n as usize;
            }
            "boundarycorrection" => {
                if !val.text().is_some_and(|t| t.eq_ignore_ascii_case("log")) {
                    return Err(Error::msg("ksdensity: only the \"log\" boundary correction is supported"));
                }
            }
            "censoring" => {
                let c = val.to_matrix()?;
                if !c.is_empty() {
                    if c.numel() != x.numel() || c.data.iter().any(|&v| v != 0.0 && v != 1.0) {
                        return Err(Error::msg("ksdensity: Censoring must be 0 or 1 for each data value"));
                    }
                    cens = Some(c.data.iter().map(|&v| v == 1.0).collect());
                }
            }
            other => return Err(Error::msg(format!("ksdensity: unknown option \"{other}\"")).hint("options: \"Bandwidth\", \"Kernel\", \"Support\", \"Function\", \"Weights\", \"NumPoints\"")),
        }
        i += 2;
    }
    let (mut xs, mut ws): (Vec<f64>, Vec<f64>) = x.data.iter().enumerate().filter(|(_, v)| !v.is_nan()).map(|(k, &v)| (v, weights.as_ref().map_or(1.0, |w| w[k]))).filter(|(_, w)| *w > 0.0).unzip();
    // with censoring: the exact values weighted by the jumps of the Kaplan–Meier estimate,
    // whose total (below 1 when the largest value is censored) scales the estimate
    let mut mass = 1.0;
    if let Some(c) = &cens {
        let cs: Vec<bool> = x.data.iter().enumerate().filter(|(_, v)| !v.is_nan()).filter(|(k, _)| weights.as_ref().map_or(1.0, |w| w[*k]) > 0.0).map(|(k, _)| c[k]).collect();
        (xs, ws) = kaplan_meier(&xs, &ws, &cs);
        if xs.is_empty() {
            return Err(Error::msg("ksdensity: all the data are censored"));
        }
        mass = ws.iter().sum();
    }
    let k = Kernel::weighted(xs, ws, shape, bw, support, false).map_err(|e| Error::msg(e.to_string().replace("fitdist", "ksdensity")))?;
    let law = Law { base: Base::Kernel(Rc::new(k)), trunc: None };
    let Base::Kernel(k) = &law.base else { unreachable!() };
    let xi = match &pts {
        Some(p) => p.clone(),
        None if func == "icdf" => Matrix::row_vec((0..npts).map(|i| if npts == 1 { 0.5 } else { 0.01 + 0.98 * i as f64 / (npts - 1) as f64 }).collect()),
        None => Matrix::row_vec(k.default_points(npts)),
    };
    let mut f = xi.clone();
    for v in f.data.iter_mut() {
        *v = match func.as_str() {
            "pdf" => mass * law.pdf(*v),
            "cdf" => mass * law.cdf(*v),
            "icdf" if *v > mass => f64::NAN,
            "icdf" => law.icdf(*v / mass),
            "survivor" => 1.0 - mass * law.cdf(*v),
            _ => -(1.0 - mass * law.cdf(*v)).ln(),
        };
    }
    let h = k.h;
    if nargout == 0 {
        let (px, py) = if func == "icdf" { (f.clone(), xi.clone()) } else { (xi.clone(), f.clone()) };
        it.call_named("plot", vec![num(px), num(py)], 0)?;
        return Ok(vec![]);
    }
    Ok(vec![num(f), num(xi), Value::scalar(h)].into_iter().take(nargout).collect())
}

/// The Kaplan–Meier estimate of right-censored data x with frequencies f: the distinct exact
/// values and the jumps of the estimated cdf there. A censored value counts as at risk at a
/// tied exact value.
/// ksdensity of n×2 data: a product-kernel estimate of the bivariate density (or cdf) at the
/// points (an m×2 matrix), by default on a 30×30 grid ([x1(:) x2(:)] of meshgrid), as MATLAB.
fn ksdensity2(it: &mut Interpreter, x: &Matrix, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let mut i = 1;
    let pts = match a.get(1) {
        Some(v) if v.text().is_none() => {
            i = 2;
            let p = v.to_matrix()?;
            if p.cols != 2 {
                return Err(Error::msg("ksdensity: the points of a bivariate estimate are an m×2 matrix"));
            }
            Some(p)
        }
        _ => None,
    };
    let (mut shape, mut bw, mut weights, mut cdf, mut npts) = (Shape::Normal, None, None, false, 30usize);
    let mut support = [(f64::NEG_INFINITY, f64::INFINITY); 2];
    let mut reflect = false;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("ksdensity: argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("ksdensity: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "kernel" => shape = Shape::parse(val.text().ok_or_else(|| Error::msg("ksdensity: \"Kernel\" needs a kernel name"))?)?,
            "bandwidth" => {
                let b = val.to_matrix()?;
                bw = Some(match b.data.as_slice() {
                    [h] => [*h, *h],
                    [h1, h2] => [*h1, *h2],
                    _ => return Err(Error::msg("ksdensity: the bandwidth of a bivariate estimate is one number or two")),
                });
            }
            "support" => {
                support = match val.text().map(str::to_lowercase).as_deref() {
                    Some("unbounded") => [(f64::NEG_INFINITY, f64::INFINITY); 2],
                    Some("positive") => [(0.0, f64::INFINITY); 2],
                    Some(other) => return Err(Error::msg(format!("ksdensity: unknown support \"{other}\"")).hint("\"unbounded\", \"positive\" or [L1 L2; U1 U2]")),
                    None => {
                        let m = val.to_matrix()?;
                        if m.rows != 2 || m.cols != 2 || m.get(0, 0) >= m.get(1, 0) || m.get(0, 1) >= m.get(1, 1) {
                            return Err(Error::msg("ksdensity: the support of a bivariate estimate is \"unbounded\", \"positive\" or [L1 L2; U1 U2] with each L below its U"));
                        }
                        [(m.get(0, 0), m.get(1, 0)), (m.get(0, 1), m.get(1, 1))]
                    }
                }
            }
            "weights" => {
                let w = val.to_matrix()?;
                if w.numel() != x.rows || w.data.iter().any(|v| v.is_nan() || *v < 0.0) {
                    return Err(Error::msg("ksdensity: the weights must be one number (0 or more) for each row of the data"));
                }
                weights = Some(w.data);
            }
            "function" => {
                let f = val.text().ok_or_else(|| Error::msg("ksdensity: \"Function\" needs a name"))?.to_lowercase();
                cdf = match f.as_str() {
                    "pdf" => false,
                    "cdf" => true,
                    _ => return Err(Error::msg(format!("ksdensity: the function \"{f}\" is not available for a bivariate estimate")).hint("\"pdf\" or \"cdf\"")),
                };
            }
            "numpoints" => {
                let n = val.as_scalar()?;
                if !(n >= 1.0 && n.fract() == 0.0) {
                    return Err(Error::msg("ksdensity: NumPoints must be a positive whole number"));
                }
                npts = n as usize;
            }
            "boundarycorrection" => {
                reflect = match val.text().map(str::to_lowercase).as_deref() {
                    Some("log") => false,
                    Some("reflection") => true,
                    _ => return Err(Error::msg("ksdensity: the boundary correction is \"log\" or \"reflection\"")),
                }
            }
            "censoring" => return Err(Error::msg("ksdensity: censoring is supported for one-column data only")),
            other => return Err(Error::msg(format!("ksdensity: unknown option \"{other}\"")).hint("options: \"Bandwidth\", \"Kernel\", \"Support\", \"Function\", \"Weights\", \"NumPoints\"")),
        }
        i += 2;
    }
    // rows with a NaN, or with weight 0, drop out
    let keep: Vec<usize> = (0..x.rows).filter(|&r| !x.get(r, 0).is_nan() && !x.get(r, 1).is_nan() && weights.as_ref().is_none_or(|w| w[r] > 0.0)).collect();
    let col = |c: usize| keep.iter().map(|&r| x.get(r, c)).collect::<Vec<f64>>();
    let ws: Vec<f64> = keep.iter().map(|&r| weights.as_ref().map_or(1.0, |w| w[r])).collect();
    let n = keep.len() as f64;
    let reflect = reflect && support.iter().any(|s| s.0.is_finite() || s.1.is_finite());
    let mut ks = Vec::new();
    for c in 0..2 {
        // reflection works on the raw scale: the data are checked against the support here
        if reflect && col(c).iter().any(|&v| v < support[c].0 || v > support[c].1) {
            return Err(Error::msg(format!("ksdensity: the data of column {} must lie inside the support [{}, {}]", c + 1, support[c].0, support[c].1)));
        }
        let sup = if reflect { (f64::NEG_INFINITY, f64::INFINITY) } else { support[c] };
        let k = Kernel::weighted(col(c), ws.clone(), shape, bw.map(|b| b[c]), sup, false).map_err(|e| Error::msg(e.to_string().replace("fitdist", "ksdensity")))?;
        // the 1-D rule is σ(4/(3n))^(1/5); in d = 2 dimensions it is σ(4/((d + 2) n))^(1/(d + 4)) = σ n^(−1/6)
        let k = if bw.is_some() { k } else { k.with_bandwidth(k.h / (4.0 / (3.0 * n)).powf(0.2) * n.powf(-1.0 / 6.0)) };
        ks.push(k);
    }
    let xi = match pts {
        Some(p) => p,
        None => {
            // with reflection the grid stays inside the support
            let clip = |c: usize| -> Vec<f64> {
                let g = ks[c].default_points(npts);
                if !reflect {
                    return g;
                }
                let (l, u) = support[c];
                let (a, b) = (g[0].max(l), g[npts - 1].min(u));
                (0..npts).map(|k| if npts == 1 { (a + b) / 2.0 } else { a + (b - a) * k as f64 / (npts - 1) as f64 }).collect()
            };
            let (g1, g2) = (clip(0), clip(1));
            let mut m = Matrix::zeros(npts * npts, 2);
            for (j, &a1) in g1.iter().enumerate() {
                for (r, &a2) in g2.iter().enumerate() {
                    m.set(j * npts + r, 0, a1);
                    m.set(j * npts + r, 1, a2);
                }
            }
            m
        }
    };
    let at: Vec<(f64, f64)> = (0..xi.rows).map(|r| (xi.get(r, 0), xi.get(r, 1))).collect();
    let f = Matrix::col_vec(if reflect { kernel::density2_reflect(&ks[0], &ks[1], support, &at, cdf) } else { kernel::density2(&ks[0], &ks[1], &at, cdf) });
    let h = Matrix::row_vec(vec![ks[0].h, ks[1].h]);
    if nargout == 0 {
        if a.get(1).is_some_and(|v| v.text().is_none()) {
            // given points: a 3-D scatter of the estimate
            it.call_named("plot3", vec![num(Matrix::col_vec((0..xi.rows).map(|r| xi.get(r, 0)).collect())), num(Matrix::col_vec((0..xi.rows).map(|r| xi.get(r, 1)).collect())), num(f), Value::Char(".".into())], 0)?;
        } else {
            let grid = |c: usize| Matrix::new(npts, npts, (0..npts * npts).map(|k| xi.get(k, c)).collect());
            it.call_named("surf", vec![num(grid(0)), num(grid(1)), num(Matrix::new(npts, npts, f.data.to_vec()))], 0)?;
        }
        return Ok(vec![]);
    }
    Ok(vec![num(f), num(xi), num(h)].into_iter().take(nargout).collect())
}

pub(crate) fn kaplan_meier(x: &[f64], f: &[f64], cens: &[bool]) -> (Vec<f64>, Vec<f64>) {
    let mut idx: Vec<usize> = (0..x.len()).collect();
    idx.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let mut at_risk: f64 = f.iter().sum();
    let (mut s, mut xs, mut ws) = (1.0, Vec::new(), Vec::new());
    let mut i = 0;
    while i < idx.len() {
        let t = x[idx[i]];
        let (mut d, mut all) = (0.0, 0.0);
        while i < idx.len() && x[idx[i]] == t {
            all += f[idx[i]];
            if !cens[idx[i]] {
                d += f[idx[i]];
            }
            i += 1;
        }
        if d > 0.0 && at_risk > 0.0 {
            let next = s * (1.0 - d / at_risk);
            xs.push(t);
            ws.push(s - next);
            s = next;
        }
        at_risk -= all;
    }
    (xs, ws)
}

/// truncate(pd, lower, upper): the distribution restricted to [lower, upper].
fn truncate(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let pd = object_only(&a, "truncate")?;
    let bound = |i: usize| -> Result<f64> { a.get(i).ok_or_else(|| Error::msg("truncate(pd, lower, upper) needs both bounds"))?.as_scalar() };
    let (l, u) = (bound(1)?, bound(2)?);
    if l.is_nan() || u.is_nan() || l >= u {
        return Err(Error::msg("truncate: the lower bound must be less than the upper bound"));
    }
    let old = pd.0.borrow();
    let (l, u) = match old.trunc {
        Some((a, b)) => (l.max(a), u.min(b)),
        None => (l, u),
    };
    let mut new = PdData::new(old.d.clone(), None, None);
    new.kernel = old.kernel.clone();
    new.trunc = Some((l, u));
    let inside = {
        let law = Law { trunc: None, ..new.law() };
        let below = if matches!(new.d.fam, Fam::Poisson | Fam::Binomial) && new.kernel.is_none() { law.cdf(l.ceil() - 1.0) } else { law.cdf(l) };
        law.cdf(u) - below
    };
    if inside.is_nan() || inside <= 0.0 {
        return Err(Error::msg("truncate: the distribution has no probability between the bounds"));
    }
    Ok(vec![object_val(ProbDist(Rc::new(RefCell::new(new))))])
}

fn pd_of(v: Option<&Value>) -> Option<ProbDist> {
    v.and_then(object_ref::<ProbDist>)
}

// ---------------------------------------------------------------- builtins

fn new_pd(d: Dist, x: Option<Vec<f64>>) -> Value {
    object_val(ProbDist(Rc::new(RefCell::new(PdData::new(d, x, None)))))
}

fn fitdist(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = a.first().ok_or_else(|| Error::msg("fitdist(x, name) needs the data and a distribution name"))?.to_matrix()?;
    let name = a.get(1).and_then(|v| v.text()).ok_or_else(|| Error::msg("fitdist(x, name) needs a distribution name, e.g. \"Normal\""))?;
    if name.eq_ignore_ascii_case("kernel") {
        return Ok(vec![fit_kernel(&x, &a[2..])?]);
    }
    let fam = Fam::parse(name)?;
    let mut ntrials = f64::NAN;
    let (mut cens, mut freq) = (None, None);
    let mut i = 2;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "ntrials" => ntrials = val.as_scalar()?,
            // the threshold of the generalized Pareto family (passed where NTrials goes)
            "theta" if fam == Fam::GeneralizedPareto => ntrials = val.as_scalar()?,
            "censoring" => cens = Some(val),
            "frequency" => freq = Some(val),
            "options" => {}
            other => return Err(Error::msg(format!("fitdist: unknown option \"{other}\"")).hint("options: \"NTrials\" (binomial), \"Theta\" (generalized Pareto), \"Censoring\", \"Frequency\", \"Options\"")),
        }
        i += 2;
    }
    if !x.is_vector() && !x.is_empty() {
        return Err(Error::msg("fitdist: the data must be a vector"));
    }
    if cens.is_none() && freq.is_none() {
        let data: Vec<f64> = x.data.iter().copied().filter(|v| !v.is_nan()).collect();
        let p = fit(fam, &data, ntrials)?;
        return Ok(vec![new_pd(Dist { fam, p }, Some(data))]);
    }
    let s = sample(&x.data, cens, freq, "fitdist")?;
    let (p, data) = if s.censored() {
        (fit_censored(fam, &s, ntrials).map_err(|e| Error::msg(format!("fitdist: {e}")))?, s.x.clone())
    } else {
        let all = s.expand();
        (fit(fam, &all, ntrials)?, all)
    };
    Ok(vec![object_val(ProbDist(Rc::new(RefCell::new(PdData::new(Dist { fam, p }, Some(data), Some(s))))))])
}

fn makedist(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = match a.first() {
        None => "Normal",
        Some(v) => v.text().ok_or_else(|| Error::msg("makedist(name, param, value, …) needs a distribution name"))?,
    };
    let fam = Fam::parse(name)?;
    let mut p = fam.info().3.to_vec();
    let mut i = 1;
    while i < a.len() {
        let key = a[i].text().ok_or_else(|| Error::msg(format!("argument {} should be a parameter name", i + 1)))?;
        let k = fam
            .names()
            .iter()
            .position(|n| n.eq_ignore_ascii_case(key))
            .ok_or_else(|| Error::msg(format!("the {} distribution has no parameter \"{key}\"", fam.name())).hint(format!("its parameters: {}", fam.names().join(", "))))?;
        p[k] = a.get(i + 1).ok_or_else(|| Error::msg(format!("parameter \"{key}\" needs a value")))?.as_scalar()?;
        i += 2;
    }
    let d = Dist { fam, p };
    if !d.valid() {
        return Err(Error::msg(format!("makedist: these are not valid parameters of the {} distribution", fam.name())));
    }
    Ok(vec![new_pd(d, None)])
}

/// The distribution of `pdf(pd, x)` or `pdf(name, x, p1, p2)` and the values x.
fn dist_and_x(a: &[Value], fname: &str) -> Result<(Vec<Law>, Matrix)> {
    if let Some(pd) = pd_of(a.first()) {
        let x = a.get(1).ok_or_else(|| Error::msg(format!("{fname}(pd, x) needs x")))?.to_matrix()?;
        if a.len() > 2 {
            return Err(Error::msg(format!("{fname}(pd, x) takes two arguments")));
        }
        return Ok((vec![pd.0.borrow().law()], x));
    }
    let name = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg(format!("{fname} needs a distribution object or name first")).hint(format!("{fname}(pd, x) or {fname}(\"Normal\", x, mu, sigma)")))?;
    let fam = Fam::parse(name)?;
    let x = a.get(1).ok_or_else(|| Error::msg(format!("{fname}(name, x, …) needs x")))?.to_matrix()?;
    let (dists, _) = params_from(fam, &a[2..], x.numel(), fname)?;
    Ok((dists.into_iter().map(Law::param).collect(), x))
}

/// Parameters given after a name: defaults for the ones left out; scalars or arrays
/// of `n` elements. Returns one distribution per element (or one).
fn params_from(fam: Fam, a: &[Value], n: usize, fname: &str) -> Result<(Vec<Dist>, Vec<usize>)> {
    let k = fam.names().len();
    if a.len() > k {
        return Err(Error::msg(format!("{fname}: the {} distribution has {k} parameter{}", fam.name(), if k == 1 { "" } else { "s" })));
    }
    let mats: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
    let size = mats.iter().find(|m| m.numel() != 1).map(|m| m.dims());
    let count = mats.iter().map(|m| m.numel()).max().unwrap_or(1).max(1);
    for m in &mats {
        if m.numel() != 1 && m.numel() != count {
            return Err(Error::msg(format!("{fname}: the parameters must be scalars or arrays of one size")));
        }
    }
    if count != 1 && n != 1 && n != count {
        return Err(Error::msg(format!("{fname}: x and the parameters must have the same size (or be scalars)")));
    }
    let dists = (0..count)
        .map(|e| {
            let mut p = fam.info().3.to_vec();
            for (j, m) in mats.iter().enumerate() {
                p[j] = if m.numel() == 1 { m.data[0] } else { m.data[e] };
            }
            Dist { fam, p }
        })
        .collect();
    Ok((dists, size.unwrap_or_default()))
}

fn apply(a: &[Value], fname: &str, f: impl Fn(&Law, f64) -> f64) -> Result<Vec<Value>> {
    let (dists, x) = dist_and_x(a, fname)?;
    let mut out = if x.numel() == 1 && dists.len() > 1 {
        let fam = Fam::parse(a[0].text().unwrap_or_default())?;
        let (_, size) = params_from(fam, &a[2..], 1, fname)?;
        Matrix::nd(&size, vec![x.data[0]; dists.len()])
    } else {
        x.clone()
    };
    for e in 0..out.data.len() {
        let d = &dists[if dists.len() == 1 { 0 } else { e }];
        out.data[e] = f(d, out.data[e]);
    }
    Ok(vec![num(out)])
}

fn random_fn(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (dists, rest, psize): (Vec<Law>, &[Value], Vec<usize>) = if let Some(pd) = pd_of(a.first()) {
        (vec![pd.0.borrow().law()], &a[1..], vec![])
    } else {
        let name = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg("random needs a distribution object or name").hint("random(pd, m, n) or random(\"Normal\", mu, sigma, m, n)"))?;
        let fam = Fam::parse(name)?;
        let k = fam.names().len().min(a.len() - 1);
        let (d, size) = params_from(fam, &a[1..1 + k], 1, "random")?;
        (d.into_iter().map(Law::param).collect(), &a[1 + k..], size)
    };
    let dims = match size_args(rest)? {
        Some(d) => d,
        None if dists.len() > 1 => psize,
        None => vec![1, 1],
    };
    let n = crate::alloc::numel(&dims)?;
    if dists.len() > 1 && dists.len() != n {
        return Err(Error::msg("random: the size must match the parameters' size"));
    }
    let data = (0..n).map(|e| dists[if dists.len() == 1 { 0 } else { e }].random(it)).collect();
    Ok(vec![num(Matrix::nd(&dims, data))])
}

fn object_only(a: &[Value], fname: &str) -> Result<ProbDist> {
    pd_of(a.first()).ok_or_else(|| Error::msg(format!("{fname} needs a probability distribution object")).hint("pd = fitdist(x, \"Normal\") or makedist(\"Normal\")"))
}

/// Wrap a statistics builtin so that it also takes a distribution object.
fn extend(it: &mut Interpreter, name: &'static str, f: fn(&Law) -> f64) {
    let Some(orig) = it.builtin_fn(name) else { return };
    let help: &'static str = Box::leak(format!("{}\n  {name}(pd) of a probability distribution object (fitdist, makedist).", it.builtin_help(name).unwrap_or("")).into_boxed_str());
    it.register(name, help, move |it, a, nargout| match pd_of(a.first()) {
        Some(pd) if a.len() == 1 => Ok(vec![Value::scalar(f(&pd.0.borrow().law()))]),
        _ => orig(it, a, nargout),
    });
}


// ---------------------------------------------------------------- normfit, gamfit, … (the older fit functions)

/// The alpha argument of the fit functions (default 0.05; [] keeps it).
fn alpha_at(a: &[Value], i: usize, fname: &str) -> Result<f64> {
    let alpha = match a.get(i) {
        Some(v) if !v.to_matrix().is_ok_and(|m| m.is_empty()) => v.as_scalar()?,
        _ => 0.05,
    };
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(Error::msg(format!("{fname}: alpha must be between 0 and 1")));
    }
    Ok(alpha)
}

/// The data of a fit function: a vector, or the columns of a matrix where `columns`; NaN left out.
fn fit_data(a: &[Value], fname: &str, columns: bool) -> Result<Vec<Vec<f64>>> {
    let x = a.first().ok_or_else(|| Error::msg(format!("{fname}(x) needs the data")))?.to_matrix()?;
    let clean = |v: &[f64]| v.iter().copied().filter(|v| !v.is_nan()).collect::<Vec<f64>>();
    if x.is_vector() || x.is_empty() {
        return Ok(vec![clean(&x.data)]);
    }
    if !columns || x.dims().len() > 2 {
        return Err(Error::msg(format!("{fname}: the data must be a vector")));
    }
    Ok((0..x.cols).map(|c| clean(&x.data[c * x.rows..(c + 1) * x.rows])).collect())
}

/// Fit each data set: the estimates (one row per set) and the intervals (2 rows, one column per estimate).
fn fit_sets(fam: Fam, sets: &[Vec<f64>], alpha: f64) -> Result<Vec<(Vec<f64>, Matrix)>> {
    sets.iter()
        .map(|x| {
            let p = fit(fam, x, f64::NAN)?;
            let d = Dist { fam, p: p.clone() };
            Ok((p, intervals(&d, x, alpha)))
        })
        .collect()
}

/// The censoring and frequencies of a fit function (arguments 3 and 4), as a sample of the
/// data, which must then be a vector; None when neither is given.
fn censored_args(a: &[Value], fname: &str) -> Result<Option<Sample>> {
    let given = |i: usize| a.get(i).is_some_and(|v| !v.to_matrix().is_ok_and(|m| m.is_empty()));
    if !given(2) && !given(3) {
        return Ok(None);
    }
    let x = a[0].to_matrix()?;
    if !x.is_vector() {
        return Err(Error::msg(format!("{fname}: with censoring or frequencies the data must be a vector")));
    }
    Ok(Some(sample(&x.data, a.get(2), a.get(3), fname)?))
}

/// The estimates and intervals of a sample with censoring or frequencies.
fn fit_sample(fam: Fam, s: &Sample, alpha: f64, fname: &str) -> Result<(Vec<f64>, Matrix)> {
    if s.censored() {
        let p = fit_censored(fam, s, f64::NAN).map_err(|e| Error::msg(format!("{fname}: {e}")))?;
        let ci = intervals_censored(&Dist { fam, p: p.clone() }, s, alpha);
        return Ok((p, ci));
    }
    let x = s.expand();
    let p = fit(fam, &x, f64::NAN)?;
    let d = Dist { fam, p: p.clone() };
    let ci = if fam == Fam::Rayleigh { intervals_censored(&d, s, alpha) } else { intervals(&d, &x, alpha) };
    Ok((p, ci))
}

/// One parameter per data set (expfit, poissfit, raylfit): a row of estimates and a 2×k interval.
fn one_param(fam: Fam, a: &[Value], fname: &str, nargout: usize) -> Result<Vec<Value>> {
    let alpha = alpha_at(a, 1, fname)?;
    if let Some(s) = censored_args(a, fname)? {
        let (p, ci) = fit_sample(fam, &s, alpha, fname)?;
        return Ok(vec![num(Matrix::row_vec(p)), num(ci)].into_iter().take(nargout.max(1)).collect());
    }
    let sets = fit_data(a, fname, true)?;
    let fits = fit_sets(fam, &sets, alpha)?;
    let k = fits.len();
    let mut out = vec![num(Matrix::new(1, k, fits.iter().map(|f| f.0[0]).collect()))];
    if nargout > 1 {
        let ci = if fam == Fam::Rayleigh {
            // raylfit's exact chi-square interval
            sets.iter().zip(&fits).flat_map(|(x, f)| {
                let n = x.len() as f64;
                let s = 2.0 * n * f.0[0] * f.0[0];
                [(s / chi2inv(1.0 - alpha / 2.0, 2.0 * n)).sqrt(), (s / chi2inv(alpha / 2.0, 2.0 * n)).sqrt()]
            }).collect()
        } else {
            fits.iter().flat_map(|f| f.1.data.clone()).collect()
        };
        out.push(num(Matrix::new(2, k, ci)));
    }
    Ok(out)
}

/// Two parameters from one vector (lognfit, gamfit, wblfit, betafit): [phat, pci].
fn two_params(fam: Fam, a: &[Value], fname: &str, nargout: usize) -> Result<Vec<Value>> {
    let alpha = alpha_at(a, 1, fname)?;
    // the fifth argument of gamfit and wblfit, the optimizer options, is not needed
    let (p, ci) = match censored_args(a, fname)? {
        Some(s) => fit_sample(fam, &s, alpha, fname)?,
        None => fit_sets(fam, &fit_data(a, fname, false)?, alpha)?.remove(0),
    };
    let mut out = vec![num(Matrix::row_vec(p))];
    if nargout > 1 {
        out.push(num(ci));
    }
    Ok(out)
}

fn normfit(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let alpha = alpha_at(&a, 1, "normfit")?;
    let fits = match censored_args(&a, "normfit")? {
        Some(s) => vec![fit_sample(Fam::Normal, &s, alpha, "normfit")?],
        None => fit_sets(Fam::Normal, &fit_data(&a, "normfit", true)?, alpha)?,
    };
    let k = fits.len();
    let row = |i: usize| num(Matrix::new(1, k, fits.iter().map(|f| f.0[i]).collect()));
    let ci = |i: usize| num(Matrix::new(2, k, fits.iter().flat_map(|f| [f.1.get(0, i), f.1.get(1, i)]).collect()));
    Ok(vec![row(0), row(1), ci(0), ci(1)].into_iter().take(nargout.max(1)).collect())
}

fn binofit(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let x = a.first().ok_or_else(|| Error::msg("binofit(x, n) needs the successes and the trials"))?.to_matrix()?;
    let n = a.get(1).ok_or_else(|| Error::msg("binofit(x, n) needs the number of trials"))?.to_matrix()?;
    let alpha = alpha_at(&a, 2, "binofit")?;
    let m = x.numel().max(n.numel());
    if (x.numel() != 1 && x.numel() != m) || (n.numel() != 1 && n.numel() != m) {
        return Err(Error::msg("binofit: x and n must be scalars or have the same number of elements"));
    }
    let beta_inv = |q: f64, a: f64, b: f64| Dist { fam: Fam::Beta, p: vec![a, b] }.icdf(q);
    let (mut ph, mut lo, mut hi) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..m {
        let k = if x.numel() == 1 { x.data[0] } else { x.data[i] };
        let t = if n.numel() == 1 { n.data[0] } else { n.data[i] };
        if !(t >= 1.0 && t.fract() == 0.0 && k >= 0.0 && k <= t && k.fract() == 0.0) {
            return Err(Error::msg("binofit: x must be whole numbers from 0 to n, and n positive whole numbers"));
        }
        ph.push(k / t);
        lo.push(if k == 0.0 { 0.0 } else { beta_inv(alpha / 2.0, k, t - k + 1.0) });
        hi.push(if k == t { 1.0 } else { beta_inv(1.0 - alpha / 2.0, k + 1.0, t - k) });
    }
    // phat has the shape of x (of n when x is a scalar); pci is one row per estimate
    let like = if x.numel() == m { &x } else { &n };
    let mut out = vec![num(Matrix::new(like.rows, like.cols, ph))];
    if nargout > 1 {
        out.push(num(Matrix::new(m, 2, [lo, hi].concat())));
    }
    Ok(out)
}

fn mle(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let data = a.first().ok_or_else(|| Error::msg("mle(x) needs the data"))?.to_matrix()?;
    // an n×2 matrix holds intervals [lower upper]
    let intervals = data.cols == 2 && data.rows > 1;
    let (mut fam, mut alpha, mut ntrials) = (Fam::Normal, 0.05, f64::NAN);
    let (mut cens, mut freq) = (None, None);
    let mut i = 1;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("mle: argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("mle: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "distribution" => fam = Fam::parse(val.text().ok_or_else(|| Error::msg("mle: \"Distribution\" needs a name"))?)?,
            "alpha" => alpha = val.as_scalar()?,
            "ntrials" => ntrials = val.as_scalar()?,
            "censoring" => cens = Some(val),
            "frequency" => freq = Some(val),
            "options" => {}
            other => return Err(Error::msg(format!("mle: unknown option \"{other}\"")).hint("options: \"Distribution\", \"Alpha\", \"NTrials\", \"Censoring\", \"Frequency\"; custom pdfs are not supported")),
        }
        i += 2;
    }
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(Error::msg("mle: \"Alpha\" must be between 0 and 1"));
    }
    if intervals || cens.is_some() || freq.is_some() {
        let s = sample_mle(&data, cens, freq)?;
        if s.censored() {
            let (p, ci) = fit_sample(fam, &s, alpha, "mle")?;
            return Ok(vec![num(Matrix::row_vec(p)), num(ci)].into_iter().take(nargout.max(1)).collect());
        }
        return mle_of(fam, &s.expand(), ntrials, alpha, nargout);
    }
    mle_of(fam, &fit_data(&a, "mle", false)?[0], ntrials, alpha, nargout)
}

/// mle of data without censoring.
fn mle_of(fam: Fam, x: &[f64], ntrials: f64, alpha: f64, nargout: usize) -> Result<Vec<Value>> {
    let mut p = fit(fam, x, ntrials)?;
    let ci = intervals(&Dist { fam, p: p.clone() }, x, alpha);
    let n = x.len() as f64;
    if matches!(fam, Fam::Normal | Fam::Lognormal) {
        // mle gives the maximum-likelihood sigma (n, not n − 1), with normfit's intervals
        p[1] *= ((n - 1.0) / n).sqrt();
    }
    let (p, ci) = if fam == Fam::Binomial { (vec![p[1]], Matrix::col_vec(vec![ci.get(0, 1), ci.get(1, 1)])) } else { (p, ci) };
    let mut out = vec![num(Matrix::row_vec(p))];
    if nargout > 1 {
        out.push(num(ci));
    }
    Ok(out)
}

pub fn register(it: &mut Interpreter) {
    it.register("normfit", "[muhat, sigmahat, muci, sigmaci] = normfit(x) — the normal fit of the data x (each column of a matrix; NaN left out):\n  the mean, the standard deviation (n − 1) and their 95% intervals (t and chi-square, exact). normfit(x, alpha) for 100(1 − alpha)%.\n  normfit(x, alpha, censoring, freq): censoring is 1 for values that are only lower bounds (right-censored), freq counts\n  each value; give [] for either. Censored fits are maximum likelihood (sigma too) with normal-approximation intervals.", normfit);
    it.register("lognfit", "[parmhat, parmci] = lognfit(x) — the lognormal fit: parmhat = [mu sigma] of log(x) (sigma with n − 1), parmci a 2×2 interval.\n  lognfit(x, alpha) for 100(1 − alpha)%; lognfit(x, alpha, censoring, freq) as normfit.", |_, a, n| two_params(Fam::Lognormal, &a, "lognfit", n));
    it.register("expfit", "[muhat, muci] = expfit(x) — the exponential fit: the mean and its exact 95% interval (chi-square); each column of a matrix.\n  expfit(x, alpha) for 100(1 − alpha)%. expfit(x, alpha, censoring, freq) for right-censored data: sum(freq.*x)/r with r the\n  values not censored, and the chi-square interval with 2r degrees of freedom.", |_, a, n| one_param(Fam::Exponential, &a, "expfit", n));
    it.register("poissfit", "[lambdahat, lambdaci] = poissfit(x) — the Poisson fit: the mean and its exact 95% interval; each column of a matrix.\n  poissfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| one_param(Fam::Poisson, &a, "poissfit", n));
    it.register("raylfit", "[phat, pci] = raylfit(x) — the Rayleigh fit: B = sqrt(sum(x.^2)/(2n)) and its exact 95% interval (chi-square).\n  raylfit(x, alpha) for 100(1 − alpha)%; raylfit(x, alpha, censoring, freq) for right-censored data.", |_, a, n| one_param(Fam::Rayleigh, &a, "raylfit", n));
    it.register("gamfit", "[phat, pci] = gamfit(x) — the gamma fit by maximum likelihood: phat = [a b] (shape, scale), pci 95% intervals from the\n  observed information on the log scale, as MATLAB. gamfit(x, alpha) for 100(1 − alpha)%.\n  gamfit(x, alpha, censoring, freq) for right-censored data (as normfit).", |_, a, n| two_params(Fam::Gamma, &a, "gamfit", n));
    it.register("wblfit", "[parmhat, parmci] = wblfit(x) — the Weibull fit by maximum likelihood: parmhat = [A B] (scale, shape), parmci 95% intervals\n  on the log scale, as MATLAB. wblfit(x, alpha) for 100(1 − alpha)%.\n  wblfit(x, alpha, censoring, freq) for right-censored data (as normfit); the likelihood equation is solved exactly.", |_, a, n| two_params(Fam::Weibull, &a, "wblfit", n));
    it.register("betafit", "[phat, pci] = betafit(x) — the beta fit by maximum likelihood (data between 0 and 1): phat = [a b], pci 95% intervals\n  on the log scale. betafit(x, alpha) for 100(1 − alpha)%.", |_, a, n| two_params(Fam::Beta, &a, "betafit", n));
    it.register("binofit", "[phat, pci] = binofit(x, n) — the binomial probability x/n for each count x of n trials and its exact (Clopper–Pearson) 95%\n  interval, one row [lower upper] per count. binofit(x, n, alpha) for 100(1 − alpha)%. Example: binofit(7, 20).", binofit);
    it.register("mle", "[phat, pci] = mle(x) — maximum-likelihood estimates of the normal distribution (sigma with n, not n − 1) and 95% intervals;\n  mle(x, \"Distribution\", name) for the distributions of fitdist (\"Binomial\" with \"NTrials\"), mle(..., \"Alpha\", a),\n  mle(..., \"Censoring\", c, \"Frequency\", f) for censored data (c: 1 right-censored, -1 left-censored, 0 exact) and counts;\n  mle(X) with an n×2 matrix X of intervals [lower upper]: equal ends for an exact value, -Inf or Inf for a one-sided bound.\n  Custom pdfs are not supported.", mle);
    it.register(
        "fitdist",
        "pd = fitdist(x, name) — fit a probability distribution to the data x (NaN left out) by maximum likelihood:\n  \"Normal\" (mu, sigma), \"Lognormal\" (mu, sigma), \"Exponential\" (mu), \"Gamma\" (a, b), \"Weibull\" (A, B), \"Beta\" (a, b),\n  \"Rayleigh\" (B), \"Logistic\" (mu, sigma), \"Nakagami\" (mu, omega),\n  \"Rician\" (s, sigma), \"tLocationScale\" (mu, sigma, nu), \"Burr\" (alpha, c, k), \"BirnbaumSaunders\" (beta, gamma),\n  \"InverseGaussian\" (mu, lambda), \"GeneralizedExtremeValue\" (k, sigma, mu; \"gev\"), \"GeneralizedPareto\" (k, sigma, theta;\n  \"gp\"; theta is the fixed threshold, \"Theta\", default 0), \"Poisson\" (lambda), \"Binomial\" (N, p; with \"NTrials\", N).\n  The normal and lognormal sigma use n − 1, as MATLAB.\n  pd.mu etc. give the parameters; pd.ParameterValues, ParameterNames, ParameterCovariance, DistributionName, InputData.\n  Use pdf(pd, x), cdf, icdf, random(pd, m, n), mean, median, std, var, iqr, paramci(pd) and negloglik(pd).\n  Gamma, Weibull and beta fits solve the likelihood equations exactly; MATLAB's iterations agree to about 6 digits.\n  fitdist(x, name, \"Censoring\", c, \"Frequency\", f) for right-censored data (c is 1 for values that are lower bounds) and counts;\n  a censored generalized Pareto fit keeps theta fixed and needs k > −1 (where the likelihood has a maximum).\n  fitdist(x, \"Kernel\") is a kernel density: \"Kernel\" (\"normal\", \"box\", \"triangle\", \"epanechnikov\", all with unit variance),\n  \"Bandwidth\" (default: Silverman's rule with MAD/0.6745, as ksdensity), \"Support\" (\"unbounded\", \"positive\" or [L U],\n  through a log transform). truncate(pd, lower, upper) restricts any distribution to an interval.\n  Example: pd = fitdist([4.1 5.2 6.3 5.0], \"Normal\"); pd.mu gives 5.15.",
        fitdist,
    );
    it.register(
        "makedist",
        "pd = makedist(name, param, value, …) — a probability distribution with given parameters, e.g. makedist(\"Normal\", \"mu\", 2, \"sigma\", 0.5);\n  makedist() is the standard normal. Distributions as fitdist, and \"Uniform\" (Lower, Upper). Parameters left out take their\n  defaults (Normal 0, 1; Exponential 1; Gamma 1, 1; Weibull 1, 1; Beta 1, 1; Poisson 1; Binomial 1, 0.5; Uniform 0, 1;\n  Burr 1, 1, 1; GeneralizedExtremeValue 0, 1, 0; GeneralizedPareto 1, 1, 1; BirnbaumSaunders, InverseGaussian 1, 1).\n  pd.mu = 3 changes a parameter (copies of pd share one object).",
        makedist,
    );
    it.register(
        "pdf",
        "y = pdf(pd, x) — the probability density (or probability, for Poisson and binomial) of a distribution object at x;\n  pdf(name, x, p1, p2) with a distribution name and its parameters, e.g. pdf(\"Normal\", 0, 0, 1) gives 0.3989.",
        |_, a, _| apply(&a, "pdf", |d, x| d.pdf(x)),
    );
    it.register(
        "cdf",
        "p = cdf(pd, x) — the cumulative distribution of a distribution object at x; cdf(name, x, p1, p2), e.g. cdf(\"Exponential\", 1, 2).",
        |_, a, _| apply(&a, "cdf", |d, x| d.cdf(x)),
    );
    it.register(
        "icdf",
        "x = icdf(pd, p) — the inverse of the cumulative distribution (quantile); icdf(name, p, p1, p2), e.g. icdf(\"Normal\", 0.975, 0, 1) gives 1.96.\n  For Poisson and binomial the smallest k with cdf(k) ≥ p.",
        |_, a, _| apply(&a, "icdf", |d, p| d.icdf(p)),
    );
    it.register(
        "random",
        "r = random(pd) — a random number from a distribution object; random(pd, m, n) or random(pd, [m n]) an m×n array.\n  random(name, p1, p2, m, n) with a distribution name, e.g. random(\"Gamma\", 2, 1, 1, 5). Uses the generator of rand (rng).",
        random_fn,
    );
    it.register(
        "paramci",
        "ci = paramci(pd) — 95% confidence intervals of a fitted distribution's parameters: one column per parameter, [lower; upper].\n  paramci(pd, \"Alpha\", a) for 100(1 − a)%. Exact for the normal, lognormal, exponential and Poisson fits (t, chi-square),\n  Clopper–Pearson for the binomial p, otherwise normal approximations on the log scale.",
        |_, a, _| {
            let pd = object_only(&a, "paramci")?;
            let mut alpha = 0.05;
            if a.len() > 1 {
                match (a[1].text().map(str::to_lowercase).as_deref(), a.get(2)) {
                    (Some("alpha"), Some(v)) => alpha = v.as_scalar()?,
                    _ => return Err(Error::msg("paramci(pd, \"Alpha\", a)")),
                }
            }
            if !(alpha > 0.0 && alpha < 1.0) {
                return Err(Error::msg("paramci: \"Alpha\" must be between 0 and 1"));
            }
            let ci = pd.0.borrow().intervals(alpha).ok_or_else(|| Error::msg("paramci needs a distribution fitted to data (fitdist)"))?;
            Ok(vec![num(ci)])
        },
    );
    it.register(
        "ksdensity",
        "[f, xi, bw] = ksdensity(x) — a kernel estimate of the density of the data x at 100 points xi from 3 bandwidths below\n  the data to 3 above; bw is the bandwidth (Silverman's rule with MAD/0.6745 by default, as MATLAB). ksdensity(x, pts) at\n  the points pts. Options: \"Kernel\" (\"normal\", \"box\", \"triangle\", \"epanechnikov\", unit variance), \"Bandwidth\",\n  \"Support\" (\"unbounded\", \"positive\" or [L U], by a log transform), \"Function\" (\"pdf\", \"cdf\", \"icdf\" at probabilities,\n  default 0.01 to 0.99, \"survivor\", \"cumhazard\"), \"Weights\", \"NumPoints\", \"Censoring\" (1 for right-censored values: the exact values are\n  weighted by the jumps of the Kaplan–Meier estimate, which stops below 1 when the largest value is censored; the rest of\n  the probability is not placed, and icdf beyond it gives NaN). Without outputs it plots the estimate.\n  Two columns: ksdensity(X) with X n×2 is a bivariate product-kernel estimate on a 30×30 grid (xi = [x1(:) x2(:)] of\n  meshgrid; NumPoints per dimension), or at the m×2 points pts; bw has two values (σ·n^(-1/6) each by default), and\n  \"Bandwidth\" takes one or two. \"Function\" \"pdf\" or \"cdf\"; \"Support\" [L1 L2; U1 U2]; \"BoundaryCorrection\",\n  \"reflection\" mirrors the data about the support's finite ends instead of the log transform (the grid then stays\n  inside the support). Without outputs it draws a surface.\n  Example: f = ksdensity([1 2 2 3], 2, \"Bandwidth\", 1) gives 0.3205.",
        ksdensity,
    );
    it.register(
        "truncate",
        "t = truncate(pd, lower, upper) — the distribution object pd restricted to [lower, upper]: its pdf is pdf(pd, x) divided by\n  the probability of the interval and zero outside, and pdf, cdf, icdf, random, mean, median, std, var and iqr use it.\n  The fitted data are left behind, so paramci and negloglik need the untruncated object. Works on kernel distributions too.\n  Example: t = truncate(makedist(\"Normal\"), 0, Inf); mean(t) gives sqrt(2/pi) = 0.7979.",
        truncate,
    );
    it.register("negloglik", "nll = negloglik(pd) — the negative log-likelihood of a fitted distribution at its data.", |_, a, _| {
        let pd = object_only(&a, "negloglik")?;
        let nll = pd.0.borrow().nll().ok_or_else(|| Error::msg("negloglik needs a distribution fitted to data (fitdist)"))?;
        Ok(vec![Value::scalar(nll)])
    });
    extend(it, "mean", Law::mean);
    extend(it, "var", Law::var);
    extend(it, "std", |d| d.var().sqrt());
    extend(it, "median", |d| d.icdf(0.5));
    extend(it, "iqr", |d| d.icdf(0.75) - d.icdf(0.25));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_solve_their_likelihood_equations() {
        let x = [0.8, 1.9, 2.4, 3.1, 4.7, 1.2, 2.2];
        let g = fit(Fam::Gamma, &x, f64::NAN).unwrap();
        let n = x.len() as f64;
        let s = (x.iter().sum::<f64>() / n).ln() - x.iter().map(|v: &f64| v.ln()).sum::<f64>() / n;
        assert!((g[0].ln() - psi(g[0]) - s).abs() < 1e-12);
        let w = fit(Fam::Weibull, &x, f64::NAN).unwrap();
        // the gradient of the log-likelihood vanishes
        let d = |p: Vec<f64>| Dist { fam: Fam::Weibull, p }.nll(&x);
        let h = 1e-6;
        assert!((d(vec![w[0] + h, w[1]]) - d(vec![w[0] - h, w[1]])).abs() / (2.0 * h) < 1e-6);
        assert!((d(vec![w[0], w[1] + h]) - d(vec![w[0], w[1] - h])).abs() / (2.0 * h) < 1e-6);
        let b = fit(Fam::Beta, &[0.2, 0.35, 0.5, 0.62, 0.41, 0.15], f64::NAN).unwrap();
        let db = |p: Vec<f64>| Dist { fam: Fam::Beta, p }.nll(&[0.2, 0.35, 0.5, 0.62, 0.41, 0.15]);
        assert!((db(vec![b[0] + h, b[1]]) - db(vec![b[0] - h, b[1]])).abs() / (2.0 * h) < 1e-6);
    }

    #[test]
    fn inverses_undo_the_distributions() {
        for d in [
            Dist { fam: Fam::Gamma, p: vec![2.5, 1.5] },
            Dist { fam: Fam::Beta, p: vec![0.7, 3.0] },
            Dist { fam: Fam::Weibull, p: vec![2.0, 1.3] },
            Dist { fam: Fam::Lognormal, p: vec![0.5, 0.8] },
        ] {
            for q in [0.001, 0.2, 0.5, 0.9, 0.999] {
                assert!((d.cdf(d.icdf(q)) - q).abs() < 1e-12, "{:?} {q}", d.fam);
            }
        }
        let p = Dist { fam: Fam::Poisson, p: vec![3.0] };
        assert_eq!(p.icdf(0.5), 3.0);
        assert_eq!(p.icdf(p.cdf(2.0)), 2.0);
    }
}
