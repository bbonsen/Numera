//! Descriptive statistics, moving-window statistics, random integers and permutations,
//! and linear regression (`regress`, `fitlm`).
//!
//! As in MATLAB, a function works down the columns of a matrix (or along a vector) unless
//! a dimension is given; percentiles, `mode`, `skewness` and `kurtosis` skip NaN.

use super::dist::{f_upper, tcdf, tinv};
use super::{arg, mat, scal};
use crate::containers::StructArray;
use crate::data::{Column, Table};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::rc::Rc;

/// The default dimension: the first that is not 1.
fn default_dim(m: &Matrix) -> usize {
    if m.rows == 1 { 2 } else { 1 }
}

fn dim_arg(a: &[Value], i: usize, m: &Matrix) -> Result<usize> {
    match a.get(i) {
        None => Ok(default_dim(m)),
        Some(v) if v.to_matrix().is_ok_and(|m| m.is_empty()) => Ok(default_dim(m)),
        Some(_) => match scal(a, i)? {
            1.0 => Ok(1),
            2.0 => Ok(2),
            d if d >= 3.0 && d.fract() == 0.0 => Ok(3),
            d => Err(Error::msg(format!("the dimension must be a positive whole number, got {}", fmt_num(d)))),
        },
    }
}

/// Apply `f` to each vector along `dim` (1: columns, 2: rows, 3: each element alone);
/// `f` gives `k` values, which take that dimension's place.
fn along(m: &Matrix, dim: usize, k: usize, f: impl Fn(&[f64]) -> Vec<f64>) -> Matrix {
    match dim {
        1 => {
            let mut out = Matrix::zeros(k, m.cols);
            for c in 0..m.cols {
                let v = f(&m.data[c * m.rows..(c + 1) * m.rows]);
                for (r, x) in v.into_iter().enumerate().take(k) {
                    out.set(r, c, x);
                }
            }
            out
        }
        2 => {
            let mut out = Matrix::zeros(m.rows, k);
            for r in 0..m.rows {
                let row: Vec<f64> = (0..m.cols).map(|c| m.get(r, c)).collect();
                for (c, x) in f(&row).into_iter().enumerate().take(k) {
                    out.set(r, c, x);
                }
            }
            out
        }
        _ => m.map(|x| f(&[x]).first().copied().unwrap_or(f64::NAN)),
    }
}

fn finite_sorted(v: &[f64]) -> Vec<f64> {
    let mut s: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
    s.sort_by(|a, b| a.total_cmp(b));
    s
}

/// MATLAB's percentile: the sorted values sit at 100(i − 0.5)/n, linear in between,
/// clamped to the smallest and largest value outside.
fn percentile(s: &[f64], p: f64) -> f64 {
    let n = s.len();
    if n == 0 || p.is_nan() {
        return f64::NAN;
    }
    let pos = p / 100.0 * n as f64 + 0.5; // 1-based position
    if pos <= 1.0 {
        return s[0];
    }
    if pos >= n as f64 {
        return s[n - 1];
    }
    let i = pos.floor() as usize;
    let t = pos - i as f64;
    s[i - 1] + t * (s[i] - s[i - 1])
}

fn moments(v: &[f64]) -> (f64, f64, f64, f64, f64) {
    let x: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
    let n = x.len() as f64;
    let mu = x.iter().sum::<f64>() / n;
    let m = |p: i32| x.iter().map(|v| (v - mu).powi(p)).sum::<f64>() / n;
    (n, mu, m(2), m(3), m(4))
}

fn flag_arg(a: &[Value], i: usize) -> Result<f64> {
    match a.get(i) {
        None => Ok(f64::NAN),
        Some(v) if v.to_matrix().is_ok_and(|m| m.is_empty()) => Ok(f64::NAN),
        Some(_) => {
            let f = scal(a, i)?;
            if f != 0.0 && f != 1.0 {
                return Err(Error::msg("the flag must be 0 or 1"));
            }
            Ok(f)
        }
    }
}

