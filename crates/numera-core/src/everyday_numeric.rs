//! Everyday numeric builtins of roadmap phase 1b that MATLAB users reach for: spread and
//! scaling (`range`, `bounds`, `mad`, `rescale`, `normalize`, `vecnorm`), the k largest
//! values (`maxk`, `mink`), order checks and permutations (`issorted`, `perms`), missing
//! data (`ismissing`, `rmmissing`, `fillmissing`), local extremes and trends (`islocalmax`,
//! `islocalmin`, `detrend`), random numbers from distributions (`normrnd`, `unifrnd`,
//! `exprnd`, `binornd`, `poissrnd`, `randsample`), binning (`discretize`), distances
//! (`pdist`, `pdist2`, `squareform`), page-wise matrix products (`pagemtimes`,
//! `pagetranspose`) and a few element functions (`cbrt`, `sinc`, `polyvalm`).
//!
//! Each builtin is one [`Spec`], as in `everyday.rs`; [`max_args`] answers for `arity.rs`
//! from the same table. Statistics here skip NaN, as MATLAB's do.

use crate::containers::CellArray;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::nd::{default_dim, reduce_along};
use crate::value::Value;
use std::rc::Rc;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    // ---- spread and scaling
    spec("range", Some(2), "range(x) — max(x) − min(x) along the first dimension that is not 1 (NaN skipped); range(x, dim) along dim.\n  Example: range([4 1 7]) gives 6.", range),
    spec("bounds", Some(2), "[S, L] = bounds(x) — the smallest and the largest value (NaN skipped), along the first dimension that is not 1; bounds(x, dim) along dim.\n  Example: [s, l] = bounds([4 1 7]) gives s = 1, l = 7.", bounds),
    spec("mad", Some(3), "mad(x) — mean absolute deviation, mean(abs(x − mean(x))); mad(x, 1) the median absolute deviation, median(abs(x − median(x))).\n  NaN is skipped; mad(x, flag, dim) along dim. Example: mad([1 2 3 4 100], 1) gives 1.", mad),
    spec("rescale", Some(3), "rescale(A) — A scaled linearly to [0, 1] (its smallest value to 0, its largest to 1); rescale(A, l, u) to [l, u].\n  A constant A gives l. Example: rescale([2 4 6]) gives [0 0.5 1].", rescale),
    spec(
        "normalize",
        None,
        "normalize(A) — center and scale A to mean 0 and standard deviation 1 (z-scores) along the first dimension that is not 1; normalize(A, dim) along dim.\n  normalize(A, method) or normalize(A, method, param): \"zscore\" (\"std\" or \"robust\": median and median absolute deviation),\n  \"norm\" (divide by the p-norm, p = 2 by default; Inf too), \"range\" (to [0, 1], or [a b]), \"center\" (subtract \"mean\", \"median\" or a number),\n  \"scale\" (divide by \"std\", \"mad\", \"first\" or a number). NaN is skipped. Example: normalize([1 2 3]) gives [-1 0 1].",
        normalize,
    ),
    spec("vecnorm", Some(3), "vecnorm(A) — the 2-norm of each column of A (of a vector: its norm); vecnorm(A, p) the p-norm (Inf too); vecnorm(A, p, dim) along dim.\n  Example: vecnorm([3 1; 4 1]) gives [5 1.4142].", vecnorm),
    // ---- order
    spec("maxk", Some(3), "B = maxk(A, k) — the k largest values along the first dimension that is not 1, largest first; maxk(A, k, dim) along dim.\n  [B, I] = maxk(...) also gives their indices. NaN comes last (only when there are fewer than k numbers).\n  Example: maxk([3 9 1 7], 2) gives [9 7].", |_, a, n| topk(&a, n, true)),
    spec("mink", Some(3), "B = mink(A, k) — the k smallest values along the first dimension that is not 1, smallest first; mink(A, k, dim) along dim.\n  [B, I] = mink(...) also gives their indices. NaN comes last. Example: mink([3 9 1 7], 2) gives [1 3].", |_, a, n| topk(&a, n, false)),
    spec("issorted", Some(2), "issorted(A) — true if A is in ascending order (each column of a matrix); issorted(A, \"descend\"), \"monotonic\" (either way), or \"rows\" (rows as sortrows orders them).\n  NaN counts as larger than any number. Example: issorted([1 2 2 5]) gives true.\n  Works on string arrays and cell arrays of text too (missing strings count as last)", issorted),
    spec("perms", Some(1), "perms(v) — all orderings of the elements of v, one per row, in reverse lexicographic order (as MATLAB); at most 11 elements.\n  Example: perms([1 2 3]) gives [3 2 1; 3 1 2; 2 3 1; 2 1 3; 1 3 2; 1 2 3].", perms),
    // ---- missing data
    spec("ismissing", Some(1), "ismissing(A) — true at the missing entries: NaN in numbers, <missing> in strings, a space in text, an empty text in a cell array of text.\n  Example: ismissing([1 NaN 3]) gives [false true false].", ismissing),
    spec("rmmissing", Some(2), "B = rmmissing(A) — A without its missing entries (a vector), or without the rows that hold one (a matrix); rmmissing(A, 2) removes columns instead.\n  [B, TF] = rmmissing(A) also gives which were removed. Example: rmmissing([1 NaN 3]) gives [1 3].", rmmissing),
    spec(
        "fillmissing",
        None,
        "B = fillmissing(A, method) — replace NaN along the first dimension that is not 1 (each column of a matrix); fillmissing(A, method, dim) along dim.\n  Methods: \"constant\" v (fillmissing(A, \"constant\", v)), \"previous\", \"next\", \"nearest\", \"linear\" (also beyond the ends).\n  [B, TF] = fillmissing(...) also gives which entries were filled. Example: fillmissing([1 NaN 3], \"linear\") gives [1 2 3].",
        fillmissing,
    ),
    // ---- extremes and trends
    spec("islocalmax", Some(2), "islocalmax(A) — true at the local maxima along the first dimension that is not 1 (a flat top counts once, at its middle); islocalmax(A, dim) along dim.\n  The ends are never local maxima. Example: islocalmax([1 3 2 5 4]) gives [0 1 0 1 0].", |_, a, _| local_ext(&a, true)),
    spec("islocalmin", Some(2), "islocalmin(A) — true at the local minima along the first dimension that is not 1 (a flat bottom counts once, at its middle); islocalmin(A, dim) along dim.\n  Example: islocalmin([3 1 2 0 4]) gives [0 1 0 1 0].", |_, a, _| local_ext(&a, false)),
    spec("detrend", Some(2), "detrend(x) — x minus its least-squares straight line (each column of a matrix); detrend(x, 0) minus its mean; detrend(x, n) minus a polynomial of degree n.\n  detrend(x, \"constant\") and \"linear\" also work. Example: detrend([1 2 4]) gives [1/6 -1/3 1/6].", detrend),
    // ---- random numbers
    spec("normrnd", None, "normrnd(mu, sigma) — normal random numbers with mean mu and standard deviation sigma (the size of the parameters);\n  normrnd(mu, sigma, n), normrnd(mu, sigma, m, n, …) or normrnd(mu, sigma, [m n …]) give that size. rng(seed) repeats them.", |it, a, _| random(it, &a, 2, Dist::Normal)),
    spec("unifrnd", None, "unifrnd(a, b) — uniform random numbers on [a, b]; unifrnd(a, b, m, n, …) or unifrnd(a, b, [m n …]) give that size.", |it, a, _| random(it, &a, 2, Dist::Uniform)),
    spec("exprnd", None, "exprnd(mu) — exponential random numbers with mean mu; exprnd(mu, m, n, …) or exprnd(mu, [m n …]) give that size.", |it, a, _| random(it, &a, 1, Dist::Exponential)),
    spec("binornd", None, "binornd(n, p) — binomial random numbers: successes in n trials with probability p; binornd(n, p, m, k, …) or binornd(n, p, [m k …]) give that size.", |it, a, _| random(it, &a, 2, Dist::Binomial)),
    spec("poissrnd", None, "poissrnd(lambda) — Poisson random numbers with mean lambda; poissrnd(lambda, m, n, …) or poissrnd(lambda, [m n …]) give that size.", |it, a, _| random(it, &a, 1, Dist::Poisson)),
    spec("gamrnd", None, "gamrnd(a, b) — gamma random numbers with shape a and scale b (mean a·b); gamrnd(a, b, m, n, …) or gamrnd(a, b, [m n …]) give that size.", |it, a, _| random(it, &a, 2, Dist::Gamma)),
    spec("betarnd", None, "betarnd(a, b) — beta random numbers on [0, 1] (mean a/(a+b)); betarnd(a, b, m, n, …) or betarnd(a, b, [m n …]) give that size.", |it, a, _| random(it, &a, 2, Dist::Beta)),
    spec("chi2rnd", None, "chi2rnd(nu) — chi-square random numbers with nu degrees of freedom; chi2rnd(nu, m, n, …) or chi2rnd(nu, [m n …]) give that size.", |it, a, _| random(it, &a, 1, Dist::ChiSquare)),
    spec("trnd", None, "trnd(nu) — Student's t random numbers with nu degrees of freedom; trnd(nu, m, n, …) or trnd(nu, [m n …]) give that size.", |it, a, _| random(it, &a, 1, Dist::StudentT)),
    spec("lognrnd", None, "lognrnd(mu, sigma) — lognormal random numbers: exp of normal numbers with mean mu and standard deviation sigma;\n  lognrnd(mu, sigma, m, n, …) or lognrnd(mu, sigma, [m n …]) give that size.", |it, a, _| random(it, &a, 2, Dist::LogNormal)),
    spec(
        "randsample",
        Some(4),
        "y = randsample(n, k) — k distinct integers drawn at random from 1:n, as a column; randsample(population, k) draws from the elements of a vector.\n  randsample(n, k, true) draws with replacement; randsample(n, k, true, w) with replacement and weights w. rng(seed) repeats them.",
        randsample,
    ),
    // ---- binning, distances, pages
    spec("discretize", Some(3), "Y = discretize(X, edges) — the bin of each value: k when edges(k) <= x < edges(k+1), the last bin including edges(end); NaN outside.\n  discretize(X, edges, values) gives values(k) instead of k. Example: discretize([1 2.5 4], [0 2 4]) gives [1 2 2].", discretize),
    spec(
        "pdist",
        Some(3),
        "d = pdist(X) — the distances between the rows of X, as a row: pairs (1,2), (1,3), …, (2,3), …; squareform(d) gives the matrix.\n  pdist(X, metric): \"euclidean\" (default), \"squaredeuclidean\", \"cityblock\", \"chebychev\", \"minkowski\" (pdist(X, \"minkowski\", p)), \"cosine\".\n  Example: pdist([0 0; 3 4; 6 8]) gives [5 10 5].",
        pdist,
    ),
    spec("pdist2", Some(4), "D = pdist2(X, Y) — the distance from each row of X to each row of Y (numel rows of X × rows of Y); pdist2(X, Y, metric) with the metrics of pdist.\n  Example: pdist2([0 0], [3 4; 6 8]) gives [5 10].", pdist2),
    spec("squareform", Some(2), "squareform(d) — the symmetric distance matrix of a pdist row (zero diagonal); squareform(D) of a symmetric matrix gives the row back.\n  squareform(x, \"tomatrix\") or \"tovector\" says which way.", squareform),
    spec("pagemtimes", Some(2), "Z = pagemtimes(X, Y) — the matrix product of each page: Z(:,:,i) = X(:,:,i) * Y(:,:,i); a single page on either side is used for every page.\n  Example: size(pagemtimes(ones(2, 3, 4), ones(3, 5))) gives [2 5 4].", pagemtimes),
    spec("pagetranspose", Some(1), "pagetranspose(X) — the transpose of each page X(:,:,i).", pagetranspose),
    // ---- element functions
    spec("cbrt", Some(1), "cbrt(x) — the real cube root (negative for negative x). Example: cbrt(-27) gives -3.", |_, a, _| elementwise(&a, f64::cbrt)),
    spec("sinc", Some(1), "sinc(x) — sin(pi x) / (pi x), and 1 at x = 0. Example: sinc(0.5) gives 0.6366.", |_, a, _| elementwise(&a, sinc_of)),
    spec("polyvalm", Some(2), "Y = polyvalm(p, X) — the polynomial p evaluated with matrix products at the square matrix X: p(1) X^n + … + p(n+1) I.\n  Example: polyvalm([1 0 -1], [1 2; 0 3]) gives [0 8; 0 8].", polyvalm),
];

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
}

