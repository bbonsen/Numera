//! N-way analysis of variance `anovan`, as MATLAB defines it: main effects and
//! interactions of several grouping variables (and continuous predictors), with sums of
//! squares of type 1, 2 or 3 (3 by default).
//!
//! Each grouping variable is coded with sum-to-zero (effect) columns, an interaction is
//! the product of the columns of its factors, and each sum of squares is the drop in the
//! residual sum of squares between two nested models. That is what MATLAB does, so the
//! three types agree with it on unbalanced data too. Degrees of freedom are the ranks the
//! columns add; a term that adds fewer than its nominal degrees (empty cells) is marked
//! singular.

#![allow(clippy::needless_range_loop)]

use super::dist::f_upper;
use super::groups::{fmt_g, groups, text_cell};
use super::mat;
use crate::containers::{cell_val, struct_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};

pub fn register(it: &mut Interpreter) {
    it.register(
        "anovan",
        "[p, tbl, stats, terms] = anovan(y, group) — N-way analysis of variance: one p-value per term. group is a cell array with one grouping variable per factor (numbers or text, one label per value of y), or a matrix with one column per factor.\n  Options: \"Model\" (\"linear\": main effects (default), \"interaction\": also all two-way interactions, \"full\": all interactions, a number k: interactions up to k factors, or a matrix of terms, one row of 0/1 per term),\n  \"Sstype\" (1, 2 or 3 (default)), \"Varnames\" (factor names; default X1, X2, ...), \"Continuous\" (indices of factors that are numbers, not groups), \"Display\" (\"on\" (default) or \"off\").\n  tbl is the table as a cell array (Source, Sum Sq., d.f., Singular?, Mean Sq., F, Prob>F); stats has the residuals, dfe, mse, nlevels, varnames, and the fitted effect-coded coeffs (with coeffcov, termcols, grpnames, vmeans) for multcompare; terms is the term matrix.\n  Example: p = anovan(y, {g1, g2}, \"Model\", \"interaction\", \"Varnames\", {\"A\", \"B\"})",
        anovan,
    );
}

/// The residual sum of squares of y on the columns, and their rank (modified
/// Gram–Schmidt; a column that adds nothing new is skipped).
fn fit(cols: &[&Vec<f64>], y: &[f64]) -> (f64, usize, Vec<f64>) {
    let mut basis: Vec<Vec<f64>> = Vec::new();
    for c in cols {
        let mut v = (*c).clone();
        let n0 = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if n0 == 0.0 {
            continue;
        }
        for _ in 0..2 {
            for q in &basis {
                let d: f64 = q.iter().zip(&v).map(|(a, b)| a * b).sum();
                for (vi, qi) in v.iter_mut().zip(q) {
                    *vi -= d * qi;
                }
            }
        }
        let nv = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if nv > 1e-10 * n0 {
            basis.push(v.iter().map(|x| x / nv).collect());
        }
    }
    let mut r = y.to_vec();
    for q in &basis {
        let d: f64 = q.iter().zip(&r).map(|(a, b)| a * b).sum();
        for (ri, qi) in r.iter_mut().zip(q) {
            *ri -= d * qi;
        }
    }
    (r.iter().map(|x| x * x).sum(), basis.len(), r)
}

enum Factor {
    /// Level of each observation and the level names.
    Groups(Vec<usize>, Vec<String>),
    Continuous(Vec<f64>),
}

