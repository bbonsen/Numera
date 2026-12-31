//! Grouped data and simple tests: `accumarray`, `histc`, `grpstats`, the t-tests `ttest`
//! and `ttest2`, and one-way analysis of variance `anova1`, as MATLAB defines them.
//!
//! Group labels follow MATLAB's `grp2idx`: numeric and logical groups are sorted, text
//! groups keep the order in which they first appear; observations with a NaN or empty
//! group label are left out. The tests skip NaN in the data.

#![allow(clippy::needless_range_loop)]

use super::dist::{f_upper, tcdf, tinv};
use super::{arg, mat};
use crate::containers::{cell_val, struct_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Function, Value};
use std::collections::HashMap;
use std::rc::Rc;

pub fn register(it: &mut Interpreter) {
    it.register(
        "accumarray",
        "A = accumarray(subs, vals) — add up vals into A at the subscripts subs: A(subs(k)) += vals(k).\n  subs is a column of indices (A is then a column) or a matrix with one row of subscripts per value (one column per dimension); vals is a vector or a scalar.\n  accumarray(subs, vals, sz) gives A the size sz ([] for the smallest that fits); accumarray(subs, vals, sz, fun) applies fun to the column of values at each place instead of sum (e.g. @max, @(v) {v} is not supported);\n  accumarray(subs, vals, sz, fun, fillval) puts fillval where no value lands (default 0).\n  Example: accumarray([1; 2; 1; 3], [10; 20; 30; 40]) gives [40; 20; 40].",
        accumarray,
    );
    it.register(
        "histc",
        "n = histc(x, edges) — counts of x in the bins edges(k) <= x < edges(k+1); the last bin counts the values equal to edges(end). Values outside the edges and NaN are not counted.\n  n has numel(edges) entries along the first non-singleton dimension of x (a matrix: per column); histc(x, edges, dim) counts along dim.\n  [n, idx] = histc(...) also gives the bin of each value (0 if none). histcounts is the newer form.\n  Example: histc([1 2 2 3 5], 1:5) gives [1 2 1 0 1].",
        histc,
    );
    it.register(
        "ttest",
        "[h, p, ci, stats] = ttest(x) — one-sample t-test that the mean of x is 0; ttest(x, m) tests the mean m; ttest(x, y) is the paired test on x − y.\n  h = 1 rejects the hypothesis at the 5 % level, p is the p-value, ci the confidence interval for the mean, stats has tstat, df and sd.\n  Options: \"Alpha\" (0.05), \"Tail\" (\"both\", \"right\": mean greater, \"left\": mean less), \"Dim\". A matrix is tested per column; NaN is skipped.\n  Example: [h, p] = ttest([5.1 4.9 5.6 5.8 6.0 5.3], 5) gives h = 1, p = 0.0479.",
        |_, a, nargout| ttest(&a, false, nargout),
    );
    it.register(
        "ttest2",
        "[h, p, ci, stats] = ttest2(x, y) — two-sample t-test that x and y have equal means (independent samples, equal variances).\n  ci is the confidence interval for mean(x) − mean(y); stats has tstat, df and sd (the pooled standard deviation).\n  Options: \"Alpha\" (0.05), \"Tail\" (\"both\", \"right\", \"left\"), \"Vartype\" (\"equal\" or \"unequal\": Welch's test with Satterthwaite's degrees of freedom), \"Dim\".\n  Example: [h, p] = ttest2([1 2 3 4 5], [3 4 5 6 7]) gives h = 0, p = 0.0805.",
        |_, a, nargout| ttest(&a, true, nargout),
    );
    it.register(
        "anova1",
        "[p, tbl, stats] = anova1(y) — one-way analysis of variance: do the columns of y have equal means? p is the p-value of the F test.\n  anova1(y, group) — y a vector and group the label of each value (numbers, text, a cell array of text).\n  tbl is the ANOVA table as a cell array (Source, SS, df, MS, F, Prob>F); stats has gnames, n, source, means, df and s.\n  The table is printed unless anova1(..., \"off\").\n  Example: anova1([1 2 3; 2 3 4; 3 4 5]) gives p = 0.125 (and prints the table).",
        anova1,
    );
    it.register(
        "kruskalwallis",
        "[p, tbl, stats] = kruskalwallis(y) — Kruskal–Wallis rank test: do the columns of y come from the same distribution?\n  The rank-based form of anova1, for data that are not normal. kruskalwallis(y, group) with a label per value, as in anova1.\n  p comes from a chi-square distribution with k − 1 degrees of freedom (ties averaged and corrected).\n  tbl is the table as a cell array (Source, SS, df, MS, Chi-sq, Prob>Chi-sq), on the ranks; stats has gnames, n, source, meanranks and sumt (the tie sum Σ(t³ − t)), for multcompare.\n  The table is printed unless kruskalwallis(..., \"off\").\n  Example: kruskalwallis([1 2 3 4 5 6], [1 1 2 2 3 3], \"off\") gives p = 0.1017.",
        kruskalwallis,
    );
    it.register(
        "grpstats",
        "means = grpstats(X, group) — the mean of each column of X per group (one row per group; numeric groups sorted, text groups in order of appearance).\n  [s1, s2, ...] = grpstats(X, group, whichstats) — the statistics named in whichstats (a name or a cell array of names or function handles):\n  \"mean\", \"sem\", \"numel\", \"gname\", \"std\", \"var\", \"min\", \"max\", \"range\", \"median\", \"meanci\", \"predci\" (95 % intervals; vector X).\n  [means, sem, counts, gname] = grpstats(X, group) gives the default four. grpstats(X) treats all rows as one group.\n  Example: grpstats([1 2 3 4]', [1 1 2 2]') gives [1.5; 3.5].",
        grpstats,
    );
}

fn num(m: Matrix) -> Value {
    Value::Num(m)
}

// ---------------------------------------------------------------- groups

