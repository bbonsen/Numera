//! Matrices of expressions: arithmetic, Jacobians, determinants, inverses and linear solves.

use crate::algebra::cancel;
use crate::calculus::diff;
use crate::expr::Expr;

/// A dense matrix of expressions in column-major order (like Numera's numeric matrices).
#[derive(Clone, Debug, PartialEq)]
pub struct SymMatrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<Expr>,
    /// For a symbolic function such as `f(x) = x^2` or `y(t)`: its arguments; empty for a
    /// plain expression.
    pub args: Vec<Expr>,
}

impl SymMatrix {
    pub fn new(rows: usize, cols: usize, data: Vec<Expr>) -> SymMatrix {
        assert_eq!(rows * cols, data.len());
        SymMatrix { rows, cols, data, args: vec![] }
    }
    pub fn scalar(e: Expr) -> SymMatrix {
        SymMatrix { rows: 1, cols: 1, data: vec![e], args: vec![] }
    }
    pub fn zeros(rows: usize, cols: usize) -> SymMatrix {
        SymMatrix { rows, cols, data: vec![Expr::zero(); rows * cols], args: vec![] }
    }
    pub fn identity(n: usize) -> SymMatrix {
        let mut m = SymMatrix::zeros(n, n);
        for i in 0..n {
            m.set(i, i, Expr::one());
        }
        m
    }
    /// From rows of expressions.
    pub fn from_rows(rows: Vec<Vec<Expr>>) -> SymMatrix {
        let r = rows.len();
        let c = rows.first().map_or(0, |x| x.len());
        let mut m = SymMatrix::zeros(r, c);
        for (i, row) in rows.into_iter().enumerate() {
            for (j, e) in row.into_iter().enumerate() {
                m.set(i, j, e);
            }
        }
        m
    }
    pub fn is_scalar(&self) -> bool {
        self.rows == 1 && self.cols == 1
    }
    pub fn numel(&self) -> usize {
        self.data.len()
    }
    pub fn get(&self, r: usize, c: usize) -> &Expr {
        &self.data[c * self.rows + r]
    }
    pub fn set(&mut self, r: usize, c: usize, e: Expr) {
        self.data[c * self.rows + r] = e;
    }
    pub fn map(&self, f: impl Fn(&Expr) -> Expr) -> SymMatrix {
        SymMatrix { rows: self.rows, cols: self.cols, data: self.data.iter().map(f).collect(), args: self.args.clone() }
    }
    pub fn transpose(&self) -> SymMatrix {
        let mut m = SymMatrix::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                m.set(c, r, self.get(r, c).clone());
            }
        }
        m
    }
    /// Element-wise combination with scalar broadcasting.
    pub fn zip(&self, o: &SymMatrix, f: impl Fn(&Expr, &Expr) -> Expr) -> Result<SymMatrix, String> {
        let args = if self.args.is_empty() { o.args.clone() } else { self.args.clone() };
        if self.is_scalar() {
            return Ok(SymMatrix { args, ..o.map(|b| f(&self.data[0], b)) });
        }
        if o.is_scalar() {
            return Ok(SymMatrix { args, ..self.map(|a| f(a, &o.data[0])) });
        }
        if (self.rows, self.cols) != (o.rows, o.cols) {
            return Err(format!("sizes differ: {}×{} and {}×{}", self.rows, self.cols, o.rows, o.cols));
        }
        Ok(SymMatrix {
            rows: self.rows,
            cols: self.cols,
            data: self.data.iter().zip(&o.data).map(|(a, b)| f(a, b)).collect(),
            args,
        })
    }
    pub fn matmul(&self, o: &SymMatrix) -> Result<SymMatrix, String> {
        if self.is_scalar() || o.is_scalar() {
            return self.zip(o, |a, b| a * b);
        }
        if self.cols != o.rows {
            return Err(format!("inner dimensions differ: {}×{} times {}×{}", self.rows, self.cols, o.rows, o.cols));
        }
        let mut m = SymMatrix::zeros(self.rows, o.cols);
        for i in 0..self.rows {
            for j in 0..o.cols {
                let terms = (0..self.cols).map(|k| self.get(i, k) * o.get(k, j)).collect();
                m.set(i, j, Expr::add(terms));
            }
        }
        Ok(m)
    }
    /// Jacobian of the vector `self` with respect to `vars`.
    pub fn jacobian(&self, vars: &[Expr]) -> SymMatrix {
        let n = self.numel();
        let mut m = SymMatrix::zeros(n, vars.len());
        for (i, f) in self.data.iter().enumerate() {
            for (j, v) in vars.iter().enumerate() {
                m.set(i, j, diff(f, v));
            }
        }
        m
    }
    fn to_rows(&self) -> Vec<Vec<Expr>> {
        (0..self.rows).map(|r| (0..self.cols).map(|c| self.get(r, c).clone()).collect()).collect()
    }
    /// Determinant (cofactor expansion up to 3×3, elimination beyond).
    pub fn det(&self) -> Result<Expr, String> {
        if self.rows != self.cols {
            return Err("the matrix must be square".into());
        }
        Ok(cancel(&det_rows(&self.to_rows())))
    }
    /// Inverse by Gauss–Jordan elimination.
    pub fn inv(&self) -> Result<SymMatrix, String> {
        if self.rows != self.cols {
            return Err("the matrix must be square".into());
        }
        let n = self.rows;
        let mut out = SymMatrix::zeros(n, n);
        let mut rows = self.to_rows();
        for (i, row) in rows.iter_mut().enumerate() {
            for j in 0..n {
                row.push(if i == j { Expr::one() } else { Expr::zero() });
            }
        }
        reduce(&mut rows, n)?;
        for (i, row) in rows.iter().enumerate() {
            for j in 0..n {
                out.set(i, j, row[n + j].clone());
            }
        }
        Ok(out)
    }
    /// Solve `self · X = b`.
    pub fn solve(&self, b: &SymMatrix) -> Result<SymMatrix, String> {
        if self.rows != self.cols || b.rows != self.rows {
            return Err("A\\b needs a square A with as many rows as b".into());
        }
        let n = self.rows;
        let mut rows = self.to_rows();
        for (i, row) in rows.iter_mut().enumerate() {
            for j in 0..b.cols {
                row.push(b.get(i, j).clone());
            }
        }
        reduce(&mut rows, n)?;
        let mut x = SymMatrix::zeros(n, b.cols);
        for (i, row) in rows.iter().enumerate() {
            for j in 0..b.cols {
                x.set(i, j, row[n + j].clone());
            }
        }
        Ok(x)
    }
}

