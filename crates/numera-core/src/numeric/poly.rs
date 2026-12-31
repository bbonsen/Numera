//! Polynomial fitting and algebra: `polyfit`, `polyval` with error estimates, `deconv`,
//! `residue`, `polyder` and `polyint`. Coefficients are highest power first, as in MATLAB.

use super::{arg, mat, num, shaped_like};
use crate::complex::complex_val;
use crate::containers::{struct_val, StructArray};
use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::Value;
use crate::Interpreter;

pub fn register(it: &mut Interpreter) {
    it.register(
        "polyfit",
        "p = polyfit(x, y, n) — least-squares polynomial of degree n through the points (x, y), highest power first.\n  [p, S] = polyfit(x, y, n) also returns S with fields R (triangular factor of the Vandermonde matrix), df (degrees of freedom) and normr (norm of the residuals), for polyval's error estimate.\n  [p, S, mu] = polyfit(x, y, n) centers and scales x first: p is in xhat = (x - mu(1)) / mu(2), with mu = [mean(x); std(x)].",
        polyfit,
    );
    it.register(
        "polyval",
        "y = polyval(p, x) — evaluate the polynomial p (highest power first) at every element of x.\n  [y, delta] = polyval(p, x, S) also gives the standard error of a prediction, from polyfit's S: y ± delta contains about 68% of new observations if the errors are normal.\n  polyval(p, x, S, mu) or polyval(p, x, [], mu) evaluates at (x - mu(1)) / mu(2), for polyfit's centered and scaled fit.",
        polyval,
    );
    it.register(
        "deconv",
        "[q, r] = deconv(y, a) — polynomial division: y = conv(a, q) + r, with r as long as y.",
        |_, a, _| {
            let y = mat(&a, 0)?;
            let d = mat(&a, 1)?;
            let (q, r) = deconv(&y.data, &d.data)?;
            Ok(vec![Value::Num(shaped_like(&y, q)), Value::Num(shaped_like(&y, r))])
        },
    );
    it.register(
        "polyder",
        "polyder(p) — derivative of the polynomial p.\n  polyder(a, b) — derivative of the product conv(a, b).\n  [q, d] = polyder(b, a) — derivative of the quotient b/a, as q/d.",
        |_, a, nargout| {
            let p = mat(&a, 0)?.data;
            if a.len() == 1 {
                return num(Matrix::row_vec(trim_or_zero(&der(&p))));
            }
            let b = mat(&a, 1)?.data;
            if nargout >= 2 {
                // (p/b)' = (p' b - p b') / b²
                let q = sub(&conv(&der(&p), &b), &conv(&p, &der(&b)));
                return Ok(vec![Value::Num(Matrix::row_vec(trim_or_zero(&q))), Value::Num(Matrix::row_vec(trim_or_zero(&conv(&b, &b))))]);
            }
            num(Matrix::row_vec(trim_or_zero(&der(&conv(&p, &b)))))
        },
    );
    it.register("polyint", "polyint(p) — integral of the polynomial p, with constant 0; polyint(p, k) — with constant k.", |_, a, _| {
        let p = mat(&a, 0)?.data;
        let k = match a.get(1) {
            Some(v) => v.as_scalar()?,
            None => 0.0,
        };
        let n = p.len();
        let mut out: Vec<f64> = p.iter().enumerate().map(|(i, c)| c / (n - i) as f64).collect();
        out.push(k);
        num(Matrix::row_vec(out))
    });
    it.register(
        "residue",
        "[r, p, k] = residue(b, a) — partial fractions of b(s)/a(s) = Σ r(i)/(s - p(i))^m + k(s).\n  A pole of multiplicity m appears m times in p, with the residues of (s - p)^1, (s - p)^2, … in order.\n  [b, a] = residue(r, p, k) — the polynomials back from the partial fractions.",
        |_, a, nargout| {
            if a.len() >= 3 {
                return residue_inverse(&a);
            }
            let b = mat(&a, 0)?.data;
            let d = mat(&a, 1)?.data;
            let (r, p, k) = residue(&b, &d)?;
            let col = |v: &[C]| complex_val(Matrix::col_vec(v.iter().map(|z| z.re).collect()), Matrix::col_vec(v.iter().map(|z| z.im).collect()));
            let k = if k.is_empty() { Matrix::empty() } else { Matrix::row_vec(k) };
            let mut out = vec![col(&r), col(&p), Value::Num(k)];
            out.truncate(nargout.max(1));
            Ok(out)
        },
    );
}

