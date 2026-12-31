//! Linear algebra builtins of roadmap phase 1b: triangular parts and block builders, null
//! and range spaces, `rref`, Schur/Hessenberg/QZ forms, pivoted QR, LDL', balancing, and
//! matrix functions. The numerics live in [`crate::linalg`].

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::linalg::{self, MatFun, CM};
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use faer::c64;

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
fn cm(a: &[Value], i: usize) -> Result<CM> {
    CM::from_value(arg(a, i)?)
}
fn real_mat(a: &[Value], i: usize, name: &str) -> Result<Matrix> {
    let v = arg(a, i)?;
    if matches!(v, Value::Complex(_)) {
        return Err(Error::msg(format!("{name} of a complex matrix is not supported yet")));
    }
    v.to_matrix()
}
fn text(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::Str(s)) | Some(Value::Char(s)) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}
fn int_arg(a: &[Value], i: usize, default: i64) -> Result<i64> {
    match a.get(i) {
        None => Ok(default),
        Some(v) => {
            let x = v.as_scalar()?;
            if x.fract() != 0.0 || !x.is_finite() {
                return Err(Error::msg(format!("argument {} must be a whole number", i + 1)));
            }
            Ok(x as i64)
        }
    }
}
fn perm_matrix(perm: &[usize]) -> Matrix {
    // P(:, j) = e_perm(j), so A P = A(:, perm)
    let n = perm.len();
    let mut p = Matrix::zeros(n, n);
    for (j, &i) in perm.iter().enumerate() {
        p.set(i, j, 1.0);
    }
    p
}
fn perm_row(perm: &[usize]) -> Value {
    Value::Num(Matrix::row_vec(perm.iter().map(|&i| i as f64 + 1.0).collect()))
}
fn vals(v: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let mut v = v;
    v.truncate(nargout.max(1));
    Ok(v)
}
fn require_square(m: &CM, name: &str) -> Result<()> {
    if m.rows != m.cols {
        return Err(Error::msg(format!("{name} needs a square matrix, got {}×{}", m.rows, m.cols)));
    }
    if !m.is_finite() {
        return Err(Error::msg(format!("{name} needs a matrix without Inf or NaN")));
    }
    Ok(())
}
fn tri(a: &[Value], upper: bool) -> Result<Vec<Value>> {
    let mut m = cm(a, 0)?;
    let k = int_arg(a, 1, 0)?;
    for c in 0..m.cols {
        for r in 0..m.rows {
            let d = c as i64 - r as i64;
            if (upper && d < k) || (!upper && d > k) {
                m.set(r, c, c64::new(0.0, 0.0));
            }
        }
    }
    Ok(vec![m.to_value()])
}

/// Singular values and full V, with MATLAB's default tolerance max(m, n) * eps * max(s).
fn svd_rank(m: &Matrix, tol: Option<f64>) -> Result<(Matrix, Matrix, usize)> {
    let (u, s, v) = m.svd()?;
    let tol = tol.unwrap_or_else(|| m.rank_tol(&s));
    let r = s.iter().filter(|&&x| x > tol).count();
    Ok((u, v, r))
}
fn columns(m: &Matrix, c0: usize, c1: usize) -> Matrix {
    Matrix::new(m.rows, c1 - c0, m.data[c0 * m.rows..c1 * m.rows].to_vec())
}

/// Reduced row echelon form with partial pivoting; returns (R, pivot columns).
pub fn rref(a: &Matrix, tol: Option<f64>) -> (Matrix, Vec<usize>) {
    let (m, n) = (a.rows, a.cols);
    let mut r = a.clone();
    let inf_norm = (0..m).map(|i| (0..n).map(|j| a.get(i, j).abs()).sum::<f64>()).fold(0.0, f64::max);
    let tol = tol.unwrap_or(m.max(n) as f64 * f64::EPSILON * inf_norm);
    let mut piv = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        let (mut k, mut p) = (i, -1.0);
        for rr in i..m {
            if r.get(rr, j).abs() > p {
                p = r.get(rr, j).abs();
                k = rr;
            }
        }
        if p <= tol {
            for rr in i..m {
                r.set(rr, j, 0.0);
            }
            j += 1;
            continue;
        }
        piv.push(j);
        for c in j..n {
            let t = r.get(i, c);
            r.set(i, c, r.get(k, c));
            r.set(k, c, t);
        }
        let d = r.get(i, j);
        for c in j..n {
            r.set(i, c, r.get(i, c) / d);
        }
        for rr in 0..m {
            if rr == i {
                continue;
            }
            let f = r.get(rr, j);
            if f != 0.0 {
                for c in j..n {
                    r.set(rr, c, r.get(rr, c) - f * r.get(i, c));
                }
            }
        }
        i += 1;
        j += 1;
    }
    (r, piv)
}

fn kron2(a: &CM, b: &CM) -> CM {
    let mut out = CM::zeros(a.rows.saturating_mul(b.rows), a.cols.saturating_mul(b.cols));
    for ac in 0..a.cols {
        for ar in 0..a.rows {
            let x = a.at(ar, ac);
            for bc in 0..b.cols {
                for br in 0..b.rows {
                    out.set(ar * b.rows + br, ac * b.cols + bc, x * b.at(br, bc));
                }
            }
        }
    }
    out
}

