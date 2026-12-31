//! Internal time delays: systems that cannot be written with delays on their inputs and
//! outputs alone, such as a feedback loop around a dead time.
//!
//! Such a system is stored as a linear fractional transformation (LFT): a delay-free
//! state-space core with extra input/output channels w and z, closed through pure delays,
//!
//! ```text
//!   x' = A x + B1 u + B2 w        y = C1 x + D11 u + D12 w
//!   z  = C2 x + D21 u + D22 w     w_i(t) = z_i(t - tau_i)
//! ```
//!
//! with `b = [B1 B2]`, `c = [C1; C2]`, `d = [D11 D12; D21 D22]`. This is exact: the
//! frequency response is evaluated in closed form and time responses are simulated as a
//! delay-differential equation.

use super::la::{self, mm};
use super::lti::{self, Lti, Model};
use super::poly::C;
use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// An LFT system in pieces. `m`, `p`: external inputs and outputs; `tau.len()` channels.
#[derive(Clone, Debug)]
pub struct Parts {
    pub a: Matrix,
    pub b: Matrix,
    pub c: Matrix,
    pub d: Matrix,
    pub tau: Vec<f64>,
    pub m: usize,
    pub p: usize,
}

impl Parts {
    fn q(&self) -> usize {
        self.tau.len()
    }
}

fn unit(rows: usize, cols: usize, pairs: &[(usize, usize)], k: f64) -> Matrix {
    let mut m = Matrix::zeros(rows, cols);
    for &(r, c) in pairs {
        m.set(r, c, k);
    }
    m
}

/// Any continuous system as an LFT: input and output delays become delay channels.
pub fn parts(g: &Lti) -> Result<Parts> {
    if let Model::Lft { a, b, c, d, tau } = &g.model {
        let (p, m) = g.io();
        return Ok(Parts { a: a.clone(), b: b.clone(), c: c.clone(), d: d.clone(), tau: tau.clone(), m, p });
    }
    if g.has_io_delay() {
        return pair_parts(g);
    }
    let (a, b, c, d) = g.without_delays().ss_data()?;
    let (n, m, p) = (a.rows, b.cols, c.rows);
    let ind: Vec<(usize, f64)> = g.in_delays().into_iter().enumerate().filter(|x| x.1 > 0.0).collect();
    let outd: Vec<(usize, f64)> = g.out_delays().into_iter().enumerate().filter(|x| x.1 > 0.0).collect();
    let (qi, qo) = (ind.len(), outd.len());
    let q = qi + qo;
    // u_core = Su u + Ew w_in;  y = So y_core + Fw w_out
    let su = unit(m, m, &(0..m).filter(|j| !ind.iter().any(|x| x.0 == *j)).map(|j| (j, j)).collect::<Vec<_>>(), 1.0);
    let ew = unit(m, qi, &ind.iter().enumerate().map(|(k, x)| (x.0, k)).collect::<Vec<_>>(), 1.0);
    let so = unit(p, p, &(0..p).filter(|i| !outd.iter().any(|x| x.0 == *i)).map(|i| (i, i)).collect::<Vec<_>>(), 1.0);
    let fw = unit(p, qo, &outd.iter().enumerate().map(|(k, x)| (x.0, k)).collect::<Vec<_>>(), 1.0);
    let tin = ew.transpose(); // z_in = u_j
    let tout = fw.transpose(); // z_out = y_core_i
    let b1 = mm(&b, &su)?;
    let b2 = la::blocks(&[&[&mm(&b, &ew)?, &Matrix::zeros(n, qo)]]);
    let c1 = mm(&so, &c)?;
    let c2 = la::blocks(&[&[&Matrix::zeros(qi, n)], &[&mm(&tout, &c)?]]);
    let d11 = mm(&so, &mm(&d, &su)?)?;
    let d12 = la::blocks(&[&[&mm(&so, &mm(&d, &ew)?)?, &fw]]);
    let d21 = la::blocks(&[&[&tin], &[&mm(&tout, &mm(&d, &su)?)?]]);
    let d22_low = la::blocks(&[&[&mm(&tout, &mm(&d, &ew)?)?, &Matrix::zeros(qo, qo)]]);
    let d22 = la::blocks(&[&[&Matrix::zeros(qi, q)], &[&d22_low]]);
    Ok(Parts {
        a,
        b: la::blocks(&[&[&b1, &b2]]),
        c: la::blocks(&[&[&c1], &[&c2]]),
        d: la::blocks(&[&[&d11, &d12], &[&d21, &d22]]),
        tau: ind.iter().chain(&outd).map(|x| x.1).collect(),
        m,
        p,
    })
}

