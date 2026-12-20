//! Model reduction: Hankel singular values and balanced truncation (square-root method),
//! with optional DC matching by singular perturbation.

use super::la::{self, mm};
use super::lti::{Kind, Lti};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// Solves A X A' - X + Q = 0 for a stable (Schur) A by doubling.
pub fn dlyap(a: &Matrix, q: &Matrix) -> Result<Matrix> {
    let mut x = q.clone();
    let mut ak = a.clone();
    for _ in 0..64 {
        let next = la::add(&x, &mm(&ak, &mm(&x, &ak.transpose())?)?);
        let change = la::fro(&la::sub(&next, &x));
        x = next;
        ak = mm(&ak, &ak)?;
        if change <= 1e-15 * la::fro(&x).max(1e-300) || la::fro(&ak) < 1e-300 {
            return Ok(la::symmetrize(&x));
        }
    }
    Err(Error::msg("the discrete Lyapunov equation did not converge (is the system stable?)"))
}

/// Controllability and observability Gramians of a stable system.
pub fn gramians(a: &Matrix, b: &Matrix, c: &Matrix, discrete: bool) -> Result<(Matrix, Matrix)> {
    let bb = mm(b, &b.transpose())?;
    let cc = mm(&c.transpose(), c)?;
    if discrete {
        Ok((dlyap(a, &bb)?, dlyap(&a.transpose(), &cc)?))
    } else {
        Ok((la::symmetrize(&la::lyap(a, &bb)?), la::symmetrize(&la::lyap(&a.transpose(), &cc)?)))
    }
}

/// L with P = L L' for a symmetric positive semidefinite P (eigenvalue-based, so
/// rank-deficient Gramians are fine).
fn factor(p: &Matrix) -> Result<Matrix> {
    let (u, l) = p.eig_symmetric_vectors()?;
    let mut f = u.clone();
    for (j, lj) in l.iter().enumerate() {
        let s = lj.max(0.0).sqrt();
        for r in 0..f.rows {
            f.set(r, j, u.get(r, j) * s);
        }
    }
    Ok(f)
}

fn stable_ss(g: &Lti, what: &str) -> Result<(Matrix, Matrix, Matrix, Matrix)> {
    if g.is_lft() {
        return Err(Error::msg(format!("{what} needs a system without internal time delays")).hint("use pade(sys) first"));
    }
    let (a, b, c, d) = g.without_delays().ss_data()?;
    let unstable = la::eigs(&a)?.iter().any(|&(re, im)| if g.is_discrete() { re.hypot(im) >= 1.0 - 1e-12 } else { re >= -1e-12 * re.hypot(im).max(1e-300) });
    if unstable {
        return Err(Error::msg(format!("{what} needs a stable system: the Hankel singular values are only defined for stable modes"))
            .hint("stabilize the plant with feedback first, or reduce only its stable part"));
    }
    Ok((a, b, c, d))
}

/// Square-root balancing: (T, Ti, hsv) where Ti A T is balanced (all states, largest first).
fn balance(a: &Matrix, b: &Matrix, c: &Matrix, discrete: bool) -> Result<(Matrix, Matrix, Vec<f64>)> {
    let (p, q) = gramians(a, b, c, discrete)?;
    let (lp, lq) = (factor(&p)?, factor(&q)?);
    let (w, s, v) = mm(&lq.transpose(), &lp)?.svd()?;
    let n = a.rows;
    let mut t = Matrix::zeros(n, n);
    let mut ti = Matrix::zeros(n, n);
    let lpv = mm(&lp, &v)?;
    let wlq = mm(&w.transpose(), &lq.transpose())?;
    for (k, sk) in s.iter().enumerate().take(n) {
        let f = if *sk > 0.0 { 1.0 / sk.sqrt() } else { 0.0 };
        for r in 0..n {
            t.set(r, k, lpv.get(r, k) * f);
            ti.set(k, r, wlq.get(k, r) * f);
        }
    }
    Ok((t, ti, s))
}

/// Hankel singular values, largest first.
pub fn hsvd(g: &Lti) -> Result<Vec<f64>> {
    let (a, b, c, _) = stable_ss(g, "hsvd")?;
    if a.rows == 0 {
        return Ok(Vec::new());
    }
    Ok(balance(&a, &b, &c, g.is_discrete())?.2)
}

/// Reduce to `r` states by balanced truncation; `match_dc` keeps the steady-state gain
/// (singular perturbation of the discarded states).
pub fn balred(g: &Lti, r: usize, match_dc: bool) -> Result<Lti> {
    let (a, b, c, d) = stable_ss(g, "balred")?;
    let disc = g.is_discrete();
    // work on the minimal part: zero Hankel singular values carry no dynamics
    let (a, b, c) = la::minreal_ss(&a, &b, &c, super::lti::MINREAL_TOL)?;
    let n = a.rows;
    let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
    let out = if r >= n {
        Lti::ss(a, b, c, d, g.ts)?
    } else {
        let (t, ti, _) = balance(&a, &b, &c, disc)?;
        let ab = mm(&ti, &mm(&a, &t)?)?;
        let bb = mm(&ti, &b)?;
        let cb = mm(&c, &t)?;
        let (a11, a12) = (la::part(&ab, 0, r, 0, r), la::part(&ab, 0, r, r, n));
        let (a21, a22) = (la::part(&ab, r, n, 0, r), la::part(&ab, r, n, r, n));
        let (b1, b2) = (la::part(&bb, 0, r, 0, bb.cols), la::part(&bb, r, n, 0, bb.cols));
        let (c1, c2) = (la::part(&cb, 0, cb.rows, 0, r), la::part(&cb, 0, cb.rows, r, n));
        if match_dc {
            // continuous: x2 = -A22⁻¹ (A21 x1 + B2 u); discrete: x2 = (I - A22)⁻¹ (A21 x1 + B2 u)
            let m22 = if disc { la::sub(&la::eye(n - r), &a22) } else { la::scale(&a22, -1.0) };
            let k = la::solve(&m22, &la::blocks(&[&[&a21, &b2]])).map_err(|_| Error::msg("balred: the discarded states have a pole at DC").hint("use balred(sys, r, \"truncate\")"))?;
            let (ka, kb) = (la::part(&k, 0, n - r, 0, r), la::part(&k, 0, n - r, r, k.cols));
            Lti::ss(la::add(&a11, &mm(&a12, &ka)?), la::add(&b1, &mm(&a12, &kb)?), la::add(&c1, &mm(&c2, &ka)?), la::add(&d, &mm(&c2, &kb)?), g.ts)?
        } else {
            Lti::ss(a11, b1, c1, d, g.ts)?
        }
    };
    let out = if kind == Kind::Ss { out } else { out.to_kind(kind)? };
    out.with_delays(g.in_delays(), g.out_delays())
}
