//! Controller design: controllability/observability, pole placement and LQR.

use super::la::{self, mm};
use super::poly;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

pub fn ctrb(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    check_ab(a, b)?;
    let n = a.rows;
    let mut blocks = vec![b.clone()];
    for i in 1..n {
        let next = mm(a, &blocks[i - 1])?;
        blocks.push(next);
    }
    let refs: Vec<&Matrix> = blocks.iter().collect();
    Ok(if n == 0 { Matrix::zeros(0, 0) } else { la::blocks(&[&refs]) })
}

pub fn obsv(a: &Matrix, c: &Matrix) -> Result<Matrix> {
    Ok(ctrb(&a.transpose(), &c.transpose())?.transpose())
}

fn check_ab(a: &Matrix, b: &Matrix) -> Result<()> {
    if a.rows != a.cols {
        return Err(Error::msg(format!("A must be square, got {}×{}", a.rows, a.cols)));
    }
    if b.rows != a.rows {
        return Err(Error::msg(format!("B must have {} rows (one per state), got {}×{}", a.rows, b.rows, b.cols)));
    }
    Ok(())
}

/// State feedback K with eig(A - B K) = p.
pub fn place(a: &Matrix, b: &Matrix, p: &[(f64, f64)]) -> Result<Matrix> {
    check_ab(a, b)?;
    let (n, m) = (a.rows, b.cols);
    if p.len() != n {
        return Err(Error::msg(format!("give {n} desired poles (one per state), got {}", p.len())));
    }
    if !poly::conjugate_pairs(p) {
        return Err(Error::msg("complex poles must come in conjugate pairs").hint("give [re im] rows for both, e.g. [-1 2; -1 -2]"));
    }
    if m == 1 {
        // Ackermann: K = [0 … 0 1] Wc^-1 φ(A)
        let wc = ctrb(a, b)?;
        let mut en = Matrix::zeros(n, 1);
        en.set(n - 1, 0, 1.0);
        let row = la::solve(&wc.transpose(), &en)
            .map_err(|_| Error::msg("the system is not controllable, so its poles cannot all be placed").hint("check rank(ctrb(A, B))"))?;
        let phi = poly::polyvalm(&poly::from_roots(p), a)?;
        return mm(&row.transpose(), &phi);
    }
    // Multi-input: solve A X - X Λ = B G for a generic G, then K = G X^-1.
    let lam = real_block_diag(p);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    };
    for _ in 0..8 {
        let g = Matrix::new(m, n, (0..m * n).map(|_| rnd()).collect());
        let x = match la::sylvester(a, &la::scale(&lam, -1.0), &mm(b, &g)?) {
            Ok(x) => x,
            Err(_) => {
                return Err(Error::msg("a desired pole equals an open-loop pole with this method").hint("move the desired pole slightly"));
            }
        };
        let Ok(xi) = la::inv(&x) else { continue };
        let k = mm(&g, &xi)?;
        let cl = la::sub(a, &mm(b, &k)?);
        if eig_match(&la::eigs(&cl)?, p) {
            return Ok(k);
        }
    }
    Err(Error::msg("pole placement failed: the system is not controllable, or the poles are too hard to place accurately")
        .hint("check rank(ctrb(A, B)); repeated poles need more inputs than their multiplicity"))
}

/// Real block-diagonal matrix with the given eigenvalues.
fn real_block_diag(p: &[(f64, f64)]) -> Matrix {
    let n = p.len();
    let mut l = Matrix::zeros(n, n);
    let mut i = 0;
    let mut sorted: Vec<(f64, f64)> = p.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.abs().total_cmp(&a.1.abs())).then(b.1.total_cmp(&a.1)));
    while i < n {
        let (re, im) = sorted[i];
        if im.abs() <= 1e-10 * re.abs().max(1.0) {
            l.set(i, i, re);
            i += 1;
        } else {
            l.set(i, i, re);
            l.set(i + 1, i + 1, re);
            l.set(i, i + 1, im.abs());
            l.set(i + 1, i, -im.abs());
            i += 2;
        }
    }
    l
}

fn eig_match(got: &[(f64, f64)], want: &[(f64, f64)]) -> bool {
    let mut used = vec![false; got.len()];
    want.iter().all(|w| {
        let scale = 1e-5 * (w.0.hypot(w.1)).max(1.0);
        match (0..got.len()).filter(|&i| !used[i]).find(|&i| (got[i].0 - w.0).hypot(got[i].1 - w.1) <= scale) {
            Some(i) => {
                used[i] = true;
                true
            }
            None => false,
        }
    })
}