/// A system whose input-output pairs have their own delays, as an LFT: each pair (i, j) is
/// realized on its own, and a pair with a delay reads its input through a delay channel.
fn pair_parts(g: &Lti) -> Result<Parts> {
    let (p, m) = g.io();
    let total = g.total_delays();
    let core = g.without_delays();
    let mut entries = Vec::new();
    for j in 0..m {
        for i in 0..p {
            let (a, b, c, d) = lti::index(&core, &[i], &[j])?.to_kind(lti::Kind::Ss)?.ss_data()?;
            entries.push((i, j, a, b, c, d.get(0, 0), total[j * p + i]));
        }
    }
    let n: usize = entries.iter().map(|e| e.2.rows).sum();
    let q = entries.iter().filter(|e| e.6 > 0.0).count();
    let (mut a, mut b, mut c, mut d) = (Matrix::zeros(n, n), Matrix::zeros(n, m + q), Matrix::zeros(p + q, n), Matrix::zeros(p + q, m + q));
    let mut tau = Vec::new();
    let mut k = 0;
    for (i, j, ea, eb, ec, ed, t) in entries {
        let nk = ea.rows;
        // the pair's input: u_j itself, or its delayed copy w = u_j(t - τ)
        let col = if t > 0.0 {
            let ch = tau.len();
            tau.push(t);
            d.set(p + ch, j, 1.0); // z_ch = u_j
            m + ch
        } else {
            j
        };
        for r in 0..nk {
            for cc in 0..nk {
                a.set(k + r, k + cc, ea.get(r, cc));
            }
            b.set(k + r, col, eb.get(r, 0));
            c.set(i, k + r, ec.get(0, r));
        }
        d.set(i, col, d.get(i, col) + ed);
        k += nk;
    }
    Ok(Parts { a, b, c, d, tau, m, p })
}

fn build(pt: Parts, ts: f64) -> Result<Lti> {
    if pt.tau.is_empty() {
        return Lti::ss(pt.a, pt.b, pt.c, pt.d, ts);
    }
    Ok(Lti::lft(pt.a, pt.b, pt.c, pt.d, pt.tau, ts))
}

/// Close a state-space system through the static map u = M r + N y and keep out = S y.
pub(crate) fn close(a: &Matrix, b: &Matrix, c: &Matrix, d: &Matrix, m: &Matrix, n: &Matrix, s: &Matrix) -> Result<(Matrix, Matrix, Matrix, Matrix)> {
    let e = la::sub(&la::eye(d.rows), &mm(d, n)?);
    let q = la::inv(&e).map_err(|_| Error::msg("the interconnection has an algebraic loop without delay or dynamics, so it is ill-posed"))?;
    let qc = mm(&q, c)?;
    let qdm = mm(&q, &mm(d, m)?)?;
    let bn = mm(b, n)?;
    Ok((la::add(a, &mm(&bn, &qc)?), la::add(&mm(b, m)?, &mm(&bn, &qdm)?), mm(s, &qc)?, mm(s, &qdm)?))
}

fn block_diag(x: &Matrix, y: &Matrix) -> Matrix {
    la::blocks(&[&[x, &Matrix::zeros(x.rows, y.cols)], &[&Matrix::zeros(y.rows, x.cols), y]])
}

fn put(m: &mut Matrix, r0: usize, c0: usize, k: usize, v: f64) {
    for i in 0..k {
        m.set(r0 + i, c0 + i, v);
    }
}

#[derive(Clone, Copy)]
pub enum Op {
    /// g1 then g2
    Series,
    /// g1 + sign g2
    Parallel(f64),
    /// g1 with g2 in the feedback path, u = r + sign g2(y)
    Feedback(f64),
}