// ---------------------------------------------------------------- helpers

pub(crate) fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
pub(crate) fn mat(a: &[Value], i: usize) -> Result<Matrix> {
    arg(a, i)?.to_matrix()
}
pub(crate) fn num(m: Matrix) -> Value {
    Value::Num(m)
}
pub(crate) fn boolean(m: Matrix) -> Value {
    Value::Bool(m)
}

/// A dimension argument at `i` (1-based in the call, 0-based here), or the first dimension of
/// `m` that is not 1.
pub(crate) fn dim_at(a: &[Value], i: usize, m: &Matrix) -> Result<usize> {
    match a.get(i) {
        Some(v) if v.text().is_none() && !v.to_matrix().is_ok_and(|d| d.is_empty()) => {
            let d = v.as_scalar()?;
            if d < 1.0 || d.fract() != 0.0 {
                return Err(Error::msg("the dimension must be a positive whole number"));
            }
            Ok((d as usize - 1).min(crate::nd::MAX_DIMS))
        }
        _ => Ok(default_dim(m)),
    }
}

/// The layout of the lines along `dim`: (length, stride, count of outer blocks).
fn lines(dims: &[usize], dim: usize) -> (usize, usize, usize) {
    let n = dims.get(dim).copied().unwrap_or(1);
    let stride: usize = dims[..dim.min(dims.len())].iter().product();
    let outer: usize = dims.iter().skip(dim + 1).product();
    (n, stride, outer)
}

