//! General algebraic Riccati equations: an E matrix, cross terms, and indefinite
//! quadratic terms (as in H∞ synthesis).

use super::la::{self, mm};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

fn no_solution() -> Error {
    Error::msg("the Riccati equation has no stabilizing solution")
        .hint("the Hamiltonian must have no eigenvalues on the imaginary axis and a stable invariant subspace complementary to [0; I]")
}

/// Stabilizing solution X of A'X + XA - XGX + Q = 0 with G, Q symmetric (G may be
/// indefinite): the stable invariant subspace [I; X] of H = [A -G; -Q -A'].
/// Matrix sign function, polished with Newton steps.
pub fn ric(a: &Matrix, g: &Matrix, q: &Matrix) -> Result<Matrix> {
    let n = a.rows;
    if n == 0 {
        return Ok(Matrix::zeros(0, 0));
    }
    let h = la::blocks(&[&[a, &la::scale(g, -1.0)], &[&la::scale(q, -1.0), &la::scale(&a.transpose(), -1.0)]]);
    let mut z = h;
    let mut converged = false;
    for _ in 0..100 {
        let zi = la::inv(&z).map_err(|_| no_solution())?;
        let c = (la::fro(&z) / la::fro(&zi)).sqrt();
        let z1 = la::scale(&la::add(&la::scale(&z, 1.0 / c), &la::scale(&zi, c)), 0.5);
        let d = la::fro(&la::sub(&z1, &z));
        z = z1;
        if !la::fro(&z).is_finite() {
            return Err(no_solution());
        }
        if d <= 1e-12 * la::fro(&z) {
            converged = true;
            break;
        }
    }
    if !converged {
        return Err(no_solution()); // eigenvalues on (or very near) the imaginary axis
    }
    let i = la::eye(n);
    let lhs = la::blocks(&[&[&la::part(&z, 0, n, n, 2 * n)], &[&la::add(&la::part(&z, n, 2 * n, n, 2 * n), &i)]]);
    let rhs = la::scale(&la::blocks(&[&[&la::add(&la::part(&z, 0, n, 0, n), &i)], &[&la::part(&z, n, 2 * n, 0, n)]]), -1.0);
    let mut x = la::symmetrize(&lhs.solve(&rhs).map_err(|_| no_solution())?);
    let stable = |x: &Matrix| -> Result<bool> {
        let acl = la::sub(a, &mm(g, x)?);
        Ok(la::eigs(&acl)?.iter().all(|e| e.0 < 0.0))
    };
    // Newton: (A - GX)'X⁺ + X⁺(A - GX) + XGX + Q = 0
    for _ in 0..4 {
        let acl = la::sub(a, &mm(g, &x)?);
        if !stable(&x)? {
            break;
        }
        let rhs = la::add(q, &mm(&x, &mm(g, &x)?)?);
        let Ok(xn) = la::lyap(&acl.transpose(), &rhs) else { break };
        let xn = la::symmetrize(&xn);
        if xn.data.iter().any(|v| !v.is_finite()) {
            break;
        }
        x = xn;
    }
    let res = la::add(&la::add(&mm(&a.transpose(), &x)?, &mm(&x, a)?), &la::sub(q, &mm(&x, &mm(g, &x)?)?));
    let scale = la::fro(q) + 2.0 * la::fro(a) * la::fro(&x) + la::fro(&x).powi(2) * la::fro(g) + 1e-300;
    if x.data.iter().any(|v| !v.is_finite()) || !stable(&x)? || la::fro(&res) > 1e-6 * scale {
        return Err(no_solution());
    }
    Ok(x)
}

/// E⁻¹ (for the generalized equations); `None` means E = I.
fn e_inv(e: Option<&Matrix>, n: usize) -> Result<Option<Matrix>> {
    match e {
        None => Ok(None),
        Some(e) if e.rows != n || e.cols != n => Err(Error::msg(format!("E must be {n}×{n}"))),
        Some(e) => la::inv(e).map(Some).map_err(|_| Error::msg("E must be invertible (descriptor systems with singular E are not supported)")),
    }
}

fn check(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix, s: &Matrix) -> Result<()> {
    let (n, m) = (a.rows, b.cols);
    if a.cols != n || b.rows != n {
        return Err(Error::msg("A must be square and B have as many rows as A"));
    }
    if q.rows != n || q.cols != n || !q.is_symmetric() {
        return Err(Error::msg(format!("Q must be a symmetric {n}×{n} matrix")));
    }
    if r.rows != m || r.cols != m || !r.is_symmetric() {
        return Err(Error::msg(format!("R must be a symmetric {m}×{m} matrix")));
    }
    if s.rows != n || s.cols != m {
        return Err(Error::msg(format!("S must be {n}×{m}")));
    }
    Ok(())
}