/// Interconnect two continuous systems, keeping every delay exact.
pub fn connect(op: Op, g1: &Lti, g2: &Lti) -> Result<Lti> {
    let (p1s, p2s) = (parts(g1)?, parts(g2)?);
    let (m1, q1, p1) = (p1s.m, p1s.q(), p1s.p);
    let (m2, q2, p2) = (p2s.m, p2s.q(), p2s.p);
    let a = block_diag(&p1s.a, &p2s.a);
    let b = block_diag(&p1s.b, &p2s.b);
    let c = block_diag(&p1s.c, &p2s.c);
    let d = block_diag(&p1s.d, &p2s.d);
    let (ni, no) = (m1 + q1 + m2 + q2, p1 + q1 + p2 + q2);
    let (u1, w1, u2, w2) = (0, m1, m1 + q1, m1 + q1 + m2);
    let (y1, z1, y2, z2) = (0, p1, p1 + q1, p1 + q1 + p2);
    let (mr, pn) = match op {
        Op::Series => (m1, p2),
        _ => (m1, p1),
    };
    let mut mm_ = Matrix::zeros(ni, mr + q1 + q2);
    let mut nn = Matrix::zeros(ni, no);
    let mut ss = Matrix::zeros(pn + q1 + q2, no);
    put(&mut mm_, w1, mr, q1, 1.0);
    put(&mut mm_, w2, mr + q1, q2, 1.0);
    put(&mut ss, pn, z1, q1, 1.0);
    put(&mut ss, pn + q1, z2, q2, 1.0);
    match op {
        Op::Series => {
            put(&mut mm_, u1, 0, m1, 1.0);
            put(&mut nn, u2, y1, m2, 1.0);
            put(&mut ss, 0, y2, p2, 1.0);
        }
        Op::Parallel(sign) => {
            put(&mut mm_, u1, 0, m1, 1.0);
            put(&mut mm_, u2, 0, m2, 1.0);
            put(&mut ss, 0, y1, p1, 1.0);
            put(&mut ss, 0, y2, p2, sign);
        }
        Op::Feedback(sign) => {
            put(&mut mm_, u1, 0, m1, 1.0);
            put(&mut nn, u1, y2, m1, sign);
            put(&mut nn, u2, y1, m2, 1.0);
            put(&mut ss, 0, y1, p1, 1.0);
        }
    }
    let (a, b, c, d) = close(&a, &b, &c, &d, &mm_, &nn, &ss)?;
    let tau = [p1s.tau, p2s.tau].concat();
    build(Parts { a, b, c, d, tau, m: mr, p: pn }, g1.ts)
}

/// Replace every internal delay by an order-`n` Padé approximation.
pub fn pade(g: &Lti, n: usize) -> Result<Lti> {
    let pt = parts(g)?;
    let q = pt.q();
    let blocks: Vec<Lti> = pt.tau.iter().map(|&t| {
        let (num, den) = lti::pade_tf(t, n);
        Lti::tf(&num, &den, 0.0)
    }).collect::<Result<_>>()?;
    let (ad, bd, cd, dd) = lti::append(&blocks)?.ss_data()?;
    // inputs [u, w, zD], outputs [y, z, wD]
    let a = block_diag(&pt.a, &ad);
    let b = block_diag(&pt.b, &bd);
    let c = block_diag(&pt.c, &cd);
    let d = block_diag(&pt.d, &dd);
    let (m, p) = (pt.m, pt.p);
    let mut mm_ = Matrix::zeros(m + 2 * q, m);
    put(&mut mm_, 0, 0, m, 1.0);
    let mut nn = Matrix::zeros(m + 2 * q, p + 2 * q);
    put(&mut nn, m, p + q, q, 1.0); // w <- wD
    put(&mut nn, m + q, p, q, 1.0); // zD <- z
    let mut ss = Matrix::zeros(p, p + 2 * q);
    put(&mut ss, 0, 0, p, 1.0);
    let (a, b, c, d) = close(&a, &b, &c, &d, &mm_, &nn, &ss)?;
    Lti::ss(a, b, c, d, g.ts)
}

/// The delay-free system (every delay set to zero): used for the DC gain.
pub fn zero_delay(g: &Lti) -> Result<Lti> {
    let pt = parts(g)?;
    let (m, p, q) = (pt.m, pt.p, pt.q());
    let mut mm_ = Matrix::zeros(m + q, m);
    put(&mut mm_, 0, 0, m, 1.0);
    let mut nn = Matrix::zeros(m + q, p + q);
    put(&mut nn, m, p, q, 1.0);
    let mut ss = Matrix::zeros(p, p + q);
    put(&mut ss, 0, 0, p, 1.0);
    let (a, b, c, d) = close(&pt.a, &pt.b, &pt.c, &pt.d, &mm_, &nn, &ss)?;
    Lti::ss(a, b, c, d, g.ts)
}