/// Each line along `dim` replaced by `f(line)`, which has `len` elements (the size of that
/// dimension becomes `len`).
pub(crate) fn map_lines(m: &Matrix, dim: usize, len: usize, mut f: impl FnMut(&[f64]) -> Vec<f64>) -> Matrix {
    let mut dims = m.dims();
    while dims.len() <= dim {
        dims.push(1);
    }
    let (n, stride, outer) = lines(&dims, dim);
    let mut out = vec![0.0; stride * len * outer];
    let mut line = Vec::with_capacity(n);
    for o in 0..outer {
        for i in 0..stride {
            line.clear();
            line.extend((0..n).map(|k| m.data[i + stride * (k + n * o)]));
            for (k, x) in f(&line).into_iter().enumerate().take(len) {
                out[i + stride * (k + len * o)] = x;
            }
        }
    }
    dims[dim] = len;
    Matrix::nd(&dims, out)
}

pub(crate) fn not_nan(v: &[f64]) -> Vec<f64> {
    v.iter().copied().filter(|x| !x.is_nan()).collect()
}
pub(crate) fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}
pub(crate) fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
}
pub(crate) fn std_dev(v: &[f64]) -> f64 {
    if v.len() < 2 {
        return 0.0;
    }
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64).sqrt()
}
fn min_max(v: &[f64]) -> (f64, f64) {
    let v = not_nan(v);
    if v.is_empty() {
        return (f64::NAN, f64::NAN);
    }
    (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
}

fn elementwise(a: &[Value], f: fn(f64) -> f64) -> Result<Vec<Value>> {
    Ok(vec![num(mat(a, 0)?.map(f))])
}
fn sinc_of(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

// ---------------------------------------------------------------- spread and scaling

fn range(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let dim = dim_at(&a, 1, &m)?;
    Ok(vec![num(reduce_along(&m, dim, |v| {
        let (lo, hi) = min_max(v);
        hi - lo
    }))])
}

fn bounds(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    if m.is_empty() {
        return Ok(vec![num(Matrix::empty()), num(Matrix::empty())]);
    }
    let dim = dim_at(&a, 1, &m)?;
    Ok(vec![num(reduce_along(&m, dim, |v| min_max(v).0)), num(reduce_along(&m, dim, |v| min_max(v).1))])
}

fn mad(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let flag = match a.get(1) {
        Some(v) if !v.to_matrix().is_ok_and(|d| d.is_empty()) => v.as_scalar()?,
        _ => 0.0,
    };
    if flag != 0.0 && flag != 1.0 {
        return Err(Error::msg("mad: the flag must be 0 (mean) or 1 (median)"));
    }
    let dim = dim_at(&a, 2, &m)?;
    Ok(vec![num(reduce_along(&m, dim, |v| {
        let v = not_nan(v);
        if v.is_empty() {
            return f64::NAN;
        }
        if flag == 0.0 {
            let c = mean(&v);
            mean(&v.iter().map(|x| (x - c).abs()).collect::<Vec<_>>())
        } else {
            let c = median(&v);
            median(&v.iter().map(|x| (x - c).abs()).collect::<Vec<_>>())
        }
    }))])
}

fn rescale(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let l = if a.len() > 1 { arg(&a, 1)?.as_scalar()? } else { 0.0 };
    let u = if a.len() > 2 { arg(&a, 2)?.as_scalar()? } else { 1.0 };
    let (lo, hi) = min_max(&m.data);
    Ok(vec![num(m.map(|x| if hi > lo { l + (x - lo) / (hi - lo) * (u - l) } else if x.is_nan() { x } else { l }))])
}

fn normalize(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    // normalize(A, dim, method, param) or normalize(A, method, param)
    let (dim, rest) = match a.get(1) {
        Some(v) if v.text().is_none() => (dim_at(&a, 1, &m)?, &a[2.min(a.len())..]),
        _ => (default_dim(&m), &a[1.min(a.len())..]),
    };
    let method = match rest.first() {
        None => "zscore".to_string(),
        Some(v) => v.text().ok_or_else(|| Error::msg("normalize: the method must be text, e.g. \"range\""))?.to_ascii_lowercase(),
    };
    let param = rest.get(1);
    let param_text = param.and_then(|v| v.text()).map(str::to_ascii_lowercase);
    type LineFn = Box<dyn Fn(&[f64]) -> Vec<f64>>;
    let f: LineFn = match method.as_str() {
        "zscore" => match param_text.as_deref() {
            None | Some("std") => Box::new(move |v| {
                let k = not_nan(v);
                shift_scale(mean(&k), std_dev(&k), v)
            }),
            Some("robust") => Box::new(move |v| {
                let k = not_nan(v);
                let c = median(&k);
                shift_scale(c, median(&k.iter().map(|x| (x - c).abs()).collect::<Vec<_>>()), v)
            }),
            Some(o) => return Err(Error::msg(format!("normalize: unknown zscore type \"{o}\" (use \"std\" or \"robust\")"))),
        },
        "norm" => {
            let p = match param {
                Some(v) => v.as_scalar()?,
                None => 2.0,
            };
            Box::new(move |v| {
                let k = not_nan(v);
                let n = if p.is_infinite() { k.iter().fold(0.0_f64, |m, x| m.max(x.abs())) } else { k.iter().map(|x| x.abs().powf(p)).sum::<f64>().powf(1.0 / p) };
                shift_scale(0.0, n, v)
            })
        }
        "range" => {
            let (lo, hi) = match param {
                Some(v) => {
                    let r = v.to_matrix()?;
                    if r.numel() != 2 {
                        return Err(Error::msg("normalize: the range must be [a b]"));
                    }
                    (r.data[0], r.data[1])
                }
                None => (0.0, 1.0),
            };
            Box::new(move |v| {
                let (mn, mx) = min_max(v);
                v.iter().map(|x| lo + (x - mn) / (mx - mn) * (hi - lo)).collect()
            })
        }
        "center" => match (param_text.as_deref(), param) {
            (None | Some("mean"), None) | (Some("mean"), _) => Box::new(|v| shift_scale(mean(&not_nan(v)), 1.0, v)),
            (Some("median"), _) => Box::new(|v| shift_scale(median(&not_nan(v)), 1.0, v)),
            (None, Some(c)) => {
                let c = c.as_scalar()?;
                Box::new(move |v| shift_scale(c, 1.0, v))
            }
            (Some(o), _) => return Err(Error::msg(format!("normalize: unknown center \"{o}\" (use \"mean\", \"median\" or a number)"))),
        },
        "scale" => match (param_text.as_deref(), param) {
            (None | Some("std"), None) | (Some("std"), _) => Box::new(|v| shift_scale(0.0, std_dev(&not_nan(v)), v)),
            (Some("mad"), _) => Box::new(|v| {
                let k = not_nan(v);
                let c = median(&k);
                shift_scale(0.0, median(&k.iter().map(|x| (x - c).abs()).collect::<Vec<_>>()), v)
            }),
            (Some("first"), _) => Box::new(|v| shift_scale(0.0, v.first().copied().unwrap_or(1.0), v)),
            (None, Some(s)) => {
                let s = s.as_scalar()?;
                Box::new(move |v| shift_scale(0.0, s, v))
            }
            (Some(o), _) => return Err(Error::msg(format!("normalize: unknown scale \"{o}\" (use \"std\", \"mad\", \"first\" or a number)"))),
        },
        o => return Err(Error::msg(format!("normalize: unknown method \"{o}\" (use \"zscore\", \"norm\", \"range\", \"center\" or \"scale\")"))),
    };
    let len = m.dims().get(dim).copied().unwrap_or(1);
    Ok(vec![num(map_lines(&m, dim, len, f))])
}

fn shift_scale(c: f64, s: f64, v: &[f64]) -> Vec<f64> {
    v.iter().map(|x| (x - c) / s).collect()
}

fn vecnorm(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let p = match a.get(1) {
        Some(v) if !v.to_matrix().is_ok_and(|d| d.is_empty()) => v.as_scalar()?,
        _ => 2.0,
    };
    if p.is_nan() || p <= 0.0 {
        return Err(Error::msg("vecnorm: p must be a positive number or Inf"));
    }
    let dim = dim_at(&a, 2, &m)?;
    Ok(vec![num(reduce_along(&m, dim, |v| {
        if p.is_infinite() {
            v.iter().fold(0.0_f64, |m, x| if x.is_nan() { f64::NAN } else { m.max(x.abs()) })
        } else if p == 2.0 {
            // scaled, so large and small values do not overflow or underflow
            let s = v.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
            if s == 0.0 || s.is_infinite() {
                return s;
            }
            s * v.iter().map(|x| (x / s).powi(2)).sum::<f64>().sqrt()
        } else {
            v.iter().map(|x| x.abs().powf(p)).sum::<f64>().powf(1.0 / p)
        }
    }))])
}

// ---------------------------------------------------------------- order

fn topk(a: &[Value], nargout: usize, largest: bool) -> Result<Vec<Value>> {
    let m = mat(a, 0)?;
    let k = arg(a, 1)?.as_scalar()?;
    if k < 0.0 || k.fract() != 0.0 {
        return Err(Error::msg("k must be a non-negative whole number"));
    }
    let dim = dim_at(a, 2, &m)?;
    let n = m.dims().get(dim).copied().unwrap_or(1);
    let len = (k as usize).min(n);
    let order = |v: &[f64]| {
        let mut idx: Vec<usize> = (0..v.len()).collect();
        // NaN last either way; stable, so equal values keep their order
        idx.sort_by(|&i, &j| match (v[i].is_nan(), v[j].is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ if largest => v[j].total_cmp(&v[i]),
            _ => v[i].total_cmp(&v[j]),
        });
        idx
    };
    let vals = map_lines(&m, dim, len, |v| order(v).into_iter().take(len).map(|i| v[i]).collect());
    let mut out = vec![num(vals)];
    if nargout > 1 {
        out.push(num(map_lines(&m, dim, len, |v| order(v).into_iter().take(len).map(|i| (i + 1) as f64).collect())));
    }
    Ok(out)
}

fn issorted(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let mode = match a.get(1) {
        None => "ascend".to_string(),
        Some(v) => v.text().ok_or_else(|| Error::msg("issorted: the option must be \"ascend\", \"descend\", \"monotonic\" or \"rows\""))?.to_ascii_lowercase(),
    };
    // NaN above every number, as sort places it
    let le = |x: f64, y: f64| y.is_nan() || (!x.is_nan() && x <= y);
    let ascending = |v: &[f64]| v.windows(2).all(|w| le(w[0], w[1]));
    let descending = |v: &[f64]| v.windows(2).all(|w| le(w[1], w[0]));
    let ok = match mode.as_str() {
        "rows" => (1..m.rows).all(|r| {
            let row = |r: usize| (0..m.cols).map(|c| m.get(r, c)).collect::<Vec<f64>>();
            let (x, y) = (row(r - 1), row(r));
            match x.iter().zip(&y).find(|(p, q)| p.total_cmp(q) != std::cmp::Ordering::Equal) {
                None => true,
                Some((&p, &q)) => le(p, q),
            }
        }),
        "ascend" | "descend" | "monotonic" => {
            let dim = default_dim(&m);
            let mut all = true;
            map_lines(&m, dim, 1, |v| {
                all &= match mode.as_str() {
                    "ascend" => ascending(v),
                    "descend" => descending(v),
                    _ => ascending(v) || descending(v),
                };
                vec![0.0]
            });
            all
        }
        o => return Err(Error::msg(format!("issorted: unknown option \"{o}\" (use \"ascend\", \"descend\", \"monotonic\" or \"rows\")"))),
    };
    Ok(vec![Value::boolean(ok)])
}

fn perms(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = mat(&a, 0)?;
    let n = v.numel();
    if n > 11 {
        return Err(Error::msg(format!("perms: {n} elements give {n}! rows; at most 11 elements")));
    }
    if n == 0 {
        return Ok(vec![num(Matrix::zeros(1, 0))]);
    }
    // index orderings in lexicographic order, then reversed: MATLAB's order
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut p: Vec<usize> = (0..n).collect();
    loop {
        rows.push(p.clone());
        // next permutation
        let Some(i) = (0..n - 1).rev().find(|&i| p[i] < p[i + 1]) else { break };
        let j = (i + 1..n).rev().find(|&j| p[j] > p[i]).unwrap_or(i + 1);
        p.swap(i, j);
        p[i + 1..].reverse();
    }
    rows.reverse();
    let r = rows.len();
    let mut out = Matrix::zeros(r, n);
    for (i, row) in rows.iter().enumerate() {
        for (c, &k) in row.iter().enumerate() {
            out.set(i, c, v.data[k]);
        }
    }
    Ok(vec![num(out)])
}

// ---------------------------------------------------------------- missing data

/// True at the missing entries of a value, with its shape.
fn missing_mask(v: &Value) -> Result<Matrix> {
    match v {
        Value::Char(s) => Ok(Matrix::row_vec(s.chars().map(|c| f64::from(c == ' ')).collect())),
        Value::Cell(c) => {
            let d = c.data.iter().map(|e| e.text().map(|t| f64::from(t.is_empty())).ok_or_else(|| Error::msg("ismissing: a cell array must hold text"))).collect::<Result<Vec<f64>>>()?;
            Ok(Matrix::new(c.rows, c.cols, d))
        }
        Value::Bool(m) => Ok(m.map(|_| 0.0)),
        Value::Str(s) => Ok(Matrix::scalar(f64::from(crate::strings::is_missing(s)))),
        Value::Strs(a) => Ok(Matrix::new(a.rows, a.cols, a.data.iter().map(|s| f64::from(crate::strings::is_missing(s))).collect())),
        _ => Ok(v.to_matrix()?.map(|x| f64::from(x.is_nan()))),
    }
}

fn ismissing(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![boolean(missing_mask(arg(&a, 0)?)?)])
}

fn rmmissing(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?;
    let mask = missing_mask(v)?;
    let along_cols = match a.get(1) {
        None => false,
        Some(d) => match d.as_scalar()? {
            1.0 => false,
            2.0 => true,
            _ => return Err(Error::msg("rmmissing: the dimension must be 1 or 2")),
        },
    };
    let (rows, cols) = (mask.rows, mask.cols);
    // which entries (vector) or rows/columns (matrix) to keep
    let vector = rows == 1 || cols == 1;
    let drop: Vec<bool> = if vector {
        mask.data.iter().map(|&x| x != 0.0).collect()
    } else if along_cols {
        (0..cols).map(|c| (0..rows).any(|r| mask.get(r, c) != 0.0)).collect()
    } else {
        (0..rows).map(|r| (0..cols).any(|c| mask.get(r, c) != 0.0)).collect()
    };
    let keep: Vec<usize> = (0..drop.len()).filter(|&i| !drop[i]).collect();
    let pick = |n: usize, k: &[usize]| -> Vec<usize> {
        // linear indices of the kept rows / columns
        if vector {
            k.to_vec()
        } else if along_cols {
            k.iter().flat_map(|&c| (0..n).map(move |r| r + n * c)).collect()
        } else {
            (0..cols).flat_map(|c| k.iter().map(move |&r| r + rows * c)).collect()
        }
    };
    let idx = pick(rows, &keep);
    let shape = |len: usize| -> (usize, usize) {
        if vector {
            if rows == 1 { (1, len) } else { (len, 1) }
        } else if along_cols {
            (rows, keep.len())
        } else {
            (keep.len(), cols)
        }
    };
    let (r, c) = shape(idx.len());
    let out = match v {
        Value::Cell(cell) => Value::Cell(Rc::new(CellArray::new(r, c, idx.iter().map(|&i| cell.data[i].clone()).collect()))),
        Value::Char(s) => {
            let ch: Vec<char> = s.chars().collect();
            Value::Char(idx.iter().map(|&i| ch[i]).collect())
        }
        Value::Bool(m) => boolean(Matrix::new(r, c, idx.iter().map(|&i| m.data[i]).collect())),
        _ => {
            let m = v.to_matrix()?;
            num(Matrix::new(r, c, idx.iter().map(|&i| m.data[i]).collect()))
        }
    };
    let mut res = vec![out];
    if nargout > 1 {
        let tf = Matrix::new(if along_cols && !vector { 1 } else { rows }, if vector || along_cols { cols } else { 1 }, drop.iter().map(|&d| f64::from(d)).collect());
        res.push(boolean(tf));
    }
    Ok(res)
}

fn fillmissing(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let method = arg(&a, 1)?.text().ok_or_else(|| Error::msg("fillmissing: give a method, e.g. fillmissing(A, \"linear\")"))?.to_ascii_lowercase();
    let (constant, dim_pos) = if method == "constant" { (Some(mat(&a, 2)?), 3) } else { (None, 2) };
    let dim = dim_at(&a, dim_pos, &m)?;
    let len = m.dims().get(dim).copied().unwrap_or(1);
    let mut line_no = 0;
    let filled = match method.as_str() {
        "constant" => {
            let c = constant.unwrap_or_else(Matrix::empty);
            if c.is_empty() {
                return Err(Error::msg("fillmissing: give the value, fillmissing(A, \"constant\", v)"));
            }
            map_lines(&m, dim, len, |v| {
                // one value, or one per line
                let fill = c.data[line_no.min(c.numel() - 1)];
                line_no += usize::from(c.numel() > 1);
                v.iter().map(|&x| if x.is_nan() { fill } else { x }).collect()
            })
        }
        "previous" | "next" | "nearest" | "linear" => map_lines(&m, dim, len, |v| fill_line(v, &method)),
        o => return Err(Error::msg(format!("fillmissing: unknown method \"{o}\" (use \"constant\", \"previous\", \"next\", \"nearest\" or \"linear\")"))),
    };
    let tf = m.zip(&filled, "fillmissing", |x, y| f64::from(x.is_nan() && !y.is_nan()))?;
    let mut out = vec![num(filled)];
    if nargout > 1 {
        out.push(boolean(tf));
    }
    Ok(out)
}

pub(crate) fn fill_line(v: &[f64], method: &str) -> Vec<f64> {
    fill_line_at(v, method, None)
}

/// fill_line with the values at sample points t (the indices without them).
pub(crate) fn fill_line_at(v: &[f64], method: &str, t: Option<&[f64]>) -> Vec<f64> {
    let at = |i: usize| t.map_or(i as f64, |t| t[i]);
    let known: Vec<usize> = (0..v.len()).filter(|&i| !v[i].is_nan()).collect();
    if known.is_empty() {
        return v.to_vec();
    }
    (0..v.len())
        .map(|i| {
            if !v[i].is_nan() {
                return v[i];
            }
            // the known neighbours on each side
            let after = known.partition_point(|&k| k < i);
            let prev = after.checked_sub(1).map(|j| known[j]);
            let next = known.get(after).copied();
            match method {
                "previous" => prev.map_or(f64::NAN, |p| v[p]),
                "next" => next.map_or(f64::NAN, |n| v[n]),
                "nearest" => match (prev, next) {
                    (Some(p), Some(n)) => v[if at(i) - at(p) < at(n) - at(i) { p } else { n }],
                    (Some(p), None) => v[p],
                    (None, Some(n)) => v[n],
                    (None, None) => f64::NAN,
                },
                _ => {
                    // linear, and beyond the ends along the nearest two known points
                    let (p, n) = match (prev, next) {
                        (Some(p), Some(n)) => (p, n),
                        _ if known.len() < 2 => return v[known[0]],
                        (Some(_), None) => (known[known.len() - 2], known[known.len() - 1]),
                        _ => (known[0], known[1]),
                    };
                    v[p] + (v[n] - v[p]) * (at(i) - at(p)) / (at(n) - at(p))
                }
            }
        })
        .collect()
}

// ---------------------------------------------------------------- extremes and trends

fn local_ext(a: &[Value], max: bool) -> Result<Vec<Value>> {
    let m = mat(a, 0)?;
    let dim = dim_at(a, 1, &m)?;
    let len = m.dims().get(dim).copied().unwrap_or(1);
    Ok(vec![boolean(map_lines(&m, dim, len, |v| {
        let v: Vec<f64> = if max { v.to_vec() } else { v.iter().map(|x| -x).collect() };
        let mut out = vec![0.0; v.len()];
        let mut i = 0;
        while i < v.len() {
            // a run of equal values: a top if both neighbours exist and are lower
            let mut j = i + 1;
            while j < v.len() && v[j] == v[i] {
                j += 1;
            }
            if i > 0 && j < v.len() && v[i - 1] < v[i] && v[j] < v[i] {
                out[i + (j - 1 - i) / 2] = 1.0;
            }
            i = j;
        }
        out
    }))])
}

fn detrend(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    let degree = match a.get(1) {
        None => 1,
        Some(v) => match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("constant") => 0,
            Some("linear") => 1,
            Some(o) => return Err(Error::msg(format!("detrend: unknown option \"{o}\" (use \"constant\", \"linear\" or a degree)"))),
            None => {
                let d = v.as_scalar()?;
                if d < 0.0 || d.fract() != 0.0 {
                    return Err(Error::msg("detrend: the degree must be a non-negative whole number"));
                }
                d as usize
            }
        },
    };
    // a row vector along its length, otherwise each column
    let dim = if m.rows == 1 { 1 } else { 0 };
    let len = m.dims()[dim];
    Ok(vec![num(map_lines(&m, dim, len, |v| remove_poly(v, degree)))])
}

