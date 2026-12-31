//! The generalized Schur form beyond `qz` itself: the eigenvector outputs of
//! `[AA, BB, Q, Z, V, W] = qz(A, B)` and `ordqz`, which reorders the form.
//!
//! Both work in complex arithmetic; for a real pencil every number stays real (a product
//! of numbers with zero imaginary parts has a zero imaginary part), so real input gives real
//! output. Eigenvectors come from back substitution on the (quasi-)triangular pencil, block
//! by block, as LAPACK's `xTGEVC`, and are scaled like it: the largest component has
//! |re| + |im| = 1. Reordering swaps adjacent diagonal blocks directly (Kågström): a small
//! generalized Sylvester equation gives the deflating subspaces, and two QR factorizations
//! the unitary transforms; a 2×2 block of BB is then made upper triangular again.

#![allow(clippy::needless_range_loop)]

use crate::error::{Error, Result};
use crate::linalg::CM;
use faer::c64;

fn cz() -> c64 {
    c64::new(0.0, 0.0)
}
fn one() -> c64 {
    c64::new(1.0, 0.0)
}

/// The diagonal blocks (start, size): 2×2 where the real form has a subdiagonal entry.
pub fn blocks(aa: &CM) -> Vec<(usize, usize)> {
    let n = aa.rows;
    let mut out = Vec::new();
    let mut k = 0;
    while k < n {
        let size = if k + 1 < n && aa.at(k + 1, k).norm() != 0.0 { 2 } else { 1 };
        out.push((k, size));
        k += size;
    }
    out
}

/// The generalized eigenvalues of a diagonal block as (alpha, beta), λ = alpha / beta.
fn block_eigs(aa: &CM, bb: &CM, s: usize, z: usize) -> Vec<(c64, c64)> {
    if z == 1 {
        return vec![(aa.at(s, s), bb.at(s, s))];
    }
    let (a11, a12, a21, a22) = (aa.at(s, s), aa.at(s, s + 1), aa.at(s + 1, s), aa.at(s + 1, s + 1));
    let (b11, b12, b21, b22) = (bb.at(s, s), bb.at(s, s + 1), bb.at(s + 1, s), bb.at(s + 1, s + 1));
    // det(A − λB) = c2 λ² + c1 λ + c0
    let c2 = b11 * b22 - b12 * b21;
    let c1 = -(a11 * b22 + a22 * b11 - a12 * b21 - a21 * b12);
    let c0 = a11 * a22 - a12 * a21;
    if c2.norm() == 0.0 {
        let l = if c1.norm() == 0.0 { c64::new(f64::NAN, 0.0) } else { -c0 / c1 };
        return vec![(l, one()), (one(), cz())];
    }
    let disc = (c1 * c1 - c2 * c0 * 4.0).sqrt();
    let mut l1 = (-c1 + disc) / (c2 * 2.0);
    let mut l2 = (-c1 - disc) / (c2 * 2.0);
    // a conjugate pair: the one with the positive imaginary part first, and exact conjugates
    if l1.im < l2.im {
        std::mem::swap(&mut l1, &mut l2);
    }
    if (l1.re - l2.re).abs() <= 1e-14 * l1.norm() && l1.im > 0.0 {
        let re = 0.5 * (l1.re + l2.re);
        let im = 0.5 * (l1.im - l2.im);
        l1 = c64::new(re, im);
        l2 = c64::new(re, -im);
    }
    vec![(l1, one()), (l2, one())]
}

/// All generalized eigenvalues in diagonal order, as (alpha, beta).
pub fn eigenvalues(aa: &CM, bb: &CM) -> Vec<(c64, c64)> {
    blocks(aa).into_iter().flat_map(|(s, z)| block_eigs(aa, bb, s, z)).collect()
}