fn polyfit(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let y = mat(&a, 1)?;
    let n = arg(&a, 2)?.as_scalar()?;
    if n < 0.0 || n.fract() != 0.0 {
        return Err(Error::msg("the degree n must be a non-negative whole number"));
    }
    let n = n as usize;
    if x.numel() != y.numel() {
        return Err(Error::msg(format!("x and y must have the same number of points, got {} and {}", x.numel(), y.numel())));
    }
    let m = x.numel();
    let mut xs = x.data.clone();
    let mut mu = None;
    if nargout >= 3 {
        let mean = xs.iter().sum::<f64>() / m as f64;
        let std = if m > 1 { (xs.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (m - 1) as f64).sqrt() } else { 0.0 };
        for v in &mut xs {
            *v = (*v - mean) / std;
        }
        mu = Some((mean, std));
    }
    let v = vander(&xs, n);
    let yc = Matrix::col_vec(y.data.to_vec());
    let (q, r) = v.qr()?;
    let k = n + 1;
    // R is k×k when there are at least k points; back-substitute unless it is (near) singular
    let rdiag: Vec<f64> = (0..r.rows.min(k)).map(|i| r.get(i, i).abs()).collect();
    let rmax = rdiag.iter().copied().fold(0.0, f64::max);
    let full_rank = m >= k && rmax > 0.0 && rdiag.iter().all(|&d| d > m.max(k) as f64 * f64::EPSILON * rmax);
    let p: Vec<f64> = if full_rank {
        let qty = q.transpose().matmul(&yc)?;
        back_substitute(&r, &qty.data)
    } else {
        it.print(if m < k {
            "warning: polyfit: fewer points than coefficients; the polynomial is not unique (minimum-norm solution)\n"
        } else {
            "warning: polyfit: the polynomial is badly conditioned; add points with distinct x, reduce the degree, or center and scale with [p, S, mu] = polyfit(x, y, n)\n"
        });
        v.pinv()?.matmul(&yc)?.data.to_vec()
    };
    let mut out = vec![Value::Num(Matrix::row_vec(p.clone()))];
    if nargout >= 2 {
        let fit = v.matmul(&Matrix::col_vec(p))?;
        let normr = fit.data.iter().zip(&y.data).map(|(f, y)| (y - f).powi(2)).sum::<f64>().sqrt();
        let mut rk = Matrix::zeros(k.min(r.rows), k);
        for i in 0..rk.rows {
            for j in i..k {
                rk.set(i, j, r.get(i, j));
            }
        }
        let s = StructArray::scalar(vec![
            ("R".into(), Value::Num(rk)),
            ("df".into(), Value::scalar(m.saturating_sub(k) as f64)),
            ("normr".into(), Value::scalar(normr)),
        ]);
        out.push(struct_val(s));
    }
    if let Some((mean, std)) = mu {
        out.push(Value::Num(Matrix::col_vec(vec![mean, std])));
    }
    Ok(out)
}

/// Vandermonde matrix with columns x^n, …, x, 1.
fn vander(x: &[f64], n: usize) -> Matrix {
    let mut v = Matrix::zeros(x.len(), n + 1);
    for (i, &xi) in x.iter().enumerate() {
        let mut p = 1.0;
        for j in (0..=n).rev() {
            v.set(i, j, p);
            p *= xi;
        }
    }
    v
}

/// Solve R p = b for upper-triangular R (its leading square part).
fn back_substitute(r: &Matrix, b: &[f64]) -> Vec<f64> {
    let k = r.cols;
    let mut p = vec![0.0; k];
    for i in (0..k).rev() {
        let s: f64 = (i + 1..k).map(|j| r.get(i, j) * p[j]).sum();
        p[i] = (b[i] - s) / r.get(i, i);
    }
    p
}

