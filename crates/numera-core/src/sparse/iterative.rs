//! Krylov solvers with MATLAB's interfaces: `pcg`, `gmres` (restarted, left
//! preconditioned) and `bicgstab`. A and the preconditioners may be sparse or full
//! matrices or function handles (`afun(x)` = A*x, `mfun(x)` = M\x).
//!
//! Outputs follow MATLAB: `[x, flag, relres, iter, resvec]` with flag 0 converged,
//! 1 iteration limit, 2 ill-conditioned preconditioner, 3 stagnation, 4 breakdown.
//! When the method does not converge it returns the iterate with the smallest residual.

use super::{of_value, SparseMatrix};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use std::rc::Rc;

/// The operator A.
enum Op {
    Sparse(Rc<SparseMatrix>),
    Dense(Matrix),
    Func(Rc<Function>),
}

impl Op {
    fn from_value(v: &Value, n: usize, what: &str) -> Result<Op> {
        Ok(match v {
            Value::Func(f) => Op::Func(f.clone()),
            Value::Sparse(s) => {
                check_square(s.rows, s.cols, n, what)?;
                Op::Sparse(s.clone())
            }
            v => {
                let m = v.to_matrix()?;
                check_square(m.rows, m.cols, n, what)?;
                Op::Dense(m)
            }
        })
    }
    fn apply(&self, it: &mut Interpreter, x: &[f64]) -> Result<Vec<f64>> {
        let n = x.len();
        Ok(match self {
            Op::Sparse(s) => {
                let mut y = vec![0.0; n];
                s.mul_vec(x, &mut y);
                y
            }
            Op::Dense(m) => (0..n).map(|r| (0..n).map(|c| m.data[c * n + r] * x[c]).sum()).collect(),
            Op::Func(f) => call_vec(it, f, x, "the function handle for A")?,
        })
    }
}

fn check_square(r: usize, c: usize, n: usize, what: &str) -> Result<()> {
    if r != n || c != n {
        return Err(Error::msg(format!("{what} must be {n}×{n} (b has {n} rows), got {r}×{c}")));
    }
    Ok(())
}

fn call_vec(it: &mut Interpreter, f: &Function, x: &[f64], what: &str) -> Result<Vec<f64>> {
    let out = it.call_function(f, vec![Value::Num(Matrix::col_vec(x.to_vec()))], 1)?;
    let v = out.into_iter().next().ok_or_else(|| Error::msg(format!("{what} returned nothing")))?.to_matrix()?;
    if v.numel() != x.len() {
        return Err(Error::msg(format!("{what} returned {} values for a vector of length {}", v.numel(), x.len())));
    }
    Ok(v.data)
}

/// One preconditioner factor: applying it solves M y = r.
enum Pre {
    Func(Rc<Function>),
    Diag(Vec<f64>),
    /// a sparse triangular matrix (lower or upper)
    Tri(Rc<SparseMatrix>, bool),
    Lu(Box<faer::sparse::linalg::solvers::Lu<usize, f64>>),
    Dense(Matrix),
}

impl Pre {
    fn from_value(v: &Value, n: usize) -> Result<Option<Pre>> {
        if let Value::Func(f) = v {
            return Ok(Some(Pre::Func(f.clone())));
        }
        if v.size() == (0, 0) {
            return Ok(None);
        }
        let s = of_value(v)?;
        check_square(s.rows, s.cols, n, "the preconditioner")?;
        let lower = s.triplets().iter().all(|&(r, c, _)| r >= c);
        let upper = s.triplets().iter().all(|&(r, c, _)| r <= c);
        if (0..n).any(|i| s.get(i, i) == 0.0) && (lower || upper) {
            return Err(Error::msg("the triangular preconditioner has a zero on its diagonal").hint("flag 2 in MATLAB: the preconditioner is singular"));
        }
        Ok(Some(if lower && upper {
            Pre::Diag((0..n).map(|i| s.get(i, i)).collect())
        } else if lower || upper {
            Pre::Tri(s, lower)
        } else if matches!(v, Value::Sparse(_)) {
            Pre::Lu(Box::new(s.to_faer().sp_lu().map_err(|_| Error::msg("the preconditioner is singular"))?))
        } else {
            Pre::Dense(v.to_matrix()?)
        }))
    }
    fn solve(&self, it: &mut Interpreter, r: &[f64]) -> Result<Vec<f64>> {
        use faer::linalg::solvers::Solve;
        let n = r.len();
        Ok(match self {
            Pre::Func(f) => call_vec(it, f, r, "the preconditioner function")?,
            Pre::Diag(d) => r.iter().zip(d).map(|(a, b)| a / b).collect(),
            Pre::Tri(s, lower) => tri_solve(s, *lower, r),
            Pre::Lu(lu) => {
                let mut x = faer::Mat::<f64>::from_fn(n, 1, |i, _| r[i]);
                lu.solve_in_place(x.as_mut());
                (0..n).map(|i| x[(i, 0)]).collect()
            }
            Pre::Dense(m) => m.solve(&Matrix::col_vec(r.to_vec()))?.data,
        })
    }
}

