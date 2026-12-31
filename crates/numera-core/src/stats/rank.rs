//! Rank tests: the Wilcoxon rank sum test `ranksum` and the Wilcoxon signed rank test
//! `signrank`, as MATLAB defines them.
//!
//! Small samples get the exact distribution of the statistic (counted over all
//! arrangements, ties included: the counting uses the tied ranks). Larger samples use
//! the normal approximation with the tie correction of the variance; `ranksum` also
//! applies MATLAB's continuity correction of 0.5, `signrank` does not.

use super::dist::normcdf;
use super::groups::{parse_tail, Tail};
use super::mat;
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub fn register(it: &mut Interpreter) {
    it.register(
        "ranksum",
        "[p, h, stats] = ranksum(x, y) — Wilcoxon rank sum test (Mann–Whitney U test) that x and y come from distributions with equal medians; the samples are independent and may differ in length.\n  p is the two-sided p-value, h = 1 rejects at the 5 % level, stats.ranksum is the rank sum of the smaller sample (x if equal), and stats.zval the normal statistic when it is used.\n  Options: \"Alpha\" (0.05; also a third positional argument), \"Tail\" (\"both\", \"right\": median of x greater, \"left\"), \"Method\" (\"exact\" or \"approximate\"; exact by default when the smaller sample has fewer than 10 values and both fewer than 20). NaN is left out.\n  Example: p = ranksum([1 2 3], [4 5 6]) gives 0.1.",
        |_, a, _| ranksum(&a),
    );
    it.register(
        "signrank",
        "[p, h, stats] = signrank(x) — Wilcoxon signed rank test that the median of x is 0; signrank(x, m) tests the median m; signrank(x, y) is the paired test on x − y.\n  Zero differences are left out. stats.signedrank is the sum of the ranks of the positive differences, stats.zval the normal statistic when it is used.\n  Options: \"Alpha\" (0.05; also a third positional argument), \"Tail\" (\"both\", \"right\", \"left\"), \"Method\" (\"exact\" or \"approximate\"; exact by default for 15 or fewer nonzero differences). NaN is left out.\n  Example: p = signrank([1 2 3 4 5]) gives 0.0625.",
        |_, a, _| signrank(&a),
    );
}

struct Opts {
    alpha: f64,
    tail: Tail,
    exact: Option<bool>,
}

fn options(rest: &[Value]) -> Result<Opts> {
    let mut o = Opts { alpha: 0.05, tail: Tail::Both, exact: None };
    let mut i = 0;
    if let Some(v) = rest.first().filter(|v| v.text().is_none()) {
        if !v.to_matrix().is_ok_and(|m| m.numel() == 0) {
            o.alpha = v.as_scalar()?;
        }
        i = 1;
    }
    while i < rest.len() {
        let name = rest[i].text().ok_or_else(|| Error::msg("expected an option name (\"Alpha\", \"Tail\" or \"Method\")"))?.to_ascii_lowercase();
        let v = rest.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
        match name.as_str() {
            "alpha" => o.alpha = v.as_scalar()?,
            "tail" => o.tail = parse_tail(v)?,
            "method" => {
                o.exact = Some(match v.text().map(str::to_ascii_lowercase).as_deref() {
                    Some("exact") => true,
                    Some("approximate") => false,
                    _ => return Err(Error::msg("Method must be \"exact\" or \"approximate\"")),
                })
            }
            _ => return Err(Error::msg(format!("unknown option \"{name}\"")).hint("the options are \"Alpha\", \"Tail\" and \"Method\"")),
        }
        i += 2;
    }
    if !(o.alpha > 0.0 && o.alpha < 1.0) {
        return Err(Error::msg("Alpha must be between 0 and 1"));
    }
    Ok(o)
}

/// Ranks of v (1-based, ties get the mean rank) and the tie sum Σ(t³ − t).
pub(super) fn tied_ranks(v: &[f64]) -> (Vec<f64>, f64) {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[a].total_cmp(&v[b]));
    let mut r = vec![0.0; v.len()];
    let mut ties = 0.0;
    let mut i = 0;
    while i < idx.len() {
        let mut j = i + 1;
        while j < idx.len() && v[idx[j]] == v[idx[i]] {
            j += 1;
        }
        let mean = (i + j + 1) as f64 / 2.0;
        for &k in &idx[i..j] {
            r[k] = mean;
        }
        let t = (j - i) as f64;
        ties += t * t * t - t;
        i = j;
    }
    (r, ties)
}

/// Lower and upper tail probabilities P(S ≤ s) and P(S ≥ s) of a discrete distribution
/// given as counts over doubled sums.
fn tails(counts: &[f64], s2: usize) -> (f64, f64) {
    let total: f64 = counts.iter().sum();
    let lo: f64 = counts[..=s2.min(counts.len() - 1)].iter().sum();
    let hi: f64 = counts.get(s2..).map_or(0.0, |c| c.iter().sum());
    (lo / total, hi / total)
}

fn p_of(tail: Tail, lo: f64, hi: f64) -> f64 {
    match tail {
        Tail::Both => (2.0 * lo.min(hi)).min(1.0),
        Tail::Right => hi,
        Tail::Left => lo,
    }
}

fn p_normal(tail: Tail, z: f64) -> f64 {
    match tail {
        Tail::Both => 2.0 * normcdf(-z.abs(), 0.0, 1.0),
        Tail::Right => normcdf(-z, 0.0, 1.0),
        Tail::Left => normcdf(z, 0.0, 1.0),
    }
}

