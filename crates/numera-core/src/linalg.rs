//! Dense linear algebra beyond what faer exposes directly: Hessenberg and Schur forms
//! (real and complex), QZ, pivoted QR, LDL', balancing, and matrix functions
//! (`sqrtm`, `logm`, `funm`) by the Schur method.
//!
//! The work is done on a small complex matrix type, [`CM`]: a real input stays exactly real
//! through Householder and Givens steps (every imaginary part is 0), so one code path serves
//! both. The real Schur form uses a Francis double-shift QR iteration on real numbers, with
//! 2×2 blocks standardized as LAPACK's `dlanv2` does, so `schur(A)` matches MATLAB's layout.
//! QZ calls faer's public generalized Hessenberg and QZ routines.

use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::Value;
use faer::c64;

const EPS: f64 = f64::EPSILON;

fn cz() -> c64 {
    c64::new(0.0, 0.0)
}
fn c1() -> c64 {
    c64::new(1.0, 0.0)
}
fn re(x: f64) -> c64 {
    c64::new(x, 0.0)
}

/// Dense column-major complex matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct CM {
    pub rows: usize,
    pub cols: usize,
    pub d: Vec<c64>,
}

impl CM {
    pub fn zeros(rows: usize, cols: usize) -> CM {
        CM { rows, cols, d: vec![cz(); crate::alloc::numel_of_or_panic(&[rows, cols], 16)] }
    }
    pub fn eye(n: usize) -> CM {
        let mut m = CM::zeros(n, n);
        for i in 0..n {
            m.set(i, i, c1());
        }
        m
    }
    #[inline]
    pub fn at(&self, r: usize, c: usize) -> c64 {
        self.d[c * self.rows + r]
    }
    #[inline]
    pub fn set(&mut self, r: usize, c: usize, v: c64) {
        self.d[c * self.rows + r] = v;
    }
    pub fn from_real(m: &Matrix) -> CM {
        CM { rows: m.rows, cols: m.cols, d: m.data.iter().map(|&x| re(x)).collect() }
    }
    pub fn from_parts(r: &Matrix, i: &Matrix) -> CM {
        CM { rows: r.rows, cols: r.cols, d: r.data.iter().zip(&i.data).map(|(&a, &b)| c64::new(a, b)).collect() }
    }
    pub fn from_value(v: &Value) -> Result<CM> {
        let (r, i) = crate::complex::parts(v)?;
        Ok(CM::from_parts(&r, &i))
    }
    pub fn real(&self) -> Matrix {
        Matrix::new(self.rows, self.cols, self.d.iter().map(|z| z.re).collect())
    }
    pub fn imag(&self) -> Matrix {
        Matrix::new(self.rows, self.cols, self.d.iter().map(|z| z.im).collect())
    }
    /// A real value when every imaginary part is 0, otherwise complex.
    pub fn to_value(&self) -> Value {
        crate::complex::complex_val(self.real(), self.imag())
    }
    pub fn is_real(&self) -> bool {
        self.d.iter().all(|z| z.im == 0.0)
    }
    pub fn mul(&self, o: &CM) -> CM {
        let mut out = CM::zeros(self.rows, o.cols);
        for j in 0..o.cols {
            for k in 0..self.cols {
                let b = o.at(k, j);
                if b == cz() {
                    continue;
                }
                for i in 0..self.rows {
                    out.d[j * self.rows + i] += self.d[k * self.rows + i] * b;
                }
            }
        }
        out
    }
    /// Conjugate transpose.
    pub fn adj(&self) -> CM {
        let mut out = CM::zeros(self.cols, self.rows);
        for c in 0..self.cols {
            for r in 0..self.rows {
                out.set(c, r, self.at(r, c).conj());
            }
        }
        out
    }
    pub fn sub(&self, o: &CM) -> CM {
        CM { rows: self.rows, cols: self.cols, d: self.d.iter().zip(&o.d).map(|(a, b)| a - b).collect() }
    }
    pub fn add(&self, o: &CM) -> CM {
        CM { rows: self.rows, cols: self.cols, d: self.d.iter().zip(&o.d).map(|(a, b)| a + b).collect() }
    }
    pub fn scale(&self, k: c64) -> CM {
        CM { rows: self.rows, cols: self.cols, d: self.d.iter().map(|a| a * k).collect() }
    }
    pub fn norm1(&self) -> f64 {
        (0..self.cols).map(|c| (0..self.rows).map(|r| self.at(r, c).norm()).sum::<f64>()).fold(0.0, f64::max)
    }
    pub fn fro(&self) -> f64 {
        self.d.iter().map(|z| z.norm_sqr()).sum::<f64>().sqrt()
    }
    pub fn is_finite(&self) -> bool {
        self.d.iter().all(|z| z.re.is_finite() && z.im.is_finite())
    }
    fn block(&self, r0: usize, r1: usize, c0: usize, c1: usize) -> CM {
        let mut out = CM::zeros(r1 - r0, c1 - c0);
        for c in c0..c1 {
            for r in r0..r1 {
                out.set(r - r0, c - c0, self.at(r, c));
            }
        }
        out
    }
    fn put(&mut self, r0: usize, c0: usize, b: &CM) {
        for c in 0..b.cols {
            for r in 0..b.rows {
                self.set(r0 + r, c0 + c, b.at(r, c));
            }
        }
    }
}

// ---------------------------------------------------------------- Householder and Givens

/// Reflector H = I - tau v v^H with v[0] = 1 and H^H x = beta e1 (LAPACK's `zlarfg`).
fn house(x: &[c64]) -> (Vec<c64>, c64, c64) {
    let alpha = x[0];
    let xnorm = x[1..].iter().map(|z| z.norm_sqr()).sum::<f64>().sqrt();
    let mut v = vec![cz(); x.len()];
    v[0] = c1();
    if xnorm == 0.0 && alpha.im == 0.0 {
        return (v, cz(), alpha);
    }
    let beta = -alpha.norm().hypot(xnorm).copysign(alpha.re);
    let tau = c64::new((beta - alpha.re) / beta, -alpha.im / beta);
    let scal = c1() / (alpha - re(beta));
    for i in 1..x.len() {
        v[i] = x[i] * scal;
    }
    (v, tau, re(beta))
}

/// a[r0.., c0..c1] ← H^H a[r0.., c0..c1].
fn apply_left(a: &mut CM, v: &[c64], tau: c64, r0: usize, c0: usize, c1: usize) {
    if tau == cz() {
        return;
    }
    let tc = tau.conj();
    for j in c0..c1 {
        let w: c64 = v.iter().enumerate().map(|(i, vi)| vi.conj() * a.at(r0 + i, j)).sum();
        if w == cz() {
            continue;
        }
        for (i, vi) in v.iter().enumerate() {
            let x = a.at(r0 + i, j) - tc * vi * w;
            a.set(r0 + i, j, x);
        }
    }
}