/// Solve with a sparse triangular matrix (CSC).
fn tri_solve(s: &SparseMatrix, lower: bool, r: &[f64]) -> Vec<f64> {
    let n = r.len();
    let mut x = r.to_vec();
    let cols: Box<dyn Iterator<Item = usize>> = if lower { Box::new(0..n) } else { Box::new((0..n).rev()) };
    for c in cols {
        let d = s.get(c, c);
        x[c] /= d;
        let xc = x[c];
        for k in s.colptr[c]..s.colptr[c + 1] {
            let row = s.rowind[k];
            if (lower && row > c) || (!lower && row < c) {
                x[row] -= s.vals[k] * xc;
            }
        }
    }
    x
}

/// M = M1*M2: apply M \ r = M2 \ (M1 \ r).
struct Precond(Option<Pre>, Option<Pre>);

impl Precond {
    fn solve(&self, it: &mut Interpreter, r: &[f64]) -> Result<Vec<f64>> {
        let mut y = r.to_vec();
        if let Some(p) = &self.0 {
            y = p.solve(it, &y)?;
        }
        if let Some(p) = &self.1 {
            y = p.solve(it, &y)?;
        }
        Ok(y)
    }
    fn is_identity(&self) -> bool {
        self.0.is_none() && self.1.is_none()
    }
}

fn norm(x: &[f64]) -> f64 {
    x.iter().map(|v| v * v).sum::<f64>().sqrt()
}
fn dot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y).map(|(a, b)| a * b).sum()
}

/// `[]` or a missing argument.
fn given(a: &[Value], i: usize) -> Option<&Value> {
    a.get(i).filter(|v| !(matches!(v, Value::Num(m) if m.is_empty())))
}

struct Common {
    op: Op,
    b: Vec<f64>,
    tol: f64,
    pre: Precond,
    x0: Vec<f64>,
}

fn common(a: &[Value], name: &str, tol_at: usize, pre_at: usize) -> Result<Common> {
    let bm = a.get(1).ok_or_else(|| Error::msg(format!("{name}(A, b, …) needs a right-hand side b")))?.to_matrix()?;
    if bm.cols != 1 {
        return Err(Error::msg(format!("{name}: b must be a column vector, got {}×{}", bm.rows, bm.cols)));
    }
    let n = bm.rows;
    let op = Op::from_value(&a[0], n, "A")?;
    let tol = match given(a, tol_at) {
        Some(v) => v.as_scalar()?,
        None => 1e-6,
    };
    let m1 = match given(a, pre_at) {
        Some(v) => Pre::from_value(v, n)?,
        None => None,
    };
    let m2 = match given(a, pre_at + 1) {
        Some(v) => Pre::from_value(v, n)?,
        None => None,
    };
    let x0 = match given(a, pre_at + 2) {
        Some(v) => {
            let x = v.to_matrix()?;
            if x.numel() != n {
                return Err(Error::msg(format!("{name}: x0 must have {n} elements, got {}", x.numel())));
            }
            x.data
        }
        None => vec![0.0; n],
    };
    if a.len() > pre_at + 3 {
        return Err(Error::msg(format!("{name}: too many arguments")).hint("extra parameters for afun are not supported; capture them in an anonymous function, e.g. @(x) afun(x, p)"));
    }
    Ok(Common { op, b: bm.data, tol, pre: Precond(m1, m2), x0 })
}

fn maxit_arg(a: &[Value], i: usize, default: usize) -> Result<usize> {
    Ok(match given(a, i) {
        Some(v) => v.as_scalar()?.max(1.0) as usize,
        None => default,
    })
}