fn anovan(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let y = mat(&a, 0)?;
    let n_all = y.numel();
    let group = a.get(1).ok_or_else(|| Error::msg("anovan needs y and the grouping variables"))?;
    let raw: Vec<Value> = match group {
        Value::Cell(c) if c.data.iter().all(|v| v.text().is_some()) && c.data.len() == n_all => vec![group.clone()],
        Value::Cell(c) => c.data.clone(),
        v => {
            let m = v.to_matrix()?;
            let m = if m.rows == 1 && m.numel() == n_all { m.transpose() } else { m };
            if m.rows != n_all {
                return Err(Error::msg(format!("anovan: the group matrix needs {n_all} rows, one per value of y")));
            }
            (0..m.cols).map(|c| Value::Num(Matrix::col_vec(m.data[c * m.rows..(c + 1) * m.rows].to_vec()))).collect()
        }
    };
    let nf = raw.len();
    if nf == 0 {
        return Err(Error::msg("anovan needs at least one grouping variable"));
    }
    // options
    let mut model = Model::Order(1);
    let mut sstype = 3;
    let mut display = true;
    let mut continuous = vec![false; nf];
    let mut varnames: Vec<String> = (1..=nf).map(|k| format!("X{k}")).collect();
    let mut i = 2;
    while i < a.len() {
        let name = a[i].text().ok_or_else(|| Error::msg("anovan: expected an option name"))?.to_ascii_lowercase();
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
        match name.as_str() {
            "model" => {
                model = match v.text().map(str::to_ascii_lowercase).as_deref() {
                    Some("linear") => Model::Order(1),
                    Some("interaction") => Model::Order(2),
                    Some("full") => Model::Order(nf),
                    Some(o) => return Err(Error::msg(format!("unknown model \"{o}\"")).hint("use \"linear\", \"interaction\", \"full\", a number or a term matrix")),
                    None => {
                        let m = v.to_matrix()?;
                        if m.numel() == 1 {
                            Model::Order(m.data[0].max(1.0) as usize)
                        } else {
                            if m.cols != nf {
                                return Err(Error::msg(format!("the term matrix needs one column per factor ({nf})")));
                            }
                            Model::Terms((0..m.rows).map(|r| (0..nf).map(|c| m.get(r, c) != 0.0).collect()).collect())
                        }
                    }
                }
            }
            "sstype" => {
                sstype = v.as_scalar()? as i32;
                if !(1..=3).contains(&sstype) {
                    return Err(Error::msg("Sstype must be 1, 2 or 3"));
                }
            }
            "display" => display = v.text().is_some_and(|t| t.eq_ignore_ascii_case("on")),
            "varnames" => {
                varnames = match v {
                    Value::Cell(c) => c.data.iter().map(|e| e.as_str().map(str::to_string)).collect::<Result<_>>()?,
                    Value::Strs(s) => s.data.clone(),
                    v => vec![v.as_str()?.to_string()],
                };
                if varnames.len() != nf {
                    return Err(Error::msg(format!("Varnames needs {nf} names")));
                }
            }
            "continuous" => {
                for k in v.to_matrix()?.data {
                    let k = k as usize;
                    if k < 1 || k > nf {
                        return Err(Error::msg(format!("Continuous: factor {k} does not exist")));
                    }
                    continuous[k - 1] = true;
                }
            }
            "alpha" => {}
            _ => return Err(Error::msg(format!("unknown option \"{name}\"")).hint("the options are Model, Sstype, Varnames, Continuous, Display and Alpha")),
        }
        i += 2;
    }
    // factors, and the observations that have a value and every label
    let mut keep: Vec<bool> = y.data.iter().map(|v| !v.is_nan()).collect();
    let mut parsed = Vec::with_capacity(nf);
    for (k, g) in raw.iter().enumerate() {
        if continuous[k] {
            let m = g.to_matrix()?;
            if m.numel() != n_all {
                return Err(Error::msg(format!("factor {} has {} values but y has {n_all}", k + 1, m.numel())));
            }
            for (r, v) in m.data.iter().enumerate() {
                keep[r] &= !v.is_nan();
            }
            parsed.push(Err(m.data));
        } else {
            let (idx, names) = groups(g, n_all)?;
            for (r, v) in idx.iter().enumerate() {
                keep[r] &= v.is_some();
            }
            parsed.push(Ok((idx, names)));
        }
    }
    let rows: Vec<usize> = (0..n_all).filter(|&r| keep[r]).collect();
    let yv: Vec<f64> = rows.iter().map(|&r| y.data[r]).collect();
    let n = yv.len();
    if n < 2 {
        return Err(Error::msg(format!("anovan needs at least two observations that are not NaN, got {n}")));
    }
    let factors: Vec<Factor> = parsed
        .into_iter()
        .map(|p| match p {
            Err(v) => Factor::Continuous(rows.iter().map(|&r| v[r]).collect()),
            Ok((idx, names)) => {
                // renumber the levels that are left
                let mut map = vec![usize::MAX; names.len()];
                let mut used = Vec::new();
                for &r in &rows {
                    let g = idx[r].expect("kept rows have a group");
                    if map[g] == usize::MAX {
                        map[g] = 0;
                    }
                }
                for (g, m) in map.iter_mut().enumerate() {
                    if *m == 0 {
                        *m = used.len();
                        used.push(names[g].clone());
                    }
                }
                Factor::Groups(rows.iter().map(|&r| map[idx[r].unwrap()]).collect(), used)
            }
        })
        .collect();
    // effect-coded columns of each factor
    let main: Vec<Vec<Vec<f64>>> = factors
        .iter()
        .map(|f| match f {
            Factor::Continuous(v) => vec![v.clone()],
            Factor::Groups(idx, names) => {
                let l = names.len();
                (0..l.saturating_sub(1))
                    .map(|j| idx.iter().map(|&g| if g == j { 1.0 } else if g == l - 1 { -1.0 } else { 0.0 }).collect())
                    .collect()
            }
        })
        .collect();
    let terms: Vec<Vec<bool>> = match model {
        Model::Terms(t) => t,
        Model::Order(k) => {
            let mut t: Vec<Vec<bool>> = Vec::new();
            for order in 1..=k.min(nf) {
                for mask in (1usize..1 << nf).rev() {
                    let bits: Vec<bool> = (0..nf).map(|j| mask >> (nf - 1 - j) & 1 == 1).collect();
                    if bits.iter().filter(|&&b| b).count() == order {
                        t.push(bits);
                    }
                }
            }
            t
        }
    };
    let blocks: Vec<Vec<Vec<f64>>> = terms
        .iter()
        .map(|t| {
            let mut cols = vec![vec![1.0; n]];
            for (j, _) in t.iter().enumerate().filter(|(_, b)| **b) {
                let mut next = Vec::new();
                for c in &cols {
                    for m in &main[j] {
                        next.push(c.iter().zip(m).map(|(a, b)| a * b).collect());
                    }
                }
                cols = next;
            }
            cols
        })
        .collect();
    let nominal: Vec<usize> = blocks.iter().map(|b| b.len()).collect();
    let ones = vec![1.0; n];
    let sse_of = |include: &dyn Fn(usize) -> bool| {
        let mut cols: Vec<&Vec<f64>> = vec![&ones];
        for (t, b) in blocks.iter().enumerate() {
            if include(t) {
                cols.extend(b.iter());
            }
        }
        fit(&cols, &yv)
    };
    let nt = terms.len();
    let (sse, rank, resid) = sse_of(&|_| true);
    let contains = |big: usize, small: usize| big != small && (0..nf).all(|j| !terms[small][j] || terms[big][j]);
    let mut ss = vec![0.0; nt];
    let mut df = vec![0usize; nt];
    for t in 0..nt {
        let (without, with): (Pick, Pick) = match sstype {
            1 => (Box::new(move |u| u < t), Box::new(move |u| u <= t)),
            2 => (Box::new(move |u| u != t && !contains(u, t)), Box::new(move |u| !contains(u, t))),
            _ => (Box::new(move |u| u != t), Box::new(|_| true)),
        };
        let (s0, r0, _) = sse_of(&*without);
        let (s1, r1, _) = sse_of(&*with);
        ss[t] = (s0 - s1).max(0.0);
        df[t] = r1 - r0;
    }
    let dfe = n as f64 - rank as f64;
    let mse = sse / dfe;
    let mean = yv.iter().sum::<f64>() / n as f64;
    let sst: f64 = yv.iter().map(|v| (v - mean).powi(2)).sum();
    let names: Vec<String> = terms.iter().map(|t| (0..nf).filter(|&j| t[j]).map(|j| varnames[j].clone()).collect::<Vec<_>>().join("*")).collect();
    let fs: Vec<f64> = (0..nt).map(|t| if df[t] > 0 { ss[t] / df[t] as f64 / mse } else { f64::NAN }).collect();
    let ps: Vec<f64> = (0..nt).map(|t| if df[t] > 0 { f_upper(fs[t], df[t] as f64, dfe) } else { f64::NAN }).collect();
    let singular: Vec<bool> = (0..nt).map(|t| df[t] < nominal[t]).collect();
    if display {
        let w = names.iter().map(|s| s.len()).max().unwrap_or(0).max(6) + 2;
        let o = |v: Option<f64>| v.map(|v| format!("{:>12}", fmt_g(v))).unwrap_or_else(|| " ".repeat(12));
        let mut s = format!("{:<w$}{:>12}{:>6}{:>10}{:>12}{:>12}{:>12}\n", "Source", "Sum Sq.", "d.f.", "Singular?", "Mean Sq.", "F", "Prob>F");
        for t in 0..nt {
            let ms = ss[t] / df[t] as f64;
            s += &format!("{:<w$}{}{:>6}{:>10}{}{}{}\n", names[t], o(Some(ss[t])), df[t], singular[t] as i32, o(Some(ms)), o(Some(fs[t])), o(Some(ps[t])));
        }
        s += &format!("{:<w$}{}{:>6}{:>10}{}\n", "Error", o(Some(sse)), fmt_num(dfe), 0, o(Some(mse)));
        s += &format!("{:<w$}{}{:>6}{:>10}\n", "Total", o(Some(sst)), n - 1, 0);
        it.print(&s);
    }
    let mut out = vec![Value::Num(Matrix::col_vec(ps.clone()))];
    if nargout > 1 {
        let txt = |t: &str| Value::Char(t.to_string());
        let e = || Value::Num(Matrix::empty());
        let rows_n = nt + 3;
        let mut cols: Vec<Vec<Value>> = (0..7).map(|_| Vec::with_capacity(rows_n)).collect();
        for (c, h) in ["Source", "Sum Sq.", "d.f.", "Singular?", "Mean Sq.", "F", "Prob>F"].iter().enumerate() {
            cols[c].push(txt(h));
        }
        for t in 0..nt {
            let row = [txt(&names[t]), Value::scalar(ss[t]), Value::scalar(df[t] as f64), Value::scalar(singular[t] as i32 as f64), Value::scalar(ss[t] / df[t] as f64), Value::scalar(fs[t]), Value::scalar(ps[t])];
            for (c, v) in row.into_iter().enumerate() {
                cols[c].push(v);
            }
        }
        let err = [txt("Error"), Value::scalar(sse), Value::scalar(dfe), Value::scalar(0.0), Value::scalar(mse), e(), e()];
        let tot = [txt("Total"), Value::scalar(sst), Value::scalar(n as f64 - 1.0), Value::scalar(0.0), e(), e(), e()];
        for row in [err, tot] {
            for (c, v) in row.into_iter().enumerate() {
                cols[c].push(v);
            }
        }
        out.push(cell_val(CellArray::new(rows_n, 7, cols.into_iter().flatten().collect())));
    }
    let term_matrix = || {
        let mut m = Matrix::zeros(nt, nf);
        for t in 0..nt {
            for j in 0..nf {
                m.set(t, j, terms[t][j] as i32 as f64);
            }
        }
        m
    };
    let mut stats_extra: Vec<(String, Value)> = Vec::new();
    if nargout > 2 {
        // the fitted effect-coded coefficients and their covariance, for multcompare
        let mut design: Vec<&Vec<f64>> = vec![&ones];
        for b in &blocks {
            design.extend(b.iter());
        }
        let p = design.len();
        let x = Matrix::new(n, p, design.iter().flat_map(|c| c.iter().copied()).collect());
        let (coeffs, cov) = coefficients(&x, &yv, mse);
        let grpnames: Vec<Value> = factors
            .iter()
            .map(|f| match f {
                Factor::Groups(_, names) => text_cell(names),
                Factor::Continuous(_) => cell_val(CellArray::new(0, 0, vec![])),
            })
            .collect();
        let vmeans: Vec<f64> = factors
            .iter()
            .map(|f| match f {
                Factor::Continuous(v) => v.iter().sum::<f64>() / v.len() as f64,
                Factor::Groups(..) => f64::NAN,
            })
            .collect();
        let mut termcols = vec![1.0];
        termcols.extend(blocks.iter().map(|b| b.len() as f64));
        stats_extra = vec![
            ("coeffs".into(), Value::Num(Matrix::col_vec(coeffs))),
            ("coeffcov".into(), Value::Num(cov)),
            ("termcols".into(), Value::Num(Matrix::col_vec(termcols))),
            ("grpnames".into(), cell_val(CellArray::new(nf, 1, grpnames))),
            ("vmeans".into(), Value::Num(Matrix::col_vec(vmeans))),
        ];
    }
    if nargout > 2 {
        let nlevels: Vec<f64> = factors.iter().map(|f| match f {
            Factor::Groups(_, names) => names.len() as f64,
            Factor::Continuous(_) => 1.0,
        }).collect();
        out.push(struct_val(StructArray::scalar(vec![
            ("source".into(), Value::Char("anovan".into())),
            ("resid".into(), Value::Num(Matrix::row_vec(resid))),
            ("dfe".into(), Value::scalar(dfe)),
            ("mse".into(), Value::scalar(mse)),
            ("nlevels".into(), Value::Num(Matrix::col_vec(nlevels))),
            ("continuous".into(), Value::Num(Matrix::row_vec(continuous.iter().map(|&c| c as i32 as f64).collect()))),
            ("varnames".into(), text_cell(&varnames)),
            ("terms".into(), Value::Num(term_matrix())),
        ]
        .into_iter()
        .chain(stats_extra)
        .collect())));
    }
    if nargout > 3 {
        out.push(Value::Num(term_matrix()));
    }
    Ok(out)
}