/// a[r0..r1, c0..] ← a[r0..r1, c0..] H.
fn apply_right(a: &mut CM, v: &[c64], tau: c64, c0: usize, r0: usize, r1: usize) {
    if tau == cz() {
        return;
    }
    for i in r0..r1 {
        let w: c64 = v.iter().enumerate().map(|(k, vk)| a.at(i, c0 + k) * vk).sum();
        if w == cz() {
            continue;
        }
        for (k, vk) in v.iter().enumerate() {
            let x = a.at(i, c0 + k) - tau * w * vk.conj();
            a.set(i, c0 + k, x);
        }
    }
}

/// (c, s) with c real and [c s; -conj(s) c] [x; y] = [r; 0].
fn cgivens(x: c64, y: c64) -> (f64, c64) {
    if y == cz() {
        return (1.0, cz());
    }
    if x == cz() {
        return (0.0, c1());
    }
    let ax = x.norm();
    let nrm = ax.hypot(y.norm());
    let alpha = x / ax;
    (ax / nrm, alpha * y.conj() / nrm)
}

/// Rows k, k+1 of a, columns c0..c1, ← G · rows.
fn rot_rows(a: &mut CM, k: usize, c: f64, s: c64, c0: usize, c1: usize) {
    for j in c0..c1 {
        let (x, y) = (a.at(k, j), a.at(k + 1, j));
        a.set(k, j, x * c + s * y);
        a.set(k + 1, j, -s.conj() * x + y * c);
    }
}

/// Columns k, k+1 of a, rows r0..r1, ← columns · G^H.
fn rot_cols(a: &mut CM, k: usize, c: f64, s: c64, r0: usize, r1: usize) {
    for i in r0..r1 {
        let (x, y) = (a.at(i, k), a.at(i, k + 1));
        a.set(i, k, x * c + s.conj() * y);
        a.set(i, k + 1, -s * x + y * c);
    }
}

// ---------------------------------------------------------------- QR, Hessenberg

/// Householder QR, optionally with column pivoting (LAPACK's `zgeqp3` choice: the remaining
/// column of largest norm). Returns (Q m×m, R m×n, perm) with A(:, perm) = Q R.
pub fn qr(a: &CM, pivot: bool) -> (CM, CM, Vec<usize>) {
    let (m, n) = (a.rows, a.cols);
    let mut r = a.clone();
    let mut q = CM::eye(m);
    let mut perm: Vec<usize> = (0..n).collect();
    for k in 0..m.min(n) {
        if pivot {
            let norms: Vec<f64> = (k..n).map(|j| (k..m).map(|i| r.at(i, j).norm_sqr()).sum::<f64>()).collect();
            let mut best = 0;
            for (j, &v) in norms.iter().enumerate() {
                if v > norms[best] {
                    best = j;
                }
            }
            let j = k + best;
            if j != k {
                for i in 0..m {
                    let t = r.at(i, k);
                    r.set(i, k, r.at(i, j));
                    r.set(i, j, t);
                }
                perm.swap(k, j);
            }
        }
        let x: Vec<c64> = (k..m).map(|i| r.at(i, k)).collect();
        let (v, tau, beta) = house(&x);
        apply_left(&mut r, &v, tau, k, k + 1, n);
        apply_right(&mut q, &v, tau, k, 0, m);
        r.set(k, k, beta);
        for i in k + 1..m {
            r.set(i, k, cz());
        }
    }
    (q, r, perm)
}

/// Hessenberg form: A = P H P^H.
pub fn hess(a: &CM) -> (CM, CM) {
    let n = a.rows;
    let mut h = a.clone();
    let mut p = CM::eye(n);
    for k in 0..n.saturating_sub(2) {
        let x: Vec<c64> = (k + 1..n).map(|i| h.at(i, k)).collect();
        let (v, tau, beta) = house(&x);
        apply_left(&mut h, &v, tau, k + 1, k + 1, n);
        apply_right(&mut h, &v, tau, k + 1, 0, n);
        apply_right(&mut p, &v, tau, k + 1, 0, n);
        h.set(k + 1, k, beta);
        for i in k + 2..n {
            h.set(i, k, cz());
        }
    }
    (p, h)
}

// ---------------------------------------------------------------- Schur forms

/// LAPACK's `dlanv2`: standardize the real 2×2 block [a b; c d] = R [aa bb; cc dd] R' with
/// R = [cs -sn; sn cs]. Returns (aa, bb, cc, dd, cs, sn); cc = 0 for real eigenvalues, else
/// aa = dd and bb·cc < 0.
#[allow(clippy::many_single_char_names)]
pub(crate) fn lanv2(a: f64, b: f64, c: f64, d: f64) -> (f64, f64, f64, f64, f64, f64) {
    let sign = |x: f64, y: f64| x.abs().copysign(y);
    let (mut a, mut b, mut c, mut d) = (a, b, c, d);
    let (mut cs, mut sn);
    if c == 0.0 {
        cs = 1.0;
        sn = 0.0;
    } else if b == 0.0 {
        cs = 0.0;
        sn = 1.0;
        std::mem::swap(&mut a, &mut d);
        b = -c;
        c = 0.0;
    } else if a - d == 0.0 && b.signum() != c.signum() {
        cs = 1.0;
        sn = 0.0;
    } else {
        let temp = a - d;
        let mut p = 0.5 * temp;
        let bcmax = b.abs().max(c.abs());
        let bcmis = b.abs().min(c.abs()) * sign(1.0, b) * sign(1.0, c);
        let scale = p.abs().max(bcmax);
        let mut z = p / scale * p + bcmax / scale * bcmis;
        if z >= 4.0 * EPS {
            // real eigenvalues
            z = p + sign(scale.sqrt() * z.sqrt(), p);
            a = d + z;
            d -= bcmax / z * bcmis;
            let tau = c.hypot(z);
            cs = z / tau;
            sn = c / tau;
            b -= c;
            c = 0.0;
        } else {
            // complex or nearly equal real eigenvalues: make the diagonal equal
            let sigma = b + c;
            let tau = sigma.hypot(temp);
            cs = (0.5 * (1.0 + sigma.abs() / tau)).sqrt();
            sn = -(p / (tau * cs)) * sign(1.0, sigma);
            let aa = a * cs + b * sn;
            let bb = -a * sn + b * cs;
            let cc = c * cs + d * sn;
            let dd = -c * sn + d * cs;
            a = aa * cs + cc * sn;
            b = bb * cs + dd * sn;
            c = -aa * sn + cc * cs;
            d = -bb * sn + dd * cs;
            let temp = 0.5 * (a + d);
            a = temp;
            d = temp;
            if c != 0.0 {
                if b != 0.0 {
                    if b.signum() == c.signum() {
                        // real eigenvalues after all
                        let sab = b.abs().sqrt();
                        let sac = c.abs().sqrt();
                        p = sign(sab * sac, c);
                        let tau = 1.0 / (b + c).abs().sqrt();
                        a = temp + p;
                        d = temp - p;
                        b -= c;
                        c = 0.0;
                        let cs1 = sab * tau;
                        let sn1 = sac * tau;
                        let t = cs * cs1 - sn * sn1;
                        sn = cs * sn1 + sn * cs1;
                        cs = t;
                    }
                } else {
                    b = -c;
                    c = 0.0;
                    let t = cs;
                    cs = -sn;
                    sn = t;
                }
            }
        }
    }
    (a, b, c, d, cs, sn)
}

