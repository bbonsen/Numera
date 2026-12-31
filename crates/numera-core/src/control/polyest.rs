//! Polynomial models by prediction-error minimisation: output-error models (`oe`),
//! y = B/F u + e, and ARMAX models (`armax`), A y = B u + C e.
//!
//! Each output is fitted on its own (MIMO models have diagonal A and C). The search starts
//! from least squares (ARX, then Hannan–Rissanen for ARMAX) and minimises the sum of squared
//! one-step prediction errors by Levenberg–Marquardt, keeping F and C stable.

use super::ident::{fit_percent, sim_mimo};
use super::lti::Lti;
use super::poly;
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use std::rc::Rc;

/// The orders of one output's model A y = Σ_j B_j/F_j u_j[k − nk_j] + C e.
#[derive(Clone, Debug)]
pub struct Orders {
    pub na: usize,
    pub nb: Vec<usize>,
    pub nc: usize,
    /// noise denominator order (Box–Jenkins); 0 otherwise
    pub nd: usize,
    pub nf: Vec<usize>,
    pub nk: Vec<usize>,
}

/// The coefficients after the leading 1 of A, F_j and C; B_j from lag nk_j on.
#[derive(Clone, Debug)]
pub struct Polys {
    pub a: Vec<f64>,
    pub b: Vec<Vec<f64>>,
    pub c: Vec<f64>,
    pub d: Vec<f64>,
    pub f: Vec<Vec<f64>>,
}

impl Orders {
    fn count(&self) -> usize {
        self.na + self.nc + self.nd + self.nb.iter().sum::<usize>() + self.nf.iter().sum::<usize>()
    }
    fn unpack(&self, th: &[f64]) -> Polys {
        let mut at = 0;
        let mut take = |n: usize| {
            let v = th[at..at + n].to_vec();
            at += n;
            v
        };
        let a = take(self.na);
        let b = self.nb.iter().map(|&n| take(n)).collect();
        let f = self.nf.iter().map(|&n| take(n)).collect();
        let c = take(self.nc);
        let d = take(self.nd);
        Polys { a, b, c, d, f }
    }
    fn pack(p: &Polys) -> Vec<f64> {
        p.a.iter().chain(p.b.iter().flatten()).chain(p.f.iter().flatten()).chain(&p.c).chain(&p.d).copied().collect()
    }
}

/// w = (B/F) u with u delayed by nk: w[k] = Σ_l b_l u[k − nk − l] − Σ_l f_l w[k − l].
fn filter_bf(b: &[f64], f: &[f64], nk: usize, u: &[f64]) -> Vec<f64> {
    let mut w = vec![0.0; u.len()];
    for k in 0..u.len() {
        let mut s = 0.0;
        for (l, bl) in b.iter().enumerate() {
            if k >= nk + l {
                s += bl * u[k - nk - l];
            }
        }
        for (l, fl) in f.iter().enumerate() {
            if k > l {
                s -= fl * w[k - 1 - l];
            }
        }
        w[k] = s;
    }
    w
}

/// The one-step prediction errors e = (D / C) (A y − Σ B_j/F_j u_j), from rest.
fn errors(o: &Orders, p: &Polys, y: &[f64], u: &[Vec<f64>]) -> Vec<f64> {
    let n = y.len();
    let mut v: Vec<f64> = (0..n).map(|k| y[k] + p.a.iter().enumerate().filter(|(l, _)| k > *l).map(|(l, a)| a * y[k - 1 - l]).sum::<f64>()).collect();
    for (j, uj) in u.iter().enumerate() {
        for (vk, w) in v.iter_mut().zip(filter_bf(&p.b[j], &p.f[j], o.nk[j], uj)) {
            *vk -= w;
        }
    }
    filter_bf(&monic(&p.d), &p.c, 0, &v)
}

/// Whether 1 + p1 z⁻¹ + … has all its roots inside the unit circle.
fn stable(p: &[f64]) -> bool {
    if p.is_empty() {
        return true;
    }
    let full: Vec<f64> = std::iter::once(1.0).chain(p.iter().copied()).collect();
    poly::roots(&full).is_ok_and(|r| r.iter().all(|&(re, im)| re.hypot(im) < 1.0 - 1e-9))
}