/// Group number of each observation (None: no group), and the group names.
pub(super) fn groups(v: &Value, n: usize) -> Result<(Vec<Option<usize>>, Vec<String>)> {
    let labels: Vec<Option<String>> = match v {
        Value::Num(m) | Value::Bool(m) => {
            if m.numel() != n {
                return Err(Error::msg(format!("the grouping variable has {} values but there are {n} observations", m.numel())));
            }
            let mut levels: Vec<f64> = m.data.iter().copied().filter(|x| !x.is_nan()).collect();
            levels.sort_by(f64::total_cmp);
            levels.dedup();
            let names = levels.iter().map(|&x| fmt_num(x)).collect();
            let idx = m.data.iter().map(|x| if x.is_nan() { None } else { levels.binary_search_by(|l| l.total_cmp(x)).ok() }).collect();
            return Ok((idx, names));
        }
        Value::Cell(c) => c.data.iter().map(|e| e.text().filter(|s| !s.is_empty()).map(str::to_string)).collect(),
        Value::Strs(s) => s.data.iter().map(|t| Some(t.clone()).filter(|t| !t.is_empty())).collect(),
        Value::CharMat(m) => (0..m.rows).map(|r| Some(crate::value::codes_text(&(0..m.cols).map(|c| m.get(r, c)).collect::<Vec<_>>()).trim_end().to_string())).collect(),
        Value::Char(s) | Value::Str(s) => vec![Some(s.clone())],
        v => return Err(Error::msg(format!("a grouping variable must be numbers, logical values or text, got a {}", v.type_name()))),
    };
    if labels.len() != n {
        return Err(Error::msg(format!("the grouping variable has {} labels but there are {n} observations", labels.len())));
    }
    let mut names: Vec<String> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let idx = labels
        .into_iter()
        .map(|l| {
            l.map(|l| {
                *seen.entry(l.clone()).or_insert_with(|| {
                    names.push(l);
                    names.len() - 1
                })
            })
        })
        .collect();
    Ok((idx, names))
}

pub(super) fn text_cell(names: &[String]) -> Value {
    cell_val(CellArray::column(names.iter().map(|s| Value::Char(s.clone())).collect()))
}

// ---------------------------------------------------------------- accumarray

fn accumarray(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    // subscripts: one row per value
    let (subs, nsub): (Vec<Vec<usize>>, usize) = match arg(&a, 0)? {
        Value::Cell(c) => {
            let cols: Vec<Matrix> = c.data.iter().map(Value::to_matrix).collect::<Result<_>>()?;
            let m = cols.first().map_or(0, Matrix::numel);
            if cols.iter().any(|v| v.numel() != m) {
                return Err(Error::msg("the subscript vectors in the cell must have the same length"));
            }
            ((0..m).map(|r| cols.iter().map(|v| to_index(v.data[r])).collect::<Result<_>>()).collect::<Result<_>>()?, cols.len())
        }
        v => {
            let m = v.to_matrix()?;
            let (rows, cols) = if m.rows == 1 && m.ndims() == 2 { (m.cols, 1) } else { (m.rows, m.cols) };
            ((0..rows).map(|r| (0..cols).map(|c| to_index(m.data[c * rows + r])).collect::<Result<_>>()).collect::<Result<_>>()?, cols)
        }
    };
    let vals = mat(&a, 1)?;
    if vals.numel() != 1 && vals.numel() != subs.len() {
        return Err(Error::msg(format!("vals has {} values but there are {} subscripts", vals.numel(), subs.len())).hint("give one value per row of subs, or a scalar"));
    }
    let val = |k: usize| if vals.numel() == 1 { vals.data[0] } else { vals.data[k] };
    // the size of the result
    let fit: Vec<usize> = (0..nsub).map(|d| subs.iter().map(|s| s[d] + 1).max().unwrap_or(0)).collect();
    let dims: Vec<usize> = match a.get(2).map(Value::to_matrix).transpose()?.filter(|m| m.numel() > 0) {
        None if nsub == 1 => vec![fit[0], 1],
        None => fit.clone(),
        Some(sz) => {
            let sz: Vec<usize> = sz.data.iter().map(|&x| x.max(0.0) as usize).collect();
            let want = if nsub == 1 { sz.iter().filter(|&&d| d != 1).count() <= 1 && sz.len() == 2 } else { sz.len() == nsub };
            if !want {
                return Err(Error::msg(format!("sz must have {} entries for subscripts with {nsub} column{}", if nsub == 1 { 2 } else { nsub }, if nsub == 1 { "" } else { "s" })).hint("with a column of indices, sz is [n 1]"));
            }
            let lin: Vec<usize> = if nsub == 1 { vec![sz.iter().product()] } else { sz.clone() };
            if (0..nsub).any(|d| fit[d] > lin[d]) {
                return Err(Error::msg("a subscript is larger than the size sz"));
            }
            sz
        }
    };
    let strides: Vec<usize> = if nsub == 1 {
        vec![1]
    } else {
        let mut s = vec![1usize; nsub];
        for d in 1..nsub {
            s[d] = s[d - 1] * dims[d - 1];
        }
        s
    };
    let total = crate::alloc::numel(&dims)?;
    let fill = match a.get(4) {
        Some(v) => v.as_scalar()?,
        None => 0.0,
    };
    let fun = match a.get(3) {
        None => None,
        Some(v) if v.to_matrix().is_ok_and(|m| m.numel() == 0) => None,
        Some(Value::Func(f)) => Some(f.clone()),
        Some(Value::Str(n) | Value::Char(n)) => Some(Rc::new(Function::Named(n.clone()))),
        Some(v) => return Err(Error::msg(format!("fun must be a function handle, got a {}", v.type_name()))),
    };
    if a.len() > 5 && a[5].as_scalar().unwrap_or(0.0) != 0.0 {
        return Err(Error::msg("accumarray: sparse output is not supported"));
    }
    // the values at each place, in the order given
    let mut lists: Vec<Vec<f64>> = vec![Vec::new(); total];
    for (k, s) in subs.iter().enumerate() {
        let pos: usize = s.iter().zip(&strides).map(|(i, st)| i * st).sum();
        lists[pos].push(val(k));
    }
    let named = match fun.as_deref() {
        None => Some("sum"),
        Some(Function::Named(n)) => Some(n.as_str()),
        _ => None,
    };
    let mut out = vec![fill; total];
    for (o, l) in out.iter_mut().zip(&lists) {
        if l.is_empty() {
            continue;
        }
        *o = match named {
            Some("sum") => l.iter().sum(),
            Some("max") => l.iter().copied().fold(f64::NEG_INFINITY, |m, x| if x > m || x.is_nan() && m.is_infinite() { x } else { m }),
            Some("min") => l.iter().copied().fold(f64::INFINITY, |m, x| if x < m || x.is_nan() && m.is_infinite() { x } else { m }),
            Some("prod") => l.iter().product(),
            Some("numel") | Some("length") => l.len() as f64,
            Some("mean") => l.iter().sum::<f64>() / l.len() as f64,
            _ => {
                let f = fun.as_ref().expect("a function");
                let r = it.call_function(f, vec![num(Matrix::col_vec(l.clone()))], 1)?;
                let r = r.into_iter().next().ok_or_else(|| Error::msg("fun returned nothing"))?;
                match r.to_matrix() {
                    Ok(m) if m.numel() == 1 => m.data[0],
                    _ => return Err(Error::msg("fun must return one number for each group of values").hint("cell array results are not supported")),
                }
            }
        };
    }
    Ok(vec![num(Matrix::nd(&dims, out))])
}

