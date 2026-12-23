//! Probability distribution objects: `fitdist`, `makedist`, and the functions that take
//! them or a distribution name (`pdf`, `cdf`, `icdf`, `random`, `paramci`, `negloglik`;
//! `mean`, `median`, `std`, `var` and `iqr` of an object).
//!
//! Fits are maximum likelihood, except the normal and lognormal σ, which use n − 1 as
//! MATLAB does. The closed-form fits (normal, lognormal, exponential, Poisson, binomial,
//! Rayleigh) agree with MATLAB to rounding; gamma, Weibull and beta solve their likelihood
//! equations to full precision, where MATLAB's iterations stop a little earlier.

use super::dist::{binocdf, binopdf, chi2inv, normcdf, norminv, normpdf, poisscdf, poisspdf, tinv};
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
}

const FAMILIES: [(Fam, &str, &[&str], &[f64]); 10] = [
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
            other => other,
        };
        FAMILIES
            .iter()
            .find(|f| f.1.to_lowercase() == l)
            .map(|f| f.0)
            .ok_or_else(|| Error::msg(format!("unknown distribution \"{s}\"")).hint("use Normal, Lognormal, Exponential, Gamma, Weibull, Beta, Rayleigh, Poisson, Binomial or Uniform"))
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
        }
    }

    fn pdf(&self, x: f64) -> f64 {
        if !self.valid() || x.is_nan() {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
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
        }
    }

    fn icdf(&self, q: f64) -> f64 {
        if !self.valid() || !(0.0..=1.0).contains(&q) {
            return f64::NAN;
        }
        let p = &self.p;
        match self.fam {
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
        }
    }

    fn nll(&self, x: &[f64]) -> f64 {
        -x.iter().map(|&v| self.pdf(v).ln()).sum::<f64>()
    }
}

// ---------------------------------------------------------------- fitting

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
        Fam::Normal | Fam::Lognormal => 2,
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
    })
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
        _ => {
            // the numerical Hessian of the negative log-likelihood
            let f = |q: &[f64]| Dist { fam: d.fam, p: q.to_vec() }.nll(x);
            let k = p.len();
            let mut h = Matrix::zeros(k, k);
            let step: Vec<f64> = p.iter().map(|v| 1e-4 * v.abs().max(1e-8)).collect();
            for i in 0..k {
                for j in 0..k {
                    let at = |si: f64, sj: f64| {
                        let mut q = p.clone();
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
    }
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
                    let ls = se / v;
                    [v * (-z * ls).exp(), v * (z * ls).exp()]
                })
                .collect()
        }
    };
    let k = cols.len();
    Matrix::new(2, k, cols.into_iter().flatten().collect())
}

// ---------------------------------------------------------------- the object

#[derive(Debug)]
struct PdData {
    d: Dist,
    /// the data of a fit
    x: Option<Vec<f64>>,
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
        class_name(self.0.borrow().d.fam)
    }
    fn display(&self, name: &str) -> String {
        let pd = self.0.borrow();
        let d = &pd.d;
        let short = &class_name(d.fam)[5..];
        let names = d.fam.names();
        let w = names.iter().map(|n| n.len()).max().unwrap_or(1) + 4;
        let ci = pd.x.as_ref().map(|x| intervals(d, x, 0.05));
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
        s
    }
    fn describe(&self) -> String {
        let d = &self.0.borrow().d;
        let parts: Vec<String> = d.fam.names().iter().zip(&d.p).map(|(n, v)| format!("{n} = {}", fmt_num(*v))).collect();
        format!("{} distribution, {}", d.fam.name(), parts.join(", "))
    }
    fn property(&self, name: &str) -> Option<Value> {
        let pd = self.0.borrow();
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
                Value::Num(pd.x.as_ref().map_or_else(|| Matrix::zeros(k, k), |x| covariance(d, x)))
            }
            "IsTruncated" => Value::boolean(false),
            "Truncation" => Value::Num(Matrix::empty()),
            "InputData" => match &pd.x {
                Some(x) => crate::containers::struct_val(StructArray::scalar(vec![
                    ("data".into(), Value::Num(Matrix::col_vec(x.clone()))),
                    ("cens".into(), Value::Num(Matrix::empty())),
                    ("freq".into(), Value::Num(Matrix::empty())),
                ])),
                None => Value::Num(Matrix::empty()),
            },
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        let mut pd = self.0.borrow_mut();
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
            Ok(())
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn pd_of(v: Option<&Value>) -> Option<ProbDist> {
    v.and_then(object_ref::<ProbDist>)
}

