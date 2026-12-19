//! Dense, column-major `f64` matrix.
//!
//! Storage is a plain column-major `Vec<f64>`, which is also faer's layout, so
//! [`Matrix::view`] hands it to [faer](https://faer.veganb.tw) without copying.
//! Element-wise work stays here; linear algebra (products, LU, QR, Cholesky, SVD,
//! eigenvalues) is done by faer.

use crate::error::{Error, Result};
use faer::linalg::solvers::{Solve, SolveLstsq};
use faer::{Mat, MatRef, Side};

/// `(V_re, V_im, eigenvalues as (re, im))` from [`Matrix::eigen_general`].
pub type GeneralEigen = (Matrix, Matrix, Vec<(f64, f64)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    /// Column-major storage: element (r, c) lives at `c * rows + r`.
    pub data: Vec<f64>,
}

impl Matrix {
    pub fn new(rows: usize, cols: usize, data: Vec<f64>) -> Self {
        debug_assert_eq!(rows * cols, data.len());
        Matrix { rows, cols, data }
    }
    pub fn filled(rows: usize, cols: usize, v: f64) -> Self {
        Matrix::new(rows, cols, vec![v; rows * cols])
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
        Matrix::new(self.rows, self.cols, self.data.iter().map(|&x| f(x)).collect())
    }

    /// Element-wise binary op with scalar broadcasting (and row/column broadcasting,
    /// like modern MATLAB/Octave).
    pub fn zip(&self, other: &Matrix, op: &str, f: impl Fn(f64, f64) -> f64) -> Result<Matrix> {
        if self.rows == other.rows && self.cols == other.cols {
            let data = self.data.iter().zip(&other.data).map(|(&a, &b)| f(a, b)).collect();
            return Ok(Matrix::new(self.rows, self.cols, data));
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
        let rows = self.rows.max(other.rows);
        let cols = self.cols.max(other.cols);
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