fn to_index(x: f64) -> Result<usize> {
    if x >= 1.0 && x.fract() == 0.0 {
        Ok(x as usize - 1)
    } else {
        Err(Error::msg(format!("subscripts must be positive whole numbers, got {}", fmt_num(x))))
    }
}

// ---------------------------------------------------------------- histc

fn histc(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let edges = mat(&a, 1)?.data;
    if edges.windows(2).any(|w| w[1] < w[0]) {
        return Err(Error::msg("the edges must be nondecreasing"));
    }
    let dims = x.dims();
    let dim = match a.get(2) {
        Some(v) => {
            let d = v.as_scalar()?;
            if d < 1.0 || d.fract() != 0.0 {
                return Err(Error::msg("the dimension must be a positive whole number"));
            }
            // past the last dimension every size is 1
            d.min(crate::nd::MAX_DIMS as f64) as usize - 1
        }
        None => dims.iter().position(|&d| d != 1).unwrap_or(0),
    };
    let ne = edges.len();
    let bin = |v: f64| -> usize {
        if ne == 0 || v.is_nan() || v < edges[0] || v > edges[ne - 1] {
            return 0;
        }
        let k = edges.partition_point(|&e| e <= v); // edges[k-1] <= v < edges[k]
        if k == ne && v != edges[ne - 1] { 0 } else { k }
    };
    let idx: Vec<usize> = x.data.iter().map(|&v| bin(v)).collect();
    let mut odims = dims.clone();
    while odims.len() <= dim {
        odims.push(1);
    }
    let n = odims[dim];
    let stride: usize = odims[..dim].iter().product();
    odims[dim] = ne;
    let mut counts = vec![0.0; odims.iter().product()];
    for (p, &b) in idx.iter().enumerate() {
        if b > 0 {
            let (inner, outer) = (p % stride, p / (stride * n));
            counts[inner + stride * (b - 1 + ne * outer)] += 1.0;
        }
    }
    let mut out = vec![num(Matrix::nd(&odims, counts))];
    if nargout > 1 {
        out.push(num(x.same_shape(idx.iter().map(|&b| b as f64).collect())));
    }
    Ok(out)
}

// ---------------------------------------------------------------- t-tests

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tail {
    Both,
    Right,
    Left,
}

struct TestOpts {
    alpha: f64,
    tail: Tail,
    dim: Option<usize>,
    unequal: bool,
}

pub(super) fn parse_tail(v: &Value) -> Result<Tail> {
    if let Some(t) = v.text() {
        return match t.to_ascii_lowercase().as_str() {
            "both" | "ne" | "~=" | "!=" => Ok(Tail::Both),
            "right" | "gt" | ">" => Ok(Tail::Right),
            "left" | "lt" | "<" => Ok(Tail::Left),
            _ => Err(Error::msg(format!("unknown tail \"{t}\"")).hint("use \"both\", \"right\" or \"left\"")),
        };
    }
    match v.as_scalar()? {
        0.0 => Ok(Tail::Both),
        1.0 => Ok(Tail::Right),
        -1.0 => Ok(Tail::Left),
        _ => Err(Error::msg("the tail must be \"both\", \"right\" or \"left\" (or 0, 1, -1)")),
    }
}

/// Options after the data: positional alpha and tail, then name-value pairs.
fn test_opts(rest: &[Value], two: bool) -> Result<TestOpts> {
    let mut o = TestOpts { alpha: 0.05, tail: Tail::Both, dim: None, unequal: false };
    let mut i = 0;
    let names: &[&str] = if two { &["Alpha", "Tail", "Dim", "Vartype"] } else { &["Alpha", "Tail", "Dim"] };
    let is_name = |v: &Value| v.text().is_some_and(|t| names.iter().any(|n| n.eq_ignore_ascii_case(t)));
    // positional: alpha, tail (, vartype for ttest2)
    let mut pos = 0;
    while i < rest.len() && !is_name(&rest[i]) {
        match pos {
            0 => {
                if !rest[i].to_matrix().is_ok_and(|m| m.numel() == 0) {
                    o.alpha = rest[i].as_scalar()?;
                }
            }
            1 => o.tail = parse_tail(&rest[i])?,
            2 if two => o.unequal = vartype(&rest[i])?,
            _ => return Err(Error::msg("too many arguments before the name-value options")),
        }
        pos += 1;
        i += 1;
    }
    while i < rest.len() {
        let name = rest[i].text().expect("an option name").to_ascii_lowercase();
        let v = rest.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
        match name.as_str() {
            "alpha" => o.alpha = v.as_scalar()?,
            "tail" => o.tail = parse_tail(v)?,
            "dim" => {
                let d = v.as_scalar()?;
                if d < 1.0 || d.fract() != 0.0 {
                    return Err(Error::msg("Dim must be a positive whole number"));
                }
                o.dim = Some(d as usize - 1);
            }
            _ => o.unequal = vartype(v)?,
        }
        i += 2;
    }
    if !(o.alpha > 0.0 && o.alpha < 1.0) {
        return Err(Error::msg("Alpha must be between 0 and 1"));
    }
    Ok(o)
}