fn check_qr(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix) -> Result<()> {
    check_ab(a, b)?;
    let (n, m) = (a.rows, b.cols);
    if q.rows != n || q.cols != n {
        return Err(Error::msg(format!("Q must be {n}×{n}, got {}×{}", q.rows, q.cols)));
    }
    if r.rows != m || r.cols != m {
        return Err(Error::msg(format!("R must be {m}×{m}, got {}×{}", r.rows, r.cols)));
    }
    if !q.is_symmetric() || !r.is_symmetric() {
        return Err(Error::msg("Q and R must be symmetric"));
    }
    if r.chol().is_err() {
        return Err(Error::msg("R must be positive definite").hint("e.g. R = eye(m) or a positive scalar for one input"));
    }
    Ok(())
}

/// Solve the continuous algebraic Riccati equation
/// A'X + XA - XBR⁻¹B'X + Q = 0 for the stabilizing X.
///
/// Matrix-sign-function method on the Hamiltonian, polished with
/// Newton–Kleinman steps.
pub fn care(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix) -> Result<Matrix> {
    check_qr(a, b, q, r)?;
    let n = a.rows;
    if n == 0 {
        return Ok(Matrix::zeros(0, 0));
    }
    let not_stab = || {
        Error::msg("the Riccati equation has no stabilizing solution")
            .hint("(A, B) must be stabilizable and (A, Q) must have no unobservable modes on the imaginary axis")
    };
    let rib = la::solve(r, &b.transpose())?; // R^-1 B'
    let g = mm(b, &rib)?;
    let h = la::blocks(&[&[a, &la::scale(&g, -1.0)], &[&la::scale(q, -1.0), &la::scale(&a.transpose(), -1.0)]]);
    let mut z = h;
    for _ in 0..100 {
        let zi = la::inv(&z).map_err(|_| not_stab())?;
        let c = (la::fro(&z) / la::fro(&zi)).sqrt();
        let z1 = la::scale(&la::add(&la::scale(&z, 1.0 / c), &la::scale(&zi, c)), 0.5);
        let d = la::fro(&la::sub(&z1, &z));
        z = z1;
        if d <= 1e-13 * la::fro(&z) {
            break;
        }
    }
    let w11 = la::part(&z, 0, n, 0, n);
    let w12 = la::part(&z, 0, n, n, 2 * n);
    let w21 = la::part(&z, n, 2 * n, 0, n);
    let w22 = la::part(&z, n, 2 * n, n, 2 * n);
    let i = la::eye(n);
    let lhs = la::blocks(&[&[&w12], &[&la::add(&w22, &i)]]);
    let rhs = la::scale(&la::blocks(&[&[&la::add(&w11, &i)], &[&w21]]), -1.0);
    let mut x = la::symmetrize(&lhs.solve(&rhs).map_err(|_| not_stab())?);
    // Newton–Kleinman refinement
    for _ in 0..3 {
        let k = mm(&rib, &x)?;
        let acl = la::sub(a, &mm(b, &k)?);
        if la::eigs(&acl)?.iter().any(|e| e.0 >= 0.0) {
            break;
        }
        let rhs = la::add(q, &mm(&k.transpose(), &mm(r, &k)?)?);
        let Ok(xn) = la::lyap(&acl.transpose(), &rhs) else { break };
        x = xn;
    }
    let k = mm(&rib, &x)?;
    let acl = la::sub(a, &mm(b, &k)?);
    if la::eigs(&acl)?.iter().any(|e| e.0 >= -1e-12) || x.data.iter().any(|v| !v.is_finite()) {
        return Err(not_stab());
    }
    Ok(x)
}

/// Solve the discrete algebraic Riccati equation
/// X = A'XA - A'XB (R + B'XB)⁻¹ B'XA + Q (structured doubling algorithm).
pub fn dare(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix) -> Result<Matrix> {
    check_qr(a, b, q, r)?;
    let n = a.rows;
    if n == 0 {
        return Ok(Matrix::zeros(0, 0));
    }
    let not_stab = || {
        Error::msg("the discrete Riccati equation has no stabilizing solution")
            .hint("(A, B) must be stabilizable and (A, Q) must have no unobservable modes on the unit circle")
    };
    let mut ak = a.clone();
    let mut gk = mm(b, &la::solve(r, &b.transpose())?)?;
    let mut hk = q.clone();
    let i = la::eye(n);
    for _ in 0..100 {
        let w = la::inv(&la::add(&i, &mm(&gk, &hk)?)).map_err(|_| not_stab())?;
        let a1 = mm(&ak, &mm(&w, &ak)?)?;
        let g1 = la::add(&gk, &mm(&ak, &mm(&w, &mm(&gk, &ak.transpose())?)?)?);
        let h1 = la::add(&hk, &mm(&ak.transpose(), &mm(&hk, &mm(&w, &ak)?)?)?);
        let d = la::fro(&la::sub(&h1, &hk));
        ak = a1;
        gk = g1;
        hk = h1;
        if d <= 1e-14 * la::fro(&hk) {
            break;
        }
    }
    let x = la::symmetrize(&hk);
    if x.data.iter().any(|v| !v.is_finite()) {
        return Err(not_stab());
    }
    Ok(x)
}

