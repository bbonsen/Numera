//! Sparse matrices (roadmap phase 8): `Value::Sparse` holds a real matrix in compressed
//! sparse column (CSC) form, as MATLAB does.
//!
//! The variant is kept contained: [`SparseMatrix::dense`] builds the full matrix on first
//! use and caches it, so every builtin that reads numbers through `Value::as_matrix` /
//! `to_matrix` accepts a sparse argument and answers as for the full one. The operations
//! that matter for large problems keep the sparse form: `+ - .* *` and scalar scaling,
//! transpose, `\` (faer's sparse Cholesky / LU / QR), indexing and indexed assignment, and
//! the builtins in [`cmds`] (`sparse`, `speye`, `spdiags`, `kron`, `find`, …), the
//! iterative solvers in [`iterative`] and the partial decompositions in [`eigs`].

pub mod cmds;
pub mod eigs;
pub mod eigs_gen;
pub mod geneig;
pub mod iterative;

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::Value;
use std::cell::OnceCell;
use std::rc::Rc;

/// A real sparse matrix in CSC form: the entries of column `c` are
/// `rowind[colptr[c]..colptr[c+1]]` (sorted, no duplicates) with values `vals[..]`.
/// Stored values are never zero.
#[derive(Clone, Debug, Default)]
pub struct SparseMatrix {
    pub rows: usize,
    pub cols: usize,
    pub colptr: Vec<usize>,
    pub rowind: Vec<usize>,
    pub vals: Vec<f64>,
    dense: OnceCell<Matrix>,
}

impl PartialEq for SparseMatrix {
    fn eq(&self, o: &Self) -> bool {
        self.rows == o.rows && self.cols == o.cols && self.colptr == o.colptr && self.rowind == o.rowind && self.vals == o.vals
    }
}

