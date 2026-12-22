//! Complex sparse matrices: `Value::SparseComplex` keeps the real and imaginary parts as
//! two real sparse matrices, so the real machinery (CSC storage, products, indexing,
//! factorizations) serves both. A value whose imaginary part is all zero is a plain real
//! sparse matrix again.
//!
//! Kept sparse: construction (`sparse(Z)`, `sparse(i, j, v)` with complex v, `A + 1i*B`),
//! `+ - * .*` and scaling by complex scalars, `'` (conjugating) and `.'`, unary minus,
//! indexing and indexed assignment, `real`, `imag`, `conj`, `abs`, `nnz`, `nonzeros`,
//! `find`, `spones`, and the linear builtins `diag`, `tril`, `triu`, `sum`. `A \ b` solves
//! the equivalent real system [Re −Im; Im Re] with the sparse real solvers. Any other
//! builtin sees the full complex matrix, as MATLAB's would for the full one.

use super::{cmds, value, SparseMatrix};
use crate::ast::BinOp;
use crate::complex::{complex_val, ComplexMatrix};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::nd::Idx;
use crate::value::Value;
use std::collections::BTreeMap;
use std::rc::Rc;

/// A stored entry: (row, col, re, im).
type Entry = (usize, usize, f64, f64);

#[derive(Clone, Debug, PartialEq)]
pub struct ComplexSparse {
    pub re: SparseMatrix,
    pub im: SparseMatrix,
}

impl ComplexSparse {
    pub fn rows(&self) -> usize {
        self.re.rows
    }
    pub fn cols(&self) -> usize {
        self.re.cols
    }
    /// Stored entries (row, col, re, im) on the union of both patterns, column by column.
    pub fn triplets(&self) -> Vec<(usize, usize, f64, f64)> {
        let mut m: BTreeMap<(usize, usize), (f64, f64)> = BTreeMap::new();
        for (r, c, v) in self.re.triplets() {
            m.entry((c, r)).or_default().0 = v;
        }
        for (r, c, v) in self.im.triplets() {
            m.entry((c, r)).or_default().1 = v;
        }
        m.into_iter().map(|((c, r), (a, b))| (r, c, a, b)).collect()
    }
    pub fn nnz(&self) -> usize {
        self.triplets().len()
    }
    /// The full complex matrix.
    pub fn dense(&self) -> ComplexMatrix {
        ComplexMatrix { re: self.re.dense().clone(), im: self.im.dense().clone() }
    }
    /// `.'` or (conj) `'`.
    pub fn transpose(&self, conj: bool) -> Value {
        let im = self.im.transpose();
        make(self.re.transpose(), if conj { im.map_nz(|x| -x) } else { im })
    }
}

/// A sparse value from real and imaginary parts (real sparse when the imaginary part is zero).
pub fn make(re: SparseMatrix, im: SparseMatrix) -> Value {
    if im.nnz() == 0 {
        value(re)
    } else {
        Value::SparseComplex(Rc::new(ComplexSparse { re, im }))
    }
}

/// The full form of a complex sparse value.
pub fn full(z: &ComplexSparse) -> Value {
    Value::Complex(Rc::new(z.dense()))
}

/// A value with sparse arguments made full (complex sparse → complex, real sparse kept).
fn densify(v: Value) -> Value {
    match &v {
        Value::SparseComplex(z) => full(z),
        _ => v,
    }
}

/// Sparse real and imaginary parts of a numeric value.
pub fn sparse_parts(v: &Value) -> Result<(SparseMatrix, SparseMatrix)> {
    match v {
        Value::SparseComplex(z) => Ok((z.re.clone(), z.im.clone())),
        Value::Sparse(s) => Ok(((**s).clone(), SparseMatrix::zeros(s.rows, s.cols))),
        v => {
            let (re, im) = crate::complex::parts(v)?;
            if re.is_nd() {
                return Err(Error::msg("sparse arrays must be 2-D"));
            }
            Ok((SparseMatrix::from_dense(&re), SparseMatrix::from_dense(&im)))
        }
    }
}