fn mat_fun<'a>(f: &Value) -> Option<MatFun<'a>> {
    let name = match f {
        Value::Func(func) => match &**func {
            Function::Named(n) => n.clone(),
            _ => return None,
        },
        Value::Str(s) | Value::Char(s) => s.clone(),
        _ => return None,
    };
    Some(match name.as_str() {
        "exp" => MatFun::Exp,
        "log" => MatFun::Log,
        "sqrt" => MatFun::Sqrt,
        "sin" => MatFun::Sin,
        "cos" => MatFun::Cos,
        "sinh" => MatFun::Sinh,
        "cosh" => MatFun::Cosh,
        _ => return None,
    })
}

pub fn register(it: &mut Interpreter) {
    it.register("triu", "triu(A) — upper triangular part of A; triu(A, k) keeps the k-th diagonal and above (k < 0: below the main one)", |_, a, _| tri(&a, true));
    it.register("tril", "tril(A) — lower triangular part of A; tril(A, k) keeps the k-th diagonal and below (k > 0: above the main one)", |_, a, _| tri(&a, false));
    it.register("blkdiag", "blkdiag(A, B, ...) — block diagonal matrix with A, B, ... on the diagonal", |_, a, _| {
        let ms = a.iter().map(CM::from_value).collect::<Result<Vec<_>>>()?;
        let mut out = CM::zeros(ms.iter().map(|m| m.rows).sum(), ms.iter().map(|m| m.cols).sum());
        let (mut r, mut c) = (0, 0);
        for m in &ms {
            for j in 0..m.cols {
                for i in 0..m.rows {
                    out.set(r + i, c + j, m.at(i, j));
                }
            }
            r += m.rows;
            c += m.cols;
        }
        Ok(vec![out.to_value()])
    });
    it.register("kron", "kron(A, B) — Kronecker product: every A(i,j) * B as a block; kron(A, B, C, ...) chains", |_, a, _| {
        if a.len() < 2 {
            return Err(Error::msg("kron needs at least two matrices"));
        }
        let mut acc = cm(&a, 0)?;
        for i in 1..a.len() {
            acc = kron2(&acc, &cm(&a, i)?);
        }
        Ok(vec![acc.to_value()])
    });
    it.register(
        "null",
        "Z = null(A) — orthonormal basis of the null space (A*Z = 0, Z'*Z = I), from the SVD.\n  null(A, tol) treats singular values up to tol as zero; null(A, \"r\") gives a rational basis from rref.",
        |_, a, _| {
            let m = real_mat(&a, 0, "null")?;
            if text(a.get(1)).as_deref() == Some("r") {
                let (r, piv) = rref(&m, None);
                let n = m.cols;
                let free: Vec<usize> = (0..n).filter(|j| !piv.contains(j)).collect();
                let mut z = Matrix::zeros(n, free.len());
                for (k, &f) in free.iter().enumerate() {
                    z.set(f, k, 1.0);
                    for (i, &p) in piv.iter().enumerate() {
                        z.set(p, k, -r.get(i, f));
                    }
                }
                return Ok(vec![Value::Num(z)]);
            }
            if m.is_empty() {
                return Ok(vec![Value::Num(Matrix::eye(m.cols, m.cols))]);
            }
            let tol = match a.get(1) {
                Some(v) => Some(v.as_scalar()?),
                None => None,
            };
            let (_, v, r) = svd_rank(&m, tol)?;
            Ok(vec![Value::Num(columns(&v, r, m.cols))])
        },
    );
    it.register("orth", "Q = orth(A) — orthonormal basis of the range (column space) of A, from the SVD; orth(A, tol)", |_, a, _| {
        let m = real_mat(&a, 0, "orth")?;
        if m.is_empty() {
            return Ok(vec![Value::Num(Matrix::zeros(m.rows, 0))]);
        }
        let tol = match a.get(1) {
            Some(v) => Some(v.as_scalar()?),
            None => None,
        };
        let (u, _, r) = svd_rank(&m, tol)?;
        Ok(vec![Value::Num(columns(&u, 0, r))])
    });
    it.register(
        "rref",
        "R = rref(A) — reduced row echelon form (Gauss–Jordan with partial pivoting); rref(A, tol);\n  [R, p] = rref(A) also returns the pivot columns, so rank is length(p)",
        |_, a, nargout| {
            let m = real_mat(&a, 0, "rref")?;
            let tol = match a.get(1) {
                Some(v) => Some(v.as_scalar()?),
                None => None,
            };
            let (r, piv) = rref(&m, tol);
            vals(vec![Value::Num(r), perm_row(&piv)], nargout)
        },
    );
    it.register(
        "schur",
        "T = schur(A) — Schur form: A = U*T*U' with U unitary; [U, T] = schur(A).\n  For real A, T is quasi-triangular (2×2 blocks for complex pairs, equal diagonal); schur(A, \"complex\") gives a triangular, complex T.\n  Complex A always gives the complex form.",
        |_, a, nargout| {
            let m = cm(&a, 0)?;
            require_square(&m, "schur")?;
            let complex = match text(a.get(1)).as_deref() {
                None | Some("real") => false,
                Some("complex") => true,
                Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("use \"real\" or \"complex\"")),
            };
            let (u, t) = if m.is_real() && !complex {
                let (u, t) = linalg::schur_real(&m.real())?;
                (CM::from_real(&u), CM::from_real(&t))
            } else {
                linalg::schur_triangular(&m)?
            };
            if nargout >= 2 { Ok(vec![u.to_value(), t.to_value()]) } else { Ok(vec![t.to_value()]) }
        },
    );
    it.register(
        "hess",
        "H = hess(A) — upper Hessenberg form (zero below the first subdiagonal); [P, H] = hess(A) with A = P*H*P'.\n  [AA, BB, Q, Z] = hess(A, B) — generalized form: Q*A*Z = AA (Hessenberg), Q*B*Z = BB (triangular)",
        |_, a, nargout| {
            let m = cm(&a, 0)?;
            if a.len() >= 2 {
                let b = cm(&a, 1)?;
                let (aa, bb, q, z) = linalg::qz(&m, &b, false, false)?;
                return vals(vec![aa.to_value(), bb.to_value(), q.to_value(), z.to_value()], nargout);
            }
            require_square(&m, "hess")?;
            let (p, h) = linalg::hess(&m);
            if nargout >= 2 { Ok(vec![p.to_value(), h.to_value()]) } else { Ok(vec![h.to_value()]) }
        },
    );
    it.register(
        "qz",
        "[AA, BB, Q, Z] = qz(A, B) — generalized Schur (QZ) form: Q*A*Z = AA, Q*B*Z = BB, both upper triangular (complex);\n  the generalized eigenvalues are diag(AA) ./ diag(BB). qz(A, B, \"real\") keeps real A and B real: AA quasi-triangular.\n  [AA, BB, Q, Z, V, W] = qz(A, B) also gives the right and left generalized eigenvectors, in the order of the diagonal: A*V*diag(diag(BB)) = B*V*diag(diag(AA)) and diag(diag(BB))*W'*A = diag(diag(AA))*W'*B; each column is scaled so its largest component has |real| + |imag| = 1.",
        |_, a, nargout| {
            if nargout > 6 {
                return Err(Error::msg("qz gives at most six outputs"));
            }
            let complex = match text(a.get(2)).as_deref() {
                None | Some("complex") => true,
                Some("real") => false,
                Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("use \"complex\" or \"real\"")),
            };
            let (aa, bb, q, z) = linalg::qz(&cm(&a, 0)?, &cm(&a, 1)?, complex, true)?;
            let mut out = vec![aa.to_value(), bb.to_value(), q.to_value(), z.to_value()];
            if nargout > 4 {
                let f = crate::linalg_qz::Form { aa, bb, q, z };
                let (v, w) = crate::linalg_qz::eigenvectors(&f);
                out.push(v.to_value());
                out.push(w.to_value());
            }
            vals(out, nargout)
        },
    );
    it.register(
        "qr",
        "[Q, R] = qr(A) — QR decomposition: A = Q*R, Q square unitary, R upper triangular (same size as A).\n  qr(A, 0) or qr(A, \"econ\") — economy size (Q has min(m, n) columns).\n  [Q, R, P] = qr(A) — column pivoting, A*P = Q*R with abs(diag(R)) decreasing; qr(A, \"vector\") or the economy form give P as a vector, A(:, p) = Q*R.\n  R = qr(A) returns only R.",
        |_, a, nargout| {
            let m = cm(&a, 0)?;
            if !m.is_finite() {
                return Err(Error::msg("qr needs a matrix without Inf or NaN"));
            }
            let (mut econ, mut vector) = (false, false);
            for v in &a[1..] {
                match text(Some(v)).as_deref() {
                    Some("econ") => {
                        econ = true;
                        vector = true;
                    }
                    Some("vector") => vector = true,
                    Some("matrix") => vector = false,
                    Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("use 0, \"econ\", \"vector\" or \"matrix\"")),
                    None if v.as_scalar().ok() == Some(0.0) => {
                        econ = true;
                        vector = true;
                    }
                    None => return Err(Error::msg("the option of qr must be 0, \"econ\", \"vector\" or \"matrix\"")),
                }
            }
            let (q, r, perm) = linalg::qr(&m, nargout >= 3);
            let k = m.rows.min(m.cols);
            let (q, r) = if econ {
                let mut qe = CM::zeros(m.rows, k);
                let mut re = CM::zeros(k, m.cols);
                for c in 0..k {
                    for i in 0..m.rows {
                        qe.set(i, c, q.at(i, c));
                    }
                }
                for c in 0..m.cols {
                    for i in 0..k {
                        re.set(i, c, r.at(i, c));
                    }
                }
                (qe, re)
            } else {
                (q, r)
            };
            match nargout {
                0 | 1 => Ok(vec![r.to_value()]),
                2 => Ok(vec![q.to_value(), r.to_value()]),
                _ => Ok(vec![q.to_value(), r.to_value(), if vector { perm_row(&perm) } else { Value::Num(perm_matrix(&perm)) }]),
            }
        },
    );
    it.register(
        "ldl",
        "[L, D, P] = ldl(A) — LDL' factorization of a symmetric (possibly indefinite) matrix: P'*A*P = L*D*L', L unit lower triangular,\n  D block diagonal with 1×1 and 2×2 blocks (Bunch–Kaufman pivoting). [L, D] = ldl(A) gives A = L*D*L' with L permuted;\n  [L, D, p] = ldl(A, \"vector\") gives p with A(p, p) = L*D*L'. Only the lower triangle of A is used.",
        |_, a, nargout| {
            let m = real_mat(&a, 0, "ldl")?;
            let vector = match text(a.get(1)).as_deref() {
                None | Some("lower") | Some("matrix") => false,
                Some("vector") => true,
                Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("use \"vector\" or \"matrix\"")),
            };
            let (l, d, perm) = linalg::ldl(&m)?;
            if nargout >= 3 {
                let p = if vector { perm_row(&perm) } else { Value::Num(perm_matrix(&perm)) };
                return Ok(vec![Value::Num(l), Value::Num(d), p]);
            }
            let pl = perm_matrix(&perm).matmul(&l)?;
            vals(vec![Value::Num(pl), Value::Num(d)], nargout)
        },
    );
    it.register(
        "balance",
        "B = balance(A) — balanced matrix with the same eigenvalues and rows and columns of similar norm (scaling by powers of 2, as LAPACK's dgebal).\n  [T, B] = balance(A) with B = T\\A*T; [s, p, B] = balance(A) gives the scaling and permutation vectors.\n  balance(A, \"noperm\") scales without permuting.",
        |_, a, nargout| {
            let m = real_mat(&a, 0, "balance")?;
            let permute = match text(a.get(1)).as_deref() {
                None => true,
                Some("noperm") => false,
                Some(o) => return Err(Error::msg(format!("unknown option \"{o}\"")).hint("the only option is \"noperm\"")),
            };
            let (b, scale, perm) = linalg::balance(&m, permute)?;
            match nargout {
                0 | 1 => Ok(vec![Value::Num(b)]),
                2 => {
                    // T = P * diag(scale in permuted order)
                    let n = perm.len();
                    let mut t = Matrix::zeros(n, n);
                    for (j, &i) in perm.iter().enumerate() {
                        t.set(i, j, scale[i]);
                    }
                    Ok(vec![Value::Num(t), Value::Num(b)])
                }
                _ => {
                    let mut inv = vec![0; perm.len()];
                    for (j, &i) in perm.iter().enumerate() {
                        inv[i] = j;
                    }
                    Ok(vec![Value::Num(Matrix::col_vec(scale)), Value::Num(Matrix::col_vec(inv.iter().map(|&i| i as f64 + 1.0).collect())), Value::Num(b)])
                }
            }
        },
    );
    it.register("sqrtm", "X = sqrtm(A) — principal matrix square root, X*X = A (Schur method; complex where A has negative eigenvalues)", |_, a, _| {
        Ok(vec![linalg::sqrtm(&cm(&a, 0)?)?.to_value()])
    });
    it.register("logm", "L = logm(A) — principal matrix logarithm, expm(L) = A (Schur method with inverse scaling and squaring)", |_, a, _| {
        Ok(vec![linalg::logm(&cm(&a, 0)?)?.to_value()])
    });
    it.register(
        "funm",
        "F = funm(A, f) — matrix function f(A) by the Schur–Parlett method, e.g. funm(A, @cos).\n  @exp, @log, @sqrt, @sin, @cos, @sinh, @cosh are built in. Another f is called as f(x) for values and f(x, k) for\n  the k-th derivative, which it needs when eigenvalues are close together (as in MATLAB). [F, exitflag] = funm(...) also gives 0.",
        |it, a, nargout| {
            let m = cm(&a, 0)?;
            let f = arg(&a, 1)?.clone();
            let out = match mat_fun(&f) {
                Some(mut mf) => linalg::funm(&m, &mut mf)?,
                None => {
                    if !matches!(f, Value::Func(_) | Value::Str(_) | Value::Char(_)) {
                        return Err(Error::msg("the second argument of funm must be a function, e.g. @cos"));
                    }
                    let mut call = |x: c64, k: usize| -> Result<c64> {
                        let z = crate::complex::complex_val(Matrix::scalar(x.re), Matrix::scalar(x.im));
                        let args = if k == 0 { vec![z] } else { vec![z, Value::scalar(k as f64)] };
                        let r = match &f {
                            Value::Func(func) => it.call_function(func, args, 1)?,
                            Value::Str(n) | Value::Char(n) => it.call_named(n, args, 1)?,
                            _ => unreachable!(),
                        };
                        let v = r.into_iter().next().ok_or_else(|| Error::msg("the function given to funm returned nothing"))?;
                        let (re, im) = crate::complex::parts(&v)?;
                        if re.numel() != 1 {
                            return Err(Error::msg("the function given to funm must return one value per value"));
                        }
                        Ok(c64::new(re.data[0], im.data[0]))
                    };
                    linalg::funm(&m, &mut MatFun::Call(&mut call))?
                }
            };
            vals(vec![out.to_value(), Value::scalar(0.0)], nargout)
        },
    );
    it.register(
        "givens",
        "G = givens(x, y) — 2×2 plane rotation with G*[x; y] = [r; 0]; [G, v] = givens(x, y) also returns v = G*[x; y]",
        |_, a, nargout| {
            let get = |i: usize| -> Result<c64> {
                let (re, im) = crate::complex::parts(arg(&a, i)?)?;
                if re.numel() != 1 {
                    return Err(Error::msg("givens needs two scalars"));
                }
                Ok(c64::new(re.data[0], im.data[0]))
            };
            let (x, y) = (get(0)?, get(1)?);
            let zero = c64::new(0.0, 0.0);
            let (c, s) = if y == zero {
                (1.0, zero)
            } else if x == zero {
                (0.0, c64::new(1.0, 0.0))
            } else {
                let ax = x.norm();
                let nrm = ax.hypot(y.norm());
                (ax / nrm, x / ax * (y.conj() / nrm))
            };
            let mut g = CM::zeros(2, 2);
            g.set(0, 0, c64::new(c, 0.0));
            g.set(0, 1, s);
            g.set(1, 0, -s.conj());
            g.set(1, 1, c64::new(c, 0.0));
            let mut v = CM::zeros(2, 1);
            v.set(0, 0, x * c + s * y);
            v.set(1, 0, -s.conj() * x + y * c);
            vals(vec![g.to_value(), v.to_value()], nargout)
        },
    );
    it.register("subspace", "theta = subspace(A, B) — angle in radians between the column spaces of A and B", |_, a, _| {
        let (ma, mb) = (real_mat(&a, 0, "subspace")?, real_mat(&a, 1, "subspace")?);
        if ma.rows != mb.rows {
            return Err(Error::msg("A and B must have the same number of rows"));
        }
        let basis = |m: &Matrix| -> Result<Matrix> {
            if m.is_empty() {
                return Ok(Matrix::zeros(m.rows, 0));
            }
            let (u, _, r) = svd_rank(m, None)?;
            Ok(columns(&u, 0, r))
        };
        let (mut qa, mut qb) = (basis(&ma)?, basis(&mb)?);
        if qa.cols < qb.cols {
            std::mem::swap(&mut qa, &mut qb);
        }
        // B - A (A' B)
        let proj = qa.matmul(&qa.transpose().matmul(&qb)?)?;
        let rest = qb.zip(&proj, "-", |x, y| x - y)?;
        let nrm = if rest.is_empty() { 0.0 } else { rest.singular_values()?.first().copied().unwrap_or(0.0) };
        Ok(vec![Value::scalar(nrm.min(1.0).asin())])
    });

    register_solvers_and_builders(it);
}