/// Least-squares coefficients of y on the columns of x (columns that depend on others get
/// 0, as in fitlm) and their covariance mse·(X'X)⁻¹.
fn coefficients(x: &Matrix, y: &[f64], mse: f64) -> (Vec<f64>, Matrix) {
    let (n, p) = (x.rows, x.cols);
    let mut keep = super::describe::independent_columns(x);
    keep.sort_unstable();
    let k = keep.len();
    let xk = Matrix::new(n, k, keep.iter().flat_map(|&c| (0..n).map(move |r| x.get(r, c))).collect());
    let mut b = vec![0.0; p];
    let mut cov = Matrix::zeros(p, p);
    if let Ok(bk) = xk.solve(&Matrix::col_vec(y.to_vec())) {
        for (i, &c) in keep.iter().enumerate() {
            b[c] = bk.data[i];
        }
    }
    if let Ok(inv) = xk.transpose().matmul(&xk).and_then(|m| m.inv()) {
        for (i, &ci) in keep.iter().enumerate() {
            for (j, &cj) in keep.iter().enumerate() {
                cov.set(ci, cj, mse * inv.get(i, j));
            }
        }
    }
    (b, cov)
}

/// Which terms a model includes.
type Pick<'a> = Box<dyn Fn(usize) -> bool + 'a>;

enum Model {
    Order(usize),
    Terms(Vec<Vec<bool>>),
}