/// Real and imaginary parts of a value as values (sparse stays sparse).
fn value_parts(v: &Value) -> Result<(Value, Value)> {
    match v {
        Value::SparseComplex(z) => Ok((value(z.re.clone()), value(z.im.clone()))),
        Value::Sparse(s) => Ok((v.clone(), value(SparseMatrix::zeros(s.rows, s.cols)))),
        v => {
            let (re, im) = crate::complex::parts(v)?;
            Ok((Value::Num(re), Value::Num(im)))
        }
    }
}

/// Real and imaginary results of the same operation put back together.
fn combine(re: Value, im: Value) -> Result<Value> {
    match (&re, &im) {
        (Value::Sparse(r), Value::Sparse(i)) => Ok(make((**r).clone(), (**i).clone())),
        (Value::Sparse(r), _) if im.to_matrix()?.data.iter().all(|&x| x == 0.0) => Ok(value((**r).clone())),
        _ => Ok(complex_val(re.to_matrix()?, im.to_matrix()?)),
    }
}

/// `A = …` display: one `(row,col)  a + bi` line per stored entry.
pub fn display(z: &ComplexSparse, name: &str) -> String {
    format!("{name} =\n\n{}\n", grid(z))
}

/// The entry lines without a name (`disp`).
pub fn grid(z: &ComplexSparse) -> String {
    let trip = z.triplets();
    let keys: Vec<String> = trip.iter().map(|&(r, c, _, _)| format!("({},{})", r + 1, c + 1)).collect();
    let vals: Vec<String> = trip.iter().map(|&(_, _, a, b)| crate::complex::fmt_complex(a, b)).collect();
    let kw = keys.iter().map(String::len).max().unwrap_or(0);
    let vw = vals.iter().map(String::len).max().unwrap_or(0);
    let mut out = String::new();
    const MAX: usize = 400;
    for (k, v) in keys.iter().zip(&vals).take(MAX) {
        out.push_str(&format!("   {k:<kw$}    {v:>vw$}\n"));
    }
    if trip.len() > MAX {
        out.push_str(&format!("   … {} more non-zeros ({}×{}, nnz = {})\n", trip.len() - MAX, z.rows(), z.cols(), trip.len()));
    }
    out
}

/// `-Z`.
pub fn negate(z: &ComplexSparse) -> Value {
    make(z.re.map_nz(|x| -x), z.im.map_nz(|x| -x))
}

/// `Z(i, j)`.
pub(crate) fn index(z: &ComplexSparse, idx: &[Idx]) -> Result<Value> {
    let re = cmds::index(&Rc::new(z.re.clone()), idx)?;
    let im = cmds::index(&Rc::new(z.im.clone()), idx)?;
    combine(re, im)
}

/// `S(i, j) = rhs` where S or rhs is complex (S sparse).
pub(crate) fn assign(cur: &Value, idx: &[Idx], rhs: &Value) -> Result<Value> {
    let (cr, ci) = sparse_parts(cur)?;
    let (rr, ri) = value_parts(rhs)?;
    let re = cmds::assign(&Rc::new(cr), idx, &rr)?;
    let im = cmds::assign(&Rc::new(ci), idx, &ri)?;
    combine(re, im)
}

/// The value as a complex scalar, if it is a full 1×1 number.
fn scalar_of(v: &Value) -> Option<(f64, f64)> {
    match v {
        Value::Num(m) | Value::Bool(m) if m.is_scalar() => Some((m.data[0], 0.0)),
        Value::Complex(z) if z.numel() == 1 => Some((z.re.data[0], z.im.data[0])),
        _ => None,
    }
}

fn is_sparse(v: &Value) -> bool {
    matches!(v, Value::Sparse(_) | Value::SparseComplex(_))
}

fn dims_error(op: &str, a: (usize, usize), b: (usize, usize)) -> Error {
    Error::msg(format!("Matrix dimensions must agree for {op}: {}×{} and {}×{}", a.0, a.1, b.0, b.1))
}

/// (xr + i·xi)·(R + i·I) for a sparse R + i·I.
fn scale(x: (f64, f64), re: &SparseMatrix, im: &SparseMatrix) -> Value {
    make(re.add(im, x.0, -x.1), im.add(re, x.0, x.1))
}