/// Nonnegative least squares (Lawson–Hanson): min ||C x - d|| with x >= 0.
pub fn lsqnonneg(c: &Matrix, d: &Matrix) -> Result<Matrix> {
    let n = c.cols;
    let norm1 = (0..n).map(|j| (0..c.rows).map(|i| c.get(i, j).abs()).sum::<f64>()).fold(0.0, f64::max);
    let tol = 10.0 * f64::EPSILON * norm1 * c.rows.max(n) as f64;
    let mut x = vec![0.0; n];
    let mut passive = vec![false; n];
    let grad = |x: &[f64]| -> Result<Vec<f64>> {
        let r = d.zip(&c.matmul(&Matrix::col_vec(x.to_vec()))?, "-", |p, q| p - q)?;
        Ok(c.transpose().matmul(&r)?.data.to_vec())
    };
    let solve_passive = |passive: &[bool]| -> Result<Vec<f64>> {
        let idx: Vec<usize> = (0..n).filter(|&j| passive[j]).collect();
        let mut sub = Matrix::zeros(c.rows, idx.len());
        for (k, &j) in idx.iter().enumerate() {
            for i in 0..c.rows {
                sub.set(i, k, c.get(i, j));
            }
        }
        let zp = sub.solve(d)?;
        let mut z = vec![0.0; n];
        for (k, &j) in idx.iter().enumerate() {
            z[j] = zp.data[k];
        }
        Ok(z)
    };
    let mut outer = 0;
    loop {
        let w = grad(&x)?;
        let best = (0..n).filter(|&j| !passive[j] && w[j] > tol).max_by(|&a, &b| w[a].total_cmp(&w[b]));
        let Some(t) = best else { break };
        outer += 1;
        if outer > 3 * n + 10 {
            break;
        }
        passive[t] = true;
        loop {
            let z = solve_passive(&passive)?;
            if (0..n).filter(|&j| passive[j]).all(|j| z[j] > 0.0) {
                x = z;
                break;
            }
            let mut alpha = f64::INFINITY;
            for j in 0..n {
                if passive[j] && z[j] <= 0.0 {
                    alpha = alpha.min(x[j] / (x[j] - z[j]));
                }
            }
            for j in 0..n {
                x[j] += alpha * (z[j] - x[j]);
                if passive[j] && x[j].abs() <= tol {
                    passive[j] = false;
                    x[j] = 0.0;
                }
            }
        }
    }
    Ok(Matrix::col_vec(x))
}