/// Select external outputs `rows` and inputs `cols`, keeping the delay channels.
pub fn index(g: &Lti, rows: &[usize], cols: &[usize]) -> Result<Lti> {
    let pt = parts(g)?;
    let q = pt.q();
    let ins: Vec<usize> = cols.iter().copied().chain(pt.m..pt.m + q).collect();
    let outs: Vec<usize> = rows.iter().copied().chain(pt.p..pt.p + q).collect();
    let sel = |mat: &Matrix, r: &[usize], cc: &[usize]| {
        let mut o = Matrix::zeros(r.len(), cc.len());
        for (j, &cj) in cc.iter().enumerate() {
            for (i, &ri) in r.iter().enumerate() {
                o.set(i, j, mat.get(ri, cj));
            }
        }
        o
    };
    let all: Vec<usize> = (0..pt.a.rows).collect();
    let b = sel(&pt.b, &all, &ins);
    let c = sel(&pt.c, &outs, &all);
    let d = sel(&pt.d, &outs, &ins);
    build(Parts { a: pt.a, b, c, d, tau: pt.tau, m: cols.len(), p: rows.len() }, g.ts)
}

// ------------------------------------------------------------ frequency response

/// Solve A X = B for complex row-major matrices (Gaussian elimination, partial pivoting).
fn csolve(mut a: Vec<Vec<C>>, mut b: Vec<Vec<C>>) -> Option<Vec<Vec<C>>> {
    let n = a.len();
    for k in 0..n {
        let piv = (k..n).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))?;
        if a[piv][k].abs() == 0.0 {
            return None;
        }
        a.swap(k, piv);
        b.swap(k, piv);
        for i in k + 1..n {
            let f = a[i][k] / a[k][k];
            if f.abs() == 0.0 {
                continue;
            }
            for j in k..n {
                let v = a[k][j];
                a[i][j] = a[i][j] - f * v;
            }
            for j in 0..b[i].len() {
                let v = b[k][j];
                b[i][j] = b[i][j] - f * v;
            }
        }
    }
    for k in (0..n).rev() {
        for j in 0..b[k].len() {
            let mut s = b[k][j];
            for i in k + 1..n {
                s = s - a[k][i] * b[i][j];
            }
            b[k][j] = s / a[k][k];
        }
    }
    Some(b)
}

fn cm(m: &Matrix) -> Vec<Vec<C>> {
    (0..m.rows).map(|r| (0..m.cols).map(|c| C::new(m.get(r, c), 0.0)).collect()).collect()
}

fn cmul(a: &[Vec<C>], b: &[Vec<C>], inner: usize, cols: usize) -> Vec<Vec<C>> {
    a.iter().map(|row| (0..cols).map(|j| (0..inner).fold(C::new(0.0, 0.0), |s, k| s + row[k] * b[k][j])).collect()).collect()
}

/// H(s) as a p×m complex matrix (row-major); entries are infinite at a pole of the core.
pub fn freq(pt: &Parts, s: C) -> Vec<Vec<C>> {
    let (n, m, p, q) = (pt.a.rows, pt.m, pt.p, pt.q());
    let inf = vec![vec![C::new(f64::INFINITY, 0.0); m]; p];
    let mut sa = cm(&la::scale(&pt.a, -1.0));
    for (i, row) in sa.iter_mut().enumerate() {
        row[i] = row[i] + s;
    }
    let Some(x) = (if n == 0 { Some(Vec::new()) } else { csolve(sa, cm(&pt.b)) }) else { return inf };
    let mut big = cmul(&cm(&pt.c), &x, n, m + q);
    let dd = cm(&pt.d);
    for (r, row) in big.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = *v + dd[r][c];
        }
    }
    // H = P11 + P12 Δ (I - P22 Δ)^-1 P21
    let delta: Vec<C> = pt.tau.iter().map(|t| (C::new(-t, 0.0) * s).exp()).collect();
    let mut lhs = vec![vec![C::new(0.0, 0.0); q]; q];
    for i in 0..q {
        for j in 0..q {
            lhs[i][j] = if i == j { C::new(1.0, 0.0) } else { C::new(0.0, 0.0) } - big[p + i][m + j] * delta[j];
        }
    }
    let rhs: Vec<Vec<C>> = (0..q).map(|i| big[p + i][..m].to_vec()).collect();
    let Some(k) = (if q == 0 { Some(Vec::new()) } else { csolve(lhs, rhs) }) else { return inf };
    (0..p)
        .map(|i| {
            (0..m)
                .map(|j| (0..q).fold(big[i][j], |acc, l| acc + big[i][m + l] * delta[l] * k[l][j]))
                .collect()
        })
        .collect()
}

// ------------------------------------------------------------ time response

