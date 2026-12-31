//! Sparse builtins: construction (`sparse`, `speye`, `spdiags`, `sprand`, `numgrid`,
//! `delsq`, `gallery`), queries (`nnz`, `issparse`, `find`, `nonzeros`), conversion
//! (`full`), incomplete factorizations (`ichol`, `ilu`), and sparse-aware versions of
//! `kron`, `diag`, `tril`, `triu`, `sum`, `abs` and `transpose`. Also indexing and indexed
//! assignment on sparse values (called from the interpreter).

use super::{of_value, value, SparseMatrix};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::nd::Idx;
use crate::value::Value;
use std::collections::HashMap;
use std::rc::Rc;

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn size_arg(a: &[Value], i: usize, name: &str) -> Result<usize> {
    let x = arg(a, i)?.as_scalar()?;
    if x < 0.0 || x.fract() != 0.0 || !x.is_finite() {
        return Err(Error::msg(format!("{name}: sizes must be non-negative whole numbers, got {}", crate::value::fmt_num(x))));
    }
    crate::alloc::numel(&[x.min(1e19) as usize])?;
    Ok(x as usize)
}

fn one(v: Value) -> Result<Vec<Value>> {
    Ok(vec![v])
}

/// Is any argument sparse?
fn any_sparse(a: &[Value]) -> bool {
    a.iter().any(|v| matches!(v, Value::Sparse(_)))
}

/// Replace a builtin by `f`, which answers for sparse arguments and returns None to
/// hand everything else to the original.
fn wrap(it: &mut Interpreter, name: &'static str, f: impl Fn(&mut Interpreter, &[Value], usize) -> Option<Result<Vec<Value>>> + 'static) {
    let Some(orig) = it.builtin_fn(name) else { return };
    let help = it.builtin_help(name).unwrap_or("");
    it.register(name, help, move |it, a, nargout| match f(it, &a, nargout) {
        Some(r) => r,
        None => orig(it, a, nargout),
    });
}

