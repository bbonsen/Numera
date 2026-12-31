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
    let x = solve(&k, &Matrix::col_vec(c.data.to_vec())).map_err(|_| {
        Error::msg("the Sylvester/Lyapunov equation has no unique solution").hint("this happens when A and -B share an eigenvalue")
    })?;
    Ok(Matrix::new(n, m, x.data.to_vec()))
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
/// The matrix is balanced first (see [`balance`]), as LAPACK's `xGEEV` does.
pub fn eigs(a: &Matrix) -> Result<Vec<(f64, f64)>> {
    if a.rows == 0 {
        return Ok(Vec::new());
    }
    Ok(super::poly::clean(balance(a).eigenvalues()?))
}

/// Similarity scaling D⁻¹ A D, with D diagonal powers of 2, that makes each row and
/// column of the off-diagonal part about equally large (Osborne's iteration, as in
/// LAPACK's `xGEBAL`). Eigenvalues are unchanged and computed more accurately: a
/// companion matrix with coefficients up to 10⁶ loses three digits without it.
pub fn balance(a: &Matrix) -> Matrix {
    balance_scaling(a).0
}

/// A realization (D⁻¹AD, D⁻¹B, CD) with D from balancing A alone. Unlike [`ssbal`], whose
/// B and C pin the scale of the states they touch, this also evens out the decades of a
/// companion form at a time scale far from 1 (poles near 1e-6 rad/s put 1e-24 next to 1).
pub fn balance_abc(a: &Matrix, b: &Matrix, c: &Matrix) -> (Matrix, Matrix, Matrix) {
    let (ab, d) = balance_scaling(a);
    let mut bb = b.clone();
    let mut cb = c.clone();
    for (i, di) in d.iter().enumerate() {
        for j in 0..bb.cols {
            bb.set(i, j, bb.get(i, j) / di);
        }
        for j in 0..cb.rows {
            cb.set(j, i, cb.get(j, i) * di);
        }
    }
    (ab, bb, cb)
}

/// [`balance`], with the diagonal of D.
fn balance_scaling(a: &Matrix) -> (Matrix, Vec<f64>) {
    let mut a = a.clone();
    let n = a.rows;
    let mut scale = vec![1.0; n];
    for _ in 0..100 {
        let mut changed = false;
        for (i, si) in scale.iter_mut().enumerate() {
            let r = (0..n).filter(|&j| j != i).map(|j| a.get(i, j).abs()).sum::<f64>();
            let c = (0..n).filter(|&j| j != i).map(|j| a.get(j, i).abs()).sum::<f64>();
            if r == 0.0 || c == 0.0 || !(r + c).is_finite() {
                continue;
            }
            let d = (r / c).sqrt().log2().round().exp2();
            if d == 1.0 || c * d + r / d >= 0.95 * (c + r) {
                continue;
            }
            changed = true;
            *si *= d;
            for j in 0..n {
                a.set(i, j, a.get(i, j) / d);
                a.set(j, i, a.get(j, i) * d);
            }
        }
        if !changed {
            break;
        }
    }
    (a, scale)
}

/// Orthonormal basis of the column space of `m` (singular values above `tol`).
pub fn orth(m: &Matrix, tol: f64) -> Result<Matrix> {
    if m.rows == 0 || m.cols == 0 {
        return Ok(Matrix::zeros(m.rows, 0));
    }
    let (u, s, _) = m.svd()?;
    let r = s.iter().filter(|&&v| v > tol).count();
    Ok(part(&u, 0, m.rows, 0, r))
}

/// Project (A, B, C) onto the controllable subspace: a staircase (block Arnoldi)
/// reduction with orthonormal blocks. Each rank decision is relative: the first
/// block against the size of B, every later one against the size of A, so the
/// result does not depend on the units of the states, inputs or time.
/// Returns `None` when the realization is already controllable.
fn controllable_part(a: &Matrix, b: &Matrix, c: &Matrix, tol: f64) -> Result<Option<(Matrix, Matrix, Matrix)>> {
    let n = a.rows;
    let nb = fro(b);
    let na = fro(a);
    let mut v = if nb > 0.0 { orth(b, tol * nb)? } else { Matrix::zeros(n, 0) };
    let mut last = v.clone();
    while v.cols < n && last.cols > 0 {
        let mut w = mm(a, &last)?;
        // classical Gram–Schmidt against the basis so far, done twice
        for _ in 0..2 {
            let proj = mm(&v, &mm(&v.transpose(), &w)?)?;
            w = sub(&w, &proj);
        }
        let fresh = orth(&w, tol * na)?;
        if fresh.cols == 0 {
            break;
        }
        let k = fresh.cols.min(n - v.cols);
        last = part(&fresh, 0, n, 0, k);
        v = blocks(&[&[&v, &last]]);
    }
    if v.cols == n {
        return Ok(None);
    }
    let vt = v.transpose();
    Ok(Some((mm(&vt, &mm(a, &v)?)?, mm(&vt, b)?, mm(c, &v)?)))
}