/// Value of a sampled signal at time `s` (column `j`): the right limit at a node, or
/// the left limit when `left`; linear in between; zero before the start.
fn sample(t: &[f64], zl: &[Vec<f64>], zr: &[Vec<f64>], j: usize, s: f64, h: f64, left: bool) -> f64 {
    let x = (s - t[0]) / h;
    let k = x.round();
    if (x - k).abs() < 1e-9 {
        let k = k as isize;
        if k < 0 || (k == 0 && left) {
            return 0.0;
        }
        let k = k as usize;
        return if left { zl[k][j] } else { zr[k][j] };
    }
    if x < 0.0 {
        return 0.0;
    }
    let k = x.floor() as usize;
    let f = x - k as f64;
    zr[k][j] * (1.0 - f) + zl[k + 1][j] * f
}

/// Simulate with a piecewise-constant input `u` (N×m, one row per time in `t`).
/// The step is refined so every delay spans many steps; the delayed signals are
/// linear between steps (first-order hold), which makes the scheme second-order accurate.
pub fn simulate(g: &Lti, u: &Matrix, t: &[f64], x0: Option<&[f64]>) -> Result<Matrix> {
    let pt = parts(g)?;
    let (n, m, p, q) = (pt.a.rows, pt.m, pt.p, pt.q());
    let nt = t.len();
    if u.rows != nt || u.cols != m {
        return Err(Error::msg(format!("the input must have {nt} rows (one per time) and {m} columns (one per input), got {}×{}", u.rows, u.cols)));
    }
    let mut y = Matrix::zeros(nt, p);
    if nt == 0 {
        return Ok(y);
    }
    let dt = if nt >= 2 { t[1] - t[0] } else { 1.0 };
    let tau_min = pt.tau.iter().cloned().fold(f64::INFINITY, f64::min);
    let sub = ((dt / (tau_min / 50.0)).ceil() as usize).clamp(1, 10_000);
    let h = dt / sub as f64;
    // discretize: x+ = Φ x + Γu u + Γ0 w_k + F (w_{k+1} - w_k)
    let b1 = la::part(&pt.b, 0, n, 0, m);
    let b2 = la::part(&pt.b, 0, n, m, m + q);
    let top = la::blocks(&[&[&la::scale(&pt.a, h), &la::scale(&b1, h), &la::scale(&b2, h), &Matrix::zeros(n, q)]]);
    let mid = la::blocks(&[&[&Matrix::zeros(q, n + m + q), &la::eye(q)]]);
    let big = la::blocks(&[&[&top], &[&Matrix::zeros(m, n + m + 2 * q)], &[&mid], &[&Matrix::zeros(q, n + m + 2 * q)]]);
    let e = crate::builtins::expm(&big)?;
    let phi = la::part(&e, 0, n, 0, n);
    let gu = la::part(&e, 0, n, n, n + m);
    let g0 = la::part(&e, 0, n, n + m, n + m + q);
    let f1 = la::part(&e, 0, n, n + m + q, n + m + 2 * q);
    let c1 = la::part(&pt.c, 0, p, 0, n);
    let c2 = la::part(&pt.c, p, p + q, 0, n);
    let (d11, d12) = (la::part(&pt.d, 0, p, 0, m), la::part(&pt.d, 0, p, m, m + q));
    let (d21, d22) = (la::part(&pt.d, p, p + q, 0, m), la::part(&pt.d, p, p + q, m, m + q));
    let mut x = match x0 {
        Some(v) if v.len() != n => return Err(Error::msg(format!("the initial state must have {n} elements"))),
        Some(v) => Matrix::col_vec(v.to_vec()),
        None => Matrix::zeros(n, 1),
    };
    let total = (nt - 1) * sub + 1;
    let ts: Vec<f64> = (0..total).map(|k| t[0] + k as f64 * h).collect();
    let mut zl: Vec<Vec<f64>> = Vec::with_capacity(total);
    let mut zr: Vec<Vec<f64>> = Vec::with_capacity(total);
    let mv = |a: &Matrix, v: &[f64]| -> Vec<f64> { (0..a.rows).map(|r| (0..a.cols).map(|c| a.get(r, c) * v[c]).sum()).collect() };
    let urow = |k: usize| -> Vec<f64> { (0..m).map(|j| u.get(k.min(nt - 1), j)).collect() };
    let mut prev_u = vec![0.0; m];
    let mut prev_wend = vec![0.0; q];
    for k in 0..total {
        let uk = urow(k / sub);
        let tk = ts[k];
        let wk: Vec<f64> = (0..q).map(|j| sample(&ts, &zl, &zr, j, tk - pt.tau[j], h, false)).collect();
        let cx = mv(&c2, &x.data);
        let (lu, lw, ru, rw) = (mv(&d21, &prev_u), mv(&d22, &prev_wend), mv(&d21, &uk), mv(&d22, &wk));
        let left: Vec<f64> = (0..q).map(|i| cx[i] + lu[i] + lw[i]).collect();
        let right: Vec<f64> = (0..q).map(|i| cx[i] + ru[i] + rw[i]).collect();
        zl.push(if k == 0 { vec![0.0; q] } else { left });
        zr.push(right);
        if k % sub == 0 {
            let (a1, a2, a3) = (mv(&c1, &x.data), mv(&d11, &uk), mv(&d12, &wk));
            let yk: Vec<f64> = (0..p).map(|i| a1[i] + a2[i] + a3[i]).collect();
            for (i, v) in yk.into_iter().enumerate() {
                y.set(k / sub, i, v);
            }
        }
        if k + 1 == total {
            break;
        }
        let wend: Vec<f64> = (0..q).map(|j| sample(&ts, &zl, &zr, j, ts[k + 1] - pt.tau[j], h, true)).collect();
        let dw: Vec<f64> = wend.iter().zip(&wk).map(|(a, b)| a - b).collect();
        let (a1, a2, a3, a4) = (mv(&phi, &x.data), mv(&gu, &uk), mv(&g0, &wk), mv(&f1, &dw));
        let nx: Vec<f64> = (0..n).map(|i| a1[i] + a2[i] + a3[i] + a4[i]).collect();
        x = Matrix::col_vec(nx);
        prev_u = uk;
        prev_wend = wend;
    }
    Ok(y)
}