fn vartype(v: &Value) -> Result<bool> {
    match v.text().map(str::to_ascii_lowercase).as_deref() {
        Some("equal") => Ok(false),
        Some("unequal") => Ok(true),
        _ => Err(Error::msg("Vartype must be \"equal\" or \"unequal\"")),
    }
}

/// The lines of m along dim (0-based).
fn lines(m: &Matrix, dim: usize) -> (Vec<Vec<f64>>, Vec<usize>) {
    let mut dims = m.dims();
    while dims.len() <= dim {
        dims.push(1);
    }
    let n = dims[dim];
    let stride: usize = dims[..dim].iter().product();
    let outer: usize = dims[dim + 1..].iter().product();
    let mut out = Vec::with_capacity(stride * outer);
    for o in 0..outer {
        for i in 0..stride {
            out.push((0..n).map(|k| m.data[i + stride * (k + n * o)]).collect());
        }
    }
    dims[dim] = 1;
    (out, dims)
}

fn mean_var(v: &[f64]) -> (f64, f64, f64) {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let var = if n > 1.0 { v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0) } else { f64::NAN };
    (n, mean, var)
}

/// p-value and confidence interval of an estimate with standard error se and df degrees.
fn t_result(est: f64, se: f64, df: f64, null: f64, o: &TestOpts) -> (f64, f64, f64, f64) {
    let t = (est - null) / se;
    let p = match o.tail {
        Tail::Both => 2.0 * tcdf(-t.abs(), df),
        Tail::Right => tcdf(-t, df),
        Tail::Left => tcdf(t, df),
    };
    let (lo, hi) = match o.tail {
        Tail::Both => {
            let c = tinv(1.0 - o.alpha / 2.0, df) * se;
            (est - c, est + c)
        }
        Tail::Right => (est - tinv(1.0 - o.alpha, df) * se, f64::INFINITY),
        Tail::Left => (f64::NEG_INFINITY, est + tinv(1.0 - o.alpha, df) * se),
    };
    (t, p, lo, hi)
}

fn ttest(a: &[Value], two: bool, nargout: usize) -> Result<Vec<Value>> {
    let name = if two { "ttest2" } else { "ttest" };
    let x = mat(a, 0)?;
    // the second argument: m or y (ttest), y (ttest2)
    let second = match a.get(1) {
        Some(v) if v.text().is_none() => Some(v.to_matrix()?),
        _ => None,
    };
    if two && second.is_none() {
        return Err(Error::msg("ttest2(x, y) needs two samples"));
    }
    let rest = &a[1 + usize::from(second.is_some())..];
    let o = test_opts(rest, two)?;
    let dim = o.dim.unwrap_or_else(|| x.dims().iter().position(|&d| d != 1).unwrap_or(0));
    let (mut xs, odims) = lines(&x, dim);
    let mut null = 0.0;
    let mut ys: Vec<Vec<f64>> = Vec::new();
    match &second {
        Some(m) if !two && m.numel() == 1 => null = m.data[0],
        Some(m) if !two => {
            if m.dims() != x.dims() {
                return Err(Error::msg("for the paired test, x and y must have the same size"));
            }
            let (yl, _) = lines(m, dim);
            for (xl, yl) in xs.iter_mut().zip(yl) {
                for (a, b) in xl.iter_mut().zip(yl) {
                    *a -= b;
                }
            }
        }
        Some(m) => {
            let ydim = o.dim.unwrap_or_else(|| m.dims().iter().position(|&d| d != 1).unwrap_or(0));
            ys = lines(m, ydim).0;
            if ys.len() != xs.len() {
                return Err(Error::msg(format!("{name}: x and y must have the same number of columns")));
            }
        }
        None => {}
    }
    let k = xs.len();
    let (mut h, mut p, mut lo, mut hi, mut ts, mut dfs) = (vec![0.0; k], vec![0.0; k], vec![0.0; k], vec![0.0; k], vec![0.0; k], vec![0.0; k]);
    let mut sds: Vec<Vec<f64>> = vec![Vec::new(); k];
    for j in 0..k {
        let xv: Vec<f64> = xs[j].iter().copied().filter(|v| !v.is_nan()).collect();
        let (nx, mx, vx) = mean_var(&xv);
        let (est, se, df, sd) = if !two {
            (mx, (vx / nx).sqrt(), nx - 1.0, vec![vx.sqrt()])
        } else {
            let yv: Vec<f64> = ys[j].iter().copied().filter(|v| !v.is_nan()).collect();
            let (ny, my, vy) = mean_var(&yv);
            if o.unequal {
                let (a, b) = (vx / nx, vy / ny);
                let df = (a + b).powi(2) / (a * a / (nx - 1.0) + b * b / (ny - 1.0));
                (mx - my, (a + b).sqrt(), df, vec![vx.sqrt(), vy.sqrt()])
            } else {
                let df = nx + ny - 2.0;
                let sp = (((nx - 1.0) * vx + (ny - 1.0) * vy) / df).sqrt();
                (mx - my, sp * (1.0 / nx + 1.0 / ny).sqrt(), df, vec![sp])
            }
        };
        let (t, pv, l, u) = t_result(est, se, df, null, &o);
        ts[j] = t;
        p[j] = pv;
        h[j] = if pv.is_nan() { f64::NAN } else { f64::from(pv <= o.alpha) };
        lo[j] = l;
        hi[j] = u;
        dfs[j] = df;
        sds[j] = sd;
    }
    let shaped = |v: Vec<f64>| num(Matrix::nd(&odims, v));
    let mut out = vec![shaped(h), shaped(p)];
    if nargout > 2 {
        // the interval takes the tested dimension's place: 2 values along dim
        let mut cdims = odims.clone();
        cdims[dim] = 2;
        let stride: usize = cdims[..dim].iter().product();
        let mut ci = vec![0.0; 2 * k];
        for j in 0..k {
            let (inner, outer) = (j % stride, j / stride);
            ci[inner + stride * (2 * outer)] = lo[j];
            ci[inner + stride * (1 + 2 * outer)] = hi[j];
        }
        out.push(num(Matrix::nd(&cdims, ci)));
    }
    if nargout > 3 {
        let sd = if sds.first().is_some_and(|s| s.len() == 2) {
            // Welch: the two standard deviations, one column per test
            let mut m = Matrix::zeros(2, k);
            for (j, s) in sds.iter().enumerate() {
                m.set(0, j, s[0]);
                m.set(1, j, s[1]);
            }
            num(m)
        } else {
            shaped(sds.iter().map(|s| s[0]).collect())
        };
        out.push(struct_val(StructArray::scalar(vec![("tstat".into(), shaped(ts)), ("df".into(), shaped(dfs)), ("sd".into(), sd)])));
    }
    Ok(out)
}

