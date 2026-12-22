//! `eigs(A, B, …)` for generalized problems A x = λ B x and `eigs(Afun, n, …)` with a
//! function handle.
//!
//! Symmetric A with symmetric positive definite B (and functions declared symmetric with
//! "IsFunctionSymmetric") use the B-inner-product Lanczos method of [`super::geneig`];
//! everything else uses a restarted Arnoldi method with locking: converged Schur vectors are
//! kept in an orthonormal basis Q and later Krylov spaces are orthogonalized against it, so
//! the remaining eigenvalues are those of the operator on the complement of span(Q). At the
//! end the eigenpairs come from the small matrix Qᵀ·op·Q.
//!
//! The operator is the shift-invert (A − σB)⁻¹B for a numeric σ and "smallestabs" (σ = 0),
//! B⁻¹A otherwise; a function handle supplies A x, or (A − σB)⁻¹ x in shift-invert mode,
//! as in MATLAB.

use super::geneig::{self, Problem, Settings};
use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// Which eigenvalues of the original problem are wanted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    LargestAbs,
    SmallestAbs,
    LargestReal,
    SmallestReal,
    Sigma(f64),
}

impl Want {
    /// The shift of shift-invert mode, if this selection uses it.
    pub fn shift(self) -> Option<f64> {
        match self {
            Want::SmallestAbs => Some(0.0),
            Want::Sigma(s) => Some(s),
            _ => None,
        }
    }
    /// Larger is better, for an eigenvalue θ = (re, im) of the operator.
    fn key(self, re: f64, im: f64) -> f64 {
        match self {
            Want::LargestAbs | Want::SmallestAbs | Want::Sigma(_) => re.hypot(im),
            Want::LargestReal => re,
            Want::SmallestReal => -re,
        }
    }
    /// The eigenvalue of the problem from one of the operator.
    pub fn back(self, re: f64, im: f64) -> (f64, f64) {
        match self.shift() {
            Some(s) => {
                let d = re * re + im * im;
                (s + re / d, -im / d)
            }
            None => (re, im),
        }
    }
}

type Pairs = Vec<((f64, f64), Vec<f64>, Vec<f64>)>;