fn polyval(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let p = mat(&a, 0)?;
    let mut x = mat(&a, 1)?;
    if let Some(mu) = a.get(3) {
        let mu = mu.to_matrix()?;
        if mu.numel() != 2 {
            return Err(Error::msg("mu must be [mean; std], the third output of polyfit"));
        }
        x = x.map(|v| (v - mu.data[0]) / mu.data[1]);
    }
    let y = x.map(|x| p.data.iter().fold(0.0, |acc, c| acc * x + c));
    if nargout < 2 {
        return num(y);
    }
    let s = match a.get(2) {
        Some(Value::Struct(s)) => s.clone(),
        _ => return Err(Error::msg("[y, delta] = polyval(p, x, S) needs S, the second output of polyfit")),
    };
    let field = |name: &str| -> Result<Matrix> { s.get(0, name).ok_or_else(|| Error::msg(format!("S has no field {name}; pass the S that polyfit returns")))?.to_matrix() };
    let (r, df, normr) = (field("R")?, field("df")?.as_scalar().unwrap_or(0.0), field("normr")?.as_scalar().unwrap_or(0.0));
    let k = p.numel();
    if r.rows != k || r.cols != k {
        return Err(Error::msg("S.R does not match the polynomial p"));
    }
    let delta = if df == 0.0 {
        Matrix::filled(y.rows, y.cols, f64::INFINITY)
    } else {
        // E = V / R, solved row by row: R' e' = v'
        let v = vander(&x.data, k - 1);
        let mut d = Vec::with_capacity(x.numel());
        for i in 0..x.numel() {
            let mut e = vec![0.0; k];
            for j in 0..k {
                let s: f64 = (0..j).map(|l| r.get(l, j) * e[l]).sum();
                e[j] = (v.get(i, j) - s) / r.get(j, j);
            }
            d.push(normr / df.sqrt() * (1.0 + e.iter().map(|v| v * v).sum::<f64>()).sqrt());
        }
        Matrix::new(y.rows, y.cols, d)
    };
    Ok(vec![Value::Num(y), Value::Num(delta)])
}

fn conv(a: &[f64], b: &[f64]) -> Vec<f64> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    let mut out = vec![0.0; a.len() + b.len() - 1];
    for (i, p) in a.iter().enumerate() {
        for (j, q) in b.iter().enumerate() {
            out[i + j] += p * q;
        }
    }
    out
}

fn sub(a: &[f64], b: &[f64]) -> Vec<f64> {
    let n = a.len().max(b.len());
    let at = |v: &[f64], i: usize| if i + v.len() >= n { v[i + v.len() - n] } else { 0.0 };
    (0..n).map(|i| at(a, i) - at(b, i)).collect()
}

fn der(p: &[f64]) -> Vec<f64> {
    let n = p.len();
    if n <= 1 {
        return vec![0.0];
    }
    p[..n - 1].iter().enumerate().map(|(i, c)| c * (n - 1 - i) as f64).collect()
}

fn trim_or_zero(p: &[f64]) -> Vec<f64> {
    let t: Vec<f64> = p.iter().copied().skip_while(|&c| c == 0.0).collect();
    if t.is_empty() { vec![0.0] } else { t }
}

pub(super) fn deconv(y: &[f64], a: &[f64]) -> Result<(Vec<f64>, Vec<f64>)> {
    if a.is_empty() || a[0] == 0.0 {
        return Err(Error::msg("the first coefficient of the divisor must be non-zero"));
    }
    let (ny, na) = (y.len(), a.len());
    if ny < na {
        return Ok((vec![0.0], y.to_vec()));
    }
    let mut r = y.to_vec();
    let mut q = vec![0.0; ny - na + 1];
    for i in 0..q.len() {
        let c = r[i] / a[0];
        q[i] = c;
        for (j, aj) in a.iter().enumerate() {
            r[i + j] -= c * aj;
        }
        r[i] = 0.0;
    }
    Ok((q, r))
}