/// Solve a small dense complex system (Gaussian elimination with partial pivoting).
fn solve(mut k: Vec<Vec<c64>>, mut b: Vec<c64>) -> Option<Vec<c64>> {
    let n = b.len();
    let scale = k.iter().flatten().map(|v| v.norm()).fold(0.0f64, f64::max).max(f64::MIN_POSITIVE);
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| k[i][c].norm().total_cmp(&k[j][c].norm()))?;
        if k[p][c].norm() <= 1e-14 * scale {
            return None;
        }
        k.swap(p, c);
        b.swap(p, c);
        for r in c + 1..n {
            let f = k[r][c] / k[c][c];
            for j in c..n {
                let v = k[c][j];
                k[r][j] -= f * v;
            }
            let v = b[c];
            b[r] -= f * v;
        }
    }
    let mut x = vec![cz(); n];
    for c in (0..n).rev() {
        let mut s = b[c];
        for j in c + 1..n {
            s -= k[c][j] * x[j];
        }
        x[c] = s / k[c][c];
    }
    Some(x)
}

/// A unitary m×m matrix whose first q columns span the columns of the m×q matrix x
/// (Householder QR; real for real x).
fn span_basis(x: &[Vec<c64>], m: usize, q: usize) -> Vec<Vec<c64>> {
    let mut a = x.to_vec();
    let mut u: Vec<Vec<c64>> = (0..m).map(|i| (0..m).map(|j| if i == j { one() } else { cz() }).collect()).collect();
    for j in 0..q {
        let norm = (j..m).map(|r| a[r][j].norm_sqr()).sum::<f64>().sqrt();
        if norm == 0.0 {
            continue;
        }
        let phase = if a[j][j].norm() == 0.0 { one() } else { a[j][j] / a[j][j].norm() };
        let alpha = -phase * norm;
        let mut v = vec![cz(); m];
        v[j] = a[j][j] - alpha;
        for r in j + 1..m {
            v[r] = a[r][j];
        }
        let vv: f64 = v.iter().map(|x| x.norm_sqr()).sum();
        if vv == 0.0 {
            continue;
        }
        // H = I − 2 v vᴴ / vᴴv; a ← H a, u ← u H
        for c in 0..q {
            let d = (0..m).map(|r| v[r].conj() * a[r][c]).fold(cz(), |s, x| s + x) * (2.0 / vv);
            for r in 0..m {
                let vr = v[r];
                a[r][c] -= d * vr;
            }
        }
        for row in u.iter_mut() {
            let d = (0..m).map(|c| row[c] * v[c]).fold(cz(), |s, x| s + x) * (2.0 / vv);
            for c in 0..m {
                row[c] -= d * v[c].conj();
            }
        }
    }
    u
}

/// The working form: Q A Z = AA, Q B Z = BB.
pub struct Form {
    pub aa: CM,
    pub bb: CM,
    pub q: CM,
    pub z: CM,
}

impl Form {
    /// Rows k..k+m of AA, BB and Q ← Gᴴ · rows (G unitary m×m).
    fn left(&mut self, g: &[Vec<c64>], k: usize) {
        let m = g.len();
        let n = self.aa.rows;
        for mat in [&mut self.aa, &mut self.bb, &mut self.q] {
            for c in 0..n {
                let col: Vec<c64> = (0..m).map(|r| mat.at(k + r, c)).collect();
                for i in 0..m {
                    let v = (0..m).map(|r| g[r][i].conj() * col[r]).fold(cz(), |s, x| s + x);
                    mat.set(k + i, c, v);
                }
            }
        }
    }
    /// Columns k..k+m of AA, BB and Z ← columns · G.
    fn right(&mut self, g: &[Vec<c64>], k: usize) {
        let m = g.len();
        let n = self.aa.rows;
        for mat in [&mut self.aa, &mut self.bb, &mut self.z] {
            for r in 0..n {
                let row: Vec<c64> = (0..m).map(|c| mat.at(r, k + c)).collect();
                for j in 0..m {
                    let v = (0..m).map(|c| row[c] * g[c][j]).fold(cz(), |s, x| s + x);
                    mat.set(r, k + j, v);
                }
            }
        }
    }

