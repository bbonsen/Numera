//! More linear algebra of roadmap phase 1b: `rcond`, `ordschur` and `expm` of complex
//! matrices.
//!
//! `rcond` gives the reciprocal 1-norm condition number 1 / (‖A‖₁ ‖A⁻¹‖₁) from an LU
//! factorization with partial pivoting; MATLAB estimates ‖A⁻¹‖₁ (LAPACK's `xGECON`), which
//! for small matrices is usually exact, so the values agree there and ours is never larger.
//! `ordschur` reorders a Schur form by swapping adjacent diagonal blocks: Givens rotations
//! for a triangular (complex) T, and for a real quasi-triangular T the direct swapping method
//! of Bai and Demmel (a small Sylvester equation and a QR step, as LAPACK's `dtrexc`), with
//! the 2×2 blocks standardized as `schur` leaves them.

#![allow(clippy::needless_range_loop)]

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::linalg::{lanv2, swap_diag, CM};
use crate::matrix::Matrix;
use crate::value::Value;
use faer::c64;

pub fn register(it: &mut Interpreter) {
    it.register(
        "rcond",
        "r = rcond(A) — reciprocal condition number of the square matrix A in the 1-norm, 1 / (norm(A, 1) * norm(inv(A), 1)).\n  Near 1 for a well-conditioned matrix, near eps (or 0) for a nearly singular one; 0 for an exactly singular one.\n  Example: rcond([1 2; 3 4]) gives 1/21 = 0.0476; rcond(hilb(4)) gives 3.5242e-05.",
        |_, a, _| {
            let m = CM::from_value(a.first().ok_or_else(|| Error::msg("rcond needs a square matrix"))?)?;
            Ok(vec![Value::scalar(rcond(&m)?)])
        },
    );
    it.register(
        "ordschur",
        "[US, TS] = ordschur(U, T, select) — reorder the Schur form A = U*T*U' (from [U, T] = schur(A)) so that the eigenvalues picked by select come first: A = US*TS*US'.\n  select is a logical vector, one entry per diagonal element (both entries of a 2×2 block count as selected if either is),\n  or a vector of cluster numbers (the highest cluster comes first), or a region: \"lhp\" (real part < 0), \"rhp\" (> 0), \"udi\" (inside the unit disk), \"udo\" (outside).\n  A real quasi-triangular T stays real; the order within each group is kept.\n  Example: [U, T] = schur([1 2; 0 3]); [US, TS] = ordschur(U, T, [0 1]) gives diag(TS) = [3; 1].",
        ordschur,
    );
}

/// LU with partial pivoting in place; None if a pivot is exactly zero.
fn lu(a: &CM) -> Option<(CM, Vec<usize>)> {
    let n = a.rows;
    let mut lu = a.clone();
    let mut piv: Vec<usize> = (0..n).collect();
    for k in 0..n {
        let p = (k..n).max_by(|&i, &j| lu.at(i, k).norm().total_cmp(&lu.at(j, k).norm()))?;
        if lu.at(p, k).norm() == 0.0 {
            return None;
        }
        if p != k {
            piv.swap(p, k);
            for c in 0..n {
                let t = lu.at(k, c);
                lu.set(k, c, lu.at(p, c));
                lu.set(p, c, t);
            }
        }
        let d = lu.at(k, k);
        for r in k + 1..n {
            let f = lu.at(r, k) / d;
            lu.set(r, k, f);
            if f != c64::new(0.0, 0.0) {
                for c in k + 1..n {
                    let v = lu.at(r, c) - f * lu.at(k, c);
                    lu.set(r, c, v);
                }
            }
        }
    }
    Some((lu, piv))
}

/// Solve A X = B with the factors of `lu`.
fn lu_solve(lu: &CM, piv: &[usize], b: &CM) -> CM {
    let n = lu.rows;
    let mut x = CM::zeros(n, b.cols);
    for j in 0..b.cols {
        let mut y: Vec<c64> = piv.iter().map(|&p| b.at(p, j)).collect();
        for i in 0..n {
            for k in 0..i {
                let v = y[i] - lu.at(i, k) * y[k];
                y[i] = v;
            }
        }
        for i in (0..n).rev() {
            for k in i + 1..n {
                let v = y[i] - lu.at(i, k) * y[k];
                y[i] = v;
            }
            y[i] /= lu.at(i, i);
        }
        for (i, v) in y.into_iter().enumerate() {
            x.set(i, j, v);
        }
    }
    x
}