/// Binary operations where an operand is complex sparse, or one is sparse and the other
/// complex. None for everything else.
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    let cs = |v: &Value| matches!(v, Value::SparseComplex(_));
    let cx = |v: &Value| matches!(v, Value::Complex(_));
    let involved = cs(a) || cs(b) || (matches!(a, Value::Sparse(_)) && cx(b)) || (matches!(b, Value::Sparse(_)) && cx(a));
    if !involved {
        return None;
    }
    let numeric = |v: &Value| matches!(v, Value::Num(_) | Value::Bool(_) | Value::Complex(_) | Value::Sparse(_) | Value::SparseComplex(_));
    if !numeric(a) || !numeric(b) {
        return Some(crate::interp::binary(op, &densify(a.clone()), &densify(b.clone())));
    }
    Some(binary_impl(op, a, b))
}

fn binary_impl(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    use BinOp::*;
    let size = |v: &Value| v.size();
    let fallback = || crate::complex::binary(op, &full_value(a), &full_value(b));
    match op {
        Add | Sub if is_sparse(a) && is_sparse(b) => {
            if size(a) != size(b) {
                return Err(dims_error(if op == Add { "+" } else { "-" }, size(a), size(b)));
            }
            let ((ar, ai), (br, bi)) = (sparse_parts(a)?, sparse_parts(b)?);
            let s = if op == Add { 1.0 } else { -1.0 };
            Ok(make(ar.add(&br, 1.0, s), ai.add(&bi, 1.0, s)))
        }
        MatMul | ElMul if is_sparse(a) && scalar_of(b).is_some() => {
            let (r, i) = sparse_parts(a)?;
            Ok(scale(scalar_of(b).expect("scalar"), &r, &i))
        }
        MatMul | ElMul if is_sparse(b) && scalar_of(a).is_some() => {
            let (r, i) = sparse_parts(b)?;
            Ok(scale(scalar_of(a).expect("scalar"), &r, &i))
        }
        MatDiv | ElDiv if is_sparse(a) && scalar_of(b).is_some_and(|(x, y)| x != 0.0 || y != 0.0) => {
            let (x, y) = scalar_of(b).expect("scalar");
            let d = x * x + y * y;
            let (r, i) = sparse_parts(a)?;
            Ok(scale((x / d, -y / d), &r, &i))
        }
        MatMul if is_sparse(a) && is_sparse(b) => {
            let ((ar, ai), (br, bi)) = (sparse_parts(a)?, sparse_parts(b)?);
            if ar.cols != br.rows {
                return Err(dims_error("*", size(a), size(b)));
            }
            Ok(make(ar.matmul(&br).add(&ai.matmul(&bi), 1.0, -1.0), ar.matmul(&bi).add(&ai.matmul(&br), 1.0, 1.0)))
        }
        MatMul if is_sparse(a) => {
            let (ar, ai) = sparse_parts(a)?;
            let (xr, xi) = crate::complex::parts(b)?;
            if ar.cols != xr.rows || xr.is_nd() {
                return Err(dims_error("*", size(a), size(b)));
            }
            let re = ar.mul_dense(&xr).zip(&ai.mul_dense(&xi), "-", |p, q| p - q)?;
            let im = ar.mul_dense(&xi).zip(&ai.mul_dense(&xr), "+", |p, q| p + q)?;
            Ok(complex_val(re, im))
        }
        MatMul if is_sparse(b) => {
            // X * S = (S.' * X.').'
            let (xr, xi) = crate::complex::parts(a)?;
            let (br, bi) = sparse_parts(b)?;
            if xr.cols != br.rows || xr.is_nd() {
                return Err(dims_error("*", size(a), size(b)));
            }
            let (brt, bit) = (br.transpose(), bi.transpose());
            let (xrt, xit) = (xr.transpose(), xi.transpose());
            let re = brt.mul_dense(&xrt).zip(&bit.mul_dense(&xit), "-", |p, q| p - q)?;
            let im = brt.mul_dense(&xit).zip(&bit.mul_dense(&xrt), "+", |p, q| p + q)?;
            Ok(complex_val(re.transpose(), im.transpose()))
        }
        ElMul if size(a) == size(b) => {
            // keeps the sparse pattern
            let ((ar, ai), (br, bi)) = (sparse_parts(a)?, sparse_parts(b)?);
            Ok(make(ar.elmul(&br).add(&ai.elmul(&bi), 1.0, -1.0), ar.elmul(&bi).add(&ai.elmul(&br), 1.0, 1.0)))
        }
        MatLDiv if is_sparse(a) && scalar_of(a).is_none() => {
            let (ar, ai) = sparse_parts(a)?;
            let (br, bi) = crate::complex::parts(b)?;
            let (re, im) = solve(&ar, &ai, &br, &bi)?;
            Ok(complex_val(re, im))
        }
        MatDiv if is_sparse(b) && scalar_of(b).is_none() => {
            // X / A = (A.' \ X.').'
            let (ar, ai) = sparse_parts(b)?;
            let (xr, xi) = crate::complex::parts(a)?;
            let (re, im) = solve(&ar.transpose(), &ai.transpose(), &xr.transpose(), &xi.transpose())?;
            Ok(complex_val(re.transpose(), im.transpose()))
        }
        _ => fallback(),
    }
}

