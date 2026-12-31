//! System norms and robust controller synthesis: H2 and H∞ norms, Hankel singular
//! values, linear fractional transformations, `hinfsyn` (Glover–Doyle central
//! controller with γ-iteration), `h2syn`, `mixsyn` and `ncfsyn`.

use super::analysis;
use super::la::{self, mm};
use super::lti::{self, Kind, Lti};
use super::riccati::ric;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

// ------------------------------------------------------------ norms

fn unstable(g: &Lti) -> Result<bool> {
    Ok(!analysis::is_stable(g)?)
}

/// Largest singular value of G at frequency w (rad/s).
pub fn sigma_max(g: &Lti, w: f64) -> Result<f64> {
    let (re, im) = analysis::freq_matrix(g, w)?;
    if re.data.iter().chain(&im.data).any(|v| !v.is_finite()) {
        return Ok(f64::INFINITY);
    }
    let big = la::blocks(&[&[&re, &la::scale(&im, -1.0)], &[&im, &re]]);
    Ok(big.singular_values()?.first().copied().unwrap_or(0.0))
}

/// H2 norm: sqrt of the output energy summed over unit impulses at each input.
/// Infinite for unstable systems and for continuous ones with a feedthrough.
pub fn h2norm(g: &Lti) -> Result<f64> {
    if g.is_lft() {
        return Err(Error::msg("the H2 norm of a system with internal delays is not supported").hint("use norm(pade(sys, 6), 2)"));
    }
    let (a, b, c, d) = g.without_delays().ss_data()?;
    if unstable(&g.without_delays())? {
        return Ok(f64::INFINITY);
    }
    let bb = mm(&b, &b.transpose())?;
    let (p, extra) = if g.is_discrete() {
        (super::reduce::dlyap(&a, &bb)?, mm(&d, &d.transpose())?)
    } else {
        if d.data.iter().any(|v| *v != 0.0) {
            return Ok(f64::INFINITY);
        }
        (la::lyap(&a, &bb)?, Matrix::zeros(c.rows, c.rows))
    };
    let m = la::add(&mm(&c, &mm(&p, &c.transpose())?)?, &extra);
    Ok((0..m.rows).map(|i| m.get(i, i)).sum::<f64>().max(0.0).sqrt())
}

/// Peak gain over frequency (H∞ norm) and the frequency where it occurs
/// (Bruinsma–Steinbuch two-step algorithm on the Hamiltonian).
pub fn hinfnorm(g: &Lti) -> Result<(f64, f64)> {
    if g.lft_like() {
        return hinf_by_search(g);
    }
    let core = g.without_delays(); // input/output delays do not change the gain
    if unstable(&core)? {
        return Ok((f64::INFINITY, f64::NAN));
    }
    if g.is_discrete() {
        // the bilinear map keeps the norm; frequencies map back with arctan
        let gc = lti::d2c(&core, "tustin")?;
        let (n, wc) = hinfnorm(&gc)?;
        let ts = g.ts;
        return Ok((n, if wc.is_finite() { 2.0 / ts * (wc * ts / 2.0).atan() } else { std::f64::consts::PI / ts }));
    }
    let core = core.to_kind(Kind::Ss)?;
    let (a, b, c, d) = core.ss_data()?;
    let dmax = if d.is_empty() { 0.0 } else { d.singular_values()?.first().copied().unwrap_or(0.0) };
    if a.rows == 0 {
        return Ok((dmax, 0.0));
    }
    // starting lower bound: DC, infinity and the pole frequencies
    let mut best = (dmax, f64::INFINITY);
    let mut cand = vec![0.0];
    for (re, im) in la::eigs(&a)? {
        cand.push(re.hypot(im));
        if im != 0.0 {
            cand.push(im.abs());
        }
    }
    for w in cand {
        let s = sigma_max(&core, w)?;
        if s > best.0 {
            best = (s, w);
        }
    }
    let tol = 1e-8;
    for _ in 0..60 {
        let gam = best.0 * (1.0 + 2.0 * tol);
        if gam == 0.0 {
            break;
        }
        let r = la::sub(&la::scale(&la::eye(d.cols), gam * gam), &mm(&d.transpose(), &d)?);
        let rinv = la::inv(&r)?;
        let ah = la::add(&a, &mm(&b, &mm(&rinv, &mm(&d.transpose(), &c)?)?)?);
        let g12 = mm(&b, &mm(&rinv, &b.transpose())?)?;
        let q = mm(&c.transpose(), &la::add(&la::eye(c.rows), &mm(&d, &mm(&rinv, &d.transpose())?)?))?;
        let q21 = la::scale(&mm(&q, &c)?, -1.0);
        let h = la::blocks(&[&[&ah, &g12], &[&q21, &la::scale(&ah.transpose(), -1.0)]]);
        let scale = la::fro(&h).max(1e-300);
        let mut ws: Vec<f64> = la::eigs(&h)?.into_iter().filter(|&(re, im)| im > 0.0 && re.abs() <= 1e-7 * scale.max(im)).map(|(_, im)| im).collect();
        if ws.is_empty() {
            break;
        }
        ws.sort_by(f64::total_cmp);
        let mut improved = false;
        let mut mids: Vec<f64> = ws.windows(2).map(|p| (p[0] * p[1]).sqrt()).collect();
        mids.extend(ws.iter().copied());
        for w in mids {
            let s = sigma_max(&core, w)?;
            if s > best.0 {
                best = (s, w);
                improved = true;
            }
        }
        if !improved {
            break;
        }
    }
    Ok(best)
}

