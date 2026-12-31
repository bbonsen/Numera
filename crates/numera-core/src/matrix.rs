//! Dense, column-major `f64` matrix.
//!
//! Storage is a plain column-major `Vec<f64>`, which is also faer's layout, so
//! [`Matrix::view`] hands it to [faer](https://faer.veganb.tw) without copying.
//! Element-wise work stays here; linear algebra (products, LU, QR, Cholesky, SVD,
//! eigenvalues) is done by faer.

use crate::error::{Error, Result};
use faer::diag::Diag;
use faer::linalg::solvers::{Solve, SolveLstsq};
use faer::{Mat, MatRef, Side};

/// `(V_re, V_im, eigenvalues as (re, im))` from [`Matrix::eigen_general`].
pub type GeneralEigen = (Matrix, Matrix, Vec<(f64, f64)>);

/// `(packed eigenvectors, (re, im, beta) per eigenvalue)` from [`Matrix::pencil_eigen`].
pub(crate) type PencilEigen = (Matrix, Vec<(f64, f64, f64)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    /// Column-major storage: element (r, c) lives at `c * rows + r`. Shared between
    /// copies of the matrix until one of them changes it ([`crate::cow::Data`]).
    pub data: crate::cow::Data,
    /// The full shape of an array with more than two dimensions (empty for a matrix).
    /// `cols` is then the product of the sizes after the first, so `rows`/`cols`/`data`
    /// are the 2-D view MATLAB gives with `[r, c] = size(A)`.
    nd: Vec<usize>,
}