impl SparseMatrix {
    /// An all-zero m×n sparse matrix.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        SparseMatrix { rows, cols, colptr: vec![0; crate::alloc::numel_or_panic(&[cols.saturating_add(1)])], ..Default::default() }
    }

    /// From CSC parts that are already sorted, without duplicates or zeros.
    pub fn from_parts(rows: usize, cols: usize, colptr: Vec<usize>, rowind: Vec<usize>, vals: Vec<f64>) -> Self {
        SparseMatrix { rows, cols, colptr, rowind, vals, dense: OnceCell::new() }
    }

    /// From (row, col, value) triplets (0-based); duplicates are summed, zeros dropped.
    pub fn from_triplets(rows: usize, cols: usize, trip: &[(usize, usize, f64)]) -> Self {
        let mut count = vec![0usize; crate::alloc::numel_or_panic(&[cols.saturating_add(1)])];
        for &(_, c, _) in trip {
            count[c + 1] += 1;
        }
        for c in 0..cols {
            count[c + 1] += count[c];
        }
        let mut next = count.clone();
        let mut ri = vec![0usize; trip.len()];
        let mut vs = vec![0.0; trip.len()];
        for &(r, c, v) in trip {
            ri[next[c]] = r;
            vs[next[c]] = v;
            next[c] += 1;
        }
        let mut colptr = Vec::with_capacity(cols + 1);
        let mut rowind = Vec::with_capacity(trip.len());
        let mut vals = Vec::with_capacity(trip.len());
        colptr.push(0);
        let mut col: Vec<(usize, f64)> = Vec::new();
        for c in 0..cols {
            col.clear();
            col.extend((count[c]..count[c + 1]).map(|k| (ri[k], vs[k])));
            col.sort_by_key(|e| e.0);
            let mut k = 0;
            while k < col.len() {
                let r = col[k].0;
                let mut s = 0.0;
                while k < col.len() && col[k].0 == r {
                    s += col[k].1;
                    k += 1;
                }
                if s != 0.0 {
                    rowind.push(r);
                    vals.push(s);
                }
            }
            colptr.push(rowind.len());
        }
        SparseMatrix::from_parts(rows, cols, colptr, rowind, vals)
    }

    /// The sparse form of a full matrix (its non-zeros).
    pub fn from_dense(m: &Matrix) -> Self {
        let mut colptr = Vec::with_capacity(m.cols + 1);
        let mut rowind = Vec::new();
        let mut vals = Vec::new();
        colptr.push(0);
        for c in 0..m.cols {
            for r in 0..m.rows {
                let v = m.data[c * m.rows + r];
                if v != 0.0 {
                    rowind.push(r);
                    vals.push(v);
                }
            }
            colptr.push(rowind.len());
        }
        SparseMatrix::from_parts(m.rows, m.cols, colptr, rowind, vals)
    }

    /// The n×n identity (m×n with ones on the main diagonal).
    pub fn eye(rows: usize, cols: usize) -> Self {
        let k = rows.min(cols);
        // a column pointer per column, and an index and a value per diagonal element
        crate::alloc::numel_or_panic(&[cols.saturating_add(1)]);
        crate::alloc::numel_of_or_panic(&[k], 32);
        let trip: Vec<_> = (0..k).map(|i| (i, i, 1.0)).collect();
        SparseMatrix::from_triplets(rows, cols, &trip)
    }

    pub fn nnz(&self) -> usize {
        self.vals.len()
    }

    /// The full matrix, built once and cached.
    pub fn dense(&self) -> &Matrix {
        self.dense.get_or_init(|| {
            let mut m = Matrix::zeros(self.rows, self.cols);
            for c in 0..self.cols {
                for k in self.colptr[c]..self.colptr[c + 1] {
                    m.data[c * self.rows + self.rowind[k]] = self.vals[k];
                }
            }
            m
        })
    }

    /// Entry (r, c), 0-based.
    pub fn get(&self, r: usize, c: usize) -> f64 {
        let (lo, hi) = (self.colptr[c], self.colptr[c + 1]);
        match self.rowind[lo..hi].binary_search(&r) {
            Ok(k) => self.vals[lo + k],
            Err(_) => 0.0,
        }
    }

    /// All entries as (row, col, value), column by column.
    pub fn triplets(&self) -> Vec<(usize, usize, f64)> {
        let mut out = Vec::with_capacity(self.nnz());
        for c in 0..self.cols {
            for k in self.colptr[c]..self.colptr[c + 1] {
                out.push((self.rowind[k], c, self.vals[k]));
            }
        }
        out
    }

    pub fn transpose(&self) -> Self {
        let trip: Vec<_> = self.triplets().into_iter().map(|(r, c, v)| (c, r, v)).collect();
        SparseMatrix::from_triplets(self.cols, self.rows, &trip)
    }

    /// The same pattern with f applied to each stored value (zeros that result are dropped).
    pub fn map_nz(&self, f: impl Fn(f64) -> f64) -> Self {
        let trip: Vec<_> = self.triplets().into_iter().map(|(r, c, v)| (r, c, f(v))).collect();
        SparseMatrix::from_triplets(self.rows, self.cols, &trip)
    }

    /// a*self + b*other (same size).
    pub fn add(&self, other: &SparseMatrix, a: f64, b: f64) -> Self {
        let mut colptr = Vec::with_capacity(self.cols + 1);
        let mut rowind = Vec::with_capacity(self.nnz() + other.nnz());
        let mut vals = Vec::with_capacity(self.nnz() + other.nnz());
        colptr.push(0);
        for c in 0..self.cols {
            let (mut i, ie) = (self.colptr[c], self.colptr[c + 1]);
            let (mut j, je) = (other.colptr[c], other.colptr[c + 1]);
            while i < ie || j < je {
                let ri = if i < ie { self.rowind[i] } else { usize::MAX };
                let rj = if j < je { other.rowind[j] } else { usize::MAX };
                let (r, v) = if ri == rj {
                    let v = a * self.vals[i] + b * other.vals[j];
                    i += 1;
                    j += 1;
                    (ri, v)
                } else if ri < rj {
                    i += 1;
                    (ri, a * self.vals[i - 1])
                } else {
                    j += 1;
                    (rj, b * other.vals[j - 1])
                };
                if v != 0.0 {
                    rowind.push(r);
                    vals.push(v);
                }
            }
            colptr.push(rowind.len());
        }
        SparseMatrix::from_parts(self.rows, self.cols, colptr, rowind, vals)
    }

    /// Element-wise product with another sparse matrix of the same size.
    pub fn elmul(&self, other: &SparseMatrix) -> Self {
        let mut trip = Vec::new();
        for c in 0..self.cols {
            let (mut i, ie) = (self.colptr[c], self.colptr[c + 1]);
            let (mut j, je) = (other.colptr[c], other.colptr[c + 1]);
            while i < ie && j < je {
                match self.rowind[i].cmp(&other.rowind[j]) {
                    std::cmp::Ordering::Equal => {
                        trip.push((self.rowind[i], c, self.vals[i] * other.vals[j]));
                        i += 1;
                        j += 1;
                    }
                    std::cmp::Ordering::Less => i += 1,
                    std::cmp::Ordering::Greater => j += 1,
                }
            }
        }
        SparseMatrix::from_triplets(self.rows, self.cols, &trip)
    }

    /// Sparse × sparse (Gustavson's algorithm).
    pub fn matmul(&self, b: &SparseMatrix) -> Self {
        let m = self.rows;
        let mut colptr = Vec::with_capacity(b.cols + 1);
        let mut rowind = Vec::new();
        let mut vals = Vec::new();
        colptr.push(0);
        let mut acc = vec![0.0; m];
        let mut mark = vec![usize::MAX; m];
        let mut pattern: Vec<usize> = Vec::new();
        for c in 0..b.cols {
            pattern.clear();
            for kb in b.colptr[c]..b.colptr[c + 1] {
                let (k, bv) = (b.rowind[kb], b.vals[kb]);
                for ka in self.colptr[k]..self.colptr[k + 1] {
                    let r = self.rowind[ka];
                    if mark[r] != c {
                        mark[r] = c;
                        acc[r] = 0.0;
                        pattern.push(r);
                    }
                    acc[r] += self.vals[ka] * bv;
                }
            }
            pattern.sort_unstable();
            for &r in &pattern {
                if acc[r] != 0.0 {
                    rowind.push(r);
                    vals.push(acc[r]);
                }
            }
            colptr.push(rowind.len());
        }
        SparseMatrix::from_parts(m, b.cols, colptr, rowind, vals)
    }

    /// Sparse × full, as a full matrix.
    pub fn mul_dense(&self, x: &Matrix) -> Matrix {
        let mut y = Matrix::zeros(self.rows, x.cols);
        for j in 0..x.cols {
            let xc = &x.data[j * x.rows..(j + 1) * x.rows];
            let yc = &mut y.data[j * self.rows..(j + 1) * self.rows];
            for c in 0..self.cols {
                let xv = xc[c];
                if xv == 0.0 {
                    continue;
                }
                for k in self.colptr[c]..self.colptr[c + 1] {
                    yc[self.rowind[k]] += self.vals[k] * xv;
                }
            }
        }
        y
    }

    /// y = A x for a vector.
    pub fn mul_vec(&self, x: &[f64], y: &mut [f64]) {
        y.iter_mut().for_each(|v| *v = 0.0);
        for (c, &xv) in x.iter().enumerate().take(self.cols) {
            if xv == 0.0 {
                continue;
            }
            for k in self.colptr[c]..self.colptr[c + 1] {
                y[self.rowind[k]] += self.vals[k] * xv;
            }
        }
    }

    /// y = Aᵀ x for a vector.
    pub fn tmul_vec(&self, x: &[f64], y: &mut [f64]) {
        for (c, yv) in y.iter_mut().enumerate().take(self.cols) {
            *yv = (self.colptr[c]..self.colptr[c + 1]).map(|k| self.vals[k] * x[self.rowind[k]]).sum();
        }
    }

    pub fn is_symmetric(&self) -> bool {
        self.rows == self.cols && *self == self.transpose()
    }

    /// The faer form (for the sparse factorizations and Krylov methods).
    pub fn to_faer(&self) -> faer::sparse::SparseColMat<usize, f64> {
        let sym = faer::sparse::SymbolicSparseColMat::new_checked(self.rows, self.cols, self.colptr.clone(), None, self.rowind.clone());
        faer::sparse::SparseColMat::new(sym, self.vals.clone())
    }

    /// Kronecker product.
    pub fn kron(&self, b: &SparseMatrix) -> Self {
        let mut trip = Vec::with_capacity(self.nnz() * b.nnz());
        for (ra, ca, va) in self.triplets() {
            for (rb, cb, vb) in b.triplets() {
                trip.push((ra * b.rows + rb, ca * b.cols + cb, va * vb));
            }
        }
        SparseMatrix::from_triplets(self.rows * b.rows, self.cols * b.cols, &trip)
    }

    /// The entries whose 0-based (row, col) pass `keep`.
    pub fn filter(&self, keep: impl Fn(usize, usize) -> bool) -> Self {
        let trip: Vec<_> = self.triplets().into_iter().filter(|&(r, c, _)| keep(r, c)).collect();
        SparseMatrix::from_triplets(self.rows, self.cols, &trip)
    }
}