/// The outputs, with MATLAB's message when x is the only output and it did not converge.
#[allow(clippy::too_many_arguments)]
fn outputs(it: &mut Interpreter, name: &str, nargout: usize, x: Vec<f64>, flag: u8, relres: f64, iter: Value, resvec: Vec<f64>, tol: f64) -> Result<Vec<Value>> {
    if nargout < 2 && flag != 0 {
        let why = match flag {
            1 => "the maximum number of iterations was reached",
            2 => "the system involving the preconditioner was ill conditioned",
            3 => "the method stagnated",
            _ => "a scalar quantity became too small or too large to continue computing",
        };
        it.print(&format!(
            "warning: {name} stopped without converging to the desired tolerance {} because {why}.\n  The iterate returned has relative residual {:.2e}.\n",
            crate::value::fmt_num(tol),
            relres
        ));
    }
    Ok(vec![
        Value::Num(Matrix::col_vec(x)),
        Value::scalar(flag as f64),
        Value::scalar(relres),
        iter,
        Value::Num(Matrix::col_vec(resvec)),
    ])
}

fn residual(it: &mut Interpreter, op: &Op, b: &[f64], x: &[f64]) -> Result<Vec<f64>> {
    let ax = op.apply(it, x)?;
    Ok(b.iter().zip(&ax).map(|(b, a)| b - a).collect())
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "pcg",
        "x = pcg(A, b, tol, maxit, M1, M2, x0) — preconditioned conjugate gradients for symmetric positive definite A (sparse, full or a function handle afun(x) = A*x).\n  Defaults: tol 1e-6, maxit min(n, 20), no preconditioner (M = M1*M2, or a function mfun(x) = M\\x), x0 zeros. Use [] to skip an argument.\n  [x, flag, relres, iter, resvec] = pcg(…): flag 0 converged, 1 too many iterations, 3 stagnated, 4 breakdown (A not positive definite?).\n  e.g. L = ichol(A); x = pcg(A, b, 1e-8, 200, L, L')",
        |it, a, nargout| pcg(it, &a, nargout),
    );
    it.register(
        "bicgstab",
        "x = bicgstab(A, b, tol, maxit, M1, M2, x0) — biconjugate gradients stabilized for square non-symmetric A (sparse, full or a function handle).\n  Same arguments and outputs as pcg; iter can be a half step (x was taken half way through an iteration).\n  e.g. [L, U] = ilu(A); [x, flag] = bicgstab(A, b, 1e-8, 100, L, U)",
        |it, a, nargout| bicgstab(it, &a, nargout),
    );
    it.register(
        "gmres",
        "x = gmres(A, b, restart, tol, maxit, M1, M2, x0) — restarted GMRES for square non-symmetric A (sparse, full or a function handle).\n  restart [] means no restarts (maxit then counts all iterations, default min(n, 10)); otherwise maxit counts outer cycles (default min(ceil(n/restart), 10)).\n  Left preconditioning: convergence is measured on M\\(b - A*x). [x, flag, relres, iter, resvec] = gmres(…) with iter = [outer inner].",
        |it, a, nargout| gmres(it, &a, nargout),
    );
}

fn pcg(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let Common { op, b, tol, pre, x0 } = common(a, "pcg", 2, 4)?;
    let n = b.len();
    let maxit = maxit_arg(a, 3, n.min(20))?;
    let n2b = norm(&b);
    if n2b == 0.0 {
        return outputs(it, "pcg", nargout, vec![0.0; n], 0, 0.0, Value::scalar(0.0), vec![0.0], tol);
    }
    let tolb = tol * n2b;
    let mut x = x0;
    let mut r = residual(it, &op, &b, &x)?;
    let mut normr = norm(&r);
    let mut resvec = vec![normr];
    if normr <= tolb {
        return outputs(it, "pcg", nargout, x, 0, normr / n2b, Value::scalar(0.0), resvec, tol);
    }
    let (mut xmin, mut normrmin, mut imin) = (x.clone(), normr, 0usize);
    let mut p = vec![0.0; n];
    let mut rho_old = 1.0;
    let mut flag = 1u8;
    let mut iter = maxit;
    let mut stag = 0;
    for i in 1..=maxit {
        let z = pre.solve(it, &r)?;
        if z.iter().any(|v| !v.is_finite()) {
            flag = 2;
            iter = i;
            break;
        }
        let rho = dot(&r, &z);
        if rho == 0.0 || !rho.is_finite() {
            flag = 4;
            iter = i;
            break;
        }
        if i == 1 {
            p.copy_from_slice(&z);
        } else {
            let beta = rho / rho_old;
            for k in 0..n {
                p[k] = z[k] + beta * p[k];
            }
        }
        let q = op.apply(it, &p)?;
        let pq = dot(&p, &q);
        if pq <= 0.0 || !pq.is_finite() {
            flag = 4;
            iter = i;
            break;
        }
        let alpha = rho / pq;
        if (alpha * norm(&p)).abs() < f64::EPSILON * norm(&x) {
            stag += 1;
        } else {
            stag = 0;
        }
        for k in 0..n {
            x[k] += alpha * p[k];
            r[k] -= alpha * q[k];
        }
        normr = norm(&r);
        resvec.push(normr);
        if normr < normrmin {
            (xmin, normrmin, imin) = (x.clone(), normr, i);
        }
        if normr <= tolb {
            // confirm with the true residual
            let rt = residual(it, &op, &b, &x)?;
            if norm(&rt) <= tolb {
                return outputs(it, "pcg", nargout, x, 0, norm(&rt) / n2b, Value::scalar(i as f64), resvec, tol);
            }
            r = rt;
        }
        if stag >= 3 {
            flag = 3;
            iter = i;
            break;
        }
        rho_old = rho;
    }
    let _ = iter;
    let rel = norm(&residual(it, &op, &b, &xmin)?) / n2b;
    outputs(it, "pcg", nargout, xmin, flag, rel, Value::scalar(imin as f64), resvec, tol)
}