pub fn rcond(a: &CM) -> Result<f64> {
    if a.rows != a.cols {
        return Err(Error::msg(format!("rcond needs a square matrix, got {}×{}", a.rows, a.cols)));
    }
    if a.rows == 0 {
        return Ok(f64::INFINITY);
    }
    if a.d.iter().any(|z| z.re.is_nan() || z.im.is_nan()) {
        return Ok(f64::NAN);
    }
    if !a.is_finite() {
        return Ok(0.0);
    }
    let anorm = a.norm1();
    if anorm == 0.0 {
        return Ok(0.0);
    }
    let Some((f, piv)) = lu(a) else { return Ok(0.0) };
    let inv = lu_solve(&f, &piv, &CM::eye(a.rows));
    let inorm = inv.norm1();
    Ok(if inorm.is_finite() { 1.0 / (anorm * inorm) } else { 0.0 })
}

/// e^A of a complex matrix: scaling and squaring with the degree-6 Padé approximant (the
/// method of the real `expm`).
pub fn expm_complex(a: &CM) -> Result<CM> {
    if a.rows != a.cols {
        return Err(Error::msg("expm needs a square matrix"));
    }
    let n = a.rows;
    let norm1 = a.norm1();
    let s = if norm1 > 0.5 { (norm1 / 0.5).log2().ceil() as i32 } else { 0 };
    let x = a.scale(c64::new(2f64.powi(-s), 0.0));
    let c = [1.0, 0.5, 5.0 / 44.0, 1.0 / 66.0, 1.0 / 792.0, 1.0 / 15840.0, 1.0 / 665280.0];
    let mut xk = CM::eye(n);
    let mut num = CM::eye(n);
    let mut den = CM::eye(n);
    for (k, &ck) in c.iter().enumerate().skip(1) {
        xk = xk.mul(&x);
        let term = xk.scale(c64::new(ck, 0.0));
        num = num.add(&term);
        den = if k % 2 == 1 { den.sub(&term) } else { den.add(&term) };
    }
    let (f, piv) = lu(&den).ok_or_else(|| Error::msg("expm: the Padé denominator is singular"))?;
    let mut e = lu_solve(&f, &piv, &num);
    for _ in 0..s {
        e = e.mul(&e);
    }
    Ok(e)
}

// ---------------------------------------------------------------- ordschur