/// The same polynomial with its roots outside the unit circle moved to 1/r̄ (inside),
/// and roots on the circle pulled in slightly.
fn reflect(p: &[f64]) -> Vec<f64> {
    if stable(p) {
        return p.to_vec();
    }
    let full: Vec<f64> = std::iter::once(1.0).chain(p.iter().copied()).collect();
    let Ok(r) = poly::roots(&full) else { return vec![0.0; p.len()] };
    let moved: Vec<(f64, f64)> = r
        .into_iter()
        .map(|(re, im)| {
            let m = re.hypot(im);
            if m >= 1.0 {
                let s = if m > 1.0 + 1e-6 { 1.0 / (m * m) } else { 0.98 / m };
                (re * s, im * s)
            } else {
                (re, im)
            }
        })
        .collect();
    let q = poly::from_roots(&moved);
    if q.len() == p.len() + 1 { q[1..].to_vec() } else { vec![0.0; p.len()] }
}

/// Least squares y[k] ≈ Σ_terms Σ_{l < count} θ s[k − lag0 − l], over the samples where every
/// lag exists. Returns θ per term.
fn regress(y: &[f64], terms: &[(&[f64], usize, usize)]) -> Result<Vec<Vec<f64>>> {
    let start = terms.iter().map(|&(_, lag0, count)| if count == 0 { 0 } else { lag0 + count - 1 }).max().unwrap_or(0);
    let ncol: usize = terms.iter().map(|t| t.2).sum();
    if y.len() < start + ncol + 2 {
        return Err(Error::msg(format!("too few samples ({}) for {ncol} parameters", y.len())).hint("record a longer experiment or lower the orders"));
    }
    let rows = y.len() - start;
    let mut phi = Matrix::zeros(rows, ncol);
    let mut rhs = Matrix::zeros(rows, 1);
    for (r, k) in (start..y.len()).enumerate() {
        let mut c = 0;
        for &(s, lag0, count) in terms {
            for l in 0..count {
                phi.set(r, c, s[k - lag0 - l]);
                c += 1;
            }
        }
        rhs.set(r, 0, y[k]);
    }
    let th = phi.solve(&rhs).map_err(|_| Error::msg("the data do not excite the model (the regression is singular)").hint("use a richer input signal or lower orders"))?.data;
    let mut at = 0;
    Ok(terms
        .iter()
        .map(|t| {
            let v = th[at..at + t.2].to_vec();
            at += t.2;
            v
        })
        .collect())
}

/// Levenberg–Marquardt on the prediction errors, from θ₀, keeping F and C stable.
fn minimise(o: &Orders, th0: Vec<f64>, y: &[f64], u: &[Vec<f64>]) -> Vec<f64> {
    let cost = |th: &[f64]| -> Option<(f64, Vec<f64>)> {
        let p = o.unpack(th);
        if !stable(&p.c) || !stable(&p.d) || !p.f.iter().all(|f| stable(f)) {
            return None;
        }
        let e = errors(o, &p, y, u);
        let c: f64 = e.iter().map(|v| v * v).sum();
        c.is_finite().then_some((c, e))
    };
    let npar = th0.len();
    let Some((mut c0, _)) = cost(&th0) else { return th0 };
    let mut th = th0;
    let mut lambda = 1e-3;
    for _ in 0..300 {
        let Some((_, r)) = cost(&th) else { break };
        let mut jac = Matrix::zeros(y.len(), npar);
        for i in 0..npar {
            let h = 1e-7 * th[i].abs().max(1e-2);
            let mut tp = th.clone();
            tp[i] += h;
            let rp = match cost(&tp) {
                Some((_, rp)) => rp,
                None => {
                    tp[i] = th[i] - h;
                    match cost(&tp) {
                        Some((_, rm)) => r.iter().zip(&rm).map(|(a, b)| 2.0 * a - b).collect(),
                        None => continue,
                    }
                }
            };
            for k in 0..y.len() {
                jac.set(k, i, (r[k] - rp[k]) / h);
            }
        }
        let jt = jac.transpose();
        let Ok(jtj) = jt.matmul(&jac) else { break };
        let Ok(jtr) = jt.matmul(&Matrix::col_vec(r.clone())) else { break };
        let mut improved = false;
        for _ in 0..14 {
            let mut m = jtj.clone();
            for i in 0..npar {
                m.set(i, i, jtj.get(i, i) * (1.0 + lambda) + 1e-14);
            }
            let Ok(step) = m.solve(&jtr) else {
                lambda *= 10.0;
                continue;
            };
            let tn: Vec<f64> = th.iter().zip(&step.data).map(|(a, b)| a + b).collect();
            match cost(&tn) {
                Some((c, _)) if c < c0 => {
                    let rel = (c0 - c) / c0.max(1e-300);
                    th = tn;
                    c0 = c;
                    lambda = (lambda / 3.0).max(1e-12);
                    improved = rel > 1e-13;
                    break;
                }
                _ => lambda *= 4.0,
            }
        }
        if !improved || c0 < 1e-28 {
            break;
        }
    }
    th
}