pub fn register(it: &mut Interpreter) {
    super::iterative::register(it);
    super::eigs::register(it);
    it.register(
        "sparse",
        "S = sparse(A) — sparse form of a full matrix (only the non-zeros are stored).\n  sparse(m, n) — an m×n all-zero sparse matrix; sparse(i, j, v) / sparse(i, j, v, m, n) — S(i(k), j(k)) = v(k), duplicates summed.\n  Sparse matrices keep their form through + - * .* \\ ' kron and indexing; \\ uses a sparse Cholesky, LU or QR factorization.",
        |_, a, _| match a.len() {
            1 => one(value((*of_value(&a[0])?).clone())),
            2 => one(value(SparseMatrix::zeros(size_arg(&a, 0, "sparse")?, size_arg(&a, 1, "sparse")?))),
            3 | 5 | 6 => {
                let (i, j, v) = (a[0].to_matrix()?, a[1].to_matrix()?, a[2].to_matrix()?);
                let n = i.numel().max(j.numel()).max(v.numel());
                let pick = |m: &Matrix, k: usize| if m.numel() == 1 { m.data[0] } else { m.data[k] };
                for (m, what) in [(&i, "i"), (&j, "j"), (&v, "v")] {
                    if m.numel() != 1 && m.numel() != n {
                        return Err(Error::msg(format!("sparse(i, j, v): {what} has {} elements, expected {n} (or a scalar)", m.numel())));
                    }
                }
                let mut trip = Vec::with_capacity(n);
                let (mut mr, mut mc) = (0usize, 0usize);
                for k in 0..n {
                    let (r, c) = (pick(&i, k), pick(&j, k));
                    if r < 1.0 || c < 1.0 || r.fract() != 0.0 || c.fract() != 0.0 {
                        return Err(Error::msg(format!("sparse(i, j, v): index ({}, {}) is invalid", crate::value::fmt_num(r), crate::value::fmt_num(c))).hint("indices start at 1 and must be whole numbers"));
                    }
                    let (r, c) = (r as usize - 1, c as usize - 1);
                    mr = mr.max(r + 1);
                    mc = mc.max(c + 1);
                    trip.push((r, c, pick(&v, k)));
                }
                let (rows, cols) = if a.len() >= 5 { (size_arg(&a, 3, "sparse")?, size_arg(&a, 4, "sparse")?) } else { (mr, mc) };
                if mr > rows || mc > cols {
                    return Err(Error::msg(format!("sparse(i, j, v, m, n): an index lies outside the {rows}×{cols} matrix")));
                }
                one(value(SparseMatrix::from_triplets(rows, cols, &trip)))
            }
            _ => Err(Error::msg("sparse takes 1, 2, 3, 5 or 6 arguments").hint("sparse(A), sparse(m, n), sparse(i, j, v) or sparse(i, j, v, m, n)")),
        },
    );
    it.register("spalloc", "S = spalloc(m, n, nz) — an m×n all-zero sparse matrix (room for nz non-zeros)", |_, a, _| {
        one(value(SparseMatrix::zeros(size_arg(&a, 0, "spalloc")?, size_arg(&a, 1, "spalloc")?)))
    });
    it.register("full", "A = full(S) — the full (dense) matrix of a sparse one; other values are returned unchanged", |_, a, _| {
        Ok(vec![super::full_value(arg(&a, 0)?)])
    });
    it.register("issparse", "issparse(A) — true for a sparse matrix", |_, a, _| one(Value::boolean(matches!(arg(&a, 0)?, Value::Sparse(_)))));
    it.register("nnz", "nnz(A) — number of non-zero elements (of a sparse or full matrix)", |_, a, _| {
        one(Value::scalar(match arg(&a, 0)? {
            Value::Sparse(s) => s.nnz(),
            v => {
                let (re, im) = crate::complex::parts(v)?;
                re.data.iter().zip(&im.data).filter(|&(&x, &y)| x != 0.0 || y != 0.0).count()
            }
        } as f64))
    });
    it.register("nzmax", "nzmax(S) — storage allocated for non-zeros (equal to nnz here)", |_, a, _| {
        one(Value::scalar(match arg(&a, 0)? {
            Value::Sparse(s) => s.nnz().max(1),
            v => v.to_matrix()?.numel(),
        } as f64))
    });
    it.register("nonzeros", "v = nonzeros(A) — the non-zero values as a column, column by column", |_, a, _| {
        let s = of_value(arg(&a, 0)?)?;
        one(Value::Num(Matrix::col_vec(s.vals.clone())))
    });
    it.register("spones", "spones(S) — ones where S has non-zeros (sparse)", |_, a, _| one(value(of_value(arg(&a, 0)?)?.map_nz(|_| 1.0))));
    it.register("spfun", "spfun(f, S) — apply f to the non-zeros of S only, e.g. spfun(@exp, S) keeps the zeros", |it, a, _| {
        let f = crate::optim::func_arg(&a, 0, "the function")?;
        let s = of_value(arg(&a, 1)?)?;
        let out = it.call_function(&f, vec![Value::Num(Matrix::col_vec(s.vals.clone()))], 1)?;
        let v = out.into_iter().next().ok_or_else(|| Error::msg("spfun: the function returned nothing"))?.to_matrix()?;
        if v.numel() != s.nnz() {
            return Err(Error::msg("spfun: the function must return one value per non-zero").hint("use an element-wise function, e.g. @(x) x.^2"));
        }
        let mut t = (*s).clone();
        t.vals = v.data.to_vec();
        let trip = t.triplets();
        one(value(SparseMatrix::from_triplets(s.rows, s.cols, &trip)))
    });
    it.register("speye", "S = speye(n) — n×n sparse identity; speye(m, n) or speye([m n]) — m×n", |_, a, _| {
        let (m, n) = match a.len() {
            0 => (1, 1),
            1 => {
                let d = a[0].to_matrix()?;
                if d.numel() == 2 { (d.data[0] as usize, d.data[1] as usize) } else { let n = size_arg(&a, 0, "speye")?; (n, n) }
            }
            _ => (size_arg(&a, 0, "speye")?, size_arg(&a, 1, "speye")?),
        };
        one(value(SparseMatrix::eye(m, n)))
    });
    it.register(
        "spdiags",
        "S = spdiags(B, d, m, n) — m×n sparse matrix with the columns of B on the diagonals d (0 main, k > 0 above, k < 0 below).\n  As in MATLAB, S(i, j) = B(j, k) on diagonal d(k) when m ≥ n (B(i, k) when m < n).\n  e.g. spdiags([-e 2*e -e], -1:1, n, n) is the 1-D Laplacian. B = spdiags(A, d) extracts diagonals; [B, d] = spdiags(A) all non-zero ones; spdiags(B, d, A) replaces them.",
        |_, a, nargout| spdiags(&a, nargout),
    );
    it.register("sprand", "S = sprand(m, n, density) — m×n sparse matrix with about density·m·n uniform random non-zeros in (0, 1); sprand(S) — random values on the pattern of S", |it, a, _| sprand(it, &a, false));
    it.register("sprandn", "S = sprandn(m, n, density) — like sprand with normally distributed values; sprandn(S) on the pattern of S", |it, a, _| sprand(it, &a, true));
    it.register(
        "sprandsym",
        "S = sprandsym(n, density) — n×n symmetric sparse matrix with normally distributed non-zeros",
        |it, a, _| {
            let n = size_arg(&a, 0, "sprandsym")?;
            let d = arg(&a, 1)?.as_scalar()?.clamp(0.0, 1.0);
            let s = random_sparse(it, n, n, d, true);
            let lower = s.filter(|r, c| r >= c);
            let up = lower.filter(|r, c| r > c).transpose();
            one(value(lower.add(&up, 1.0, 1.0)))
        },
    );
    it.register(
        "numgrid",
        "G = numgrid(R, n) — number the interior points of a region on an n×n grid of [-1, 1]²: R = \"S\" square, \"L\" L-shape, \"D\" disk, \"C\" square minus a quarter disk.\n  Points outside are 0; use delsq(G) for the matching 5-point Laplacian.",
        |_, a, _| {
            let r = arg(&a, 0)?.as_str()?.to_string();
            let n = size_arg(&a, 1, "numgrid")?;
            one(Value::Num(numgrid(&r, n)?))
        },
    );
    it.register(
        "delsq",
        "D = delsq(G) — sparse 5-point discrete Laplacian (4 on the diagonal, -1 for each neighbour) on the points numbered by G (see numgrid).\n  -delsq(G)/h^2 approximates ∇² with Dirichlet (zero) boundary values, h the grid spacing.",
        |_, a, _| {
            let g = arg(&a, 0)?.to_matrix()?;
            if let Some(&x) = g.data.iter().find(|x| !x.is_finite() || x.fract() != 0.0 || **x < 0.0) {
                return Err(Error::msg(format!("G must hold point numbers (whole numbers ≥ 0), got {}", crate::value::fmt_num(x))).hint("make G with numgrid, e.g. delsq(numgrid(\"S\", 10))"));
            }
            if let Some(&x) = g.data.iter().find(|x| **x > g.numel() as f64) {
                return Err(Error::msg(format!("G numbers {} points, but has only {} elements", crate::value::fmt_num(x), g.numel())).hint("number the points 1, 2, …, as numgrid does"));
            }
            one(value(delsq(&g)))
        },
    );
    it.register(
        "gallery",
        "gallery(\"poisson\", n) — n²×n² sparse 2-D Poisson matrix (delsq(numgrid(\"S\", n+2)));\n  gallery(\"tridiag\", n) — sparse tridiagonal [-1 2 -1]; gallery(\"tridiag\", n, c, d, e) with sub-, main and super-diagonal values; gallery(\"tridiag\", c, d, e) with vectors.",
        |_, a, _| gallery(&a),
    );
    it.register(
        "ichol",
        "L = ichol(A) — incomplete Cholesky factor (no fill-in, IC(0)) of a sparse symmetric positive definite A: L*L' ≈ A on A's pattern.\n  L = ichol(A, opts) with a struct: type \"nofill\" (default) or \"ict\" (threshold dropping: entries of L with |L(i,j)| < droptol·‖A(j:end,j)‖₁ are dropped; droptol default 0), diagcomp α (factor A + α·diag(diag(A)), for matrices where IC breaks down), michol \"on\" (the modified factorization: dropped entries go to the diagonal so that L*L'*e = A*e; often fewer pcg iterations on Poisson-like matrices).\n  A preconditioner for pcg: x = pcg(A, b, tol, maxit, L, L').\n  e.g. L = ichol(A, struct(\"type\", \"ict\", \"droptol\", 1e-3))",
        |_, a, _| {
            let mut s = of_value(arg(&a, 0)?)?;
            let o = a.get(1);
            let mut ict = None;
            let mut michol = false;
            if let Some(Value::Struct(_)) = o {
                if let Some(t) = super::field(o, "type").and_then(|v| v.text().map(str::to_lowercase)) {
                    match t.as_str() {
                        "nofill" => {}
                        "ict" => ict = Some(super::field(o, "droptol").map(|v| v.as_scalar()).transpose()?.unwrap_or(0.0)),
                        _ => return Err(Error::msg(format!("ichol: unknown type \"{t}\"")).hint("types: \"nofill\", \"ict\"")),
                    }
                }
                michol = match super::field(o, "michol").and_then(|v| v.text().map(str::to_lowercase)).as_deref() {
                    None | Some("off") => false,
                    Some("on") => true,
                    Some(m) => return Err(Error::msg(format!("ichol: michol must be \"on\" or \"off\", got \"{m}\""))),
                };
                if let Some(al) = super::field(o, "diagcomp") {
                    let al = al.as_scalar()?;
                    if al != 0.0 {
                        let d: Vec<_> = (0..s.rows.min(s.cols)).map(|i| (i, i, al * s.get(i, i))).collect();
                        s = std::rc::Rc::new(s.add(&SparseMatrix::from_triplets(s.rows, s.cols, &d), 1.0, 1.0));
                    }
                }
            }
            one(value(match (ict, michol) {
                (Some(tol), _) => ichol_t(&s, Drop::Threshold(tol), michol)?,
                (None, true) => ichol_t(&s, Drop::Pattern, true)?,
                (None, false) => ichol(&s)?,
            }))
        },
    );
    it.register(
        "ilu",
        "[L, U] = ilu(A) — incomplete LU factors (no fill-in, ILU(0)) of a sparse square A: L*U ≈ A on A's pattern, L unit lower triangular.\n  [L, U] = ilu(A, opts) with a struct: type \"nofill\" (default), \"crout\" or \"ilutp\" (threshold dropping: entries of U with |U(i,j)| < droptol·‖A(:,j)‖ and of L with |L(i,j)·U(j,j)| < droptol·‖A(:,j)‖ are dropped; droptol default 0 gives the complete LU), udiag 1 (replace zero pivots by the local drop tolerance), milu \"row\" or \"col\" (the modified factorization: dropped entries go to the diagonal of U so that the row sums, L*U*e = A*e, or the column sums, e'*L*U = e'*A, are kept; \"off\" by default).\n  \"ilutp\" pivots rows: [L, U, P] = ilu(A, opts) gives L*U ≈ P*A, choosing in each column the entry of largest size\n  unless the diagonal one is at least thresh times it (thresh between 0, never pivot, and 1, the default); with two outputs\n  L comes back permuted (L*U ≈ A). Its drop tolerances are relative to the row norms of A, and milu needs thresh 0.\n  W = ilu(A) gives L + U - I. A preconditioner for gmres and bicgstab: gmres(A, b, [], tol, maxit, L, U).\n  e.g. [L, U] = ilu(A, struct(\"type\", \"crout\", \"droptol\", 1e-3))",
        |_, a, nargout| {
            let s = of_value(arg(&a, 0)?)?;
            let o = a.get(1);
            let mut drop = None;
            let mut udiag = false;
            let mut milu = Milu::Off;
            let mut thresh = 0.0;
            if let Some(Value::Struct(_)) = o {
                if let Some(t) = super::field(o, "type").and_then(|v| v.text().map(str::to_lowercase)) {
                    match t.as_str() {
                        "nofill" => {}
                        "crout" => drop = Some(super::field(o, "droptol").map(|v| v.as_scalar()).transpose()?.unwrap_or(0.0)),
                        "ilutp" => {
                            drop = Some(super::field(o, "droptol").map(|v| v.as_scalar()).transpose()?.unwrap_or(0.0));
                            thresh = super::field(o, "thresh").map(|v| v.as_scalar()).transpose()?.unwrap_or(1.0);
                            if !(0.0..=1.0).contains(&thresh) {
                                return Err(Error::msg(format!("ilu: thresh must be between 0 and 1, got {thresh}")));
                            }
                        }
                        _ => return Err(Error::msg(format!("ilu: unknown type \"{t}\"")).hint("types: \"nofill\", \"crout\", \"ilutp\"")),
                    }
                }
                milu = match super::field(o, "milu").and_then(|v| v.text().map(str::to_lowercase)).as_deref() {
                    None | Some("off") => Milu::Off,
                    Some("row") => Milu::Row,
                    Some("col") => Milu::Col,
                    Some(m) => return Err(Error::msg(format!("ilu: milu must be \"row\", \"col\" or \"off\", got \"{m}\""))),
                };
                udiag = super::field(o, "udiag").is_some_and(|v| v.is_true());
            }
            if thresh > 0.0 {
                if !matches!(milu, Milu::Off) {
                    return Err(Error::msg("ilu: milu with \"ilutp\" pivoting is not supported").hint("set thresh to 0, or use type \"crout\""));
                }
                // row pivoting: A' with column pivoting, A'(:, q) ≈ L1*U1, gives
                // A(q, :) ≈ (U1' D⁻¹)(D L1') with D = diag(U1)
                let n = s.rows;
                let (l1, u1, q) = ilut_colpiv(&s.transpose(), drop.unwrap_or(0.0), thresh, udiag)?;
                let d: Vec<f64> = (0..n).map(|i| u1.get(i, i)).collect();
                let lt: Vec<_> = u1.triplets().into_iter().map(|(r, c, v)| (c, r, v / d[r])).collect();
                let u = SparseMatrix::from_triplets(n, n, &l1.triplets().into_iter().map(|(r, c, v)| (c, r, v * d[c])).collect::<Vec<_>>());
                let l = SparseMatrix::from_triplets(n, n, &lt);
                let p = SparseMatrix::from_triplets(n, n, &q.iter().enumerate().map(|(i, &qi)| (i, qi, 1.0)).collect::<Vec<_>>());
                return if nargout >= 3 {
                    Ok(vec![value(l), value(u), value(p)])
                } else if nargout >= 2 {
                    // P'·L, so that L*U ≈ A
                    let pl: Vec<_> = lt.iter().map(|&(r, c, v)| (q[r], c, v)).collect();
                    Ok(vec![value(SparseMatrix::from_triplets(n, n, &pl)), value(u)])
                } else {
                    one(value(l.add(&u, 1.0, 1.0).add(&SparseMatrix::eye(n, n), 1.0, -1.0)))
                };
            }
            let factor = |a: &SparseMatrix, modified: bool| match drop {
                Some(t) => ilu_t(a, t, udiag, modified),
                None => ilu0(a, modified),
            };
            let (l, u) = match milu {
                Milu::Off => factor(&s, false)?,
                Milu::Row => factor(&s, true)?,
                Milu::Col => {
                    // column sums: the row-sum factorization of A' = L1*U1 gives
                    // A = (U1' D⁻¹)(D L1') with D = diag(U1), unit lower times upper
                    let (l1, u1) = factor(&s.transpose(), true)?;
                    let d: Vec<f64> = (0..s.rows).map(|i| u1.get(i, i)).collect();
                    let n = s.rows;
                    let l: Vec<_> = u1.triplets().into_iter().map(|(r, c, v)| (c, r, v / d[r])).collect();
                    let u: Vec<_> = l1.triplets().into_iter().map(|(r, c, v)| (c, r, v * d[c])).collect();
                    (SparseMatrix::from_triplets(n, n, &l), SparseMatrix::from_triplets(n, n, &u))
                }
            };
            if nargout >= 3 {
                Ok(vec![value(l), value(u), value(SparseMatrix::eye(s.rows, s.cols))])
            } else if nargout >= 2 {
                Ok(vec![value(l), value(u)])
            } else {
                one(value(l.add(&u, 1.0, 1.0).add(&SparseMatrix::eye(s.rows, s.cols), 1.0, -1.0)))
            }
        },
    );

    // ---- sparse-aware versions of existing builtins ----
    wrap(it, "find", |_, a, nargout| {
        // [i, j] = find(A) and [i, j, v] = find(A) for any matrix; find(S) for sparse
        if let [z @ Value::Complex(_)] = a {
            // full complex: the same answer as for its sparse form
            return Some(super::complex::sparse_parts(z).and_then(|(re, im)| super::complex::find(&super::complex::ComplexSparse { re, im }, nargout)));
        }
        if !any_sparse(a) && nargout < 2 {
            return None;
        }
        Some(find(a, nargout))
    });
    wrap(it, "kron", |_, a, _| {
        if !any_sparse(a) || a.len() < 2 {
            return None;
        }
        Some((|| {
            let mut acc = (*of_value(&a[0])?).clone();
            for v in &a[1..] {
                acc = acc.kron(&*of_value(v)?);
            }
            one(value(acc))
        })())
    });
    wrap(it, "diag", |_, a, _| {
        let Some(Value::Sparse(s)) = a.first() else {
            // diag(v) of a sparse vector is handled below; full arguments by the original
            return None;
        };
        let k = match a.get(1) {
            Some(v) => match v.as_scalar() {
                Ok(x) => x as i64,
                Err(e) => return Some(Err(e)),
            },
            None => 0,
        };
        Some(sparse_diag(s, k))
    });
    for (name, lower) in [("tril", true), ("triu", false)] {
        wrap(it, name, move |_, a, _| {
            let Some(Value::Sparse(s)) = a.first() else { return None };
            let k = match a.get(1).map(Value::as_scalar) {
                Some(Ok(x)) => x as i64,
                Some(Err(e)) => return Some(Err(e)),
                None => 0,
            };
            Some(one(value(s.filter(|r, c| if lower { (c as i64) - (r as i64) <= k } else { (c as i64) - (r as i64) >= k }))))
        });
    }
    wrap(it, "abs", |_, a, _| match a {
        [Value::Sparse(s)] => Some(one(value(s.map_nz(f64::abs)))),
        _ => None,
    });
    wrap(it, "transpose", |_, a, _| match a {
        [Value::Sparse(s)] => Some(one(value(s.transpose()))),
        _ => None,
    });
    wrap(it, "sum", |_, a, _| {
        let Some(Value::Sparse(s)) = a.first() else { return None };
        let dim = match a.get(1).map(Value::as_scalar) {
            None => if s.rows == 1 { 2 } else { 1 },
            Some(Ok(d)) => d as usize,
            Some(Err(e)) => return Some(Err(e)),
        };
        Some(match dim {
            1 => {
                let v: Vec<_> = (0..s.cols).map(|c| (0, c, s.vals[s.colptr[c]..s.colptr[c + 1]].iter().sum::<f64>())).collect();
                one(value(SparseMatrix::from_triplets(1, s.cols, &v)))
            }
            2 => {
                let mut acc = vec![0.0; s.rows];
                for (r, _, v) in s.triplets() {
                    acc[r] += v;
                }
                let v: Vec<_> = acc.into_iter().enumerate().map(|(r, v)| (r, 0, v)).collect();
                one(value(SparseMatrix::from_triplets(s.rows, 1, &v)))
            }
            _ => one(value((**s).clone())),
        })
    });
}