fn ordschur(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.len() != 3 {
        return Err(Error::msg("ordschur needs (U, T, select)"));
    }
    let u = CM::from_value(&a[0])?;
    let t = CM::from_value(&a[1])?;
    let n = t.rows;
    if t.cols != n || u.rows != n || u.cols != n {
        return Err(Error::msg(format!("U and T must be square and of the same size, got {}×{} and {}×{}", u.rows, u.cols, t.rows, t.cols)));
    }
    let region = a[2].text().map(str::to_ascii_lowercase);
    let keys_of = |eigs: &[c64]| -> Result<Vec<f64>> {
        match &region {
            Some(r) => {
                let test: fn(c64) -> bool = match r.as_str() {
                    "lhp" => |z| z.re < 0.0,
                    "rhp" => |z| z.re > 0.0,
                    "udi" => |z| z.norm() < 1.0,
                    "udo" => |z| z.norm() > 1.0,
                    _ => return Err(Error::msg(format!("unknown region \"{r}\"")).hint("use \"lhp\", \"rhp\", \"udi\" or \"udo\", or a logical vector")),
                };
                Ok(eigs.iter().map(|&z| f64::from(u8::from(test(z)))).collect())
            }
            None => {
                let s = a[2].to_matrix()?;
                if s.numel() != n {
                    return Err(Error::msg(format!("select must have one entry per eigenvalue ({n}), got {}", s.numel())));
                }
                Ok(s.data.to_vec())
            }
        }
    };
    if u.is_real() && t.is_real() {
        let (mut u, mut t) = (u.real(), t.real());
        // blocks: (start, size)
        let mut blocks = Vec::new();
        let mut k = 0;
        while k < n {
            let size = if k + 1 < n && t.get(k + 1, k) != 0.0 { 2 } else { 1 };
            blocks.push((k, size));
            k += size;
        }
        let eigs: Vec<c64> = (0..n)
            .map(|k| {
                let b = blocks.iter().find(|(s, z)| k >= *s && k < s + z).expect("a block");
                if b.1 == 1 {
                    c64::new(t.get(k, k), 0.0)
                } else {
                    let (s, a11, a12, a21, a22) = (b.0, t.get(b.0, b.0), t.get(b.0, b.0 + 1), t.get(b.0 + 1, b.0), t.get(b.0 + 1, b.0 + 1));
                    let mean = 0.5 * (a11 + a22);
                    let im = (-(0.25 * (a11 - a22).powi(2) + a12 * a21)).max(0.0).sqrt();
                    c64::new(mean, if k == s { im } else { -im })
                }
            })
            .collect();
        let keys = keys_of(&eigs)?;
        let mut list: Vec<(usize, f64)> = blocks.iter().map(|&(s, z)| (z, keys[s..s + z].iter().copied().fold(f64::NEG_INFINITY, f64::max))).collect();
        // bubble the blocks with higher keys to the front (stable)
        loop {
            let mut swapped = false;
            let mut i = 0;
            while i + 1 < list.len() {
                if list[i].1 < list[i + 1].1 {
                    let start: usize = list[..i].iter().map(|b| b.0).sum();
                    let (p, q) = (list[i].0, list[i + 1].0);
                    swap_real(&mut u, &mut t, start, p, q)?;
                    let (kp, kq) = (list[i].1, list[i + 1].1);
                    // a 2×2 block may come out with real eigenvalues: split it
                    let mut new = Vec::new();
                    for (s, z, key) in [(start, q, kq), (start + q, p, kp)] {
                        if z == 2 && t.get(s + 1, s) == 0.0 {
                            new.push((1, key));
                            new.push((1, key));
                        } else {
                            new.push((z, key));
                        }
                    }
                    let len = new.len();
                    list.splice(i..i + 2, new);
                    i += len - 1;
                    swapped = true;
                } else {
                    i += 1;
                }
            }
            if !swapped {
                break;
            }
        }
        return Ok(vec![Value::Num(u), Value::Num(t)]);
    }
    // complex: T must be upper triangular
    for c in 0..n {
        for r in c + 1..n {
            if t.at(r, c).norm() != 0.0 {
                return Err(Error::msg("for complex input, T must be upper triangular").hint("use [U, T] = schur(A, \"complex\")"));
            }
        }
    }
    let (mut u, mut t) = (u, t);
    let eigs: Vec<c64> = (0..n).map(|k| t.at(k, k)).collect();
    let mut keys = keys_of(&eigs)?;
    loop {
        let mut swapped = false;
        for k in 0..n.saturating_sub(1) {
            if keys[k] < keys[k + 1] {
                swap_diag(&mut u, &mut t, k);
                keys.swap(k, k + 1);
                swapped = true;
            }
        }
        if !swapped {
            break;
        }
    }
    Ok(vec![u.to_value(), t.to_value()])
}

