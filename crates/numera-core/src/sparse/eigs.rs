//! A few eigenvalues (`eigs`) or singular values (`svds`) of a large, usually sparse
//! matrix: symmetric ones by thick-restart Lanczos ([`lanczos`]), others by faer's Krylov–Schur
//! method (`faer::matrix_free::eigen`), both with a shift-invert fallback for clustered ends.
//!
//! `eigs` finds the eigenvalues of largest magnitude of an operator: A itself, the
//! shift-inverted (A - σI)⁻¹ (through a sparse LU) for eigenvalues nearest σ and for
//! "smallestabs", or A shifted by a bound on its spectrum for "largestreal" /
//! "smallestreal". Small matrices (n ≤ 64) use the full eigendecomposition.

use super::{of_value, SparseMatrix};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
use faer::linalg::solvers::Solve;
use faer::matrix_free::eigen::{partial_eigen, partial_eigen_scratch, PartialEigenParams};
use faer::matrix_free::{BiLinOp, LinOp};
use faer::{c64, Col, Mat, MatMut, MatRef, Par};

/// Below this size the full decomposition is used.
const DENSE_MAX: usize = 64;

/// CSC parts without `Rc` / `OnceCell`, so the operator is `Sync` as faer requires.
#[derive(Debug, Clone)]
struct Csc {
    rows: usize,
    cols: usize,
    colptr: Vec<usize>,
    rowind: Vec<usize>,
    vals: Vec<f64>,
}

impl Csc {
    fn of(s: &SparseMatrix) -> Csc {
        Csc { rows: s.rows, cols: s.cols, colptr: s.colptr.clone(), rowind: s.rowind.clone(), vals: s.vals.clone() }
    }
    fn mul(&self, x: MatRef<'_, f64>, mut y: MatMut<'_, f64>, shift: f64) {
        for j in 0..x.ncols() {
            for r in 0..self.rows {
                y[(r, j)] = if r < self.cols { shift * x[(r, j)] } else { 0.0 };
            }
            for c in 0..self.cols {
                let xv = x[(c, j)];
                if xv != 0.0 {
                    for k in self.colptr[c]..self.colptr[c + 1] {
                        y[(self.rowind[k], j)] += self.vals[k] * xv;
                    }
                }
            }
        }
    }
    fn tmul(&self, x: MatRef<'_, f64>, mut y: MatMut<'_, f64>) {
        for j in 0..x.ncols() {
            for c in 0..self.cols {
                y[(c, j)] = (self.colptr[c]..self.colptr[c + 1]).map(|k| self.vals[k] * x[(self.rowind[k], j)]).sum();
            }
        }
    }
}

#[derive(Debug)]
enum Kind {
    /// y = A x + shift x
    Mul(Csc, f64),
    /// y = (A - σI)⁻¹ x
    Inv(Box<faer::sparse::linalg::solvers::Lu<usize, f64>>, usize),
}

#[derive(Debug)]
struct Op(Kind);

impl LinOp<f64> for Op {
    fn apply_scratch(&self, _: usize, _: Par) -> StackReq {
        StackReq::EMPTY
    }
    fn nrows(&self) -> usize {
        match &self.0 {
            Kind::Mul(a, _) => a.rows,
            Kind::Inv(_, n) => *n,
        }
    }
    fn ncols(&self) -> usize {
        match &self.0 {
            Kind::Mul(a, _) => a.cols,
            Kind::Inv(_, n) => *n,
        }
    }
    fn apply(&self, mut out: MatMut<'_, f64>, rhs: MatRef<'_, f64>, _: Par, _: &mut MemStack) {
        match &self.0 {
            Kind::Mul(a, s) => a.mul(rhs, out, *s),
            Kind::Inv(lu, _) => {
                out.copy_from(rhs);
                lu.solve_in_place(out.as_mut());
            }
        }
    }
    fn conj_apply(&self, out: MatMut<'_, f64>, rhs: MatRef<'_, f64>, par: Par, stack: &mut MemStack) {
        self.apply(out, rhs, par, stack)
    }
}

