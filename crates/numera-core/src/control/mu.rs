//! Structured singular value (μ) bounds and robustness analysis of uncertain systems:
//! `mussv` on matrices, `robstab` (robust stability margin), `robgain` (robust gain
//! margin) and `wcgain` (worst-case peak gain).
//!
//! Upper bounds on μ use D-scalings (real blocks are treated as complex, which keeps the
//! bound valid but can make it conservative). Lower bounds come from explicit
//! perturbations: for matrices, Δ₀ from the scaled singular vectors and from vertex and
//! random searches; for systems, every candidate perturbation is closed into the model
//! and checked in the time domain (its poles), so the reported destabilizing or
//! worst-case perturbation is always a real one.

#![allow(clippy::needless_range_loop, clippy::type_complexity)]

use super::analysis;
use super::la;
use super::lti::{self, Lti};
use super::uncertain::{self, AtomKind, Rand, Unc, Val};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// A complex matrix as (real part, imaginary part).
#[derive(Clone, Debug)]
pub struct CMat {
    pub re: Matrix,
    pub im: Matrix,
}

impl CMat {
    pub(crate) fn rows(&self) -> usize {
        self.re.rows
    }
    pub(crate) fn cols(&self) -> usize {
        self.re.cols
    }
    fn zeros(r: usize, c: usize) -> CMat {
        CMat { re: Matrix::zeros(r, c), im: Matrix::zeros(r, c) }
    }
    fn embed(&self) -> Matrix {
        la::blocks(&[&[&self.re, &la::scale(&self.im, -1.0)], &[&self.im, &self.re]])
    }
    pub(crate) fn mul(&self, o: &CMat) -> Result<CMat> {
        Ok(CMat {
            re: la::sub(&la::mm(&self.re, &o.re)?, &la::mm(&self.im, &o.im)?),
            im: la::add(&la::mm(&self.re, &o.im)?, &la::mm(&self.im, &o.re)?),
        })
    }
    /// Scale row i by r[i] and column j by 1/c[j].
    pub(crate) fn scaled(&self, r: &[f64], c: &[f64]) -> CMat {
        let mut out = self.clone();
        for j in 0..self.cols() {
            for i in 0..self.rows() {
                let f = r[i] / c[j];
                out.re.set(i, j, self.re.get(i, j) * f);
                out.im.set(i, j, self.im.get(i, j) * f);
            }
        }
        out
    }
    /// Largest singular value with its left and right singular vectors (as (re, im) pairs).
    pub(crate) fn top_sv(&self) -> Result<(f64, Vec<(f64, f64)>, Vec<(f64, f64)>)> {
        let (r, c) = (self.rows(), self.cols());
        if r == 0 || c == 0 {
            return Ok((0.0, vec![(0.0, 0.0); r], vec![(0.0, 0.0); c]));
        }
        // top eigenpair of the embedding's Gram matrix EᵀE (2c × 2c) by cyclic Jacobi
        let e = self.embed();
        let n = 2 * c;
        let mut g = vec![0.0; n * n];
        for j in 0..n {
            for i in 0..=j {
                let mut acc = 0.0;
                for k in 0..2 * r {
                    acc += e.get(k, i) * e.get(k, j);
                }
                g[i * n + j] = acc;
                g[j * n + i] = acc;
            }
        }
        let (lam, vec) = sym_top(&mut g, n);
        let sigma = lam.max(0.0).sqrt();
        let v: Vec<(f64, f64)> = (0..c).map(|i| (vec[i], vec[c + i])).collect();
        // u = X v / σ
        let mut u = vec![(0.0, 0.0); r];
        if sigma > 0.0 {
            for (i, ui) in u.iter_mut().enumerate() {
                let (mut a, mut b) = (0.0, 0.0);
                for (j, vj) in v.iter().enumerate() {
                    let (xr, xi) = (self.re.get(i, j), self.im.get(i, j));
                    a += xr * vj.0 - xi * vj.1;
                    b += xr * vj.1 + xi * vj.0;
                }
                *ui = (a / sigma, b / sigma);
            }
        }
        Ok((sigma, u, v))
    }
    fn eigs(&self) -> Result<Vec<(f64, f64)>> {
        if self.rows() == 0 {
            return Ok(Vec::new());
        }
        la::eigs(&self.embed())
    }
}

/// Largest eigenvalue and its unit eigenvector of a symmetric n×n matrix (row-major,
/// overwritten), by cyclic Jacobi rotations: exact and fast for the small matrices here.
fn sym_top(a: &mut [f64], n: usize) -> (f64, Vec<f64>) {
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    for _sweep in 0..60 {
        let off: f64 = (0..n).flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j))).map(|(i, j)| a[i * n + j] * a[i * n + j]).sum();
        let diag: f64 = (0..n).map(|i| a[i * n + i] * a[i * n + i]).sum();
        if off <= 1e-30 * diag.max(1e-300) {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let (app, aqq) = (a[p * n + p], a[q * n + q]);
                let theta = (aqq - app) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (akp, akq) = (a[k * n + p], a[k * n + q]);
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let (apk, aqk) = (a[p * n + k], a[q * n + k]);
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let (vkp, vkq) = (v[k * n + p], v[k * n + q]);
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let best = (0..n).max_by(|&i, &j| a[i * n + i].total_cmp(&a[j * n + j])).unwrap_or(0);
    (a[best * n + best], (0..n).map(|k| v[k * n + best]).collect())
}

/// One block of the uncertainty structure. Δ maps the z channels (columns of Δ) to the
/// w channels (rows); M maps w to z.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    /// δ·I with δ real
    Real,
    /// δ·I with δ complex
    Scalar,
    /// a full complex matrix
    Full,
    /// the same full r×c matrix in k places (I_k ⊗ Δ): a dynamic uncertainty that occurs k times.
    /// `w` and `z` list the channels occurrence by occurrence.
    RepFull(usize),
}

