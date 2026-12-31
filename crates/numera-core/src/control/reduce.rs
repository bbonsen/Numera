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

type Ss3 = (Matrix, Matrix, Matrix);

/// Matrix sign function by the scaled Newton iteration (no eigenvalues on the imaginary axis).
fn sign(m: &Matrix) -> Result<Matrix> {
    let n = m.rows;
    let mut s = m.clone();
    for _ in 0..100 {
        let si = la::inv(&s).map_err(|_| Error::msg("could not separate the stable and unstable modes"))?;
        let det = s.det().unwrap_or(1.0).abs();
        let c = if det > 0.0 && det.is_finite() { det.powf(-1.0 / n as f64) } else { 1.0 };
        let next = la::scale(&la::add(&la::scale(&s, c), &la::scale(&si, 1.0 / c)), 0.5);
        let change = la::fro(&la::sub(&next, &s));
        s = next;
        if change <= 1e-13 * la::fro(&s).max(1.0) {
            break;
        }
    }
    Ok(s)
}

/// The stable and unstable parts of (A, B, C): G = Gs + Gu. Poles on the stability boundary
/// count as unstable (they are kept, not reduced).
fn split_stable(a: &Matrix, b: &Matrix, c: &Matrix, discrete: bool) -> Result<(Ss3, Ss3)> {
    let n = a.rows;
    let eig = la::eigs(a)?;
    let unstable = |&(re, im): &(f64, f64)| if discrete { re.hypot(im) >= 1.0 - 1e-9 } else { re >= -1e-9 * re.hypot(im).max(1.0) };
    let nu = eig.iter().filter(|e| unstable(e)).count();
    if nu == 0 {
        return Ok(((a.clone(), b.clone(), c.clone()), (Matrix::zeros(0, 0), Matrix::zeros(0, b.cols), Matrix::zeros(c.rows, 0))));
    }
    if nu == n {
        return Ok(((Matrix::zeros(0, 0), Matrix::zeros(0, b.cols), Matrix::zeros(c.rows, 0)), (a.clone(), b.clone(), c.clone())));
    }
    let eps = 1e-8 * la::fro(a).max(1.0);
    // continuous: sign(A + εI); discrete: the Cayley transform maps the unit disk to the left half-plane
    let m = if discrete {
        let ap = la::scale(a, 1.0 + 1e-8);
        let num = la::sub(&ap, &la::eye(n));
        let den = la::add(&ap, &la::eye(n));
        mm(&num, &la::inv(&den).map_err(|_| Error::msg("the system has a pole at z = -1; reduce it after removing that mode"))?)?
    } else {
        la::add(a, &la::scale(&la::eye(n), eps))
    };
    let sg = sign(&m)?;
    let ps = la::scale(&la::sub(&la::eye(n), &sg), 0.5);
    let pu = la::scale(&la::add(&la::eye(n), &sg), 0.5);
    let vs = la::orth(&ps, 1e-8)?;
    let vu = la::orth(&pu, 1e-8)?;
    if vs.cols + vu.cols != n {
        return Err(Error::msg("could not separate the stable and unstable modes cleanly"));
    }
    let t = la::blocks(&[&[&vs, &vu]]);
    let ti = la::inv(&t)?;
    let at = mm(&ti, &mm(a, &t)?)?;
    let bt = mm(&ti, b)?;
    let ct = mm(c, &t)?;
    let k = vs.cols;
    Ok((
        (la::part(&at, 0, k, 0, k), la::part(&bt, 0, k, 0, b.cols), la::part(&ct, 0, c.rows, 0, k)),
        (la::part(&at, k, n, k, n), la::part(&bt, k, n, 0, b.cols), la::part(&ct, 0, c.rows, k, n)),
    ))
}

fn delay_free_ss(g: &Lti, what: &str) -> Result<(Matrix, Matrix, Matrix, Matrix)> {
    if g.lft_like() {
        return Err(Error::msg(format!("{what} needs a system without internal time delays")).hint("use pade(sys) first"));
    }
    g.without_delays().ss_data()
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

/// Hankel singular values, largest first; unstable modes come first as Inf.
pub fn hsvd(g: &Lti) -> Result<Vec<f64>> {
    let (a, b, c, _) = delay_free_ss(g, "hsvd")?;
    let ((a, b, c), (au, _, _)) = split_stable(&a, &b, &c, g.is_discrete())?;
    let mut out = vec![f64::INFINITY; au.rows];
    if a.rows > 0 {
        out.extend(balance(&a, &b, &c, g.is_discrete())?.2);
    }
    Ok(out)
}

/// Reduce to `r` states by balanced truncation; `match_dc` keeps the steady-state gain
/// (singular perturbation of the discarded states).
pub fn balred(g: &Lti, r: usize, match_dc: bool) -> Result<Lti> {
    let (a, b, c, d) = delay_free_ss(g, "balred")?;
    let disc = g.is_discrete();
    let ((a, b, c), (au, bu, cu)) = split_stable(&a, &b, &c, disc)?;
    let nu = au.rows;
    if nu > 0 {
        // keep the unstable modes as they are and reduce the stable part
        if r < nu {
            return Err(Error::msg(format!("balred: the system has {nu} unstable mode{}, so it needs at least {nu} states", if nu == 1 { "" } else { "s" }))
                .hint("unstable modes are kept exactly; ask for more states"));
        }
        let (a, b, c) = la::ssbal(&a, &b, &c);
        let stable = Lti::ss(a, b, c, d.clone(), g.ts)?;
        let rs = if stable.ss_data()?.0.rows == 0 { stable } else { balred(&stable, r - nu, match_dc)? };
        let (au, bu, cu) = la::ssbal(&au, &bu, &cu);
        let (ar, br, cr, dr) = rs.without_delays().ss_data()?;
        let (nr, nu2) = (ar.rows, au.rows);
        let out = Lti::ss(
            la::blocks(&[&[&ar, &Matrix::zeros(nr, nu2)], &[&Matrix::zeros(nu2, nr), &au]]),
            la::blocks(&[&[&br], &[&bu]]),
            la::blocks(&[&[&cr, &cu]]),
            dr,
            g.ts,
        )?;
        let kind = if g.kind() == Kind::Pid { Kind::Tf } else { g.kind() };
        let out = if kind == Kind::Ss { out } else { out.to_kind(kind)? };
        return out.with_delays(g.in_delays(), g.out_delays());
    }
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