impl BiLinOp<f64> for Op {
    fn transpose_apply_scratch(&self, _: usize, _: Par) -> StackReq {
        StackReq::EMPTY
    }
    fn transpose_apply(&self, out: MatMut<'_, f64>, rhs: MatRef<'_, f64>, _: Par, _: &mut MemStack) {
        match &self.0 {
            Kind::Mul(a, _) => a.tmul(rhs, out),
            Kind::Inv(..) => unreachable!("svds uses A itself"),
        }
    }
    fn adjoint_apply(&self, out: MatMut<'_, f64>, rhs: MatRef<'_, f64>, par: Par, stack: &mut MemStack) {
        self.transpose_apply(out, rhs, par, stack)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sel {
    LargestAbs,
    SmallestAbs,
    LargestReal,
    SmallestReal,
    Sigma(f64),
}

fn sel_arg(v: &Value) -> Result<Sel> {
    if let Some(t) = v.text() {
        return Ok(match t.to_ascii_lowercase().as_str() {
            "largestabs" | "lm" => Sel::LargestAbs,
            "smallestabs" | "sm" => Sel::SmallestAbs,
            "largestreal" | "lr" | "la" | "largestalgebraic" => Sel::LargestReal,
            "smallestreal" | "sr" | "sa" | "smallestalgebraic" => Sel::SmallestReal,
            other => return Err(Error::msg(format!("eigs: unknown sigma \"{other}\"")).hint("use \"largestabs\", \"smallestabs\", \"largestreal\", \"smallestreal\" or a number")),
        });
    }
    Ok(Sel::Sigma(v.as_scalar()?))
}

struct Settings {
    tol: f64,
    maxit: usize,
    p: usize,
    /// "IsFunctionSymmetric" (function handles), "IsSymmetricDefinite" (B)
    fn_sym: bool,
    b_spd: Option<bool>,
}

fn settings(a: &[Value]) -> Result<Settings> {
    let mut s = Settings { tol: 1e-13, maxit: 300, p: 0, fn_sym: false, b_spd: None };
    let mut set = |name: &str, v: &Value| -> Result<()> {
        match name.to_ascii_lowercase().as_str() {
            "tolerance" | "tol" => s.tol = v.as_scalar()?,
            "maxiterations" | "maxit" => s.maxit = v.as_scalar()? as usize,
            "subspacedimension" | "p" => s.p = v.as_scalar()? as usize,
            "isfunctionsymmetric" | "issym" => s.fn_sym = v.is_true(),
            "issymmetricdefinite" => s.b_spd = Some(v.is_true()),
            "display" | "disp" | "startvector" | "v0" | "fail" | "failurehandling" => {}
            other => return Err(Error::msg(format!("eigs: unknown option \"{other}\"")).hint("options: Tolerance, MaxIterations, SubspaceDimension")),
        }
        Ok(())
    };
    let mut i = 0;
    while i < a.len() {
        match &a[i] {
            Value::Struct(st) if st.numel() == 1 => {
                for (k, f) in st.fields.iter().enumerate() {
                    let v = &st.elems[0][k];
                    if v.size() != (0, 0) {
                        set(f, v)?;
                    }
                }
                i += 1;
            }
            v if v.text().is_some() => {
                let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("eigs: option \"{}\" needs a value", v.text().unwrap_or_default())))?;
                set(v.text().unwrap_or_default(), val)?;
                i += 2;
            }
            _ => return Err(Error::msg("eigs: options are an opts struct or name–value pairs")),
        }
    }
    Ok(s)
}

/// A fixed start vector (results are reproducible).
fn start(n: usize) -> Col<f64> {
    start_seeded(n, 0x9E37_79B9_7F4A_7C15)
}

fn start_seeded(n: usize, seed: u64) -> Col<f64> {
    let mut x = seed;
    let mut v = Col::<f64>::from_fn(n, |_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    });
    let nrm = v.norm_l2();
    v /= nrm;
    v
}