/// Field `name` of a struct argument (case-insensitive), if any.
pub(crate) fn field<'a>(v: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    match v {
        Some(Value::Struct(st)) if st.numel() == 1 => st.fields.iter().position(|f| f.eq_ignore_ascii_case(name)).and_then(|i| st.elems[0].get(i)).filter(|v| !v.size().eq(&(0, 0))),
        _ => None,
    }
}

/// Wrap as a value.
pub fn value(s: SparseMatrix) -> Value {
    Value::Sparse(Rc::new(s))
}

/// The sparse form of any numeric value (a sparse value as it is).
pub fn of_value(v: &Value) -> Result<Rc<SparseMatrix>> {
    match v {
        Value::Sparse(s) => Ok(s.clone()),
        Value::Complex(_) => Err(Error::msg("sparse matrices are real in Numera; complex sparse matrices are not supported yet").hint("work with real and imaginary parts separately, or use a full matrix")),
        v => {
            let m = v.to_matrix()?;
            if m.is_nd() {
                return Err(Error::msg("sparse arrays must be 2-D"));
            }
            Ok(Rc::new(SparseMatrix::from_dense(&m)))
        }
    }
}

/// `A = …` display, MATLAB style: one `(row,col)  value` line per stored entry.
pub fn display(s: &SparseMatrix, name: &str) -> String {
    if s.nnz() == 0 {
        return format!("{name} =\n\n   All zero sparse: {}×{}\n\n", s.rows, s.cols);
    }
    format!("{name} =\n\n{}\n", grid(s))
}