    /// Swap the adjacent diagonal blocks of sizes p and q at k.
    pub fn swap(&mut self, k: usize, p: usize, q: usize) -> Result<()> {
        let m = p + q;
        let (a, b) = (&self.aa, &self.bb);
        // A11 R − L A22 = −A12, B11 R − L B22 = −B12; unknowns vec(R), vec(L) (p×q each)
        let nu = 2 * p * q;
        let mut kk = vec![vec![cz(); nu]; nu];
        let mut rhs = vec![cz(); nu];
        let ri = |r: usize, j: usize| j * p + r;
        let li = |r: usize, j: usize| p * q + j * p + r;
        for (e, mat) in [a, b].into_iter().enumerate() {
            for j in 0..q {
                for r in 0..p {
                    let row = e * p * q + j * p + r;
                    rhs[row] = -mat.at(k + r, k + p + j);
                    for s in 0..p {
                        kk[row][ri(s, j)] += mat.at(k + r, k + s);
                    }
                    for i in 0..q {
                        kk[row][li(r, i)] -= mat.at(k + p + i, k + p + j);
                    }
                }
            }
        }
        let x = solve(kk, rhs).ok_or_else(|| Error::msg("ordqz: two blocks with the same eigenvalues cannot be swapped"))?;
        let stacked = |off: usize| -> Vec<Vec<c64>> {
            let mut s = vec![vec![cz(); q]; m];
            for j in 0..q {
                for r in 0..p {
                    s[r][j] = x[off + j * p + r];
                }
                s[p + j][j] = one();
            }
            s
        };
        let zr = span_basis(&stacked(0), m, q);
        let ql = span_basis(&stacked(p * q), m, q);
        self.left(&ql, k);
        self.right(&zr, k);
        // exact zeros below the new first block
        for c in k..k + q {
            for r in k + q..k + m {
                self.aa.set(r, c, cz());
                self.bb.set(r, c, cz());
            }
        }
        for (s, z) in [(k, q), (k + q, p)] {
            if z == 2 {
                self.triangular_b(s);
            }
            // below the diagonal of BB nothing is left
            for c in s..s + z {
                for r in c + 1..s + z {
                    if self.bb.at(r, c).norm() <= 1e-15 * self.bb.fro().max(1.0) {
                        self.bb.set(r, c, cz());
                    }
                }
            }
        }
        Ok(())
    }

    /// Make the 2×2 block of BB at s upper triangular with a rotation from the left.
    fn triangular_b(&mut self, s: usize) {
        let (x, y) = (self.bb.at(s, s), self.bb.at(s + 1, s));
        if y.norm() == 0.0 {
            return;
        }
        let r = (x.norm_sqr() + y.norm_sqr()).sqrt();
        // G with Gᴴ [x; y] = [r'; 0]: columns of G are [x; y]/r and its orthogonal complement
        let g = vec![vec![x / r, -y.conj() / r], vec![y / r, x.conj() / r]];
        self.left(&g, s);
        self.bb.set(s + 1, s, cz());
    }
}

/// Selection keys of the eigenvalues: a region name or a vector (logical or cluster numbers).
pub fn keys(eigs: &[(c64, c64)], sel: &crate::value::Value) -> Result<Vec<f64>> {
    let n = eigs.len();
    if let Some(r) = sel.text() {
        let r = r.to_ascii_lowercase();
        let test: fn(c64) -> bool = match r.as_str() {
            "lhp" => |z| z.re < 0.0,
            "rhp" => |z| z.re > 0.0,
            "udi" => |z| z.norm() < 1.0,
            "udo" => |z| z.norm() > 1.0,
            _ => return Err(Error::msg(format!("unknown region \"{r}\"")).hint("use \"lhp\", \"rhp\", \"udi\" or \"udo\", or a logical vector")),
        };
        return Ok(eigs
            .iter()
            .map(|&(a, b)| {
                let l = if b.norm() == 0.0 { c64::new(f64::INFINITY, 0.0) } else { a / b };
                f64::from(u8::from(test(l)))
            })
            .collect());
    }
    let s = sel.to_matrix()?;
    if s.numel() != n {
        return Err(Error::msg(format!("select must have one entry per eigenvalue ({n}), got {}", s.numel())));
    }
    Ok(s.data.to_vec())
}