/// Solve the small dense system K x = b (Gaussian elimination with partial pivoting).
fn solve_small(mut k: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| k[i][c].abs().total_cmp(&k[j][c].abs())).expect("rows");
        if k[p][c] == 0.0 {
            return Err(Error::msg("ordschur: two blocks with the same eigenvalues cannot be swapped"));
        }
        k.swap(p, c);
        b.swap(p, c);
        for r in c + 1..n {
            let f = k[r][c] / k[c][c];
            for j in c..n {
                k[r][j] -= f * k[c][j];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for c in (0..n).rev() {
        x[c] = (b[c] - (c + 1..n).map(|j| k[c][j] * x[j]).sum::<f64>()) / k[c][c];
    }
    Ok(x)
}

/// Swap the adjacent diagonal blocks of sizes p and q starting at row k of the real
/// quasi-triangular T, updating U (Bai–Demmel direct swap), then standardize 2×2 blocks.
fn swap_real(u: &mut Matrix, t: &mut Matrix, k: usize, p: usize, q: usize) -> Result<()> {
    let n = t.rows;
    let m = p + q;
    // A11 X − X A22 = A12, vec(X) column-major (p×q)
    let mut kk = vec![vec![0.0; p * q]; p * q];
    let mut rhs = vec![0.0; p * q];
    for j in 0..q {
        for r in 0..p {
            let row = j * p + r;
            rhs[row] = t.get(k + r, k + p + j);
            for s in 0..p {
                kk[row][j * p + s] += t.get(k + r, k + s);
            }
            for i in 0..q {
                kk[row][i * p + r] -= t.get(k + p + i, k + p + j);
            }
        }
    }
    let x = solve_small(kk, rhs)?;
    // M = [−X; I_q] (m×q); Q from its Householder QR (m×m)
    let mut mm = vec![vec![0.0; q]; m];
    for j in 0..q {
        for r in 0..p {
            mm[r][j] = -x[j * p + r];
        }
        mm[p + j][j] = 1.0;
    }
    let mut qm = vec![vec![0.0; m]; m];
    for (i, row) in qm.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for j in 0..q {
        let norm = (j..m).map(|r| mm[r][j] * mm[r][j]).sum::<f64>().sqrt();
        if norm == 0.0 {
            continue;
        }
        let alpha = -norm.copysign(mm[j][j]);
        let mut v = vec![0.0; m];
        v[j] = mm[j][j] - alpha;
        for r in j + 1..m {
            v[r] = mm[r][j];
        }
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv == 0.0 {
            continue;
        }
        // M ← H M, Q ← Q H with H = I − 2 v vᵀ / vᵀv
        for c in 0..q {
            let d: f64 = (0..m).map(|r| v[r] * mm[r][c]).sum::<f64>() * 2.0 / vv;
            for r in 0..m {
                mm[r][c] -= d * v[r];
            }
        }
        for row in qm.iter_mut() {
            let d: f64 = (0..m).map(|c| row[c] * v[c]).sum::<f64>() * 2.0 / vv;
            for c in 0..m {
                row[c] -= d * v[c];
            }
        }
    }
    // T ← Qᵀ T Q on the rows and columns k..k+m; U ← U Q
    for c in k..n {
        let col: Vec<f64> = (0..m).map(|r| t.get(k + r, c)).collect();
        for i in 0..m {
            t.set(k + i, c, (0..m).map(|r| qm[r][i] * col[r]).sum());
        }
    }
    for r in 0..(k + m) {
        let row: Vec<f64> = (0..m).map(|c| t.get(r, k + c)).collect();
        for j in 0..m {
            t.set(r, k + j, (0..m).map(|c| row[c] * qm[c][j]).sum());
        }
    }
    for r in 0..n {
        let row: Vec<f64> = (0..m).map(|c| u.get(r, k + c)).collect();
        for j in 0..m {
            u.set(r, k + j, (0..m).map(|c| row[c] * qm[c][j]).sum());
        }
    }
    // the swapped blocks: exact zeros below them
    for c in k..k + q {
        for r in k + q..k + m {
            t.set(r, c, 0.0);
        }
    }
    for (s, z) in [(k, q), (k + q, p)] {
        if z == 2 {
            standardize(u, t, s);
        }
    }
    Ok(())
}

/// Bring the 2×2 block at k into the standard form of `schur` (equal diagonal for complex
/// eigenvalues, or upper triangular when they are real).
fn standardize(u: &mut Matrix, t: &mut Matrix, k: usize) {
    let n = t.rows;
    let (aa, bb, cc, dd, cs, sn) = lanv2(t.get(k, k), t.get(k, k + 1), t.get(k + 1, k), t.get(k + 1, k + 1));
    for j in k..n {
        let (x, y) = (t.get(k, j), t.get(k + 1, j));
        t.set(k, j, cs * x + sn * y);
        t.set(k + 1, j, -sn * x + cs * y);
    }
    for i in 0..k + 2 {
        let (x, y) = (t.get(i, k), t.get(i, k + 1));
        t.set(i, k, cs * x + sn * y);
        t.set(i, k + 1, -sn * x + cs * y);
    }
    for i in 0..n {
        let (x, y) = (u.get(i, k), u.get(i, k + 1));
        u.set(i, k, cs * x + sn * y);
        u.set(i, k + 1, -sn * x + cs * y);
    }
    t.set(k, k, aa);
    t.set(k, k + 1, bb);
    t.set(k + 1, k, cc);
    t.set(k + 1, k + 1, dd);
}