fn next_f64(it: &mut Interpreter) -> f64 {
    // the same generator as rand, so rng(seed) repeats both
    let mut x = it.rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    it.rng_state = x;
    (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
}

/// Covariance matrix of the columns of `x` (weights: 0 → n−1, 1 → n).
fn cov_matrix(x: &Matrix, w: f64) -> Matrix {
    let (n, p) = (x.rows, x.cols);
    let means: Vec<f64> = (0..p).map(|c| (0..n).map(|r| x.get(r, c)).sum::<f64>() / n as f64).collect();
    let d = if w == 1.0 { n as f64 } else { (n as f64 - 1.0).max(1.0) };
    let mut out = Matrix::zeros(p, p);
    for i in 0..p {
        for j in i..p {
            let s: f64 = (0..n).map(|r| (x.get(r, i) - means[i]) * (x.get(r, j) - means[j])).sum::<f64>() / d;
            out.set(i, j, s);
            out.set(j, i, s);
        }
    }
    out
}

/// The data of cov/corrcoef: one matrix (columns are variables), or two of the same
/// number of elements as two variables.
fn variables(a: &[Value], name: &str) -> Result<(Matrix, Vec<Value>)> {
    let x = mat(a, 0)?;
    let rest: Vec<Value> = a[1..].to_vec();
    let col = |m: &Matrix| if m.rows == 1 { m.transpose() } else { m.clone() };
    if let Some(Value::Num(y) | Value::Bool(y)) = a.get(1) {
        // cov(x, 1) is a weight; cov(x, y) two variables
        if !(y.is_scalar() && !x.is_scalar()) {
            if y.numel() != x.numel() {
                return Err(Error::msg(format!("{name}(x, y): x and y need the same number of elements ({} and {})", x.numel(), y.numel())));
            }
            let mut m = Matrix::zeros(x.numel(), 2);
            for k in 0..x.numel() {
                m.set(k, 0, x.data[k]);
                m.set(k, 1, y.data[k]);
            }
            return Ok((m, rest[1..].to_vec()));
        }
    }
    Ok((col(&x), rest))
}

/// Least squares fit y ≈ X b with its statistics.
struct Fit {
    b: Vec<f64>,
    se: Vec<f64>,
    resid: Vec<f64>,
    fitted: Vec<f64>,
    h: Vec<f64>,
    sse: f64,
    sst: f64,
    n: usize,
    p: usize,
}

fn least_squares(x: &Matrix, y: &[f64]) -> Result<Fit> {
    let (n, p) = (x.rows, x.cols);
    if y.len() != n {
        return Err(Error::msg(format!("y has {} values but X has {n} rows", y.len())));
    }
    if n <= p {
        return Err(Error::msg(format!("{n} observations are too few to fit {p} coefficients")).hint("a fit needs more rows than columns"));
    }
    let b = x.solve(&Matrix::col_vec(y.to_vec()))?.data;
    let fitted: Vec<f64> = (0..n).map(|r| (0..p).map(|c| x.get(r, c) * b[c]).sum()).collect();
    let resid: Vec<f64> = y.iter().zip(&fitted).map(|(y, f)| y - f).collect();
    let sse: f64 = resid.iter().map(|r| r * r).sum();
    let ybar = y.iter().sum::<f64>() / n as f64;
    let sst: f64 = y.iter().map(|v| (v - ybar).powi(2)).sum();
    let xtx_inv = x.transpose().matmul(x)?.inv()?;
    let mse = sse / (n - p) as f64;
    let se = (0..p).map(|i| (mse * xtx_inv.get(i, i)).sqrt()).collect();
    // leverages: diag(X (X'X)^-1 X')
    let h = (0..n)
        .map(|r| {
            let mut s = 0.0;
            for i in 0..p {
                for j in 0..p {
                    s += x.get(r, i) * xtx_inv.get(i, j) * x.get(r, j);
                }
            }
            s
        })
        .collect();
    Ok(Fit { b, se, resid, fitted, h, sse, sst, n, p })
}

fn with_intercept(x: &Matrix) -> Matrix {
    let mut m = Matrix::zeros(x.rows, x.cols + 1);
    for r in 0..x.rows {
        m.set(r, 0, 1.0);
        for c in 0..x.cols {
            m.set(r, c + 1, x.get(r, c));
        }
    }
    m
}

fn moving(name: &'static str, a: &[Value]) -> Result<Matrix> {
    let m = mat(a, 0)?;
    let w = mat(a, 1).map_err(|_| Error::msg(format!("{name}(A, k) needs the window length k")))?;
    let (before, after) = match w.data.as_slice() {
        [k] if *k > 0.0 => {
            let k = *k;
            if k.fract() == 0.0 {
                let k = k as usize;
                if k % 2 == 1 { (k / 2, k / 2) } else { (k / 2, k / 2 - 1) }
            } else {
                // a fractional window reaches k/2 to either side
                ((k / 2.0).floor() as usize, (k / 2.0).floor() as usize)
            }
        }
        [b, f] if *b >= 0.0 && *f >= 0.0 && b.fract() == 0.0 && f.fract() == 0.0 => (*b as usize, *f as usize),
        _ => return Err(Error::msg("the window must be a positive length k or [before after]")),
    };
    let mut dim = None;
    let mut endpoints = "shrink".to_string();
    let mut fill = f64::NAN;
    let mut omitnan = false;
    let mut i = 2;
    while i < a.len() {
        match &a[i] {
            Value::Str(s) | Value::Char(s) => match s.to_lowercase().as_str() {
                "omitnan" | "omitmissing" => omitnan = true,
                "includenan" | "includemissing" => omitnan = false,
                "endpoints" => {
                    i += 1;
                    match a.get(i) {
                        Some(Value::Str(e) | Value::Char(e)) => endpoints = e.to_lowercase(),
                        Some(v) => {
                            fill = v.as_scalar()?;
                            endpoints = "fill".into();
                        }
                        None => return Err(Error::msg("\"Endpoints\" needs a value: \"shrink\", \"discard\", \"fill\" or a number")),
                    }
                }
                other => return Err(Error::msg(format!("unknown option \"{other}\"")).hint("options: a dimension, \"Endpoints\", \"omitnan\"")),
            },
            v => {
                let d = v.as_scalar()?;
                if d != 1.0 && d != 2.0 {
                    return Err(Error::msg("the dimension must be 1 or 2"));
                }
                dim = Some(d as usize);
            }
        }
        i += 1;
    }
    if !matches!(endpoints.as_str(), "shrink" | "discard" | "fill") {
        return Err(Error::msg(format!("unknown endpoints \"{endpoints}\"")).hint("use \"shrink\", \"discard\", \"fill\" or a number"));
    }
    let dim = dim.unwrap_or_else(|| default_dim(&m));
    let stat = move |v: &[f64]| -> f64 {
        let v: Vec<f64> = if omitnan { v.iter().copied().filter(|x| !x.is_nan()).collect() } else { v.to_vec() };
        let n = v.len() as f64;
        if v.is_empty() {
            return f64::NAN;
        }
        match name {
            "movsum" => v.iter().sum(),
            "movmean" => v.iter().sum::<f64>() / n,
            "movmax" => v.iter().copied().fold(f64::NEG_INFINITY, |a, b| if b > a || b.is_nan() { b } else { a }),
            "movmin" => v.iter().copied().fold(f64::INFINITY, |a, b| if b < a || b.is_nan() { b } else { a }),
            "movmedian" => {
                if v.iter().any(|x| x.is_nan()) {
                    return f64::NAN;
                }
                let mut s = v.clone();
                s.sort_by(|a, b| a.total_cmp(b));
                let k = s.len();
                if k % 2 == 1 { s[k / 2] } else { (s[k / 2 - 1] + s[k / 2]) / 2.0 }
            }
            _ => {
                // movvar, movstd: sample (n−1)
                let mu = v.iter().sum::<f64>() / n;
                let var = if n > 1.0 { v.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / (n - 1.0) } else { 0.0 };
                if name == "movstd" { var.sqrt() } else { var }
            }
        }
    };
    let run = |v: &[f64]| -> Vec<f64> {
        let n = v.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let lo = i as isize - before as isize;
            let hi = i + after;
            if (lo < 0 || hi >= n) && endpoints != "shrink" {
                if endpoints == "fill" {
                    out.push(fill);
                }
                continue;
            }
            out.push(stat(&v[lo.max(0) as usize..=hi.min(n - 1)]));
        }
        out
    };
    let len = if dim == 1 { m.rows } else { m.cols };
    let k = if endpoints == "discard" { (len + 1).saturating_sub(before + after + 1) } else { len };
    Ok(along(&m, dim, k, run))
}