/// A full value (complex sparse and real sparse made full).
fn full_value(v: &Value) -> Value {
    match v {
        Value::SparseComplex(z) => full(z),
        v => super::full_value(v),
    }
}

/// x = (R + iI) \ (br + i·bi) through the real system [R −I; I R]·[xr; xi] = [br; bi]
/// (Hermitian A gives a symmetric block matrix, so Cholesky still applies).
pub fn solve(r: &SparseMatrix, i: &SparseMatrix, br: &Matrix, bi: &Matrix) -> Result<(Matrix, Matrix)> {
    let (m, n) = (r.rows, r.cols);
    if br.rows != m {
        return Err(Error::msg(format!("Matrix dimensions must agree for \\: A is {m}×{n}, b has {} rows", br.rows)));
    }
    let mut trip = Vec::with_capacity(2 * (r.nnz() + i.nnz()));
    for (p, q, v) in r.triplets() {
        trip.push((p, q, v));
        trip.push((p + m, q + n, v));
    }
    for (p, q, v) in i.triplets() {
        trip.push((p, q + n, -v));
        trip.push((p + m, q, v));
    }
    let big = SparseMatrix::from_triplets(2 * m, 2 * n, &trip);
    let k = br.cols;
    let mut rhs = Matrix::zeros(2 * m, k);
    for c in 0..k {
        for p in 0..m {
            rhs.data[c * 2 * m + p] = br.get(p, c);
            rhs.data[c * 2 * m + m + p] = bi.get(p, c);
        }
    }
    let x = super::solve(&big, &rhs)?;
    let (mut xr, mut xi) = (Matrix::zeros(n, k), Matrix::zeros(n, k));
    for c in 0..k {
        for p in 0..n {
            xr.data[c * n + p] = x.data[c * 2 * n + p];
            xi.data[c * n + p] = x.data[c * 2 * n + n + p];
        }
    }
    Ok((xr, xi))
}