/// Poles grouped by multiplicity as MATLAB's mpoles does: sorted by decreasing magnitude,
/// poles within 0.1% of each other are one pole (their mean). Returns (pole, multiplicity).
fn group_poles(mut p: Vec<C>) -> Vec<(C, usize)> {
    p.sort_by(|a, b| b.abs().total_cmp(&a.abs()));
    let mut used = vec![false; p.len()];
    let mut out = Vec::new();
    for i in 0..p.len() {
        if used[i] {
            continue;
        }
        let tol = 1e-3 * if p[i].abs() > 0.0 { p[i].abs() } else { 1.0 };
        let mut group = vec![i];
        used[i] = true;
        for j in i + 1..p.len() {
            if !used[j] && (p[j] - p[i]).abs() < tol {
                used[j] = true;
                group.push(j);
            }
        }
        let n = group.len() as f64;
        let mean = group.iter().fold(C::new(0.0, 0.0), |s, &k| s + p[k]);
        out.push((C::new(mean.re / n, mean.im / n), group.len()));
    }
    out
}

fn cmul(a: &[C], b: &[C]) -> Vec<C> {
    let mut out = vec![C::new(0.0, 0.0); a.len() + b.len() - 1];
    for (i, p) in a.iter().enumerate() {
        for (j, q) in b.iter().enumerate() {
            out[i + j] = out[i + j] + *p * *q;
        }
    }
    out
}

/// Solve the complex system A x = b by Gaussian elimination with partial pivoting.
fn csolve(mut a: Vec<Vec<C>>, mut b: Vec<C>) -> Result<Vec<C>> {
    let n = b.len();
    for c in 0..n {
        let piv = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs())).unwrap_or(c);
        if a[piv][c].abs() == 0.0 {
            return Err(Error::msg("residue: the partial-fraction system is singular"));
        }
        a.swap(c, piv);
        b.swap(c, piv);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                let v = a[c][k];
                a[r][k] = a[r][k] - f * v;
            }
            let v = b[c];
            b[r] = b[r] - f * v;
        }
    }
    let mut x = vec![C::new(0.0, 0.0); n];
    for i in (0..n).rev() {
        let s = (i + 1..n).fold(C::new(0.0, 0.0), |s, k| s + a[i][k] * x[k]);
        x[i] = (b[i] - s) / a[i][i];
    }
    Ok(x)
}

type Residues = (Vec<C>, Vec<C>, Vec<f64>);

fn residue(b: &[f64], a: &[f64]) -> Result<Residues> {
    let a: Vec<f64> = a.iter().copied().skip_while(|&c| c == 0.0).collect();
    let b: Vec<f64> = b.iter().copied().skip_while(|&c| c == 0.0).collect();
    if a.is_empty() {
        return Err(Error::msg("residue: the denominator is zero"));
    }
    let lead = a[0];
    let a: Vec<f64> = a.iter().map(|c| c / lead).collect();
    let b: Vec<f64> = b.iter().map(|c| c / lead).collect();
    let n = a.len() - 1;
    let (k, rem) = if b.len() > n {
        let (q, r) = deconv(&b, &a)?;
        (q, r[r.len() - n..].to_vec())
    } else {
        let mut r = vec![0.0; n - b.len()];
        r.extend(&b);
        (vec![], r)
    };
    if n == 0 {
        return Ok((vec![], vec![], k));
    }
    let poles: Vec<C> = crate::control::poly::roots(&a)?.into_iter().map(C::from).collect();
    let groups = group_poles(poles);
    // basis: a(s) / (s - p)^j for each pole and power, as coefficient columns
    let factor = |p: C, m: usize| -> Vec<C> { (0..m).fold(vec![C::new(1.0, 0.0)], |acc, _| cmul(&acc, &[C::new(1.0, 0.0), -p])) };
    let mut cols = Vec::new();
    let (mut rp, mut pp) = (Vec::new(), Vec::new());
    for (g, &(p, m)) in groups.iter().enumerate() {
        let others = groups.iter().enumerate().filter(|(h, _)| *h != g).fold(vec![C::new(1.0, 0.0)], |acc, (_, &(q, mq))| cmul(&acc, &factor(q, mq)));
        for j in 1..=m {
            let basis = cmul(&others, &factor(p, m - j));
            let mut col = vec![C::new(0.0, 0.0); n - basis.len()];
            col.extend(basis);
            cols.push(col);
            pp.push(p);
        }
    }
    let mat: Vec<Vec<C>> = (0..n).map(|r| (0..n).map(|c| cols[c][r]).collect()).collect();
    let x = csolve(mat, rem.iter().map(|&v| C::new(v, 0.0)).collect())?;
    rp.extend(x);
    // a real pole has a real residue; drop the rounding in their imaginary parts
    for (r, p) in rp.iter_mut().zip(&mut pp) {
        if p.im == 0.0 {
            r.im = 0.0;
        }
    }
    Ok((rp, pp, k))
}