/// Peak gain by a frequency sweep with golden-section refinement (systems with internal delays).
fn hinf_by_search(g: &Lti) -> Result<(f64, f64)> {
    if unstable(g)? {
        return Ok((f64::INFINITY, f64::NAN));
    }
    let w = analysis::freq_grid(&[g], 200)?;
    let (mut bi, mut bs) = (0, 0.0);
    for (i, &wi) in w.iter().enumerate() {
        let s = sigma_max(g, wi)?;
        if s > bs {
            bs = s;
            bi = i;
        }
    }
    let (mut lo, mut hi) = (w[bi.saturating_sub(1)].ln(), w[(bi + 1).min(w.len() - 1)].ln());
    let phi = 0.618_033_988_749_895;
    for _ in 0..60 {
        let (x1, x2) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
        if sigma_max(g, x1.exp())? > sigma_max(g, x2.exp())? {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    let wp = ((lo + hi) / 2.0).exp();
    let s = sigma_max(g, wp)?;
    Ok(if s >= bs { (s, wp) } else { (bs, w[bi]) })
}

// ------------------------------------------------------------ LFT

/// Lower LFT: close the last `ny` outputs of `p` through `k` (ny inputs, nu outputs)
/// back to the last `nu` inputs. The result maps the remaining inputs to the remaining outputs.
pub fn lft(p: &Lti, k: &Lti) -> Result<Lti> {
    let (ny_k, nu_k) = k.io(); // K: inputs = measurements (nu_k), outputs = controls (ny_k)
    let (nu, ny) = (ny_k, nu_k);
    let (pp, pm) = p.io();
    if ny > pp || nu > pm {
        return Err(Error::msg(format!("lft: the plant has {pp} outputs and {pm} inputs, too few for a controller with {ny} inputs and {nu} outputs")));
    }
    if p.has_delay() || k.has_delay() {
        return Err(Error::msg("lft of systems with time delays is not supported").hint("use pade first"));
    }
    if p.is_unc() || k.is_unc() {
        // close [e; y] -> [d; u] through [0 0; 0 K] with positive feedback, keep d -> e
        let (mw, pz) = (pm - nu, pp - ny);
        let ts = if p.is_static() { k.ts } else { p.ts };
        let kk = lti::concat(&[
            vec![Lti::gain_matrix(&Matrix::zeros(mw, pz), ts), Lti::gain_matrix(&Matrix::zeros(mw, ny), ts)],
            vec![Lti::gain_matrix(&Matrix::zeros(nu, pz), ts), k.clone()],
        ])?;
        let cl = lti::feedback(p, &kk, 1.0)?;
        return lti::index(&cl, &(0..pz).collect::<Vec<_>>(), &(0..mw).collect::<Vec<_>>());
    }
    if p.ts != k.ts && !k.is_static() {
        return Err(Error::msg("lft: the plant and controller have different sample times"));
    }
    let (a1, b1, c1, d1) = p.to_kind(Kind::Ss)?.ss_data()?;
    let (a2, b2, c2, d2) = k.to_kind(Kind::Ss)?.ss_data()?;
    let (n1, n2) = (a1.rows, a2.rows);
    let a = la::blocks(&[&[&a1, &Matrix::zeros(n1, n2)], &[&Matrix::zeros(n2, n1), &a2]]);
    let b = la::blocks(&[&[&b1, &Matrix::zeros(n1, ny)], &[&Matrix::zeros(n2, pm), &b2]]);
    let c = la::blocks(&[&[&c1, &Matrix::zeros(pp, n2)], &[&Matrix::zeros(nu, n1), &c2]]);
    let d = la::blocks(&[&[&d1, &Matrix::zeros(pp, ny)], &[&Matrix::zeros(nu, pm), &d2]]);
    // inputs [w u yk], outputs [z y uk]; new inputs w, outputs z
    let (mw, pz) = (pm - nu, pp - ny);
    let mut m = Matrix::zeros(pm + ny, mw);
    for i in 0..mw {
        m.set(i, i, 1.0);
    }
    let mut n = Matrix::zeros(pm + ny, pp + nu);
    for i in 0..nu {
        n.set(mw + i, pp + i, 1.0); // u <- uk
    }
    for i in 0..ny {
        n.set(pm + i, pz + i, 1.0); // yk <- y
    }
    let mut s = Matrix::zeros(pz, pp + nu);
    for i in 0..pz {
        s.set(i, i, 1.0);
    }
    let (a, b, c, d) = super::delay::close(&a, &b, &c, &d, &m, &n, &s)?;
    Lti::ss(a, b, c, d, if p.is_static() { k.ts } else { p.ts })
}

// ------------------------------------------------------------ synthesis

/// A controller realization that is balanced (the synthesis formulas can give states
/// scaled over many decades, which would upset later conversions) and minimal.
fn tidy(a: Matrix, b: Matrix, c: Matrix, d: Matrix) -> Result<Lti> {
    let (a, b, c) = la::ssbal(&a, &b, &c);
    let k = Lti::ss(a, b, c, d, 0.0)?;
    let (a, b, c, d) = lti::minreal(&k, lti::MINREAL_TOL)?.ss_data()?;
    let (a, b, c) = la::ssbal(&a, &b, &c);
    Lti::ss(a, b, c, d, 0.0)
}

/// The plant split into its blocks: (A, B1, B2, C1, C2, D11, D12, D21, D22).
type Blocks = (Matrix, Matrix, Matrix, Matrix, Matrix, Matrix, Matrix, Matrix, Matrix);

fn split(p: &Lti, ny: usize, nu: usize) -> Result<Blocks> {
    let (pp, pm) = p.io();
    if ny == 0 || nu == 0 || ny >= pp || nu >= pm {
        return Err(Error::msg(format!(
            "the plant has {pp} outputs and {pm} inputs: give 1 ≤ nmeas < {pp} and 1 ≤ ncont < {pm}"
        ))
        .hint("the measurements are the last outputs and the controls the last inputs of P"));
    }
    if p.has_delay() {
        return Err(Error::msg("synthesis needs a plant without time delays").hint("use pade(P) first"));
    }
    if p.is_discrete() {
        return Err(Error::msg("synthesis works on continuous plants for now").hint("design on d2c(P, \"tustin\") and discretize the controller with c2d(K, Ts, \"tustin\")"));
    }
    let (a, b, c, d) = p.to_kind(Kind::Ss)?.ss_data()?;
    let n = a.rows;
    let (m1, p1) = (pm - nu, pp - ny);
    Ok((
        a,
        la::part(&b, 0, n, 0, m1),
        la::part(&b, 0, n, m1, pm),
        la::part(&c, 0, p1, 0, n),
        la::part(&c, p1, pp, 0, n),
        la::part(&d, 0, p1, 0, m1),
        la::part(&d, 0, p1, m1, pm),
        la::part(&d, p1, pp, 0, m1),
        la::part(&d, p1, pp, m1, pm),
    ))
}

fn full_rank(d: &Matrix) -> Result<bool> {
    let k = d.cols.min(d.rows);
    if d.cols > d.rows {
        return Ok(false);
    }
    let s = d.singular_values()?;
    Ok(s.len() >= k && s[k - 1] > 1e-6 * s[0].max(1.0))
}

/// Make D12 full column rank and D21 full row rank by adding small penalty outputs ε·u
/// and small noise inputs ε·w (as MATLAB's hinfsyn does by default). The closed loop of
/// the original plant is a part of the regularized one, so its norm is no larger.
fn regularize(bl: Blocks) -> Result<Blocks> {
    let (a, b1, b2, c1, c2, d11, d12, d21, d22) = bl;
    let n = a.rows;
    let (m1, m2, p1, p2) = (b1.cols, b2.cols, c1.rows, c2.rows);
    let scale = [la::fro(&b1), la::fro(&c1), la::fro(&b2), la::fro(&c2), la::fro(&d11), 1.0].into_iter().fold(0.0f64, f64::max);
    let eps = 1e-3 * scale.sqrt();
    let (c1, d11, d12) = if full_rank(&d12)? {
        (c1, d11, d12)
    } else {
        let e = la::scale(&la::eye(m2), eps);
        (
            la::blocks(&[&[&c1], &[&Matrix::zeros(m2, n)]]),
            la::blocks(&[&[&d11], &[&Matrix::zeros(m2, m1)]]),
            la::blocks(&[&[&d12], &[&e]]),
        )
    };
    let p1r = c1.rows;
    let _ = p1;
    let (b1, d11, d21) = if full_rank(&d21.transpose())? {
        (b1, d11, d21)
    } else {
        let e = la::scale(&la::eye(p2), eps);
        (
            la::blocks(&[&[&b1, &Matrix::zeros(n, p2)]]),
            la::blocks(&[&[&d11, &Matrix::zeros(p1r, p2)]]),
            la::blocks(&[&[&d21, &e]]),
        )
    };
    Ok((a, b1, b2, c1, c2, d11, d12, d21, d22))
}

#[allow(clippy::needless_range_loop)]
/// Unitary Θ (r×r) and invertible T (k×k) with Θ'·D·T = [0; I] for a full-column-rank D (r×k).
fn normalize_cols(d: &Matrix, what: &str) -> Result<(Matrix, Matrix)> {
    let (r, k) = (d.rows, d.cols);
    let (u, s, v) = d.svd()?;
    if s.len() < k || s[k - 1] <= 1e-10 * s[0].max(1e-300) {
        return Err(Error::msg(format!("{what} must have full rank")).hint("every control must reach the performance outputs (D12) and every measurement must be noisy (D21); add small weights"));
    }
    let mut theta = Matrix::zeros(r, r);
    for j in 0..r {
        // columns: the left null space first, then the range
        let src = if j < r - k { k + j } else { j - (r - k) };
        for i in 0..r {
            theta.set(i, j, u.get(i, src));
        }
    }
    let mut t = Matrix::zeros(k, k);
    for j in 0..k {
        for i in 0..k {
            t.set(i, j, v.get(i, j) / s[j]);
        }
    }
    Ok((theta, t))
}

/// σ̄ of a possibly empty matrix.
fn smax(m: &Matrix) -> Result<f64> {
    if m.rows == 0 || m.cols == 0 {
        return Ok(0.0);
    }
    Ok(m.singular_values()?.first().copied().unwrap_or(0.0))
}

fn inv0(m: &Matrix) -> Result<Matrix> {
    if m.rows == 0 { Ok(m.clone()) } else { la::inv(m) }
}

fn mm0(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    if a.cols == 0 { Ok(Matrix::zeros(a.rows, b.cols)) } else { mm(a, b) }
}

fn psd(x: &Matrix) -> Result<bool> {
    if x.rows == 0 {
        return Ok(true);
    }
    let l = x.eig_symmetric()?;
    let top = l.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    Ok(l.iter().all(|v| *v >= -1e-9 * top.max(1.0)))
}

/// Central H∞ controller at level γ for a normalized plant (D12 = [0; I], D21 = [0 I],
/// D22 = 0), or None if γ is not achievable. Glover–Doyle formulas with general D11.
#[allow(clippy::too_many_arguments)]
fn hinf_gamma(a: &Matrix, b1: &Matrix, b2: &Matrix, c1: &Matrix, c2: &Matrix, d11: &Matrix, gam: f64) -> Result<Option<(Matrix, Matrix, Matrix, Matrix)>> {
    let n = a.rows;
    let (m1, m2, p1, p2) = (b1.cols, b2.cols, c1.rows, c2.rows);
    let g2 = gam * gam;
    let d1111 = la::part(d11, 0, p1 - m2, 0, m1 - p2);
    let d1112 = la::part(d11, 0, p1 - m2, m1 - p2, m1);
    let d1121 = la::part(d11, p1 - m2, p1, 0, m1 - p2);
    let d1122 = la::part(d11, p1 - m2, p1, m1 - p2, m1);
    let lb = smax(&la::blocks(&[&[&d1111, &d1112]]))?.max(smax(&la::blocks(&[&[&d1111], &[&d1121]]))?);
    if gam <= lb * (1.0 + 1e-9) {
        return Ok(None);
    }
    let mut d12 = Matrix::zeros(p1, m2);
    for i in 0..m2 {
        d12.set(p1 - m2 + i, i, 1.0);
    }
    let mut d21 = Matrix::zeros(p2, m1);
    for i in 0..p2 {
        d21.set(i, m1 - p2 + i, 1.0);
    }
    let b = la::blocks(&[&[b1, b2]]);
    let c = la::blocks(&[&[c1], &[c2]]);
    let d1d = la::blocks(&[&[d11, &d12]]); // D1•
    let dd1 = la::blocks(&[&[d11], &[&d21]]); // D•1
    let mut r = mm(&d1d.transpose(), &d1d)?;
    for i in 0..m1 {
        r.set(i, i, r.get(i, i) - g2);
    }
    let mut rt = mm(&dd1, &dd1.transpose())?;
    for i in 0..p1 {
        rt.set(i, i, rt.get(i, i) - g2);
    }
    let (Ok(ri), Ok(rti)) = (la::inv(&r), la::inv(&rt)) else { return Ok(None) };
    // X∞: A_h = A - B R⁻¹ D1•'C1, G = B R⁻¹ B', Q = C1'C1 - C1'D1• R⁻¹ D1•'C1
    let dc = mm(&d1d.transpose(), c1)?;
    let ax = la::sub(a, &mm(&b, &mm(&ri, &dc)?)?);
    let gx = la::symmetrize(&mm(&b, &mm(&ri, &b.transpose())?)?);
    let qx = la::symmetrize(&la::sub(&mm(&c1.transpose(), c1)?, &mm(&dc.transpose(), &mm(&ri, &dc)?)?));
    let Ok(x) = ric(&ax, &gx, &qx) else { return Ok(None) };
    // Y∞: A_j = A' - C' R̃⁻¹ D•1 B1', G = C' R̃⁻¹ C, Q = B1B1' - B1 D•1' R̃⁻¹ D•1 B1'
    let db = mm(&dd1, &b1.transpose())?;
    let ay = la::sub(&a.transpose(), &mm(&c.transpose(), &mm(&rti, &db)?)?);
    let gy = la::symmetrize(&mm(&c.transpose(), &mm(&rti, &c)?)?);
    let qy = la::symmetrize(&la::sub(&mm(b1, &b1.transpose())?, &mm(&db.transpose(), &mm(&rti, &db)?)?));
    let Ok(y) = ric(&ay, &gy, &qy) else { return Ok(None) };
    if !psd(&x)? || !psd(&y)? {
        return Ok(None);
    }
    let rho = la::eigs(&mm(&x, &y)?)?.iter().fold(0.0f64, |m, e| m.max(e.0.hypot(e.1)));
    if rho >= g2 * (1.0 - 1e-9) {
        return Ok(None);
    }
    let f = la::scale(&mm(&ri, &la::add(&dc, &mm(&b.transpose(), &x)?))?, -1.0);
    let l = la::scale(&mm(&la::add(&mm(b1, &dd1.transpose())?, &mm(&y, &c.transpose())?), &rti)?, -1.0);
    let f12 = la::part(&f, m1 - p2, m1, 0, n);
    let f2 = la::part(&f, m1, m1 + m2, 0, n);
    let l12 = la::part(&l, 0, n, p1 - m2, p1);
    let l2 = la::part(&l, 0, n, p1, p1 + p2);
    let ig = |k: usize| la::scale(&la::eye(k), g2);
    let w1 = inv0(&la::sub(&ig(p1 - m2), &mm0(&d1111, &d1111.transpose())?))?;
    let w2 = inv0(&la::sub(&ig(m1 - p2), &mm0(&d1111.transpose(), &d1111)?))?;
    let dh11 = la::sub(&la::scale(&mm0(&mm0(&mm0(&d1121, &d1111.transpose())?, &w1)?, &d1112)?, -1.0), &d1122);
    let m12 = la::symmetrize(&la::sub(&la::eye(m2), &mm0(&mm0(&d1121, &w2)?, &d1121.transpose())?));
    let m21 = la::symmetrize(&la::sub(&la::eye(p2), &mm0(&mm0(&d1112.transpose(), &w1)?, &d1112)?));
    let (Ok(u12), Ok(u21)) = (m12.chol(), m21.chol()) else { return Ok(None) };
    let dh12 = u12.transpose(); // Dh12 Dh12' = M12
    let dh21 = u21; // Dh21' Dh21 = M21
    let Ok(z) = la::inv(&la::sub(&la::eye(n), &la::scale(&mm(&y, &x)?, 1.0 / g2))) else { return Ok(None) };
    let bh2 = mm(&z, &mm(&la::add(b2, &l12), &dh12)?)?;
    let ch2 = la::scale(&mm(&dh21, &la::add(c2, &f12))?, -1.0);
    let bh1 = la::add(&la::scale(&mm(&z, &l2)?, -1.0), &mm(&bh2, &mm(&la::inv(&dh12)?, &dh11)?)?);
    let dh21i = la::inv(&dh21)?;
    let ch1 = la::add(&f2, &mm(&dh11, &mm(&dh21i, &ch2)?)?);
    let ah = la::add(&la::add(a, &mm(&b, &f)?), &mm(&bh1, &mm(&dh21i, &ch2)?)?);
    Ok(Some((ah, bh1, ch1, dh11)))
}

/// H∞ synthesis: the controller K (measurements = last `ny` outputs of P, controls = last
/// `nu` inputs) that keeps the closed loop's H∞ norm below γ, with γ near its minimum.
/// Returns (K, closed loop, γ achieved).
pub fn hinfsyn(p: &Lti, ny: usize, nu: usize, gam_max: Option<f64>) -> Result<(Lti, Lti, f64)> {
    let (a, b1, b2, c1, c2, d11, d12, d21, d22) = regularize(split(p, ny, nu)?)?;
    let (p1, m1) = (c1.rows, b1.cols);
    if d12.rows < d12.cols || d21.cols < d21.rows {
        return Err(Error::msg("hinfsyn needs at least as many performance outputs as controls and as many disturbances as measurements"));
    }
    // normalize: z̃ = Θ1'z, u = T12 ũ; ỹ = T21 y, w = Θ2 w̃
    let (th1, t12) = normalize_cols(&d12, "D12")?;
    let (th2t, t21t) = normalize_cols(&d21.transpose(), "D21")?;
    let (th2, t21) = (th2t, t21t.transpose()); // T21 D21 Θ2 = [0 I]
    let b1n = mm(&b1, &th2)?;
    let b2n = mm(&b2, &t12)?;
    let c1n = mm(&th1.transpose(), &c1)?;
    let c2n = mm(&t21, &c2)?;
    let d11n = mm(&th1.transpose(), &mm(&d11, &th2)?)?;
    let d22n = mm(&t21, &mm(&d22, &t12)?)?;
    let _ = (p1, m1);
    let feasible = |g: f64| hinf_gamma(&a, &b1n, &b2n, &c1n, &c2n, &d11n, g);
    let (mut lo, mut hi) = (0.0f64, gam_max.unwrap_or(1.0).max(1e-6));
    let mut best = None;
    for _ in 0..60 {
        if let Some(k) = feasible(hi)? {
            best = Some((k, hi));
            break;
        }
        if gam_max.is_some() {
            return Err(Error::msg(format!("no controller achieves γ = {}", lti::fmt_c(hi))).hint("allow a larger γ, or leave it out to search for the best one"));
        }
        lo = hi;
        hi *= 2.0;
    }
    let Some((mut kbest, mut gbest)) = best else {
        return Err(Error::msg("hinfsyn found no stabilizing controller").hint("(A, B2) must be stabilizable and (C2, A) detectable, without imaginary-axis zeros in P12 and P21"));
    };
    if gam_max.is_none() {
        while gbest - lo > 1e-3 * gbest {
            let mid = 0.5 * (lo + gbest);
            match feasible(mid)? {
                Some(k) => {
                    kbest = k;
                    gbest = mid;
                }
                None => lo = mid,
            }
        }
        // the central controller is ill-conditioned right at the optimum: back off 1 %
        if let Some(k) = feasible(gbest * 1.01)? {
            kbest = k;
            gbest *= 1.01;
        }
    }
    let (ak, bk, ck, dk) = kbest;
    let kn = tidy(ak, bk, ck, dk)?;
    // undo D22 (loop shifting) and the scalings
    let kn = if d22n.data.iter().any(|v| *v != 0.0) { lti::feedback(&kn, &Lti::gain_matrix(&d22n, 0.0), -1.0)? } else { kn };
    let k = lti::series(&lti::series(&Lti::gain_matrix(&t21, 0.0), &kn)?, &Lti::gain_matrix(&t12, 0.0))?;
    let cl = lft(p, &k)?;
    let (achieved, _) = hinfnorm(&cl)?;
    if !achieved.is_finite() || achieved > gbest * (1.0 + 1e-4) + 1e-12 {
        return Err(Error::msg(format!("hinfsyn: the controller for γ = {} gives a closed-loop norm of {}", lti::fmt_c(gbest), lti::fmt_c(achieved)))
            .hint("the plant may be badly scaled; try scaling its inputs and outputs"));
    }
    Ok((k, cl, achieved))
}

/// H2-optimal (LQG) controller. Needs D11 = 0. Returns (K, closed loop, its H2 norm).
pub fn h2syn(p: &Lti, ny: usize, nu: usize) -> Result<(Lti, Lti, f64)> {
    let (a, b1, b2, c1, c2, d11, d12, d21, d22) = split(p, ny, nu)?;
    if d11.data.iter().any(|v| *v != 0.0) {
        return Err(Error::msg("h2syn needs D11 = 0: a direct feedthrough from the disturbances to the errors has infinite H2 norm"));
    }
    let (th1, t12) = normalize_cols(&d12, "D12")?;
    let (th2, t21t) = normalize_cols(&d21.transpose(), "D21")?;
    let t21 = t21t.transpose();
    let b1n = mm(&b1, &th2)?;
    let b2n = mm(&b2, &t12)?;
    let c1n = mm(&th1.transpose(), &c1)?;
    let c2n = mm(&t21, &c2)?;
    let d22n = mm(&t21, &mm(&d22, &t12)?)?;
    let (p1, m1, m2, p2) = (c1n.rows, b1n.cols, b2n.cols, c2n.rows);
    let mut d12n = Matrix::zeros(p1, m2);
    for i in 0..m2 {
        d12n.set(p1 - m2 + i, i, 1.0);
    }
    let mut d21n = Matrix::zeros(p2, m1);
    for i in 0..p2 {
        d21n.set(i, m1 - p2 + i, 1.0);
    }
    // X2: (A - B2 D12'C1)'X + X(...) - X B2 B2' X + C1'(I - D12 D12')C1 = 0
    let ax = la::sub(&a, &mm(&b2n, &mm(&d12n.transpose(), &c1n)?)?);
    let px = la::sub(&la::eye(p1), &mm(&d12n, &d12n.transpose())?);
    let x = ric(&ax, &mm(&b2n, &b2n.transpose())?, &la::symmetrize(&mm(&c1n.transpose(), &mm(&px, &c1n)?)?))?;
    let ay = la::sub(&a, &mm(&b1n, &mm(&d21n.transpose(), &c2n)?)?);
    let py = la::sub(&la::eye(m1), &mm(&d21n.transpose(), &d21n)?);
    let y = ric(&ay.transpose(), &mm(&c2n.transpose(), &c2n)?, &la::symmetrize(&mm(&b1n, &mm(&py, &b1n.transpose())?)?))?;
    let f2 = la::scale(&la::add(&mm(&b2n.transpose(), &x)?, &mm(&d12n.transpose(), &c1n)?), -1.0);
    let l2 = la::scale(&la::add(&mm(&y, &c2n.transpose())?, &mm(&b1n, &d21n.transpose())?), -1.0);
    let ak = la::add(&la::add(&a, &mm(&b2n, &f2)?), &mm(&l2, &c2n)?);
    let kn = tidy(ak, la::scale(&l2, -1.0), f2, Matrix::zeros(m2, p2))?;
    let kn = if d22n.data.iter().any(|v| *v != 0.0) { lti::feedback(&kn, &Lti::gain_matrix(&d22n, 0.0), -1.0)? } else { kn };
    let k = lti::series(&lti::series(&Lti::gain_matrix(&t21, 0.0), &kn)?, &Lti::gain_matrix(&t12, 0.0))?;
    let cl = lft(p, &k)?;
    let n2 = h2norm(&cl)?;
    Ok((k, cl, n2))
}

/// Mixed-sensitivity design: minimize ‖[W1 S; W2 K S; W3 T]‖∞ for the loop
/// u = K (r - G u). Weights may be absent (None). Returns (K, closed loop, γ).
pub fn mixsyn(g: &Lti, w1: Option<&Lti>, w2: Option<&Lti>, w3: Option<&Lti>) -> Result<(Lti, Lti, f64)> {
    let (py, mu) = g.io();
    if w1.is_none() && w2.is_none() && w3.is_none() {
        return Err(Error::msg("mixsyn needs at least one weight").hint("e.g. mixsyn(G, W1, [], W3)"));
    }
    let gs = g.to_kind(Kind::Ss)?;
    let eye = |k: usize| Lti::gain_matrix(&Matrix::eye(k, k), 0.0);
    let zero = |r: usize, c: usize| Lti::gain_matrix(&Matrix::zeros(r, c), 0.0);
    let neg_g = lti::series(&gs, &Lti::gain_matrix(&la::scale(&la::eye(py), -1.0), 0.0))?;
    // rows: [W1, -W1 G; 0, W2; 0, W3 G; I, -G]
    let mut rows: Vec<Vec<Lti>> = Vec::new();
    if let Some(w) = w1 {
        rows.push(vec![w.clone(), lti::series(&neg_g, w)?]);
    }
    if let Some(w) = w2 {
        let k = w.io().0;
        rows.push(vec![zero(k, py), w.clone()]);
    }
    if let Some(w) = w3 {
        let k = w.io().0;
        rows.push(vec![zero(k, py), lti::series(&gs, w)?]);
    }
    rows.push(vec![eye(py), neg_g]);
    let rows: Vec<Vec<Lti>> = rows.into_iter().map(|r| r.into_iter().map(|x| x.to_kind(Kind::Ss)).collect::<Result<_>>()).collect::<Result<_>>()?;
    let p = lti::minreal(&lti::concat(&rows)?, lti::MINREAL_TOL)?;
    hinfsyn(&p, py, mu, None)
}

/// Glover–McFarlane loop-shaping design for the shaped plant Gs = W2 G W1.
/// Returns (K for negative feedback u = -K y, γ, the stability margin 1/γ).
pub fn ncfsyn(g: &Lti, w1: Option<&Lti>, w2: Option<&Lti>) -> Result<(Lti, f64)> {
    if g.has_delay() || g.is_discrete() {
        return Err(Error::msg("ncfsyn works on continuous plants without delays"));
    }
    let mut gs = g.to_kind(Kind::Ss)?;
    if let Some(w) = w1 {
        gs = lti::series(w, &gs)?;
    }
    if let Some(w) = w2 {
        gs = lti::series(&gs, w)?;
    }
    let (a, b, c, d) = gs.to_kind(Kind::Ss)?.ss_data()?;
    let (n, m, p) = (a.rows, b.cols, c.rows);
    let r = la::add(&la::eye(m), &mm(&d.transpose(), &d)?);
    let s = la::add(&la::eye(p), &mm(&d, &d.transpose())?);
    let ri = la::inv(&r)?;
    let si = la::inv(&s)?;
    let a0 = la::sub(&a, &mm(&b, &mm(&ri, &mm(&d.transpose(), &c)?)?)?);
    let x = ric(&a0, &la::symmetrize(&mm(&b, &mm(&ri, &b.transpose())?)?), &la::symmetrize(&mm(&c.transpose(), &mm(&si, &c)?)?))?;
    let z = ric(&a0.transpose(), &la::symmetrize(&mm(&c.transpose(), &mm(&si, &c)?)?), &la::symmetrize(&mm(&b, &mm(&ri, &b.transpose())?)?))?;
    let rho = la::eigs(&mm(&x, &z)?)?.iter().fold(0.0f64, |acc, e| acc.max(e.0.hypot(e.1)));
    let gmin = (1.0 + rho).sqrt();
    let gam = 1.1 * gmin;
    let g2 = gam * gam;
    // central controller (positive feedback) from McFarlane & Glover
    let f = la::scale(&mm(&ri, &la::add(&mm(&d.transpose(), &c)?, &mm(&b.transpose(), &x)?))?, -1.0);
    let l = la::add(&la::scale(&la::eye(n), 1.0 - g2), &mm(&x, &z)?);
    let lti_ = la::inv(&l.transpose())?;
    let gain = la::scale(&mm(&lti_, &mm(&z, &c.transpose())?)?, g2);
    let ak = la::add(&la::add(&a, &mm(&b, &f)?), &mm(&gain, &la::add(&c, &mm(&d, &f)?))?);
    let kpos = tidy(ak, gain, mm(&b.transpose(), &x)?, la::scale(&d.transpose(), -1.0))?;
    // negative-feedback convention, then undo the shaping: K = W1 Ks W2
    let mut k = lti::series(&kpos, &Lti::gain_matrix(&la::scale(&la::eye(m), -1.0), 0.0))?;
    if let Some(w) = w2 {
        k = lti::series(w, &k)?;
    }
    if let Some(w) = w1 {
        k = lti::series(&k, w)?;
    }
    let _ = p;
    Ok((k, gam))
}