#[allow(clippy::type_complexity)]
/// Continuous: E'XA + A'XE - (E'XB + S) R⁻¹ (B'XE + S') + Q + E'XGXE = 0.
/// R may be indefinite. Returns (X, K, L) with K = R⁻¹(B'XE + S') and L the closed-loop
/// eigenvalues eig(A - BK, E).
#[allow(clippy::too_many_arguments)]
pub fn icare(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix, s: Option<&Matrix>, e: Option<&Matrix>, g: Option<&Matrix>) -> Result<(Matrix, Matrix, Vec<(f64, f64)>)> {
    let n = a.rows;
    let s = s.cloned().unwrap_or_else(|| Matrix::zeros(n, b.cols));
    check(a, b, q, r, &s)?;
    let g = g.cloned().unwrap_or_else(|| Matrix::zeros(n, n));
    if g.rows != n || g.cols != n || !g.is_symmetric() {
        return Err(Error::msg(format!("G must be a symmetric {n}×{n} matrix")));
    }
    let ei = e_inv(e, n)?;
    // with Y = E'XE the equation is the standard one for E⁻¹A, E⁻¹B, E⁻¹GE⁻ᵀ
    let (ae, be, ge) = match &ei {
        Some(ei) => (mm(ei, a)?, mm(ei, b)?, mm(ei, &mm(&g, &ei.transpose())?)?),
        None => (a.clone(), b.clone(), g.clone()),
    };
    let ri_bt = la::solve(r, &be.transpose()).map_err(|_| Error::msg("R must be invertible"))?;
    let ri_st = la::solve(r, &s.transpose())?;
    let ah = la::sub(&ae, &mm(&be, &ri_st)?);
    let gh = la::symmetrize(&la::sub(&mm(&be, &ri_bt)?, &ge));
    let qh = la::symmetrize(&la::sub(q, &mm(&s, &ri_st)?));
    let y = ric(&ah, &gh, &qh)?;
    let x = match &ei {
        Some(ei) => la::symmetrize(&mm(&ei.transpose(), &mm(&y, ei)?)?),
        None => y.clone(),
    };
    // K = R⁻¹(B'XE + S') = R⁻¹(Bₑ'Y + S')
    let k = la::solve(r, &la::add(&mm(&be.transpose(), &y)?, &s.transpose()))?;
    let l = la::eigs(&la::sub(&ae, &mm(&be, &k)?))?;
    Ok((x, k, l))
}

#[allow(clippy::type_complexity)]
/// Discrete: E'XE = A'XA - (A'XB + S)(B'XB + R)⁻¹(B'XA + S') + Q.
/// Returns (X, K, L) with K = (B'XB + R)⁻¹(B'XA + S') and L = eig(A - BK, E).
pub fn idare(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix, s: Option<&Matrix>, e: Option<&Matrix>) -> Result<(Matrix, Matrix, Vec<(f64, f64)>)> {
    let n = a.rows;
    let s = s.cloned().unwrap_or_else(|| Matrix::zeros(n, b.cols));
    check(a, b, q, r, &s)?;
    let ei = e_inv(e, n)?;
    let (ae, be) = match &ei {
        Some(ei) => (mm(ei, a)?, mm(ei, b)?),
        None => (a.clone(), b.clone()),
    };
    let ri_st = la::solve(r, &s.transpose()).map_err(|_| Error::msg("R must be invertible"))?;
    let at = la::sub(&ae, &mm(&be, &ri_st)?);
    let qt = la::symmetrize(&la::sub(q, &mm(&s, &ri_st)?));
    let gt = la::symmetrize(&mm(&be, &la::solve(r, &be.transpose())?)?);
    // structured doubling on X = Ã'X(I + G X)⁻¹Ã + Q̃
    let not_stab = || Error::msg("the discrete Riccati equation has no stabilizing solution").hint("(A, B) must be stabilizable, with no unobservable modes on the unit circle");
    let (mut ak, mut gk, mut hk) = (at.clone(), gt, qt);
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
        if d <= 1e-14 * la::fro(&hk).max(1e-300) {
            break;
        }
    }
    let y = la::symmetrize(&hk);
    if y.data.iter().any(|v| !v.is_finite()) {
        return Err(not_stab());
    }
    let x = match &ei {
        Some(ei) => la::symmetrize(&mm(&ei.transpose(), &mm(&y, ei)?)?),
        None => y.clone(),
    };
    let byb = la::add(&mm(&be.transpose(), &mm(&y, &be)?)?, r);
    let k = la::solve(&byb, &la::add(&mm(&be.transpose(), &mm(&y, &ae)?)?, &s.transpose())).map_err(|_| not_stab())?;
    let l = la::eigs(&la::sub(&ae, &mm(&be, &k)?))?;
    if l.iter().any(|e| e.0.hypot(e.1) >= 1.0 - 1e-12) {
        return Err(not_stab());
    }
    Ok((x, k, l))
}