/// An estimate of ‖op‖ from a few power steps (faer's tolerance is an absolute residual).
fn op_norm(op: &Op, n: usize) -> f64 {
    let v = start(n);
    let mut x = Mat::<f64>::from_fn(n, 1, |i, _| v[i]);
    let mut y = Mat::<f64>::zeros(n, 1);
    let mut est = 0.0f64;
    let mut mem = MemBuffer::new(StackReq::EMPTY);
    for _ in 0..8 {
        op.apply(y.as_mut(), x.as_ref(), Par::Seq, MemStack::new(&mut mem));
        let ny = y.norm_l2();
        let nx = x.norm_l2();
        if ny == 0.0 || nx == 0.0 {
            break;
        }
        est = est.max(ny / nx);
        x.copy_from(&y);
        x /= ny;
    }
    est.max(1e-300)
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn axpy(y: &mut [f64], a: f64, x: &[f64]) {
    y.iter_mut().zip(x).for_each(|(y, x)| *y += a * x);
}

/// Settings of one [`lanczos`] run.
struct Lanczos {
    /// pairs wanted
    want: usize,
    /// starting subspace dimension, and how far it may grow when convergence stalls
    max_dim: usize,
    m_cap: usize,
    /// stop when stalled at m_cap (another method follows) instead of going on to maxit
    give_up: bool,
    /// residual tolerance ‖op x − μ x‖
    tol: f64,
    maxit: usize,
    /// for the vectors that replace a broken-down Krylov sequence
    seed: u64,
}

/// Thick-restart Lanczos (Wu & Simon) for a symmetric operator: the `want` eigenpairs of
/// largest |μ| whose residual ‖op x − μ x‖ is at most `tol`, largest |μ| first.
///
/// faer's `partial_self_adjoint_eigen` is not used: its re-orthogonalization repeats until each
/// projection is below max(j, 8)·ε·‖w‖, which rounding in a dot product of length n (about
/// √n·ε·‖w‖) may never allow, so from n ≈ 1000 it can loop forever (a 1200×1200 tridiagonal
/// matrix did). Here every new vector is orthogonalized against all the others in exactly two
/// classical Gram–Schmidt passes, which is enough, and always ends.
fn lanczos(op: &Op, n: usize, v0: &[f64], lz: Lanczos) -> (Vec<f64>, Vec<Vec<f64>>) {
    let Lanczos { want, max_dim, m_cap, give_up, tol, maxit, seed } = lz;
    let mut m = max_dim.max(want + 2).min(n);
    // the subspace may grow to m_cap, but never past n or 400 MB (n·m numbers)
    let m_cap = m_cap.min(n).min((50_000_000 / n).max(m)).max(m);
    let (mut best, mut since) = (f64::INFINITY, 0usize);
    let mut mem = MemBuffer::new(StackReq::EMPTY);
    let mut y = Mat::<f64>::zeros(n, 1);
    let mut apply = |x: &[f64]| -> Vec<f64> {
        let x = MatRef::from_column_major_slice(x, n, 1);
        op.apply(y.as_mut(), x, Par::Seq, MemStack::new(&mut mem));
        (0..n).map(|i| y[(i, 0)]).collect()
    };
    let orthogonalize = |w: &mut [f64], v: &[Vec<f64>], h: &mut [f64]| {
        for _ in 0..2 {
            for (i, q) in v.iter().enumerate() {
                let r = dot(q, w);
                h[i] += r;
                axpy(w, -r, q);
            }
        }
    };
    let nv = dot(v0, v0).sqrt();
    let mut v: Vec<Vec<f64>> = vec![v0.iter().map(|x| x / nv).collect()];
    let mut t = vec![vec![0.0; m]; m];
    let (mut l, mut scale) = (0usize, 0.0f64);
    for restart in 0..=maxit {
        let mut beta = 0.0;
        for j in l..m {
            let mut w = apply(&v[j]);
            scale = scale.max(dot(&w, &w).sqrt());
            let mut h = vec![0.0; j + 1];
            orthogonalize(&mut w, &v[..=j], &mut h);
            // the kept Ritz vectors (below l) couple only to v[l], through the old residual
            for (i, &hi) in h.iter().enumerate() {
                if i >= l || j == l {
                    t[i][j] = hi;
                    t[j][i] = hi;
                }
            }
            beta = dot(&w, &w).sqrt();
            if beta <= 1e-13 * scale.max(1e-300) {
                // an invariant subspace: go on with a new direction, coupled by 0
                let r = start_seeded(n, seed ^ (restart * m + j + 1) as u64);
                w = r.iter().copied().collect();
                let mut dump = vec![0.0; j + 1];
                orthogonalize(&mut w, &v[..=j], &mut dump);
                let nw = dot(&w, &w).sqrt();
                w.iter_mut().for_each(|x| *x /= nw);
                beta = 0.0;
            } else {
                w.iter_mut().for_each(|x| *x /= beta);
            }
            if v.len() > j + 1 {
                v[j + 1] = w;
            } else {
                v.push(w);
            }
        }
        let tm = Mat::<f64>::from_fn(m, m, |i, j| t[i][j]);
        let Ok(e) = tm.self_adjoint_eigen(faer::Side::Lower) else { break };
        let mut ord: Vec<usize> = (0..m).collect();
        ord.sort_by(|&a, &b| e.S()[b].abs().total_cmp(&e.S()[a].abs()));
        let res = |i: usize| (beta * e.U()[(m - 1, i)]).abs();
        let ritz = |i: usize| -> Vec<f64> {
            let mut x = vec![0.0; n];
            for (j, q) in v.iter().enumerate().take(m) {
                axpy(&mut x, e.U()[(j, i)], q);
            }
            x
        };
        let nconv = ord.iter().take(want).take_while(|&&i| res(i) <= tol).count();
        // stalled with no room to grow: when asked, stop here (another method follows)
        let stalled = give_up && since >= 10 && m >= m_cap;
        if nconv == want || restart == maxit || stalled {
            // only the leading converged ones: an unconverged pair before a converged one would
            // leave a gap (a missing eigenvalue) in the answer
            let keep: Vec<usize> = ord[..nconv].to_vec();
            return (keep.iter().map(|&i| e.S()[i]).collect(), keep.iter().map(|&i| ritz(i)).collect());
        }
        // keep the best Ritz vectors and the residual direction, and extend from there. When
        // the wanted residuals stop falling (clustered eigenvalues: the gaps are tiny against
        // the spread), a restarted space of this size converges too slowly, so it doubles.
        let worst = ord.iter().take(want).map(|&i| res(i)).fold(0.0, f64::max);
        if worst < 0.1 * best {
            (best, since) = (worst, 0);
        } else {
            since += 1;
        }
        let keep = want + (m - want) / 2;
        let m_new = if since >= 5 && m < m_cap { (2 * m).min(m_cap) } else { m };
        if m_new != m {
            since = 0;
        }
        let mut nv: Vec<Vec<f64>> = ord[..keep].iter().map(|&i| ritz(i)).collect();
        nv.push(v[m].clone());
        let beta_res: Vec<f64> = ord[..keep].iter().map(|&i| beta * e.U()[(m - 1, i)]).collect();
        let thetas: Vec<f64> = ord[..keep].iter().map(|&i| e.S()[i]).collect();
        m = m_new;
        t = vec![vec![0.0; m]; m];
        for k in 0..keep {
            t[k][k] = thetas[k];
            t[k][keep] = beta_res[k];
            t[keep][k] = t[k][keep];
        }
        v = nv;
        l = keep;
    }
    (vec![], vec![])
}

/// Gershgorin bounds on the real parts of the eigenvalues.
fn gershgorin(s: &SparseMatrix) -> (f64, f64) {
    let n = s.rows;
    let mut diag = vec![0.0; n];
    let mut rad = vec![0.0; n];
    for (r, c, v) in s.triplets() {
        if r == c {
            diag[r] = v;
        } else {
            rad[r] += v.abs();
        }
    }
    let lo = (0..n).map(|i| diag[i] - rad[i]).fold(f64::INFINITY, f64::min);
    let hi = (0..n).map(|i| diag[i] + rad[i]).fold(f64::NEG_INFINITY, f64::max);
    (lo, hi)
}

/// A bound on the spectral radius: the largest absolute column sum.
fn norm1(s: &SparseMatrix) -> f64 {
    (0..s.cols).map(|c| s.vals[s.colptr[c]..s.colptr[c + 1]].iter().map(|v| v.abs()).sum::<f64>()).fold(0.0, f64::max)
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "eigs",
        "d = eigs(A) — the 6 eigenvalues of largest magnitude of a (sparse) square matrix; eigs(A, k) — k of them.\n  eigs(A, k, sigma): sigma \"largestabs\" (default), \"smallestabs\", \"largestreal\", \"smallestreal\", or a number (eigenvalues nearest it, by shift-invert).\n  [V, D] = eigs(…) gives eigenvectors, A*V = V*D; [V, D, flag] with flag 0 when all k converged. Options: eigs(…, \"Tolerance\", 1e-10, \"MaxIterations\", 300, \"SubspaceDimension\", p) or an opts struct.\n  Symmetric A: thick-restart Lanczos; others: Krylov–Schur (faer). Where eigenvalues cluster at an end of the spectrum, shift-invert just beyond it (non-symmetric A: when the eigenvalues found there are real).\n  Matrices up to 64×64 use the full eig.\n  Complex A (sparse or full, a complex sigma too) works through its real form [Re −Im; Im Re].",
        eigs,
    );
    it.register(
        "svds",
        "s = svds(A) — the 6 largest singular values of a (sparse) matrix; svds(A, k) — k of them; svds(A, k, \"smallest\").\n  [U, S, V] = svds(…) gives singular vectors, A*V = U*S. Krylov–Schur (faer) on A and A'; \"smallest\" and small matrices use the full SVD.",
        svds,
    );
}