/// Builtins called with a complex sparse argument (or `sparse` with a complex one):
/// Ok(result) when answered here; Err(args) hands the call on, with complex sparse
/// arguments made full for builtins that do not know them.
pub fn overload(it: &mut Interpreter, name: &str, args: Vec<Value>, nargout: usize) -> std::result::Result<Result<Vec<Value>>, Vec<Value>> {
    let any_cs = args.iter().any(|v| matches!(v, Value::SparseComplex(_)));
    let cx = |v: &Value| matches!(v, Value::Complex(_) | Value::SparseComplex(_));
    if name == "sparse" && args.iter().any(cx) {
        return Ok(sparse_complex(it, &args, nargout));
    }
    if matches!(name, "pcg" | "bicgstab" | "gmres" | "minres" | "lsqr") && args.iter().any(cx) {
        return Ok(iterative(it, name, &args, nargout));
    }
    if name == "eigs" && (args.first().is_some_and(cx) || args.get(2).is_some_and(|v| matches!(v, Value::Complex(_)))) {
        return Ok(eigs(it, &args, nargout));
    }
    if name == "spdiags" && args.len() >= 3 && matches!(args[0], Value::Complex(_) | Value::SparseComplex(_)) {
        // spdiags(B, d, m, n) is linear in B
        return Ok((|| {
            let f = it.builtin_fn(name).ok_or_else(|| Error::msg("`spdiags` is not defined"))?;
            let (re, im) = crate::complex::parts(&args[0])?;
            let mut a = args.clone();
            a[0] = Value::Num(re);
            let r = f(it, a.clone(), 1)?.into_iter().next().ok_or_else(|| Error::msg("spdiags returned nothing"))?;
            a[0] = Value::Num(im);
            let i = f(it, a, 1)?.into_iter().next().ok_or_else(|| Error::msg("spdiags returned nothing"))?;
            Ok(vec![combine(r, i)?])
        })());
    }
    if !any_cs {
        return Err(args);
    }
    let one = |v: Value| Ok(vec![v]);
    if let Some(Value::SparseComplex(z)) = args.first() {
        let z = z.clone();
        let answer = match (name, args.len()) {
            ("full", 1) => Some(one(full(&z))),
            ("issparse", 1) => Some(one(Value::boolean(true))),
            ("isreal", 1) => Some(one(Value::boolean(false))),
            ("iscomplex", 1) => Some(one(Value::boolean(true))),
            ("nnz", 1) | ("nzmax", 1) => Some(one(Value::scalar(z.nnz().max(if name == "nzmax" { 1 } else { 0 }) as f64))),
            ("real", 1) => Some(one(value(z.re.clone()))),
            ("imag", 1) => Some(one(value(z.im.clone()))),
            ("conj", 1) => Some(one(make(z.re.clone(), z.im.map_nz(|x| -x)))),
            ("transpose", 1) => Some(one(z.transpose(false))),
            ("ctranspose", 1) => Some(one(z.transpose(true))),
            ("abs", 1) => {
                let t: Vec<_> = z.triplets().into_iter().map(|(r, c, a, b)| (r, c, a.hypot(b))).collect();
                Some(one(value(SparseMatrix::from_triplets(z.rows(), z.cols(), &t))))
            }
            ("spones", 1) => {
                let t: Vec<_> = z.triplets().into_iter().map(|(r, c, _, _)| (r, c, 1.0)).collect();
                Some(one(value(SparseMatrix::from_triplets(z.rows(), z.cols(), &t))))
            }
            ("nonzeros", 1) => {
                let t = z.triplets();
                Some(one(complex_val(Matrix::col_vec(t.iter().map(|e| e.2).collect()), Matrix::col_vec(t.iter().map(|e| e.3).collect()))))
            }
            ("find", 1) => Some(find(&z, nargout)),
            ("diag" | "tril" | "triu" | "sum", _) if args[1..].iter().all(|v| !matches!(v, Value::Complex(_) | Value::SparseComplex(_))) => {
                Some(linear(it, name, &z, &args, nargout))
            }
            _ => None,
        };
        if let Some(r) = answer {
            return Ok(r);
        }
    }
    Err(args.into_iter().map(densify).collect())
}

/// f(Z, …) = f(Re Z, …) + i·f(Im Z, …) for a builtin linear in its first argument.
fn linear(it: &mut Interpreter, name: &str, z: &ComplexSparse, args: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let f = it.builtin_fn(name).ok_or_else(|| Error::msg(format!("`{name}` is not defined")))?;
    let mut call = |part: &SparseMatrix| -> Result<Value> {
        let mut a = args.to_vec();
        a[0] = value(part.clone());
        f(it, a, nargout)?.into_iter().next().ok_or_else(|| Error::msg(format!("{name} returned nothing")))
    };
    let re = call(&z.re)?;
    let im = call(&z.im)?;
    Ok(vec![combine(re, im)?])
}