fn bicgstab(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let Common { op, b, tol, pre, x0 } = common(a, "bicgstab", 2, 4)?;
    let n = b.len();
    let maxit = maxit_arg(a, 3, n.min(20))?;
    let n2b = norm(&b);
    if n2b == 0.0 {
        return outputs(it, "bicgstab", nargout, vec![0.0; n], 0, 0.0, Value::scalar(0.0), vec![0.0], tol);
    }
    let tolb = tol * n2b;
    let mut x = x0;
    let mut r = residual(it, &op, &b, &x)?;
    let mut normr = norm(&r);
    let mut resvec = vec![normr];
    if normr <= tolb {
        return outputs(it, "bicgstab", nargout, x, 0, normr / n2b, Value::scalar(0.0), resvec, tol);
    }
    let rt = r.clone();
    let (mut xmin, mut normrmin, mut imin) = (x.clone(), normr, 0.0f64);
    let (mut rho, mut alpha, mut omega) = (1.0, 1.0, 1.0);
    let mut p = vec![0.0; n];
    let mut v = vec![0.0; n];
    let mut flag = 1u8;
    for i in 1..=maxit {
        let rho1 = dot(&rt, &r);
        if rho1 == 0.0 || !rho1.is_finite() {
            flag = 4;
            break;
        }
        if i == 1 {
            p.copy_from_slice(&r);
        } else {
            let beta = (rho1 / rho) * (alpha / omega);
            if beta == 0.0 || !beta.is_finite() {
                flag = 4;
                break;
            }
            for k in 0..n {
                p[k] = r[k] + beta * (p[k] - omega * v[k]);
            }
        }
        let ph = pre.solve(it, &p)?;
        if ph.iter().any(|v| !v.is_finite()) {
            flag = 2;
            break;
        }
        v = op.apply(it, &ph)?;
        let rtv = dot(&rt, &v);
        if rtv == 0.0 || !rtv.is_finite() {
            flag = 4;
            break;
        }
        alpha = rho1 / rtv;
        let s: Vec<f64> = (0..n).map(|k| r[k] - alpha * v[k]).collect();
        let xhalf: Vec<f64> = (0..n).map(|k| x[k] + alpha * ph[k]).collect();
        let norms = norm(&s);
        resvec.push(norms);
        if norms < normrmin {
            (xmin, normrmin, imin) = (xhalf.clone(), norms, i as f64 - 0.5);
        }
        if norms <= tolb {
            let rr = norm(&residual(it, &op, &b, &xhalf)?);
            if rr <= tolb {
                return outputs(it, "bicgstab", nargout, xhalf, 0, rr / n2b, Value::scalar(i as f64 - 0.5), resvec, tol);
            }
        }
        let sh = pre.solve(it, &s)?;
        let t = op.apply(it, &sh)?;
        let tt = dot(&t, &t);
        if tt == 0.0 || !tt.is_finite() {
            flag = 4;
            break;
        }
        omega = dot(&t, &s) / tt;
        for k in 0..n {
            x[k] = xhalf[k] + omega * sh[k];
            r[k] = s[k] - omega * t[k];
        }
        normr = norm(&r);
        resvec.push(normr);
        if normr < normrmin {
            (xmin, normrmin, imin) = (x.clone(), normr, i as f64);
        }
        if normr <= tolb {
            let rr = norm(&residual(it, &op, &b, &x)?);
            if rr <= tolb {
                return outputs(it, "bicgstab", nargout, x, 0, rr / n2b, Value::scalar(i as f64), resvec, tol);
            }
        }
        if omega == 0.0 {
            flag = 4;
            break;
        }
        rho = rho1;
    }
    let rel = norm(&residual(it, &op, &b, &xmin)?) / n2b;
    outputs(it, "bicgstab", nargout, xmin, flag, rel, Value::scalar(imin), resvec, tol)
}