/// Real Schur form of a real square matrix: A = U T U', T quasi-upper-triangular with
/// standardized 2×2 blocks for complex conjugate pairs.
pub fn schur_real(a: &Matrix) -> Result<(Matrix, Matrix)> {
    let n = a.rows;
    let (p, h) = hess(&CM::from_real(a));
    let (mut z, mut t) = (p.real(), h.real());
    if n < 2 {
        return Ok((z, t));
    }
    let anorm = t.data.iter().map(|x| x * x).sum::<f64>().sqrt();
    let mut hi = n - 1;
    let (mut iter, mut total) = (0usize, 0usize);
    let limit = 100 * n.max(10);
    // rows k, k+1 (columns c0..n) and columns k, k+1 (rows 0..r1) by the rotation [c s; -s c]
    let rot = |t: &mut Matrix, z: &mut Matrix, k: usize, c: f64, s: f64, c0: usize, r1: usize| {
        for j in c0..n {
            let (x, y) = (t.get(k, j), t.get(k + 1, j));
            t.set(k, j, c * x + s * y);
            t.set(k + 1, j, -s * x + c * y);
        }
        for i in 0..r1 {
            let (x, y) = (t.get(i, k), t.get(i, k + 1));
            t.set(i, k, c * x + s * y);
            t.set(i, k + 1, -s * x + c * y);
        }
        for i in 0..n {
            let (x, y) = (z.get(i, k), z.get(i, k + 1));
            z.set(i, k, c * x + s * y);
            z.set(i, k + 1, -s * x + c * y);
        }
    };
    loop {
        // deflate: find the start l of the unreduced block ending at hi
        let mut l = hi;
        while l > 0 {
            let mut s = t.get(l - 1, l - 1).abs() + t.get(l, l).abs();
            if s == 0.0 {
                s = anorm;
            }
            if t.get(l, l - 1).abs() <= EPS * s {
                t.set(l, l - 1, 0.0);
                break;
            }
            l -= 1;
        }
        if l == hi {
            iter = 0;
            if hi == 0 {
                break;
            }
            hi -= 1;
            continue;
        }
        if l + 1 == hi {
            let k = l;
            let (aa, bb, cc, dd, cs, sn) = lanv2(t.get(k, k), t.get(k, k + 1), t.get(k + 1, k), t.get(k + 1, k + 1));
            // T ← R' T R with R = [cs -sn; sn cs]: the rotation [cs sn; -sn cs] on rows and columns
            rot(&mut t, &mut z, k, cs, sn, k, k + 2);
            t.set(k, k, aa);
            t.set(k, k + 1, bb);
            t.set(k + 1, k, cc);
            t.set(k + 1, k + 1, dd);
            iter = 0;
            if l < 2 {
                break;
            }
            hi = l - 1;
            continue;
        }
        iter += 1;
        total += 1;
        if total > limit {
            return Err(Error::msg("schur did not converge"));
        }
        let m = hi;
        let (s, p) = if iter % 10 == 0 {
            let w = t.get(m, m - 1).abs() + t.get(m - 1, m - 2).abs();
            let h11 = 0.75 * w + t.get(m, m);
            (2.0 * h11, h11 * h11 + 0.4375 * w * w)
        } else {
            let (a11, a12, a21, a22) = (t.get(m - 1, m - 1), t.get(m - 1, m), t.get(m, m - 1), t.get(m, m));
            (a11 + a22, a11 * a22 - a12 * a21)
        };
        // Francis double-shift step on rows/columns l..=m
        let mut x = t.get(l, l) * t.get(l, l) + t.get(l, l + 1) * t.get(l + 1, l) - s * t.get(l, l) + p;
        let mut y = t.get(l + 1, l) * (t.get(l, l) + t.get(l + 1, l + 1) - s);
        let mut w = t.get(l + 1, l) * t.get(l + 2, l + 1);
        for k in l..=m - 2 {
            let nrm = (x * x + y * y + w * w).sqrt();
            if nrm != 0.0 {
                let beta = -nrm.copysign(x);
                let tau = (beta - x) / beta;
                let v = [1.0, y / (x - beta), w / (x - beta)];
                let q = if k > l { k - 1 } else { l };
                for j in q..n {
                    let d = tau * (t.get(k, j) + v[1] * t.get(k + 1, j) + v[2] * t.get(k + 2, j));
                    for (i, vi) in v.iter().enumerate() {
                        t.set(k + i, j, t.get(k + i, j) - d * vi);
                    }
                }
                let r = (k + 3).min(m);
                for i in 0..=r {
                    let d = tau * (t.get(i, k) + v[1] * t.get(i, k + 1) + v[2] * t.get(i, k + 2));
                    for (j, vj) in v.iter().enumerate() {
                        t.set(i, k + j, t.get(i, k + j) - d * vj);
                    }
                }
                for i in 0..n {
                    let d = tau * (z.get(i, k) + v[1] * z.get(i, k + 1) + v[2] * z.get(i, k + 2));
                    for (j, vj) in v.iter().enumerate() {
                        z.set(i, k + j, z.get(i, k + j) - d * vj);
                    }
                }
                if k > l {
                    t.set(k + 1, k - 1, 0.0);
                    t.set(k + 2, k - 1, 0.0);
                }
            }
            x = t.get(k + 1, k);
            y = t.get(k + 2, k);
            if k + 3 <= m {
                w = t.get(k + 3, k);
            }
        }
        // final Givens rotation on rows m-1, m
        let r = x.hypot(y);
        if r != 0.0 {
            rot(&mut t, &mut z, m - 1, x / r, y / r, m - 2, m + 1);
            t.set(m, m - 2, 0.0);
        }
    }
    // clean below the quasi-diagonal
    for c in 0..n {
        for r in c + 2..n {
            t.set(r, c, 0.0);
        }
    }
    for c in 0..n.saturating_sub(1) {
        if c > 0 && t.get(c, c - 1) != 0.0 {
            t.set(c + 1, c, 0.0);
        }
    }
    Ok((z, t))
}

/// Eigenvalues of the 2×2 matrix [a b; c d], the one with the larger imaginary part first.
fn eig2(a: c64, b: c64, c: c64, d: c64) -> (c64, c64) {
    let half = (a + d) * 0.5;
    let disc = ((a - d) * (a - d) * 0.25 + b * c).sqrt();
    let (l1, l2) = (half + disc, half - disc);
    if l1.im >= l2.im { (l1, l2) } else { (l2, l1) }
}