/// Discretize a system with internal delays: the delay-free core is discretized on all its
/// inputs with `method`, and each delay τ becomes z^-k for τ = k·Ts, or the interpolation
/// (1-f) z^-k + f z^-(k+1) for τ = (k + f)·Ts. The result is a rational discrete system
/// (the delays are shift-register states), exact for delays that are whole samples apart
/// from the hold assumption on the delay channels.
pub fn c2d(g: &Lti, ts: f64, method: &str) -> Result<Lti> {
    let pt = parts(g)?;
    let (n, m, p, q) = (pt.a.rows, pt.m, pt.p, pt.q());
    let core = Lti::ss(pt.a.clone(), pt.b.clone(), pt.c.clone(), pt.d.clone(), 0.0)?;
    let cd = lti::c2d(&core, ts, method)?;
    let (ad, bd, ccd, dd) = cd.ss_data()?;
    // the delays, as one discrete q×q diagonal system
    let mut dels = Vec::new();
    for &tau in &pt.tau {
        let x = tau / ts;
        let k = (x + 1e-9).floor();
        let f = x - k;
        let k = k as usize;
        let g1 = if f < 1e-9 {
            let mut den = vec![0.0; k + 1];
            den[0] = 1.0;
            Lti::tf(&[1.0], &den, ts)?
        } else {
            let mut den = vec![0.0; k + 2];
            den[0] = 1.0;
            Lti::tf(&[1.0 - f, f], &den, ts)?
        };
        dels.push(g1.to_kind(lti::Kind::Ss)?);
    }
    let delay = lti::append(&dels)?;
    let (a2, b2, c2, d2) = delay.ss_data()?;
    let n2 = a2.rows;
    // appended system: inputs [u; w; ζ], outputs [y; z; ω] with ω = delay(ζ)
    let a = block_diag(&ad, &a2);
    let b = block_diag(&bd, &b2);
    let c = block_diag(&ccd, &c2);
    let d = block_diag(&dd, &d2);
    let _ = n + n2;
    // close: u_core = r, w = ω, ζ = z; out = y
    let mut mm_ = Matrix::zeros(m + q + q, m);
    for i in 0..m {
        mm_.set(i, i, 1.0);
    }
    let mut nn = Matrix::zeros(m + q + q, p + q + q);
    for i in 0..q {
        nn.set(m + i, p + q + i, 1.0); // w_i = ω_i
        nn.set(m + q + i, p + i, 1.0); // ζ_i = z_i
    }
    let mut s = Matrix::zeros(p, p + q + q);
    for i in 0..p {
        s.set(i, i, 1.0);
    }
    let (a, b, c, d) = close(&a, &b, &c, &d, &mm_, &nn, &s)?;
    Lti::ss(a, b, c, d, ts)
}