fn vector(a: &[Value], i: usize, name: &str) -> Result<CM> {
    let m = cm(a, i)?;
    if m.rows != 1 && m.cols != 1 && !(m.rows == 0 || m.cols == 0) {
        return Err(Error::msg(format!("{name} needs vectors")));
    }
    Ok(m)
}

fn magic(n: usize) -> Matrix {
    let mut m = Matrix::zeros(n, n);
    if n == 0 {
        return m;
    }
    if n % 2 == 1 {
        for i in 1..=n {
            for j in 1..=n {
                let a = (i + j + n - (n + 3) / 2) % n;
                let b = (i + 2 * j - 2) % n;
                m.set(i - 1, j - 1, (n * a + b + 1) as f64);
            }
        }
    } else if n.is_multiple_of(4) {
        for i in 1..=n {
            for j in 1..=n {
                let v = ((i - 1) * n + j) as f64;
                let keep = (i % 4) / 2 == (j % 4) / 2;
                m.set(i - 1, j - 1, if keep { (n * n + 1) as f64 - v } else { v });
            }
        }
    } else {
        let p = n / 2;
        let q = magic(p);
        let pp = (p * p) as f64;
        for i in 0..p {
            for j in 0..p {
                let v = q.get(i, j);
                m.set(i, j, v);
                m.set(i, j + p, v + 2.0 * pp);
                m.set(i + p, j, v + 3.0 * pp);
                m.set(i + p, j + p, v + pp);
            }
        }
        let k = (n - 2) / 4;
        let swap_rows = |m: &mut Matrix, i: usize, j: usize| {
            let t = m.get(i, j);
            m.set(i, j, m.get(i + p, j));
            m.set(i + p, j, t);
        };
        let mut cols: Vec<usize> = (0..k).collect();
        cols.extend(n - k + 1..n);
        for &j in &cols {
            for i in 0..p {
                swap_rows(&mut m, i, j);
            }
        }
        // columns 1 and k + 1 (1-based) of row k + 1; once when they coincide (n = 2)
        swap_rows(&mut m, k, 0);
        if k > 0 {
            swap_rows(&mut m, k, k);
        }
    }
    m
}