fn eigs(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let av = a.first().ok_or_else(|| Error::msg("eigs needs a matrix"))?;
    let has_b = a.get(1).is_some_and(|v| v.text().is_none() && !matches!(v, Value::Struct(_)) && matches!(v.size(), (r, c) if r * c > 1));
    if matches!(av, Value::Func(_)) || has_b {
        return eigs_more(it, a, nargout);
    }
    let s = of_value(av)?;
    let n = s.rows;
    if s.cols != n {
        return Err(Error::msg(format!("eigs needs a square matrix, got {}×{}", s.rows, s.cols)));
    }
    if n == 0 {
        // no eigenvalues: d = eigs([]) is [], [V, D, flag] = eigs([]) gives [], [] and 0
        let e = Value::Num(Matrix::zeros(0, 0));
        return Ok(match nargout {
            0 | 1 => vec![e],
            2 => vec![e.clone(), e],
            _ => vec![e.clone(), e, Value::scalar(0.0)],
        });
    }
    let k = match a.get(1) {
        Some(v) if v.text().is_none() && v.size() != (0, 0) => v.as_scalar()? as usize,
        _ => 6,
    }
    .min(n);
    let sel = match a.get(2) {
        Some(v) if v.size() != (0, 0) || v.text().is_some() => sel_arg(v)?,
        _ => Sel::LargestAbs,
    };
    let opts = settings(if a.len() > 3 { &a[3..] } else { &[] })?;
    let symmetric = s.is_symmetric();
    let (vals, vecs_re, vecs_im) = if n <= DENSE_MAX || k >= n.saturating_sub(1) {
        dense_eigs(&s, symmetric)?
    } else {
        krylov_eigs(&s, k, sel, symmetric, &opts)?
    };
    eigs_out(vals, vecs_re, vecs_im, k, sel, n, nargout)
}

/// Order the pairs best first, keep k and build [V, D, flag] (or d).
fn eigs_out(mut vals: Vec<(f64, f64)>, vecs_re: Matrix, vecs_im: Matrix, k: usize, sel: Sel, n: usize, nargout: usize) -> Result<Vec<Value>> {
    // order: best first, then keep k
    let key = |&(re, im): &(f64, f64)| -> f64 {
        match sel {
            Sel::LargestAbs => -re.hypot(im),
            Sel::SmallestAbs => re.hypot(im),
            Sel::LargestReal => -re,
            Sel::SmallestReal => re,
            Sel::Sigma(sg) => (re - sg).hypot(im),
        }
    };
    let mut order: Vec<usize> = (0..vals.len()).collect();
    order.sort_by(|&i, &j| key(&vals[i]).total_cmp(&key(&vals[j])));
    let got = order.len().min(k);
    order.truncate(got);
    let flag = if got < k { 1.0 } else { 0.0 };
    vals = order.iter().map(|&i| vals[i]).collect();
    let complex = vals.iter().any(|v| v.1 != 0.0);
    let d_re = Matrix::col_vec(vals.iter().map(|v| v.0).collect());
    let d_im = Matrix::col_vec(vals.iter().map(|v| v.1).collect());
    if nargout <= 1 {
        if got < k {
            return Err(Error::msg(format!("eigs: only {got} of the {k} requested eigenvalues converged")).hint("raise \"MaxIterations\" or \"SubspaceDimension\", or use [V, D, flag] = eigs(…) to get the converged ones"));
        }
        return Ok(vec![if complex { crate::complex::complex_val(d_re, d_im) } else { Value::Num(d_re) }]);
    }
    let pick = |m: &Matrix| Matrix::new(n, got, order.iter().flat_map(|&i| m.data[i * n..(i + 1) * n].to_vec()).collect());
    let (vr, vi) = (pick(&vecs_re), pick(&vecs_im));
    let diag = |d: &Matrix| {
        let mut m = Matrix::zeros(got, got);
        for (i, &x) in d.data.iter().enumerate().take(got) {
            m.set(i, i, x);
        }
        m
    };
    let v = if vi.data.iter().any(|&x| x != 0.0) { crate::complex::complex_val(vr, vi) } else { Value::Num(vr) };
    let d = if complex { crate::complex::complex_val(diag(&d_re), diag(&d_im)) } else { Value::Num(diag(&d_re)) };
    Ok(vec![v, d, Value::scalar(flag)])
}