/// `find(Z)`, `[i, j] = find(Z)`, `[i, j, v] = find(Z)`.
pub(crate) fn find(z: &ComplexSparse, nargout: usize) -> Result<Vec<Value>> {
    let t = z.triplets();
    let col = |f: &dyn Fn(&Entry) -> f64| Matrix::col_vec(t.iter().map(f).collect());
    let shape = |m: Matrix| if z.rows() == 1 { Value::Num(m.transpose()) } else { Value::Num(m) };
    if nargout < 2 {
        let rows = z.rows();
        return Ok(vec![shape(col(&|e| (e.1 * rows + e.0 + 1) as f64))]);
    }
    let mut out = vec![shape(col(&|e| (e.0 + 1) as f64)), shape(col(&|e| (e.1 + 1) as f64))];
    if nargout >= 3 {
        let (re, im) = (col(&|e| e.2), col(&|e| e.3));
        out.push(if z.rows() == 1 { complex_val(re.transpose(), im.transpose()) } else { complex_val(re, im) });
    }
    Ok(out)
}

// ---------------------------------------------------------------- solvers on the real form

/// The real form [R −I; I R] of a complex matrix (sparse).
pub fn real_form(v: &Value) -> Result<SparseMatrix> {
    let (r, i) = sparse_parts(v)?;
    let (m, n) = (r.rows, r.cols);
    let mut trip = Vec::with_capacity(2 * (r.nnz() + i.nnz()));
    for (p, q, x) in r.triplets() {
        trip.push((p, q, x));
        trip.push((p + m, q + n, x));
    }
    for (p, q, x) in i.triplets() {
        trip.push((p, q + n, -x));
        trip.push((p + m, q, x));
    }
    Ok(SparseMatrix::from_triplets(2 * m, 2 * n, &trip))
}

/// [Re b; Im b] for each column of b.
fn stack(v: &Value) -> Result<Matrix> {
    let (re, im) = match v {
        Value::SparseComplex(z) => (z.re.dense().clone(), z.im.dense().clone()),
        v => crate::complex::parts(v)?,
    };
    let (m, k) = (re.rows, re.cols);
    let mut out = Matrix::zeros(2 * m, k);
    for c in 0..k {
        for p in 0..m {
            out.data[c * 2 * m + p] = re.get(p, c);
            out.data[c * 2 * m + m + p] = im.get(p, c);
        }
    }
    Ok(out)
}

/// The complex matrix whose real form is stacked as [Re; Im] (rows halved).
fn unstack(v: &Value) -> Result<Value> {
    let (re, im) = crate::complex::parts(v)?;
    let n = re.rows / 2;
    let k = re.cols;
    let (mut xr, mut xi) = (Matrix::zeros(n, k), Matrix::zeros(n, k));
    for c in 0..k {
        for p in 0..n {
            // a complex stacked vector [p; q] stands for p + i·q
            let (pr, pi) = (re.get(p, c), im.get(p, c));
            let (qr, qi) = (re.get(p + n, c), im.get(p + n, c));
            xr.data[c * n + p] = pr - qi;
            xi.data[c * n + p] = pi + qr;
        }
    }
    Ok(complex_val(xr, xi))
}

/// pcg, bicgstab, gmres, minres and lsqr with complex A, b, preconditioners or x0: the
/// same method on the real form (Hermitian A gives a symmetric real form, positive
/// definite when A is, so pcg and minres apply; norms and residuals are the same).
fn iterative(it: &mut Interpreter, name: &str, args: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let f = it.builtin_fn(name).ok_or_else(|| Error::msg(format!("`{name}` is not defined")))?;
    let pre_at = if name == "gmres" { 5 } else { 4 };
    let mut a = args.to_vec();
    for (k, v) in args.iter().enumerate() {
        let empty = v.size() == (0, 0) || v.text().is_some();
        if matches!(v, Value::Func(_)) {
            if k == 0 || k == pre_at || k == pre_at + 1 {
                return Err(Error::msg(format!("{name}: complex systems with function handles are not supported")).hint("give A (and M) as matrices"));
            }
            continue;
        }
        if empty {
            continue;
        }
        if k == 0 || k == pre_at || k == pre_at + 1 {
            a[k] = value(real_form(v)?);
        } else if k == 1 || k == pre_at + 2 {
            a[k] = Value::Num(stack(v)?);
        }
    }
    if matches!(args.first(), Some(v) if !matches!(v, Value::Complex(_) | Value::SparseComplex(_) | Value::Func(_))) {
        a[0] = value(real_form(&args[0])?);
    }
    let mut out = f(it, a, nargout)?;
    if let Some(x) = out.first_mut() {
        *x = unstack(x)?;
    }
    Ok(out)
}