/// `v` minus its least-squares polynomial of `degree`: Gram–Schmidt on the powers of t
/// scaled to [−1, 1], so the fit stays accurate for long signals.
fn remove_poly(v: &[f64], degree: usize) -> Vec<f64> {
    let n = v.len();
    let t: Vec<f64> = (0..n).map(|i| if n > 1 { 2.0 * i as f64 / (n - 1) as f64 - 1.0 } else { 0.0 }).collect();
    let mut basis: Vec<Vec<f64>> = Vec::new();
    let mut r = v.to_vec();
    for k in 0..=degree.min(n.saturating_sub(1)) {
        let mut q: Vec<f64> = t.iter().map(|x| x.powi(k as i32)).collect();
        for _ in 0..2 {
            for b in &basis {
                let c: f64 = q.iter().zip(b).map(|(x, y)| x * y).sum();
                q.iter_mut().zip(b).for_each(|(x, y)| *x -= c * y);
            }
        }
        let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm < 1e-12 {
            continue;
        }
        q.iter_mut().for_each(|x| *x /= norm);
        let c: f64 = r.iter().zip(&q).map(|(x, y)| x * y).sum();
        r.iter_mut().zip(&q).for_each(|(x, y)| *x -= c * y);
        basis.push(q);
    }
    r
}