/// The entry lines without a name (`disp`).
pub fn grid(s: &SparseMatrix) -> String {
    if s.nnz() == 0 {
        return format!("   All zero sparse: {}×{}\n", s.rows, s.cols);
    }
    let trip = s.triplets();
    let keys: Vec<String> = trip.iter().map(|&(r, c, _)| format!("({},{})", r + 1, c + 1)).collect();
    let vals: Vec<String> = trip.iter().map(|&(_, _, v)| crate::value::fmt_num(v)).collect();
    let kw = keys.iter().map(String::len).max().unwrap_or(0);
    let vw = vals.iter().map(String::len).max().unwrap_or(0);
    let mut out = String::new();
    const MAX: usize = 400;
    for (k, v) in keys.iter().zip(&vals).take(MAX) {
        out.push_str(&format!("   {k:<kw$}    {v:>vw$}\n"));
    }
    if trip.len() > MAX {
        out.push_str(&format!("   … {} more non-zeros ({}×{}, nnz = {})\n", trip.len() - MAX, s.rows, s.cols, trip.len()));
    }
    out
}

fn dims_error(op: &str, a: &SparseMatrix, b: (usize, usize)) -> Error {
    Error::msg(format!("Matrix dimensions must agree for {op}: {}×{} and {}×{}", a.rows, a.cols, b.0, b.1))
}