/// eigs of a complex matrix (or with a complex sigma): eigs of the real form, whose
/// eigenvalues are those of A and their conjugates. An eigenvector [p; q] of the real
/// form gives p + i·q, an eigenvector of A for the same value or zero (then the value
/// belongs to conj(A) only); repeated vectors of one eigenvalue are reduced by
/// Gram–Schmidt.
fn eigs(it: &mut Interpreter, args: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let f = it.builtin_fn("eigs").ok_or_else(|| Error::msg("`eigs` is not defined"))?;
    let av = &args[0];
    if matches!(av, Value::Func(_)) {
        return Err(Error::msg("eigs: complex function handles are not supported"));
    }
    if args.get(1).is_some_and(|v| v.text().is_none() && !matches!(v, Value::Struct(_)) && matches!(v.size(), (r, c) if r * c > 1)) {
        return Err(Error::msg("eigs(A, B) with complex matrices is not supported yet"));
    }
    let (n, nc) = av.size();
    if n != nc {
        return Err(Error::msg(format!("eigs needs a square matrix, got {n}×{nc}")));
    }
    let k = match args.get(1) {
        Some(v) if v.text().is_none() && v.size() != (0, 0) => v.as_scalar()? as usize,
        _ => 6,
    }
    .min(n);
    // the selection: text, or a (complex) shift σ
    enum Sel {
        Abs(bool),
        Real(bool),
        Near(f64, f64),
    }
    let sel = match args.get(2) {
        Some(v) if v.text().is_some() => match v.text().unwrap_or_default().to_ascii_lowercase().as_str() {
            "largestabs" | "lm" => Sel::Abs(true),
            "smallestabs" | "sm" => Sel::Abs(false),
            "largestreal" | "lr" | "la" | "largestalgebraic" => Sel::Real(true),
            "smallestreal" | "sr" | "sa" | "smallestalgebraic" => Sel::Real(false),
            other => return Err(Error::msg(format!("eigs: sigma \"{other}\" is not supported for complex matrices")).hint("use \"largestabs\", \"smallestabs\", \"largestreal\", \"smallestreal\" or a number")),
        },
        Some(v) if v.size() != (0, 0) => {
            let p = crate::complex::to_pairs(v)?;
            if p.len() != 1 {
                return Err(Error::msg("eigs: sigma must be a scalar"));
            }
            Sel::Near(p[0].0, p[0].1)
        }
        _ => Sel::Abs(true),
    };
    let (sr, si) = if let Sel::Near(a, b) = sel { (a, b) } else { (0.0, 0.0) };
    // the shifted matrix A − σI, so that "smallestabs" finds the values nearest σ
    let shifted = if sr != 0.0 || si != 0.0 {
        let (r, i) = sparse_parts(av)?;
        let e = SparseMatrix::eye(n, n);
        value_of_parts(r.add(&e, 1.0, -sr), i.add(&e, 1.0, -si))
    } else {
        av.clone()
    };
    let big = value(real_form(&shifted)?);
    let how = match sel {
        Sel::Abs(true) => "largestabs",
        Sel::Abs(false) | Sel::Near(..) => "smallestabs",
        Sel::Real(true) => "largestreal",
        Sel::Real(false) => "smallestreal",
    };
    let mut a = vec![big, Value::scalar((2 * k).min(2 * n) as f64), Value::Str(how.into())];
    a.extend(args.iter().skip(3).cloned());
    let out = f(it, a, 2)?;
    let (vr, vi) = crate::complex::parts(&out[0])?;
    let (dr, di) = crate::complex::parts(&out[1])?;
    let m = vr.cols;
    // candidates: (λ, x)
    // (λ, x) with x an n-vector of (re, im)
    type Pair = ((f64, f64), Vec<(f64, f64)>);
    let mut found: Vec<Pair> = Vec::new();
    for c in 0..m {
        let lam = (dr.get(c, c) + sr, di.get(c, c) + si);
        let mut x: Vec<(f64, f64)> = (0..n)
            .map(|p| {
                let (pr, pi) = (vr.get(p, c), vi.get(p, c));
                let (qr, qi) = (vr.get(p + n, c), vi.get(p + n, c));
                (pr - qi, pi + qr)
            })
            .collect();
        let scale = (0..2 * n).map(|p| vr.get(p, c).powi(2) + vi.get(p, c).powi(2)).sum::<f64>().sqrt().max(f64::MIN_POSITIVE);
        // remove the parts along vectors already found for the same eigenvalue
        for (l, y) in &found {
            if (l.0 - lam.0).hypot(l.1 - lam.1) <= 1e-6 * lam.0.hypot(lam.1).max(1.0) {
                // ⟨y, x⟩ = Σ conj(y)·x
                let (mut cr, mut ci) = (0.0, 0.0);
                for (a, b) in y.iter().zip(&x) {
                    cr += a.0 * b.0 + a.1 * b.1;
                    ci += a.0 * b.1 - a.1 * b.0;
                }
                for (a, b) in y.iter().zip(x.iter_mut()) {
                    b.0 -= cr * a.0 - ci * a.1;
                    b.1 -= cr * a.1 + ci * a.0;
                }
            }
        }
        let nx = x.iter().map(|z| z.0 * z.0 + z.1 * z.1).sum::<f64>().sqrt();
        if nx <= 1e-6 * scale {
            continue;
        }
        for z in x.iter_mut() {
            z.0 /= nx;
            z.1 /= nx;
        }
        found.push((lam, x));
    }
    let key = |l: &(f64, f64)| match sel {
        Sel::Abs(true) => -l.0.hypot(l.1),
        Sel::Abs(false) => l.0.hypot(l.1),
        Sel::Real(true) => -l.0,
        Sel::Real(false) => l.0,
        Sel::Near(a, b) => (l.0 - a).hypot(l.1 - b),
    };
    found.sort_by(|a, b| key(&a.0).total_cmp(&key(&b.0)));
    found.truncate(k);
    let got = found.len();
    let d = complex_val(Matrix::col_vec(found.iter().map(|f| f.0 .0).collect()), Matrix::col_vec(found.iter().map(|f| f.0 .1).collect()));
    if nargout <= 1 {
        if got < k {
            return Err(Error::msg(format!("eigs: only {got} of the {k} requested eigenvalues converged")));
        }
        return Ok(vec![d]);
    }
    let mut v_re = Matrix::zeros(n, got);
    let mut v_im = Matrix::zeros(n, got);
    let mut d_re = Matrix::zeros(got, got);
    let mut d_im = Matrix::zeros(got, got);
    for (c, (l, x)) in found.iter().enumerate() {
        for (p, z) in x.iter().enumerate() {
            v_re.data[c * n + p] = z.0;
            v_im.data[c * n + p] = z.1;
        }
        d_re.set(c, c, l.0);
        d_im.set(c, c, l.1);
    }
    Ok(vec![complex_val(v_re, v_im), complex_val(d_re, d_im), Value::scalar(if got < k { 1.0 } else { 0.0 })])
}

