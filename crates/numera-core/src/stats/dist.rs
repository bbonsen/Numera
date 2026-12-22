//! Probability distributions: densities, cumulative distributions and inverses of the
//! normal, Student t, chi-square, F, exponential, uniform, Poisson and binomial laws.
//! Arguments broadcast like MATLAB's: scalars, or arrays of one size.

use super::special::{betainc_pq, erfc, erfcinv, gammainc_pq, gammaln};
use super::{mat, zip3};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::f64::consts::PI;

pub fn normcdf(x: f64, mu: f64, s: f64) -> f64 {
    if s <= 0.0 {
        return f64::NAN;
    }
    0.5 * erfc(-(x - mu) / (s * std::f64::consts::SQRT_2))
}
pub fn norminv(p: f64, mu: f64, s: f64) -> f64 {
    if s <= 0.0 || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    mu - s * std::f64::consts::SQRT_2 * erfcinv(2.0 * p)
}
pub(crate) fn normpdf(x: f64, mu: f64, s: f64) -> f64 {
    if s <= 0.0 {
        return f64::NAN;
    }
    let z = (x - mu) / s;
    (-0.5 * z * z).exp() / (s * (2.0 * PI).sqrt())
}

/// P(T > x) for x ≥ 0, Student t with ν degrees of freedom.
fn t_upper(x: f64, nu: f64) -> f64 {
    if x == f64::INFINITY {
        return 0.0;
    }
    if nu == f64::INFINITY {
        return normcdf(-x, 0.0, 1.0);
    }
    let x2 = x * x;
    // I_{ν/(ν+x²)}(ν/2, 1/2) / 2, through the complement where x is small
    if x2 < nu {
        0.5 * betainc_pq(x2 / (nu + x2), 0.5, nu / 2.0).1
    } else {
        0.5 * betainc_pq(nu / (nu + x2), nu / 2.0, 0.5).0
    }
}
pub fn tcdf(x: f64, nu: f64) -> f64 {
    if x.is_nan() || nu.is_nan() || nu <= 0.0 {
        return f64::NAN;
    }
    if x < 0.0 { t_upper(-x, nu) } else { 1.0 - t_upper(x, nu) }
}
fn tpdf(x: f64, nu: f64) -> f64 {
    if nu <= 0.0 {
        return f64::NAN;
    }
    if nu == f64::INFINITY {
        return normpdf(x, 0.0, 1.0);
    }
    (gammaln((nu + 1.0) / 2.0) - gammaln(nu / 2.0) - 0.5 * (nu * PI).ln() - (nu + 1.0) / 2.0 * (x * x / nu).ln_1p()).exp()
}
pub fn tinv(p: f64, nu: f64) -> f64 {
    if p.is_nan() || nu.is_nan() || nu <= 0.0 || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if p == 0.5 {
        return 0.0;
    }
    let q = if p < 0.5 { p } else { 1.0 - p };
    let x = solve_decreasing(|x| t_upper(x, nu), q);
    if p < 0.5 { -x } else { x }
}

fn chi2cdf(x: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return f64::NAN;
    }
    if x <= 0.0 { 0.0 } else { gammainc_pq(x / 2.0, k / 2.0).0 }
}
fn chi2pdf(x: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return f64::NAN;
    }
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if k < 2.0 { f64::INFINITY } else if k == 2.0 { 0.5 } else { 0.0 };
    }
    ((k / 2.0 - 1.0) * x.ln() - x / 2.0 - k / 2.0 * 2f64.ln() - gammaln(k / 2.0)).exp()
}
pub(crate) fn chi2inv(p: f64, k: f64) -> f64 {
    if p.is_nan() || k <= 0.0 || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if p < 0.5 {
        solve_increasing(|x| gammainc_pq(x / 2.0, k / 2.0).0, p)
    } else {
        solve_decreasing(|x| gammainc_pq(x / 2.0, k / 2.0).1, 1.0 - p)
    }
}