// ---------------------------------------------------------------- anova1

/// The samples of a one-way layout (anova1, kruskalwallis): the columns of y, or y split by
/// the labels in a[1]; NaN and empty groups dropped. Also the display flag a[2] and whether
/// the groups are columns.
#[allow(clippy::type_complexity)]
fn one_way(a: &[Value], y: &Matrix) -> Result<(Vec<Vec<f64>>, Vec<String>, bool, bool)> {
    let display = match a.get(2) {
        None => true,
        Some(v) => match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("on") => true,
            Some("off") => false,
            _ => return Err(Error::msg("the display option must be \"on\" or \"off\"")),
        },
    };
    let group = a.get(1).filter(|g| !g.to_matrix().is_ok_and(|m| m.numel() == 0));
    let (data, names, columns): (Vec<Vec<f64>>, Vec<String>, bool) = match group {
        None => {
            let cols: Vec<Vec<f64>> = if y.rows == 1 { vec![y.data.to_vec()] } else { (0..y.cols).map(|c| y.data[c * y.rows..(c + 1) * y.rows].to_vec()).collect() };
            let names = (1..=cols.len()).map(|i| i.to_string()).collect();
            (cols, names, true)
        }
        Some(g) => {
            let (idx, names) = groups(g, y.numel())?;
            let mut d = vec![Vec::new(); names.len()];
            for (k, gi) in idx.iter().enumerate() {
                if let Some(gi) = gi {
                    d[*gi].push(y.data[k]);
                }
            }
            (d, names, false)
        }
    };
    // drop NaN and empty groups
    let (data, names): (Vec<Vec<f64>>, Vec<String>) = data.into_iter().map(|v| v.into_iter().filter(|x| !x.is_nan()).collect::<Vec<f64>>()).zip(names).filter(|(v, _)| !v.is_empty()).unzip();
    Ok((data, names, columns, display))
}

fn anova1(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let y = mat(&a, 0)?;
    let (data, names, columns, display) = one_way(&a, &y)?;
    let ns: Vec<f64> = data.iter().map(|v| v.len() as f64).collect();
    let means: Vec<f64> = data.iter().map(|v| v.iter().sum::<f64>() / v.len() as f64).collect();
    let n: f64 = ns.iter().sum();
    let grand = data.iter().flatten().sum::<f64>() / n;
    let ssb: f64 = ns.iter().zip(&means).map(|(n, m)| n * (m - grand).powi(2)).sum();
    let sse: f64 = data.iter().zip(&means).map(|(v, m)| v.iter().map(|x| (x - m).powi(2)).sum::<f64>()).sum();
    let k = data.len() as f64;
    let (dfb, dfe) = (k - 1.0, n - k);
    let (msb, mse) = (ssb / dfb, sse / dfe);
    let f = msb / mse;
    let p = f_upper(f, dfb, dfe);
    let source = if columns { "Columns" } else { "Groups" };
    if display {
        let row = |s: &str, ss: f64, df: f64, ms: Option<f64>, ff: Option<f64>, pp: Option<f64>| {
            let o = |v: Option<f64>| v.map(|v| format!("{:>12}", fmt_g(v))).unwrap_or_else(|| " ".repeat(12));
            format!("{s:<8}{:>12}{:>6}{}{}{}\n", fmt_g(ss), fmt_num(df), o(ms), o(ff), o(pp))
        };
        let mut t = format!("{:<8}{:>12}{:>6}{:>12}{:>12}{:>12}\n", "Source", "SS", "df", "MS", "F", "Prob>F");
        t += &row(source, ssb, dfb, Some(msb), Some(f), Some(p));
        t += &row("Error", sse, dfe, Some(mse), None, None);
        t += &row("Total", ssb + sse, n - 1.0, None, None, None);
        it.print(&t);
    }
    let mut out = vec![Value::scalar(p)];
    if nargout > 1 {
        let s = |t: &str| Value::Char(t.to_string());
        let e = || Value::Num(Matrix::empty());
        let cells = vec![
            s("Source"), s(source), s("Error"), s("Total"),
            s("SS"), Value::scalar(ssb), Value::scalar(sse), Value::scalar(ssb + sse),
            s("df"), Value::scalar(dfb), Value::scalar(dfe), Value::scalar(n - 1.0),
            s("MS"), Value::scalar(msb), Value::scalar(mse), e(),
            s("F"), Value::scalar(f), e(), e(),
            s("Prob>F"), Value::scalar(p), e(), e(),
        ];
        out.push(cell_val(CellArray::new(4, 6, cells)));
    }
    if nargout > 2 {
        out.push(struct_val(StructArray::scalar(vec![
            ("gnames".into(), text_cell(&names)),
            ("n".into(), num(Matrix::row_vec(ns))),
            ("source".into(), Value::Char("anova1".into())),
            ("means".into(), num(Matrix::row_vec(means))),
            ("df".into(), Value::scalar(dfe)),
            ("s".into(), Value::scalar(mse.sqrt())),
        ])));
    }
    Ok(out)
}