type Eig = (Vec<(f64, f64)>, Matrix, Matrix);

fn dense_eigs(s: &SparseMatrix, symmetric: bool) -> Result<Eig> {
    let m = s.dense();
    let n = m.rows;
    if symmetric {
        let (v, vals) = m.eig_symmetric_vectors()?;
        return Ok((vals.into_iter().map(|x| (x, 0.0)).collect(), v, Matrix::zeros(n, n)));
    }
    let (vr, vi, vals) = m.eigen_general()?;
    Ok((vals, vr, vi))
}

/// Krylov–Schur for k eigenpairs. For the ends of the spectrum (largest |λ|, largest or smallest
/// real) a plain restarted Lanczos (symmetric) or Krylov–Schur run gets a bounded effort first. Eigenvalues that
/// cluster at the end (gaps tiny against the spread, as for the largest eigenvalues of a large
/// tridiagonal [1 2 1]) would need about n Krylov steps that way. The rest is then found by
/// shift-invert just beyond the Gershgorin bound of that end, where the cluster becomes well
/// separated (and A − σI is definite when A is symmetric).
fn krylov_eigs(s: &SparseMatrix, k: usize, sel: Sel, symmetric: bool, o: &Settings) -> Result<Eig> {
    let ends = matches!(sel, Sel::LargestAbs | Sel::LargestReal | Sel::SmallestReal);
    let first = krylov_run(s, k, sel, symmetric, o, ends, 0.0)?;
    if !ends || first.0.len() >= k {
        return Ok(first);
    }
    let n = s.rows;
    let (lo, hi) = gershgorin(s);
    let d = 1e-8 * (hi - lo).max(hi.abs()).max(1e-300);
    let sigmas = match sel {
        Sel::LargestReal => vec![hi + d],
        Sel::SmallestReal => vec![lo - d],
        _ => [(hi >= 0.0).then_some(hi + d), (lo < 0.0).then_some(lo - d)].into_iter().flatten().collect(),
    };
    let (mut vals, mut re, mut im) = (Vec::new(), Vec::new(), Vec::new());
    for sg in sigmas {
        // the other end can only matter if it reaches past the k-th |λ| found so far
        if vals.len() >= k {
            let mut mags: Vec<f64> = vals.iter().map(|v: &(f64, f64)| v.0.abs()).collect();
            mags.sort_by(|a, b| b.total_cmp(a));
            if mags[k - 1] >= sg.abs() {
                continue;
            }
        }
        // A − σI is ill-conditioned when σ is this close (about (hi − lo)/d), which limits how
        // small the residual of its inverse can get: ask the inverse for 1e-10; the pairs are
        // still accepted on ‖A v − λ v‖ as usual
        let (v, r, i) = krylov_run(s, k, Sel::Sigma(sg), symmetric, o, false, 1e-10)?;
        vals.extend(v);
        re.extend(r.data);
        im.extend(i.data);
    }
    // non-symmetric A: σ is past every Re λ (Gershgorin), so no eigenvalue lies beyond it on
    // the real axis, but a complex one near the end could be farther from σ than those found
    // and still rank higher: such an answer is not trusted, and a full Krylov–Schur run (the
    // first try was short) decides
    if !symmetric && (vals.len() < k || vals.iter().any(|&(r, i): &(f64, f64)| i.abs() > 1e-8 * r.hypot(i))) {
        return krylov_run(s, k, sel, symmetric, o, false, 0.0);
    }
    if vals.len() < first.0.len() {
        return Ok(first);
    }
    let got = vals.len();
    Ok((vals, Matrix::new(n, got, re), Matrix::new(n, got, im)))
}