fn fcdf_pq(x: f64, d1: f64, d2: f64) -> (f64, f64) {
    if d1 <= 0.0 || d2 <= 0.0 {
        return (f64::NAN, f64::NAN);
    }
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x == f64::INFINITY {
        return (1.0, 0.0);
    }
    let (p, q) = betainc_pq(d1 * x / (d1 * x + d2), d1 / 2.0, d2 / 2.0);
    (p, q)
}
fn fpdf(x: f64, d1: f64, d2: f64) -> f64 {
    if d1 <= 0.0 || d2 <= 0.0 {
        return f64::NAN;
    }
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if d1 < 2.0 { f64::INFINITY } else if d1 == 2.0 { 1.0 } else { 0.0 };
    }
    let l = 0.5 * (d1 * (d1 * x).ln() + d2 * d2.ln() - (d1 + d2) * (d1 * x + d2).ln()) - x.ln() - super::special::betaln(d1 / 2.0, d2 / 2.0);
    l.exp()
}
pub fn finv(p: f64, d1: f64, d2: f64) -> f64 {
    if p.is_nan() || d1 <= 0.0 || d2 <= 0.0 || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if p < 0.5 {
        solve_increasing(|x| fcdf_pq(x, d1, d2).0, p)
    } else {
        solve_decreasing(|x| fcdf_pq(x, d1, d2).1, 1.0 - p)
    }
}
/// P(F > x): the p-value of an F statistic.
pub fn f_upper(x: f64, d1: f64, d2: f64) -> f64 {
    fcdf_pq(x, d1, d2).1
}

pub(crate) fn poisspdf(k: f64, l: f64) -> f64 {
    if l < 0.0 || l.is_nan() || k.is_nan() {
        return f64::NAN;
    }
    if k < 0.0 || k.fract() != 0.0 {
        return 0.0;
    }
    if l == 0.0 {
        return if k == 0.0 { 1.0 } else { 0.0 };
    }
    (k * l.ln() - l - gammaln(k + 1.0)).exp()
}
pub(crate) fn poisscdf(k: f64, l: f64) -> f64 {
    if l < 0.0 || l.is_nan() || k.is_nan() {
        return f64::NAN;
    }
    if k < 0.0 {
        return 0.0;
    }
    if l == 0.0 {
        return 1.0;
    }
    gammainc_pq(l, k.floor() + 1.0).1
}
pub(crate) fn binopdf(k: f64, n: f64, p: f64) -> f64 {
    if !(0.0..=1.0).contains(&p) || n < 0.0 || n.fract() != 0.0 {
        return f64::NAN;
    }
    if k < 0.0 || k > n || k.fract() != 0.0 {
        return 0.0;
    }
    if p == 0.0 {
        return if k == 0.0 { 1.0 } else { 0.0 };
    }
    if p == 1.0 {
        return if k == n { 1.0 } else { 0.0 };
    }
    (gammaln(n + 1.0) - gammaln(k + 1.0) - gammaln(n - k + 1.0) + k * p.ln() + (n - k) * (-p).ln_1p()).exp()
}
pub(crate) fn binocdf(k: f64, n: f64, p: f64) -> f64 {
    if !(0.0..=1.0).contains(&p) || n < 0.0 || n.fract() != 0.0 {
        return f64::NAN;
    }
    if k < 0.0 {
        return 0.0;
    }
    let k = k.floor();
    if k >= n {
        return 1.0;
    }
    betainc_pq(1.0 - p, n - k, k + 1.0).0
}