// ---------------------------------------------------------------- random numbers

#[derive(Clone, Copy)]
enum Dist {
    Normal,
    Uniform,
    Exponential,
    Binomial,
    Poisson,
    Gamma,
    Beta,
    ChiSquare,
    StudentT,
    LogNormal,
}

pub(crate) fn uniform(it: &mut Interpreter) -> f64 {
    // the generator rand uses, so rng(seed) repeats these too
    let mut x = it.rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    it.rng_state = x;
    (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
}
pub(crate) fn std_normal(it: &mut Interpreter) -> f64 {
    let u1 = uniform(it).max(1e-300);
    let u2 = uniform(it);
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// The output size from the arguments after the parameters: none (the parameters' size),
/// one vector, one n (n × n) or several sizes.
pub(crate) fn size_args(a: &[Value]) -> Result<Option<Vec<usize>>> {
    let as_size = |x: f64| -> Result<usize> {
        if x < 0.0 || x.fract() != 0.0 || !x.is_finite() {
            return Err(Error::msg("sizes must be non-negative whole numbers"));
        }
        Ok(x as usize)
    };
    match a.len() {
        0 => Ok(None),
        1 => {
            let m = a[0].to_matrix()?;
            let d = m.data.iter().map(|&x| as_size(x)).collect::<Result<Vec<usize>>>()?;
            Ok(Some(if d.len() == 1 { vec![d[0], d[0]] } else { d }))
        }
        _ => Ok(Some(a.iter().map(|v| as_size(v.as_scalar()?)).collect::<Result<Vec<usize>>>()?)),
    }
}

fn random(it: &mut Interpreter, a: &[Value], nparams: usize, dist: Dist) -> Result<Vec<Value>> {
    let params: Vec<Matrix> = (0..nparams).map(|i| mat(a, i)).collect::<Result<_>>()?;
    let dims = match size_args(&a[nparams.min(a.len())..])? {
        Some(d) => d,
        None => params.iter().find(|p| p.numel() != 1).map_or(vec![1, 1], |p| p.dims()),
    };
    let n = crate::alloc::numel(&dims)?;
    for p in &params {
        if p.numel() != 1 && p.numel() != n {
            return Err(Error::msg("the parameters must be scalars or arrays of the output's size"));
        }
    }
    let at = |p: &Matrix, i: usize| if p.numel() == 1 { p.data[0] } else { p.data[i] };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let p0 = at(&params[0], i);
        let p1 = params.get(1).map_or(0.0, |p| at(p, i));
        out.push(match dist {
            Dist::Normal => {
                if p1 < 0.0 || p1.is_nan() { f64::NAN } else { p0 + p1 * std_normal(it) }
            }
            Dist::Uniform => {
                if p0 > p1 || p0.is_nan() || p1.is_nan() { f64::NAN } else { p0 + (p1 - p0) * uniform(it) }
            }
            Dist::Exponential => {
                if p0 <= 0.0 || p0.is_nan() { f64::NAN } else { -p0 * (1.0 - uniform(it)).ln() }
            }
            Dist::Binomial => binomial(it, p0, p1),
            Dist::Poisson => poisson(it, p0),
            Dist::Gamma => {
                if p0 <= 0.0 || p1 <= 0.0 || p0.is_nan() || p1.is_nan() { f64::NAN } else { p1 * gamma_unit(it, p0) }
            }
            Dist::Beta => {
                if p0 <= 0.0 || p1 <= 0.0 || p0.is_nan() || p1.is_nan() {
                    f64::NAN
                } else {
                    let x = gamma_unit(it, p0);
                    x / (x + gamma_unit(it, p1))
                }
            }
            Dist::ChiSquare => {
                if p0 <= 0.0 || p0.is_nan() { f64::NAN } else { 2.0 * gamma_unit(it, p0 / 2.0) }
            }
            Dist::StudentT => {
                if p0 <= 0.0 || p0.is_nan() {
                    f64::NAN
                } else {
                    std_normal(it) / (2.0 * gamma_unit(it, p0 / 2.0) / p0).sqrt()
                }
            }
            Dist::LogNormal => {
                if p1 < 0.0 || p1.is_nan() { f64::NAN } else { (p0 + p1 * std_normal(it)).exp() }
            }
        });
    }
    Ok(vec![num(Matrix::nd(&dims, out))])
}

/// A gamma random number with shape `a` and scale 1: Marsaglia and Tsang's method, with
/// `gamma(a + 1) · u^(1/a)` for a shape below 1.
pub(crate) fn gamma_unit(it: &mut Interpreter, a: f64) -> f64 {
    if a < 1.0 {
        let u = uniform(it).max(1e-300);
        return gamma_unit(it, a + 1.0) * u.powf(1.0 / a);
    }
    let d = a - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let (mut x, mut v);
        loop {
            x = std_normal(it);
            v = 1.0 + c * x;
            if v > 0.0 {
                break;
            }
        }
        v = v * v * v;
        let u = uniform(it);
        if u < 1.0 - 0.0331 * x.powi(4) || u.max(1e-300).ln() < 0.5 * x * x + d * (1.0 - v + v.ln()) {
            return d * v;
        }
    }
}