/// Binary operations with a sparse operand; None hands the operation to the full code
/// (both operands are then read as full matrices).
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let (sa, sb) = (matches!(a, Value::Sparse(_)), matches!(b, Value::Sparse(_)));
    if !sa && !sb {
        return None;
    }
    if matches!(a, Value::Complex(_)) || matches!(b, Value::Complex(_)) {
        return Some(Err(Error::msg("sparse matrices are real in Numera; complex sparse arithmetic is not supported yet").hint("convert with full(A) first")));
    }
    // only plain numbers mix with sparse here; anything else is read as full
    let plain = |v: &Value| matches!(v, Value::Num(_) | Value::Bool(_) | Value::Sparse(_));
    if !plain(a) || !plain(b) {
        return None;
    }
    let scalar = |v: &Value| match v {
        Value::Num(m) | Value::Bool(m) if m.is_scalar() => Some(m.data[0]),
        _ => None,
    };
    Some(binary_impl(op, a, b, scalar(a), scalar(b)))
}

fn binary_impl(op: BinOp, a: &Value, b: &Value, xa: Option<f64>, xb: Option<f64>) -> Result<Value> {
    use BinOp::*;
    let sp = |v: &Value| match v {
        Value::Sparse(s) => Some(s.clone()),
        _ => None,
    };
    let (sa, sb) = (sp(a), sp(b));
    match (op, &sa, &sb) {
        (Add | Sub, Some(x), Some(y)) => {
            if (x.rows, x.cols) != (y.rows, y.cols) {
                return Err(dims_error(if op == Add { "+" } else { "-" }, x, (y.rows, y.cols)));
            }
            Ok(value(x.add(y, 1.0, if op == Add { 1.0 } else { -1.0 })))
        }
        // sparse ± full is full (MATLAB)
        (Add | Sub, _, _) => {
            let (x, y) = (a.to_matrix()?, b.to_matrix()?);
            Ok(Value::Num(x.zip(&y, if op == Add { "+" } else { "-" }, if op == Add { |p, q| p + q } else { |p, q| p - q })?))
        }
        (MatMul | ElMul, Some(x), None) if xb.is_some() => Ok(value(x.map_nz(|v| v * xb.unwrap()))),
        (MatMul | ElMul, None, Some(y)) if xa.is_some() => Ok(value(y.map_nz(|v| xa.unwrap() * v))),
        (MatDiv | ElDiv, Some(x), None) if xb.is_some() && xb != Some(0.0) => Ok(value(x.map_nz(|v| v / xb.unwrap()))),
        (MatMul, Some(x), Some(y)) => {
            if x.cols != y.rows {
                return Err(dims_error("*", x, (y.rows, y.cols)).hint("columns of the first must equal rows of the second"));
            }
            Ok(value(x.matmul(y)))
        }
        (MatMul, Some(x), None) => {
            let y = b.as_matrix()?;
            if x.cols != y.rows || y.is_nd() {
                return Err(dims_error("*", x, (y.rows, y.cols)).hint("columns of the first must equal rows of the second"));
            }
            Ok(Value::Num(x.mul_dense(y)))
        }
        (MatMul, None, Some(y)) => {
            // full * sparse = (sparseᵀ * fullᵀ)ᵀ
            let x = a.as_matrix()?;
            if x.cols != y.rows || x.is_nd() {
                return Err(Error::msg(format!("Matrix dimensions must agree for *: {}×{} and {}×{}", x.rows, x.cols, y.rows, y.cols)));
            }
            Ok(Value::Num(y.transpose().mul_dense(&x.transpose()).transpose()))
        }
        (ElMul, Some(x), Some(y)) => {
            if (x.rows, x.cols) != (y.rows, y.cols) {
                return Err(dims_error(".*", x, (y.rows, y.cols)));
            }
            Ok(value(x.elmul(y)))
        }
        (ElMul, Some(s), None) | (ElMul, None, Some(s)) => {
            // sparse .* full keeps the sparse pattern (same size, or a row/column broadcast)
            let other = if sa.is_some() { b.as_matrix()? } else { a.as_matrix()? };
            let (r, c) = (other.rows, other.cols);
            if !((r == s.rows || r == 1) && (c == s.cols || c == 1)) || other.is_nd() {
                return Err(dims_error(".*", s, (r, c)));
            }
            let trip: Vec<_> = s.triplets().into_iter().map(|(i, j, v)| (i, j, v * other.get(if r == 1 { 0 } else { i }, if c == 1 { 0 } else { j }))).collect();
            Ok(value(SparseMatrix::from_triplets(s.rows, s.cols, &trip)))
        }
        (ElPow, Some(x), None) if xb.is_some_and(|p| p > 0.0) => Ok(value(x.map_nz(|v| v.powf(xb.unwrap())))),
        (MatLDiv, Some(x), _) => {
            let rhs = b.to_matrix()?;
            Ok(Value::Num(solve(x, &rhs)?))
        }
        (MatDiv, _, Some(y)) if xb.is_none() => {
            // b / A = (Aᵀ \ bᵀ)ᵀ
            let lhs = a.to_matrix()?;
            Ok(Value::Num(solve(&y.transpose(), &lhs.transpose())?.transpose()))
        }
        // everything else (comparisons, ^, ./ by a matrix, …) works on the full matrices
        _ => crate::interp::binary(op, &full_value(a), &full_value(b)),
    }
}