// ---------------------------------------------------------------- builtins

fn new_pd(d: Dist, x: Option<Vec<f64>>) -> Value {
    object_val(ProbDist(Rc::new(RefCell::new(PdData { d, x }))))
}

fn fitdist(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = a.first().ok_or_else(|| Error::msg("fitdist(x, name) needs the data and a distribution name"))?.to_matrix()?;
    let name = a.get(1).and_then(|v| v.text()).ok_or_else(|| Error::msg("fitdist(x, name) needs a distribution name, e.g. \"Normal\""))?;
    let fam = Fam::parse(name)?;
    let mut ntrials = f64::NAN;
    let mut i = 2;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "ntrials" => ntrials = val.as_scalar()?,
            other => return Err(Error::msg(format!("fitdist: unknown option \"{other}\"")).hint("options: \"NTrials\" (binomial)")),
        }
        i += 2;
    }
    if !x.is_vector() && !x.is_empty() {
        return Err(Error::msg("fitdist: the data must be a vector"));
    }
    let data: Vec<f64> = x.data.iter().copied().filter(|v| !v.is_nan()).collect();
    let p = fit(fam, &data, ntrials)?;
    Ok(vec![new_pd(Dist { fam, p }, Some(data))])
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
fn dist_and_x(a: &[Value], fname: &str) -> Result<(Vec<Dist>, Matrix)> {
    if let Some(pd) = pd_of(a.first()) {
        let x = a.get(1).ok_or_else(|| Error::msg(format!("{fname}(pd, x) needs x")))?.to_matrix()?;
        if a.len() > 2 {
            return Err(Error::msg(format!("{fname}(pd, x) takes two arguments")));
        }
        return Ok((vec![pd.0.borrow().d.clone()], x));
    }
    let name = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg(format!("{fname} needs a distribution object or name first")).hint(format!("{fname}(pd, x) or {fname}(\"Normal\", x, mu, sigma)")))?;
    let fam = Fam::parse(name)?;
    let x = a.get(1).ok_or_else(|| Error::msg(format!("{fname}(name, x, …) needs x")))?.to_matrix()?;
    let (dists, _) = params_from(fam, &a[2..], x.numel(), fname)?;
    Ok((dists, x))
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