/// Successes in n trials: geometric waiting times between successes (n·p steps on average).
pub(crate) fn binomial(it: &mut Interpreter, n: f64, p: f64) -> f64 {
    if n < 0.0 || n.fract() != 0.0 || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if p > 0.5 {
        return n - binomial(it, n, 1.0 - p);
    }
    if p == 0.0 || n == 0.0 {
        return 0.0;
    }
    let lq = (1.0 - p).ln();
    let (mut k, mut x) = (0.0, 0.0);
    loop {
        x += ((1.0 - uniform(it)).ln() / lq).floor() + 1.0;
        if x > n {
            return k;
        }
        k += 1.0;
    }
}

/// Knuth's product method for small means, Hörmann's PTRS rejection for large ones.
pub(crate) fn poisson(it: &mut Interpreter, lam: f64) -> f64 {
    if lam.is_nan() || lam < 0.0 || lam.is_infinite() {
        return f64::NAN;
    }
    if lam < 30.0 {
        let l = (-lam).exp();
        let (mut k, mut p) = (0.0, 1.0);
        loop {
            p *= uniform(it);
            if p <= l {
                return k;
            }
            k += 1.0;
        }
    }
    let slam = lam.sqrt();
    let loglam = lam.ln();
    let b = 0.931 + 2.53 * slam;
    let a = -0.059 + 0.02483 * b;
    let inv_alpha = 1.1239 + 1.1328 / (b - 3.4);
    let vr = 0.9277 - 3.6224 / (b - 2.0);
    loop {
        let u = uniform(it) - 0.5;
        let v = uniform(it);
        let us = 0.5 - u.abs();
        let k = ((2.0 * a / us + b) * u + lam + 0.43).floor();
        if us >= 0.07 && v <= vr {
            return k;
        }
        if k < 0.0 || (us < 0.013 && v > us) {
            continue;
        }
        if v.ln() + inv_alpha.ln() - (a / (us * us) + b).ln() <= -lam + k * loglam - crate::stats::special::gammaln(k + 1.0) {
            return k;
        }
    }
}