/// Reorder: blocks with higher keys first, the order within equal keys kept.
pub fn reorder(f: &mut Form, keys: &[f64]) -> Result<()> {
    let bl = blocks(&f.aa);
    let mut list: Vec<(usize, f64)> = bl.iter().map(|&(s, z)| (z, keys[s..s + z].iter().copied().fold(f64::NEG_INFINITY, f64::max))).collect();
    loop {
        let mut swapped = false;
        for i in 0..list.len().saturating_sub(1) {
            if list[i].1 < list[i + 1].1 {
                let start: usize = list[..i].iter().map(|b| b.0).sum();
                f.swap(start, list[i].0, list[i + 1].0)?;
                list.swap(i, i + 1);
                swapped = true;
            }
        }
        if !swapped {
            break;
        }
    }
    Ok(())
}

/// Scale like xTGEVC: the largest component has |re| + |im| = 1.
fn scaled(mut v: Vec<c64>) -> Vec<c64> {
    let big = v.iter().map(|z| z.re.abs() + z.im.abs()).fold(0.0f64, f64::max);
    if big > 0.0 {
        for z in v.iter_mut() {
            *z /= big;
        }
    }
    v
}

/// Right and left generalized eigenvectors (columns) from the form: A V = B V diag(λ) and
/// Wᴴ A = diag(λ) Wᴴ B, in the order of the diagonal.
pub fn eigenvectors(f: &Form) -> (CM, CM) {
    let n = f.aa.rows;
    let bl = blocks(&f.aa);
    let tiny = f64::EPSILON * f.aa.fro().max(f.bb.fro()).max(f64::MIN_POSITIVE);
    let mut v = CM::zeros(n, n);
    let mut w = CM::zeros(n, n);
    let mut col = 0;
    for (bi, &(s, z)) in bl.iter().enumerate() {
        for (alpha, beta) in block_eigs(&f.aa, &f.bb, s, z) {
            // M = β AA − α BB, singular on this block
            let m = |r: usize, c: usize| beta * f.aa.at(r, c) - alpha * f.bb.at(r, c);
            // the null vector within the block
            let null = |rows: [[c64; 2]; 2]| -> [c64; 2] {
                let r0 = rows[0][0].norm() + rows[0][1].norm();
                let r1 = rows[1][0].norm() + rows[1][1].norm();
                let r = if r0 >= r1 { rows[0] } else { rows[1] };
                if r[0].norm() + r[1].norm() == 0.0 {
                    [one(), cz()]
                } else {
                    [-r[1], r[0]]
                }
            };
            // right: back substitution upwards, block by block
            let mut y = vec![cz(); n];
            if z == 1 {
                y[s] = one();
            } else {
                let nv = null([[m(s, s), m(s, s + 1)], [m(s + 1, s), m(s + 1, s + 1)]]);
                y[s] = nv[0];
                y[s + 1] = nv[1];
            }
            for &(t, zt) in bl[..bi].iter().rev() {
                let rhs: Vec<c64> = (t..t + zt).map(|r| -(t + zt..s + z).map(|c| m(r, c) * y[c]).fold(cz(), |a, b| a + b)).collect();
                let mut mat: Vec<Vec<c64>> = (t..t + zt).map(|r| (t..t + zt).map(|c| m(r, c)).collect()).collect();
                let sol = solve(mat.clone(), rhs.clone()).unwrap_or_else(|| {
                    for (i, row) in mat.iter_mut().enumerate() {
                        row[i] += tiny;
                    }
                    solve(mat, rhs).unwrap_or(vec![cz(); zt])
                });
                for (i, val) in sol.into_iter().enumerate() {
                    y[t + i] = val;
                }
            }
            // left: Mᴴ u = 0, forward substitution downwards
            let mh = |r: usize, c: usize| m(c, r).conj();
            let mut u = vec![cz(); n];
            if z == 1 {
                u[s] = one();
            } else {
                let nv = null([[mh(s, s), mh(s, s + 1)], [mh(s + 1, s), mh(s + 1, s + 1)]]);
                u[s] = nv[0];
                u[s + 1] = nv[1];
            }
            for &(t, zt) in &bl[bi + 1..] {
                let rhs: Vec<c64> = (t..t + zt).map(|r| -(s..t).map(|c| mh(r, c) * u[c]).fold(cz(), |a, b| a + b)).collect();
                let mut mat: Vec<Vec<c64>> = (t..t + zt).map(|r| (t..t + zt).map(|c| mh(r, c)).collect()).collect();
                let sol = solve(mat.clone(), rhs.clone()).unwrap_or_else(|| {
                    for (i, row) in mat.iter_mut().enumerate() {
                        row[i] += tiny;
                    }
                    solve(mat, rhs).unwrap_or(vec![cz(); zt])
                });
                for (i, val) in sol.into_iter().enumerate() {
                    u[t + i] = val;
                }
            }
            // V = Z y, W = Qᴴ u
            let vy: Vec<c64> = (0..n).map(|r| (0..n).map(|c| f.z.at(r, c) * y[c]).fold(cz(), |a, b| a + b)).collect();
            let wu: Vec<c64> = (0..n).map(|r| (0..n).map(|c| f.q.at(c, r).conj() * u[c]).fold(cz(), |a, b| a + b)).collect();
            for (r, val) in scaled(vy).into_iter().enumerate() {
                v.set(r, col, val);
            }
            for (r, val) in scaled(wu).into_iter().enumerate() {
                w.set(r, col, val);
            }
            col += 1;
        }
    }
    (v, w)
}