fn sparse_diag(s: &SparseMatrix, k: i64) -> Result<Vec<Value>> {
    if s.rows == 1 || s.cols == 1 {
        // a vector: put it on diagonal k
        let n = s.rows.max(s.cols);
        let off = k.unsigned_abs() as usize;
        let size = n + off;
        let trip: Vec<_> = s
            .triplets()
            .into_iter()
            .map(|(r, c, v)| {
                let i = r.max(c);
                if k >= 0 { (i, i + off, v) } else { (i + off, i, v) }
            })
            .collect();
        return one(value(SparseMatrix::from_triplets(size, size, &trip)));
    }
    let trip: Vec<_> = s
        .triplets()
        .into_iter()
        .filter(|&(r, c, _)| c as i64 - r as i64 == k)
        .map(|(r, c, v)| (if k >= 0 { r } else { c }, 0, v))
        .collect();
    let len = if k >= 0 { s.rows.min(s.cols.saturating_sub(k as usize)) } else { s.cols.min(s.rows.saturating_sub((-k) as usize)) };
    one(value(SparseMatrix::from_triplets(len, 1, &trip)))
}

fn find(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let s = of_value(arg(a, 0)?)?;
    let limit = match a.get(1) {
        Some(v) => v.as_scalar()? as usize,
        None => usize::MAX,
    };
    if a.len() > 2 {
        let dir = arg(a, 2)?.as_str()?;
        if !dir.eq_ignore_ascii_case("first") {
            // "last": the last n non-zeros
            let trip = s.triplets();
            let start = trip.len().saturating_sub(limit);
            return find_out(&s, &trip[start..], nargout);
        }
    }
    let trip: Vec<_> = s.triplets().into_iter().take(limit).collect();
    find_out(&s, &trip, nargout)
}