fn value_of_parts(re: SparseMatrix, im: SparseMatrix) -> Value {
    make(re, im)
}

/// `sparse(Z)` and `sparse(i, j, v, …)` with complex values.
fn sparse_complex(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    match a.len() {
        1 => {
            let (re, im) = sparse_parts(&a[0])?;
            Ok(vec![make(re, im)])
        }
        3 | 5 | 6 => {
            let f = it.builtin_fn("sparse").ok_or_else(|| Error::msg("`sparse` is not defined"))?;
            if matches!(a[0], Value::Complex(_) | Value::SparseComplex(_)) || matches!(a[1], Value::Complex(_) | Value::SparseComplex(_)) {
                return Err(Error::msg("sparse(i, j, v): the indices must be real"));
            }
            let (vr, vi) = value_parts(&a[2])?;
            let mut call = |v: Value| -> Result<Value> {
                let mut args = a.to_vec();
                args[2] = super::full_value(&v);
                f(it, args, nargout)?.into_iter().next().ok_or_else(|| Error::msg("sparse returned nothing"))
            };
            let re = call(vr)?;
            let im = call(vi)?;
            Ok(vec![combine(re, im)?])
        }
        _ => Err(Error::msg("sparse takes 1, 2, 3, 5 or 6 arguments")),
    }
}
