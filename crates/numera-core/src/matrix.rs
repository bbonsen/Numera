//! Dense, column-major `f64` matrix.
//!
//! This is intentionally small. The public API is what the interpreter relies on, so the
//! storage can later be swapped for `faer` without touching the rest of the crate.

use crate::error::{Error, Result};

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
        let mut out = Matrix::zeros(self.rows, b.cols);
        for j in 0..b.cols {
            for k in 0..self.cols {
                let bkj = b.get(k, j);
                if bkj == 0.0 {
                    continue;
                }
                for i in 0..self.rows {
                    out.data[j * self.rows + i] += self.get(i, k) * bkj;
                }
            }
        }
        Ok(out)
    }

    /// LU decomposition with partial pivoting. Returns (LU, perm, sign).
    fn lu(&self) -> Result<(Matrix, Vec<usize>, f64)> {
        if self.rows != self.cols {
            return Err(Error::msg("Matrix must be square"));
        }
        let n = self.rows;
        let mut a = self.clone();
        let mut perm: Vec<usize> = (0..n).collect();
        let mut sign = 1.0;
        for k in 0..n {
            let (p, maxv) = (k..n)
                .map(|i| (i, a.get(i, k).abs()))
                .fold((k, -1.0), |acc, x| if x.1 > acc.1 { x } else { acc });
            if maxv == 0.0 {
                continue; // singular column; det will be 0
            }
            if p != k {
                for c in 0..n {
                    let t = a.get(k, c);
                    a.set(k, c, a.get(p, c));
                    a.set(p, c, t);
                }
                perm.swap(k, p);
                sign = -sign;
            }
            let pivot = a.get(k, k);
            for i in k + 1..n {
                let f = a.get(i, k) / pivot;
                a.set(i, k, f);
                for c in k + 1..n {
                    a.set(i, c, a.get(i, c) - f * a.get(k, c));
                }
            }
        }
        Ok((a, perm, sign))
    }

    pub fn det(&self) -> Result<f64> {
        let (lu, _, sign) = self.lu()?;
        Ok((0..lu.rows).map(|i| lu.get(i, i)).product::<f64>() * sign)
    }

    /// Solve A X = B for square A.
    pub fn solve(&self, b: &Matrix) -> Result<Matrix> {
        if self.rows != b.rows {
            return Err(Error::msg(format!(
                "Dimension mismatch in `\\`: {}×{} \\ {}×{}",
                self.rows, self.cols, b.rows, b.cols
            )));
        }
        if self.rows != self.cols {
            // Least squares via normal equations (adequate for the MVP; QR in faer later).
            let at = self.transpose();
            return at.matmul(self)?.solve(&at.matmul(b)?);
        }
        let n = self.rows;
        let (lu, perm, _) = self.lu()?;
        for i in 0..n {
            if lu.get(i, i).abs() < 1e-14 * self.data.iter().fold(1.0_f64, |m, x| m.max(x.abs())) {
                return Err(Error::msg("Matrix is singular to working precision"));
            }
        }
        let mut x = Matrix::zeros(n, b.cols);
        for col in 0..b.cols {
            let mut y: Vec<f64> = perm.iter().map(|&p| b.get(p, col)).collect();
            for i in 0..n {
                for k in 0..i {
                    y[i] -= lu.get(i, k) * y[k];
                }
            }
            for i in (0..n).rev() {
                for k in i + 1..n {
                    y[i] -= lu.get(i, k) * y[k];
                }
                y[i] /= lu.get(i, i);
            }
            for i in 0..n {
                x.set(i, col, y[i]);
            }
        }
        Ok(x)
    }

    pub fn inv(&self) -> Result<Matrix> {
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

    /// Eigenvalues of a symmetric matrix (Jacobi). General eig arrives with faer.
    pub fn eig_symmetric(&self) -> Result<Vec<f64>> {
        if self.rows != self.cols {
            return Err(Error::msg("eig: matrix must be square"));
        }
        let n = self.rows;
        let mut a = self.clone();
        for _sweep in 0..100 {
            let off: f64 = (0..n).flat_map(|i| (0..n).map(move |j| (i, j))).filter(|(i, j)| i != j).map(|(i, j)| a.get(i, j).powi(2)).sum();
            if off < 1e-22 {
                break;
            }
            for p in 0..n {
                for q in p + 1..n {
                    let apq = a.get(p, q);
                    if apq.abs() < 1e-300 {
                        continue;
                    }
                    let theta = (a.get(q, q) - a.get(p, p)) / (2.0 * apq);
                    let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                    let t = if theta == 0.0 { 1.0 } else { t };
                    let c = 1.0 / (t * t + 1.0).sqrt();
                    let s = t * c;
                    for k in 0..n {
                        let akp = a.get(k, p);
                        let akq = a.get(k, q);
                        a.set(k, p, c * akp - s * akq);
                        a.set(k, q, s * akp + c * akq);
                    }
                    for k in 0..n {
                        let apk = a.get(p, k);
                        let aqk = a.get(q, k);
                        a.set(p, k, c * apk - s * aqk);
                        a.set(q, k, s * apk + c * aqk);
                    }
                }
            }
        }
        let mut ev: Vec<f64> = (0..n).map(|i| a.get(i, i)).collect();
        ev.sort_by(|a, b| a.partial_cmp(b).unwrap());
        Ok(ev)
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

    #[test]
    fn eig_sym() {
        let a = Matrix::from_rows(&[vec![2.0, 1.0], vec![1.0, 2.0]]);
        let e = a.eig_symmetric().unwrap();
        assert!((e[0] - 1.0).abs() < 1e-10 && (e[1] - 3.0).abs() < 1e-10);
    }
}