impl Block {
    /// (k, r, c) for a block made of k copies of an r×c matrix
    fn repeats(&self) -> (usize, usize, usize) {
        match self.kind {
            BlockKind::RepFull(k) => (k, self.w.len() / k, self.z.len() / k),
            BlockKind::Scalar | BlockKind::Real => (self.w.len(), 1, 1),
            BlockKind::Full => (1, self.w.len(), self.z.len()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: BlockKind,
    /// w (row) channel indices and z (column) channel indices
    pub w: Vec<usize>,
    pub z: Vec<usize>,
}

/// MATLAB-style block list: [-r 0] repeated real scalar, [r 0] repeated complex scalar,
/// [rows cols] full complex block (Δ rows × cols).
pub fn blocks_from_spec(spec: &Matrix) -> Result<Vec<Block>> {
    if spec.cols != 2 {
        return Err(Error::msg("the block structure must have two columns").hint("rows like [-1 0] (real scalar), [2 0] (repeated complex scalar) or [2 3] (full 2×3 block)"));
    }
    let (mut w, mut z) = (0, 0);
    let mut out = Vec::new();
    for i in 0..spec.rows {
        let (a, b) = (spec.get(i, 0), spec.get(i, 1));
        if a.fract() != 0.0 || b.fract() != 0.0 || a == 0.0 || b < 0.0 {
            return Err(Error::msg(format!("block {} is not valid", i + 1)).hint("rows like [-1 0], [2 0] or [2 3]"));
        }
        let (kind, r, c) = if b == 0.0 {
            (if a < 0.0 { BlockKind::Real } else { BlockKind::Scalar }, a.abs() as usize, a.abs() as usize)
        } else {
            if a < 0.0 {
                return Err(Error::msg("full blocks are complex: give positive sizes"));
            }
            (BlockKind::Full, a as usize, b as usize)
        };
        out.push(Block { kind, w: (w..w + r).collect(), z: (z..z + c).collect() });
        w += r;
        z += c;
    }
    Ok(out)
}

/// The structure of an uncertain system's Δ: a repeated real block per real atom, and per
/// uncertain dynamics a full block (one occurrence) or a repeated full block I_k ⊗ Δ.
pub fn blocks_of(u: &Unc) -> Vec<Block> {
    let mut by_atom: Vec<Block> = Vec::new();
    let mut dyns: Vec<(usize, Block)> = Vec::new();
    let (mut w, mut z) = (0, 0);
    let mut real_of = vec![None; u.atoms.len()];
    for &k in &u.occ {
        let (r, c) = u.atoms[k].size();
        match u.atoms[k].kind {
            AtomKind::Real { .. } => {
                let idx = *real_of[k].get_or_insert_with(|| {
                    by_atom.push(Block { kind: BlockKind::Real, w: vec![], z: vec![] });
                    by_atom.len() - 1
                });
                by_atom[idx].w.push(w);
                by_atom[idx].z.push(z);
            }
            AtomKind::Dyn { .. } => match dyns.iter_mut().find(|(a, _)| *a == k) {
                Some((_, b)) => {
                    b.w.extend(w..w + r);
                    b.z.extend(z..z + c);
                    b.kind = BlockKind::RepFull(b.w.len() / r);
                }
                None => dyns.push((k, Block { kind: BlockKind::Full, w: (w..w + r).collect(), z: (z..z + c).collect() })),
            },
        }
        w += r;
        z += c;
    }
    by_atom.extend(dyns.into_iter().map(|(_, b)| b));
    by_atom
}

/// Scaling parameters: one per channel of a scalar block, one per full block.
pub(crate) fn params(blocks: &[Block]) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut p = Vec::new();
    for b in blocks {
        match b.kind {
            BlockKind::Full => p.push((b.z.clone(), b.w.clone())),
            BlockKind::RepFull(k) => {
                let (_, r, c) = b.repeats();
                for i in 0..k {
                    p.push((b.z[i * c..(i + 1) * c].to_vec(), b.w[i * r..(i + 1) * r].to_vec()));
                }
            }
            _ => {
                for (zi, wi) in b.z.iter().zip(&b.w) {
                    p.push((vec![*zi], vec![*wi]));
                }
            }
        }
    }
    p
}

pub(crate) fn apply(prm: &[(Vec<usize>, Vec<usize>)], x: &[f64], nz: usize, nw: usize) -> (Vec<f64>, Vec<f64>) {
    let (mut dz, mut dw) = (vec![1.0; nz], vec![1.0; nw]);
    for ((zs, ws), &l) in prm.iter().zip(x) {
        let e = l.exp();
        for &i in zs {
            dz[i] = e;
        }
        for &j in ws {
            dw[j] = e;
        }
    }
    (dz, dw)
}

/// Upper bound on μ: min over D of σ̄(D_z M D_w⁻¹), with the optimal scaling
/// (returned as log-scales so a nearby problem can start from it).
pub fn mu_upper(m: &CMat, blocks: &[Block], start: Option<&[f64]>) -> Result<(f64, Vec<f64>)> {
    let (nz, nw) = (m.rows(), m.cols());
    let prm = params(blocks);
    let np = prm.len();
    let f = |x: &[f64]| -> Result<(f64, Vec<(f64, f64)>, Vec<(f64, f64)>)> {
        let (dz, dw) = apply(&prm, x, nz, nw);
        m.scaled(&dz, &dw).top_sv()
    };
    let mut x = match start {
        Some(s) if s.len() == np => s.to_vec(),
        _ => {
            // Osborne-like start: balance the row and column norms of |M|
            let mut x = vec![0.0; np];
            for _ in 0..20 {
                for (k, (zs, ws)) in prm.iter().enumerate() {
                    let (dz, dw) = apply(&prm, &x, nz, nw);
                    let mut row = 0.0;
                    let mut col = 0.0;
                    for &i in zs {
                        for j in 0..nw {
                            row += (m.re.get(i, j).hypot(m.im.get(i, j)) * dz[i] / dw[j]).powi(2);
                        }
                    }
                    for &j in ws {
                        for i in 0..nz {
                            col += (m.re.get(i, j).hypot(m.im.get(i, j)) * dz[i] / dw[j]).powi(2);
                        }
                    }
                    if row > 0.0 && col > 0.0 {
                        x[k] += 0.25 * (col / row).ln();
                    }
                }
            }
            x
        }
    };
    if np <= 1 {
        let (s, _, _) = f(&x)?;
        return Ok((s, x));
    }
    let refine = |fx: f64, x: &[f64]| -> Result<f64> {
        if !blocks.iter().any(|b| b.repeats().0 > 1 && b.kind != BlockKind::Real) {
            return Ok(fx);
        }
        let (dz, dw) = apply(&prm, x, nz, nw);
        Ok(fx.min(refine_repeated(&m.scaled(&dz, &dw), blocks)?))
    };
    let (mut fx, mut u, mut v) = f(&x)?;
    let mut step = 0.5;
    for _ in 0..80 {
        // gradient of σ̄ in the log-scales: σ (Σ|u_z|² - Σ|v_w|²)
        let g: Vec<f64> = prm
            .iter()
            .map(|(zs, ws)| fx * (zs.iter().map(|&i| u[i].0 * u[i].0 + u[i].1 * u[i].1).sum::<f64>() - ws.iter().map(|&j| v[j].0 * v[j].0 + v[j].1 * v[j].1).sum::<f64>()))
            .collect();
        let gn = g.iter().map(|v| v * v).sum::<f64>().sqrt();
        if gn <= 1e-9 * fx.max(1e-300) {
            break;
        }
        let mut improved = false;
        while step > 1e-8 {
            let xn: Vec<f64> = x.iter().zip(&g).map(|(a, b)| a - step * b / gn).collect();
            let (fn_, un, vn) = f(&xn)?;
            if fn_ < fx * (1.0 - 1e-10) {
                x = xn;
                fx = fn_;
                u = un;
                v = vn;
                step *= 1.5;
                improved = true;
                break;
            }
            step *= 0.5;
        }
        if !improved {
            break;
        }
    }
    let fr = refine(fx, &x)?;
    Ok((fr, x))
}

/// The upper bound with full scalings for repeated blocks: σ̄((T⊗I) M (T⊗I)⁻¹) over
/// nonsingular complex k×k matrices T (they commute with I_k ⊗ Δ), by finite-difference descent.
fn refine_repeated(m: &CMat, blocks: &[Block]) -> Result<f64> {
    let reps: Vec<&Block> = blocks.iter().filter(|b| b.repeats().0 > 1 && b.kind != BlockKind::Real).collect();
    let sizes: Vec<usize> = reps.iter().map(|b| b.repeats().0).collect();
    let npar: usize = sizes.iter().map(|k| 2 * k * k).sum();
    let (nz, nw) = (m.rows(), m.cols());
    let value = |x: &[f64]| -> Result<f64> {
        let mut dz = CMat { re: la::eye(nz), im: Matrix::zeros(nz, nz) };
        let mut dwi = CMat { re: la::eye(nw), im: Matrix::zeros(nw, nw) };
        let mut off = 0;
        for (b, &k) in reps.iter().zip(&sizes) {
            let (_, r, c) = b.repeats();
            let mut t = CMat { re: la::eye(k), im: Matrix::zeros(k, k) };
            for i in 0..k {
                for j in 0..k {
                    t.re.set(i, j, t.re.get(i, j) + x[off + 2 * (i * k + j)]);
                    t.im.set(i, j, x[off + 2 * (i * k + j) + 1]);
                }
            }
            off += 2 * k * k;
            let Ok(inv) = la::inv(&t.embed()) else { return Ok(f64::INFINITY) };
            let ti = CMat { re: la::part(&inv, 0, k, 0, k), im: la::part(&inv, k, 2 * k, 0, k) };
            for i in 0..k {
                for j in 0..k {
                    for q in 0..c {
                        dz.re.set(b.z[i * c + q], b.z[j * c + q], t.re.get(i, j));
                        dz.im.set(b.z[i * c + q], b.z[j * c + q], t.im.get(i, j));
                    }
                    for q in 0..r {
                        dwi.re.set(b.w[i * r + q], b.w[j * r + q], ti.re.get(i, j));
                        dwi.im.set(b.w[i * r + q], b.w[j * r + q], ti.im.get(i, j));
                    }
                }
            }
        }
        Ok(dz.mul(m)?.mul(&dwi)?.top_sv()?.0)
    };
    let mut x = vec![0.0; npar];
    let mut fx = value(&x)?;
    let mut step = 0.2;
    for _ in 0..40 {
        let h = 1e-6;
        let mut g = vec![0.0; npar];
        for p in 0..npar {
            let mut xp = x.clone();
            xp[p] += h;
            g[p] = (value(&xp)? - fx) / h;
        }
        let gn = g.iter().map(|v| v * v).sum::<f64>().sqrt();
        if gn < 1e-9 * fx.max(1e-300) {
            break;
        }
        let mut moved = false;
        while step > 1e-7 {
            let xn: Vec<f64> = x.iter().zip(&g).map(|(a, b)| a - step * b / gn).collect();
            let fnew = value(&xn)?;
            if fnew < fx * (1.0 - 1e-9) {
                x = xn;
                fx = fnew;
                step *= 1.5;
                moved = true;
                break;
            }
            step *= 0.5;
        }
        if !moved {
            break;
        }
    }
    Ok(fx)
}

/// Is the mixed real/complex μ bound of M below 1? (Young, Newlin and Doyle: μ < 1 if for
/// some D and real G on the real channels σ̄((I + G²)^-¼ (D M D⁻¹ - jG)(I + G²)^-¼) < 1.)
/// The complex bound is tried first; G-scalings only matter for real blocks.
pub fn mixed_below_one(m: &CMat, blocks: &[Block], start: Option<&[f64]>) -> Result<bool> {
    let (ubc, xc) = mu_upper(m, blocks, start)?;
    if ubc < 1.0 {
        return Ok(true);
    }
    let reals: Vec<(usize, usize)> = blocks.iter().filter(|b| b.kind == BlockKind::Real).flat_map(|b| b.z.iter().copied().zip(b.w.iter().copied())).collect();
    if reals.is_empty() {
        return Ok(false);
    }
    let (nz, nw) = (m.rows(), m.cols());
    let prm = params(blocks);
    let nd = prm.len();
    // value and gradient: d/d(log d) = σ(Σ|u_z|² - Σ|v_w|²); d/dg = (q'/q)σ(|u_z|² + |v_w|²) + q² Im(conj(u_z) v_w)
    let fg = |x: &[f64]| -> Result<(f64, Vec<f64>)> {
        let (dz, dw) = apply(&prm, &x[..nd], nz, nw);
        let mut a = m.scaled(&dz, &dw);
        let (mut lz, mut rw) = (vec![1.0; nz], vec![1.0; nw]);
        for (k, &(zi, wi)) in reals.iter().enumerate() {
            let g = x[nd + k];
            a.im.set(zi, wi, a.im.get(zi, wi) - g);
            let q = (1.0 + g * g).powf(-0.25);
            lz[zi] = q;
            rw[wi] = 1.0 / q;
        }
        let (sig, u, v) = a.scaled(&lz, &rw).top_sv()?;
        let mut grad: Vec<f64> = prm
            .iter()
            .map(|(zs, ws)| sig * (zs.iter().map(|&i| u[i].0 * u[i].0 + u[i].1 * u[i].1).sum::<f64>() - ws.iter().map(|&j| v[j].0 * v[j].0 + v[j].1 * v[j].1).sum::<f64>()))
            .collect();
        for (k, &(zi, wi)) in reals.iter().enumerate() {
            let g = x[nd + k];
            let q2 = (1.0 + g * g).powf(-0.5);
            let dlogq = -0.5 * g / (1.0 + g * g);
            let (uz, vw) = (u[zi], v[wi]);
            let im = uz.0 * vw.1 - uz.1 * vw.0; // Im(conj(u) v)
            grad.push(dlogq * sig * (uz.0 * uz.0 + uz.1 * uz.1 + vw.0 * vw.0 + vw.1 * vw.1) + q2 * im);
        }
        Ok((sig, grad))
    };
    let f = |x: &[f64]| -> Result<f64> { Ok(fg(x)?.0) };
    let mut x: Vec<f64> = xc.iter().copied().chain(std::iter::repeat_n(0.0, reals.len())).collect();
    let mut fx = f(&x)?;
    let mut step = 0.5;
    for _ in 0..30 {
        if fx < 1.0 {
            return Ok(true);
        }
        let (_, g) = fg(&x)?;
        let gn = g.iter().map(|v| v * v).sum::<f64>().sqrt();
        if gn < 1e-10 {
            break;
        }
        let mut moved = false;
        while step > 1e-5 {
            let xn: Vec<f64> = x.iter().zip(&g).map(|(a, b)| a - step * b / gn).collect();
            let fnew = f(&xn)?;
            if fnew < fx {
                x = xn;
                fx = fnew;
                step *= 1.5;
                moved = true;
                break;
            }
            step *= 0.5;
        }
        if !moved {
            break;
        }
    }
    Ok(fx < 1.0)
}

fn scaled_by(m: &CMat, k: f64) -> CMat {
    CMat { re: la::scale(&m.re, k), im: la::scale(&m.im, k) }
}

/// Mixed real/complex upper bound on μ (bisection on [`mixed_below_one`]).
pub fn mu_upper_mixed(m: &CMat, blocks: &[Block]) -> Result<f64> {
    let (ubc, _) = mu_upper(m, blocks, None)?;
    if ubc <= 0.0 || !blocks.iter().any(|b| b.kind == BlockKind::Real) {
        return Ok(ubc);
    }
    let (mut lo, mut hi) = (0.0, ubc);
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if mixed_below_one(&scaled_by(m, 1.0 / mid), blocks, None)? { hi = mid } else { lo = mid }
        if hi - lo <= 2e-3 * hi {
            break;
        }
    }
    Ok(hi)
}

/// Lower bound on μ for one candidate Δ₀ (each block of norm ≤ 1): the largest |λ| over
/// eigenvalues λ of M Δ₀ that can be used (real ones only if Δ₀ has real blocks).
fn lb_of(m: &CMat, delta: &CMat, has_real: bool) -> Result<(f64, (f64, f64))> {
    let md = m.mul(delta)?;
    let mut best = (0.0f64, (1.0, 0.0));
    if md.re.data.iter().chain(&md.im.data).any(|v| !v.is_finite()) {
        return Ok(best); // a degenerate candidate (e.g. a zero singular vector)
    }
    for (re, im) in md.eigs()? {
        let mag = re.hypot(im);
        if (!has_real || im.abs() <= 1e-9 * mag.max(1e-300)) && mag > best.0 {
            best = (mag, (re, im));
        }
    }
    Ok(best)
}

/// Δ₀/λ scaled back to unit size: the perturbation direction that makes I - MΔ singular.
fn rotate(d: &CMat, lam: (f64, f64)) -> CMat {
    let mag = lam.0.hypot(lam.1).max(1e-300);
    let (c, s) = (lam.0 / mag, -lam.1 / mag); // conj(λ)/|λ|
    CMat { re: la::sub(&la::scale(&d.re, c), &la::scale(&d.im, s)), im: la::add(&la::scale(&d.re, s), &la::scale(&d.im, c)) }
}

/// Build Δ₀ (nw × nz) from per-block choices.
fn delta_from(blocks: &[Block], nw: usize, nz: usize, choose: &mut dyn FnMut(usize, &Block) -> CMat) -> CMat {
    let mut d = CMat::zeros(nw, nz);
    for (k, b) in blocks.iter().enumerate() {
        let blk = choose(k, b);
        for (r, &wi) in b.w.iter().enumerate() {
            for (c, &zi) in b.z.iter().enumerate() {
                d.re.set(wi, zi, blk.re.get(r, c));
                d.im.set(wi, zi, blk.im.get(r, c));
            }
        }
    }
    d
}

fn scalar_block(n: usize, re: f64, im: f64) -> CMat {
    let mut b = CMat::zeros(n, n);
    for i in 0..n {
        b.re.set(i, i, re);
        b.im.set(i, i, im);
    }
    b
}

/// I_k ⊗ Δ₀
fn repeat_block(k: usize, d: &CMat) -> CMat {
    let (r, c) = (d.rows(), d.cols());
    let mut out = CMat::zeros(k * r, k * c);
    for i in 0..k {
        for a in 0..r {
            for b in 0..c {
                out.re.set(i * r + a, i * c + b, d.re.get(a, b));
                out.im.set(i * r + a, i * c + b, d.im.get(a, b));
            }
        }
    }
    out
}

/// Rank-one full block from vectors: Δ = v u* / (|v| |u|) with v on the w side, u on the z side.
fn rank_one(v: &[(f64, f64)], u: &[(f64, f64)]) -> CMat {
    let nv = v.iter().map(|x| x.0 * x.0 + x.1 * x.1).sum::<f64>().sqrt().max(1e-300);
    let nu = u.iter().map(|x| x.0 * x.0 + x.1 * x.1).sum::<f64>().sqrt().max(1e-300);
    let mut b = CMat::zeros(v.len(), u.len());
    for (i, a) in v.iter().enumerate() {
        for (j, c) in u.iter().enumerate() {
            // a * conj(c)
            b.re.set(i, j, (a.0 * c.0 + a.1 * c.1) / (nv * nu));
            b.im.set(i, j, (a.1 * c.0 - a.0 * c.1) / (nv * nu));
        }
    }
    b
}

/// Lower bound on μ and the perturbation direction that achieves it.
pub fn mu_lower(m: &CMat, blocks: &[Block], scales: &[f64], rnd: &mut Rand) -> Result<(f64, CMat)> {
    let (nz, nw) = (m.rows(), m.cols());
    let has_real = blocks.iter().any(|b| b.kind == BlockKind::Real);
    let prm = params(blocks);
    let (dz, dw) = apply(&prm, scales, nz, nw);
    let (_, u, v) = m.scaled(&dz, &dw).top_sv()?;
    // undo the scaling: z-side vector D_z⁻¹ u, w-side vector D_w⁻¹ v
    let uz: Vec<(f64, f64)> = u.iter().zip(&dz).map(|(x, d)| (x.0 / d, x.1 / d)).collect();
    let vw: Vec<(f64, f64)> = v.iter().zip(&dw).map(|(x, d)| (x.0 / d, x.1 / d)).collect();
    let mut best = (0.0f64, CMat::zeros(nw, nz));
    let consider = |d: CMat, best: &mut (f64, CMat)| -> Result<()> {
        let real_used = has_real && blocks.iter().any(|b| b.kind == BlockKind::Real && b.w.iter().zip(&b.z).any(|(&wi, &zi)| d.re.get(wi, zi) != 0.0));
        let (l, lam) = lb_of(m, &d, real_used)?;
        if l > best.0 {
            *best = (l, rotate(&d, lam));
        }
        Ok(())
    };
    // 1. aligned with the scaled singular vectors
    let aligned = |only_complex: bool| {
        let (uz, vw) = (uz.clone(), vw.clone());
        move |_: usize, b: &Block| -> CMat {
            let zs: Vec<(f64, f64)> = b.z.iter().map(|&i| uz[i]).collect();
            let ws: Vec<(f64, f64)> = b.w.iter().map(|&j| vw[j]).collect();
            // inner product Σ v_j conj(u_j)
            let (ip_re, ip_im) = zs.iter().zip(&ws).fold((0.0, 0.0), |acc, (a, c)| (acc.0 + c.0 * a.0 + c.1 * a.1, acc.1 + c.1 * a.0 - c.0 * a.1));
            match b.kind {
                BlockKind::Full => rank_one(&ws, &zs),
                BlockKind::RepFull(k) => {
                    // one Δ₀ for every copy: the top singular pair of Σ_i v_i u_i*
                    let (_, r, c) = b.repeats();
                    let mut sum = CMat::zeros(r, c);
                    for i in 0..k {
                        let one = rank_one(&ws[i * r..(i + 1) * r], &zs[i * c..(i + 1) * c]);
                        let wt = ws[i * r..(i + 1) * r].iter().chain(&zs[i * c..(i + 1) * c]).map(|x| x.0 * x.0 + x.1 * x.1).sum::<f64>();
                        sum.re = la::add(&sum.re, &la::scale(&one.re, wt));
                        sum.im = la::add(&sum.im, &la::scale(&one.im, wt));
                    }
                    let (_, a, bb) = sum.top_sv().unwrap_or((0.0, vec![(1.0, 0.0); r], vec![(1.0, 0.0); c]));
                    repeat_block(k, &rank_one(&a, &bb))
                }
                BlockKind::Scalar => {
                    let r = ip_re.hypot(ip_im).max(1e-300);
                    scalar_block(b.w.len(), ip_re / r, ip_im / r)
                }
                BlockKind::Real if only_complex => scalar_block(b.w.len(), 0.0, 0.0),
                BlockKind::Real => scalar_block(b.w.len(), if ip_re >= 0.0 { 1.0 } else { -1.0 }, 0.0),
            }
        }
    };
    consider(delta_from(blocks, nw, nz, &mut aligned(false)), &mut best)?;
    consider(delta_from(blocks, nw, nz, &mut aligned(true)), &mut best)?;
    // 2. real vertices (complex blocks aligned)
    let reals: Vec<usize> = blocks.iter().enumerate().filter(|(_, b)| b.kind == BlockKind::Real).map(|(k, _)| k).collect();
    let nv = reals.len();
    let combos: Vec<u64> = if nv <= 10 { (0..(1u64 << nv)).collect() } else { (0..1024).map(|_| (rnd.unit() * (1u64 << 62) as f64) as u64).collect() };
    for bits in combos {
        let al = aligned(false);
        let d = delta_from(blocks, nw, nz, &mut |k, b| {
            if let Some(pos) = reals.iter().position(|&r| r == k) {
                scalar_block(b.w.len(), if (bits >> (pos % 63)) & 1 == 1 { 1.0 } else { -1.0 }, 0.0)
            } else {
                al(k, b)
            }
        });
        consider(d, &mut best)?;
    }
    // 3. random candidates with a little hill climbing on the best
    for _ in 0..60 {
        let d = delta_from(blocks, nw, nz, &mut |_, b| match b.kind {
            BlockKind::Real => scalar_block(b.w.len(), rnd.uniform(-1.0, 1.0), 0.0),
            BlockKind::Scalar => {
                let t = rnd.uniform(-std::f64::consts::PI, std::f64::consts::PI);
                scalar_block(b.w.len(), t.cos(), t.sin())
            }
            BlockKind::Full => {
                let v: Vec<(f64, f64)> = b.w.iter().map(|_| (rnd.normal(), rnd.normal())).collect();
                let u: Vec<(f64, f64)> = b.z.iter().map(|_| (rnd.normal(), rnd.normal())).collect();
                rank_one(&v, &u)
            }
            BlockKind::RepFull(k) => {
                let (_, r, c) = b.repeats();
                let v: Vec<(f64, f64)> = (0..r).map(|_| (rnd.normal(), rnd.normal())).collect();
                let u: Vec<(f64, f64)> = (0..c).map(|_| (rnd.normal(), rnd.normal())).collect();
                repeat_block(k, &rank_one(&v, &u))
            }
        });
        consider(d, &mut best)?;
    }
    Ok(best)
}

/// μ bounds of a complex matrix for the structure: (upper, lower).
pub fn mussv(m: &CMat, blocks: &[Block], rnd: &mut Rand) -> Result<(f64, f64)> {
    let nw: usize = blocks.iter().map(|b| b.w.len()).sum();
    let nz: usize = blocks.iter().map(|b| b.z.len()).sum();
    if m.rows() != nz || m.cols() != nw {
        return Err(Error::msg(format!("the matrix is {}×{} but the block structure needs {nz}×{nw}", m.rows(), m.cols()))
            .hint("M maps the outputs of Δ to its inputs: rows = total columns of the blocks, columns = total rows"));
    }
    let (_, x) = mu_upper(m, blocks, None)?;
    let ub = mu_upper_mixed(m, blocks)?;
    let (lb, _) = mu_lower(m, blocks, &x, rnd)?;
    Ok((ub.max(lb), lb))
}

// ------------------------------------------------------------ systems

pub(crate) fn cmat_at(g: &Lti, w: f64) -> Result<CMat> {
    let (re, im) = analysis::freq_matrix(g, w)?;
    Ok(CMat { re, im })
}

pub(crate) fn grid(g: &Lti) -> Result<Vec<f64>> {
    let mut w = analysis::freq_grid(&[g], 12)?;
    if w.len() > 80 {
        let step = w.len() as f64 / 80.0;
        w = (0..80).map(|i| w[(i as f64 * step) as usize]).collect();
    }
    Ok(w)
}

/// μ upper bound of M11 over a frequency grid, refined around the peak: (peak, frequency).
fn mu_peak(m11: &Lti, blocks: &[Block], extra: &dyn Fn(&CMat) -> Result<f64>) -> Result<(f64, f64)> {
    let w = grid(m11)?;
    let mut vals = Vec::with_capacity(w.len());
    for &wi in &w {
        vals.push(extra(&cmat_at(m11, wi)?)?);
    }
    let _ = blocks;
    let (mut bi, mut bv) = (0, vals[0]);
    for (i, &v) in vals.iter().enumerate() {
        if v > bv {
            bi = i;
            bv = v;
        }
    }
    // golden-section refinement between the neighbours
    let (mut lo, mut hi) = (w[bi.saturating_sub(1)].ln(), w[(bi + 1).min(w.len() - 1)].ln());
    let phi = 0.618_033_988_749_895;
    let mut best = (bv, w[bi]);
    for _ in 0..20 {
        let (x1, x2) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
        let (f1, f2) = (extra(&cmat_at(m11, x1.exp())?)?, extra(&cmat_at(m11, x2.exp())?)?);
        for (f, x) in [(f1, x1), (f2, x2)] {
            if f > best.0 {
                best = (f, x.exp());
            }
        }
        if f1 > f2 {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    // the static gain matters too (dc, and infinity for continuous systems)
    for wi in [0.0, if m11.is_discrete() { std::f64::consts::PI / m11.ts } else { 1e8 }] {
        let f = extra(&cmat_at(m11, wi)?)?;
        if f > best.0 {
            best = (f, wi);
        }
    }
    Ok(best)
}

/// Peak over frequency of the mixed μ upper bound: the complex bound is cheap, so the
/// mixed bound is only computed where the complex one is above the best mixed value.
pub(crate) fn mixed_peak(m11: &Lti, blocks: &[Block]) -> Result<(f64, f64)> {
    let has_real = blocks.iter().any(|b| b.kind == BlockKind::Real);
    let (cpk, cw) = mu_peak(m11, blocks, &|m| Ok(mu_upper(m, blocks, None)?.0))?;
    if !has_real {
        return Ok((cpk, cw));
    }
    let mut w = grid(m11)?;
    w.push(cw);
    w.push(0.0);
    let mut vals: Vec<(f64, f64)> = Vec::new();
    for &wi in &w {
        vals.push((mu_upper(&cmat_at(m11, wi)?, blocks, None)?.0, wi));
    }
    vals.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best = (0.0f64, cw);
    for (cub, wi) in vals {
        if cub <= best.0 {
            break;
        }
        let mub = mu_upper_mixed(&cmat_at(m11, wi)?, blocks)?;
        if mub > best.0 {
            best = (mub, wi);
        }
    }
    // refine around the peak
    let (mut lo, mut hi) = ((best.1 * 0.8).max(1e-12).ln(), (best.1 * 1.25).max(1e-11).ln());
    if best.1 > 0.0 {
        let phi = 0.618_033_988_749_895;
        for _ in 0..8 {
            let (x1, x2) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
            let f1 = mu_upper_mixed(&cmat_at(m11, x1.exp())?, blocks)?;
            let f2 = mu_upper_mixed(&cmat_at(m11, x2.exp())?, blocks)?;
            for (f, x) in [(f1, x1), (f2, x2)] {
                if f > best.0 {
                    best = (f, x.exp());
                }
            }
            if f1 > f2 { hi = x2 } else { lo = x1 }
        }
    }
    Ok(best)
}

/// Phase-matching first-order all-pass: magnitude 1, phase θ at frequency w.
fn allpass(theta: f64, w: f64, ts: f64) -> Result<Lti> {
    let pi = std::f64::consts::PI;
    let mut th = theta.rem_euclid(2.0 * pi);
    if th > pi {
        th -= 2.0 * pi;
    } // (-π, π]
    let (sign, th) = if th > 0.0 { (-1.0, th - pi) } else { (1.0, th) }; // th ∈ (-π, 0]
    if th.abs() < 1e-9 || w <= 0.0 {
        return Ok(Lti::gain(sign, ts));
    }
    if ts > 0.0 {
        // (1 - a z)/(z - a) has phase -ωT - 2 atan(a sin ωT / (1 - a cos ωT)); solve for a by bisection
        let wt = (w * ts).min(pi - 1e-6);
        let phase = |a: f64| {
            let z = (wt.cos(), wt.sin());
            let n = (1.0 - a * z.0, -a * z.1);
            let d = (z.0 - a, z.1);
            n.1.atan2(n.0) - d.1.atan2(d.0)
        };
        let (mut lo, mut hi) = (-0.999, 0.999);
        let target = th;
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            let p = phase(mid).rem_euclid(-2.0 * pi);
            let p = if p > 0.0 { p - 2.0 * pi } else { p };
            if p > target { lo = mid } else { hi = mid }
        }
        let a = 0.5 * (lo + hi);
        return lti::series(&Lti::tf(&[-a, 1.0], &[1.0, -a], ts)?, &Lti::gain(sign, ts));
    }
    // (β - s)/(β + s): phase -2 atan(ω/β)
    let beta = w / (-th / 2.0).tan();
    if !beta.is_finite() || beta > 1e10 {
        return Ok(Lti::gain(sign, 0.0));
    }
    lti::series(&Lti::tf(&[-1.0, beta], &[1.0, beta], 0.0)?, &Lti::gain(sign, 0.0))
}

/// Realize a candidate Δ₀ found at frequency w as atom values: real atoms take the real
/// diagonal entries, dynamics become stable all-pass rank-one systems matching Δ₀ at w.
pub(crate) fn vals_from_delta(u: &Unc, d: &CMat, w: f64, ts: f64) -> Result<Vec<Val>> {
    let mut vals: Vec<Option<Val>> = vec![None; u.atoms.len()];
    let (mut wi, mut zi) = (0, 0);
    for &k in &u.occ {
        let (r, c) = u.atoms[k].size();
        if vals[k].is_none() {
            vals[k] = Some(match u.atoms[k].kind {
                AtomKind::Real { .. } => Val::Real(d.re.get(wi, zi).clamp(-1.0, 1.0)),
                AtomKind::Dyn { .. } => {
                    // rank-one factor of the block: Δ ≈ a b*
                    let blk = CMat { re: la::part(&d.re, wi, wi + r, zi, zi + c), im: la::part(&d.im, wi, wi + r, zi, zi + c) };
                    // a unit-norm direction: the size is the scale t of the search
                    let (_, a, b) = blk.top_sv()?;
                    let s = 1.0;
                    let mut col = Vec::new();
                    for x in &a {
                        let mag = x.0.hypot(x.1);
                        col.push(lti::series(&allpass(x.1.atan2(x.0), w, ts)?, &Lti::gain(mag * s, ts))?);
                    }
                    let mut row = Vec::new();
                    for y in &b {
                        let mag = y.0.hypot(y.1);
                        row.push(lti::series(&allpass(-y.1.atan2(y.0), w, ts)?, &Lti::gain(mag, ts))?);
                    }
                    let colv = lti::concat(&col.into_iter().map(|g| vec![g]).collect::<Vec<_>>())?;
                    let rowv = lti::concat(&[row])?;
                    Val::Dyn(lti::series(&rowv, &colv)?.to_kind(lti::Kind::Ss)?)
                }
            });
        }
        wi += r;
        zi += c;
    }
    Ok(vals.into_iter().map(|v| v.unwrap_or(Val::Real(0.0))).collect())
}

fn stable(u: &Unc, ts: f64, vals: &[Val], t: f64) -> Result<bool> {
    // the closed loop's A matrix directly: Δ (scaled by t) realized as (Ad, Bd, Cd, Dd),
    // w = Q (Dd Cz x + Cd xd) with Q = (I - Dd Dzw)⁻¹
    let (nw, nz) = u.nwz();
    let n = u.a.rows;
    let (mut ads, mut bds, mut cds, mut dds) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &k in &u.occ {
        match &vals[k] {
            Val::Real(d) => {
                ads.push(Matrix::zeros(0, 0));
                bds.push(Matrix::zeros(0, 1));
                cds.push(Matrix::zeros(1, 0));
                dds.push(Matrix::scalar(d * t));
            }
            Val::Dyn(g) => {
                let (a, b, c, d) = g.ss_data()?;
                ads.push(a);
                bds.push(b);
                cds.push(la::scale(&c, t));
                dds.push(la::scale(&d, t));
            }
        }
    }
    let diag = |ms: &[Matrix]| -> Matrix {
        let (r, c): (usize, usize) = (ms.iter().map(|m| m.rows).sum(), ms.iter().map(|m| m.cols).sum());
        let mut out = Matrix::zeros(r, c);
        let (mut i0, mut j0) = (0, 0);
        for m in ms {
            for i in 0..m.rows {
                for j in 0..m.cols {
                    out.set(i0 + i, j0 + j, m.get(i, j));
                }
            }
            i0 += m.rows;
            j0 += m.cols;
        }
        out
    };
    let (ad, bd, cd, dd) = (diag(&ads), diag(&bds), diag(&cds), diag(&dds));
    let bw = la::part(&u.b, 0, n, 0, nw);
    let cz = la::part(&u.c, 0, nz, 0, n);
    let dzw = la::part(&u.d, 0, nz, 0, nw);
    let Ok(q) = la::inv(&la::sub(&la::eye(nw), &la::mm(&dd, &dzw)?)) else { return Ok(false) };
    let qddcz = la::mm(&q, &la::mm(&dd, &cz)?)?;
    let qcd = la::mm(&q, &cd)?;
    let a11 = la::add(&u.a, &la::mm(&bw, &qddcz)?);
    let a12 = la::mm(&bw, &qcd)?;
    let a21 = la::mm(&bd, &la::add(&cz, &la::mm(&dzw, &qddcz)?))?;
    let a22 = la::add(&ad, &la::mm(&bd, &la::mm(&dzw, &qcd)?)?);
    let acl = la::blocks(&[&[&a11, &a12], &[&a21, &a22]]);
    if acl.data.iter().any(|v| !v.is_finite()) {
        return Ok(false); // ill-posed loop
    }
    let p = la::eigs(&acl)?;
    let _ = ts;
    Ok(if ts > 0.0 { p.iter().all(|r| r.0.hypot(r.1) < 1.0 - 1e-9) } else { p.iter().all(|r| r.0 < -1e-9 * r.0.hypot(r.1).max(1.0)) })
}

/// Smallest t ≤ tmax where the condition first fails along the direction (None if it never does).
pub(crate) fn first_failure(ok: &mut dyn FnMut(f64) -> Result<bool>, tmax: f64) -> Result<Option<f64>> {
    let n = 24;
    let mut prev = 0.0;
    for i in 1..=n {
        let t = tmax * (i as f64 / n as f64).powi(2);
        if !ok(t)? {
            let (mut lo, mut hi) = (prev, t);
            for _ in 0..30 {
                let mid = 0.5 * (lo + hi);
                if ok(mid)? { lo = mid } else { hi = mid }
            }
            return Ok(Some(hi));
        }
        prev = t;
    }
    Ok(None)
}

/// Candidate perturbation directions: aligned with μ at the critical frequency, vertices of
/// the real parameters, and random draws.
pub(crate) fn candidates(u: &Unc, ts: f64, crit: Option<(CMat, f64)>, rnd: &mut Rand, nrand: usize) -> Result<Vec<Vec<Val>>> {
    let mut out = Vec::new();
    if let Some((d, w)) = crit {
        out.push(vals_from_delta(u, &d, w, ts)?);
    }
    let reals: Vec<usize> = (0..u.atoms.len()).filter(|&k| u.atoms[k].is_real()).collect();
    let nv = reals.len();
    let combos: Vec<u64> = if nv == 0 { vec![] } else if nv <= 8 { (0..(1u64 << nv)).collect() } else { (0..256).map(|_| (rnd.unit() * (1u64 << 62) as f64) as u64).collect() };
    let base = out.first().cloned();
    for bits in combos {
        let mut v = match &base {
            Some(b) => b.clone(),
            None => uncertain::random_vals_sized(u, ts, rnd, true)?,
        };
        for (pos, &k) in reals.iter().enumerate() {
            v[k] = Val::Real(if (bits >> (pos % 63)) & 1 == 1 { 1.0 } else { -1.0 });
        }
        out.push(v);
    }
    for _ in 0..nrand {
        let mut v = uncertain::random_vals_sized(u, ts, rnd, true)?;
        // random draws inside [-1, 1] (not only the actual range): the margin is relative to the normalized box
        for &k in &reals {
            v[k] = Val::Real(rnd.uniform(-1.0, 1.0));
        }
        out.push(v);
    }
    Ok(out)
}

pub struct Margin {
    pub lower: f64,
    pub upper: f64,
    pub freq: f64,
    /// the destabilizing (or worst-case) values and their scale
    pub worst: Option<(Vec<Val>, f64)>,
}

/// Robust stability margin: the uncertainty can grow by a factor `lower` (guaranteed) and
/// a perturbation of size `upper` destabilizes the system.
pub fn robstab(g: &Lti, rnd: &mut Rand) -> Result<Margin> {
    let u = unc_of(g)?;
    if u.data.is_some() {
        return super::ufrd::robstab(g, rnd);
    }
    let ts = g.ts;
    let nominal = u.nominal(ts)?;
    if !analysis::is_stable(&nominal)? {
        return Ok(Margin { lower: 0.0, upper: 0.0, freq: f64::NAN, worst: Some((vec![Val::Real(0.0); u.atoms.len()], 0.0)) });
    }
    let blocks = blocks_of(u);
    let m11 = u.m11(ts)?;
    let (peak, wpk) = mixed_peak(&m11, &blocks)?;
    let lower = if peak <= 0.0 { f64::INFINITY } else { 1.0 / peak };
    // destabilizing perturbations
    let m = cmat_at(&m11, wpk)?;
    let (_, x) = mu_upper(&m, &blocks, None)?;
    let (lb, d) = mu_lower(&m, &blocks, &x, rnd)?;
    let crit = (lb > 0.0).then_some((d, wpk));
    let tmax = if lower.is_finite() { (4.0 * lower).clamp(2.0, 1e4) } else { 10.0 };
    let mut best: Option<(Vec<Val>, f64)> = None;
    for v in candidates(u, ts, crit, rnd, 40)? {
        let lim = best.as_ref().map_or(tmax, |b| b.1);
        if let Some(t) = first_failure(&mut |t| stable(u, ts, &v, t), lim)? {
            if best.as_ref().is_none_or(|b| t < b.1) {
                best = Some((v, t));
            }
        }
    }
    let upper = best.as_ref().map_or(f64::INFINITY, |b| b.1);
    let freq = match &best {
        Some((v, t)) => crossing_freq(u, ts, v, *t).unwrap_or(wpk),
        None => wpk,
    };
    Ok(Margin { lower: lower.min(upper), upper, freq, worst: best })
}

/// Skewed robust stability: the largest α ≤ `top` such that the system stays stable when the
/// atoms picked by `scaled` (by name) grow to α times their bounds and the others keep theirs,
/// guaranteed by the mixed-μ upper bound of M11 with those columns scaled by α, checked over a
/// frequency grid (bisection on α where the current value fails) and refined around the
/// binding frequency. Returns (α, frequency).
pub fn skewed_lower(g: &Lti, scaled: &dyn Fn(&str) -> bool, top: f64) -> Result<(f64, f64)> {
    if let lti::Model::Unc(u) = &g.model {
        uncertain::no_data(u)?;
    }
    let u = unc_of(g)?;
    let ts = g.ts;
    if !analysis::is_stable(&u.nominal(ts)?)? {
        return Ok((0.0, f64::NAN));
    }
    let blocks = blocks_of(u);
    let mut cols = Vec::new();
    for &k in &u.occ {
        let (r, _) = u.atoms[k].size();
        cols.extend(std::iter::repeat_n(scaled(&u.atoms[k].name), r));
    }
    let m11 = u.m11(ts)?;
    let has_real = blocks.iter().any(|b| b.kind == BlockKind::Real);
    let ok = |m: &CMat, alpha: f64| -> Result<bool> {
        let r = vec![1.0; m.rows()];
        let c: Vec<f64> = cols.iter().map(|&s| if s { 1.0 / alpha } else { 1.0 }).collect();
        let ms = m.scaled(&r, &c);
        let b = if has_real { mu_upper_mixed(&ms, &blocks)? } else { mu_upper(&ms, &blocks, None)?.0 };
        Ok(b < 1.0)
    };
    // the largest α that passes at one frequency, below `cur`
    let tol = 1e-3 * top;
    let at = |w: f64, cur: f64| -> Result<f64> {
        let m = cmat_at(&m11, w)?;
        if ok(&m, cur)? {
            return Ok(cur);
        }
        let (mut a, mut b) = (0.0, cur);
        while b - a > tol {
            let c = 0.5 * (a + b);
            if ok(&m, c)? { a = c } else { b = c }
        }
        Ok(a)
    };
    let mut w = grid(&m11)?;
    w.push(0.0);
    w.push(if ts > 0.0 { std::f64::consts::PI / ts } else { 1e8 });
    let (mut best, mut wb) = (top, f64::NAN);
    for &wi in &w {
        let a = at(wi, best)?;
        if a < best {
            best = a;
            wb = wi;
        }
    }
    if wb.is_finite() && wb > 0.0 {
        let (mut lo, mut hi) = ((wb * 0.7).ln(), (wb * 1.4).ln());
        let phi = 0.618_033_988_749_895;
        for _ in 0..10 {
            let (x1, x2) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
            let (f1, f2) = (at(x1.exp(), best)?, at(x2.exp(), best)?);
            for (f, x) in [(f1, x1), (f2, x2)] {
                if f < best {
                    best = f;
                    wb = x.exp();
                }
            }
            if f1 < f2 { hi = x2 } else { lo = x1 }
        }
    }
    Ok((best, wb))
}

/// Frequency of the pole closest to the stability boundary.
fn crossing_freq(u: &Unc, ts: f64, v: &[Val], t: f64) -> Result<f64> {
    let p = uncertain::instance(u, ts, v, t)?.poles()?;
    let pick = if ts > 0.0 {
        p.iter().min_by(|a, b| (a.0.hypot(a.1) - 1.0).abs().total_cmp(&(b.0.hypot(b.1) - 1.0).abs())).map(|r| r.1.atan2(r.0).abs() / ts)
    } else {
        p.iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).map(|r| r.1.abs())
    };
    Ok(pick.unwrap_or(0.0))
}

pub(crate) fn unc_of(g: &Lti) -> Result<&Unc> {
    match &g.model {
        lti::Model::Unc(u) => Ok(u),
        _ => Err(Error::msg("the system has no uncertain elements").hint("build one with ureal or ultidyn, e.g. k = ureal(\"k\", 2, \"Percentage\", 20)")),
    }
}

/// The full system matrix at w with the uncertainty channels first: [M11 M12; M21 M22].
fn full_at(u: &Unc, ts: f64, w: f64) -> Result<CMat> {
    cmat_at(&u.plant(ts)?, w)
}

/// Structure with a full performance block appended (maps the outputs y to the inputs u).
pub(crate) fn with_perf(blocks: &[Block], u: &Unc) -> Vec<Block> {
    let (nw, nz) = u.nwz();
    let (py, pu) = u.io();
    let mut b = blocks.to_vec();
    b.push(Block { kind: BlockKind::Full, w: (nw..nw + pu).collect(), z: (nz..nz + py).collect() });
    b
}

/// Scale the uncertainty columns by α and the output rows by 1/γ.
pub(crate) fn perf_scaled(m: &CMat, u: &Unc, alpha: f64, gamma: f64) -> CMat {
    let (nw, nz) = u.nwz();
    let r: Vec<f64> = (0..m.rows()).map(|i| if i < nz { 1.0 } else { 1.0 / gamma }).collect();
    let c: Vec<f64> = (0..m.cols()).map(|j| if j < nw { 1.0 / alpha } else { 1.0 }).collect();
    m.scaled(&r, &c)
}

fn peak_gain(g: &Lti) -> Result<f64> {
    Ok(super::robust::hinfnorm(g)?.0)
}

/// Worst-case peak gain over the modeled uncertainty: lower bound from explicit
/// perturbations, upper bound from μ with a performance block, on a frequency grid.
pub fn wcgain(g: &Lti, rnd: &mut Rand) -> Result<Margin> {
    let u = unc_of(g)?;
    if u.data.is_some() {
        return super::ufrd::wcgain(g, rnd);
    }
    let ts = g.ts;
    let stab = robstab(g, rnd)?;
    let blocks = blocks_of(u);
    let pblocks = with_perf(&blocks, u);
    if stab.upper <= 1.0 {
        return Ok(Margin { lower: f64::INFINITY, upper: f64::INFINITY, freq: stab.freq, worst: stab.worst });
    }
    let (wv, lower) = worst_instance(g, rnd)?;
    let best: (f64, Option<Vec<Val>>) = (lower, Some(wv));
    // upper bound: per frequency, the smallest γ with μ < 1. First with the cheap complex
    // bound everywhere, then with the mixed bound where that could still matter.
    let full = u.plant(ts)?;
    let mut w = grid(&full)?;
    w.push(0.0);
    let ms: Vec<CMat> = w.iter().map(|&wi| full_at(u, ts, wi)).collect::<Result<_>>()?;
    let gamma_at = |m: &CMat, mixed: bool, floor: f64, cap: Option<f64>| -> Result<Option<f64>> {
        let ok = |gam: f64| -> Result<bool> {
            let mm = perf_scaled(m, u, 1.0, gam);
            if mixed { mixed_below_one(&mm, &pblocks, None) } else { Ok(mu_upper(&mm, &pblocks, None)?.0 < 1.0) }
        };
        let floor = floor.max(1e-12);
        if ok(floor)? {
            return Ok(None); // does not raise the bound
        }
        let (mut lo, mut hi) = (floor, cap.unwrap_or(floor * 2.0));
        let mut tries = 0;
        while !ok(hi)? {
            lo = hi;
            hi *= 2.0;
            tries += 1;
            if tries > 40 {
                return Ok(Some(f64::INFINITY));
            }
        }
        for _ in 0..14 {
            let mid = 0.5 * (lo + hi);
            if ok(mid)? { hi = mid } else { lo = mid }
        }
        Ok(Some(hi))
    };
    let mut cbound: Vec<(f64, usize)> = Vec::new();
    for (i, m) in ms.iter().enumerate() {
        let g = gamma_at(m, false, lower * 1.001, None)?.unwrap_or(lower);
        cbound.push((g, i));
    }
    cbound.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut upper = lower;
    // until the μ bound rises above it, the peak is where the worst instance peaks
    let mut wpk = match &best.1 {
        Some(v) => uncertain::instance(u, ts, v, 1.0).and_then(|g| super::robust::hinfnorm(&g)).map(|r| r.1).unwrap_or(stab.freq),
        None => stab.freq,
    };
    let mixed = blocks.iter().any(|b| b.kind == BlockKind::Real);
    for (gc, i) in cbound {
        if gc <= upper {
            break;
        }
        let g = if mixed { gamma_at(&ms[i], true, upper * 1.001, Some(gc * 1.0001))?.unwrap_or(upper) } else { gc };
        if !g.is_finite() {
            return Ok(Margin { lower, upper: f64::INFINITY, freq: w[i], worst: best.1.map(|v| (v, 1.0)) });
        }
        if g > upper {
            upper = g;
            wpk = w[i];
        }
    }
    Ok(Margin { lower, upper: upper.max(lower), freq: wpk, worst: best.1.map(|v| (v, 1.0)) })
}

/// Robust gain margin for the bound γ: the uncertainty can grow by `lower` with the peak
/// gain staying below γ; a perturbation of size `upper` reaches γ (or destabilizes).
pub fn robgain(g: &Lti, gamma: f64, rnd: &mut Rand) -> Result<Margin> {
    let u = unc_of(g)?;
    if u.data.is_some() {
        return super::ufrd::robgain(g, gamma, rnd);
    }
    let ts = g.ts;
    if gamma.is_nan() || gamma <= 0.0 {
        return Err(Error::msg("the gain bound must be positive"));
    }
    let nominal = u.nominal(ts)?;
    if peak_gain(&nominal)? >= gamma {
        return Ok(Margin { lower: 0.0, upper: 0.0, freq: f64::NAN, worst: Some((vec![Val::Real(0.0); u.atoms.len()], 0.0)) });
    }
    let stab = robstab(g, rnd)?;
    let blocks = blocks_of(u);
    let pblocks = with_perf(&blocks, u);
    let full = u.plant(ts)?;
    let mut lower = stab.lower;
    let mut wpk = f64::NAN;
    let mixed = blocks.iter().any(|b| b.kind == BlockKind::Real);
    let alpha_at = |m: &CMat, use_mixed: bool, cap: f64| -> Result<Option<f64>> {
        let ok = |a: f64| -> Result<bool> {
            let mm = perf_scaled(m, u, a, gamma);
            if use_mixed { mixed_below_one(&mm, &pblocks, None) } else { Ok(mu_upper(&mm, &pblocks, None)?.0 < 1.0) }
        };
        if !cap.is_finite() || ok(cap)? {
            return Ok(None);
        }
        let (mut lo, mut hi) = (0.0, cap);
        for _ in 0..14 {
            let mid = 0.5 * (lo + hi);
            if ok(mid)? { lo = mid } else { hi = mid }
        }
        Ok(Some(lo))
    };
    let mut w = grid(&full)?;
    w.push(0.0);
    let ms: Vec<CMat> = w.iter().map(|&wi| full_at(u, ts, wi)).collect::<Result<_>>()?;
    let cap0 = if lower.is_finite() { lower } else { 1e4 };
    let mut cb: Vec<(f64, usize)> = Vec::new();
    for (i, m) in ms.iter().enumerate() {
        cb.push((alpha_at(m, false, cap0)?.unwrap_or(cap0), i));
    }
    cb.sort_by(|a, b| a.0.total_cmp(&b.0));
    lower = lower.min(cap0);
    for (ac, i) in cb {
        if ac >= lower {
            break;
        }
        let a = if mixed { alpha_at(&ms[i], true, lower)?.unwrap_or(lower) } else { ac };
        if a < lower {
            lower = a;
            wpk = w[i];
        }
    }
    // perturbations that reach γ
    let tmax = if stab.upper.is_finite() { stab.upper } else { (4.0 * lower).clamp(2.0, 1e4) };
    let mut best: Option<(Vec<Val>, f64)> = stab.worst.clone().filter(|w| w.1 <= tmax);
    for v in candidates(u, ts, None, rnd, 30)? {
        let lim = best.as_ref().map_or(tmax, |b| b.1);
        let mut ok = |t: f64| -> Result<bool> {
            let gi = uncertain::instance(u, ts, &v, t)?;
            Ok(analysis::is_stable(&gi)? && peak_gain(&gi)? < gamma)
        };
        if let Some(t) = first_failure(&mut ok, lim)? {
            if best.as_ref().is_none_or(|b| t < b.1) {
                best = Some((v, t));
            }
        }
    }
    let upper = best.as_ref().map_or(f64::INFINITY, |b| b.1);
    Ok(Margin { lower: lower.min(upper), upper, freq: if wpk.is_nan() { stab.freq } else { wpk }, worst: best })
}

/// The perturbation with the largest peak gain among the candidates (aligned with μ at the
/// nominal peak, real vertices and random draws), and that gain.
pub fn worst_instance(g: &Lti, rnd: &mut Rand) -> Result<(Vec<Val>, f64)> {
    let u = unc_of(g)?;
    if u.data.is_some() {
        return super::ufrd::worst_instance(g, rnd);
    }
    let ts = g.ts;
    let pblocks = with_perf(&blocks_of(u), u);
    let (nom_peak, wn) = super::robust::hinfnorm(&u.nominal(ts)?)?;
    let mut best: (f64, Vec<Val>) = (nom_peak, vec![Val::Real(0.0); u.atoms.len()]);
    let mut crit = None;
    if wn.is_finite() && nom_peak.is_finite() {
        let m = full_at(u, ts, wn)?;
        let mm = perf_scaled(&m, u, 1.0, nom_peak.max(1e-12));
        let (_, x) = mu_upper(&mm, &pblocks, None)?;
        let (_, d) = mu_lower(&mm, &pblocks, &x, rnd)?;
        let (nw, nz) = u.nwz();
        crit = Some((CMat { re: la::part(&d.re, 0, nw, 0, nz), im: la::part(&d.im, 0, nw, 0, nz) }, wn));
    }
    for v in candidates(u, ts, crit, rnd, 30)? {
        // only the actual range of each real parameter counts here
        let v: Vec<Val> = v
            .into_iter()
            .zip(&u.atoms)
            .map(|(x, at)| match x {
                Val::Real(d) => {
                    let (lo, hi) = at.delta_range();
                    Val::Real(d.clamp(lo, hi))
                }
                other => other,
            })
            .collect();
        let gi = peak_gain(&uncertain::instance(u, ts, &v, 1.0)?)?;
        if gi > best.0 {
            best = (gi, v);
        }
    }
    Ok((best.1, best.0))
}