/// Real Schur form to complex (upper triangular) Schur form, as MATLAB's `rsf2csf`.
pub fn rsf2csf(u: &mut CM, t: &mut CM) {
    let n = t.rows;
    for m in (1..n).rev() {
        if t.at(m, m - 1) == cz() {
            continue;
        }
        let (mu, _) = eig2(t.at(m - 1, m - 1), t.at(m - 1, m), t.at(m, m - 1), t.at(m, m));
        let mu = mu - t.at(m, m);
        let r = mu.norm().hypot(t.at(m, m - 1).norm());
        let c = mu / r;
        let s = t.at(m, m - 1) / r;
        // G = [c' s; -s c]
        let k = m - 1;
        for j in k..n {
            let (x, y) = (t.at(k, j), t.at(m, j));
            t.set(k, j, c.conj() * x + s * y);
            t.set(m, j, -s * x + c * y);
        }
        // columns · G^H, G^H = [c -s'; s' c']
        let colrot = |a: &mut CM, rows: usize| {
            for i in 0..rows {
                let (x, y) = (a.at(i, k), a.at(i, m));
                a.set(i, k, x * c + y * s.conj());
                a.set(i, m, -x * s.conj() + y * c.conj());
            }
        };
        colrot(t, m + 1);
        colrot(u, n);
        t.set(m, m - 1, cz());
    }
}

/// Complex Schur form of a complex square matrix: A = U T U^H, T upper triangular.
pub fn schur_complex(a: &CM) -> Result<(CM, CM)> {
    let n = a.rows;
    let (mut q, mut h) = hess(a);
    if n < 2 {
        return Ok((q, h));
    }
    let anorm = h.fro();
    let mut hi = n - 1;
    let (mut iter, mut total) = (0usize, 0usize);
    let limit = 100 * n.max(10);
    let l1 = |z: c64| z.re.abs() + z.im.abs();
    while hi > 0 {
        let mut l = hi;
        while l > 0 {
            let mut s = l1(h.at(l - 1, l - 1)) + l1(h.at(l, l));
            if s == 0.0 {
                s = anorm;
            }
            if l1(h.at(l, l - 1)) <= EPS * s {
                h.set(l, l - 1, cz());
                break;
            }
            l -= 1;
        }
        if l == hi {
            hi -= 1;
            iter = 0;
            continue;
        }
        iter += 1;
        total += 1;
        if total > limit {
            return Err(Error::msg("schur did not converge"));
        }
        let mu = if iter % 10 == 0 {
            h.at(hi, hi) + re(0.75 * h.at(hi, hi - 1).norm())
        } else {
            let (x1, x2) = eig2(h.at(hi - 1, hi - 1), h.at(hi - 1, hi), h.at(hi, hi - 1), h.at(hi, hi));
            if (x1 - h.at(hi, hi)).norm() <= (x2 - h.at(hi, hi)).norm() { x1 } else { x2 }
        };
        let mut x = h.at(l, l) - mu;
        let mut y = h.at(l + 1, l);
        for k in l..hi {
            let (c, s) = cgivens(x, y);
            rot_rows(&mut h, k, c, s, if k > l { k - 1 } else { l }, n);
            rot_cols(&mut h, k, c, s, 0, (k + 3).min(hi + 1));
            rot_cols(&mut q, k, c, s, 0, n);
            if k > l {
                h.set(k + 1, k - 1, cz());
            }
            if k + 1 < hi {
                x = h.at(k + 1, k);
                y = h.at(k + 2, k);
            }
        }
    }
    for c in 0..n {
        for r in c + 1..n {
            h.set(r, c, cz());
        }
    }
    Ok((q, h))
}

/// Complex (triangular) Schur form of any square matrix: real input goes through the real
/// form and `rsf2csf`, so conjugate eigenvalues stay exact conjugates.
pub fn schur_triangular(a: &CM) -> Result<(CM, CM)> {
    if a.is_real() {
        let (u, t) = schur_real(&a.real())?;
        let (mut u, mut t) = (CM::from_real(&u), CM::from_real(&t));
        rsf2csf(&mut u, &mut t);
        Ok((u, t))
    } else {
        schur_complex(a)
    }
}

// ---------------------------------------------------------------- matrix functions

fn require_square(a: &CM, name: &str) -> Result<()> {
    if a.rows != a.cols {
        return Err(Error::msg(format!("{name} needs a square matrix, got {}×{}", a.rows, a.cols)));
    }
    if !a.is_finite() {
        return Err(Error::msg(format!("{name} needs a matrix without Inf or NaN")));
    }
    Ok(())
}

/// Principal square root of an upper triangular matrix (Björck–Hammarling).
fn sqrt_tri(t: &CM) -> CM {
    let n = t.rows;
    let mut r = CM::zeros(n, n);
    for j in 0..n {
        r.set(j, j, t.at(j, j).sqrt());
        for i in (0..j).rev() {
            let s: c64 = (i + 1..j).map(|k| r.at(i, k) * r.at(k, j)).sum();
            let den = r.at(i, i) + r.at(j, j);
            let num = t.at(i, j) - s;
            r.set(i, j, if num == cz() { cz() } else { num / den });
        }
    }
    r
}

/// X with T X = B, T upper triangular.
fn solve_upper(t: &CM, b: &CM) -> CM {
    let n = t.rows;
    let mut x = b.clone();
    for c in 0..b.cols {
        for i in (0..n).rev() {
            let s: c64 = (i + 1..n).map(|k| t.at(i, k) * x.at(k, c)).sum();
            x.set(i, c, (x.at(i, c) - s) / t.at(i, i));
        }
    }
    x
}

/// Principal logarithm of an upper triangular matrix by inverse scaling and squaring.
fn log_tri(t: &CM) -> CM {
    let n = t.rows;
    let id = CM::eye(n);
    let mut x = t.clone();
    let mut k = 0;
    while x.sub(&id).norm1() > 0.25 && k < 64 {
        x = sqrt_tri(&x);
        k += 1;
    }
    // log X = 2 atanh(Y), Y = (X + I)^-1 (X - I)
    let y = solve_upper(&x.add(&id), &x.sub(&id));
    let y2 = y.mul(&y);
    let mut term = y.clone();
    let mut sum = y.clone();
    for j in 1..100 {
        term = term.mul(&y2);
        let t = term.scale(re(1.0 / (2 * j + 1) as f64));
        sum = sum.add(&t);
        if t.norm1() <= 1e-18 * sum.norm1().max(f64::MIN_POSITIVE) {
            break;
        }
    }
    sum.scale(re(2.0 * 2f64.powi(k)))
}