fn det_rows(m: &[Vec<Expr>]) -> Expr {
    let n = m.len();
    match n {
        0 => Expr::one(),
        1 => m[0][0].clone(),
        2 => &m[0][0] * &m[1][1] - &m[0][1] * &m[1][0],
        3 => {
            let mut terms = Vec::new();
            for j in 0..3 {
                let minor: Vec<Vec<Expr>> = (1..3).map(|r| (0..3).filter(|&c| c != j).map(|c| m[r][c].clone()).collect()).collect();
                let s = if j % 2 == 0 { Expr::one() } else { Expr::int(-1) };
                terms.push(s * m[0][j].clone() * det_rows(&minor));
            }
            Expr::add(terms)
        }
        _ => {
            // fraction-free enough: eliminate with cancel after each step
            let mut a = m.to_vec();
            let mut det = Expr::one();
            for col in 0..n {
                let Some(p) = (col..n).find(|&r| !cancel(&a[r][col]).is_zero()) else { return Expr::zero() };
                if p != col {
                    a.swap(p, col);
                    det = det.neg();
                }
                let pv = a[col][col].clone();
                det = cancel(&(det * pv.clone()));
                for r in col + 1..n {
                    let f = cancel(&(a[r][col].clone() / pv.clone()));
                    if f.is_zero() {
                        continue;
                    }
                    for c in col..n {
                        let v = a[r][c].clone() - f.clone() * a[col][c].clone();
                        a[r][c] = cancel(&v);
                    }
                }
            }
            det
        }
    }
}