fn find_out(s: &SparseMatrix, trip: &[(usize, usize, f64)], nargout: usize) -> Result<Vec<Value>> {
    let shape = |v: Vec<f64>| if s.rows == 1 { Matrix::row_vec(v) } else { Matrix::col_vec(v) };
    if nargout < 2 {
        return one(Value::Num(shape(trip.iter().map(|&(r, c, _)| (c * s.rows + r + 1) as f64).collect())));
    }
    let mut out = vec![
        Value::Num(shape(trip.iter().map(|&(r, _, _)| (r + 1) as f64).collect())),
        Value::Num(shape(trip.iter().map(|&(_, c, _)| (c + 1) as f64).collect())),
    ];
    if nargout >= 3 {
        out.push(Value::Num(shape(trip.iter().map(|&(_, _, v)| v).collect())));
    }
    Ok(out)
}

fn spdiags(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    match a.len() {
        1 => {
            // [B, d] = spdiags(A): all non-zero diagonals
            let s = of_value(&a[0])?;
            let mut ds: Vec<i64> = s.triplets().iter().map(|&(r, c, _)| c as i64 - r as i64).collect();
            ds.sort_unstable();
            ds.dedup();
            let b = extract_diags(&s, &ds);
            let mut out = vec![Value::Num(b)];
            if nargout >= 2 {
                out.push(Value::Num(Matrix::col_vec(ds.iter().map(|&d| d as f64).collect())));
            }
            Ok(out)
        }
        2 => {
            let s = of_value(&a[0])?;
            let ds: Vec<i64> = a[1].to_matrix()?.data.iter().map(|&d| d as i64).collect();
            one(Value::Num(extract_diags(&s, &ds)))
        }
        3 | 4 => {
            let b = a[0].to_matrix()?;
            let ds: Vec<i64> = a[1].to_matrix()?.data.iter().map(|&d| d as i64).collect();
            let (m, n, base) = if a.len() == 4 {
                (size_arg(a, 2, "spdiags")?, size_arg(a, 3, "spdiags")?, None)
            } else {
                let s = of_value(&a[2])?;
                (s.rows, s.cols, Some(s))
            };
            if b.cols != ds.len() && !(b.numel() == 1 && ds.len() == 1) && !(b.cols == 1 && ds.len() == 1) {
                return Err(Error::msg(format!("spdiags: B has {} columns for {} diagonals", b.cols, ds.len())).hint("give one column of B per diagonal in d"));
            }
            let mut trip: Vec<(usize, usize, f64)> = match &base {
                Some(s) => s.triplets().into_iter().filter(|&(r, c, _)| !ds.contains(&(c as i64 - r as i64))).collect(),
                None => Vec::new(),
            };
            for (k, &d) in ds.iter().enumerate() {
                // MATLAB: for m >= n, S(i, j) = B(j, k) on diagonal d; for m < n, B(i, k)
                for j in 0..n {
                    let i = j as i64 - d;
                    if i < 0 || i >= m as i64 {
                        continue;
                    }
                    let i = i as usize;
                    let br = if m >= n { j } else { i };
                    let v = if b.numel() == 1 { b.data[0] } else if br < b.rows { b.get(br, k.min(b.cols - 1)) } else { 0.0 };
                    trip.push((i, j, v));
                }
            }
            one(value(SparseMatrix::from_triplets(m, n, &trip)))
        }
        _ => Err(Error::msg("spdiags takes 1 to 4 arguments").hint("spdiags(B, d, m, n) builds a matrix; spdiags(A, d) extracts diagonals")),
    }
}

fn extract_diags(s: &SparseMatrix, ds: &[i64]) -> Matrix {
    let (m, n) = (s.rows, s.cols);
    let mut b = Matrix::zeros(m.min(n), ds.len());
    for (k, &d) in ds.iter().enumerate() {
        for j in 0..n {
            let i = j as i64 - d;
            if i < 0 || i >= m as i64 {
                continue;
            }
            let br = if m >= n { j } else { i as usize };
            if br < b.rows {
                b.set(br, k, s.get(i as usize, j));
            }
        }
    }
    b
}