impl Matrix {
    pub fn new(rows: usize, cols: usize, data: Vec<f64>) -> Self {
        Matrix::shared(rows, cols, data.into())
    }
    /// A matrix over elements that may be shared with other matrices (no copy).
    pub fn shared(rows: usize, cols: usize, data: crate::cow::Data) -> Self {
        debug_assert_eq!(rows * cols, data.len());
        Matrix { rows, cols, data, nd: Vec::new() }
    }
    /// A `rows`×`cols` matrix of `v`. Sizes too large for memory end the builtin with an
    /// error (through [`crate::alloc::guard`]) instead of aborting the process.
    pub fn filled(rows: usize, cols: usize, v: f64) -> Self {
        Matrix::new(rows, cols, vec![v; crate::alloc::numel_or_panic(&[rows, cols])])
    }
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self::filled(rows, cols, 0.0)
    }
    pub fn empty() -> Self {
        Self::zeros(0, 0)
    }
    pub fn scalar(v: f64) -> Self {
        Matrix::new(1, 1, vec![v])
    }
    pub fn eye(n: usize, m: usize) -> Self {
        let mut a = Self::zeros(n, m);
        for i in 0..n.min(m) {
            a.set(i, i, 1.0);
        }
        a
    }
    pub fn row_vec(v: Vec<f64>) -> Self {
        Matrix::new(1, v.len(), v)
    }
    pub fn col_vec(v: Vec<f64>) -> Self {
        Matrix::new(v.len(), 1, v)
    }
    /// Build from row-major nested data (convenient in tests and Rust callers).
    pub fn from_rows(rows: &[Vec<f64>]) -> Self {
        let r = rows.len();
        let c = rows.first().map_or(0, |x| x.len());
        let mut m = Self::zeros(r, c);
        for (i, row) in rows.iter().enumerate() {
            for (j, &v) in row.iter().enumerate() {
                m.set(i, j, v);
            }
        }
        m
    }

    pub fn numel(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn is_scalar(&self) -> bool {
        self.rows == 1 && self.cols == 1
    }
    pub fn is_vector(&self) -> bool {
        self.rows == 1 || self.cols == 1
    }
    pub fn get(&self, r: usize, c: usize) -> f64 {
        self.data[c * self.rows + r]
    }
    pub fn set(&mut self, r: usize, c: usize, v: f64) {
        self.data[c * self.rows + r] = v;
    }
    pub fn as_scalar(&self) -> Option<f64> {
        self.is_scalar().then(|| self.data[0])
    }

    pub fn transpose(&self) -> Matrix {
        let mut t = Matrix::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                t.set(c, r, self.get(r, c));
            }
        }
        t
    }

    pub fn map(&self, f: impl Fn(f64) -> f64) -> Matrix {
        self.same_shape(self.data.iter().map(|&x| f(x)).collect())
    }

    // ---------------- N-D shape ----------------

    /// An array of the given shape; trailing sizes of 1 are dropped, and two or fewer
    /// dimensions give a plain matrix.
    pub fn nd(dims: &[usize], data: Vec<f64>) -> Matrix {
        let mut d: Vec<usize> = dims.to_vec();
        while d.len() > 2 && d[d.len() - 1] == 1 {
            d.pop();
        }
        match d.len() {
            0 => Matrix::new(1, 1, data),
            1 => Matrix::new(d[0], 1, data),
            2 => Matrix::new(d[0], d[1], data),
            _ => {
                let cols = d[1..].iter().product();
                debug_assert_eq!(d[0] * cols, data.len());
                Matrix { rows: d[0], cols, data: data.into(), nd: d }
            }
        }
    }
    /// The full shape: at least two sizes.
    pub fn dims(&self) -> Vec<usize> {
        if self.nd.is_empty() { vec![self.rows, self.cols] } else { self.nd.clone() }
    }
    pub fn ndims(&self) -> usize {
        self.nd.len().max(2)
    }
    /// More than two dimensions?
    pub fn is_nd(&self) -> bool {
        !self.nd.is_empty()
    }
    /// Size along dimension `d` (0-based); 1 past the last dimension.
    pub fn dim(&self, d: usize) -> usize {
        match (d, self.nd.is_empty()) {
            (0, _) => self.rows,
            (1, true) => self.cols,
            (_, true) => 1,
            (_, false) => self.nd.get(d).copied().unwrap_or(1),
        }
    }
    /// The same elements in a new shape (same number of elements).
    pub fn with_dims(self, dims: &[usize]) -> Matrix {
        Matrix::nd(dims, self.data.to_vec())
    }
    /// New data in the shape of `self`.
    pub fn same_shape(&self, data: Vec<f64>) -> Matrix {
        debug_assert_eq!(data.len(), self.data.len());
        Matrix { rows: self.rows, cols: self.cols, data: data.into(), nd: self.nd.clone() }
    }

    /// Element-wise binary op with scalar broadcasting (and row/column broadcasting,
    /// like modern MATLAB/Octave).
    pub fn zip(&self, other: &Matrix, op: &str, f: impl Fn(f64, f64) -> f64) -> Result<Matrix> {
        if self.rows == other.rows && self.cols == other.cols && self.nd == other.nd {
            let data = self.data.iter().zip(&other.data).map(|(&a, &b)| f(a, b)).collect();
            return Ok(self.same_shape(data));
        }
        if self.is_nd() || other.is_nd() {
            return crate::nd::broadcast(self, other, op, f);
        }
        let bc = |a: usize, b: usize| a == b || a == 1 || b == 1;
        if !bc(self.rows, other.rows) || !bc(self.cols, other.cols) {
            return Err(Error::msg(format!(
                "Size mismatch in `{op}`: {}×{} and {}×{}",
                self.rows, self.cols, other.rows, other.cols
            ))
            .hint(if op == "*" || op == "/" {
                "for element-wise operations use `.*` or `./`"
            } else {
                "operands must have equal sizes, or one of them must be a scalar"
            }));
        }
        // a size of 1 stretches to the other one, also when that is 0: [] + 1 is []
        let stretch = |a: usize, b: usize| if a == 1 { b } else { a };
        let rows = stretch(self.rows, other.rows);
        let cols = stretch(self.cols, other.cols);
        let pick = |m: &Matrix, r: usize, c: usize| {
            m.get(if m.rows == 1 { 0 } else { r }, if m.cols == 1 { 0 } else { c })
        };
        let mut out = Matrix::zeros(rows, cols);
        for c in 0..cols {
            for r in 0..rows {
                out.set(r, c, f(pick(self, r, c), pick(other, r, c)));
            }
        }
        Ok(out)
    }

    // ---------------- faer bridge ----------------

    /// Zero-copy faer view of this matrix.
    pub fn view(&self) -> MatRef<'_, f64> {
        MatRef::from_column_major_slice(&self.data, self.rows, self.cols)
    }

    /// Copy a faer matrix into a `Matrix`.
    pub fn from_faer(m: MatRef<'_, f64>) -> Matrix {
        let mut data = Vec::with_capacity(m.nrows() * m.ncols());
        for c in 0..m.ncols() {
            for r in 0..m.nrows() {
                data.push(m[(r, c)]);
            }
        }
        Matrix::new(m.nrows(), m.ncols(), data)
    }

    fn require_square(&self, what: &str) -> Result<()> {
        if self.rows != self.cols {
            return Err(Error::msg(format!("{what} needs a square matrix, got {}×{}", self.rows, self.cols)));
        }
        Ok(())
    }

    fn require_finite(&self, what: &str) -> Result<()> {
        if self.data.iter().any(|x| !x.is_finite()) {
            return Err(Error::msg(format!("{what}: the matrix contains Inf or NaN")));
        }
        Ok(())
    }

    pub fn is_symmetric(&self) -> bool {
        self.rows == self.cols
            && (0..self.rows).all(|i| (0..i).all(|j| (self.get(i, j) - self.get(j, i)).abs() <= 1e-12 * (1.0 + self.get(i, j).abs())))
    }

    // ---------------- products & solves ----------------

    pub fn matmul(&self, b: &Matrix) -> Result<Matrix> {
        if self.is_scalar() || b.is_scalar() {
            return self.zip(b, "*", |x, y| x * y);
        }
        if self.cols != b.rows {
            return Err(Error::msg(format!(
                "Inner matrix dimensions must agree: {}×{} * {}×{}",
                self.rows, self.cols, b.rows, b.cols
            ))
            .hint("did you mean element-wise `.*`?"));
        }
        crate::alloc::numel(&[self.rows, b.cols])?;
        let prod: Mat<f64> = self.view() * b.view();
        Ok(Matrix::from_faer(prod.as_ref()))
    }

    pub fn det(&self) -> Result<f64> {
        self.require_square("det")?;
        if self.is_empty() {
            return Ok(1.0);
        }
        Ok(self.view().determinant())
    }

    /// Solve A X = B: LU with partial pivoting for square A, least squares (QR) otherwise.
    pub fn solve(&self, b: &Matrix) -> Result<Matrix> {
        if self.rows != b.rows {
            return Err(Error::msg(format!(
                "Dimension mismatch in `\\`: {}×{} \\ {}×{}",
                self.rows, self.cols, b.rows, b.cols
            ))
            .hint("A \\ b needs as many rows in b as in A"));
        }
        self.require_finite("solve")?;
        if self.rows != self.cols {
            if self.rows < self.cols {
                return Err(Error::msg(format!(
                    "Underdetermined system ({}×{}): more unknowns than equations",
                    self.rows, self.cols
                ))
                .hint("use pinv(A) * b for the minimum-norm solution"));
            }
            let qr = self.view().qr();
            // A rank-deficient A has a (near-)zero on R's diagonal; back substitution would give Inf/NaN.
            let r = qr.thin_R();
            let rdiag: Vec<f64> = (0..self.cols).map(|i| r[(i, i)].abs()).collect();
            let rmax = rdiag.iter().copied().fold(0.0, f64::max);
            if self.cols > 0 && (rmax == 0.0 || rdiag.iter().any(|&v| v <= self.rows as f64 * f64::EPSILON * rmax)) {
                return Err(Error::msg(format!("Matrix is rank deficient ({}×{}), so the least-squares solution is not unique", self.rows, self.cols))
                    .hint("use pinv(A) * b for the minimum-norm least-squares solution"));
            }
            let mut x = b.view().to_owned();
            qr.solve_lstsq_in_place(x.as_mut());
            return Ok(Matrix::from_faer(x.as_ref().subrows(0, self.cols)));
        }
        let lu = self.view().partial_piv_lu();
        let u = lu.U();
        let n = self.rows;
        let (mut umin, mut umax) = (f64::INFINITY, 0.0f64);
        for i in 0..n {
            let v = u[(i, i)].abs();
            umin = umin.min(v);
            umax = umax.max(v);
        }
        if n > 0 && (umax == 0.0 || umin <= n as f64 * f64::EPSILON * umax) {
            return Err(Error::msg("Matrix is singular to working precision")
                .hint("check rank(A) or cond(A); for a best-fit answer use pinv(A) * b"));
        }
        let mut x = b.view().to_owned();
        lu.solve_in_place(x.as_mut());
        Ok(Matrix::from_faer(x.as_ref()))
    }

    pub fn inv(&self) -> Result<Matrix> {
        self.require_square("inv")?;
        self.solve(&Matrix::eye(self.rows, self.rows))
    }

    pub fn powi(&self, p: i64) -> Result<Matrix> {
        if self.rows != self.cols {
            return Err(Error::msg("Matrix power requires a square matrix").hint("use `.^` for element-wise power"));
        }
        let mut base = if p < 0 { self.inv()? } else { self.clone() };
        let mut e = p.unsigned_abs();
        let mut acc = Matrix::eye(self.rows, self.rows);
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.matmul(&base)?;
            }
            base = base.matmul(&base)?;
            e >>= 1;
        }
        Ok(acc)
    }

    // ---------------- decompositions ----------------

    /// Eigenvalues of a symmetric matrix, ascending.
    pub fn eig_symmetric(&self) -> Result<Vec<f64>> {
        self.require_square("eig")?;
        self.require_finite("eig")?;
        self.view()
            .self_adjoint_eigenvalues(Side::Lower)
            .map_err(|e| Error::msg(format!("eig did not converge ({e:?})")))
    }

    /// Eigenvectors (columns of V) and eigenvalues of a symmetric matrix, ascending.
    pub fn eig_symmetric_vectors(&self) -> Result<(Matrix, Vec<f64>)> {
        self.require_square("eig")?;
        self.require_finite("eig")?;
        let e = self
            .view()
            .self_adjoint_eigen(Side::Lower)
            .map_err(|e| Error::msg(format!("eig did not converge ({e:?})")))?;
        let vals = (0..self.rows).map(|i| e.S()[i]).collect();
        Ok((Matrix::from_faer(e.U()), vals))
    }

    /// Eigenvalues of a general square matrix as (real, imaginary) pairs.
    pub fn eigenvalues(&self) -> Result<Vec<(f64, f64)>> {
        self.require_square("eig")?;
        self.require_finite("eig")?;
        let v = self.view().eigenvalues().map_err(|e| Error::msg(format!("eig did not converge ({e:?})")))?;
        Ok(v.iter().map(|c| (c.re, c.im)).collect())
    }

    /// Eigenvectors and eigenvalues of a general square matrix, as (re, im) parts:
    /// returns (V_re, V_im, values).
    pub fn eigen_general(&self) -> Result<GeneralEigen> {
        self.require_square("eig")?;
        self.require_finite("eig")?;
        let e = self.view().eigen().map_err(|e| Error::msg(format!("eig did not converge ({e:?})")))?;
        let u = e.U();
        let n = self.rows;
        let (mut vr, mut vi) = (Matrix::zeros(n, n), Matrix::zeros(n, n));
        for c in 0..n {
            for r in 0..n {
                vr.set(r, c, u[(r, c)].re);
                vi.set(r, c, u[(r, c)].im);
            }
        }
        let vals = (0..n).map(|i| (e.S()[i].re, e.S()[i].im)).collect();
        Ok((vr, vi, vals))
    }

    /// Generalized eigenvectors and eigenvalues, A v = λ B v, as (V_re, V_im, values).
    ///
    /// Symmetric A with symmetric positive definite B gives real, ascending eigenvalues and
    /// vectors with V' B V = I. Otherwise (QZ) vectors have unit length, and a singular B
    /// gives infinite eigenvalues (NaN where the pencil itself is singular).
    pub fn eigen_generalized(&self, b: &Matrix) -> Result<GeneralEigen> {
        for m in [self, b] {
            m.require_square("eig")?;
            m.require_finite("eig")?;
        }
        if self.rows != b.rows {
            return Err(Error::msg(format!("eig(A, B) needs matrices of the same size, got {}×{} and {}×{}", self.rows, self.cols, b.rows, b.cols)));
        }
        let n = self.rows;
        if n == 0 {
            return Ok((Matrix::zeros(0, 0), Matrix::zeros(0, 0), Vec::new()));
        }
        if self.is_symmetric() && b.is_symmetric() {
            if let Some((v, vals)) = self.eigen_definite(b) {
                return Ok((v, Matrix::zeros(n, n), vals.into_iter().map(|x| (x, 0.0)).collect()));
            }
        }
        let (u, pencil) = self.pencil_eigen(b)?;
        let tol = |m: &Matrix| n as f64 * f64::EPSILON * m.data.iter().map(|x| x * x).sum::<f64>().sqrt();
        let (tol_a, tol_b) = (tol(self), tol(b));
        let imag: Vec<f64> = pencil.iter().map(|p| p.1).collect();
        let mut vals = Vec::with_capacity(n);
        for (re, im, beta) in pencil {
            vals.push(if beta.abs() <= tol_b {
                (if re.hypot(im) <= tol_a { f64::NAN } else { f64::INFINITY }, 0.0)
            } else {
                (re / beta, im / beta)
            });
        }
        let (mut vr, mut vi) = (Matrix::zeros(n, n), Matrix::zeros(n, n));
        let mut c = 0;
        while c < n {
            // a conjugate pair keeps its real part in column c, its imaginary part in c + 1
            let pair = imag[c] != 0.0 && c + 1 < n;
            let im_at = |r: usize| if pair { u.get(r, c + 1) } else { 0.0 };
            let len = (0..n).map(|r| u.get(r, c).powi(2) + im_at(r).powi(2)).sum::<f64>().sqrt();
            let len = if len > 0.0 { len } else { 1.0 };
            for r in 0..n {
                vr.set(r, c, u.get(r, c) / len);
                if pair {
                    vi.set(r, c, im_at(r) / len);
                    vr.set(r, c + 1, u.get(r, c) / len);
                    vi.set(r, c + 1, -im_at(r) / len);
                }
            }
            c += if pair { 2 } else { 1 };
        }
        Ok((vr, vi, vals))
    }

    /// QZ of the real square pencil (A, B): right eigenvectors packed as in LAPACK (a conjugate
    /// pair is stored as its real and imaginary part) and `(re, im, beta)` per eigenvalue,
    /// λ = (re + im i) / beta.
    ///
    /// Calls faer's low-level routine because the `generalized_eigen` wrapper of faer 0.24.4
    /// reserves too little scratch memory and panics for small pencils with complex eigenvalues.
    pub(crate) fn pencil_eigen(&self, b: &Matrix) -> Result<PencilEigen> {
        use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
        use faer::linalg::{evd::ComputeEigenvectors, gevd};
        let n = self.rows;
        let (mut a, mut b) = (self.view().to_owned(), b.view().to_owned());
        let mut u = Mat::<f64>::zeros(n, n);
        let (mut re, mut im, mut beta) = (Diag::<f64>::zeros(n), Diag::<f64>::zeros(n), Diag::<f64>::zeros(n));
        let par = faer::get_global_parallelism();
        // faer 0.24.4's aggressive early deflation (qz_real/mod.rs:2287) computes LAPACK's
        // ND = IHI − KWBOT in usize, which is −1 when the whole window deflates. A release build
        // wraps and the later JW − ND wraps back, so the result is right; with overflow checks (a
        // debug build: every test) it panics, e.g. for a 200×200 random pencil. There the
        // unblocked QZ, which has no deflation window, is used instead.
        let mut params: gevd::GevdParams = faer::Auto::<f64>::auto();
        if cfg!(debug_assertions) {
            params.schur.blocking_threshold = usize::MAX;
        }
        let req = gevd::gevd_scratch::<f64>(n, ComputeEigenvectors::No, ComputeEigenvectors::Yes, par, params.into())
            .and(StackReq::new::<f64>(8 * n + 64));
        gevd::gevd_real(
            a.as_mut(),
            b.as_mut(),
            re.as_mut(),
            im.as_mut(),
            beta.as_mut(),
            None,
            Some(u.as_mut()),
            par,
            MemStack::new(&mut MemBuffer::new(req)),
            params.into(),
        )
        .map_err(|e| Error::msg(format!("the generalized eigenvalue problem did not converge ({e:?})")))?;
        let mut vals: Vec<(f64, f64, f64)> = (0..n).map(|i| (re[i], im[i], beta[i])).collect();
        // faer scales the two halves of a conjugate pair differently, and only the first is
        // consistent with its beta: take the second as its conjugate.
        let mut i = 0;
        while i + 1 < n {
            if vals[i].1 != 0.0 {
                let (re, im, beta) = vals[i];
                vals[i + 1] = (re, -im, beta);
                i += 1;
            }
            i += 1;
        }
        Ok((Matrix::from_faer(u.as_ref()), vals))
    }

    /// Symmetric-definite case through B = R'R; None when B is not (safely) positive definite.
    fn eigen_definite(&self, b: &Matrix) -> Option<(Matrix, Vec<f64>)> {
        let r = b.chol().ok()?;
        let rt = r.transpose();
        let c = rt.solve(&rt.solve(self).ok()?.transpose()).ok()?;
        let c = c.zip(&c.transpose(), "+", |x, y| 0.5 * (x + y)).ok()?;
        let (y, vals) = c.eig_symmetric_vectors().ok()?;
        Some((r.solve(&y).ok()?, vals))
    }

    /// Singular values, largest first.
    pub fn singular_values(&self) -> Result<Vec<f64>> {
        self.require_finite("svd")?;
        if self.is_empty() {
            return Ok(vec![]);
        }
        self.view().singular_values().map_err(|e| Error::msg(format!("svd did not converge ({e:?})")))
    }

    /// Full SVD: A = U * diag(S) * V'.
    pub fn svd(&self) -> Result<(Matrix, Vec<f64>, Matrix)> {
        self.require_finite("svd")?;
        let s = self.view().svd().map_err(|e| Error::msg(format!("svd did not converge ({e:?})")))?;
        let k = self.rows.min(self.cols);
        let vals = (0..k).map(|i| s.S()[i]).collect();
        Ok((Matrix::from_faer(s.U()), vals, Matrix::from_faer(s.V())))
    }

    /// Default rank tolerance, as in MATLAB: max(m, n) * eps * largest singular value.
    pub fn rank_tol(&self, s: &[f64]) -> f64 {
        self.rows.max(self.cols) as f64 * f64::EPSILON * s.first().copied().unwrap_or(0.0)
    }

    /// Moore–Penrose pseudoinverse via the SVD.
    pub fn pinv(&self) -> Result<Matrix> {
        if self.is_empty() {
            return Ok(Matrix::zeros(self.cols, self.rows));
        }
        let (u, s, v) = self.svd()?;
        let tol = self.rank_tol(&s);
        let mut out = Matrix::zeros(self.cols, self.rows);
        for (k, &sk) in s.iter().enumerate() {
            if sk <= tol {
                continue;
            }
            for c in 0..self.rows {
                let uck = u.get(c, k) / sk;
                for r in 0..self.cols {
                    out.data[c * self.cols + r] += v.get(r, k) * uck;
                }
            }
        }
        Ok(out)
    }

    /// Upper-triangular R with R' * R = A (A symmetric positive definite).
    pub fn chol(&self) -> Result<Matrix> {
        self.require_square("chol")?;
        self.require_finite("chol")?;
        if !self.is_symmetric() {
            return Err(Error::msg("chol needs a symmetric matrix"));
        }
        let llt = self
            .view()
            .llt(Side::Lower)
            .map_err(|_| Error::msg("Matrix is not positive definite").hint("check the eigenvalues with eig(A)"))?;
        let l = llt.L();
        let n = self.rows;
        let mut r = Matrix::zeros(n, n);
        for c in 0..n {
            for row in 0..=c {
                r.set(row, c, l[(c, row)]);
            }
        }
        Ok(r)
    }

    /// Thin QR: A = Q * R with Q m×k orthonormal and R k×n upper triangular, k = min(m, n).
    pub fn qr(&self) -> Result<(Matrix, Matrix)> {
        self.require_finite("qr")?;
        let qr = self.view().qr();
        let q = qr.compute_thin_Q();
        let r = qr.thin_R();
        let k = self.rows.min(self.cols);
        let mut rm = Matrix::zeros(k, self.cols);
        for c in 0..self.cols {
            for row in 0..k.min(c + 1) {
                rm.set(row, c, r[(row, c)]);
            }
        }
        Ok((Matrix::from_faer(q.as_ref()), rm))
    }

    /// LU with partial pivoting: P * A = L * U.
    pub fn lu(&self) -> Result<(Matrix, Matrix, Matrix)> {
        self.require_square("lu")?;
        self.require_finite("lu")?;
        let n = self.rows;
        let lu = self.view().partial_piv_lu();
        let l = Matrix::from_faer(lu.L());
        let u = Matrix::from_faer(lu.U());
        let perm = lu.P().arrays().0.to_vec();
        let mut p = Matrix::zeros(n, n);
        for (i, &j) in perm.iter().enumerate() {
            p.set(i, j, 1.0);
        }
        Ok((l, u, p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve_and_inv() {
        let a = Matrix::from_rows(&[vec![4.0, 3.0], vec![6.0, 3.0]]);
        let b = Matrix::col_vec(vec![10.0, 12.0]);
        let x = a.solve(&b).unwrap();
        assert!((x.get(0, 0) - 1.0).abs() < 1e-12);
        assert!((x.get(1, 0) - 2.0).abs() < 1e-12);
        assert!((a.det().unwrap() + 6.0).abs() < 1e-12);
        let i = a.matmul(&a.inv().unwrap()).unwrap();
        assert!((i.get(0, 0) - 1.0).abs() < 1e-12 && i.get(0, 1).abs() < 1e-12);
    }

    fn close(a: &Matrix, b: &Matrix, tol: f64) -> bool {
        a.rows == b.rows && a.cols == b.cols && a.data.iter().zip(&b.data).all(|(x, y)| (x - y).abs() < tol)
    }

    #[test]
    fn decompositions_reconstruct() {
        let a = Matrix::from_rows(&[vec![4.0, 1.0, 2.0], vec![1.0, 5.0, 3.0], vec![2.0, 3.0, 6.0]]);
        let r = a.chol().unwrap();
        assert!(close(&r.transpose().matmul(&r).unwrap(), &a, 1e-12));
        let (q, rr) = a.qr().unwrap();
        assert!(close(&q.matmul(&rr).unwrap(), &a, 1e-12));
        let (l, u, p) = a.lu().unwrap();
        assert!(close(&l.matmul(&u).unwrap(), &p.matmul(&a).unwrap(), 1e-12));
        let (u, s, v) = a.svd().unwrap();
        let mut sd = Matrix::zeros(3, 3);
        for (i, &si) in s.iter().enumerate() {
            sd.set(i, i, si);
        }
        assert!(close(&u.matmul(&sd).unwrap().matmul(&v.transpose()).unwrap(), &a, 1e-12));
        let pinv = a.pinv().unwrap();
        assert!(close(&pinv, &a.inv().unwrap(), 1e-10));
    }

    #[test]
    fn general_eigenvalues_and_least_squares() {
        // rotation-like matrix: eigenvalues ±i
        let a = Matrix::from_rows(&[vec![0.0, -1.0], vec![1.0, 0.0]]);
        let mut ev = a.eigenvalues().unwrap();
        ev.sort_by(|x, y| x.1.total_cmp(&y.1));
        assert!(ev[0].0.abs() < 1e-12 && (ev[0].1 + 1.0).abs() < 1e-12 && (ev[1].1 - 1.0).abs() < 1e-12);
        // fit y = 1 + 2x exactly through 3 points
        let x = Matrix::from_rows(&[vec![1.0, 0.0], vec![1.0, 1.0], vec![1.0, 2.0]]);
        let y = Matrix::col_vec(vec![1.0, 3.0, 5.0]);
        let c = x.solve(&y).unwrap();
        assert!(close(&c, &Matrix::col_vec(vec![1.0, 2.0]), 1e-12));
        // singular matrix is reported
        let s = Matrix::from_rows(&[vec![1.0, 2.0], vec![2.0, 4.0]]);
        assert!(s.solve(&Matrix::col_vec(vec![1.0, 2.0])).is_err());
    }

    #[test]
    fn eig_sym() {
        let a = Matrix::from_rows(&[vec![2.0, 1.0], vec![1.0, 2.0]]);
        let e = a.eig_symmetric().unwrap();
        assert!((e[0] - 1.0).abs() < 1e-10 && (e[1] - 3.0).abs() < 1e-10);
    }
}
