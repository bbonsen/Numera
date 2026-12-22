//! Symmetric (generalized) eigenvalue problems A x = λ B x, A symmetric and B symmetric
//! positive definite, by a Lanczos method in the B inner product with full
//! reorthogonalization, explicit restarts and locking.
//!
//! Each run builds a Krylov space of an operator (A − σB)⁻¹B for eigenvalues nearest σ, or
//! B⁻¹A (A itself when B = I) for the ends of the spectrum), locks the Ritz pairs that
//! converged and restarts from the rest. A repeated eigenvalue shows up once per Krylov
//! space, so when k pairs are locked one more run from a new start vector, deflated
//! against them, checks that no better pair was missed.

use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// y = B x
pub type BMul<'a> = &'a dyn Fn(&[f64]) -> Vec<f64>;

/// What `key` ranks first: the wanted eigenvalues of the operator have the largest key.
pub struct Problem<'a> {
    pub n: usize,
    /// y = op(x)
    pub op: &'a mut dyn FnMut(&[f64]) -> Result<Vec<f64>>,
    /// y = B x (None: B = I)
    pub b: Option<BMul<'a>>,
    /// larger is better, from an eigenvalue θ of the operator
    pub key: &'a dyn Fn(f64) -> f64,
}

pub struct Settings {
    pub tol: f64,
    pub maxit: usize,
    pub p: usize,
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

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The k wanted eigenpairs (θ, x) of the operator, x B-orthonormal; fewer if some did not
/// converge.
pub fn lanczos(pb: &mut Problem, k: usize, s: &Settings) -> Result<Vec<(f64, Vec<f64>)>> {
    let n = pb.n;
    let k = k.min(n);
    let bm = |x: &[f64]| -> Vec<f64> {
        match pb.b {
            Some(b) => b(x),
            None => x.to_vec(),
        }
    };
    let mut locked: Vec<(f64, Vec<f64>, Vec<f64>)> = Vec::new(); // (θ, x, Bx)
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut checking = false;
    let mut scale = 0.0f64;
    // B-orthogonalize w against the locked vectors and a basis (twice)
    let orth = |w: &mut Vec<f64>, basis: &[(Vec<f64>, Vec<f64>)], locked: &[(f64, Vec<f64>, Vec<f64>)]| {
        for _ in 0..2 {
            for (_, x, bx) in locked {
                let c = dot(bx, w);
                w.iter_mut().zip(x).for_each(|(a, b)| *a -= c * b);
            }
            for (x, bx) in basis {
                let c = dot(bx, w);
                w.iter_mut().zip(x).for_each(|(a, b)| *a -= c * b);
            }
        }
    };
    // thick restart: the kept Ritz vectors (with their values and couplings to the next
    // basis vector), then that vector; empty for a fresh random start
    let mut kept: Vec<(f64, f64, Vec<f64>, Vec<f64>)> = Vec::new(); // (θ, s, x, Bx)
    let mut next: Option<(Vec<f64>, Vec<f64>)> = None;
    for _restart in 0..s.maxit.max(1) {
        let room = n - locked.len();
        if room == 0 {
            break;
        }
        let m = s.p.max(2 * k + 10).max(40).min(room);
        let mut basis: Vec<(Vec<f64>, Vec<f64>)> = Vec::new();
        let mut h = vec![vec![0.0; m]; m];
        let l = kept.len();
        if let (Some(nx), true) = (next.take(), l > 0 && l + 1 < m) {
            for (i, (t, sc, x, bx)) in kept.drain(..).enumerate() {
                h[i][i] = t;
                h[l][i] = sc;
                h[i][l] = sc;
                basis.push((x, bx));
            }
            basis.push(nx);
        } else {
            kept.clear();
            let mut v = rand_vec(n, &mut seed);
            orth(&mut v, &[], &locked);
            let bv = bm(&v);
            let nv = dot(&v, &bv).max(0.0).sqrt();
            if nv < 1e-300 {
                continue;
            }
            basis.push((v.iter().map(|x| x / nv).collect(), bv.iter().map(|x| x / nv).collect()));
        }
        let mut beta_last = 0.0;
        let mut used = m;
        let first = basis.len() - 1;
        for j in first..m {
            let mut w = (pb.op)(&basis[j].0)?;
            if w.len() != n {
                return Err(Error::msg(format!("eigs: the operator returned {} values for a vector of {n}", w.len())));
            }
            // projections onto the basis (H = Vᵀ B op V), then full reorthogonalization
            for (i, (_, bx)) in basis.iter().enumerate() {
                h[i][j] = dot(bx, &w);
            }
            orth(&mut w, &basis, &locked);
            let bw = bm(&w);
            let beta = dot(&w, &bw).max(0.0).sqrt();
            beta_last = beta;
            let hn = h.iter().map(|r| r[j].abs()).fold(0.0, f64::max);
            scale = scale.max(hn);
            let invariant = beta <= 1e-13 * scale.max(1e-300);
            if j + 1 == m || invariant {
                used = j + 1;
                next = if invariant { None } else { Some((w.iter().map(|x| x / beta).collect(), bw.iter().map(|x| x / beta).collect())) };
                break;
            }
            h[j + 1][j] = beta;
            basis.push((w.iter().map(|x| x / beta).collect(), bw.iter().map(|x| x / beta).collect()));
        }
        let mdim = used;
        let mut hs = Matrix::zeros(mdim, mdim);
        for i in 0..mdim {
            for j in 0..mdim {
                hs.set(i, j, 0.5 * (h[i][j] + h[j][i]));
            }
        }
        let (y, theta) = hs.eig_symmetric_vectors()?;
        let mut order: Vec<usize> = (0..mdim).collect();
        order.sort_by(|&a, &b| (pb.key)(theta[b]).total_cmp(&(pb.key)(theta[a])));
        let tol = s.tol.max(1e-15) * scale.max(1e-300);
        let want = k.saturating_sub(locked.len());
        let ritz = |i: usize| -> (Vec<f64>, Vec<f64>) {
            let x = (0..n).map(|r| (0..mdim).map(|c| basis[c].0[r] * y.get(c, i)).sum()).collect();
            let bx = (0..n).map(|r| (0..mdim).map(|c| basis[c].1[r] * y.get(c, i)).sum()).collect();
            (x, bx)
        };
        let mut new_locked = 0;
        let mut pending = 0;
        let mut rest: Vec<usize> = Vec::new();
        // Ritz pairs better than the worst locked one are wanted too
        let worst_locked = locked.iter().map(|l| (pb.key)(l.0)).fold(f64::INFINITY, f64::min);
        for (rank, &i) in order.iter().enumerate() {
            let better = locked.len() >= k && (pb.key)(theta[i]) > worst_locked * (1.0 + 1e-9) + 1e-12 * scale;
            let res = (beta_last * y.get(mdim - 1, i)).abs();
            if rank >= want && !better {
                rest.push(i);
                continue;
            }
            if res <= tol || next.is_none() {
                let (x, bx) = ritz(i);
                let nx = dot(&x, &bx).max(1e-300).sqrt();
                locked.push((theta[i], x.iter().map(|v| v / nx).collect(), bx.iter().map(|v| v / nx).collect()));
                new_locked += 1;
            } else {
                pending += 1;
                rest.insert(pending - 1, i);
            }
        }
        if pending == 0 && locked.len() >= k {
            if checking && new_locked == 0 {
                break;
            }
            // check with a new start vector that no better pair was missed
            checking = true;
            next = None;
            continue;
        }
        if next.is_some() {
            // keep the unconverged wanted Ritz vectors and some of the next best ones
            let keep = ((mdim + pending) / 2).max(pending).min(mdim.saturating_sub(2)).min(rest.len());
            for &i in &rest[..keep] {
                let (x, bx) = ritz(i);
                kept.push((theta[i], beta_last * y.get(mdim - 1, i), x, bx));
            }
        }
    }
    locked.sort_by(|a, b| (pb.key)(b.0).total_cmp(&(pb.key)(a.0)));
    locked.truncate(k);
    Ok(locked.into_iter().map(|(t, x, _)| (t, x)).collect())
}

/// Dense A x = λ B x (B symmetric positive definite): eigenvalues ascending and
/// B-orthonormal eigenvectors (columns).
pub fn dense_sym_gen(a: &Matrix, b: Option<&Matrix>) -> Result<(Vec<f64>, Matrix)> {
    let n = a.rows;
    let sym = |m: &Matrix| {
        let mut s = m.clone();
        for i in 0..n {
            for j in 0..n {
                s.set(i, j, 0.5 * (m.get(i, j) + m.get(j, i)));
            }
        }
        s
    };
    let Some(b) = b else {
        let (v, vals) = sym(a).eig_symmetric_vectors()?;
        return Ok((vals, v));
    };
    let r = sym(b).chol().map_err(|_| Error::msg("B must be symmetric positive definite"))?; // B = RᵀR
    let ri = r.inv()?;
    let c = sym(&ri.transpose().matmul(a)?.matmul(&ri)?);
    let (y, vals) = c.eig_symmetric_vectors()?;
    Ok((vals, ri.matmul(&y)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_eigenvalues_are_all_found() {
        // diag(1, 2, 2, 3, 3, 3, 4, …): the smallest 6 by shift-invert at 0
        let n = 60;
        let d: Vec<f64> = (0..n).map(|i| [1.0, 2.0, 2.0, 3.0, 3.0, 3.0][i.min(5)] + if i >= 6 { i as f64 } else { 0.0 }).collect();
        let dd = d.clone();
        let mut op = move |x: &[f64]| -> Result<Vec<f64>> { Ok(x.iter().zip(&dd).map(|(a, b)| a / b).collect()) };
        let key = |t: f64| t.abs();
        let mut pb = Problem { n, op: &mut op, b: None, key: &key };
        let r = lanczos(&mut pb, 6, &Settings { tol: 1e-12, maxit: 50, p: 0 }).unwrap();
        let mut lam: Vec<f64> = r.iter().map(|p| 1.0 / p.0).collect();
        lam.sort_by(f64::total_cmp);
        let want = [1.0, 2.0, 2.0, 3.0, 3.0, 3.0];
        for (a, b) in lam.iter().zip(want) {
            assert!((a - b).abs() < 1e-9, "{lam:?}");
        }
    }
}