/// Riccati differential equation of the finite-horizon LQR problem
/// min ∫₀ᵀ (x'Qx + u'Ru) dt + x(T)'F x(T):  -dP/dt = A'P + PA - PBR⁻¹B'P + Q, P(T) = F.
/// Solved backward on `n` equal steps with the Hamiltonian exponential, restarting from
/// [I; P] at every step (stable for long horizons). Returns the times and P(t).
pub fn rde(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix, f: &Matrix, tf: f64, n: usize) -> Result<(Vec<f64>, Vec<Matrix>)> {
    let nx = a.rows;
    check(a, b, q, r, &Matrix::zeros(nx, b.cols))?;
    if f.rows != nx || f.cols != nx || !f.is_symmetric() {
        return Err(Error::msg(format!("the final weight F must be a symmetric {nx}×{nx} matrix")));
    }
    if !tf.is_finite() || tf <= 0.0 {
        return Err(Error::msg("the horizon T must be a positive number"));
    }
    let s = mm(b, &la::solve(r, &b.transpose()).map_err(|_| Error::msg("R must be invertible"))?)?;
    let h = la::blocks(&[&[a, &la::scale(&s, -1.0)], &[&la::scale(q, -1.0), &la::scale(&a.transpose(), -1.0)]]);
    let tau = tf / n as f64;
    let e = crate::builtins::expm(&la::scale(&h, -tau))?;
    let mut p = f.clone();
    let mut ps = vec![p.clone()];
    let i = la::eye(nx);
    for _ in 0..n {
        let xy = mm(&e, &la::blocks(&[&[&i], &[&p]]))?;
        let x = la::part(&xy, 0, nx, 0, nx);
        let y = la::part(&xy, nx, 2 * nx, 0, nx);
        p = la::symmetrize(&la::solve(&x.transpose(), &y.transpose()).map_err(|_| Error::msg("the Riccati differential equation has a finite escape time on this horizon"))?.transpose());
        if p.data.iter().any(|v| !v.is_finite()) {
            return Err(Error::msg("the Riccati differential equation has a finite escape time on this horizon"));
        }
        ps.push(p.clone());
    }
    ps.reverse();
    let t = (0..=n).map(|k| tf * k as f64 / n as f64).collect();
    Ok((t, ps))
}

/// Discrete finite-horizon LQR: P_N = F, P_k = A'P A - A'P B (R + B'P B)⁻¹ B'P A + Q.
/// Returns P_0 … P_N and the gains K_0 … K_{N-1} (u_k = -K_k x_k).
pub fn dre(a: &Matrix, b: &Matrix, q: &Matrix, r: &Matrix, f: &Matrix, n: usize) -> Result<(Vec<Matrix>, Vec<Matrix>)> {
    let nx = a.rows;
    check(a, b, q, r, &Matrix::zeros(nx, b.cols))?;
    if f.rows != nx || f.cols != nx || !f.is_symmetric() {
        return Err(Error::msg(format!("the final weight F must be a symmetric {nx}×{nx} matrix")));
    }
    let mut p = f.clone();
    let mut ps = vec![p.clone()];
    let mut ks = Vec::new();
    for _ in 0..n {
        let bp = mm(&b.transpose(), &p)?;
        let k = la::solve(&la::add(r, &mm(&bp, b)?), &mm(&bp, a)?).map_err(|_| Error::msg("R + B'PB became singular"))?;
        let acl = la::sub(a, &mm(b, &k)?);
        p = la::symmetrize(&la::add(&la::add(&mm(&acl.transpose(), &mm(&p, &acl)?)?, &mm(&k.transpose(), &mm(r, &k)?)?), q));
        ps.push(p.clone());
        ks.push(k);
    }
    ps.reverse();
    ks.reverse();
    Ok((ps, ks))
}