fn residue_inverse(a: &[Value]) -> Result<Vec<Value>> {
    let r: Vec<C> = crate::complex::to_pairs(arg(a, 0)?)?.into_iter().map(C::from).collect();
    let p: Vec<C> = crate::complex::to_pairs(arg(a, 1)?)?.into_iter().map(C::from).collect();
    let k = mat(a, 2)?.data;
    if r.len() != p.len() {
        return Err(Error::msg("r and p must have the same length"));
    }
    // multiplicity of each entry: the j-th time a pole appears it belongs to (s - p)^j
    let mut power = vec![0usize; p.len()];
    for i in 0..p.len() {
        let tol = 1e-3 * if p[i].abs() > 0.0 { p[i].abs() } else { 1.0 };
        power[i] = 1 + (0..i).filter(|&j| (p[j] - p[i]).abs() < tol).count();
    }
    // a(s) = Π (s - p) over every listed pole
    let den = p.iter().fold(vec![C::new(1.0, 0.0)], |acc, &q| cmul(&acc, &[C::new(1.0, 0.0), -q]));
    let n = den.len();
    let mut num = vec![C::new(0.0, 0.0); n];
    for i in 0..p.len() {
        // a(s) / (s - p_i)^j: drop j of this pole's factors
        let mut skipped = 0;
        let mut basis = vec![C::new(1.0, 0.0)];
        let tol = 1e-3 * if p[i].abs() > 0.0 { p[i].abs() } else { 1.0 };
        for &q in &p {
            if skipped < power[i] && (q - p[i]).abs() < tol {
                skipped += 1;
                continue;
            }
            basis = cmul(&basis, &[C::new(1.0, 0.0), -q]);
        }
        let off = n - basis.len();
        for (t, c) in basis.iter().enumerate() {
            num[off + t] = num[off + t] + r[i] * *c;
        }
    }
    if !k.is_empty() {
        let kc: Vec<C> = k.iter().map(|&v| C::new(v, 0.0)).collect();
        let kd = cmul(&kc, &den);
        let len = kd.len().max(num.len());
        let mut sum = vec![C::new(0.0, 0.0); len];
        for (t, c) in kd.iter().enumerate() {
            sum[len - kd.len() + t] = sum[len - kd.len() + t] + *c;
        }
        for (t, c) in num.iter().enumerate() {
            sum[len - num.len() + t] = sum[len - num.len() + t] + *c;
        }
        num = sum;
    }
    let row = |v: &[C]| -> Value {
        let scale = v.iter().map(|z| z.abs()).fold(0.0, f64::max).max(1e-300);
        let im: Vec<f64> = v.iter().map(|z| if z.im.abs() <= 1e-10 * scale { 0.0 } else { z.im }).collect();
        complex_val(Matrix::row_vec(v.iter().map(|z| z.re).collect()), Matrix::row_vec(im))
    };
    // drop leading zeros of the numerator, as MATLAB does
    let scale = num.iter().map(|z| z.abs()).fold(0.0, f64::max);
    let first = num.iter().position(|z| z.abs() > 1e-12 * scale).unwrap_or(num.len().saturating_sub(1));
    Ok(vec![row(&num[first..]), row(&den)])
}