fn gmres(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let Common { op, b, tol, pre, x0 } = common(a, "gmres", 3, 5)?;
    let n = b.len();
    let restart = match given(a, 2) {
        Some(v) => Some((v.as_scalar()?.max(1.0) as usize).min(n.max(1))),
        None => None,
    };
    let (inner, outer) = match restart {
        Some(m) if m < n => (m, maxit_arg(a, 4, n.div_ceil(m).min(10))?),
        _ => (maxit_arg(a, 4, n.min(10))?.min(n.max(1)), 1),
    };
    let n2b = norm(&b);
    if n2b == 0.0 {
        return outputs(it, "gmres", nargout, vec![0.0; n], 0, 0.0, Value::Num(Matrix::row_vec(vec![0.0, 0.0])), vec![0.0], tol);
    }
    let mb = pre.solve(it, &b)?;
    let n2mb = norm(&mb);
    let tolb = tol * if pre.is_identity() { n2b } else { n2mb };
    let mut x = x0;
    let r0 = residual(it, &op, &b, &x)?;
    let mut z = pre.solve(it, &r0)?;
    let mut beta = norm(&z);
    let mut resvec = vec![beta];
    if beta <= tolb {
        let rel = norm(&residual(it, &op, &b, &x)?) / n2b;
        return outputs(it, "gmres", nargout, x, 0, rel, Value::Num(Matrix::row_vec(vec![0.0, 0.0])), resvec, tol);
    }
    let mut flag = 1u8;
    let (mut last_outer, mut last_inner) = (0usize, 0usize);
    'outer: for o in 1..=outer {
        let mut v: Vec<Vec<f64>> = vec![z.iter().map(|x| x / beta).collect()];
        let mut h = vec![vec![0.0; inner]; inner + 1];
        let (mut cs, mut sn) = (vec![0.0; inner], vec![0.0; inner]);
        let mut g = vec![0.0; inner + 1];
        g[0] = beta;
        let mut k_used = 0;
        let mut converged = false;
        for j in 0..inner {
            let av = op.apply(it, &v[j])?;
            let mut w = pre.solve(it, &av)?;
            if w.iter().any(|x| !x.is_finite()) {
                flag = 2;
                break 'outer;
            }
            for (i, vi) in v.iter().enumerate().take(j + 1) {
                h[i][j] = dot(&w, vi);
                for k in 0..n {
                    w[k] -= h[i][j] * vi[k];
                }
            }
            h[j + 1][j] = norm(&w);
            for i in 0..j {
                let t = cs[i] * h[i][j] + sn[i] * h[i + 1][j];
                h[i + 1][j] = -sn[i] * h[i][j] + cs[i] * h[i + 1][j];
                h[i][j] = t;
            }
            let (hjj, hj1) = (h[j][j], h[j + 1][j]);
            let rr = hjj.hypot(hj1);
            if rr == 0.0 {
                flag = 4;
                k_used = j;
                break;
            }
            cs[j] = hjj / rr;
            sn[j] = hj1 / rr;
            h[j][j] = rr;
            h[j + 1][j] = 0.0;
            g[j + 1] = -sn[j] * g[j];
            g[j] *= cs[j];
            k_used = j + 1;
            last_inner = j + 1;
            last_outer = o;
            let res = g[j + 1].abs();
            resvec.push(res);
            let lucky = hj1 <= f64::EPSILON * rr;
            if res <= tolb || lucky {
                converged = true;
                break;
            }
            if j + 1 < inner {
                v.push(w.iter().map(|x| x / hj1).collect());
            }
        }
        // x += V y with H y = g (upper triangular)
        let mut y = vec![0.0; k_used];
        for i in (0..k_used).rev() {
            let s: f64 = (i + 1..k_used).map(|k| h[i][k] * y[k]).sum();
            y[i] = (g[i] - s) / h[i][i];
        }
        for (i, yi) in y.iter().enumerate() {
            for k in 0..n {
                x[k] += yi * v[i][k];
            }
        }
        let rk = residual(it, &op, &b, &x)?;
        z = pre.solve(it, &rk)?;
        beta = norm(&z);
        if beta <= tolb || (converged && beta <= tolb * (1.0 + 1e-8)) {
            flag = 0;
            break;
        }
        if flag == 4 {
            break;
        }
    }
    let rel = norm(&residual(it, &op, &b, &x)?) / n2b;
    outputs(it, "gmres", nargout, x, flag, rel, Value::Num(Matrix::row_vec(vec![last_outer as f64, last_inner as f64])), resvec, tol)
}