fn register_solvers_and_builders(it: &mut Interpreter) {
    it.register(
        "sylvester",
        "X = sylvester(A, B, C) — solves the Sylvester equation A*X + X*B = C (Bartels–Stewart; complex matrices too)",
        |_, a, _| Ok(vec![linalg::sylvester(&cm(&a, 0)?, &cm(&a, 1)?, &cm(&a, 2)?)?.to_value()]),
    );
    it.register(
        "linsolve",
        "X = linsolve(A, B) — solves A*X = B (least squares for a tall A), as A\\B; linsolve(A, B, opts) with opts.TRANSA = true solves A'*X = B.\n  [X, r] = linsolve(A, B) also gives the reciprocal condition number of a square A (the rank otherwise)",
        |_, a, nargout| {
            let mut m = real_mat(&a, 0, "linsolve")?;
            let b = real_mat(&a, 1, "linsolve")?;
            if let Some(o) = a.get(2) {
                let Value::Struct(s) = o else { return Err(Error::msg("the options of linsolve must be a struct, e.g. struct(\"TRANSA\", true)")) };
                if let Some(t) = s.get(0, "TRANSA") {
                    if t.as_scalar()? != 0.0 {
                        m = m.transpose();
                    }
                }
            }
            if m.rows != b.rows {
                return Err(Error::msg(format!("A has {} rows but B has {}", m.rows, b.rows)));
            }
            let x = m.solve(&b)?;
            let r = if m.rows == m.cols {
                let n1 = |x: &Matrix| (0..x.cols).map(|c| (0..x.rows).map(|r| x.get(r, c).abs()).sum::<f64>()).fold(0.0, f64::max);
                m.inv().map(|i| 1.0 / (n1(&m) * n1(&i))).unwrap_or(0.0)
            } else {
                let s = m.singular_values()?;
                s.iter().filter(|&&v| v > m.rank_tol(&s)).count() as f64
            };
            vals(vec![Value::Num(x), Value::scalar(r)], nargout)
        },
    );
    it.register(
        "lsqminnorm",
        "X = lsqminnorm(A, B) — minimum-norm least-squares solution of A*X = B (also for rank-deficient A); lsqminnorm(A, B, tol) sets the rank tolerance",
        |_, a, _| {
            let m = real_mat(&a, 0, "lsqminnorm")?;
            let b = real_mat(&a, 1, "lsqminnorm")?;
            if m.rows != b.rows {
                return Err(Error::msg(format!("A has {} rows but B has {}", m.rows, b.rows)));
            }
            if m.is_empty() {
                return Ok(vec![Value::Num(Matrix::zeros(m.cols, b.cols))]);
            }
            let (u, s, v) = m.svd()?;
            let tol = match a.get(2) {
                Some(t) => t.as_scalar()?,
                None => m.rank_tol(&s),
            };
            let mut x = Matrix::zeros(m.cols, b.cols);
            for (k, &sk) in s.iter().enumerate() {
                if sk <= tol {
                    continue;
                }
                for c in 0..b.cols {
                    let coef = (0..m.rows).map(|i| u.get(i, k) * b.get(i, c)).sum::<f64>() / sk;
                    for r in 0..m.cols {
                        x.set(r, c, x.get(r, c) + coef * v.get(r, k));
                    }
                }
            }
            Ok(vec![Value::Num(x)])
        },
    );
    it.register(
        "lsqnonneg",
        "x = lsqnonneg(C, d) — nonnegative least squares: minimizes norm(C*x - d) with x >= 0 (Lawson–Hanson).\n  [x, resnorm, residual, exitflag] = lsqnonneg(C, d) also gives norm(C*x - d)^2, d - C*x and 1",
        |_, a, nargout| {
            let c = real_mat(&a, 0, "lsqnonneg")?;
            let d = real_mat(&a, 1, "lsqnonneg")?;
            if d.cols != 1 || d.rows != c.rows {
                return Err(Error::msg(format!("d must be a column with {} rows", c.rows)));
            }
            let x = lsqnonneg(&c, &d)?;
            let r = d.zip(&c.matmul(&x)?, "-", |p, q| p - q)?;
            let rn = r.data.iter().map(|v| v * v).sum::<f64>();
            vals(vec![Value::Num(x), Value::scalar(rn), Value::Num(r), Value::scalar(1.0)], nargout)
        },
    );
    it.register(
        "toeplitz",
        "T = toeplitz(c, r) — Toeplitz matrix with first column c and first row r (c(1) wins on the diagonal);\n  toeplitz(r) — symmetric (Hermitian for complex r) with first row r",
        |_, a, _| {
            let (col, row) = if a.len() >= 2 {
                (vector(&a, 0, "toeplitz")?, vector(&a, 1, "toeplitz")?)
            } else {
                let r = vector(&a, 0, "toeplitz")?;
                let mut c = r.clone();
                for z in c.d.iter_mut() {
                    *z = z.conj();
                }
                if let (Some(c0), Some(r0)) = (c.d.first_mut(), r.d.first()) {
                    *c0 = *r0;
                }
                (c, r)
            };
            let (m, n) = (col.d.len(), row.d.len());
            let mut t = CM::zeros(m, n);
            for j in 0..n {
                for i in 0..m {
                    t.set(i, j, if i >= j { col.d[i - j] } else { row.d[j - i] });
                }
            }
            Ok(vec![t.to_value()])
        },
    );
    it.register(
        "hankel",
        "H = hankel(c) — Hankel matrix with first column c, zero below the anti-diagonal; hankel(c, r) — last row r (c(end) wins)",
        |_, a, _| {
            let col = vector(&a, 0, "hankel")?;
            let m = col.d.len();
            let row = if a.len() >= 2 { vector(&a, 1, "hankel")? } else { CM::zeros(1, m) };
            let n = row.d.len();
            let mut h = CM::zeros(m, n);
            for j in 0..n {
                for i in 0..m {
                    let k = i + j;
                    h.set(i, j, if k < m { col.d[k] } else { row.d[k + 1 - m] });
                }
            }
            Ok(vec![h.to_value()])
        },
    );
    it.register("vander", "V = vander(v) — Vandermonde matrix: V(i, j) = v(i)^(n - j), so V*p evaluates polynomial p at v", |_, a, _| {
        let v = vector(&a, 0, "vander")?;
        let n = v.d.len();
        let mut out = CM::zeros(n, n);
        for (i, &x) in v.d.iter().enumerate() {
            let mut p = c64::new(1.0, 0.0);
            for j in (0..n).rev() {
                out.set(i, j, p);
                p *= x;
            }
        }
        Ok(vec![out.to_value()])
    });
    it.register("compan", "A = compan(p) — companion matrix of polynomial p (highest power first); eig(A) = roots(p)", |_, a, _| {
        let p = vector(&a, 0, "compan")?;
        if p.d.is_empty() || p.d[0] == c64::new(0.0, 0.0) {
            return Err(Error::msg("compan needs a vector whose first coefficient is not zero"));
        }
        let n = p.d.len() - 1;
        let mut out = CM::zeros(n, n);
        for j in 0..n {
            out.set(0, j, -p.d[j + 1] / p.d[0]);
        }
        for i in 1..n {
            out.set(i, i - 1, c64::new(1.0, 0.0));
        }
        Ok(vec![out.to_value()])
    });
    it.register("hilb", "H = hilb(n) — n×n Hilbert matrix, H(i, j) = 1/(i + j - 1): a classic ill-conditioned test matrix", |_, a, _| {
        let n = arg(&a, 0)?.as_scalar()?;
        if n < 0.0 || n.fract() != 0.0 {
            return Err(Error::msg("hilb needs a non-negative whole number"));
        }
        let n = n as usize;
        let mut h = Matrix::zeros(n, n);
        for j in 0..n {
            for i in 0..n {
                h.set(i, j, 1.0 / (i + j + 1) as f64);
            }
        }
        Ok(vec![Value::Num(h)])
    });
    it.register(
        "pascal",
        "P = pascal(n) — n×n Pascal matrix, P(i, j) = nchoosek(i + j - 2, j - 1): symmetric and positive definite, det(P) = 1.\n  pascal(n, 1): its lower-triangular Cholesky factor with alternating column signs (P*P = I); pascal(n, 2): that factor turned\n  (rot90(pascal(n, 1), 3), negated for even n), a cube root of the identity",
        |_, a, _| {
            let n = arg(&a, 0)?.as_scalar()?;
            if n < 0.0 || n.fract() != 0.0 {
                return Err(Error::msg("pascal needs a non-negative whole number"));
            }
            let k = match a.get(1) {
                Some(v) => v.as_scalar()?,
                None => 0.0,
            };
            if ![0.0, 1.0, 2.0].contains(&k) {
                return Err(Error::msg("the second argument of pascal is 0, 1 or 2"));
            }
            let n = n as usize;
            let mut p = Matrix::zeros(n, n);
            if k == 0.0 {
                // each entry is the sum of the one above and the one to the left
                for i in 0..n {
                    for j in 0..n {
                        let v = if i == 0 || j == 0 { 1.0 } else { p.get(i - 1, j) + p.get(i, j - 1) };
                        p.set(i, j, v);
                    }
                }
                return Ok(vec![Value::Num(p)]);
            }
            // L(i, j) = (-1)^j * nchoosek(i, j), from Pascal's rule
            for i in 0..n {
                p.set(i, 0, 1.0);
                for j in 1..=i {
                    let v = if j == i { if j.is_multiple_of(2) { 1.0 } else { -1.0 } } else { p.get(i - 1, j) - p.get(i - 1, j - 1) };
                    p.set(i, j, v);
                }
            }
            if k == 2.0 {
                // rot90(L, 3): out(i, j) = L(n - 1 - j, i)
                let mut r = Matrix::zeros(n, n);
                let sign = if n.is_multiple_of(2) { -1.0 } else { 1.0 };
                for i in 0..n {
                    for j in 0..n {
                        r.set(i, j, sign * p.get(n - 1 - j, i));
                    }
                }
                p = r;
            }
            Ok(vec![Value::Num(p)])
        },
    );
    it.register("magic", "M = magic(n) — n×n magic square: rows, columns and both diagonals sum to n*(n^2 + 1)/2 (n >= 3)", |_, a, _| {
        let n = arg(&a, 0)?.as_scalar()?;
        if n < 0.0 || n.fract() != 0.0 {
            return Err(Error::msg("magic needs a non-negative whole number"));
        }
        Ok(vec![Value::Num(magic(n as usize))])
    });
    it.register(
        "circshift",
        "B = circshift(A, k) — shift elements circularly by k positions (along the first dimension that is not 1);\n  circshift(A, k, dim) along dimension dim; circshift(A, [r c ...]) shifts along dimension 1 by r, dimension 2 by c, and so on (N-D arrays too)",
        |_, a, _| {
            let v = arg(&a, 0)?;
            let logical = matches!(v, Value::Bool(_));
            let m = v.to_matrix()?;
            let k = arg(&a, 1)?.to_matrix()?;
            if k.data.iter().any(|x| x.fract() != 0.0) {
                return Err(Error::msg("the shift must be whole numbers"));
            }
            let mut dims = m.dims();
            let mut shift = vec![0i64; dims.len()];
            match (a.get(2), k.numel()) {
                (Some(d), 1) => {
                    let d = d.as_scalar()?;
                    if d < 1.0 || d.fract() != 0.0 {
                        return Err(Error::msg("the dimension must be a positive whole number"));
                    }
                    let d = d as usize - 1;
                    if d < shift.len() {
                        shift[d] = k.data[0] as i64;
                    }
                }
                (None, 1) => shift[crate::nd::default_dim(&m)] = k.data[0] as i64,
                (None, _) => {
                    for (i, &x) in k.data.iter().enumerate() {
                        if i < shift.len() {
                            shift[i] = x as i64;
                        }
                    }
                }
                _ => return Err(Error::msg("with a dimension, the shift must be one number")),
            }
            dims.truncate(shift.len());
            let total = m.numel();
            let mut out = vec![0.0; total];
            let mut ctr = vec![0usize; dims.len()];
            for &x in &m.data {
                let mut pos = 0;
                let mut stride = 1;
                for (d, &n) in dims.iter().enumerate() {
                    pos += ((ctr[d] as i64 + shift[d]).rem_euclid(n.max(1) as i64)) as usize * stride;
                    stride *= n;
                }
                out[pos] = x;
                for d in 0..dims.len() {
                    ctr[d] += 1;
                    if ctr[d] < dims[d] {
                        break;
                    }
                    ctr[d] = 0;
                }
            }
            let out = m.same_shape(out);
            Ok(vec![if logical { Value::Bool(out) } else { Value::Num(out) }])
        },
    );
}