fn cumulative(a: &[Value], is_max: bool) -> Result<Matrix> {
    let m = mat(a, 0)?;
    let mut dim = default_dim(&m);
    let mut reverse = false;
    for v in &a[1..] {
        match v.text().map(str::to_lowercase).as_deref() {
            Some("reverse") => reverse = true,
            Some("forward") => reverse = false,
            Some("omitnan") | Some("includenan") => {}
            Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("use a dimension, \"forward\" or \"reverse\"")),
            None => dim = dim_arg(std::slice::from_ref(v), 0, &m)?,
        }
    }
    let len = if dim == 1 { m.rows } else { m.cols };
    Ok(along(&m, dim, len, |v| {
        let mut out = vec![0.0; v.len()];
        let mut best = f64::NAN;
        let order: Vec<usize> = if reverse { (0..v.len()).rev().collect() } else { (0..v.len()).collect() };
        for i in order {
            let x = v[i];
            // NaN is skipped, as MATLAB's default "omitnan"
            if (best.is_nan() || (is_max && x > best) || (!is_max && x < best)) && (!x.is_nan() || best.is_nan()) {
                best = x;
            }
            out[i] = best;
        }
        out
    }))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "randi",
        "randi(imax) — a random whole number from 1 to imax; randi(imax, n) / randi(imax, r, c) — a matrix of them;\n  randi([imin imax], …) — from imin to imax. Repeatable with rng(seed)",
        |it, a, _| {
            let lim = mat(&a, 0)?;
            let (lo, hi) = match lim.data.as_slice() {
                [h] => (1.0, *h),
                [l, h] => (*l, *h),
                _ => return Err(Error::msg("the limit must be imax or [imin imax]")),
            };
            if lo.fract() != 0.0 || hi.fract() != 0.0 || hi < lo {
                return Err(Error::msg("the limits must be whole numbers with imin ≤ imax"));
            }
            let (r, c) = crate::builtins::dims(&a[1..])?;
            let span = hi - lo + 1.0;
            let d = (0..r * c).map(|_| lo + (next_f64(it) * span).floor().min(span - 1.0)).collect();
            Ok(vec![Value::Num(Matrix::new(r, c, d))])
        },
    );
    it.register("randperm", "randperm(n) — a random permutation of 1:n; randperm(n, k) — k distinct random numbers from 1:n", |it, a, _| {
        let n = scal(&a, 0)?;
        if n < 0.0 || n.fract() != 0.0 {
            return Err(Error::msg("n must be a whole number ≥ 0"));
        }
        let n = n as usize;
        let k = if a.len() > 1 { scal(&a, 1)? } else { n as f64 };
        if k < 0.0 || k.fract() != 0.0 || k as usize > n {
            return Err(Error::msg(format!("k must be a whole number from 0 to n ({n})")));
        }
        let k = k as usize;
        let mut p: Vec<f64> = (1..=n).map(|i| i as f64).collect();
        for i in 0..k {
            let j = i + ((next_f64(it) * (n - i) as f64) as usize).min(n - i - 1);
            p.swap(i, j);
        }
        p.truncate(k);
        Ok(vec![Value::Num(Matrix::new(1, k, p))])
    });
    it.register("mode", "mode(A) — the most frequent value (the smallest if several), per column; mode(A, dim); [m, f] = mode(A) also gives its count. NaN is skipped", |_, a, _| {
        let m = mat(&a, 0)?;
        let dim = dim_arg(&a, 1, &m)?;
        let f = |v: &[f64]| {
            let s = finite_sorted(v);
            if s.is_empty() {
                return vec![f64::NAN, 0.0];
            }
            let (mut best, mut bestn, mut i) = (s[0], 0usize, 0);
            while i < s.len() {
                let j = s[i..].iter().take_while(|&&x| x == s[i]).count();
                if j > bestn {
                    best = s[i];
                    bestn = j;
                }
                i += j;
            }
            vec![best, bestn as f64]
        };
        if m.is_empty() && a.len() == 1 {
            return Ok(vec![Value::scalar(f64::NAN), Value::scalar(0.0)]);
        }
        let mv = along(&m, dim, 1, |v| vec![f(v)[0]]);
        let fv = along(&m, dim, 1, |v| vec![f(v)[1]]);
        Ok(vec![Value::Num(mv), Value::Num(fv)])
    });
    for (name, scale, help) in [
        ("prctile", 1.0, "prctile(X, p) — the p-th percentiles (p from 0 to 100) of a vector, or of each column; prctile(X, p, dim). NaN is skipped"),
        ("quantile", 100.0, "quantile(X, p) — the quantiles (p from 0 to 1) of a vector, or of each column; quantile(X, p, dim). NaN is skipped"),
    ] {
        it.register(name, help, move |_, a, _| {
            let m = mat(&a, 0)?;
            let p = mat(&a, 1)?;
            if p.data.iter().any(|&x| !(0.0..=100.0 / scale).contains(&x)) {
                return Err(Error::msg(format!("{name}: p must be between 0 and {}", 100.0 / scale)));
            }
            let dim = dim_arg(&a, 2, &m)?;
            Ok(vec![Value::Num(along(&m, dim, p.numel(), |v| {
                let s = finite_sorted(v);
                p.data.iter().map(|&q| percentile(&s, q * scale)).collect()
            }))])
        });
    }
    it.register("iqr", "iqr(X) — the interquartile range prctile(X, 75) − prctile(X, 25), per column; iqr(X, dim)", |_, a, _| {
        let m = mat(&a, 0)?;
        let dim = dim_arg(&a, 1, &m)?;
        Ok(vec![Value::Num(along(&m, dim, 1, |v| {
            let s = finite_sorted(v);
            vec![percentile(&s, 75.0) - percentile(&s, 25.0)]
        }))])
    });
    it.register("skewness", "skewness(X) — sample skewness per column (biased); skewness(X, 0) corrects the bias; skewness(X, flag, dim). NaN is skipped", |_, a, _| {
        let m = mat(&a, 0)?;
        let flag = flag_arg(&a, 1)?;
        let dim = dim_arg(&a, 2, &m)?;
        Ok(vec![Value::Num(along(&m, dim, 1, |v| {
            let (n, _, m2, m3, _) = moments(v);
            let s = m3 / m2.powf(1.5);
            vec![if flag == 0.0 { if n < 3.0 { f64::NAN } else { s * (n * (n - 1.0)).sqrt() / (n - 2.0) } } else { s }]
        }))])
    });
    it.register("kurtosis", "kurtosis(X) — sample kurtosis per column (biased, 3 for a normal law); kurtosis(X, 0) corrects the bias; kurtosis(X, flag, dim)", |_, a, _| {
        let m = mat(&a, 0)?;
        let flag = flag_arg(&a, 1)?;
        let dim = dim_arg(&a, 2, &m)?;
        Ok(vec![Value::Num(along(&m, dim, 1, |v| {
            let (n, _, m2, _, m4) = moments(v);
            let k = m4 / (m2 * m2);
            vec![if flag == 0.0 { if n < 4.0 { f64::NAN } else { 3.0 + (n - 1.0) / ((n - 2.0) * (n - 3.0)) * ((n + 1.0) * k - 3.0 * (n - 1.0)) } } else { k }]
        }))])
    });
    it.register("zscore", "zscore(X) — standardized data (X − mean) ./ std per column; [Z, mu, sigma] = zscore(X); zscore(X, 1) uses std with n; zscore(X, flag, dim)", |_, a, _| {
        let m = mat(&a, 0)?;
        let flag = flag_arg(&a, 1)?;
        let w = if flag == 1.0 { 1.0 } else { 0.0 };
        let dim = dim_arg(&a, 2, &m)?;
        let stats = |v: &[f64]| {
            let n = v.len() as f64;
            let mu = v.iter().sum::<f64>() / n;
            let var = v.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / if w == 1.0 { n } else { (n - 1.0).max(1.0) };
            (mu, var.sqrt())
        };
        let len = if dim == 1 { m.rows } else { m.cols };
        let z = along(&m, dim, len, |v| {
            let (mu, s) = stats(v);
            let s = if s == 0.0 { 1.0 } else { s };
            v.iter().map(|x| (x - mu) / s).collect()
        });
        let mu = along(&m, dim, 1, |v| vec![stats(v).0]);
        let sd = along(&m, dim, 1, |v| vec![stats(v).1]);
        Ok(vec![Value::Num(z), Value::Num(mu), Value::Num(sd)])
    });
    for name in ["movmean", "movmedian", "movsum", "movmax", "movmin", "movstd", "movvar"] {
        let help = match name {
            "movmean" => "movmean(A, k) — moving average over windows of k points (centred; [kb kf] for kb before and kf after);\n  movmean(A, k, dim); options \"Endpoints\" (\"shrink\" default, \"discard\", \"fill\" or a number) and \"omitnan\"",
            "movmedian" => "movmedian(A, k) — moving median over windows of k points; options as movmean",
            "movsum" => "movsum(A, k) — moving sum over windows of k points; options as movmean",
            "movmax" => "movmax(A, k) — moving maximum over windows of k points; options as movmean",
            "movmin" => "movmin(A, k) — moving minimum over windows of k points; options as movmean",
            "movstd" => "movstd(A, k) — moving standard deviation (n−1) over windows of k points; options as movmean",
            _ => "movvar(A, k) — moving variance (n−1) over windows of k points; options as movmean",
        };
        it.register(name, help, move |_, a, _| Ok(vec![Value::Num(moving(name, &a)?)]));
    }
    it.register("cummax", "cummax(A) — running maximum of a vector, or down each column; cummax(A, dim); cummax(A, \"reverse\")", |_, a, _| Ok(vec![Value::Num(cumulative(&a, true)?)]));
    it.register("cummin", "cummin(A) — running minimum of a vector, or down each column; cummin(A, dim); cummin(A, \"reverse\")", |_, a, _| Ok(vec![Value::Num(cumulative(&a, false)?)]));
    it.register("cov", "cov(x) — variance of a vector; cov(X) — covariance matrix of the columns of X; cov(x, y) — 2×2 covariance matrix;\n  cov(…, 1) divides by n instead of n − 1", |_, a, _| {
        let (x, rest) = variables(&a, "cov")?;
        let w = match rest.first() {
            None => 0.0,
            Some(v) => {
                let w = v.as_scalar()?;
                if w != 0.0 && w != 1.0 {
                    return Err(Error::msg("the weight must be 0 (n − 1) or 1 (n)"));
                }
                w
            }
        };
        if rest.len() > 1 {
            return Err(Error::msg("cov takes at most 3 arguments"));
        }
        Ok(vec![Value::Num(cov_matrix(&x, w))])
    });
    it.register("corrcoef", "corrcoef(X) — correlation coefficients of the columns of X; corrcoef(x, y) — 2×2 matrix;\n  [R, P] = corrcoef(…) also gives p-values for the hypothesis of no correlation", |_, a, _| {
        let (x, rest) = variables(&a, "corrcoef")?;
        if !rest.is_empty() {
            return Err(Error::msg("corrcoef takes the data only").hint("write corrcoef(X) or corrcoef(x, y)"));
        }
        let c = cov_matrix(&x, 0.0);
        let p = c.rows;
        let mut r = Matrix::zeros(p, p);
        for i in 0..p {
            for j in 0..p {
                let v = c.get(i, j) / (c.get(i, i) * c.get(j, j)).sqrt();
                r.set(i, j, if i == j { if v.is_nan() { f64::NAN } else { 1.0 } } else { v.clamp(-1.0, 1.0) });
            }
        }
        let n = x.rows as f64;
        let pv = r.map(|v| {
            if v.abs() >= 1.0 {
                if n > 2.0 { 0.0 } else { 1.0 }
            } else {
                let t = v * ((n - 2.0) / (1.0 - v * v)).sqrt();
                2.0 * tcdf(-t.abs(), n - 2.0)
            }
        });
        let mut pv = pv;
        for i in 0..p {
            pv.set(i, i, 1.0);
        }
        Ok(vec![Value::Num(r), Value::Num(pv)])
    });
    it.register(
        "regress",
        "[b, bint, r, rint, stats] = regress(y, X) — least-squares linear regression y ≈ X*b (include a column of ones for an intercept);\n  bint: 95% confidence intervals of b, r: residuals, rint: their intervals, stats: [R² F p error-variance]. regress(y, X, alpha) for 100(1 − alpha)%",
        |_, a, _| {
            let y = mat(&a, 0)?;
            let x = mat(&a, 1)?;
            let alpha = if a.len() > 2 { scal(&a, 2)? } else { 0.05 };
            if !(0.0 < alpha && alpha < 1.0) {
                return Err(Error::msg("alpha must be between 0 and 1"));
            }
            if !y.is_vector() && !y.is_empty() {
                return Err(Error::msg("y must be a vector"));
            }
            let f = least_squares(&x, &y.data)?;
            let (n, p) = (f.n as f64, f.p as f64);
            let tq = tinv(1.0 - alpha / 2.0, n - p);
            let mut bint = Matrix::zeros(f.p, 2);
            for i in 0..f.p {
                bint.set(i, 0, f.b[i] - tq * f.se[i]);
                bint.set(i, 1, f.b[i] + tq * f.se[i]);
            }
            // residual intervals from the leave-one-out error variance
            let tq1 = tinv(1.0 - alpha / 2.0, n - p - 1.0);
            let mut rint = Matrix::zeros(f.n, 2);
            for i in 0..f.n {
                let s2 = (f.sse - f.resid[i].powi(2) / (1.0 - f.h[i])) / (n - p - 1.0);
                let half = tq1 * (s2 * (1.0 - f.h[i])).sqrt();
                rint.set(i, 0, f.resid[i] - half);
                rint.set(i, 1, f.resid[i] + half);
            }
            let r2 = 1.0 - f.sse / f.sst;
            let fstat = ((f.sst - f.sse) / (p - 1.0)) / (f.sse / (n - p));
            let pval = f_upper(fstat, p - 1.0, n - p);
            let stats = Matrix::row_vec(vec![r2, fstat, pval, f.sse / (n - p)]);
            Ok(vec![
                Value::Num(Matrix::col_vec(f.b)),
                Value::Num(bint),
                Value::Num(Matrix::col_vec(f.resid)),
                Value::Num(rint),
                Value::Num(stats),
            ])
        },
    );
    it.register(
        "fitlm",
        "mdl = fitlm(X, y) — linear regression with an intercept; mdl = fitlm(T) uses the last table variable as the response.\n  Gives a struct: Coefficients (a table of Estimate, SE, tStat, pValue), Rsquared, RMSE, DFE, Fstat, pValue, Fitted, Residuals.\n  Add \"Intercept\", false to fit without the intercept",
        |_, a, _| {
            let mut intercept = true;
            let mut data: Vec<Value> = Vec::new();
            let mut i = 0;
            while i < a.len() {
                if let Some(s) = a[i].text() {
                    if s.eq_ignore_ascii_case("intercept") {
                        intercept = arg(&a, i + 1)?.is_true();
                        i += 2;
                        continue;
                    }
                    return Err(Error::msg(format!("unknown option \"{s}\"")).hint("the only option is \"Intercept\", true/false"));
                }
                data.push(a[i].clone());
                i += 1;
            }
            let (x, y, mut names, yname) = match data.as_slice() {
                [Value::Table(t)] => {
                    let k = t.ncols();
                    if k < 2 {
                        return Err(Error::msg("the table needs predictor variables and a response (the last variable)"));
                    }
                    let mut x = Matrix::zeros(t.nrows(), k - 1);
                    for c in 0..k - 1 {
                        let v = t.numeric(&t.names[c])?;
                        for (r, &val) in v.iter().enumerate() {
                            x.set(r, c, val);
                        }
                    }
                    (x, t.numeric(&t.names[k - 1])?.to_vec(), t.names[..k - 1].to_vec(), t.names[k - 1].clone())
                }
                [xv, yv] => {
                    let x = xv.to_matrix()?;
                    let x = if x.rows == 1 && x.cols > 1 { x.transpose() } else { x };
                    let names = (1..=x.cols).map(|k| format!("x{k}")).collect();
                    (x, yv.to_matrix()?.data, names, "y".to_string())
                }
                _ => return Err(Error::msg("use fitlm(X, y) or fitlm(T)")),
            };
            let design = if intercept {
                names.insert(0, "(Intercept)".into());
                with_intercept(&x)
            } else {
                x
            };
            let f = least_squares(&design, &y)?;
            let (n, p) = (f.n as f64, f.p as f64);
            let dfe = n - p;
            let t: Vec<f64> = f.b.iter().zip(&f.se).map(|(b, s)| b / s).collect();
            let pv: Vec<f64> = t.iter().map(|t| 2.0 * tcdf(-t.abs(), dfe)).collect();
            let coef = Table::new(
                vec!["Name".into(), "Estimate".into(), "SE".into(), "tStat".into(), "pValue".into()],
                vec![Column::Str(names), Column::Num(f.b.clone()), Column::Num(f.se.clone()), Column::Num(t), Column::Num(pv)],
            )?;
            let sst = if intercept { f.sst } else { y.iter().map(|v| v * v).sum() };
            let r2 = 1.0 - f.sse / sst;
            let dfm = if intercept { p - 1.0 } else { p };
            let adj = 1.0 - (1.0 - r2) * (n - if intercept { 1.0 } else { 0.0 }) / dfe;
            let fstat = ((sst - f.sse) / dfm) / (f.sse / dfe);
            let rsq = StructArray::scalar(vec![("Ordinary".into(), Value::scalar(r2)), ("Adjusted".into(), Value::scalar(adj))]);
            let s = StructArray::scalar(vec![
                ("Formula".into(), Value::Str(format!("{yname} ~ {}", if intercept { "1 + " } else { "" }.to_string() + &coef_names(&coef, intercept)))),
                ("Coefficients".into(), Value::Table(Rc::new(coef))),
                ("NumObservations".into(), Value::scalar(n)),
                ("DFE".into(), Value::scalar(dfe)),
                ("RMSE".into(), Value::scalar((f.sse / dfe).sqrt())),
                ("Rsquared".into(), Value::Struct(Rc::new(rsq))),
                ("SSE".into(), Value::scalar(f.sse)),
                ("Fstat".into(), Value::scalar(fstat)),
                ("pValue".into(), Value::scalar(f_upper(fstat, dfm, dfe))),
                ("Fitted".into(), Value::Num(Matrix::col_vec(f.fitted))),
                ("Residuals".into(), Value::Num(Matrix::col_vec(f.resid))),
            ]);
            Ok(vec![Value::Struct(Rc::new(s))])
        },
    );
}

fn coef_names(t: &Table, intercept: bool) -> String {
    match &t.cols[0] {
        Column::Str(v) => v.iter().skip(intercept as usize).cloned().collect::<Vec<_>>().join(" + "),
        _ => String::new(),
    }
}