/// Symmetric operators (in the B inner product): eigenvalues θ of op and B-orthonormal
/// vectors.
pub fn symmetric(op: &mut dyn FnMut(&[f64]) -> Result<Vec<f64>>, b: Option<geneig::BMul>, n: usize, k: usize, want: Want, s: &Settings) -> Result<Pairs> {
    let key = move |t: f64| want.key(t, 0.0);
    let mut pb = Problem { n, op, b, key: &key };
    let got = geneig::lanczos(&mut pb, k, s)?;
    Ok(got.into_iter().map(|(t, x)| ((t, 0.0), x, vec![0.0; n])).collect())
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

fn rand_vec(n: usize, seed: &mut u64) -> Vec<f64> {
    (0..n)
        .map(|_| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            (*seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        })
        .collect()
}

/// Orthogonalize w against the columns of q (twice); returns the coefficients of the first pass.
fn orth(w: &mut [f64], q: &[Vec<f64>]) -> Vec<f64> {
    let mut first = vec![0.0; q.len()];
    for pass in 0..2 {
        for (i, v) in q.iter().enumerate() {
            let c = dot(v, w);
            if pass == 0 {
                first[i] = c;
            } else {
                first[i] += c;
            }
            w.iter_mut().zip(v).for_each(|(a, b)| *a -= c * b);
        }
    }
    first
}

/// General operators: eigenvalues θ of op with (real, imaginary) parts of the vectors.
pub fn general(op: &mut dyn FnMut(&[f64]) -> Result<Vec<f64>>, n: usize, k: usize, want: Want, s: &Settings) -> Result<Pairs> {
    let k = k.min(n);
    let mut q: Vec<Vec<f64>> = Vec::new(); // locked Schur vectors
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut scale = 0.0f64;
    let mut checking = false;
    // eigenvalues locked so far (one per Schur vector; a complex pair takes two)
    let mut locked_vals: Vec<(f64, f64)> = Vec::new();
    // thick restart (Krylov–Schur): an orthonormal basis W of the kept invariant subspace
    // of H, T = Wᵀ H W, the couplings s to the next vector, then that vector
    let mut kept: Option<(Vec<Vec<f64>>, Matrix, Vec<f64>)> = None;
    let mut next: Option<Vec<f64>> = None;
    for _ in 0..s.maxit.max(1) {
        let room = n - q.len();
        if room == 0 {
            break;
        }
        let m = s.p.max(2 * k + 10).max(40).min(room);
        let mut basis: Vec<Vec<f64>> = Vec::new();
        let mut h = vec![vec![0.0; m]; m];
        match (kept.take(), next.take()) {
            (Some((w, t, sc)), Some(nx)) if w.len() + 1 < m => {
                let l = w.len();
                for (i, row) in h.iter_mut().enumerate().take(l) {
                    for (j, hij) in row.iter_mut().enumerate().take(l) {
                        *hij = t.get(i, j);
                    }
                }
                h[l][..l].copy_from_slice(&sc);
                basis = w;
                basis.push(nx);
            }
            _ => {
                let mut v = rand_vec(n, &mut seed);
                orth(&mut v, &q);
                let nv = norm(&v);
                if nv < 1e-300 {
                    continue;
                }
                basis.push(v.iter().map(|x| x / nv).collect());
            }
        }
        let mut used = m;
        let mut beta_last = 0.0;
        let first = basis.len() - 1;
        for j in first..m {
            let mut w = op(&basis[j])?;
            if w.len() != n {
                return Err(Error::msg(format!("eigs: the operator returned {} values for a vector of {n}", w.len())));
            }
            orth(&mut w, &q);
            let c = orth(&mut w, &basis);
            for (i, ci) in c.into_iter().enumerate() {
                h[i][j] = ci;
            }
            let beta = norm(&w);
            beta_last = beta;
            scale = scale.max(h.iter().map(|r| r[j].abs()).fold(0.0, f64::max));
            let invariant = beta <= 1e-13 * scale.max(1e-300);
            if j + 1 == m || invariant {
                used = j + 1;
                next = if invariant { None } else { Some(w.iter().map(|x| x / beta).collect()) };
                break;
            }
            h[j + 1][j] = beta;
            basis.push(w.iter().map(|x| x / beta).collect());
        }
        let mut hm = Matrix::zeros(used, used);
        for (i, row) in h.iter().enumerate().take(used) {
            for (j, &hij) in row.iter().enumerate().take(used) {
                hm.set(i, j, hij);
            }
        }
        let (yr, yi, theta) = hm.eigen_general()?;
        let mut order: Vec<usize> = (0..used).collect();
        order.sort_by(|&a, &b| want.key(theta[b].0, theta[b].1).total_cmp(&want.key(theta[a].0, theta[a].1)));
        let tol = s.tol.max(1e-15) * scale.max(1e-300);
        let worst = locked_vals.iter().map(|&(a, b)| want.key(a, b)).fold(f64::INFINITY, f64::min);
        let want_more = k.saturating_sub(locked_vals.len());
        let conj = |i: usize| order.iter().copied().find(|&j| j != i && (theta[j].0 - theta[i].0).abs() <= 1e-10 * scale && (theta[j].1 + theta[i].1).abs() <= 1e-10 * scale);
        // the wanted Ritz values (a complex pair counts twice) and whether they converged
        let mut wanted: Vec<usize> = Vec::new();
        let mut seen: Vec<usize> = Vec::new();
        let mut count = 0;
        let mut all_conv = true;
        for &i in &order {
            if seen.contains(&i) {
                continue;
            }
            let (re, im) = theta[i];
            let better = locked_vals.len() >= k && want.key(re, im) > worst * (1.0 + 1e-9) + 1e-12 * scale;
            if count >= want_more && !better {
                break;
            }
            let pair = if im != 0.0 { conj(i) } else { None };
            seen.push(i);
            if let Some(j) = pair {
                seen.push(j);
            }
            count += if im != 0.0 { 2 } else { 1 };
            let ylast = yr.get(used - 1, i).hypot(yi.get(used - 1, i));
            if (beta_last * ylast).abs() > tol && next.is_some() {
                all_conv = false;
            }
            wanted.push(i);
        }
        // a real orthonormal basis (in Ritz coordinates) of the span of chosen Ritz vectors
        let span = |idx: &[usize], limit: usize| -> Vec<Vec<f64>> {
            let mut z: Vec<Vec<f64>> = Vec::new();
            for &i in idx {
                let need = if theta[i].1 != 0.0 { 2 } else { 1 };
                if z.len() + need > limit {
                    break;
                }
                let mut cols = vec![(0..used).map(|r| yr.get(r, i)).collect::<Vec<f64>>()];
                if theta[i].1 != 0.0 {
                    cols.push((0..used).map(|r| yi.get(r, i)).collect());
                }
                for mut c in cols {
                    orth(&mut c, &z);
                    let nc = norm(&c);
                    if nc > 1e-8 {
                        z.push(c.iter().map(|x| x / nc).collect());
                    }
                }
            }
            z
        };
        let lift = |z: &[f64]| -> Vec<f64> { (0..n).map(|r| (0..used).map(|c| basis[c][r] * z[c]).sum()).collect() };
        if all_conv {
            // lock the converged invariant subspace
            let before = q.len();
            for z in span(&wanted, used) {
                let mut x = lift(&z);
                orth(&mut x, &q);
                let nx = norm(&x);
                if nx > 1e-8 {
                    q.push(x.iter().map(|v| v / nx).collect());
                }
            }
            for &i in &wanted {
                locked_vals.push(theta[i]);
                if theta[i].1 != 0.0 {
                    locked_vals.push((theta[i].0, -theta[i].1));
                }
            }
            let new_locked = q.len() - before;
            if locked_vals.len() >= k {
                if checking && new_locked == 0 {
                    break;
                }
                checking = true;
            }
            next = None;
            continue;
        }
        // keep the wanted Ritz vectors and some of the next best ones
        let keep = ((used + count) / 2).max(count).min(used.saturating_sub(2));
        let mut chosen: Vec<usize> = Vec::new();
        let mut seen: Vec<usize> = Vec::new();
        for &i in &order {
            if !seen.contains(&i) {
                chosen.push(i);
                seen.push(i);
                if theta[i].1 != 0.0 {
                    if let Some(j) = conj(i) {
                        seen.push(j);
                    }
                }
            }
        }
        let z = span(&chosen, keep);
        let l = z.len();
        let mut t = Matrix::zeros(l, l);
        for (j, zj) in z.iter().enumerate() {
            let hz: Vec<f64> = (0..used).map(|r| (0..used).map(|c| h[r][c] * zj[c]).sum()).collect();
            for (i, zi) in z.iter().enumerate() {
                t.set(i, j, dot(zi, &hz));
            }
        }
        let sc: Vec<f64> = z.iter().map(|zj| beta_last * zj[used - 1]).collect();
        kept = Some((z.iter().map(|zj| lift(zj)).collect(), t, sc));
    }
    // the eigenpairs from T = Qᵀ op Q
    let l = q.len();
    if l == 0 {
        return Ok(vec![]);
    }
    let mut t = Matrix::zeros(l, l);
    for (j, qj) in q.iter().enumerate() {
        let w = op(qj)?;
        for (i, qi) in q.iter().enumerate() {
            t.set(i, j, dot(qi, &w));
        }
    }
    let (zr, zi, vals) = t.eigen_general()?;
    let mut out: Pairs = Vec::with_capacity(l);
    for (j, &(re, im)) in vals.iter().enumerate() {
        let xr: Vec<f64> = (0..n).map(|r| (0..l).map(|c| q[c][r] * zr.get(c, j)).sum()).collect();
        let xi: Vec<f64> = (0..n).map(|r| (0..l).map(|c| q[c][r] * zi.get(c, j)).sum()).collect();
        let nx = (dot(&xr, &xr) + dot(&xi, &xi)).sqrt().max(1e-300);
        out.push(((re, im), xr.iter().map(|x| x / nx).collect(), xi.iter().map(|x| x / nx).collect()));
    }
    out.sort_by(|a, b| want.key(b.0 .0, b.0 .1).total_cmp(&want.key(a.0 .0, a.0 .1)));
    out.truncate(k);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arnoldi_finds_complex_pairs_and_repeated_values() {
        // block diagonal: rotations with eigenvalues 3 ± 2i, 1 ± i, and 5, 5, 0.1·k
        let n = 40;
        let mut a = Matrix::zeros(n, n);
        let blocks = [(3.0, 2.0), (1.0, 1.0)];
        for (b, &(re, im)) in blocks.iter().enumerate() {
            let i = 2 * b;
            a.set(i, i, re);
            a.set(i + 1, i + 1, re);
            a.set(i, i + 1, im);
            a.set(i + 1, i, -im);
        }
        a.set(4, 4, 5.0);
        a.set(5, 5, 5.0);
        for i in 6..n {
            a.set(i, i, 0.1 * (i - 5) as f64 / 10.0);
        }
        let mut op = |x: &[f64]| -> Result<Vec<f64>> { Ok((0..n).map(|r| (0..n).map(|c| a.get(r, c) * x[c]).sum()).collect()) };
        let r = general(&mut op, n, 4, Want::LargestAbs, &Settings { tol: 1e-12, maxit: 100, p: 0 }).unwrap();
        let mut vals: Vec<(f64, f64)> = r.iter().map(|p| p.0).collect();
        vals.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let want = [(3.0, -2.0), (3.0, 2.0), (5.0, 0.0), (5.0, 0.0)];
        for (g, w) in vals.iter().zip(want) {
            assert!((g.0 - w.0).abs() < 1e-9 && (g.1 - w.1).abs() < 1e-9, "{vals:?}");
        }
    }
}