/// x ≥ 0 with g(x) = q for g decreasing from g(0) toward 0 (a tail probability).
fn solve_decreasing(g: impl Fn(f64) -> f64, q: f64) -> f64 {
    if q <= 0.0 {
        return f64::INFINITY;
    }
    let mut lo = 0.0;
    let mut hi = 1.0;
    while g(hi) > q {
        lo = hi;
        hi *= 2.0;
        if hi > 1e300 {
            return f64::INFINITY;
        }
    }
    // bisection on the log of the probability: ~60 steps reach full precision
    let lq = q.ln();
    for _ in 0..200 {
        let mid = if hi / lo.max(1e-300) > 4.0 && lo > 0.0 { (lo * hi).sqrt() } else { 0.5 * (lo + hi) };
        if mid <= lo || mid >= hi {
            break;
        }
        if g(mid).ln() > lq { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}
/// x ≥ 0 with g(x) = p for g increasing from 0 (a lower tail probability).
fn solve_increasing(g: impl Fn(f64) -> f64, p: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    let mut lo = 0.0;
    let mut hi = 1.0;
    while g(hi) < p {
        lo = hi;
        hi *= 2.0;
        if hi > 1e300 {
            return f64::INFINITY;
        }
    }
    // shrink the lower end too, for tiny p
    while lo == 0.0 && g(hi / 2.0) > p && hi > 1e-300 {
        hi /= 2.0;
    }
    if lo == 0.0 {
        lo = hi / 2.0;
    }
    let lp = p.ln();
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi {
            break;
        }
        if g(mid).ln() < lp { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

/// Arguments of a distribution function: x, then parameters with defaults.
fn args3(a: &[Value], name: &str, defaults: &[f64]) -> Result<(Matrix, Matrix, Matrix)> {
    let need = 1 + defaults.iter().filter(|d| d.is_nan()).count();
    if a.len() < need {
        return Err(Error::msg(format!("{name} needs {need} arguments")).hint(format!("see help(\"{name}\")")));
    }
    let get = |i: usize| -> Result<Matrix> {
        match a.get(i) {
            Some(v) => v.to_matrix(),
            None => Ok(Matrix::scalar(defaults.get(i - 1).copied().unwrap_or(0.0))),
        }
    };
    Ok((mat(a, 0)?, get(1)?, get(2)?))
}

type F3 = fn(f64, f64, f64) -> f64;

pub fn register(it: &mut Interpreter) {
    // (name, function, defaults for the parameters: NaN = required, help)
    let table: &[(&str, F3, &[f64], &str)] = &[
        ("normpdf", normpdf, &[0.0, 1.0], "normpdf(x, mu=0, sigma=1) — normal probability density"),
        ("normcdf", normcdf, &[0.0, 1.0], "normcdf(x, mu=0, sigma=1) — normal cumulative distribution"),
        ("norminv", norminv, &[0.0, 1.0], "norminv(p, mu=0, sigma=1) — inverse of the normal cumulative distribution (quantile)"),
        ("tpdf", |x, nu, _| tpdf(x, nu), &[f64::NAN], "tpdf(x, nu) — Student t probability density with nu degrees of freedom"),
        ("tcdf", |x, nu, _| tcdf(x, nu), &[f64::NAN], "tcdf(x, nu) — Student t cumulative distribution"),
        ("tinv", |p, nu, _| tinv(p, nu), &[f64::NAN], "tinv(p, nu) — inverse of the Student t cumulative distribution, e.g. tinv(0.975, 10) for a 95% interval"),
        ("chi2pdf", |x, k, _| chi2pdf(x, k), &[f64::NAN], "chi2pdf(x, k) — chi-square probability density with k degrees of freedom"),
        ("chi2cdf", |x, k, _| chi2cdf(x, k), &[f64::NAN], "chi2cdf(x, k) — chi-square cumulative distribution"),
        ("chi2inv", |p, k, _| chi2inv(p, k), &[f64::NAN], "chi2inv(p, k) — inverse of the chi-square cumulative distribution"),
        ("fpdf", fpdf, &[f64::NAN, f64::NAN], "fpdf(x, d1, d2) — F probability density"),
        ("fcdf", |x, a, b| fcdf_pq(x, a, b).0, &[f64::NAN, f64::NAN], "fcdf(x, d1, d2) — F cumulative distribution"),
        ("finv", finv, &[f64::NAN, f64::NAN], "finv(p, d1, d2) — inverse of the F cumulative distribution"),
        ("exppdf", |x, mu, _| if mu <= 0.0 { f64::NAN } else if x < 0.0 { 0.0 } else { (-x / mu).exp() / mu }, &[1.0], "exppdf(x, mu=1) — exponential probability density with mean mu"),
        ("expcdf", |x, mu, _| if mu <= 0.0 { f64::NAN } else if x < 0.0 { 0.0 } else { -(-x / mu).exp_m1() }, &[1.0], "expcdf(x, mu=1) — exponential cumulative distribution with mean mu"),
        ("expinv", |p, mu, _| if mu <= 0.0 || !(0.0..=1.0).contains(&p) { f64::NAN } else { -mu * (-p).ln_1p() }, &[1.0], "expinv(p, mu=1) — inverse of the exponential cumulative distribution"),
        ("unifpdf", |x, a, b| if a >= b { f64::NAN } else if x < a || x > b { 0.0 } else { 1.0 / (b - a) }, &[0.0, 1.0], "unifpdf(x, a=0, b=1) — uniform probability density on [a, b]"),
        ("unifcdf", |x, a, b| if a >= b { f64::NAN } else { ((x - a) / (b - a)).clamp(0.0, 1.0) }, &[0.0, 1.0], "unifcdf(x, a=0, b=1) — uniform cumulative distribution on [a, b]"),
        ("poisspdf", |k, l, _| poisspdf(k, l), &[f64::NAN], "poisspdf(k, lambda) — Poisson probability of k events"),
        ("poisscdf", |k, l, _| poisscdf(k, l), &[f64::NAN], "poisscdf(k, lambda) — Poisson probability of at most k events"),
        ("binopdf", binopdf, &[f64::NAN, f64::NAN], "binopdf(k, n, p) — binomial probability of k successes in n trials"),
        ("binocdf", binocdf, &[f64::NAN, f64::NAN], "binocdf(k, n, p) — binomial probability of at most k successes in n trials"),
    ];
    for &(name, f, defaults, help) in table {
        it.register(name, help, move |_, a, _| {
            let (x, p, q) = args3(&a, name, defaults)?;
            Ok(vec![Value::Num(zip3(&x, &p, &q, name, f)?)])
        });
    }
}