fn flip(t: Tail) -> Tail {
    match t {
        Tail::Both => Tail::Both,
        Tail::Right => Tail::Left,
        Tail::Left => Tail::Right,
    }
}

fn data(v: Matrix) -> Vec<f64> {
    v.data.into_iter().filter(|x| !x.is_nan()).collect()
}

fn ranksum(a: &[Value]) -> Result<Vec<Value>> {
    let x = data(mat(a, 0)?);
    let y = data(mat(a, 1)?);
    let o = options(&a[2.min(a.len())..])?;
    let (nx, ny) = (x.len(), y.len());
    if nx == 0 || ny == 0 {
        return Err(Error::msg("ranksum needs at least one value in each sample"));
    }
    let n = nx + ny;
    let all: Vec<f64> = x.iter().chain(&y).copied().collect();
    let (r, ties) = tied_ranks(&all);
    let wx: f64 = r[..nx].iter().sum();
    // the statistic MATLAB reports is the rank sum of the smaller sample
    let x_small = nx <= ny;
    let (ns, w) = if x_small { (nx, wx) } else { (ny, r[nx..].iter().sum()) };
    let exact = o.exact.unwrap_or(ns < 10 && n < 20);
    let mut fields = vec![];
    let p = if exact {
        // counts[k][s]: ways to pick k of the values with doubled rank sum s
        let r2: Vec<usize> = r.iter().map(|v| (2.0 * v).round() as usize).collect();
        let max: usize = r2.iter().sum();
        let mut counts = vec![vec![0.0f64; max + 1]; nx + 1];
        counts[0][0] = 1.0;
        for &ri in &r2 {
            for k in (1..=nx).rev() {
                for s in (ri..=max).rev() {
                    let add = counts[k - 1][s - ri];
                    counts[k][s] += add;
                }
            }
        }
        let (lo, hi) = tails(&counts[nx], (2.0 * wx).round() as usize);
        p_of(o.tail, lo, hi)
    } else {
        let mean = ns as f64 * (n as f64 + 1.0) / 2.0;
        let var = (nx * ny) as f64 * ((n as f64 + 1.0) - ties / (n as f64 * (n as f64 - 1.0))) / 12.0;
        let wc = w - mean;
        let tail = if x_small { o.tail } else { flip(o.tail) };
        let z = match tail {
            Tail::Both => (wc - 0.5 * wc.signum() * (wc != 0.0) as i32 as f64) / var.sqrt(),
            Tail::Right => (wc - 0.5) / var.sqrt(),
            Tail::Left => (wc + 0.5) / var.sqrt(),
        };
        fields.push(("zval".to_string(), Value::scalar(z)));
        p_normal(tail, z)
    };
    fields.push(("ranksum".to_string(), Value::scalar(w)));
    Ok(vec![Value::scalar(p), Value::Bool(Matrix::scalar((p <= o.alpha) as i32 as f64)), struct_val(StructArray::scalar(fields))])
}

fn signrank(a: &[Value]) -> Result<Vec<Value>> {
    let x = mat(a, 0)?;
    let (d, rest): (Vec<f64>, &[Value]) = match a.get(1) {
        Some(v) if v.text().is_none() => {
            let y = v.to_matrix()?;
            let d = if y.numel() == 1 {
                x.data.iter().map(|v| v - y.data[0]).collect()
            } else if y.numel() == x.numel() {
                x.data.iter().zip(&y.data).map(|(a, b)| a - b).collect()
            } else {
                return Err(Error::msg(format!("signrank: x and y must have the same number of values ({} and {})", x.numel(), y.numel())));
            };
            (d, &a[2..])
        }
        _ => (x.data.to_vec(), &a[1.min(a.len())..]),
    };
    let o = options(rest)?;
    let d: Vec<f64> = d.into_iter().filter(|v| !v.is_nan() && *v != 0.0).collect();
    let n = d.len();
    let abs: Vec<f64> = d.iter().map(|v| v.abs()).collect();
    let (r, ties) = tied_ranks(&abs);
    let w: f64 = r.iter().zip(&d).filter(|(_, d)| **d > 0.0).map(|(r, _)| r).sum();
    let exact = o.exact.unwrap_or(n <= 15);
    let mut fields = vec![];
    let p = if n == 0 {
        1.0
    } else if exact {
        let r2: Vec<usize> = r.iter().map(|v| (2.0 * v).round() as usize).collect();
        let max: usize = r2.iter().sum();
        let mut counts = vec![0.0f64; max + 1];
        counts[0] = 1.0;
        for &ri in &r2 {
            for s in (ri..=max).rev() {
                counts[s] += counts[s - ri];
            }
        }
        let (lo, hi) = tails(&counts, (2.0 * w).round() as usize);
        p_of(o.tail, lo, hi)
    } else {
        let nf = n as f64;
        let z = (w - nf * (nf + 1.0) / 4.0) / (nf * (nf + 1.0) * (2.0 * nf + 1.0) / 24.0 - ties / 48.0).sqrt();
        fields.push(("zval".to_string(), Value::scalar(z)));
        p_normal(o.tail, z)
    };
    fields.push(("signedrank".to_string(), Value::scalar(w)));
    Ok(vec![Value::scalar(p), Value::Bool(Matrix::scalar((p <= o.alpha) as i32 as f64)), struct_val(StructArray::scalar(fields))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_get_mean_ranks() {
        let (r, t) = tied_ranks(&[3.0, 1.0, 3.0, 2.0]);
        assert_eq!(r, vec![3.5, 1.0, 3.5, 2.0]);
        assert_eq!(t, 6.0);
    }
}