/// One Krylov run; `bounded` limits the effort (a first try that may be followed by another).
fn krylov_run(s: &SparseMatrix, k: usize, sel: Sel, symmetric: bool, o: &Settings, bounded: bool, tol_floor: f64) -> Result<Eig> {
    let n = s.rows;
    let bound = norm1(s).max(1e-300);
    // Gershgorin: every eigenvalue has lo ≤ Re λ ≤ hi; shifting by the far end keeps the
    // relative gaps of the wanted end as wide as possible
    let (lo, hi) = gershgorin(s);
    let sigma = match sel {
        Sel::SmallestAbs => Some(0.0),
        Sel::Sigma(x) => Some(x),
        _ => None,
    };
    let make = || -> Result<Kind> {
        Ok(match (sel, sigma) {
            (_, Some(sg)) => {
                let shifted = s.add(&SparseMatrix::eye(n, n), 1.0, -sg);
                let lu = shifted.to_faer().sp_lu().map_err(|_| {
                    Error::msg(format!("eigs: A - sigma*I is singular for sigma = {}", crate::value::fmt_num(sg))).hint("sigma is an eigenvalue: move it slightly, e.g. sigma + 1e-6")
                })?;
                Kind::Inv(Box::new(lu), n)
            }
            (Sel::LargestReal, _) => Kind::Mul(Csc::of(s), -lo),
            (Sel::SmallestReal, _) => Kind::Mul(Csc::of(&s.map_nz(|v| -v)), hi),
            _ => Kind::Mul(Csc::of(s), 0.0),
        })
    };
    // eigenvalue of A from one of the operator: μ = 1/(λ - σ), λ + c, c - λ, or λ itself
    let back = |re: f64, im: f64| -> (f64, f64) {
        match (sel, sigma) {
            (_, Some(sg)) => {
                let d = re * re + im * im;
                (sg + re / d, -im / d)
            }
            (Sel::LargestReal, _) => (re + lo, im),
            (Sel::SmallestReal, _) => (hi - re, -im),
            _ => (re, im),
        }
    };
    // a pair is accepted when its residual ‖A v − λ v‖ is small against ‖A‖
    let accept_tol = (o.tol.max(1e-15) * 1e5).min(1e-6) * bound;
    let residual = |v: &[f64], lr: f64, li: f64, vi: &[f64]| -> f64 {
        let (mut ar, mut ai) = (vec![0.0; n], vec![0.0; n]);
        s.mul_vec(v, &mut ar);
        s.mul_vec(vi, &mut ai);
        let mut sum = 0.0;
        for i in 0..n {
            let rr = ar[i] - (lr * v[i] - li * vi[i]);
            let ri = ai[i] - (lr * vi[i] + li * v[i]);
            sum += rr * rr + ri * ri;
        }
        let nv: f64 = v.iter().chain(vi).map(|x| x * x).sum::<f64>().sqrt();
        sum.sqrt() / nv.max(1e-300)
    };
    let par = Par::Seq;
    let want = (k + 2).min(n);
    // a bounded first try: Krylov–Schur stalls on clustered ends, where shift-invert follows
    let restarts = if bounded && !symmetric { o.maxit.min(4) } else { o.maxit };
    let params = PartialEigenParams { max_dim: o.p.max(2 * want + 1).max(20).min(n), max_restarts: restarts, ..Default::default() };
    let v0 = start(n);
    let mut vals: Vec<(f64, f64)> = Vec::new();
    let (mut vre, mut vim): (Vec<Vec<f64>>, Vec<Vec<f64>>) = (Vec::new(), Vec::new());
    if !symmetric {
        let op = Op(make()?);
        let tol = o.tol.max(tol_floor) * op_norm(&op, n);
        let mut vecs = Mat::<c64>::zeros(n, want);
        let mut w = vec![c64::new(0.0, 0.0); want];
        let mut mem = MemBuffer::new(partial_eigen_scratch(&op, want, par, params));
        let info = partial_eigen(vecs.as_mut(), &mut w, &op, v0.as_ref(), tol, par, MemStack::new(&mut mem), params);
        for (j, z) in w.iter().enumerate().take(info.n_converged_eigen) {
            let (lr, li) = back(z.re, z.im);
            let a: Vec<f64> = (0..n).map(|r| vecs[(r, j)].re).collect();
            let b: Vec<f64> = (0..n).map(|r| vecs[(r, j)].im).collect();
            if residual(&a, lr, li, &b) <= accept_tol.max(1e-8 * lr.hypot(li)) {
                vals.push((lr, li));
                vre.push(a);
                vim.push(b);
            }
        }
    } else {
        // a Krylov space from one start vector holds one vector of each eigenspace, so a
        // repeated eigenvalue may show up once: run from two start vectors and merge,
        // keeping a vector only if it is new to the eigenspace found so far
        let op = Op(make()?);
        let tol = o.tol.max(tol_floor) * op_norm(&op, n);
        for seed in [0x9E37_79B9_7F4A_7C15u64, 0xD1B5_4A32_D192_ED03] {
            let v0 = start_seeded(n, seed);
            let (cap, maxit) = match (bounded, o.p) {
                (true, _) => (params.max_dim, o.maxit),
                (false, 0) => (usize::MAX, o.maxit),
                _ => (params.max_dim, o.maxit),
            };
            let lz = Lanczos { want, max_dim: params.max_dim, m_cap: cap, give_up: bounded, tol, maxit, seed };
            let (w, vecs) = lanczos(&op, n, v0.as_ref().try_as_col_major().unwrap().as_slice(), lz);
            for (&mu, a) in w.iter().zip(vecs) {
                let (lr, _) = back(mu, 0.0);
                let mut a = a;
                if residual(&a, lr, 0.0, &vec![0.0; n]) > accept_tol.max(1e-8 * lr.abs()) {
                    continue;
                }
                let same = |x: f64| (x - lr).abs() <= 1e-6 * lr.abs().max(bound * 1e-10);
                for (q, val) in vre.iter().zip(&vals) {
                    if same(val.0) {
                        let d: f64 = (0..n).map(|i| q[i] * a[i]).sum();
                        for i in 0..n {
                            a[i] -= d * q[i];
                        }
                    }
                }
                let na = a.iter().map(|x| x * x).sum::<f64>().sqrt();
                if na < 1e-3 {
                    continue; // already have it
                }
                a.iter_mut().for_each(|x| *x /= na);
                vals.push((lr, 0.0));
                vre.push(a);
                vim.push(vec![0.0; n]);
            }
        }
    }
    let got = vals.len();
    let flat = |vs: &[Vec<f64>]| Matrix::new(n, got, vs.iter().flatten().copied().collect());
    Ok((vals, flat(&vre), flat(&vim)))
}

