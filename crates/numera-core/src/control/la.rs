//! Small dense-matrix helpers for the control toolbox. State-space blocks are
//! often empty (0 states, 0 inputs), so these handle zero sizes explicitly
//! instead of relying on scalar broadcasting.

use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// Product with strict dimension checks; zero inner dimension gives zeros.
pub fn mm(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    if a.cols != b.rows {
        return Err(Error::msg(format!("internal size mismatch: {}×{} * {}×{}", a.rows, a.cols, b.rows, b.cols)));
    }
    if a.rows == 0 || b.cols == 0 || a.cols == 0 {
        return Ok(Matrix::zeros(a.rows, b.cols));
    }
    a.matmul(b)
}

pub fn add(a: &Matrix, b: &Matrix) -> Matrix {
    debug_assert!(a.rows == b.rows && a.cols == b.cols);
    Matrix::new(a.rows, a.cols, a.data.iter().zip(&b.data).map(|(x, y)| x + y).collect())
}

pub fn sub(a: &Matrix, b: &Matrix) -> Matrix {
    debug_assert!(a.rows == b.rows && a.cols == b.cols);
    Matrix::new(a.rows, a.cols, a.data.iter().zip(&b.data).map(|(x, y)| x - y).collect())
}

pub fn scale(a: &Matrix, k: f64) -> Matrix {
    a.map(|v| v * k)
}

pub fn eye(n: usize) -> Matrix {
    Matrix::eye(n, n)
}

/// Solve A X = B for square A, accepting empty systems.
pub fn solve(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    if a.rows == 0 {
        return Ok(Matrix::zeros(0, b.cols));
    }
    a.solve(b)
}

pub fn inv(a: &Matrix) -> Result<Matrix> {
    solve(a, &eye(a.rows))
}

/// Assemble a block matrix. Every block in a block-row has that row's height,
/// every block in a block-column has that column's width.
pub fn blocks(rows: &[&[&Matrix]]) -> Matrix {
    let heights: Vec<usize> = rows.iter().map(|r| r[0].rows).collect();
    let widths: Vec<usize> = rows[0].iter().map(|m| m.cols).collect();
    let mut out = Matrix::zeros(heights.iter().sum(), widths.iter().sum());
    let mut r0 = 0;
    for (i, row) in rows.iter().enumerate() {
        let mut c0 = 0;
        for (j, m) in row.iter().enumerate() {
            debug_assert!(m.rows == heights[i] && m.cols == widths[j], "block ({i}, {j}) has the wrong size");
            for c in 0..m.cols {
                for r in 0..m.rows {
                    out.set(r0 + r, c0 + c, m.get(r, c));
                }
            }
            c0 += widths[j];
        }
        r0 += heights[i];
    }
    out
}

/// Rows r0..r1, columns c0..c1.
pub fn part(m: &Matrix, r0: usize, r1: usize, c0: usize, c1: usize) -> Matrix {
    let mut out = Matrix::zeros(r1 - r0, c1 - c0);
    for c in c0..c1 {
        for r in r0..r1 {
            out.set(r - r0, c - c0, m.get(r, c));
        }
    }
    out
}

pub fn fro(m: &Matrix) -> f64 {
    m.data.iter().map(|v| v * v).sum::<f64>().sqrt()
}

pub fn norm1(m: &Matrix) -> f64 {
    (0..m.cols).map(|c| (0..m.rows).map(|r| m.get(r, c).abs()).sum::<f64>()).fold(0.0, f64::max)
}

pub fn symmetrize(m: &Matrix) -> Matrix {
    scale(&add(m, &m.transpose()), 0.5)
}

/// Kronecker product.
pub fn kron(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = Matrix::zeros(a.rows * b.rows, a.cols * b.cols);
    for ac in 0..a.cols {
        for ar in 0..a.rows {
            let v = a.get(ar, ac);
            if v == 0.0 {
                continue;
            }
            for bc in 0..b.cols {
                for br in 0..b.rows {
                    out.set(ar * b.rows + br, ac * b.cols + bc, v * b.get(br, bc));
                }
            }
        }
    }
    out
}

/// Solve the Sylvester equation A X + X B = C (Kronecker form; fine for the
/// small matrices of control design).
pub fn sylvester(a: &Matrix, b: &Matrix, c: &Matrix) -> Result<Matrix> {
    let (n, m) = (a.rows, b.rows);
    if n * m > 1600 {
        return Err(Error::msg(format!("the equation is too large for this solver ({n}×{m})")).hint("systems up to 40 states are supported"));
    }
    let k = add(&kron(&eye(m), a), &kron(&b.transpose(), &eye(n)));
    let x = solve(&k, &Matrix::col_vec(c.data.clone())).map_err(|_| {
        Error::msg("the Sylvester/Lyapunov equation has no unique solution").hint("this happens when A and -B share an eigenvalue")
    })?;
    Ok(Matrix::new(n, m, x.data))
}

/// Continuous Lyapunov equation A X + X A' + Q = 0.
pub fn lyap(a: &Matrix, q: &Matrix) -> Result<Matrix> {
    Ok(symmetrize(&sylvester(a, &a.transpose(), &scale(q, -1.0))?))
}

/// Principal matrix square root (Denman–Beavers iteration).
fn sqrtm(a: &Matrix) -> Result<Matrix> {
    let n = a.rows;
    let (mut y, mut z) = (a.clone(), eye(n));
    for _ in 0..100 {
        let yi = inv(&y)?;
        let zi = inv(&z)?;
        let y1 = scale(&add(&y, &zi), 0.5);
        let z1 = scale(&add(&z, &yi), 0.5);
        let d = fro(&sub(&y1, &y));
        y = y1;
        z = z1;
        if d <= 1e-14 * fro(&y) {
            return Ok(y);
        }
    }
    Ok(y)
}

/// Principal matrix logarithm by inverse scaling and squaring.
pub fn logm(a: &Matrix) -> Result<Matrix> {
    let n = a.rows;
    if a.eigenvalues()?.iter().any(|&(re, im)| im.abs() <= 1e-12 * re.abs().max(1.0) && re <= 0.0) {
        return Err(Error::msg("the matrix has an eigenvalue on the closed negative real axis, so it has no real logarithm"));
    }
    let mut x = a.clone();
    let mut k = 0;
    while norm1(&sub(&x, &eye(n))) > 0.25 && k < 60 {
        x = sqrtm(&x)?;
        k += 1;
    }
    // log(X) = 2 atanh(Y), Y = (X - I)(X + I)^-1
    let y = mm(&sub(&x, &eye(n)), &inv(&add(&x, &eye(n)))?)?;
    let y2 = mm(&y, &y)?;
    let mut term = y.clone();
    let mut sum = y.clone();
    for j in 1..60 {
        term = mm(&term, &y2)?;
        let t = scale(&term, 1.0 / (2 * j + 1) as f64);
        sum = add(&sum, &t);
        if fro(&t) <= 1e-17 * fro(&sum) {
            break;
        }
    }
    Ok(scale(&sum, 2.0 * 2f64.powi(k)))
}

/// Eigenvalues as (re, im), empty for a 0×0 matrix.
pub fn eigs(a: &Matrix) -> Result<Vec<(f64, f64)>> {
    if a.rows == 0 {
        return Ok(Vec::new());
    }
    Ok(super::poly::clean(a.eigenvalues()?))
}