/// Reduce the augmented rows so the left `n×n` block becomes the identity.
fn reduce(rows: &mut [Vec<Expr>], n: usize) -> Result<(), String> {
    let m = rows.len();
    for col in 0..n {
        let piv = (col..m).find(|&r| !cancel(&rows[r][col]).is_zero()).ok_or_else(|| "the matrix is singular".to_string())?;
        rows.swap(col, piv);
        let pv = rows[col][col].clone();
        for v in rows[col].iter_mut() {
            *v = cancel(&(v.clone() / pv.clone()));
        }
        let prow = rows[col].clone();
        for (r, row) in rows.iter_mut().enumerate() {
            if r == col {
                continue;
            }
            let f = row[col].clone();
            if cancel(&f).is_zero() {
                continue;
            }
            for (v, p) in row.iter_mut().zip(&prow) {
                *v = cancel(&(v.clone() - f.clone() * p.clone()));
            }
        }
    }
    Ok(())
}

/// Solve an augmented system (`n` unknowns, the last column is the right-hand side).
pub fn gauss_jordan(rows: &mut [Vec<Expr>], n: usize) -> Result<Vec<Expr>, String> {
    let m = rows.len();
    let mut pivots = Vec::new();
    let mut r = 0;
    for col in 0..n {
        let Some(p) = (r..m).find(|&i| !cancel(&rows[i][col]).is_zero()) else { continue };
        rows.swap(r, p);
        let pv = rows[r][col].clone();
        for v in rows[r].iter_mut() {
            *v = cancel(&(v.clone() / pv.clone()));
        }
        let prow = rows[r].clone();
        for (i, row) in rows.iter_mut().enumerate() {
            if i == r {
                continue;
            }
            let f = row[col].clone();
            if f.is_zero() {
                continue;
            }
            for (v, pv) in row.iter_mut().zip(&prow) {
                *v = cancel(&(v.clone() - f.clone() * pv.clone()));
            }
        }
        pivots.push(col);
        r += 1;
    }
    if rows[r..].iter().any(|row| !row[n].is_zero()) {
        return Err("the equations are inconsistent: there is no solution".into());
    }
    if pivots.len() < n {
        return Err("the equations do not determine every unknown (infinitely many solutions)".into());
    }
    Ok((0..n).map(|i| rows[i][n].clone()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::Func;

    #[test]
    fn jacobian_det_inv() {
        let (x, y) = (Expr::sym("x"), Expr::sym("y"));
        let f = SymMatrix::new(2, 1, vec![x.powi(2) * y.clone(), Expr::fun(Func::Sin, x.clone()) + y.clone()]);
        let j = f.jacobian(&[x.clone(), y.clone()]);
        assert_eq!(j.get(0, 0).to_string(), "2*x*y");
        assert_eq!(j.get(1, 0).to_string(), "cos(x)");
        assert_eq!(j.get(0, 1).to_string(), "x^2");
        let s = Expr::sym("s");
        // det(s I - A) for A = [0 1; -2 -3]
        let a = SymMatrix::from_rows(vec![vec![s.clone(), Expr::int(-1)], vec![Expr::int(2), s.clone() + Expr::int(3)]]);
        assert_eq!(a.det().unwrap().to_string(), "s^2 + 3*s + 2");
        let inv = a.inv().unwrap();
        let prod = a.matmul(&inv).unwrap().map(cancel);
        assert_eq!(prod, SymMatrix::identity(2));
        let m4 = SymMatrix::from_rows((0..4).map(|i| (0..4).map(|j| if i == j { s.clone() } else { Expr::int((i + j) as i128 % 2) }).collect()).collect());
        let d = m4.det().unwrap();
        let d3 = det_rows(&m4.to_rows());
        assert_eq!(cancel(&(d - d3)), Expr::zero());
    }
}