pub fn register(it: &mut crate::interp::Interpreter) {
    use crate::value::Value;
    it.register(
        "ordqz",
        "[AAS, BBS, QS, ZS] = ordqz(AA, BB, Q, Z, select) — reorder the generalized Schur form from [AA, BB, Q, Z] = qz(A, B) so that the eigenvalues picked by select come first: QS*A*ZS = AAS, QS*B*ZS = BBS.\n  select is a logical vector, one entry per eigenvalue (both of a 2×2 block count as selected if either is), a vector of cluster numbers (the highest cluster comes first),\n  or a region of λ = alpha/beta: \"lhp\" (real part < 0), \"rhp\" (> 0), \"udi\" (inside the unit disk), \"udo\" (outside, infinite ones too).\n  A real form (from qz(A, B, \"real\")) stays real; the order within each group is kept.\n  Example: [AA, BB, Q, Z] = qz([1 2; 0 3], eye(2)); [AAS, BBS] = ordqz(AA, BB, Q, Z, [0 1]) gives diag(AAS) ./ diag(BBS) = [3; 1].",
        |_, a, _| {
            if a.len() != 5 {
                return Err(Error::msg("ordqz needs (AA, BB, Q, Z, select)"));
            }
            let m: Vec<CM> = a[..4].iter().map(CM::from_value).collect::<Result<_>>()?;
            let n = m[0].rows;
            if m.iter().any(|x| x.rows != n || x.cols != n) {
                return Err(Error::msg("AA, BB, Q and Z must be square and of the same size"));
            }
            let real = m.iter().all(CM::is_real);
            if !real {
                for x in &m[..2] {
                    for c in 0..n {
                        for r in c + 1..n {
                            if x.at(r, c).norm() != 0.0 {
                                return Err(Error::msg("for complex input, AA and BB must be upper triangular").hint("use [AA, BB, Q, Z] = qz(A, B) (complex by default)"));
                            }
                        }
                    }
                }
            }
            let mut it = m.into_iter();
            let mut f = Form { aa: it.next().expect("AA"), bb: it.next().expect("BB"), q: it.next().expect("Q"), z: it.next().expect("Z") };
            let k = keys(&eigenvalues(&f.aa, &f.bb), &a[4])?;
            reorder(&mut f, &k)?;
            let out = |x: &CM| if real { Value::Num(x.real()) } else { x.to_value() };
            Ok(vec![out(&f.aa), out(&f.bb), out(&f.q), out(&f.z)])
        },
    );
}