fn rand_u(it: &mut Interpreter) -> f64 {
    let mut x = it.rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    it.rng_state = x;
    (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
}

fn rand_n(it: &mut Interpreter) -> f64 {
    let u1 = rand_u(it).max(1e-300);
    let u2 = rand_u(it);
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

fn random_sparse(it: &mut Interpreter, m: usize, n: usize, density: f64, normal: bool) -> SparseMatrix {
    let k = (density * m as f64 * n as f64).round() as usize;
    let mut trip = Vec::with_capacity(k);
    let mut seen = std::collections::HashSet::new();
    while trip.len() < k.min(m * n) {
        let r = ((rand_u(it) * m as f64) as usize).min(m - 1);
        let c = ((rand_u(it) * n as f64) as usize).min(n - 1);
        if seen.insert((r, c)) {
            let v = if normal { rand_n(it) } else { rand_u(it).max(f64::MIN_POSITIVE) };
            trip.push((r, c, v));
        }
    }
    SparseMatrix::from_triplets(m, n, &trip)
}

fn sprand(it: &mut Interpreter, a: &[Value], normal: bool) -> Result<Vec<Value>> {
    if a.len() == 1 {
        let s = of_value(&a[0])?;
        let mut t = (*s).clone();
        for v in t.vals.iter_mut() {
            *v = if normal { rand_n(it) } else { rand_u(it).max(f64::MIN_POSITIVE) };
        }
        let trip = t.triplets();
        return one(value(SparseMatrix::from_triplets(s.rows, s.cols, &trip)));
    }
    let (m, n) = (size_arg(a, 0, "sprand")?, size_arg(a, 1, "sprand")?);
    let d = arg(a, 2)?.as_scalar()?.clamp(0.0, 1.0);
    one(value(random_sparse(it, m, n, d, normal)))
}

/// MATLAB's numgrid: number the points of region `r` on an n×n grid, column by column.
pub fn numgrid(r: &str, n: usize) -> Result<Matrix> {
    if n < 3 {
        return Err(Error::msg("numgrid: n must be at least 3"));
    }
    let xs: Vec<f64> = (0..n).map(|k| if k == 0 { -1.0 } else if k == n - 1 { 1.0 } else { (2.0 * k as f64 - (n - 1) as f64) / (n - 1) as f64 }).collect();
    let inside = |i: usize, j: usize| -> Result<bool> {
        let x = xs[j];
        let y = xs[n - 1 - i];
        let sq = x > -1.0 && x < 1.0 && y > -1.0 && y < 1.0;
        Ok(match r {
            "S" | "s" => sq,
            "L" | "l" => sq && (x > 0.0 || y > 0.0),
            "D" | "d" => x * x + y * y < 1.0,
            "C" | "c" => sq && ((x + 1.0).powi(2) + (y + 1.0).powi(2) > 1.0),
            _ => return Err(Error::msg(format!("numgrid: unknown region \"{r}\"")).hint("use \"S\" (square), \"L\" (L-shape), \"D\" (disk) or \"C\" (cut square)")),
        })
    };
    let mut g = Matrix::zeros(n, n);
    let mut k = 0.0;
    for j in 0..n {
        for i in 0..n {
            if inside(i, j)? {
                k += 1.0;
                g.set(i, j, k);
            }
        }
    }
    Ok(g)
}

/// MATLAB's delsq: the 5-point Laplacian on the points numbered by g.
pub fn delsq(g: &Matrix) -> SparseMatrix {
    let n = g.data.iter().fold(0.0f64, |a, &b| a.max(b)) as usize;
    let mut trip = Vec::with_capacity(5 * n);
    for j in 0..g.cols {
        for i in 0..g.rows {
            let p = g.get(i, j);
            if p <= 0.0 {
                continue;
            }
            let p = p as usize - 1;
            trip.push((p, p, 4.0));
            let nb = [(i as i64 - 1, j as i64), (i as i64 + 1, j as i64), (i as i64, j as i64 - 1), (i as i64, j as i64 + 1)];
            for (a, b) in nb {
                if a >= 0 && b >= 0 && (a as usize) < g.rows && (b as usize) < g.cols {
                    let q = g.get(a as usize, b as usize);
                    if q > 0.0 {
                        trip.push((p, q as usize - 1, -1.0));
                    }
                }
            }
        }
    }
    SparseMatrix::from_triplets(n, n, &trip)
}

/// Tridiagonal n×n sparse matrix with sub-, main and super-diagonals c, d, e.
pub fn tridiag(n: usize, c: &[f64], d: &[f64], e: &[f64]) -> SparseMatrix {
    let at = |v: &[f64], k: usize| if v.len() == 1 { v[0] } else { v[k] };
    let mut trip = Vec::with_capacity(3 * n);
    for i in 0..n {
        trip.push((i, i, at(d, i)));
        if i + 1 < n {
            trip.push((i + 1, i, at(c, i)));
            trip.push((i, i + 1, at(e, i)));
        }
    }
    SparseMatrix::from_triplets(n, n, &trip)
}

fn gallery(a: &[Value]) -> Result<Vec<Value>> {
    let name = arg(a, 0)?.as_str()?.to_lowercase();
    match name.as_str() {
        "poisson" => {
            let n = size_arg(a, 1, "gallery")?;
            one(value(delsq(&numgrid("S", n + 2)?)))
        }
        "tridiag" => match a.len() {
            2 => {
                let n = size_arg(a, 1, "gallery")?;
                one(value(tridiag(n, &[-1.0], &[2.0], &[-1.0])))
            }
            4 => {
                let (c, d, e) = (a[1].to_matrix()?.data, a[2].to_matrix()?.data, a[3].to_matrix()?.data);
                let n = d.len();
                if c.len() + 1 != n || e.len() + 1 != n {
                    return Err(Error::msg("gallery(\"tridiag\", c, d, e): c and e need one element fewer than d"));
                }
                one(value(tridiag(n, &c, &d, &e)))
            }
            5 => {
                let n = size_arg(a, 1, "gallery")?;
                let (c, d, e) = (a[2].as_scalar()?, a[3].as_scalar()?, a[4].as_scalar()?);
                one(value(tridiag(n, &[c], &[d], &[e])))
            }
            _ => Err(Error::msg("gallery(\"tridiag\", …) takes n; n, c, d, e; or vectors c, d, e")),
        },
        _ => Err(Error::msg(format!("gallery: \"{name}\" is not available")).hint("available: \"poisson\", \"tridiag\"; see also magic, hilb, toeplitz")),
    }
}

/// Rows of a sparse matrix as sorted (col, value) lists.
fn rows_of(s: &SparseMatrix) -> Vec<Vec<(usize, f64)>> {
    let mut rows = vec![Vec::new(); s.rows];
    for (r, c, v) in s.triplets() {
        rows[r].push((c, v));
    }
    rows
}

/// IC(0): L on the lower-triangular pattern of A with L*L' = A there.
pub fn ichol(a: &SparseMatrix) -> Result<SparseMatrix> {
    if a.rows != a.cols {
        return Err(Error::msg("ichol needs a square matrix"));
    }
    let n = a.rows;
    let arows = rows_of(a);
    // L by rows: entries (col, value) with col <= row, sorted
    let mut l: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
    let dot = |x: &[(usize, f64)], y: &[(usize, f64)], below: usize| -> f64 {
        let (mut i, mut j, mut s) = (0, 0, 0.0);
        while i < x.len() && j < y.len() {
            let (cx, cy) = (x[i].0, y[j].0);
            if cx >= below || cy >= below {
                break;
            }
            match cx.cmp(&cy) {
                std::cmp::Ordering::Equal => {
                    s += x[i].1 * y[j].1;
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
            }
        }
        s
    };
    for (i, arow) in arows.iter().enumerate() {
        let mut row: Vec<(usize, f64)> = Vec::new();
        let mut diag = None;
        for &(k, aik) in arow {
            if k < i {
                let lkk = l[k].last().map(|e: &(usize, f64)| e.1).unwrap_or(0.0);
                let v = (aik - dot(&row, &l[k], k)) / lkk;
                row.push((k, v));
            } else if k == i {
                diag = Some(aik);
            }
        }
        let d = diag.unwrap_or(0.0) - row.iter().map(|e| e.1 * e.1).sum::<f64>();
        if d <= 0.0 || !d.is_finite() {
            return Err(Error::msg(format!("ichol: non-positive pivot at row {} (the matrix is not positive definite, or IC(0) breaks down)", i + 1)).hint("check that A is symmetric positive definite, or use a diagonal preconditioner such as diag(diag(A))"));
        }
        row.push((i, d.sqrt()));
        l.push(row);
    }
    let trip: Vec<_> = l.iter().enumerate().flat_map(|(r, row)| row.iter().map(move |&(c, v)| (r, c, v))).collect();
    Ok(SparseMatrix::from_triplets(n, n, &trip))
}

/// Which entries an incomplete factorization drops.
#[derive(Clone, Copy)]
pub enum Drop {
    /// everything outside A's pattern (no fill-in)
    Pattern,
    /// entries below droptol times a column norm
    Threshold(f64),
}

/// The modified ILU variants: dropped entries go to the diagonal of U so that the row sums
/// (A·e = L·U·e) or the column sums (e'·A = e'·L·U) are kept.
#[derive(Clone, Copy)]
enum Milu {
    Off,
    Row,
    Col,
}

/// Left-looking incomplete Cholesky by columns. With a threshold, |L(i,j)| < droptol·‖A(j:end,j)‖₁
/// is dropped; with [`Drop::Pattern`], all fill outside A's pattern. The diagonal is always kept.
/// `michol`: each dropped value w (an entry of L·L' that is not made) is added to both diagonals
/// it touches, so that L·L'·e = A·e (the modified factorization, MIC).
pub fn ichol_t(a: &SparseMatrix, drop: Drop, michol: bool) -> Result<SparseMatrix> {
    if a.rows != a.cols {
        return Err(Error::msg("ichol needs a square matrix"));
    }
    let n = a.rows;
    // columns of L: (row, value) sorted by row; for each row the columns that have an entry
    let mut lcols: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
    let mut lrows: Vec<Vec<usize>> = vec![Vec::new(); n];
    // where the next unused entry of column k is (entries above the current column are spent)
    let mut next: Vec<usize> = Vec::with_capacity(n);
    let mut w = vec![0.0; n];
    let mut mark = vec![usize::MAX; n];
    let mut nz: Vec<usize> = Vec::new();
    // MIC: corrections waiting for the diagonal of a later column
    let mut comp = vec![0.0; n];
    let mut in_a = vec![usize::MAX; n];
    for j in 0..n {
        nz.clear();
        let mut cnorm = 0.0;
        for k in a.colptr[j]..a.colptr[j + 1] {
            let r = a.rowind[k];
            if r >= j {
                w[r] = a.vals[k];
                mark[r] = j;
                in_a[r] = j;
                nz.push(r);
                cnorm += a.vals[k].abs();
            }
        }
        for &k in &lrows[j] {
            // L(j:n, k) · L(j, k)
            let col = &lcols[k];
            let mut p = next[k];
            while p < col.len() && col[p].0 < j {
                p += 1;
            }
            next[k] = p;
            let ljk = col[p].1;
            for &(r, v) in &col[p..] {
                if mark[r] != j {
                    mark[r] = j;
                    w[r] = 0.0;
                    nz.push(r);
                }
                w[r] -= v * ljk;
            }
        }
        if mark[j] != j {
            mark[j] = j;
            w[j] = 0.0;
        }
        let mut d = w[j] + comp[j];
        let breakdown = |j: usize| {
            Error::msg(format!("ichol: non-positive pivot at row {} (the matrix is not positive definite, or the factorization breaks down)", j + 1))
                .hint("lower droptol, or use opts.diagcomp, e.g. struct(\"type\", \"ict\", \"droptol\", 1e-3, \"diagcomp\", 0.1)")
        };
        if d <= 0.0 || !d.is_finite() {
            return Err(breakdown(j));
        }
        nz.sort_unstable();
        // which entries stay (the threshold test uses the pivot before MIC's correction)
        let l0 = d.sqrt();
        let keep: Vec<usize> = nz
            .iter()
            .copied()
            .filter(|&r| {
                r > j && w[r] != 0.0 && match drop {
                    Drop::Pattern => in_a[r] == j,
                    Drop::Threshold(t) => (w[r] / l0).abs() >= t * cnorm,
                }
            })
            .collect();
        if michol {
            for &r in &nz {
                if r > j && w[r] != 0.0 && keep.binary_search(&r).is_err() {
                    d += w[r];
                    comp[r] += w[r];
                }
            }
            if d <= 0.0 || !d.is_finite() {
                return Err(breakdown(j));
            }
        }
        let ljj = d.sqrt();
        let mut col = vec![(j, ljj)];
        for &r in &keep {
            col.push((r, w[r] / ljj));
            lrows[r].push(j);
        }
        lcols.push(col);
        next.push(0);
    }
    let trip: Vec<_> = lcols.iter().enumerate().flat_map(|(c, col)| col.iter().map(move |&(r, v)| (r, c, v))).collect();
    Ok(SparseMatrix::from_triplets(n, n, &trip))
}

/// ILUT by rows (IKJ) with MATLAB's dropping rules: U(i,j) dropped below droptol·‖A(:,j)‖,
/// L(i,j) dropped when |L(i,j)·U(j,j)| is below it; L is unit lower triangular.
/// `modified`: every dropped value is added to U's diagonal instead, so L·U·e = A·e (MILU, rows).
pub fn ilu_t(a: &SparseMatrix, droptol: f64, udiag: bool, modified: bool) -> Result<(SparseMatrix, SparseMatrix)> {
    if a.rows != a.cols {
        return Err(Error::msg("ilu needs a square matrix"));
    }
    let n = a.rows;
    let cn: Vec<f64> = (0..n).map(|c| (a.colptr[c]..a.colptr[c + 1]).map(|k| a.vals[k] * a.vals[k]).sum::<f64>().sqrt()).collect();
    let arows = rows_of(a);
    let mut urows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n); // diagonal first
    let mut ltrip = Vec::new();
    let mut utrip = Vec::new();
    let mut w = vec![0.0; n];
    let mut mark = vec![usize::MAX; n];
    for (i, arow) in arows.iter().enumerate() {
        let mut heap = std::collections::BinaryHeap::new();
        let mut cols: Vec<usize> = Vec::new();
        for &(c, v) in arow {
            w[c] = v;
            mark[c] = i;
            cols.push(c);
            if c < i {
                heap.push(std::cmp::Reverse(c));
            }
        }
        let mut dropped = 0.0;
        while let Some(std::cmp::Reverse(k)) = heap.pop() {
            let ukk = urows[k][0].1;
            let lik = w[k] / ukk;
            if lik == 0.0 || (lik * ukk).abs() < droptol * cn[k] {
                dropped += w[k];
                w[k] = 0.0;
                continue;
            }
            w[k] = lik;
            for &(j, ukj) in &urows[k][1..] {
                if mark[j] != i {
                    mark[j] = i;
                    w[j] = 0.0;
                    cols.push(j);
                    if j < i {
                        heap.push(std::cmp::Reverse(j));
                    }
                }
                w[j] -= lik * ukj;
            }
        }
        if mark[i] != i {
            mark[i] = i;
            w[i] = 0.0;
            cols.push(i);
        }
        cols.sort_unstable();
        if modified {
            dropped += cols.iter().filter(|&&c| c > i && w[c] != 0.0 && w[c].abs() < droptol * cn[c]).map(|&c| w[c]).sum::<f64>();
            w[i] += dropped;
        }
        let mut urow = Vec::new();
        let mut d = w[i];
        if d == 0.0 {
            if udiag {
                d = (droptol * cn[i]).max(f64::MIN_POSITIVE);
            } else {
                return Err(Error::msg(format!("ilu: zero pivot at row {}", i + 1)).hint("lower droptol, set opts.udiag = 1, or add a diagonal shift"));
            }
        }
        urow.push((i, d));
        utrip.push((i, i, d));
        for &c in &cols {
            let v = w[c];
            if c < i {
                if v != 0.0 {
                    ltrip.push((i, c, v));
                }
            } else if c > i && v != 0.0 && v.abs() >= droptol * cn[c] {
                urow.push((c, v));
                utrip.push((i, c, v));
            }
        }
        ltrip.push((i, i, 1.0));
        urows.push(urow);
    }
    Ok((SparseMatrix::from_triplets(n, n, &ltrip), SparseMatrix::from_triplets(n, n, &utrip)))
}

/// ILUT with column pivoting (Saad's ILUTP): A(:, q) ≈ L·U, L unit lower. Row i is eliminated
/// and dropped as in [`ilu_t`]; then, of the entries left in columns not yet used as pivots, the
/// largest becomes the pivot unless the one in the current diagonal column is at least `thresh`
/// times as large. Columns are kept under their own numbers until the end; q lists them in
/// pivot order.
pub fn ilut_colpiv(a: &SparseMatrix, droptol: f64, thresh: f64, udiag: bool) -> Result<(SparseMatrix, SparseMatrix, Vec<usize>)> {
    if a.rows != a.cols {
        return Err(Error::msg("ilu needs a square matrix"));
    }
    let n = a.rows;
    let cn: Vec<f64> = (0..n).map(|c| (a.colptr[c]..a.colptr[c + 1]).map(|k| a.vals[k] * a.vals[k]).sum::<f64>().sqrt()).collect();
    let arows = rows_of(a);
    let mut pos: Vec<usize> = (0..n).collect(); // position of each column
    let mut col_at: Vec<usize> = (0..n).collect(); // column at each position
    let mut urows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n); // by column number, pivot first
    let mut ltrip = Vec::new();
    let mut w = vec![0.0; n];
    let mut mark = vec![usize::MAX; n];
    for (i, arow) in arows.iter().enumerate() {
        let mut heap = std::collections::BinaryHeap::new();
        let mut cols: Vec<usize> = Vec::new();
        for &(c, v) in arow {
            w[c] = v;
            mark[c] = i;
            cols.push(c);
            if pos[c] < i {
                heap.push(std::cmp::Reverse(pos[c]));
            }
        }
        while let Some(std::cmp::Reverse(k)) = heap.pop() {
            let c = col_at[k];
            let ukk = urows[k][0].1;
            let lik = w[c] / ukk;
            if lik == 0.0 || (lik * ukk).abs() < droptol * cn[c] {
                w[c] = 0.0;
                continue;
            }
            w[c] = lik;
            for &(j, ukj) in &urows[k][1..] {
                if mark[j] != i {
                    mark[j] = i;
                    w[j] = 0.0;
                    cols.push(j);
                    if pos[j] < i {
                        heap.push(std::cmp::Reverse(pos[j]));
                    }
                }
                w[j] -= lik * ukj;
            }
        }
        let cd = col_at[i];
        if mark[cd] != i {
            mark[cd] = i;
            w[cd] = 0.0;
            cols.push(cd);
        }
        // the pivot
        let cmax = cols.iter().copied().filter(|&c| pos[c] >= i).max_by(|&x, &y| w[x].abs().total_cmp(&w[y].abs()).then(y.cmp(&x))).unwrap_or(cd);
        let piv = if w[cmax].abs() > 0.0 && w[cd].abs() < thresh * w[cmax].abs() { cmax } else { cd };
        if piv != cd {
            let pk = pos[piv];
            col_at[i] = piv;
            col_at[pk] = cd;
            pos[piv] = i;
            pos[cd] = pk;
        }
        let mut d = w[piv];
        if d == 0.0 {
            if udiag {
                d = (droptol * cn[piv]).max(f64::MIN_POSITIVE);
            } else {
                return Err(Error::msg(format!("ilu: zero pivot at row {}", i + 1)).hint("lower droptol, set opts.udiag = 1, or add a diagonal shift"));
            }
        }
        let mut urow = vec![(piv, d)];
        cols.sort_unstable();
        for &c in &cols {
            let v = w[c];
            if pos[c] < i {
                if v != 0.0 {
                    ltrip.push((i, pos[c], v));
                }
            } else if c != piv && v != 0.0 && v.abs() >= droptol * cn[c] {
                urow.push((c, v));
            }
        }
        ltrip.push((i, i, 1.0));
        urows.push(urow);
    }
    let utrip: Vec<_> = urows.iter().enumerate().flat_map(|(i, row)| row.iter().map(move |&(c, v)| (i, c, v))).map(|(i, c, v)| (i, pos[c], v)).collect();
    Ok((SparseMatrix::from_triplets(n, n, &ltrip), SparseMatrix::from_triplets(n, n, &utrip), col_at))
}

/// ILU(0): unit lower L and upper U on A's pattern. `modified`: the fill-in left out is added
/// to U's diagonal, so L·U·e = A·e (MILU(0), rows).
pub fn ilu0(a: &SparseMatrix, modified: bool) -> Result<(SparseMatrix, SparseMatrix)> {
    if a.rows != a.cols {
        return Err(Error::msg("ilu needs a square matrix"));
    }
    let n = a.rows;
    let arows = rows_of(a);
    let mut urows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
    let mut ltrip = Vec::new();
    let mut utrip = Vec::new();
    let mut w = vec![0.0; n];
    let mut inpat = vec![usize::MAX; n];
    for (i, arow) in arows.iter().enumerate() {
        for &(c, v) in arow {
            w[c] = v;
            inpat[c] = i;
        }
        let mut fill = 0.0;
        for &(k, _) in arow {
            if k >= i {
                break;
            }
            let ukk = urows[k].first().filter(|e| e.0 == k).map(|e| e.1).unwrap_or(0.0);
            if ukk == 0.0 {
                return Err(Error::msg(format!("ilu: zero pivot at row {}", k + 1)).hint("ILU(0) needs non-zero diagonal entries; reorder A or add a diagonal shift"));
            }
            w[k] /= ukk;
            let lik = w[k];
            for &(j, ukj) in &urows[k] {
                if j > k {
                    if inpat[j] == i {
                        w[j] -= lik * ukj;
                    } else if modified {
                        fill -= lik * ukj;
                    }
                }
            }
        }
        if modified && inpat[i] == i {
            w[i] += fill;
        }
        let mut urow = Vec::new();
        for &(c, _) in arow {
            if c < i {
                ltrip.push((i, c, w[c]));
            } else {
                urow.push((c, w[c]));
                utrip.push((i, c, w[c]));
            }
        }
        ltrip.push((i, i, 1.0));
        if !urow.first().is_some_and(|e| e.0 == i && e.1 != 0.0) {
            return Err(Error::msg(format!("ilu: zero pivot at row {}", i + 1)).hint("ILU(0) needs non-zero diagonal entries; reorder A or add a diagonal shift"));
        }
        urows.push(urow);
    }
    Ok((SparseMatrix::from_triplets(n, n, &ltrip), SparseMatrix::from_triplets(n, n, &utrip)))
}

fn out_of_range(k: usize, n: usize) -> Error {
    Error::msg(format!("Index {} exceeds the number of elements ({n})", k + 1))
}

/// S(i), S(i, j) on a sparse matrix. A single element is returned as a plain number.
pub(crate) fn index(s: &Rc<SparseMatrix>, idx: &[Idx]) -> Result<Value> {
    match idx {
        [] => Ok(Value::Sparse(s.clone())),
        [Idx::All] => {
            // S(:) — one column
            let trip: Vec<_> = s.triplets().into_iter().map(|(r, c, v)| (c * s.rows + r, 0, v)).collect();
            Ok(value(SparseMatrix::from_triplets(s.rows * s.cols, 1, &trip)))
        }
        [Idx::List(l, shape)] => {
            let total = s.rows * s.cols;
            let mut vals = Vec::with_capacity(l.len());
            for &k in l {
                if k >= total {
                    return Err(out_of_range(k, total));
                }
                vals.push(s.get(k % s.rows.max(1), k / s.rows.max(1)));
            }
            if vals.len() == 1 {
                return Ok(Value::scalar(vals[0]));
            }
            let (r, c) = if (s.rows == 1 || s.cols == 1) && shape.iter().filter(|&&d| d != 1).count() <= 1 {
                if s.rows == 1 { (1, vals.len()) } else { (vals.len(), 1) }
            } else {
                (shape[0], shape.iter().skip(1).product())
            };
            Ok(value(SparseMatrix::from_dense(&Matrix::new(r, c, vals))))
        }
        [ri, ci] => {
            let rows: Vec<usize> = match ri {
                Idx::All => (0..s.rows).collect(),
                Idx::List(l, _) => l.clone(),
            };
            let cols: Vec<usize> = match ci {
                Idx::All => (0..s.cols).collect(),
                Idx::List(l, _) => l.clone(),
            };
            if let Some(&r) = rows.iter().find(|&&r| r >= s.rows) {
                return Err(Error::msg(format!("Index ({}, _) exceeds the matrix size ({}×{})", r + 1, s.rows, s.cols)));
            }
            if let Some(&c) = cols.iter().find(|&&c| c >= s.cols) {
                return Err(Error::msg(format!("Index (_, {}) exceeds the matrix size ({}×{})", c + 1, s.rows, s.cols)));
            }
            if rows.len() == 1 && cols.len() == 1 {
                return Ok(Value::scalar(s.get(rows[0], cols[0])));
            }
            // where each original row goes in the result (rows may repeat)
            let all_rows = matches!(ri, Idx::All);
            let mut dest: HashMap<usize, Vec<usize>> = HashMap::new();
            if !all_rows {
                for (k, &r) in rows.iter().enumerate() {
                    dest.entry(r).or_default().push(k);
                }
            }
            let mut trip = Vec::new();
            for (jc, &c) in cols.iter().enumerate() {
                for k in s.colptr[c]..s.colptr[c + 1] {
                    let r = s.rowind[k];
                    if all_rows {
                        trip.push((r, jc, s.vals[k]));
                    } else if let Some(ds) = dest.get(&r) {
                        for &d in ds {
                            trip.push((d, jc, s.vals[k]));
                        }
                    }
                }
            }
            Ok(value(SparseMatrix::from_triplets(rows.len(), cols.len(), &trip)))
        }
        _ => Err(Error::msg("sparse matrices are 2-D: index with one or two subscripts")),
    }
}

/// S(i) = v, S(i, j) = v (growing S as needed), and S(i, :) = [] / S(:, j) = [].
pub(crate) fn assign(s: &Rc<SparseMatrix>, idx: &[Idx], rhs: &Value) -> Result<Value> {
    let rv = rhs.to_matrix()?;
    // deletion
    if rv.is_empty() && matches!(rhs, Value::Num(_)) && idx.len() == 2 {
        let del = |i: &Idx| -> Vec<usize> {
            match i {
                Idx::All => vec![],
                Idx::List(l, _) => l.clone(),
            }
        };
        return match (&idx[0], &idx[1]) {
            (Idx::All, Idx::All) => Ok(value(SparseMatrix::zeros(0, s.cols))),
            (Idx::List(..), Idx::All) => {
                let gone: std::collections::HashSet<usize> = del(&idx[0]).into_iter().collect();
                let map: Vec<Option<usize>> = {
                    let mut k = 0;
                    (0..s.rows).map(|r| if gone.contains(&r) { None } else { k += 1; Some(k - 1) }).collect()
                };
                let trip: Vec<_> = s.triplets().into_iter().filter_map(|(r, c, v)| map[r].map(|nr| (nr, c, v))).collect();
                Ok(value(SparseMatrix::from_triplets(s.rows - gone.iter().filter(|&&r| r < s.rows).count(), s.cols, &trip)))
            }
            (Idx::All, Idx::List(..)) => {
                let gone: std::collections::HashSet<usize> = del(&idx[1]).into_iter().collect();
                let map: Vec<Option<usize>> = {
                    let mut k = 0;
                    (0..s.cols).map(|c| if gone.contains(&c) { None } else { k += 1; Some(k - 1) }).collect()
                };
                let trip: Vec<_> = s.triplets().into_iter().filter_map(|(r, c, v)| map[c].map(|nc| (r, nc, v))).collect();
                Ok(value(SparseMatrix::from_triplets(s.rows, s.cols - gone.iter().filter(|&&c| c < s.cols).count(), &trip)))
            }
            _ => Err(Error::msg("A null assignment can only delete whole rows or columns").hint("use S(i, :) = [] or S(:, j) = []")),
        };
    }
    let (rows, cols, positions): (usize, usize, Vec<(usize, usize)>) = match idx {
        [Idx::All] => (s.rows, s.cols, (0..s.cols).flat_map(|c| (0..s.rows).map(move |r| (r, c))).collect()),
        [Idx::List(l, _)] => {
            let total = s.rows * s.cols;
            let mut pos = Vec::with_capacity(l.len());
            let (mut rows, mut cols) = (s.rows, s.cols);
            for &k in l {
                if k >= total {
                    // a vector grows along its length
                    if s.rows == 1 || total == 0 {
                        rows = 1;
                        cols = cols.max(k + 1);
                        pos.push((0, k));
                        continue;
                    } else if s.cols == 1 {
                        rows = rows.max(k + 1);
                        pos.push((k, 0));
                        continue;
                    }
                    return Err(Error::msg(format!("Cannot grow a {}×{} matrix with a linear index ({})", s.rows, s.cols, k + 1)).hint("use two subscripts, S(i, j) = v"));
                }
                pos.push((k % s.rows, k / s.rows));
            }
            (rows, cols, pos)
        }
        [ri, ci] => {
            let rl: Vec<usize> = match ri {
                Idx::All => (0..s.rows).collect(),
                Idx::List(l, _) => l.clone(),
            };
            let cl: Vec<usize> = match ci {
                Idx::All => (0..s.cols).collect(),
                Idx::List(l, _) => l.clone(),
            };
            let rows = rl.iter().map(|r| r + 1).max().unwrap_or(0).max(s.rows);
            let cols = cl.iter().map(|c| c + 1).max().unwrap_or(0).max(s.cols);
            (rows, cols, cl.iter().flat_map(|&c| rl.iter().map(move |&r| (r, c))).collect())
        }
        _ => return Err(Error::msg("sparse matrices are 2-D: assign with one or two subscripts")),
    };
    if rv.numel() != 1 && rv.numel() != positions.len() {
        return Err(Error::msg(format!("Unable to perform assignment: {} elements on the left, {} on the right", positions.len(), rv.numel())));
    }
    let mut new: HashMap<(usize, usize), f64> = HashMap::with_capacity(positions.len());
    for (k, p) in positions.into_iter().enumerate() {
        new.insert(p, if rv.numel() == 1 { rv.data[0] } else { rv.data[k] });
    }
    let mut trip: Vec<_> = s.triplets().into_iter().filter(|&(r, c, _)| !new.contains_key(&(r, c))).collect();
    trip.extend(new.into_iter().map(|((r, c), v)| (r, c, v)));
    Ok(value(SparseMatrix::from_triplets(rows, cols, &trip)))
}