fn neg(v: &[f64]) -> Vec<f64> {
    v.iter().map(|x| -x).collect()
}

fn check(y: &[f64], u: &[Vec<f64>], o: &Orders) -> Result<()> {
    if y.iter().chain(u.iter().flatten()).any(|v| !v.is_finite()) {
        return Err(Error::msg("the data contain NaN or Inf values"));
    }
    let np = o.count();
    if y.len() < 2 * np + 4 {
        return Err(Error::msg(format!("too few samples ({}) to estimate {np} parameters", y.len())).hint("record a longer experiment"));
    }
    if !u.is_empty() && o.nb.iter().all(|&b| b == 0) {
        return Err(Error::msg("the model needs an input term: nb must be at least 1 for some input"));
    }
    Ok(())
}

/// One output of an output-error model y = Σ_j B_j/F_j u_j[k − nk_j] + e.
pub fn oe_miso(y: &[f64], u: &[Vec<f64>], nb: &[usize], nf: &[usize], nk: &[usize]) -> Result<Polys> {
    let o = Orders { na: 0, nb: nb.to_vec(), nc: 0, nd: 0, nf: nf.to_vec(), nk: nk.to_vec() };
    check(y, u, &o)?;
    // start: an ARX model with A of the largest order, A as every F_j (stabilised), then the
    // numerators by least squares for those F_j
    let nmax = nf.iter().copied().max().unwrap_or(0);
    let ny = neg(y);
    let mut terms: Vec<(&[f64], usize, usize)> = vec![(&ny, 1, nmax)];
    for (j, uj) in u.iter().enumerate() {
        terms.push((uj, nk[j], nb[j]));
    }
    let th = regress(y, &terms)?;
    let f: Vec<Vec<f64>> = nf.iter().map(|&n| reflect(&(0..n).map(|l| th[0].get(l).copied().unwrap_or(0.0)).collect::<Vec<_>>())).collect();
    let b = numerators(y, u, &f, nb, nk).unwrap_or_else(|_| th[1..].to_vec());
    let mut best = Orders::pack(&Polys { a: vec![], b, c: vec![], d: vec![], f });
    best = minimise(&o, best, y, u);
    // a second start from F = 1 guards against a poor ARX start (strong noise)
    if nmax > 0 {
        let f1: Vec<Vec<f64>> = nf.iter().map(|&n| vec![0.0; n]).collect();
        if let Ok(b1) = numerators(y, u, &f1, nb, nk) {
            let alt = minimise(&o, Orders::pack(&Polys { a: vec![], b: b1, c: vec![], d: vec![], f: f1 }), y, u);
            let sse = |th: &[f64]| errors(&o, &o.unpack(th), y, u).iter().map(|v| v * v).sum::<f64>();
            if stable_all(&o, &alt) && sse(&alt) < sse(&best) * (1.0 - 1e-9) {
                best = alt;
            }
        }
    }
    Ok(o.unpack(&best))
}

fn stable_all(o: &Orders, th: &[f64]) -> bool {
    let p = o.unpack(th);
    stable(&p.c) && stable(&p.d) && p.f.iter().all(|f| stable(f))
}