/// A sparse value as a full one (others unchanged).
pub fn full_value(v: &Value) -> Value {
    match v {
        Value::Sparse(s) => Value::Num(s.dense().clone()),
        v => v.clone(),
    }
}

/// x = A \ B for a sparse A: sparse Cholesky when A is symmetric with a positive diagonal
/// (falling back to LU if that fails), LU for other square matrices, and least squares
/// by sparse QR for tall ones.
pub fn solve(a: &SparseMatrix, b: &Matrix) -> Result<Matrix> {
    use faer::linalg::solvers::{Solve, SolveLstsq};
    if a.rows != b.rows {
        return Err(Error::msg(format!("Matrix dimensions must agree for \\: A is {}×{}, b has {} rows", a.rows, a.cols, b.rows)));
    }
    if b.is_empty() || a.cols == 0 {
        return Ok(Matrix::zeros(a.cols, b.cols));
    }
    let fa = a.to_faer();
    let mut x = faer::Mat::<f64>::from_fn(b.rows, b.cols, |r, c| b.get(r, c));
    let finish = |x: faer::Mat<f64>, rows: usize| -> Result<Matrix> {
        let m = Matrix::from_faer(x.as_ref().subrows(0, rows));
        if m.data.iter().any(|v| !v.is_finite()) {
            return Err(singular());
        }
        Ok(m)
    };
    if a.rows == a.cols {
        let pos_diag = (0..a.rows).all(|i| a.get(i, i) > 0.0);
        if pos_diag && a.is_symmetric() {
            if let Ok(llt) = fa.sp_cholesky(faer::Side::Lower) {
                llt.solve_in_place(x.as_mut());
                return finish(x, a.cols);
            }
        }
        let lu = fa.sp_lu().map_err(|_| singular())?;
        lu.solve_in_place(x.as_mut());
        return finish(x, a.cols);
    }
    if a.rows > a.cols {
        let qr = fa.sp_qr().map_err(|e| Error::msg(format!("sparse QR failed: {e:?}")))?;
        qr.solve_lstsq_in_place(x.as_mut());
        return finish(x, a.cols);
    }
    Err(Error::msg(format!("A \\ b with a wide sparse A ({}×{}) is not supported yet", a.rows, a.cols)).hint("use full(A) \\ b for the minimum-norm solution, or lsqminnorm(full(A), b)"))
}

fn singular() -> Error {
    Error::msg("Matrix is singular to working precision").hint("check for an empty row or column, or a missing boundary condition")
}

/// `-A` and `A'` on a sparse value.
pub fn negate(s: &SparseMatrix) -> Value {
    value(s.map_nz(|v| -v))
}