/// Kruskal–Wallis test: one-way analysis of variance on the ranks (ties averaged, with the
/// tie correction), compared to a chi-square distribution with k − 1 degrees of freedom.
fn kruskalwallis(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let y = mat(&a, 0)?;
    let (data, names, columns, display) = one_way(&a, &y)?;
    let all: Vec<f64> = data.iter().flatten().copied().collect();
    let (ranks, sumt) = super::rank::tied_ranks(&all);
    let n = all.len() as f64;
    let grand = (n + 1.0) / 2.0;
    let mut start = 0;
    let (mut ssb, mut ns, mut mean_ranks) = (0.0, Vec::new(), Vec::new());
    for v in &data {
        let r = &ranks[start..start + v.len()];
        start += v.len();
        let m = r.iter().sum::<f64>() / r.len() as f64;
        ssb += r.len() as f64 * (m - grand).powi(2);
        ns.push(r.len() as f64);
        mean_ranks.push(m);
    }
    let sst: f64 = ranks.iter().map(|r| (r - grand).powi(2)).sum();
    let k = data.len() as f64;
    let (dfb, dfe) = (k - 1.0, n - k);
    // the statistic, tie-corrected: SS between over the variance of all ranks
    let chi = if sst > 0.0 { ssb / (sst / (n - 1.0)) } else { 0.0 };
    let p = super::special::gammainc_pq(chi / 2.0, dfb / 2.0).1;
    let sse = sst - ssb;
    let source = if columns { "Columns" } else { "Groups" };
    if display {
        let row = |s: &str, ss: f64, df: f64, ms: Option<f64>, c: Option<f64>, pp: Option<f64>| {
            let o = |v: Option<f64>| v.map(|v| format!("{:>12}", fmt_g(v))).unwrap_or_else(|| " ".repeat(12));
            format!("{s:<8}{:>12}{:>6}{}{}{}\n", fmt_g(ss), fmt_num(df), o(ms), o(c), o(pp))
        };
        let mut t = format!("{:<8}{:>12}{:>6}{:>12}{:>12}{:>12}\n", "Source", "SS", "df", "MS", "Chi-sq", "Prob>Chi-sq");
        t += &row(source, ssb, dfb, Some(ssb / dfb), Some(chi), Some(p));
        t += &row("Error", sse, dfe, Some(sse / dfe), None, None);
        t += &row("Total", sst, n - 1.0, None, None, None);
        it.print(&t);
    }
    let mut out = vec![Value::scalar(p)];
    if nargout > 1 {
        let s = |t: &str| Value::Char(t.to_string());
        let e = || Value::Num(Matrix::empty());
        let cells = vec![
            s("Source"), s(source), s("Error"), s("Total"),
            s("SS"), Value::scalar(ssb), Value::scalar(sse), Value::scalar(sst),
            s("df"), Value::scalar(dfb), Value::scalar(dfe), Value::scalar(n - 1.0),
            s("MS"), Value::scalar(ssb / dfb), Value::scalar(sse / dfe), e(),
            s("Chi-sq"), Value::scalar(chi), e(), e(),
            s("Prob>Chi-sq"), Value::scalar(p), e(), e(),
        ];
        out.push(cell_val(CellArray::new(4, 6, cells)));
    }
    if nargout > 2 {
        out.push(struct_val(StructArray::scalar(vec![
            ("gnames".into(), text_cell(&names)),
            ("n".into(), num(Matrix::row_vec(ns))),
            ("source".into(), Value::Char("kruskalwallis".into())),
            ("meanranks".into(), num(Matrix::row_vec(mean_ranks))),
            ("sumt".into(), Value::scalar(sumt)),
        ])));
    }
    Ok(out)
}

/// A number with five significant digits, as MATLAB's ANOVA table shows it.
pub(super) fn fmt_g(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return fmt_num(v);
    }
    let e = v.abs().log10().floor() as i32;
    if (-5..5).contains(&e) {
        let d = (4 - e).max(0) as usize;
        let s = format!("{v:.d$}");
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    } else {
        format!("{v:.4e}")
    }
}

// ---------------------------------------------------------------- grpstats

enum Stat {
    Named(String),
    Func(Rc<Function>),
}

impl Stat {
    fn label(&self, k: usize) -> String {
        match self {
            Stat::Named(n) => n.clone(),
            Stat::Func(_) => format!("Fun{k}"),
        }
    }
}

/// Groups of several grouping variables: the observations' group numbers, and for each
/// group the label of every variable. Groups are the combinations that occur, ordered by
/// the group numbers of the variables in turn (MATLAB's `mgrp2idx`).
/// Group of each observation, and each group's labels.
type Grouping = (Vec<Option<usize>>, Vec<Vec<String>>);

pub(super) fn multi_groups(vars: &[Value], n: usize) -> Result<Grouping> {
    if vars.len() == 1 {
        let (idx, names) = groups(&vars[0], n)?;
        return Ok((idx, names.into_iter().map(|s| vec![s]).collect()));
    }
    let each: Vec<(Vec<Option<usize>>, Vec<String>)> = vars.iter().map(|v| groups(v, n)).collect::<Result<_>>()?;
    let keys: Vec<Option<Vec<usize>>> = (0..n).map(|r| each.iter().map(|(idx, _)| idx[r]).collect()).collect();
    let mut combos: Vec<Vec<usize>> = keys.iter().flatten().cloned().collect();
    combos.sort();
    combos.dedup();
    let idx = keys.iter().map(|k| k.as_ref().map(|k| combos.binary_search(k).expect("a listed combination"))).collect();
    let names = combos.iter().map(|c| c.iter().zip(&each).map(|(&g, (_, names))| names[g].clone()).collect()).collect();
    Ok((idx, names))
}

/// The grouping variables of a matrix call: one variable, or a cell array of several.
fn grouping_vars(g: &Value, n: usize) -> Vec<Value> {
    match g {
        Value::Cell(c) if !(c.data.len() == n && c.data.iter().all(|v| v.text().is_some())) => c.data.clone(),
        g => vec![g.clone()],
    }
}