/// The numerators B_j that best fit y for fixed F_j (a linear least-squares problem).
fn numerators(y: &[f64], u: &[Vec<f64>], f: &[Vec<f64>], nb: &[usize], nk: &[usize]) -> Result<Vec<Vec<f64>>> {
    let ncol: usize = nb.iter().sum();
    let mut phi = Matrix::zeros(y.len(), ncol);
    let mut c = 0;
    for (j, uj) in u.iter().enumerate() {
        let w = filter_bf(&[1.0], &f[j], nk[j], uj);
        for l in 0..nb[j] {
            for k in l..y.len() {
                phi.set(k, c, w[k - l]);
            }
            c += 1;
        }
    }
    let th = phi.solve(&Matrix::col_vec(y.to_vec()))?.data;
    let mut at = 0;
    Ok(nb
        .iter()
        .map(|&n| {
            let v = th[at..at + n].to_vec();
            at += n;
            v
        })
        .collect())
}

/// One output of an ARMAX model A y = Σ_j B_j u_j[k − nk_j] + C e.
pub fn armax_miso(y: &[f64], u: &[Vec<f64>], na: usize, nb: &[usize], nc: usize, nk: &[usize]) -> Result<Polys> {
    let o = Orders { na, nb: nb.to_vec(), nc, nd: 0, nf: vec![0; u.len()], nk: nk.to_vec() };
    check(y, u, &o)?;
    let ny = neg(y);
    // Hannan–Rissanen: a long ARX model gives estimates of e, then A, B and C by least squares
    let nbmax = nb.iter().copied().max().unwrap_or(0);
    let nh = (3 * (na + nbmax + nc)).clamp(4, 40).min(y.len() / (4 * (1 + u.len()))).max(1);
    let mut terms: Vec<(&[f64], usize, usize)> = vec![(&ny, 1, nh)];
    for (j, uj) in u.iter().enumerate() {
        terms.push((uj, nk[j], nh.max(nb[j])));
    }
    let start = if nc > 0 {
        let th = regress(y, &terms)?;
        let oh = Orders { na: nh, nb: terms[1..].iter().map(|t| t.2).collect(), nc: 0, nd: 0, nf: vec![0; u.len()], nk: nk.to_vec() };
        let e = errors(&oh, &Polys { a: th[0].clone(), b: th[1..].to_vec(), c: vec![], d: vec![], f: vec![vec![]; u.len()] }, y, u);
        let mut t2: Vec<(&[f64], usize, usize)> = vec![(&ny, 1, na)];
        for (j, uj) in u.iter().enumerate() {
            t2.push((uj, nk[j], nb[j]));
        }
        t2.push((&e, 1, nc));
        let th = regress(y, &t2)?;
        Polys { a: th[0].clone(), b: th[1..=u.len()].to_vec(), c: reflect(&th[u.len() + 1]), d: vec![], f: vec![vec![]; u.len()] }
    } else {
        let mut t2: Vec<(&[f64], usize, usize)> = vec![(&ny, 1, na)];
        for (j, uj) in u.iter().enumerate() {
            t2.push((uj, nk[j], nb[j]));
        }
        let th = regress(y, &t2)?;
        Polys { a: th[0].clone(), b: th[1..].to_vec(), c: vec![], d: vec![], f: vec![vec![]; u.len()] }
    };
    let th = minimise(&o, Orders::pack(&start), y, u);
    Ok(o.unpack(&th))
}

/// One output of a Box–Jenkins model y = Σ_j B_j/F_j u_j[k − nk_j] + C/D e. Start: an
/// output-error fit for B and F, an ARMA(nd, nc) fit of its residuals for D and C; then the
/// prediction errors (D/C)(y − Σ B/F u) are minimised together.
pub fn bj_miso(y: &[f64], u: &[Vec<f64>], nb: &[usize], nc: usize, nd: usize, nf: &[usize], nk: &[usize]) -> Result<Polys> {
    let o = Orders { na: 0, nb: nb.to_vec(), nc, nd, nf: nf.to_vec(), nk: nk.to_vec() };
    check(y, u, &o)?;
    let g = oe_miso(y, u, nb, nf, nk)?;
    let oe_orders = Orders { na: 0, nb: nb.to_vec(), nc: 0, nd: 0, nf: nf.to_vec(), nk: nk.to_vec() };
    let v = errors(&oe_orders, &g, y, u);
    let (dpol, cpol) = if nc + nd > 0 {
        let h = armax_miso(&v, &[], nd, &[], nc, &[])?;
        (reflect(&h.a), h.c)
    } else {
        (vec![], vec![])
    };
    let start = Polys { a: vec![], b: g.b, c: cpol, d: dpol, f: g.f };
    let th = minimise(&o, Orders::pack(&start), y, u);
    Ok(o.unpack(&th))
}