/// Minimal realization of a state-space model: removes uncontrollable and
/// unobservable states (Kalman decomposition with orthogonal transformations).
/// The rank decisions are made twice, on two scalings of the states, and a state goes only
/// when both find it redundant: [`ssbal`] (rows and columns of [A B; C 0]) keeps round-off
/// entries small, and [`balance_abc`] (A alone) evens out a companion form at a time scale
/// far from 1, where poles near 1e-6 rad/s put 1e-24 next to 1. A realization that is
/// already minimal is returned unchanged.
pub fn minreal_ss(a: &Matrix, b: &Matrix, c: &Matrix, tol: f64) -> Result<(Matrix, Matrix, Matrix)> {
    let (mut a, mut b, mut c) = (a.clone(), b.clone(), c.clone());
    if let Some((a1, b1, c1)) = cautious_part(&a, &b, &c, tol)? {
        (a, b, c) = (a1, b1, c1);
    }
    // observability is controllability of the dual (A', C', B')
    if let Some((a1, c1, b1)) = cautious_part(&a.transpose(), &c.transpose(), &b.transpose(), tol)? {
        (a, b, c) = (a1.transpose(), b1.transpose(), c1.transpose());
    }
    Ok((a, b, c))
}

/// [`controllable_part`] under both scalings; the larger part wins.
fn cautious_part(a: &Matrix, b: &Matrix, c: &Matrix, tol: f64) -> Result<Option<(Matrix, Matrix, Matrix)>> {
    let (a1, b1, c1) = ssbal(a, b, c);
    let Some(first) = controllable_part(&a1, &b1, &c1, tol)? else { return Ok(None) };
    let (a2, b2, c2) = balance_abc(a, b, c);
    let Some(second) = controllable_part(&a2, &b2, &c2, tol)? else { return Ok(None) };
    Ok(Some(if second.0.rows > first.0.rows { second } else { first }))
}

/// Diagonal state scaling that balances the rows and columns of [A B; C 0]
/// (Osborne's iteration with powers of 2, like MATLAB's ssbal). The transfer function is unchanged.
pub fn ssbal(a: &Matrix, b: &Matrix, c: &Matrix) -> (Matrix, Matrix, Matrix) {
    let (mut a, mut b, mut c) = (a.clone(), b.clone(), c.clone());
    let n = a.rows;
    for _ in 0..40 {
        let mut changed = false;
        for i in 0..n {
            let mut r = (0..n).filter(|&j| j != i).map(|j| a.get(i, j).abs()).sum::<f64>();
            r += (0..b.cols).map(|j| b.get(i, j).abs()).sum::<f64>();
            let mut cn = (0..n).filter(|&j| j != i).map(|j| a.get(j, i).abs()).sum::<f64>();
            cn += (0..c.rows).map(|j| c.get(j, i).abs()).sum::<f64>();
            if r == 0.0 || cn == 0.0 {
                continue;
            }
            let d = (r / cn).sqrt().log2().round().exp2();
            if d == 1.0 || (cn * d + r / d) >= 0.95 * (cn + r) {
                continue;
            }
            changed = true;
            for j in 0..n {
                a.set(i, j, a.get(i, j) / d);
                a.set(j, i, a.get(j, i) * d);
            }
            for j in 0..b.cols {
                b.set(i, j, b.get(i, j) / d);
            }
            for j in 0..c.rows {
                c.set(j, i, c.get(j, i) * d);
            }
        }
        if !changed {
            break;
        }
    }
    (a, b, c)
}

/// Finite generalized eigenvalues of the square pencil (M, N): M v = λ N v.
fn pencil_eigs(m: &Matrix, n: &Matrix) -> Result<Vec<(f64, f64)>> {
    if m.rows == 0 {
        return Ok(Vec::new());
    }
    let (_, pencil) = m.pencil_eigen(n)?;
    let scale = norm1(m).max(1.0);
    let mut out = Vec::new();
    for (re, im, beta) in pencil {
        let (an, bn) = (re.hypot(im), beta.abs());
        if bn <= 1e-10 * an.max(f64::MIN_POSITIVE) || (an <= 1e-10 * scale && bn <= 1e-10) {
            continue; // infinite, or the pencil is singular
        }
        out.push((re / beta, im / beta));
    }
    Ok(super::poly::clean(out))
}

fn square_zeros(a: &Matrix, b: &Matrix, c: &Matrix, d: &Matrix) -> Result<Vec<(f64, f64)>> {
    let n = a.rows;
    let m = b.cols;
    let pm = blocks(&[&[a, b], &[c, d]]);
    let pn = blocks(&[&[&eye(n), &Matrix::zeros(n, m)], &[&Matrix::zeros(m, n), &Matrix::zeros(m, m)]]);
    pencil_eigs(&pm, &pn)
}

/// Transmission (invariant) zeros of a state-space realization.
pub fn tzero(a: &Matrix, b: &Matrix, c: &Matrix, d: &Matrix) -> Result<Vec<(f64, f64)>> {
    let (p, m) = (c.rows, b.cols);
    if p == m {
        return square_zeros(a, b, c, d);
    }
    // Non-square: the zeros are common to the square systems obtained with two
    // generic projections of the extra outputs (or inputs).
    let k = p.min(m);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    };
    let mut sets = Vec::new();
    for _ in 0..2 {
        let z = if p > m {
            let w = Matrix::new(k, p, (0..k * p).map(|_| rnd()).collect());
            square_zeros(a, b, &mm(&w, c)?, &mm(&w, d)?)?
        } else {
            let v = Matrix::new(m, k, (0..m * k).map(|_| rnd()).collect());
            square_zeros(a, &mm(b, &v)?, c, &mm(d, &v)?)?
        };
        sets.push(z);
    }
    let close = |x: &(f64, f64), y: &(f64, f64)| (x.0 - y.0).hypot(x.1 - y.1) <= 1e-6 * x.0.hypot(x.1).max(1.0);
    Ok(sets[0].iter().filter(|z| sets[1].iter().any(|w| close(z, w))).copied().collect())
}