fn parse_stats(v: Option<&Value>, default: &[&str]) -> Result<Vec<Stat>> {
    Ok(match v {
        None => default.iter().map(|s| Stat::Named(s.to_string())).collect(),
        Some(Value::Cell(c)) => c
            .data
            .iter()
            .map(|v| match v {
                Value::Func(f) => Ok(Stat::Func(f.clone())),
                v => Ok(Stat::Named(v.as_str()?.to_ascii_lowercase())),
            })
            .collect::<Result<_>>()?,
        Some(Value::Strs(s)) => s.data.iter().map(|t| Stat::Named(t.to_ascii_lowercase())).collect(),
        Some(Value::Func(f)) => vec![Stat::Func(f.clone())],
        Some(v) => vec![Stat::Named(v.as_str()?.to_ascii_lowercase())],
    })
}

fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        s[n / 2]
    } else {
        0.5 * (s[n / 2 - 1] + s[n / 2])
    }
}

/// One statistic of each group's values: one number per group, or two (intervals).
fn group_stat(it: &mut Interpreter, s: &Stat, cells: &[Vec<f64>], alpha: f64) -> Result<Vec<Vec<f64>>> {
    let one = |f: &dyn Fn(&[f64]) -> f64| cells.iter().map(|v| vec![f(v)]).collect();
    Ok(match s {
        Stat::Func(f) => {
            let mut out = Vec::with_capacity(cells.len());
            for v in cells {
                let r = it.call_function(f, vec![num(Matrix::col_vec(v.clone()))], 1)?;
                let r = r.into_iter().next().ok_or_else(|| Error::msg("the statistic function returned nothing"))?.to_matrix()?;
                if r.numel() != 1 {
                    return Err(Error::msg("a statistic function must return one number per group"));
                }
                out.push(vec![r.data[0]]);
            }
            out
        }
        Stat::Named(n) => match n.as_str() {
            "mean" => one(&|v| mean_var(v).1),
            "sem" => one(&|v| {
                let (n, _, var) = mean_var(v);
                (var / n).sqrt()
            }),
            "numel" => one(&|v| v.len() as f64),
            "std" => one(&|v| mean_var(v).2.sqrt()),
            "var" => one(&|v| mean_var(v).2),
            "min" => one(&|v| v.iter().copied().fold(f64::NAN, f64::min)),
            "max" => one(&|v| v.iter().copied().fold(f64::NAN, f64::max)),
            "range" => one(&|v| v.iter().copied().fold(f64::NAN, f64::max) - v.iter().copied().fold(f64::NAN, f64::min)),
            "median" => one(&median),
            "meanci" | "predci" => cells
                .iter()
                .map(|v| {
                    let (cnt, mean, var) = mean_var(v);
                    let scale = if n == "meanci" { (var / cnt).sqrt() } else { (var * (1.0 + 1.0 / cnt)).sqrt() };
                    let c = tinv(1.0 - alpha / 2.0, cnt - 1.0) * scale;
                    vec![mean - c, mean + c]
                })
                .collect(),
            other => {
                return Err(Error::msg(format!("unknown statistic \"{other}\"")).hint("use mean, sem, numel, gname, std, var, min, max, range, median, meanci, predci or a function handle"));
            }
        },
    })
}

fn grpstats(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    if let Some(Value::Table(t)) = a.first() {
        return grpstats_table(it, t, &a[1..]);
    }
    let x = mat(&a, 0)?;
    let x = if x.rows == 1 && x.ndims() == 2 { x.transpose() } else { x };
    if x.ndims() > 2 {
        return Err(Error::msg("grpstats takes a vector or a matrix with one observation per row"));
    }
    let (idx, names) = match a.get(1).filter(|g| !g.to_matrix().is_ok_and(|m| m.numel() == 0)) {
        Some(g) => multi_groups(&grouping_vars(g, x.rows), x.rows)?,
        None => (vec![Some(0); x.rows], vec![vec!["1".to_string()]]),
    };
    let all = ["mean", "sem", "numel", "gname"];
    let stats = parse_stats(a.get(2), &all[..nargout.clamp(1, 4)])?;
    if a.len() > 3 {
        let ok = a.len() == 5 && a[3].text().is_some_and(|t| t.eq_ignore_ascii_case("alpha"));
        if !ok {
            return Err(Error::msg("grpstats takes (X, group, whichstats) and optionally \"Alpha\", value"));
        }
    }
    let alpha = if a.len() == 5 { a[4].as_scalar()? } else { 0.05 };
    let ng = names.len();
    let p = x.cols;
    // values of each column and group, NaN skipped
    let mut cells: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); ng]; p];
    for (r, g) in idx.iter().enumerate() {
        if let Some(g) = g {
            for c in 0..p {
                let v = x.get(r, c);
                if !v.is_nan() {
                    cells[c][*g].push(v);
                }
            }
        }
    }
    let mut out = Vec::new();
    for s in &stats {
        if matches!(s, Stat::Named(n) if n == "gname") {
            let k = names.first().map_or(1, |r| r.len());
            let flat: Vec<Value> = (0..k).flat_map(|j| names.iter().map(move |r| Value::Char(r[j].clone()))).collect();
            out.push(cell_val(CellArray::new(ng, k, flat)));
            continue;
        }
        let per: Vec<Vec<Vec<f64>>> = cells.iter().map(|c| group_stat(it, s, c, alpha)).collect::<Result<_>>()?;
        let width = per.first().and_then(|g| g.first()).map_or(1, |v| v.len());
        let v = if width == 1 {
            let mut m = Matrix::zeros(ng, p);
            for c in 0..p {
                for g in 0..ng {
                    m.set(g, c, per[c][g][0]);
                }
            }
            m
        } else {
            // intervals: ng × 2 for a vector, ng × 2 × p for a matrix (as MATLAB)
            let mut m = Matrix::nd(&[ng, 2, p], vec![0.0; ng * 2 * p]);
            for c in 0..p {
                for g in 0..ng {
                    for j in 0..2 {
                        m.data[g + ng * (j + 2 * c)] = per[c][g][j];
                    }
                }
            }
            m
        };
        out.push(num(v));
    }
    Ok(out)
}

