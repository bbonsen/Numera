//! Everyday numerics of roadmap phase 1b: sets, regular expressions and text helpers,
//! descriptive statistics and regression, special functions and distributions.

mod anovan;
mod describe;
mod fitdist;
mod fitlm;
mod dist;
mod groups;
mod rank;
mod sets;
pub mod special;
mod text;

pub(crate) use dist::{f_upper as dist_f_upper, finv as dist_finv, tcdf as dist_tcdf, tinv as dist_tinv};

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub(crate) fn register_all(it: &mut Interpreter) {
    sets::register(it);
    text::register(it);
    describe::register(it);
    special::register(it);
    dist::register(it);
    groups::register(it);
    rank::register(it);
    anovan::register(it);
    fitlm::register(it);
    // last: it extends mean, median, std, var and iqr
    fitdist::register(it);
}

/// The most arguments each builtin of this module takes (see `arity.rs`); `Some(None)`
/// for one that checks its arguments itself.
pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    Some(Some(match name {
        // special functions
        "gamma" | "gammaln" | "factorial" | "erfinv" | "erfcinv" | "psi" => 1,
        "beta" | "betaln" | "nchoosek" | "besselj" | "bessely" | "besseli" | "besselk" => 2,
        "gammainc" => 3,
        "betainc" => 4,
        // distributions
        "exppdf" | "expcdf" | "expinv" | "poisspdf" | "poisscdf" | "chi2pdf" | "chi2cdf" | "chi2inv" | "tpdf" | "tcdf" | "tinv" => 2,
        "normpdf" | "normcdf" | "norminv" | "unifpdf" | "unifcdf" | "fpdf" | "fcdf" | "finv" | "binopdf" | "binocdf" => 3,
        // statistics
        "randperm" | "mode" | "iqr" => 2,
        "cummax" | "cummin" | "skewness" | "kurtosis" | "zscore" | "prctile" | "quantile" | "regress" => 3,
        "randi" | "corrcoef" | "cov" | "fitlm" | "movmean" | "movmedian" | "movsum" | "movmax" | "movmin" | "movstd" | "movvar" => return Some(None),
        // grouped data and tests (groups.rs)
        "histc" => 3,
        "grpstats" => 5,
        "anova1" | "kruskalwallis" => 3,
        // distribution objects (fitdist.rs)
        "makedist" | "fitdist" | "pdf" | "cdf" | "icdf" | "random" | "mle" => return Some(None),
        "normfit" | "lognfit" | "expfit" | "raylfit" => return Some(Some(4)),
        "gamfit" | "wblfit" => return Some(Some(5)),
        "poissfit" | "betafit" => return Some(Some(2)),
        "binofit" => return Some(Some(3)),
        "paramci" => 3,
        "truncate" => 3,
        "ksdensity" => return Some(None),
        "negloglik" => 1,
        "accumarray" => 6,
        "ttest" | "ttest2" | "ranksum" | "signrank" | "anovan" => return Some(None),
        // sets
        "unique" => 4,
        "ismember" | "setdiff" => 4,
        "union" | "intersect" | "setxor" => 4,
        // text
        "regexp" | "regexpi" | "regexprep" | "pad" | "strip" => return Some(None),
        _ => return None,
    }))
}

pub(crate) fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
pub(crate) fn mat(a: &[Value], i: usize) -> Result<Matrix> {
    arg(a, i)?.to_matrix()
}
pub(crate) fn scal(a: &[Value], i: usize) -> Result<f64> {
    arg(a, i)?.as_scalar()
}

/// The first `n` arguments, and the text options after them (lowercase).
pub(crate) fn opts_and_rest(a: &[Value], n: usize) -> (Vec<Value>, Vec<String>) {
    let vals: Vec<Value> = a.iter().take(n).cloned().collect();
    let opts = a.iter().skip(n).filter_map(|v| v.text().map(str::to_string)).collect();
    (vals, opts)
}

/// Apply `f` element-wise to two arguments with broadcasting (scalar or same shape).
pub(crate) fn zip2(a: &[Value], i: usize, j: usize, name: &str, f: impl Fn(f64, f64) -> f64) -> Result<Matrix> {
    mat(a, i)?.zip(&mat(a, j)?, name, f)
}

/// Apply `f` element-wise to up to three arguments with scalar broadcasting.
pub(crate) fn zip3(x: &Matrix, y: &Matrix, z: &Matrix, name: &str, f: impl Fn(f64, f64, f64) -> f64) -> Result<Matrix> {
    let shapes = [x, y, z];
    let big = shapes.iter().find(|m| !m.is_scalar()).copied().unwrap_or(x);
    for m in shapes {
        if !m.is_scalar() && (m.rows, m.cols) != (big.rows, big.cols) {
            return Err(Error::msg(format!("{name}: the arguments must be scalars or have the same size ({}×{} and {}×{})", big.rows, big.cols, m.rows, m.cols)));
        }
    }
    let at = |m: &Matrix, k: usize| if m.is_scalar() { m.data[0] } else { m.data[k] };
    Ok(Matrix::new(big.rows, big.cols, (0..big.numel()).map(|k| f(at(x, k), at(y, k), at(z, k))).collect()))
}