fn randsample(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let pop = mat(&a, 0)?;
    // a scalar n means 1:n
    let (n, from): (usize, Option<Matrix>) = if pop.numel() == 1 {
        let n = pop.data[0];
        if n < 0.0 || n.fract() != 0.0 {
            return Err(Error::msg("randsample: n must be a non-negative whole number"));
        }
        (n as usize, None)
    } else {
        (pop.numel(), Some(pop))
    };
    let k = arg(&a, 1)?.as_scalar()?;
    if k < 0.0 || k.fract() != 0.0 {
        return Err(Error::msg("randsample: k must be a non-negative whole number"));
    }
    let k = k as usize;
    let replace = match a.get(2) {
        None => false,
        Some(v) => v.as_scalar()? != 0.0,
    };
    let picks: Vec<usize> = if let Some(w) = a.get(3) {
        let w = w.to_matrix()?;
        if !replace {
            return Err(Error::msg("randsample: weights need sampling with replacement, randsample(n, k, true, w)"));
        }
        if w.numel() != n || w.data.iter().any(|&x| x < 0.0 || x.is_nan()) {
            return Err(Error::msg("randsample: the weights must be n non-negative numbers"));
        }
        let total: f64 = w.data.iter().sum();
        if total <= 0.0 {
            return Err(Error::msg("randsample: the weights must not all be 0"));
        }
        let cdf: Vec<f64> = w.data.iter().scan(0.0, |s, x| { *s += x / total; Some(*s) }).collect();
        (0..k).map(|_| {
            let u = uniform(it);
            cdf.partition_point(|&c| c <= u).min(n - 1)
        }).collect()
    } else if replace {
        if n == 0 && k > 0 {
            return Err(Error::msg("randsample: nothing to draw from"));
        }
        (0..k).map(|_| ((uniform(it) * n as f64) as usize).min(n - 1)).collect()
    } else {
        if k > n {
            return Err(Error::msg(format!("randsample: cannot draw {k} distinct values from {n} without replacement")));
        }
        // a partial Fisher–Yates shuffle
        let mut idx: Vec<usize> = (0..n).collect();
        for i in 0..k {
            let j = i + ((uniform(it) * (n - i) as f64) as usize).min(n - i - 1);
            idx.swap(i, j);
        }
        idx.truncate(k);
        idx
    };
    Ok(vec![num(match from {
        None => Matrix::col_vec(picks.iter().map(|&i| (i + 1) as f64).collect()),
        Some(p) => {
            let d: Vec<f64> = picks.iter().map(|&i| p.data[i]).collect();
            if p.rows == 1 { Matrix::row_vec(d) } else { Matrix::col_vec(d) }
        }
    })])
}

// ---------------------------------------------------------------- binning, distances, pages

fn discretize(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let edges = mat(&a, 1)?;
    if edges.numel() < 2 {
        return Err(Error::msg("discretize: give at least two bin edges (a number of bins is not supported; use linspace)"));
    }
    let e = &edges.data;
    if e.iter().any(|x| x.is_nan()) || e.windows(2).any(|w| w[0] >= w[1]) {
        return Err(Error::msg("discretize: the edges must be increasing"));
    }
    let values = a.get(2).map(|v| v.to_matrix()).transpose()?;
    if let Some(v) = &values {
        if v.numel() != e.len() - 1 {
            return Err(Error::msg(format!("discretize: give one value per bin ({})", e.len() - 1)));
        }
    }
    let last = e.len() - 1;
    Ok(vec![num(x.map(|xi| {
        if xi.is_nan() || xi < e[0] || xi > e[last] {
            return f64::NAN;
        }
        let k = e.partition_point(|&b| b <= xi).clamp(1, last) - 1;
        values.as_ref().map_or((k + 1) as f64, |v| v.data[k])
    }))])
}