fn svds(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let s = of_value(a.first().ok_or_else(|| Error::msg("svds needs a matrix"))?)?;
    let (m, n) = (s.rows, s.cols);
    let p = m.min(n);
    let k = match a.get(1) {
        Some(v) if v.size() != (0, 0) => v.as_scalar()? as usize,
        _ => 6,
    }
    .min(p);
    let smallest = match a.get(2) {
        None => false,
        Some(v) => match v.text().map(str::to_ascii_lowercase).as_deref() {
            Some("largest" | "l") => false,
            Some("smallest" | "s" | "smallestnz") => true,
            _ => return Err(Error::msg("svds: the third argument is \"largest\" or \"smallest\"")),
        },
    };
    let (u, sv, v) = if smallest || p <= DENSE_MAX || k >= p.saturating_sub(1) {
        let (u, sv, v) = s.dense().svd()?;
        let idx: Vec<usize> = if smallest { (0..p).rev().take(k).collect() } else { (0..k).collect() };
        let cols = |x: &Matrix| Matrix::new(x.rows, idx.len(), idx.iter().flat_map(|&i| x.data[i * x.rows..(i + 1) * x.rows].to_vec()).collect());
        (cols(&u), idx.iter().map(|&i| sv[i]).collect::<Vec<_>>(), cols(&v))
    } else {
        // the largest eigenvalues of [0 A; A' 0] are the largest singular values, with
        // eigenvectors [u; v]/√2 (the symmetric eigs path verifies and merges them)
        let trip: Vec<_> = s.triplets().into_iter().flat_map(|(r, c, v)| [(r, m + c, v), (m + c, r, v)]).collect();
        let aug = SparseMatrix::from_triplets(m + n, m + n, &trip);
        let opts = Settings { tol: 1e-13, maxit: 300, p: 0, fn_sym: false, b_spd: None };
        let (vals, vecs, _) = krylov_eigs(&aug, k, Sel::LargestReal, true, &opts)?;
        let mut order: Vec<usize> = (0..vals.len()).filter(|&i| vals[i].0 >= 0.0).collect();
        order.sort_by(|&i, &j| vals[j].0.total_cmp(&vals[i].0));
        if order.len() < k {
            return Err(Error::msg(format!("svds: only {} of the {k} requested singular values converged", order.len())));
        }
        order.truncate(k);
        let part = |i: usize, lo: usize, len: usize| -> Vec<f64> {
            let col = &vecs.data[i * (m + n)..(i + 1) * (m + n)];
            let x = &col[lo..lo + len];
            let nx = x.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
            x.iter().map(|v| v / nx).collect()
        };
        let um = Matrix::new(m, k, order.iter().flat_map(|&i| part(i, 0, m)).collect());
        let vm = Matrix::new(n, k, order.iter().flat_map(|&i| part(i, m, n)).collect());
        (um, order.iter().map(|&i| vals[i].0).collect(), vm)
    };
    if nargout <= 1 {
        return Ok(vec![Value::Num(Matrix::col_vec(sv))]);
    }
    let mut sm = Matrix::zeros(sv.len(), sv.len());
    for (i, x) in sv.iter().enumerate() {
        sm.set(i, i, *x);
    }
    Ok(vec![Value::Num(u), Value::Num(sm), Value::Num(v)])
}