/// AR model A(q) y = e of order n for a time series: "fb" forward-backward least squares (the
/// default, as MATLAB), "ls" forward least squares, "yw" Yule–Walker (biased autocorrelation)
/// or "burg". Returns a₁ … aₙ.
pub fn ar_fit(y: &[f64], n: usize, method: &str) -> Result<Vec<f64>> {
    let len = y.len();
    if n == 0 {
        return Err(Error::msg("the AR order must be at least 1"));
    }
    if y.iter().any(|v| !v.is_finite()) {
        return Err(Error::msg("the data contain NaN or Inf values"));
    }
    if len < 2 * n + 4 {
        return Err(Error::msg(format!("too few samples ({len}) for an AR model of order {n}")).hint("record a longer series or lower the order"));
    }
    match method {
        "ls" | "fb" => {
            let back = method == "fb";
            let rows = (len - n) * if back { 2 } else { 1 };
            let mut phi = Matrix::zeros(rows, n);
            let mut rhs = Matrix::zeros(rows, 1);
            for (r, k) in (n..len).enumerate() {
                for l in 1..=n {
                    phi.set(r, l - 1, -y[k - l]);
                }
                rhs.set(r, 0, y[k]);
            }
            if back {
                // the same model run backwards: y[k] + Σ a_l y[k + l] = e
                for (r, k) in (0..len - n).enumerate() {
                    for l in 1..=n {
                        phi.set(len - n + r, l - 1, -y[k + l]);
                    }
                    rhs.set(len - n + r, 0, y[k]);
                }
            }
            Ok(phi.solve(&rhs).map_err(|_| Error::msg("ar: the series does not determine the model (the regression is singular)"))?.data.into_vec())
        }
        "yw" => {
            let r: Vec<f64> = (0..=n).map(|l| (l..len).map(|k| y[k] * y[k - l]).sum::<f64>() / len as f64).collect();
            levinson(&r, n)
        }
        "burg" => {
            let mut a: Vec<f64> = Vec::new();
            let mut f = y.to_vec();
            let mut b = y.to_vec();
            for m in 0..n {
                // f[k] (k ≥ m+1) and b[k − 1]
                let (mut num, mut den) = (0.0, 0.0);
                for k in m + 1..len {
                    num += f[k] * b[k - 1];
                    den += f[k] * f[k] + b[k - 1] * b[k - 1];
                }
                let kr = if den > 0.0 { -2.0 * num / den } else { 0.0 };
                let mut na = a.clone();
                na.push(kr);
                for i in 0..m {
                    na[i] = a[i] + kr * a[m - 1 - i];
                }
                a = na;
                for k in (m + 1..len).rev() {
                    let (fk, bk) = (f[k], b[k - 1]);
                    f[k] = fk + kr * bk;
                    b[k] = bk + kr * fk;
                }
            }
            Ok(a)
        }
        other => Err(Error::msg(format!("ar: unknown method \"{other}\"")).hint("\"fb\" (default), \"ls\", \"yw\" or \"burg\"")),
    }
}

/// a₁ … aₙ of the AR model from autocorrelations r₀ … rₙ (Levinson–Durbin).
fn levinson(r: &[f64], n: usize) -> Result<Vec<f64>> {
    if r[0] <= 0.0 {
        return Err(Error::msg("ar: the series is zero"));
    }
    let mut a: Vec<f64> = Vec::new();
    let mut e = r[0];
    for m in 0..n {
        let acc: f64 = r[m + 1] + (0..m).map(|i| a[i] * r[m - i]).sum::<f64>();
        let k = -acc / e;
        let mut na = a.clone();
        na.push(k);
        for i in 0..m {
            na[i] = a[i] + k * a[m - 1 - i];
        }
        a = na;
        e *= 1.0 - k * k;
    }
    Ok(a)
}

/// num/den in powers of q⁻¹ (lag 0 first) as a transfer function in positive powers of z.
fn zq(num: &[f64], den: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let m = num.len().max(den.len());
    let pad = |p: &[f64]| (0..m).map(|i| p.get(i).copied().unwrap_or(0.0)).collect::<Vec<f64>>();
    (pad(num), pad(den))
}