/// The distance of two rows under a metric.
fn metric_of(a: &[Value], at: usize) -> Result<impl Fn(&[f64], &[f64]) -> f64> {
    let name = match a.get(at) {
        None => "euclidean".to_string(),
        Some(v) => v.text().ok_or_else(|| Error::msg("the metric must be text, e.g. \"cityblock\""))?.to_ascii_lowercase(),
    };
    let p = match a.get(at + 1) {
        Some(v) => v.as_scalar()?,
        None => 2.0,
    };
    let kind = match name.as_str() {
        "euclidean" => 0,
        "squaredeuclidean" => 1,
        "cityblock" => 2,
        "chebychev" | "chebyshev" => 3,
        "minkowski" => 4,
        "cosine" => 5,
        o => return Err(Error::msg(format!("unknown metric \"{o}\" (use \"euclidean\", \"squaredeuclidean\", \"cityblock\", \"chebychev\", \"minkowski\" or \"cosine\")"))),
    };
    Ok(move |x: &[f64], y: &[f64]| {
        let d = x.iter().zip(y).map(|(a, b)| a - b);
        match kind {
            0 => d.map(|t| t * t).sum::<f64>().sqrt(),
            1 => d.map(|t| t * t).sum(),
            2 => d.map(f64::abs).sum(),
            3 => d.fold(0.0_f64, |m, t| m.max(t.abs())),
            4 => d.map(|t| t.abs().powf(p)).sum::<f64>().powf(1.0 / p),
            _ => {
                let dot: f64 = x.iter().zip(y).map(|(a, b)| a * b).sum();
                let nx = x.iter().map(|a| a * a).sum::<f64>().sqrt();
                let ny = y.iter().map(|a| a * a).sum::<f64>().sqrt();
                1.0 - dot / (nx * ny)
            }
        }
    })
}

pub(crate) fn rows_of(m: &Matrix) -> Vec<Vec<f64>> {
    (0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c)).collect()).collect()
}

fn pdist(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let f = metric_of(&a, 1)?;
    let rows = rows_of(&x);
    let mut out = Vec::with_capacity(rows.len() * rows.len().saturating_sub(1) / 2);
    for i in 0..rows.len() {
        for j in i + 1..rows.len() {
            out.push(f(&rows[i], &rows[j]));
        }
    }
    Ok(vec![num(Matrix::row_vec(out))])
}

fn pdist2(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (x, y) = (mat(&a, 0)?, mat(&a, 1)?);
    if x.cols != y.cols {
        return Err(Error::msg(format!("pdist2: X and Y must have the same number of columns ({} and {})", x.cols, y.cols)));
    }
    let f = metric_of(&a, 2)?;
    let (rx, ry) = (rows_of(&x), rows_of(&y));
    let mut out = Matrix::zeros(rx.len(), ry.len());
    for (i, p) in rx.iter().enumerate() {
        for (j, q) in ry.iter().enumerate() {
            out.set(i, j, f(p, q));
        }
    }
    Ok(vec![num(out)])
}

fn squareform(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let to_matrix = match a.get(1).and_then(|v| v.text()).map(str::to_ascii_lowercase).as_deref() {
        Some("tomatrix") => true,
        Some("tovector") => false,
        Some(o) => return Err(Error::msg(format!("squareform: unknown option \"{o}\" (use \"tomatrix\" or \"tovector\")"))),
        None => x.rows == 1 || x.cols == 1 || x.is_empty(),
    };
    if to_matrix {
        // numel = m(m − 1)/2
        let len = x.numel();
        let m = ((1.0 + (1.0 + 8.0 * len as f64).sqrt()) / 2.0).round() as usize;
        if m * (m - 1) / 2 != len {
            return Err(Error::msg(format!("squareform: {len} distances do not fill a square matrix (need m(m-1)/2)")));
        }
        let mut out = Matrix::zeros(m, m);
        let mut k = 0;
        for i in 0..m {
            for j in i + 1..m {
                out.set(i, j, x.data[k]);
                out.set(j, i, x.data[k]);
                k += 1;
            }
        }
        Ok(vec![num(out)])
    } else {
        if x.rows != x.cols {
            return Err(Error::msg("squareform: the matrix must be square"));
        }
        let mut out = Vec::new();
        for i in 0..x.rows {
            for j in i + 1..x.rows {
                out.push(x.get(j, i));
            }
        }
        Ok(vec![num(Matrix::row_vec(out))])
    }
}

fn pages(m: &Matrix) -> (usize, usize, usize, Vec<usize>) {
    let d = m.dims();
    (d[0], d.get(1).copied().unwrap_or(1), d.iter().skip(2).product(), d.iter().skip(2).copied().collect())
}

fn pagemtimes(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (x, y) = (mat(&a, 0)?, mat(&a, 1)?);
    let (r, k, _, dx) = pages(&x);
    let (k2, c, _, dy) = pages(&y);
    if k != k2 {
        return Err(Error::msg(format!("pagemtimes: the pages do not fit ({r}×{k} times {k2}×{c})")));
    }
    // the page dimensions broadcast as in element-wise operations
    let nd = dx.len().max(dy.len());
    let mut dims = vec![r, c];
    for i in 0..nd {
        let (p, q) = (dx.get(i).copied().unwrap_or(1), dy.get(i).copied().unwrap_or(1));
        if p != q && p != 1 && q != 1 {
            return Err(Error::msg(format!("pagemtimes: page dimension {} does not match ({p} and {q})", i + 3)));
        }
        dims.push(if p == 1 { q } else { p });
    }
    let n: usize = dims[2..].iter().product();
    let index = |d: &[usize], page: usize| -> usize {
        // the page of an operand that broadcasts to output page `page`
        let (mut rest, mut idx, mut stride) = (page, 0, 1);
        for (i, &od) in dims[2..].iter().enumerate() {
            let s = rest % od;
            rest /= od;
            let size = d.get(i).copied().unwrap_or(1);
            idx += if size == 1 { 0 } else { s } * stride;
            stride *= size;
        }
        idx
    };
    let mut out = Vec::with_capacity(r * c * n);
    for page in 0..n {
        let (px, py) = (index(&dx, page), index(&dy, page));
        let xp = Matrix::new(r, k, x.data[px * r * k..(px + 1) * r * k].to_vec());
        let yp = Matrix::new(k, c, y.data[py * k * c..(py + 1) * k * c].to_vec());
        out.extend(xp.matmul(&yp)?.data);
    }
    Ok(vec![num(Matrix::nd(&dims, out))])
}

fn pagetranspose(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let (r, c, n, rest) = pages(&x);
    let mut out = Vec::with_capacity(x.numel());
    for p in 0..n {
        out.extend(Matrix::new(r, c, x.data[p * r * c..(p + 1) * r * c].to_vec()).transpose().data);
    }
    let mut dims = vec![c, r];
    dims.extend(rest);
    Ok(vec![num(Matrix::nd(&dims, out))])
}

fn polyvalm(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let p = mat(&a, 0)?;
    let x = mat(&a, 1)?;
    if x.rows != x.cols {
        return Err(Error::msg("polyvalm: X must be a square matrix"));
    }
    let n = x.rows;
    let mut y = Matrix::zeros(n, n);
    for &c in &p.data {
        y = y.matmul(&x)?;
        for i in 0..n {
            y.set(i, i, y.get(i, i) + c);
        }
    }
    Ok(vec![num(y)])
}