/// MATLAB's rule for real input: drop an imaginary part that is round-off.
fn realify(f: CM, input_real: bool) -> CM {
    let n = f.rows.max(1) as f64;
    if input_real && f.imag().data.iter().map(|x| x.abs()).sum::<f64>() <= 10.0 * n * EPS * f.norm1().max(f64::MIN_POSITIVE) * n {
        CM::from_real(&f.real())
    } else {
        f
    }
}

/// Principal matrix square root.
pub fn sqrtm(a: &CM) -> Result<CM> {
    require_square(a, "sqrtm")?;
    let (u, t) = schur_triangular(a)?;
    let r = sqrt_tri(&t);
    Ok(realify(u.mul(&r).mul(&u.adj()), a.is_real() && !negative_real_eig(&t)))
}

fn negative_real_eig(t: &CM) -> bool {
    (0..t.rows).any(|i| {
        let z = t.at(i, i);
        z.re < 0.0 && z.im.abs() <= 1e-12 * z.re.abs()
    })
}

/// Principal matrix logarithm.
pub fn logm(a: &CM) -> Result<CM> {
    require_square(a, "logm")?;
    let (u, t) = schur_triangular(a)?;
    if (0..t.rows).any(|i| t.at(i, i).norm() == 0.0) {
        return Err(Error::msg("logm: the matrix is singular, so it has no logarithm (log 0 = -Inf)"));
    }
    let l = log_tri(&t);
    Ok(realify(u.mul(&l).mul(&u.adj()), a.is_real() && !negative_real_eig(&t)))
}

/// The function of `funm`, and its scaled derivatives f^(k)(x) / k!.
pub enum MatFun<'a> {
    Exp,
    Log,
    Sqrt,
    Sin,
    Cos,
    Sinh,
    Cosh,
    /// f(x) for k = 0, f(x, k) for the k-th derivative.
    Call(&'a mut dyn FnMut(c64, usize) -> Result<c64>),
}

impl MatFun<'_> {
    /// f^(k)(x) / k! for k = 0..count.
    fn taylor(&mut self, x: c64, count: usize) -> Result<Vec<c64>> {
        let mut out = Vec::with_capacity(count);
        let mut fact = 1.0;
        for k in 0..count {
            if k > 0 {
                fact *= k as f64;
            }
            let v = match self {
                MatFun::Exp => x.exp() / fact,
                MatFun::Log => {
                    if k == 0 {
                        x.ln()
                    } else {
                        let s = if k % 2 == 1 { 1.0 } else { -1.0 };
                        re(s / k as f64) / x.powi(k as i32)
                    }
                }
                MatFun::Sqrt => {
                    // binomial series: sqrt(x) * C(1/2, k) / x^k
                    let mut c = 1.0;
                    for j in 0..k {
                        c *= (0.5 - j as f64) / (j + 1) as f64;
                    }
                    x.sqrt() * c / x.powi(k as i32)
                }
                MatFun::Sin | MatFun::Cos | MatFun::Sinh | MatFun::Cosh => {
                    let (s, c) = match self {
                        MatFun::Sin | MatFun::Cos => (x.sin(), x.cos()),
                        _ => (x.sinh(), x.cosh()),
                    };
                    let shift = matches!(self, MatFun::Cos | MatFun::Cosh) as usize;
                    let trig = matches!(self, MatFun::Sin | MatFun::Cos);
                    let v = match (k + shift) % 4 {
                        0 => s,
                        1 => c,
                        2 if trig => -s,
                        3 if trig => -c,
                        2 => s,
                        _ => c,
                    };
                    v / fact
                }
                MatFun::Call(f) => {
                    if fact.is_infinite() {
                        break;
                    }
                    f(x, k)? / fact
                }
            };
            out.push(v);
        }
        Ok(out)
    }
}

/// Swap the adjacent diagonal entries k, k+1 of the upper triangular T, keeping A = U T U^H.
pub(crate) fn swap_diag(u: &mut CM, t: &mut CM, k: usize) {
    let n = t.rows;
    let (a, d) = (t.at(k, k), t.at(k + 1, k + 1));
    let (c, s) = cgivens(t.at(k, k + 1), d - a);
    rot_rows(t, k, c, s, k, n);
    rot_cols(t, k, c, s, 0, k + 2);
    rot_cols(u, k, c, s, 0, n);
    t.set(k + 1, k, cz());
    t.set(k, k, d);
    t.set(k + 1, k + 1, a);
}