fn monic(p: &[f64]) -> Vec<f64> {
    std::iter::once(1.0).chain(p.iter().copied()).collect()
}

/// The model of one polynomial fit per output: G_ij = B_ij/(A_i F_ij) and, when an output has
/// A or C, the noise model H = diag(C_i/A_i). Returns it with the simulation fit of each output.
pub fn assemble(fits: &[(Orders, Polys)], y: &[Vec<f64>], u: &[Vec<f64>], ts: f64) -> Result<(Lti, Vec<f64>)> {
    let (ny, nu) = (fits.len(), u.len());
    let (mut nums, mut dens) = (vec![Vec::new(); ny * nu], vec![Vec::new(); ny * nu]);
    for (i, (o, p)) in fits.iter().enumerate() {
        for j in 0..nu {
            let (n, d) = if o.nb[j] == 0 {
                (vec![0.0], vec![1.0])
            } else {
                let num: Vec<f64> = std::iter::repeat_n(0.0, o.nk[j]).chain(p.b[j].iter().copied()).collect();
                zq(&num, &poly::mul(&monic(&p.a), &monic(&p.f[j])))
            };
            nums[j * ny + i] = n;
            dens[j * ny + i] = d;
        }
    }
    let mut g = if nu == 0 { Lti::gain_matrix(&Matrix::zeros(ny, 0), ts) } else { Lti::tf_matrix(ny, nu, nums, dens, ts)? };
    if nu == 0 || fits.iter().any(|(o, _)| o.na > 0 || o.nc > 0 || o.nd > 0) {
        let (mut hn, mut hd) = (Vec::new(), Vec::new());
        for j in 0..ny {
            for (i, (_, p)) in fits.iter().enumerate() {
                let (n, d) = if i == j { zq(&monic(&p.c), &poly::mul(&monic(&p.a), &monic(&p.d))) } else { (vec![0.0], vec![1.0]) };
                hn.push(n);
                hd.push(d);
            }
        }
        g.noise = Some(Rc::new(Lti::tf_matrix(ny, ny, hn, hd, ts)?));
    }
    // the simulation fit (for a time series, the fit of the one-step prediction)
    let fit = if nu == 0 {
        let (yh, _) = super::idpredict::response(&g, y, u, ts, Some(1), &super::idpredict::Init::Zero)?;
        (0..ny).map(|i| fit_percent(&y[i], &yh[i])).collect()
    } else {
        let yh = sim_mimo(&g, u, ts)?;
        (0..ny).map(|i| fit_percent(&y[i], &yh[i])).collect()
    };
    Ok((g, fit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prbs(n: usize, seed: u64) -> Vec<f64> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if (s >> 33) & 1 == 1 { 1.0 } else { -1.0 }
            })
            .collect()
    }

    #[test]
    fn oe_and_armax_recover_exact_models() {
        let u = prbs(400, 7);
        // y = 0.5 q⁻¹ / (1 − 0.7 q⁻¹) u
        let y = filter_bf(&[0.5], &[-0.7], 1, &u);
        let p = oe_miso(&y, std::slice::from_ref(&u), &[1], &[1], &[1]).unwrap();
        assert!((p.b[0][0] - 0.5).abs() < 1e-8 && (p.f[0][0] + 0.7).abs() < 1e-8, "{p:?}");
        // (1 − 0.6 q⁻¹) y = q⁻¹ u + (1 + 0.4 q⁻¹) e
        let e: Vec<f64> = prbs(400, 99).iter().map(|v| 0.3 * v).collect();
        let ce = filter_bf(&[1.0, 0.4], &[], 0, &e);
        let bu = filter_bf(&[1.0], &[], 1, &u);
        let v: Vec<f64> = ce.iter().zip(&bu).map(|(a, b)| a + b).collect();
        let y = filter_bf(&[1.0], &[-0.6], 0, &v);
        let p = armax_miso(&y, &[u], 1, &[1], 1, &[1]).unwrap();
        assert!((p.a[0] + 0.6).abs() < 0.05 && (p.b[0][0] - 1.0).abs() < 0.05 && (p.c[0] - 0.4).abs() < 0.1, "{p:?}");
    }
}