fn apply(a: &[Value], fname: &str, f: impl Fn(&Dist, f64) -> f64) -> Result<Vec<Value>> {
    let (dists, x) = dist_and_x(a, fname)?;
    let mut out = if x.numel() == 1 && dists.len() > 1 {
        let (_, size) = params_from(dists[0].fam, &a[2..], 1, fname)?;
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
    let (dists, rest, psize): (Vec<Dist>, &[Value], Vec<usize>) = if let Some(pd) = pd_of(a.first()) {
        (vec![pd.0.borrow().d.clone()], &a[1..], vec![])
    } else {
        let name = a.first().and_then(|v| v.text()).ok_or_else(|| Error::msg("random needs a distribution object or name").hint("random(pd, m, n) or random(\"Normal\", mu, sigma, m, n)"))?;
        let fam = Fam::parse(name)?;
        let k = fam.names().len().min(a.len() - 1);
        let (d, size) = params_from(fam, &a[1..1 + k], 1, "random")?;
        (d, &a[1 + k..], size)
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
fn extend(it: &mut Interpreter, name: &'static str, f: fn(&Dist) -> f64) {
    let Some(orig) = it.builtin_fn(name) else { return };
    let help: &'static str = Box::leak(format!("{}\n  {name}(pd) of a probability distribution object (fitdist, makedist).", it.builtin_help(name).unwrap_or("")).into_boxed_str());
    it.register(name, help, move |it, a, nargout| match pd_of(a.first()) {
        Some(pd) if a.len() == 1 => Ok(vec![Value::scalar(f(&pd.0.borrow().d))]),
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

/// One parameter per data set (expfit, poissfit, raylfit): a row of estimates and a 2×k interval.
fn one_param(fam: Fam, a: &[Value], fname: &str, nargout: usize) -> Result<Vec<Value>> {
    let sets = fit_data(a, fname, true)?;
    let alpha = alpha_at(a, 1, fname)?;
    if a.len() > 2 {
        return Err(Error::msg(format!("{fname}: censoring and frequencies are not supported (only {fname}(x, alpha))")));
    }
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
    let sets = fit_data(a, fname, false)?;
    let alpha = alpha_at(a, 1, fname)?;
    if a.len() > 2 {
        return Err(Error::msg(format!("{fname}: censoring, frequencies and options are not supported (only {fname}(x, alpha))")));
    }
    let (p, ci) = fit_sets(fam, &sets, alpha)?.remove(0);
    let mut out = vec![num(Matrix::row_vec(p))];
    if nargout > 1 {
        out.push(num(ci));
    }
    Ok(out)
}

fn normfit(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let sets = fit_data(&a, "normfit", true)?;
    let alpha = alpha_at(&a, 1, "normfit")?;
    if a.len() > 2 {
        return Err(Error::msg("normfit: censoring and frequencies are not supported (only normfit(x, alpha))"));
    }
    let fits = fit_sets(Fam::Normal, &sets, alpha)?;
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
    let sets = fit_data(&a, "mle", false)?;
    let (mut fam, mut alpha, mut ntrials) = (Fam::Normal, 0.05, f64::NAN);
    let mut i = 1;
    while i < a.len() {
        let opt = a[i].text().ok_or_else(|| Error::msg(format!("mle: argument {} should be an option name", i + 1)))?.to_lowercase();
        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("mle: option \"{opt}\" needs a value")))?;
        match opt.as_str() {
            "distribution" => fam = Fam::parse(val.text().ok_or_else(|| Error::msg("mle: \"Distribution\" needs a name"))?)?,
            "alpha" => alpha = val.as_scalar()?,
            "ntrials" => ntrials = val.as_scalar()?,
            other => return Err(Error::msg(format!("mle: unknown option \"{other}\"")).hint("options: \"Distribution\", \"Alpha\", \"NTrials\"; custom pdfs and censoring are not supported")),
        }
        i += 2;
    }
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(Error::msg("mle: \"Alpha\" must be between 0 and 1"));
    }
    let x = &sets[0];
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
    it.register("normfit", "[muhat, sigmahat, muci, sigmaci] = normfit(x) — the normal fit of the data x (each column of a matrix; NaN left out):\n  the mean, the standard deviation (n − 1) and their 95% intervals (t and chi-square, exact). normfit(x, alpha) for 100(1 − alpha)%.", normfit);
    it.register("lognfit", "[parmhat, parmci] = lognfit(x) — the lognormal fit: parmhat = [mu sigma] of log(x) (sigma with n − 1), parmci a 2×2 interval.\n  lognfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| two_params(Fam::Lognormal, &a, "lognfit", n));
    it.register("expfit", "[muhat, muci] = expfit(x) — the exponential fit: the mean and its exact 95% interval (chi-square); each column of a matrix.\n  expfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| one_param(Fam::Exponential, &a, "expfit", n));
    it.register("poissfit", "[lambdahat, lambdaci] = poissfit(x) — the Poisson fit: the mean and its exact 95% interval; each column of a matrix.\n  poissfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| one_param(Fam::Poisson, &a, "poissfit", n));
    it.register("raylfit", "[phat, pci] = raylfit(x) — the Rayleigh fit: B = sqrt(sum(x.^2)/(2n)) and its exact 95% interval (chi-square).\n  raylfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| one_param(Fam::Rayleigh, &a, "raylfit", n));
    it.register("gamfit", "[phat, pci] = gamfit(x) — the gamma fit by maximum likelihood: phat = [a b] (shape, scale), pci 95% intervals from the\n  observed information on the log scale, as MATLAB. gamfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| two_params(Fam::Gamma, &a, "gamfit", n));
    it.register("wblfit", "[parmhat, parmci] = wblfit(x) — the Weibull fit by maximum likelihood: parmhat = [A B] (scale, shape), parmci 95% intervals\n  on the log scale, as MATLAB. wblfit(x, alpha) for 100(1 − alpha)%.", |_, a, n| two_params(Fam::Weibull, &a, "wblfit", n));
    it.register("betafit", "[phat, pci] = betafit(x) — the beta fit by maximum likelihood (data between 0 and 1): phat = [a b], pci 95% intervals\n  on the log scale. betafit(x, alpha) for 100(1 − alpha)%.", |_, a, n| two_params(Fam::Beta, &a, "betafit", n));
    it.register("binofit", "[phat, pci] = binofit(x, n) — the binomial probability x/n for each count x of n trials and its exact (Clopper–Pearson) 95%\n  interval, one row [lower upper] per count. binofit(x, n, alpha) for 100(1 − alpha)%. Example: binofit(7, 20).", binofit);
    it.register("mle", "[phat, pci] = mle(x) — maximum-likelihood estimates of the normal distribution (sigma with n, not n − 1) and 95% intervals;\n  mle(x, \"Distribution\", name) for the distributions of fitdist (\"Binomial\" with \"NTrials\"), mle(..., \"Alpha\", a).\n  Custom pdfs and censored data are not supported.", mle);
    it.register(
        "fitdist",
        "pd = fitdist(x, name) — fit a probability distribution to the data x (NaN left out) by maximum likelihood:\n  \"Normal\" (mu, sigma), \"Lognormal\" (mu, sigma), \"Exponential\" (mu), \"Gamma\" (a, b), \"Weibull\" (A, B), \"Beta\" (a, b),\n  \"Rayleigh\" (B), \"Poisson\" (lambda), \"Binomial\" (N, p; with \"NTrials\", N). The normal and lognormal sigma use n − 1, as MATLAB.\n  pd.mu etc. give the parameters; pd.ParameterValues, ParameterNames, ParameterCovariance, DistributionName, InputData.\n  Use pdf(pd, x), cdf, icdf, random(pd, m, n), mean, median, std, var, iqr, paramci(pd) and negloglik(pd).\n  Gamma, Weibull and beta fits solve the likelihood equations exactly; MATLAB's iterations agree to about 6 digits.\n  Example: pd = fitdist([4.1 5.2 6.3 5.0], \"Normal\"); pd.mu gives 5.15.",
        fitdist,
    );
    it.register(
        "makedist",
        "pd = makedist(name, param, value, …) — a probability distribution with given parameters, e.g. makedist(\"Normal\", \"mu\", 2, \"sigma\", 0.5);\n  makedist() is the standard normal. Distributions as fitdist, and \"Uniform\" (Lower, Upper). Parameters left out take their\n  defaults (Normal 0, 1; Exponential 1; Gamma 1, 1; Weibull 1, 1; Beta 1, 1; Poisson 1; Binomial 1, 0.5; Uniform 0, 1).\n  pd.mu = 3 changes a parameter (copies of pd share one object).",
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
            let p = pd.0.borrow();
            let x = p.x.as_ref().ok_or_else(|| Error::msg("paramci needs a distribution fitted to data (fitdist)"))?;
            Ok(vec![num(intervals(&p.d, x, alpha))])
        },
    );
    it.register("negloglik", "nll = negloglik(pd) — the negative log-likelihood of a fitted distribution at its data.", |_, a, _| {
        let pd = object_only(&a, "negloglik")?;
        let p = pd.0.borrow();
        let x = p.x.as_ref().ok_or_else(|| Error::msg("negloglik needs a distribution fitted to data (fitdist)"))?;
        Ok(vec![Value::scalar(p.d.nll(x))])
    });
    extend(it, "mean", Dist::mean);
    extend(it, "var", Dist::var);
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