/// grpstats(tbl, groupvars, whichstats, "DataVars", ..., "VarNames", ...): a table with the
/// group variables, GroupCount and stat_variable for each data variable and statistic.
fn grpstats_table(it: &mut Interpreter, t: &crate::data::Table, a: &[Value]) -> Result<Vec<Value>> {
    use crate::data::Column;
    let names_of = |v: &Value| -> Result<Vec<usize>> {
        match v {
            Value::Cell(c) => c.data.iter().map(|e| t.col_index(e.as_str()?)).collect(),
            Value::Strs(s) => s.data.iter().map(|e| t.col_index(e)).collect(),
            Value::Char(s) | Value::Str(s) => Ok(vec![t.col_index(s)?]),
            Value::Bool(m) => Ok(m.data.iter().enumerate().filter(|(_, b)| **b != 0.0).map(|(k, _)| k).collect()),
            v => v
                .to_matrix()?
                .data
                .iter()
                .map(|&k| if k >= 1.0 && (k as usize) <= t.ncols() { Ok(k as usize - 1) } else { Err(Error::msg(format!("the table has no variable {k}"))) })
                .collect(),
        }
    };
    let by: Vec<usize> = match a.first() {
        None => vec![],
        Some(v) if v.to_matrix().is_ok_and(|m| m.numel() == 0) && v.text().is_none() => vec![],
        Some(v) => names_of(v)?,
    };
    let mut rest = &a[1.min(a.len())..];
    let stats = if rest.first().is_some_and(|v| !v.text().is_some_and(|t| ["datavars", "varnames", "alpha"].contains(&t.to_ascii_lowercase().as_str()))) {
        let s = parse_stats(rest.first(), &[])?;
        rest = &rest[1..];
        s
    } else {
        vec![Stat::Named("mean".into())]
    };
    let mut data: Option<Vec<usize>> = None;
    let mut varnames: Option<Vec<String>> = None;
    let mut alpha = 0.05;
    for pair in rest.chunks(2) {
        let name = pair[0].text().ok_or_else(|| Error::msg("grpstats: expected an option name"))?.to_ascii_lowercase();
        let v = pair.get(1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
        match name.as_str() {
            "datavars" => data = Some(names_of(v)?),
            "varnames" => {
                varnames = Some(match v {
                    Value::Cell(c) => c.data.iter().map(|e| e.as_str().map(str::to_string)).collect::<Result<_>>()?,
                    Value::Strs(s) => s.data.clone(),
                    v => vec![v.as_str()?.to_string()],
                })
            }
            "alpha" => alpha = v.as_scalar()?,
            _ => return Err(Error::msg(format!("unknown option \"{name}\"")).hint("the options are DataVars, VarNames and Alpha")),
        }
    }
    let data = match data {
        Some(d) => d,
        None => (0..t.ncols()).filter(|c| !by.contains(c) && matches!(t.cols[*c], Column::Num(_))).collect(),
    };
    let n = t.nrows();
    let col_value = |c: usize| -> Result<Value> {
        match &t.cols[c] {
            Column::Num(v) => Ok(num(Matrix::col_vec(v.clone()))),
            Column::Str(v) => Ok(cell_val(CellArray::column(v.iter().map(|s| Value::Char(s.clone())).collect()))),
            _ => Err(Error::msg(format!("grpstats: the grouping variable \"{}\" must hold numbers or text", t.names[c]))),
        }
    };
    let (idx, _) = if by.is_empty() { (vec![Some(0); n], vec![vec![]]) } else { multi_groups(&by.iter().map(|&c| col_value(c)).collect::<Result<Vec<_>>>()?, n)? };
    let ng = idx.iter().flatten().max().map_or(0, |m| m + 1);
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); ng];
    for (r, g) in idx.iter().enumerate() {
        if let Some(g) = g {
            members[*g].push(r);
        }
    }
    let mut names: Vec<String> = by.iter().map(|&c| t.names[c].clone()).collect();
    let mut cols: Vec<Column> = by
        .iter()
        .map(|&c| match &t.cols[c] {
            Column::Num(v) => Column::Num(members.iter().map(|m| v[m[0]]).collect()),
            Column::Str(v) => Column::Str(members.iter().map(|m| v[m[0]].clone()).collect()),
            _ => unreachable!("checked above"),
        })
        .collect();
    names.push("GroupCount".into());
    cols.push(Column::Num(members.iter().map(|m| m.len() as f64).collect()));
    for &c in &data {
        let Column::Num(v) = &t.cols[c] else {
            return Err(Error::msg(format!("grpstats: the data variable \"{}\" must hold numbers", t.names[c])));
        };
        let cells: Vec<Vec<f64>> = members.iter().map(|m| m.iter().map(|&r| v[r]).filter(|x| !x.is_nan()).collect()).collect();
        for (k, s) in stats.iter().enumerate() {
            if matches!(s, Stat::Named(n) if n == "gname") {
                continue;
            }
            let vals = group_stat(it, s, &cells, alpha)?;
            let label = s.label(k + 1);
            if vals.first().is_some_and(|v| v.len() == 2) {
                // an interval: two variables, lower and upper
                names.push(format!("{label}_{}_lower", t.names[c]));
                cols.push(Column::Num(vals.iter().map(|v| v[0]).collect()));
                names.push(format!("{label}_{}_upper", t.names[c]));
                cols.push(Column::Num(vals.iter().map(|v| v[1]).collect()));
            } else {
                names.push(format!("{label}_{}", t.names[c]));
                cols.push(Column::Num(vals.into_iter().map(|v| v[0]).collect()));
            }
        }
    }
    if let Some(vn) = varnames {
        if vn.len() != names.len() {
            return Err(Error::msg(format!("VarNames needs {} names", names.len())));
        }
        names = vn;
    }
    Ok(vec![Value::Table(Rc::new(crate::data::Table::new(names, cols)?))])
}