/// Continuous LQR: K = R⁻¹B'X.
pub fn lqr(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix) -> Result<(Matrix, Matrix)> {
    let x = care(a, b, q, r)?;
    let k = la::solve(r, &mm(&b.transpose(), &x)?)?;
    Ok((k, x))
}

/// Discrete LQR: K = (R + B'XB)⁻¹ B'XA.
pub fn dlqr(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix) -> Result<(Matrix, Matrix)> {
    let x = dare(a, b, q, r)?;
    let bx = mm(&b.transpose(), &x)?;
    let k = la::solve(&la::add(r, &mm(&bx, b)?), &mm(&bx, a)?)?;
    let cl = la::sub(a, &mm(b, &k)?);
    if la::eigs(&cl)?.iter().any(|e| e.0.hypot(e.1) >= 1.0 - 1e-12) {
        return Err(Error::msg("the discrete Riccati equation has no stabilizing solution")
            .hint("(A, B) must be stabilizable and (A, Q) must have no unobservable modes on the unit circle"));
    }
    Ok((k, x))
}

/// Kalman estimator gain for x' = Ax + Gw, y = Cx + v with E[ww'] = Q, E[vv'] = R,
/// E[wv'] = N: returns (L, P) with P the steady-state error covariance.
/// Continuous: L = (P C' + N̄) R⁻¹. Discrete (predictor form):
/// L = (A P C' + N̄)(C P C' + R)⁻¹.
pub fn kalman_gain(a: &Matrix, g: &Matrix, c: &Matrix, q: &Matrix, r: &Matrix, n: Option<&Matrix>, discrete: bool) -> Result<(Matrix, Matrix)> {
    let nx = a.rows;
    let p = c.rows;
    if g.rows != nx || c.cols != nx {
        return Err(Error::msg("the sizes of A, G and C do not match"));
    }
    if q.rows != g.cols || q.cols != g.cols {
        return Err(Error::msg(format!("Q must be {0}×{0} (one row per noise input), got {1}×{2}", g.cols, q.rows, q.cols)));
    }
    if r.rows != p || r.cols != p {
        return Err(Error::msg(format!("R must be {p}×{p} (one row per measurement), got {}×{}", r.rows, r.cols)));
    }
    let qb = la::symmetrize(&mm(g, &mm(q, &g.transpose())?)?);
    let nb = match n {
        Some(nm) => mm(g, nm)?,
        None => Matrix::zeros(nx, p),
    };
    let has_n = nb.data.iter().any(|v| *v != 0.0);
    if discrete {
        // with a cross term, DARE on Ã = A - N̄ R⁻¹ C and Q̃ = Q̄ - N̄ R⁻¹ N̄'
        let (ad, qd) = if has_n {
            let rin = la::solve(r, &nb.transpose())?;
            (la::sub(a, &mm(&rin.transpose(), c)?), la::symmetrize(&la::sub(&qb, &mm(&nb, &rin)?)))
        } else {
            (a.clone(), qb.clone())
        };
        let x = dare(&ad.transpose(), &c.transpose(), &qd, r)?;
        let s = la::add(&mm(c, &mm(&x, &c.transpose())?)?, r);
        let l = mm(&la::add(&mm(a, &mm(&x, &c.transpose())?)?, &nb), &la::inv(&s)?)?;
        return Ok((l, x));
    }
    // cross term: Ã = A - N̄ R⁻¹ C, Q̃ = Q̄ - N̄ R⁻¹ N̄'
    let rin = la::solve(r, &nb.transpose())?; // R⁻¹ N̄'
    let at = la::sub(a, &mm(&rin.transpose(), c)?);
    let qt = la::symmetrize(&la::sub(&qb, &mm(&nb, &rin)?));
    let x = care(&at.transpose(), &c.transpose(), &qt, r)?;
    let l = la::solve(r, &la::add(&mm(c, &x)?, &nb.transpose()))?.transpose();
    Ok((l, x))
}