/// f(A) by the Schur–Parlett method of Davies and Higham: eigenvalues within 0.1 of each
/// other are grouped into blocks, evaluated by a Taylor series about their mean, and the
/// blocks are joined by solving Sylvester equations.
pub fn funm(a: &CM, f: &mut MatFun) -> Result<CM> {
    require_square(a, "funm")?;
    let n = a.rows;
    if n == 0 {
        return Ok(CM::zeros(0, 0));
    }
    let (mut u, mut t) = schur_triangular(a)?;
    // cluster eigenvalues (connected components of |λi - λj| <= δ)
    const DELTA: f64 = 0.1;
    let lam: Vec<c64> = (0..n).map(|i| t.at(i, i)).collect();
    let mut group: Vec<usize> = (0..n).collect();
    let find = |g: &Vec<usize>, mut i: usize| {
        while g[i] != i {
            i = g[i];
        }
        i
    };
    for i in 0..n {
        for j in i + 1..n {
            if (lam[i] - lam[j]).norm() <= DELTA {
                let (ri, rj) = (find(&group, i), find(&group, j));
                if ri != rj {
                    group[ri.max(rj)] = ri.min(rj);
                }
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| find(&group, i)).collect();
    let mut order: Vec<usize> = Vec::new();
    for &r in &roots {
        if !order.contains(&r) {
            order.push(r);
        }
    }
    let mut key: Vec<usize> = roots.iter().map(|r| order.iter().position(|o| o == r).unwrap_or(0)).collect();
    // bubble the diagonal into contiguous groups
    let mut changed = true;
    while changed {
        changed = false;
        for k in 0..n - 1 {
            if key[k] > key[k + 1] {
                swap_diag(&mut u, &mut t, k);
                key.swap(k, k + 1);
                changed = true;
            }
        }
    }
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let mut s = 0;
    for k in 1..=n {
        if k == n || key[k] != key[s] {
            blocks.push((s, k));
            s = k;
        }
    }
    let mut fm = CM::zeros(n, n);
    // diagonal blocks
    for &(b0, b1) in &blocks {
        let m = b1 - b0;
        let tb = t.block(b0, b1, b0, b1);
        if m == 1 {
            let v = f.taylor(tb.at(0, 0), 1)?;
            fm.set(b0, b0, v[0]);
            continue;
        }
        let sigma = (0..m).map(|i| tb.at(i, i)).sum::<c64>() / m as f64;
        let mut mm = tb.clone();
        for i in 0..m {
            mm.set(i, i, mm.at(i, i) - sigma);
        }
        let coef = f.taylor(sigma, 250)?;
        let mut pow = CM::eye(m);
        let mut sum = pow.scale(coef[0]);
        let mut small = 0;
        for (k, ck) in coef.iter().enumerate().skip(1) {
            pow = pow.mul(&mm);
            let term = pow.scale(*ck);
            sum = sum.add(&term);
            if k >= m && term.norm1() <= EPS * sum.norm1() {
                small += 1;
                if small >= 2 {
                    break;
                }
            } else {
                small = 0;
            }
        }
        fm.put(b0, b0, &sum);
    }
    // off-diagonal blocks, a superdiagonal at a time
    let nb = blocks.len();
    for j in 1..nb {
        for i in (0..j).rev() {
            let (i0, i1) = blocks[i];
            let (j0, j1) = blocks[j];
            let tij = t.block(i0, i1, j0, j1);
            let mut rhs = fm.block(i0, i1, i0, i1).mul(&tij).sub(&tij.mul(&fm.block(j0, j1, j0, j1)));
            for &(k0, k1) in &blocks[i + 1..j] {
                let a1 = fm.block(i0, i1, k0, k1).mul(&t.block(k0, k1, j0, j1));
                let a2 = t.block(i0, i1, k0, k1).mul(&fm.block(k0, k1, j0, j1));
                rhs = rhs.add(&a1).sub(&a2);
            }
            let x = sylvester_tri(&t.block(i0, i1, i0, i1), &t.block(j0, j1, j0, j1), &rhs);
            fm.put(i0, j0, &x);
        }
    }
    let out = u.mul(&fm).mul(&u.adj());
    Ok(realify(out, a.is_real()))
}

/// X with A X - X B = C for upper triangular A and B.
pub(crate) fn sylvester_tri(a: &CM, b: &CM, c: &CM) -> CM {
    let (p, q) = (a.rows, b.rows);
    let mut x = CM::zeros(p, q);
    for col in 0..q {
        let mut r: Vec<c64> = (0..p).map(|i| c.at(i, col) + (0..col).map(|l| x.at(i, l) * b.at(l, col)).sum::<c64>()).collect();
        let shift = b.at(col, col);
        for i in (0..p).rev() {
            let s: c64 = (i + 1..p).map(|k| a.at(i, k) * x.at(k, col)).sum();
            r[i] = (r[i] - s) / (a.at(i, i) - shift);
            x.set(i, col, r[i]);
        }
    }
    x
}

/// X with A X + X B = C (Bartels–Stewart on complex Schur forms).
pub fn sylvester(a: &CM, b: &CM, c: &CM) -> Result<CM> {
    require_square(a, "sylvester")?;
    require_square(b, "sylvester")?;
    if c.rows != a.rows || c.cols != b.rows {
        return Err(Error::msg(format!("sylvester(A, B, C) needs C of size {}×{}, got {}×{}", a.rows, b.rows, c.rows, c.cols)));
    }
    let (u, ta) = schur_triangular(a)?;
    let (v, tb) = schur_triangular(b)?;
    let f = u.adj().mul(c).mul(&v);
    let y = sylvester_tri(&ta, &tb.scale(re(-1.0)), &f);
    if !y.is_finite() {
        return Err(Error::msg("the Sylvester equation has no unique solution").hint("A and -B share an eigenvalue"));
    }
    let x = u.mul(&y).mul(&v.adj());
    Ok(realify(x, a.is_real() && b.is_real() && c.is_real()))
}

// ---------------------------------------------------------------- QZ and generalized Hessenberg

/// faer's generalized Hessenberg reduction and (optionally) QZ of the pencil (A, B), real or
/// complex. Returns (AA, BB, Q, Z) in MATLAB's convention: Q A Z = AA, Q B Z = BB.
pub fn qz(a: &CM, b: &CM, complex: bool, schur: bool) -> Result<(CM, CM, CM, CM)> {
    let n = a.rows;
    for (m, name) in [(a, "A"), (b, "B")] {
        if m.rows != m.cols || m.rows != n {
            return Err(Error::msg(format!("{name} must be square and both matrices the same size")));
        }
        if !m.is_finite() {
            return Err(Error::msg("the matrices must not contain Inf or NaN"));
        }
    }
    if n == 0 {
        return Ok((CM::zeros(0, 0), CM::zeros(0, 0), CM::zeros(0, 0), CM::zeros(0, 0)));
    }
    // triangularize B first: B = Qb R, A ← Qb^H A
    let (qb, rb, _) = qr(b, false);
    let a1 = qb.adj().mul(a);
    if !complex && a.is_real() && b.is_real() {
        let (aa, bb, q, z) = qz_real_faer(&a1.real(), &rb.real(), &qb.real(), schur);
        Ok((CM::from_real(&aa), CM::from_real(&bb), CM::from_real(&q.transpose()), CM::from_real(&z)))
    } else {
        let (aa, bb, q, z) = qz_cplx_faer(&a1, &rb, &qb, schur);
        Ok((aa, bb, q.adj(), z))
    }
}

type Pencil<T> = (T, T, T, T);

fn qz_real_faer(a: &Matrix, b: &Matrix, q0: &Matrix, schur: bool) -> Pencil<Matrix> {
    use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
    use faer::linalg::gevd::{gen_hessenberg, qz_real, GeneralizedSchurParams};
    use faer::Mat;
    let n = a.rows;
    let mut am = Mat::<f64>::from_fn(n, n, |i, j| a.get(i, j));
    let mut bm = Mat::<f64>::from_fn(n, n, |i, j| b.get(i, j));
    let mut q = Mat::<f64>::from_fn(n, n, |i, j| q0.get(i, j));
    let mut z = Mat::<f64>::identity(n, n);
    let par = faer::Par::Seq;
    let hp = <gen_hessenberg::GeneralizedHessenbergParams as faer::Auto<f64>>::auto();
    let sp = <GeneralizedSchurParams as faer::Auto<f64>>::auto();
    let req = gen_hessenberg::generalized_hessenberg_scratch::<f64>(n, hp)
        .or(qz_real::hessenberg_to_qz_scratch::<f64>(n, par, sp))
        .and(StackReq::new::<f64>(16 * n * n + 256));
    let mut buf = MemBuffer::new(req);
    gen_hessenberg::generalized_hessenberg(am.as_mut(), bm.as_mut(), Some(q.as_mut()), Some(z.as_mut()), par, MemStack::new(&mut buf), hp);
    if schur {
        let (mut ar, mut ai, mut be) = (Mat::<f64>::zeros(n, 1), Mat::<f64>::zeros(n, 1), Mat::<f64>::zeros(n, 1));
        qz_real::hessenberg_to_qz(
            am.as_mut(),
            bm.as_mut(),
            Some(q.as_mut()),
            Some(z.as_mut()),
            ar.as_mut().col_mut(0),
            ai.as_mut().col_mut(0),
            be.as_mut().col_mut(0),
            faer::linalg::evd::ComputeEigenvectors::Yes,
            par,
            sp,
            MemStack::new(&mut buf),
        );
    }
    let back = |m: &Mat<f64>| Matrix::new(n, n, (0..n * n).map(|k| m[(k % n, k / n)]).collect());
    let (mut aa, mut bb) = (back(&am), back(&bm));
    // exact zeros below the (quasi-)triangular structure
    for c in 0..n {
        for r in c + 1..n {
            bb.set(r, c, 0.0);
            if r > c + 1 {
                aa.set(r, c, 0.0);
            }
        }
    }
    (aa, bb, back(&q), back(&z))
}

fn qz_cplx_faer(a: &CM, b: &CM, q0: &CM, schur: bool) -> Pencil<CM> {
    use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
    use faer::linalg::gevd::{gen_hessenberg, qz_cplx, GeneralizedSchurParams};
    use faer::Mat;
    let n = a.rows;
    let mut am = Mat::<c64>::from_fn(n, n, |i, j| a.at(i, j));
    let mut bm = Mat::<c64>::from_fn(n, n, |i, j| b.at(i, j));
    let mut q = Mat::<c64>::from_fn(n, n, |i, j| q0.at(i, j));
    let mut z = Mat::<c64>::identity(n, n);
    let par = faer::Par::Seq;
    let hp = <gen_hessenberg::GeneralizedHessenbergParams as faer::Auto<c64>>::auto();
    let sp = <GeneralizedSchurParams as faer::Auto<c64>>::auto();
    let req = gen_hessenberg::generalized_hessenberg_scratch::<c64>(n, hp)
        .or(qz_cplx::hessenberg_to_qz_scratch::<c64>(n, par, sp))
        .and(StackReq::new::<c64>(16 * n * n + 256));
    let mut buf = MemBuffer::new(req);
    gen_hessenberg::generalized_hessenberg(am.as_mut(), bm.as_mut(), Some(q.as_mut()), Some(z.as_mut()), par, MemStack::new(&mut buf), hp);
    if schur {
        let (mut al, mut be) = (Mat::<c64>::zeros(n, 1), Mat::<c64>::zeros(n, 1));
        qz_cplx::hessenberg_to_qz(
            am.as_mut(),
            bm.as_mut(),
            Some(q.as_mut()),
            Some(z.as_mut()),
            al.as_mut().col_mut(0),
            be.as_mut().col_mut(0),
            faer::linalg::evd::ComputeEigenvectors::Yes,
            par,
            sp,
            MemStack::new(&mut buf),
        );
    }
    let back = |m: &Mat<c64>| CM { rows: n, cols: n, d: (0..n * n).map(|k| m[(k % n, k / n)]).collect() };
    let (mut aa, mut bb) = (back(&am), back(&bm));
    for c in 0..n {
        for r in c + 1..n {
            bb.set(r, c, cz());
            if r > c + 1 || schur {
                aa.set(r, c, cz());
            }
        }
    }
    (aa, bb, back(&q), back(&z))
}

// ---------------------------------------------------------------- LDL', balancing

/// Bunch–Kaufman LDL' (LAPACK's `dsytf2`, lower): returns (L, D, perm) with
/// A(perm, perm) = L D L', L unit lower triangular, D block diagonal with 1×1 and 2×2 blocks.
pub fn ldl(a: &Matrix) -> Result<(Matrix, Matrix, Vec<usize>)> {
    let n = a.rows;
    if a.rows != a.cols {
        return Err(Error::msg(format!("ldl needs a square matrix, got {}×{}", a.rows, a.cols)));
    }
    if a.data.iter().any(|x| !x.is_finite()) {
        return Err(Error::msg("ldl needs a matrix without Inf or NaN"));
    }
    // only the lower triangle is used, as in MATLAB
    let mut w = Matrix::zeros(n, n);
    for c in 0..n {
        for r in c..n {
            w.set(r, c, a.get(r, c));
            w.set(c, r, a.get(r, c));
        }
    }
    let alpha = (1.0 + 17f64.sqrt()) / 8.0;
    let mut l = Matrix::eye(n, n);
    let mut d = Matrix::zeros(n, n);
    let mut perm: Vec<usize> = (0..n).collect();
    let swap = |w: &mut Matrix, l: &mut Matrix, perm: &mut Vec<usize>, k: usize, i: usize, j: usize| {
        if i == j {
            return;
        }
        for c in 0..n {
            let t = w.get(i, c);
            w.set(i, c, w.get(j, c));
            w.set(j, c, t);
        }
        for r in 0..n {
            let t = w.get(r, i);
            w.set(r, i, w.get(r, j));
            w.set(r, j, t);
        }
        for c in 0..k {
            let t = l.get(i, c);
            l.set(i, c, l.get(j, c));
            l.set(j, c, t);
        }
        perm.swap(i, j);
    };
    let mut k = 0;
    while k < n {
        let absakk = w.get(k, k).abs();
        let (mut imax, mut colmax) = (k, 0.0);
        for i in k + 1..n {
            if w.get(i, k).abs() > colmax {
                colmax = w.get(i, k).abs();
                imax = i;
            }
        }
        let mut kstep = 1;
        let mut kp = k;
        if absakk.max(colmax) != 0.0 && absakk < alpha * colmax {
            let rowmax = (k..n).filter(|&j| j != imax).map(|j| w.get(imax, j).abs()).fold(0.0, f64::max);
            if absakk >= alpha * colmax * (colmax / rowmax) {
                kp = k;
            } else if w.get(imax, imax).abs() >= alpha * rowmax {
                kp = imax;
            } else {
                kp = imax;
                kstep = 2;
            }
        }
        let kk = k + kstep - 1;
        swap(&mut w, &mut l, &mut perm, k, kk, kp);
        if kstep == 1 {
            let dkk = w.get(k, k);
            d.set(k, k, dkk);
            if dkk != 0.0 {
                for i in k + 1..n {
                    l.set(i, k, w.get(i, k) / dkk);
                }
                for c in k + 1..n {
                    for r in k + 1..n {
                        w.set(r, c, w.get(r, c) - l.get(r, k) * w.get(c, k));
                    }
                }
            }
        } else {
            let (d11, d21, d22) = (w.get(k, k), w.get(k + 1, k), w.get(k + 1, k + 1));
            d.set(k, k, d11);
            d.set(k + 1, k, d21);
            d.set(k, k + 1, d21);
            d.set(k + 1, k + 1, d22);
            let det = d11 * d22 - d21 * d21;
            for i in k + 2..n {
                let (x1, x2) = (w.get(i, k), w.get(i, k + 1));
                // [l1 l2] = [x1 x2] D^-1
                l.set(i, k, (x1 * d22 - x2 * d21) / det);
                l.set(i, k + 1, (x2 * d11 - x1 * d21) / det);
            }
            for c in k + 2..n {
                for r in k + 2..n {
                    let v = w.get(r, c) - l.get(r, k) * w.get(c, k) - l.get(r, k + 1) * w.get(c, k + 1);
                    w.set(r, c, v);
                }
            }
        }
        k += kstep;
    }
    Ok((l, d, perm))
}

/// Balancing as LAPACK's `dgebal` (permutation, then scaling by powers of 2).
/// Returns (B, scale by original index, perm) with B = D^-1 A(perm, perm) D, where D holds
/// the scales in permuted order.
#[allow(clippy::needless_range_loop)]
pub fn balance(a: &Matrix, permute: bool) -> Result<(Matrix, Vec<f64>, Vec<usize>)> {
    let n = a.rows;
    if a.rows != a.cols {
        return Err(Error::msg(format!("balance needs a square matrix, got {}×{}", a.rows, a.cols)));
    }
    let mut b = a.clone();
    let mut perm: Vec<usize> = (0..n).collect();
    let mut scale = vec![1.0; n];
    if n == 0 {
        return Ok((b, scale, perm));
    }
    let swap = |b: &mut Matrix, perm: &mut Vec<usize>, i: usize, j: usize| {
        if i == j {
            return;
        }
        for c in 0..n {
            let t = b.get(i, c);
            b.set(i, c, b.get(j, c));
            b.set(j, c, t);
        }
        for r in 0..n {
            let t = b.get(r, i);
            b.set(r, i, b.get(r, j));
            b.set(r, j, t);
        }
        perm.swap(i, j);
    };
    let (mut ilo, mut ihi) = (0usize, n - 1);
    if permute {
        // rows isolating an eigenvalue go to the bottom
        'rows: loop {
            if ihi == 0 {
                break;
            }
            for i in (0..=ihi).rev() {
                if (0..=ihi).all(|j| j == i || b.get(i, j) == 0.0) {
                    swap(&mut b, &mut perm, i, ihi);
                    if ihi == 0 {
                        break 'rows;
                    }
                    ihi -= 1;
                    continue 'rows;
                }
            }
            break;
        }
        // columns isolating an eigenvalue go to the top
        while ilo <= ihi {
            let (lo, hi) = (ilo, ihi);
            let Some(j) = (lo..=hi).find(|&j| (lo..=hi).all(|i| i == j || b.get(i, j) == 0.0)) else { break };
            swap(&mut b, &mut perm, j, ilo);
            ilo += 1;
        }
    }
    let mut d = vec![1.0; n];
    if ilo <= ihi {
        let radix = 2.0;
        let sfmin1 = f64::MIN_POSITIVE / EPS * radix;
        let sfmax1 = 1.0 / sfmin1;
        let sfmin2 = sfmin1 * radix;
        let sfmax2 = 1.0 / sfmin2;
        let mut noconv = true;
        let mut sweeps = 0;
        while noconv && sweeps < 1000 {
            noconv = false;
            sweeps += 1;
            for i in ilo..=ihi {
                let mut c = (ilo..=ihi).map(|r| b.get(r, i).powi(2)).sum::<f64>().sqrt();
                let mut r = (ilo..=ihi).map(|cc| b.get(i, cc).powi(2)).sum::<f64>().sqrt();
                let mut ca = (0..=ihi).map(|rr| b.get(rr, i).abs()).fold(0.0, f64::max);
                let mut ra = (ilo..n).map(|cc| b.get(i, cc).abs()).fold(0.0, f64::max);
                if c == 0.0 || r == 0.0 {
                    continue;
                }
                let mut g = r / radix;
                let mut f: f64 = 1.0;
                let s = c + r;
                while c < g && f.max(c).max(ca) < sfmax2 && r.min(g).min(ra) > sfmin2 {
                    f *= radix;
                    c *= radix;
                    ca *= radix;
                    r /= radix;
                    g /= radix;
                    ra /= radix;
                }
                g = c / radix;
                while g >= r && r.max(ra) < sfmax2 && f.min(c).min(g).min(ca) > sfmin2 {
                    f /= radix;
                    c /= radix;
                    g /= radix;
                    ca /= radix;
                    r *= radix;
                    ra *= radix;
                }
                if c + r >= 0.95 * s {
                    continue;
                }
                if f < 1.0 && d[i] < 1.0 && f * d[i] <= sfmin1 {
                    continue;
                }
                if f > 1.0 && d[i] > 1.0 && d[i] >= sfmax1 / f {
                    continue;
                }
                d[i] *= f;
                noconv = true;
                for cc in ilo..n {
                    b.set(i, cc, b.get(i, cc) / f);
                }
                for rr in 0..=ihi {
                    b.set(rr, i, b.get(rr, i) * f);
                }
            }
        }
    }
    for (j, &p) in perm.iter().enumerate() {
        scale[p] = d[j];
    }
    Ok((b, scale, perm))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(rows: &[&[f64]]) -> Matrix {
        Matrix::from_rows(&rows.iter().map(|r| r.to_vec()).collect::<Vec<_>>())
    }

    #[test]
    fn real_schur_reconstructs() {
        let a = m(&[&[1.0, 2.0, 3.0, 4.0], &[-5.0, 6.0, 1.0, 0.0], &[2.0, 0.5, -1.0, 3.0], &[1.0, 1.0, 1.0, 1.0]]);
        let (u, t) = schur_real(&a).unwrap();
        let (u, t) = (CM::from_real(&u), CM::from_real(&t));
        let back = u.mul(&t).mul(&u.adj());
        assert!(back.sub(&CM::from_real(&a)).fro() < 1e-12);
        assert!(u.adj().mul(&u).sub(&CM::eye(4)).fro() < 1e-13);
        for c in 0..4 {
            for r in c + 2..4 {
                assert_eq!(t.at(r, c), cz());
            }
        }
    }

    #[test]
    fn complex_schur_is_triangular() {
        let a = CM::from_parts(&m(&[&[1.0, 2.0, 0.0], &[0.0, 1.0, 3.0], &[4.0, 0.0, 1.0]]), &m(&[&[0.0, 1.0, 0.0], &[1.0, 0.0, 0.0], &[0.0, 0.0, -2.0]]));
        let (u, t) = schur_complex(&a).unwrap();
        assert!(u.mul(&t).mul(&u.adj()).sub(&a).fro() < 1e-12);
        for c in 0..3 {
            for r in c + 1..3 {
                assert_eq!(t.at(r, c), cz());
            }
        }
    }

    #[test]
    fn sqrtm_and_logm() {
        let a = CM::from_real(&m(&[&[4.0, 1.0], &[0.0, 9.0]]));
        let r = sqrtm(&a).unwrap();
        assert!(r.mul(&r).sub(&a).fro() < 1e-12);
        let l = logm(&CM::from_real(&m(&[&[1.0, 1.0], &[0.0, 1.0]]))).unwrap();
        assert!(l.sub(&CM::from_real(&m(&[&[0.0, 1.0], &[0.0, 0.0]]))).fro() < 1e-12);
    }
}