/// `eigs(A, B, …)` and `eigs(Afun, n, …)` / `eigs(Afun, n, B, …)`.
fn eigs_more(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    use super::eigs_gen::{self, Want};
    let (afun, amat, n, mut rest) = match &a[0] {
        Value::Func(f) => {
            let n = a.get(1).ok_or_else(|| Error::msg("eigs(Afun, n, …) needs the size n"))?.as_scalar()?;
            if n < 1.0 || n.fract() != 0.0 {
                return Err(Error::msg("eigs(Afun, n, …): n is a positive whole number"));
            }
            (Some(f.clone()), None, n as usize, &a[2..])
        }
        v => {
            let s = of_value(v)?;
            if s.rows != s.cols {
                return Err(Error::msg(format!("eigs needs a square matrix, got {}×{}", s.rows, s.cols)));
            }
            let n = s.rows;
            (None, Some(s), n, &a[1..])
        }
    };
    let b = match rest.first() {
        Some(v) if v.text().is_none() && !matches!(v, Value::Struct(_)) && matches!(v.size(), (r, c) if r * c > 1) => {
            let bs = of_value(v)?;
            if bs.rows != n || bs.cols != n {
                return Err(Error::msg(format!("eigs: B must be {n}×{n}, got {}×{}", bs.rows, bs.cols)));
            }
            rest = &rest[1..];
            Some(bs)
        }
        _ => None,
    };
    let k = match rest.first() {
        Some(v) if v.text().is_none() && v.size() != (0, 0) && !matches!(v, Value::Struct(_)) => v.as_scalar()? as usize,
        _ => 6,
    }
    .min(n);
    let sel = match rest.get(1) {
        Some(v) if v.size() != (0, 0) || v.text().is_some() => sel_arg(v)?,
        _ => Sel::LargestAbs,
    };
    let opts = settings(if rest.len() > 2 { &rest[2..] } else { &[] })?;
    let want = match sel {
        Sel::LargestAbs => Want::LargestAbs,
        Sel::SmallestAbs => Want::SmallestAbs,
        Sel::LargestReal => Want::LargestReal,
        Sel::SmallestReal => Want::SmallestReal,
        Sel::Sigma(s) => Want::Sigma(s),
    };
    // is B symmetric positive definite?
    let b_chol = match &b {
        Some(bs) if opts.b_spd != Some(false) && bs.is_symmetric() => bs.to_faer().sp_cholesky(faer::Side::Lower).ok(),
        _ => None,
    };
    if opts.b_spd == Some(true) && b.is_some() && b_chol.is_none() {
        return Err(Error::msg("eigs: B is not symmetric positive definite (\"IsSymmetricDefinite\" was set)"));
    }
    let symmetric = match (&amat, &b) {
        (Some(s), None) => s.is_symmetric(),
        (Some(s), Some(_)) => s.is_symmetric() && b_chol.is_some(),
        (None, None) => opts.fn_sym,
        (None, Some(_)) => opts.fn_sym && b_chol.is_some(),
    };
    // small matrices: the full decomposition
    if let (Some(s), true) = (&amat, n <= DENSE_MAX) {
        let (vals, vr, vi) = match &b {
            None => dense_eigs(s, symmetric)?,
            Some(bs) if symmetric => {
                let (vals, v) = super::geneig::dense_sym_gen(s.dense(), Some(bs.dense()))?;
                (vals.into_iter().map(|x| (x, 0.0)).collect(), v, Matrix::zeros(n, n))
            }
            Some(bs) => {
                let (vr, vi, vals) = s.dense().eigen_generalized(bs.dense())?;
                (vals, vr, vi)
            }
        };
        return eigs_out(vals, vr, vi, k, sel, n, nargout);
    }
    let bmul = |x: &[f64]| -> Vec<f64> {
        match &b {
            Some(bs) => {
                let mut y = vec![0.0; n];
                bs.mul_vec(x, &mut y);
                y
            }
            None => x.to_vec(),
        }
    };
    // B⁻¹ for the operator B⁻¹A
    let b_lu = match (&b, want.shift()) {
        (Some(bs), None) if b_chol.is_none() => Some(bs.to_faer().sp_lu().map_err(|_| Error::msg("eigs: B is singular").hint("use a shift sigma: eigs(A, B, k, sigma)"))?),
        _ => None,
    };
    let solve_b = |x: Vec<f64>| -> Vec<f64> {
        let mut m = faer::Mat::<f64>::from_fn(n, 1, |i, _| x[i]);
        if let Some(c) = &b_chol {
            c.solve_in_place(m.as_mut());
        } else if let Some(lu) = &b_lu {
            lu.solve_in_place(m.as_mut());
        } else {
            return x;
        }
        (0..n).map(|i| m[(i, 0)]).collect()
    };
    // (A − σB)⁻¹ for matrices in shift-invert mode
    let shifted_lu = match (&amat, want.shift()) {
        (Some(s), Some(sg)) => {
            let bb = b.as_deref().cloned().unwrap_or_else(|| SparseMatrix::eye(n, n));
            Some(s.add(&bb, 1.0, -sg).to_faer().sp_lu().map_err(|_| {
                Error::msg(format!("eigs: A - sigma*B is singular for sigma = {}", crate::value::fmt_num(sg))).hint("sigma is an eigenvalue: move it slightly, e.g. sigma + 1e-6")
            })?)
        }
        _ => None,
    };
    let mut op = |x: &[f64]| -> Result<Vec<f64>> {
        match (&amat, &afun, want.shift()) {
            (Some(_), _, Some(_)) => {
                let bx = bmul(x);
                let mut m = faer::Mat::<f64>::from_fn(n, 1, |i, _| bx[i]);
                shifted_lu.as_ref().expect("factored").solve_in_place(m.as_mut());
                Ok((0..n).map(|i| m[(i, 0)]).collect())
            }
            (Some(s), _, None) => {
                let mut y = vec![0.0; n];
                s.mul_vec(x, &mut y);
                Ok(solve_b(y))
            }
            (None, Some(f), Some(_)) => {
                let bx = bmul(x);
                fn_vec(it, f, &bx)
            }
            (None, Some(f), None) => Ok(solve_b(fn_vec(it, f, x)?)),
            (None, None, _) => unreachable!("a matrix or a function"),
        }
    };
    let gs = super::geneig::Settings { tol: opts.tol.max(1e-14), maxit: opts.maxit, p: opts.p };
    let pairs = if symmetric {
        let bm: Option<super::geneig::BMul> = if b.is_some() { Some(&bmul) } else { None };
        eigs_gen::symmetric(&mut op, bm, n, k, want, &gs)?
    } else {
        eigs_gen::general(&mut op, n, k, want, &gs)?
    };
    let got = pairs.len();
    let vals: Vec<(f64, f64)> = pairs.iter().map(|p| want.back(p.0 .0, p.0 .1)).collect();
    let vr = Matrix::new(n, got, pairs.iter().flat_map(|p| p.1.clone()).collect());
    let vi = Matrix::new(n, got, pairs.iter().flat_map(|p| p.2.clone()).collect());
    eigs_out(vals, vr, vi, k, sel, n, nargout)
}

fn fn_vec(it: &mut Interpreter, f: &crate::value::Function, x: &[f64]) -> Result<Vec<f64>> {
    let out = it.call_function(f, vec![Value::Num(Matrix::col_vec(x.to_vec()))], 1)?;
    let v = out.into_iter().next().ok_or_else(|| Error::msg("the eigs function returned nothing"))?.to_matrix()?;
    if v.numel() != x.len() {
        return Err(Error::msg(format!("the eigs function returned {} values for a vector of length {}", v.numel(), x.len())));
    }
    Ok(v.data.to_vec())
}
