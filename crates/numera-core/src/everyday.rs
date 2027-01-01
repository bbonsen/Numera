//! Everyday builtins that MATLAB users reach for first: array reordering (`flip`,
//! `rot90`, `sub2ind`, `mat2cell`), text (`strfind`, `strcmpi`, `strtok`, `sscanf`,
//! `dec2bin`), maths (`gcd`, `primes`, `nthroot`, `sind`), functions as values
//! (`func2str`, `str2func`, `structfun`, `plus`, `times`, …) and program control
//! (`assert`, `warning`, `input`, `pause`).
//!
//! Each builtin is one [`Spec`]: its name, the most arguments it takes, its help and its
//! function. [`max_args`] answers for `arity.rs` from the same table, so the two cannot
//! disagree.
//!
//! Functions that reorder elements (`flip`, `rot90`, `mat2cell`) work on element positions
//! and index the value with them, so they take every kind of array the indexing code
//! takes: numbers, logicals, characters, cells, structs, strings and integer classes.

use crate::ast::{BinOp, Expr};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use std::rc::Rc;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

/// One builtin: name, the most arguments it takes (None: it checks them itself), help
/// and function.
struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    // ---- arrays
    spec("logical", Some(1), "logical(x) — true where x is non-zero (NaN is an error)", logical),
    spec("flip", Some(2), "flip(A) — reverse the order of elements along the first dimension that is not 1; flip(A, dim) along dim", flip),
    spec("fliplr", Some(1), "fliplr(A) — reverse the columns (left to right)", fliplr),
    spec("flipud", Some(1), "flipud(A) — reverse the rows (top to bottom)", flipud),
    spec("rot90", Some(2), "rot90(A) — rotate a matrix 90° counterclockwise; rot90(A, k) by k·90°", rot90),
    spec("sub2ind", None, "ind = sub2ind(sz, r, c, …) — linear indices of subscripts in an array of size sz", sub2ind),
    spec("ind2sub", Some(2), "[r, c, …] = ind2sub(sz, ind) — subscripts of linear indices in an array of size sz", ind2sub),
    spec("mat2cell", Some(3), "C = mat2cell(A, r, c) — split A into a cell array of blocks with row sizes r and column sizes c", mat2cell),
    // ---- text
    spec("strfind", Some(2), "k = strfind(str, pat) — start positions of pat in str (overlapping); a cell array of strings gives a cell array", strfind),
    spec("strcmpi", Some(2), "strcmpi(a, b) — strcmp ignoring case", strcmpi),
    spec("strncmp", Some(3), "strncmp(a, b, n) — true if the first n characters are equal", strncmp),
    spec("strncmpi", Some(3), "strncmpi(a, b, n) — strncmp ignoring case", strncmpi),
    spec("strtok", Some(2), "[tok, rest] = strtok(str) — first word, split at white space; strtok(str, delims) at any of delims", strtok),
    spec("sscanf", Some(3), "A = sscanf(str, fmt) — read numbers from text with a format (%d %f %g %e %x %o %s %c, %*d skips); a column vector\n  sscanf(str, fmt, n) reads at most n values, sscanf(str, fmt, [m n]) fills an m-row matrix (n may be Inf);\n  [A, count, errmsg, nextindex] = sscanf(…) also gives how many values were read, a message when the format stopped matching, and where reading stopped", sscanf),
    spec("int2str", Some(1), "int2str(x) — x rounded to whole numbers, as text", int2str),
    spec("isspace", Some(1), "isspace(str) — true at white-space characters", isspace),
    spec("isletter", Some(1), "isletter(str) — true at letters", isletter),
    spec("dec2bin", Some(2), "dec2bin(d) — binary digits of non-negative whole numbers as text; dec2bin(d, n) at least n digits", dec2bin),
    spec("bin2dec", Some(1), "bin2dec(s) — the number written in binary digits (one per row of a character matrix)", bin2dec),
    spec("dec2hex", Some(2), "dec2hex(d) — hexadecimal digits of non-negative whole numbers as text; dec2hex(d, n) at least n digits", dec2hex),
    spec("hex2dec", Some(1), "hex2dec(s) — the number written in hexadecimal digits", hex2dec),
    spec("blanks", Some(1), "blanks(n) — n spaces", blanks),
    // ---- maths
    spec("gcd", Some(2), "gcd(a, b) — greatest common divisor, element-wise", gcd),
    spec("lcm", Some(2), "lcm(a, b) — least common multiple, element-wise", lcm),
    spec("primes", Some(1), "primes(n) — the prime numbers up to n, as a row", primes),
    spec("isprime", Some(1), "isprime(x) — true where x is a prime number", isprime),
    spec("nthroot", Some(2), "nthroot(x, n) — the real n-th root (negative x with odd n gives a negative root)", nthroot),
    spec("log1p", Some(1), "log1p(x) — log(1 + x), accurate for small x", log1p),
    spec("expm1", Some(1), "expm1(x) — exp(x) − 1, accurate for small x", expm1),
    spec("sind", Some(1), "sind(x) — sine of x in degrees (exact at multiples of 90°)", sind),
    spec("cosd", Some(1), "cosd(x) — cosine of x in degrees (exact at multiples of 90°)", cosd),
    spec("tand", Some(1), "tand(x) — tangent of x in degrees", tand),
    // ---- functions and structs
    spec("func2str", Some(1), "func2str(f) — the text of a function handle, e.g. '@(x)x+1' or 'sin'", func2str),
    spec("str2func", Some(1), "str2func(s) — a function handle from its name ('sin') or text ('@(x) x + 1')", str2func),
    spec("structfun", None, "structfun(f, s) — f applied to each field of a scalar struct, as a column; structfun(f, s, 'UniformOutput', false) gives a struct", structfun),
    spec("plus", Some(2), "plus(a, b) — a + b", plus),
    spec("minus", Some(2), "minus(a, b) — a - b", minus),
    spec("times", Some(2), "times(a, b) — a .* b", times),
    spec("rdivide", Some(2), "rdivide(a, b) — a ./ b", rdivide),
    spec("ldivide", Some(2), "ldivide(a, b) — a .\\ b", ldivide),
    spec("mtimes", Some(2), "mtimes(a, b) — a * b", mtimes),
    spec("mrdivide", Some(2), "mrdivide(a, b) — a / b", mrdivide),
    spec("mldivide", Some(2), "mldivide(a, b) — a \\ b", mldivide),
    spec("power", Some(2), "power(a, b) — a .^ b", power),
    spec("mpower", Some(2), "mpower(a, b) — a ^ b", mpower),
    spec("eq", Some(2), "eq(a, b) — a == b", eq),
    spec("ne", Some(2), "ne(a, b) — a ~= b", ne),
    spec("lt", Some(2), "lt(a, b) — a < b", lt),
    spec("le", Some(2), "le(a, b) — a <= b", le),
    spec("gt", Some(2), "gt(a, b) — a > b", gt),
    spec("ge", Some(2), "ge(a, b) — a >= b", ge),
    spec("and", Some(2), "and(a, b) — a & b", and),
    spec("or", Some(2), "or(a, b) — a | b", or),
    spec("not", Some(1), "not(a) — ~a", not),
    spec("uminus", Some(1), "uminus(a) — -a", uminus),
    spec("uplus", Some(1), "uplus(a) — +a", uplus),
    spec("ctranspose", Some(1), "ctranspose(A) — A' (the conjugate transpose)", ctranspose),
    // ---- program control
    spec("assert", None, "assert(cond) — an error unless cond is true; assert(cond, msg, values…) with a message formatted like sprintf", assert),
    spec("warning", None, "warning(msg, values…) — print a warning (formatted like sprintf) and go on; warning('off', id) and warning('on', id) are accepted", warning),
    spec("input", Some(2), "x = input(prompt) — ask for a value in the console and evaluate it; input(prompt, 's') gives the text", input),
    spec("pause", Some(1), "pause(n) — wait n seconds (Stop interrupts it); pause with no argument does not wait", pause),
    spec("format", Some(1), "format long — show 16 significant digits; format short (the default), shortG, longG, shortE, longE; format alone goes back to short", format),
    spec("display", Some(2), "display(x) — show a value with its name, as a statement without a semicolon does; display(x, name) with another name", display),
    spec("fileread", Some(1), "fileread(name) — the whole text of a file", fileread),
    spec("tempdir", Some(0), "tempdir — the folder for temporary files", tempdir),
];

/// The argument limit of a builtin of this module, for `arity.rs`.
pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
}

// ---------------------------------------------------------------- helpers

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn one(v: Value) -> Result<Vec<Value>> {
    Ok(vec![v])
}

fn mat(a: &[Value], i: usize) -> Result<Matrix> {
    arg(a, i)?.to_matrix()
}

/// The text of argument `i` (character rows arrive here as strings).
fn text(a: &[Value], i: usize) -> Result<String> {
    match arg(a, i)? {
        Value::Str(s) | Value::Char(s) => Ok(s.clone()),
        Value::CharMat(m) if m.rows <= 1 => Ok(m.data.iter().map(|&c| char::from_u32(c as u32).unwrap_or('?')).collect()),
        v => Err(Error::msg(format!("argument {} must be text, got {}", i + 1, v.type_name()))),
    }
}

/// Evaluate an expression built from `vals`, each standing in it as a hidden variable:
/// the reordering builtins use the language's own indexing this way.
fn eval_with(it: &mut Interpreter, vals: Vec<Value>, build: impl FnOnce(&[Expr]) -> Expr) -> Result<Value> {
    let names: Vec<String> = (0..vals.len()).map(|k| format!("#everyday{k}")).collect();
    for (n, v) in names.iter().zip(vals) {
        it.set_var(n, v);
    }
    let idents: Vec<Expr> = names.iter().map(|n| Expr::Ident(n.clone())).collect();
    let r = it.eval_expr(&build(&idents));
    for n in &names {
        it.clear_var(n);
    }
    r
}

/// `v(p)` for a matrix of positions `p` (1-based) of the same number of dimensions.
fn pick(it: &mut Interpreter, v: Value, p: Matrix) -> Result<Value> {
    eval_with(it, vec![v, Value::Num(p)], |e| Expr::Call(Box::new(e[0].clone()), vec![e[1].clone()]))
}

/// The positions 1…n laid out in the shape of `v`.
fn positions(v: &Value) -> Matrix {
    let dims = v.dims();
    Matrix::nd(&dims, (1..=dims.iter().product::<usize>()).map(|k| k as f64).collect())
}

/// `p` with its order reversed along dimension `dim` (0-based).
fn flip_matrix(p: &Matrix, dim: usize) -> Matrix {
    let dims = p.dims();
    if dim >= dims.len() {
        return p.clone();
    }
    let n = dims[dim];
    let stride: usize = dims[..dim].iter().product();
    let mut out = p.data.clone();
    for (k, x) in out.iter_mut().enumerate() {
        let i = (k / stride) % n;
        let src = k - i * stride + (n - 1 - i) * stride;
        *x = p.data[src];
    }
    p.same_shape(out.to_vec())
}

/// A dimension argument (1-based) as 0-based.
fn dim(v: &Value) -> Result<usize> {
    let d = v.as_scalar()?;
    if d < 1.0 || d.fract() != 0.0 || !d.is_finite() {
        return Err(Error::msg("the dimension must be a positive whole number"));
    }
    Ok(d as usize - 1)
}

/// `f` element by element on one or two numeric arguments (one may be a scalar).
fn map2(a: &[Value], name: &str, f: impl Fn(f64, f64) -> f64) -> Result<Matrix> {
    mat(a, 0)?.zip(&mat(a, 1)?, name, f)
}

fn bools(m: &Matrix, f: impl Fn(f64) -> bool) -> Value {
    Value::Bool(m.map(|x| f(x) as u8 as f64))
}

// ---------------------------------------------------------------- arrays

fn logical(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    match arg(&a, 0)? {
        Value::Bool(m) => one(Value::Bool(m.clone())),
        Value::Num(_) | Value::Typed(_) | Value::Sparse(_) => {
            let m = mat(&a, 0)?;
            if m.data.iter().any(|x| x.is_nan()) {
                return Err(Error::msg("NaN cannot be converted to logical").hint("e.g. x(isnan(x)) = 0 first"));
            }
            one(bools(&m, |x| x != 0.0))
        }
        v => Err(Error::msg(format!("logical: cannot convert a {} to logical", v.type_name()))),
    }
}

fn flip(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    let p = positions(&v);
    let d = match a.get(1) {
        Some(d) => dim(d)?,
        None => crate::nd::default_dim(&p),
    };
    one(pick(it, v, flip_matrix(&p, d))?)
}

fn fliplr(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    let p = positions(&v);
    one(pick(it, v, flip_matrix(&p, 1))?)
}

fn flipud(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    let p = positions(&v);
    one(pick(it, v, flip_matrix(&p, 0))?)
}

fn rot90(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    if v.dims().len() > 2 {
        return Err(Error::msg("rot90 needs a matrix").hint("for N-D arrays use permute and flip"));
    }
    let k = match a.get(1) {
        Some(k) => {
            let k = k.as_scalar()?;
            if k.fract() != 0.0 {
                return Err(Error::msg("rot90: k must be a whole number"));
            }
            (k as i64).rem_euclid(4)
        }
        None => 1,
    };
    let p = positions(&v);
    // the positions turned, then the value transposed where the turn swaps rows and columns
    let turned = match k {
        0 => return one(v),
        2 => return one(pick(it, v, flip_matrix(&flip_matrix(&p, 0), 1))?),
        1 => flip_matrix(&p.transpose(), 0),
        _ => flip_matrix(&p.transpose(), 1),
    };
    // v(turned) keeps the orientation of a vector v, so index the transposed value with
    // positions of the transposed layout instead
    let t = eval_with(it, vec![v], |e| Expr::Transpose(Box::new(e[0].clone())))?;
    let pt = p.transpose();
    // position of each element of v within t: turned holds positions in v's layout
    let mut where_in_t = vec![0usize; p.data.len()];
    for (k, &x) in pt.data.iter().enumerate() {
        where_in_t[x as usize - 1] = k + 1;
    }
    let q = turned.map(|x| where_in_t[x as usize - 1] as f64);
    one(pick(it, t, q)?)
}

fn sub2ind(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let sz = mat(&a, 0)?.data;
    let subs: Vec<Matrix> = (1..a.len()).map(|i| mat(&a, i)).collect::<Result<_>>()?;
    let Some(first) = subs.first() else { return Err(Error::msg("sub2ind needs subscripts")) };
    if subs.iter().any(|s| s.numel() != first.numel()) {
        return Err(Error::msg("the subscripts must all have the same number of elements"));
    }
    let mut out = first.clone();
    for k in 0..first.numel() {
        let (mut ind, mut stride) = (0.0, 1.0);
        for (d, s) in subs.iter().enumerate() {
            let x = s.data[k];
            // the last subscript runs over all remaining dimensions
            let extent: f64 = if d + 1 == subs.len() { sz[d.min(sz.len())..].iter().product::<f64>().max(if d < sz.len() { 0.0 } else { 1.0 }) } else { sz.get(d).copied().unwrap_or(1.0) };
            if x < 1.0 || x.fract() != 0.0 || x > extent {
                return Err(Error::msg(format!("subscript {} is out of range", crate::value::fmt_num(x))));
            }
            ind += (x - 1.0) * stride;
            stride *= sz.get(d).copied().unwrap_or(1.0);
        }
        out.data[k] = ind + 1.0;
    }
    one(Value::Num(out))
}

fn ind2sub(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let sz = mat(&a, 0)?.data;
    let ind = mat(&a, 1)?;
    let total: f64 = sz.iter().product();
    let n = nargout.max(1);
    // with fewer outputs than dimensions, the last output runs over the rest
    let mut ext: Vec<f64> = (0..n).map(|d| sz.get(d).copied().unwrap_or(1.0)).collect();
    if n < sz.len() {
        ext[n - 1] = sz[n - 1..].iter().product();
    }
    let mut outs: Vec<Matrix> = vec![ind.clone(); n];
    for k in 0..ind.numel() {
        let x = ind.data[k];
        if x < 1.0 || x.fract() != 0.0 || x > total {
            return Err(Error::msg(format!("index {} is out of range", crate::value::fmt_num(x))));
        }
        let mut rest = x - 1.0;
        for d in 0..n {
            let e = if d + 1 == n { f64::INFINITY } else { ext[d] };
            outs[d].data[k] = if e.is_finite() { rest % e } else { rest } + 1.0;
            if e.is_finite() {
                rest = (rest / e).floor();
            }
        }
    }
    Ok(outs.into_iter().map(Value::Num).collect())
}

fn mat2cell(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    let (rows, cols) = v.size();
    let r = mat(&a, 1)?.data;
    let c = match a.get(2) {
        Some(c) => c.to_matrix()?.data,
        None => vec![cols as f64].into(),
    };
    let sum = |x: &[f64]| x.iter().sum::<f64>() as usize;
    if sum(&r) != rows || sum(&c) != cols || r.iter().chain(&c).any(|x| *x < 0.0 || x.fract() != 0.0) {
        return Err(Error::msg(format!("mat2cell: the block sizes must add up to the size of A ({rows}×{cols})")));
    }
    let mut data = vec![Value::Num(Matrix::empty()); r.len() * c.len()];
    let mut c0 = 0;
    for (j, &cw) in c.iter().enumerate() {
        let mut r0 = 0;
        for (i, &rh) in r.iter().enumerate() {
            let rr = Matrix::row_vec((r0..r0 + rh as usize).map(|x| x as f64 + 1.0).collect());
            let cc = Matrix::row_vec((c0..c0 + cw as usize).map(|x| x as f64 + 1.0).collect());
            data[j * r.len() + i] = eval_with(it, vec![v.clone(), Value::Num(rr), Value::Num(cc)], |e| Expr::Call(Box::new(e[0].clone()), vec![e[1].clone(), e[2].clone()]))?;
            r0 += rh as usize;
        }
        c0 += cw as usize;
    }
    one(Value::Cell(Rc::new(crate::containers::CellArray::new(r.len(), c.len(), data))))
}

// ---------------------------------------------------------------- text

/// `f` on each text of a string, a string array or a cell array of strings: one answer,
/// or a cell array of answers.
fn per_text(v: &Value, f: &dyn Fn(&str) -> Result<Value>) -> Result<Value> {
    match v {
        Value::Str(s) | Value::Char(s) => f(s),
        Value::Cell(c) => {
            let data = c.data.iter().map(|x| per_text(x, f)).collect::<Result<Vec<_>>>()?;
            Ok(Value::Cell(Rc::new(crate::containers::CellArray::new(c.rows, c.cols, data))))
        }
        v => Err(Error::msg(format!("expected text, got {}", v.type_name()))),
    }
}

fn strfind(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let pat: Vec<char> = text(&a, 1)?.chars().collect();
    let r = per_text(arg(&a, 0)?, &|s| {
        let s: Vec<char> = s.chars().collect();
        let found: Vec<f64> = if pat.is_empty() || pat.len() > s.len() {
            Vec::new()
        } else {
            (0..=s.len() - pat.len()).filter(|&i| s[i..i + pat.len()] == pat[..]).map(|i| i as f64 + 1.0).collect()
        };
        Ok(Value::Num(if found.is_empty() { Matrix::empty() } else { Matrix::row_vec(found) }))
    })?;
    one(r)
}

/// strcmp-like comparison of two texts, cells of texts element by element (or against
/// one text), anything else unequal.
fn compare(a: &[Value], eq: &dyn Fn(&str, &str) -> bool) -> Result<Vec<Value>> {
    let t = |v: &Value| match v {
        Value::Str(s) | Value::Char(s) => Some(s.clone()),
        _ => None,
    };
    let test = |x: &Value, y: &Value| matches!((t(x), t(y)), (Some(p), Some(q)) if eq(&p, &q)) as u8 as f64;
    let (x, y) = (arg(a, 0)?, arg(a, 1)?);
    one(match (x, y) {
        (Value::Cell(c), Value::Cell(d)) if c.numel() == d.numel() => Value::Bool(Matrix::new(c.rows, c.cols, c.data.iter().zip(&d.data).map(|(p, q)| test(p, q)).collect())),
        (Value::Cell(c), y) | (y, Value::Cell(c)) => Value::Bool(Matrix::new(c.rows, c.cols, c.data.iter().map(|p| test(p, y)).collect())),
        (Value::Strs(s), y) | (y, Value::Strs(s)) => Value::Bool(Matrix::new(s.rows, s.cols, s.data.iter().map(|p| test(&Value::Str(p.clone()), y)).collect())),
        (x, y) => Value::boolean(test(x, y) != 0.0),
    })
}

fn strcmpi(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    compare(&a, &|p, q| p.to_lowercase() == q.to_lowercase())
}

fn first_n(a: &[Value]) -> Result<usize> {
    let n = arg(a, 2)?.as_scalar()?;
    if n < 0.0 || n.fract() != 0.0 {
        return Err(Error::msg("n must be a non-negative whole number"));
    }
    Ok(n as usize)
}

/// The first n characters equal (texts shorter than n are equal only if they are the
/// same text, as in MATLAB).
fn prefix_eq(p: &str, q: &str, n: usize) -> bool {
    let (p, q): (Vec<char>, Vec<char>) = (p.chars().collect(), q.chars().collect());
    if p.len() < n || q.len() < n {
        return p == q;
    }
    p[..n] == q[..n]
}

fn strncmp(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let n = first_n(&a)?;
    compare(&a, &|p, q| prefix_eq(p, q, n))
}

fn strncmpi(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let n = first_n(&a)?;
    compare(&a, &|p, q| prefix_eq(&p.to_lowercase(), &q.to_lowercase(), n))
}

fn strtok(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let s: Vec<char> = text(&a, 0)?.chars().collect();
    let delims: Vec<char> = match a.get(1) {
        Some(_) => text(&a, 1)?.chars().collect(),
        None => vec![' ', '\t', '\n', '\r', '\u{b}', '\u{c}', '\0'],
    };
    let is_d = |c: &char| delims.contains(c);
    let start = s.iter().position(|c| !is_d(c)).unwrap_or(s.len());
    let end = s[start..].iter().position(is_d).map_or(s.len(), |k| start + k);
    let tok: String = s[start..end].iter().collect();
    let rest: String = s[end..].iter().collect();
    // a string gives strings, a character vector character vectors
    if matches!(a[0], Value::Str(_)) {
        return Ok(vec![Value::Str(tok), Value::Str(rest)]);
    }
    Ok(vec![Value::Char(tok), Value::Char(rest)])
}

fn sscanf(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let s: Vec<char> = text(&a, 0)?.chars().collect();
    let fmt: Vec<char> = text(&a, 1)?.chars().collect();
    let size = match a.get(2) {
        Some(v) => v.to_matrix()?.data.to_vec(),
        None => vec![f64::INFINITY],
    };
    let limit = size.iter().product::<f64>();
    let mut out: Vec<f64> = Vec::new();
    let mut all_text = true;
    let mut pos = 0;
    let skip_ws = |pos: &mut usize| {
        while s.get(*pos).is_some_and(|c| c.is_whitespace()) {
            *pos += 1;
        }
    };
    'cycle: loop {
        let start_pos = pos;
        let mut i = 0;
        while i < fmt.len() {
            if (out.len() as f64) >= limit {
                break 'cycle;
            }
            let c = fmt[i];
            if c.is_whitespace() {
                skip_ws(&mut pos);
                i += 1;
                continue;
            }
            if c != '%' || fmt.get(i + 1) == Some(&'%') {
                // a literal must match
                if s.get(pos) != Some(&c) {
                    break 'cycle;
                }
                pos += 1;
                i += if c == '%' { 2 } else { 1 };
                continue;
            }
            let (spec, conv, j) = crate::builtins::FmtSpec::parse(&fmt, i + 1)?;
            i = j + 1;
            let skip = spec.star_width;
            let width = if spec.width > 0 { spec.width } else { usize::MAX };
            if conv != 'c' {
                skip_ws(&mut pos);
            }
            let take = |pos: usize, ok: &dyn Fn(usize, char) -> bool| -> usize {
                let mut e = pos;
                while e < s.len() && e - pos < width && ok(e - pos, s[e]) {
                    e += 1;
                }
                e
            };
            match conv {
                'd' | 'i' | 'u' | 'f' | 'g' | 'e' | 'x' | 'o' | 'E' | 'G' => {
                    let end = match conv {
                        'd' | 'u' | 'i' => take(pos, &|k, ch| ch.is_ascii_digit() || (k == 0 && matches!(ch, '+' | '-'))),
                        'x' => take(pos, &|_, ch| ch.is_ascii_hexdigit()),
                        'o' => take(pos, &|_, ch| ('0'..='7').contains(&ch)),
                        _ => float_end(&s, pos, width),
                    };
                    let word: String = s[pos..end].iter().collect();
                    let x = match conv {
                        'x' => u64::from_str_radix(&word, 16).ok().map(|v| v as f64),
                        'o' => u64::from_str_radix(&word, 8).ok().map(|v| v as f64),
                        _ => parse_float(&word),
                    };
                    let Some(x) = x else { break 'cycle };
                    pos = end;
                    if !skip {
                        out.push(x);
                        all_text = false;
                    }
                }
                's' => {
                    let end = take(pos, &|_, ch| !ch.is_whitespace());
                    if end == pos {
                        break 'cycle;
                    }
                    if !skip {
                        out.extend(s[pos..end].iter().map(|&ch| ch as u32 as f64));
                    }
                    pos = end;
                }
                'c' => {
                    let n = if spec.width > 0 { spec.width } else { 1 };
                    if pos + n > s.len() {
                        break 'cycle;
                    }
                    if !skip {
                        out.extend(s[pos..pos + n].iter().map(|&ch| ch as u32 as f64));
                    }
                    pos += n;
                }
                o => return Err(Error::msg(format!("sscanf: unsupported conversion %{o}"))),
            }
        }
        // the format repeats while it reads more of the text
        if pos >= s.len() || pos == start_pos {
            break;
        }
    }
    // [A, count, errmsg, nextindex]
    let count = Value::scalar(out.len() as f64);
    let errmsg = Value::Char(if pos < s.len() { "Matching failure in format.".into() } else { String::new() });
    let next = Value::scalar((pos + 1) as f64);
    if all_text && !out.is_empty() {
        return Ok(vec![Value::Char(out.iter().map(|&x| char::from_u32(x as u32).unwrap_or('?')).collect()), count, errmsg, next]);
    }
    // sscanf(str, fmt, [m n]) fills an m-row matrix column by column (n may be Inf)
    let a = match size.as_slice() {
        [m, _] if m.is_finite() && *m >= 1.0 => {
            let m = *m as usize;
            let n = out.len().div_ceil(m);
            out.resize(m * n, 0.0);
            Matrix::new(m, n, out)
        }
        _ => Matrix::col_vec(out),
    };
    Ok(vec![Value::Num(a), count, errmsg, next])
}

/// Where a floating-point number written from `pos` ends (sign, digits, point,
/// exponent, Inf, NaN), within `width` characters.
fn float_end(s: &[char], pos: usize, width: usize) -> usize {
    let lim = s.len().min(pos.saturating_add(width));
    let mut e = pos;
    if e < lim && matches!(s[e], '+' | '-') {
        e += 1;
    }
    for word in ["Inf", "inf", "NaN", "nan"] {
        let w: Vec<char> = word.chars().collect();
        if s[e..lim].starts_with(&w) {
            return e + w.len();
        }
    }
    let digits_from = e;
    while e < lim && s[e].is_ascii_digit() {
        e += 1;
    }
    if e < lim && s[e] == '.' {
        e += 1;
        while e < lim && s[e].is_ascii_digit() {
            e += 1;
        }
    }
    if e == digits_from || (e == digits_from + 1 && s[digits_from] == '.') {
        return pos;
    }
    if e < lim && matches!(s[e], 'e' | 'E') {
        let mut k = e + 1;
        if k < lim && matches!(s[k], '+' | '-') {
            k += 1;
        }
        if k < lim && s[k].is_ascii_digit() {
            while k < lim && s[k].is_ascii_digit() {
                k += 1;
            }
            e = k;
        }
    }
    e
}

fn parse_float(w: &str) -> Option<f64> {
    if w.is_empty() || w == "+" || w == "-" {
        return None;
    }
    w.parse().ok()
}

fn int2str(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    // integers are whole already (int64/uint64 keep every digit)
    if let Some(v @ Value::Typed(t)) = a.first() {
        if t.class.is_int() {
            return it.call_named("num2str", vec![v.clone()], 1);
        }
    }
    let m = mat(&a, 0)?.map(f64::round);
    let r = it.call_named("num2str", vec![Value::Num(m)], 1)?;
    Ok(r)
}

/// A logical row (or matrix) over the characters of a text.
fn char_test(a: &[Value], f: impl Fn(char) -> bool) -> Result<Vec<Value>> {
    match arg(a, 0)? {
        Value::Str(s) | Value::Char(s) => one(Value::Bool(Matrix::row_vec(s.chars().map(|c| f(c) as u8 as f64).collect()))),
        Value::CharMat(m) => one(Value::Bool(m.map(|x| char::from_u32(x as u32).is_some_and(&f) as u8 as f64))),
        v => one(Value::Bool(v.to_matrix().map(|m| m.map(|_| 0.0)).unwrap_or_else(|_| Matrix::scalar(0.0)))),
    }
}

fn isspace(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    char_test(&a, |c| c.is_whitespace())
}

fn isletter(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    char_test(&a, char::is_alphabetic)
}

/// Non-negative whole numbers in base `radix`, padded to the same width (at least
/// `min`): a character row, or a character matrix with one row per number.
fn to_base(a: &[Value], radix: u32, upper: bool) -> Result<Vec<Value>> {
    let d = mat(a, 0)?;
    let min = match a.get(1) {
        Some(n) => n.as_scalar()?.max(0.0) as usize,
        None => 0,
    };
    let mut rows = Vec::with_capacity(d.numel());
    for &x in &d.data {
        if x < 0.0 || x.fract() != 0.0 || !x.is_finite() {
            return Err(Error::msg("the numbers must be non-negative whole numbers"));
        }
        let v = x as u64;
        rows.push(match (radix, upper) {
            (2, _) => format!("{v:b}"),
            (16, true) => format!("{v:X}"),
            _ => format!("{v:x}"),
        });
    }
    let width = rows.iter().map(String::len).max().unwrap_or(0).max(min);
    let rows: Vec<String> = rows.into_iter().map(|r| format!("{r:0>width$}")).collect();
    one(match rows.len() {
        1 => Value::Char(rows[0].clone()),
        _ => crate::value::char_padded(&rows),
    })
}

/// Text in base `radix` to numbers, one per row.
fn from_base(a: &[Value], radix: u32) -> Result<Vec<Value>> {
    let rows: Vec<String> = match arg(a, 0)? {
        Value::Str(s) | Value::Char(s) => vec![s.clone()],
        Value::CharMat(m) => crate::value::char_rows(m),
        Value::Cell(c) => c.data.iter().map(|v| v.as_str().map(str::to_string)).collect::<Result<_>>()?,
        Value::Strs(s) => s.data.clone(),
        v => return Err(Error::msg(format!("expected text, got {}", v.type_name()))),
    };
    let vals = rows
        .iter()
        .map(|r| {
            let digits: String = r.chars().filter(|c| !c.is_whitespace()).collect();
            if digits.is_empty() {
                return Ok(0.0);
            }
            u64::from_str_radix(&digits, radix).map(|v| v as f64).map_err(|_| Error::msg(format!("`{r}` is not a number in base {radix}")))
        })
        .collect::<Result<Vec<_>>>()?;
    one(Value::Num(Matrix::col_vec(vals)))
}

fn dec2bin(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    to_base(&a, 2, false)
}

fn bin2dec(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    from_base(&a, 2)
}

fn dec2hex(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    to_base(&a, 16, true)
}

fn hex2dec(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    from_base(&a, 16)
}

fn blanks(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let n = arg(&a, 0)?.as_scalar()?;
    if n < 0.0 || n.fract() != 0.0 {
        return Err(Error::msg("blanks needs a non-negative whole number"));
    }
    one(Value::Char(" ".repeat(n as usize)))
}

// ---------------------------------------------------------------- maths

fn whole(name: &str, x: f64) -> Result<f64> {
    if x.fract() != 0.0 || !x.is_finite() {
        return Err(Error::msg(format!("{name} needs whole numbers, got {}", crate::value::fmt_num(x))));
    }
    Ok(x)
}

fn gcd_f(a: f64, b: f64) -> f64 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0.0 {
        (a, b) = (b, a % b);
    }
    a
}

fn gcd(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    for m in [mat(&a, 0)?, mat(&a, 1)?] {
        for &x in &m.data {
            whole("gcd", x)?;
        }
    }
    one(Value::Num(map2(&a, "gcd", gcd_f)?))
}

fn lcm(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    for m in [mat(&a, 0)?, mat(&a, 1)?] {
        for &x in &m.data {
            whole("lcm", x)?;
        }
    }
    one(Value::Num(map2(&a, "lcm", |x, y| if x == 0.0 || y == 0.0 { 0.0 } else { (x * y).abs() / gcd_f(x, y) })?))
}

fn primes(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let n = arg(&a, 0)?.as_scalar()?;
    if n > 1e9 {
        return Err(Error::msg("primes: n is too large (at most 1e9)"));
    }
    let n = if n < 2.0 { 0 } else { n.floor() as usize };
    let mut sieve = vec![true; n + 1];
    let mut out = Vec::new();
    for k in 2..=n {
        if sieve[k] {
            out.push(k as f64);
            let mut j = k * k;
            while j <= n {
                sieve[j] = false;
                j += k;
            }
        }
    }
    one(Value::Num(if out.is_empty() { Matrix::zeros(1, 0) } else { Matrix::row_vec(out) }))
}

fn is_prime(x: f64) -> bool {
    if x < 2.0 || x.fract() != 0.0 || !x.is_finite() {
        return false;
    }
    let n = x as u64;
    if n < 4 {
        return true;
    }
    if n.is_multiple_of(2) {
        return false;
    }
    let mut d: u64 = 3;
    while d * d <= n {
        if n.is_multiple_of(d) {
            return false;
        }
        d += 2;
    }
    true
}

fn isprime(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    if m.data.iter().any(|x| *x < 0.0 || x.fract() != 0.0) {
        return Err(Error::msg("isprime needs non-negative whole numbers"));
    }
    one(bools(&m, is_prime))
}

fn nthroot(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let n = mat(&a, 1)?;
    if n.data.iter().any(|x| x.fract() != 0.0) {
        return Err(Error::msg("nthroot: n must be whole numbers"));
    }
    let bad = std::cell::Cell::new(false);
    let r = map2(&a, "nthroot", |x, n| {
        if x < 0.0 && n % 2.0 == 0.0 {
            bad.set(true);
            return f64::NAN;
        }
        let r = x.abs().powf(1.0 / n).copysign(x);
        // one Newton step makes exact roots exact (nthroot(27, 3) is 3)
        if r != 0.0 && r.is_finite() && n.is_finite() && n != 0.0 {
            let c = r - (r.powf(n) - x) / (n * r.powf(n - 1.0));
            if c.is_finite() { c } else { r }
        } else {
            r
        }
    })?;
    if bad.get() {
        return Err(Error::msg("nthroot: a negative x needs an odd n").hint("for complex roots use x^(1/n)"));
    }
    one(Value::Num(r))
}

fn log1p(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let m = mat(&a, 0)?;
    if m.data.iter().any(|&x| x < -1.0) {
        return Err(Error::msg("log1p: x must be at least -1 (the result would be complex)"));
    }
    one(Value::Num(m.map(f64::ln_1p)))
}

fn expm1(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    one(Value::Num(mat(&a, 0)?.map(f64::exp_m1)))
}

/// sin of x degrees, exact at multiples of 90 and 30 (sind(180) is 0, not 1.2e-16).
fn sin_deg(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let r = x.rem_euclid(360.0);
    if r == 0.0 || r == 180.0 {
        0.0
    } else if r == 90.0 {
        1.0
    } else if r == 270.0 {
        -1.0
    } else if r == 30.0 || r == 150.0 {
        0.5
    } else if r == 210.0 || r == 330.0 {
        -0.5
    } else {
        r.to_radians().sin()
    }
}

fn sind(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    one(Value::Num(mat(&a, 0)?.map(sin_deg)))
}

fn cosd(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    one(Value::Num(mat(&a, 0)?.map(|x| sin_deg(x + 90.0))))
}

fn tand(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    one(Value::Num(mat(&a, 0)?.map(|x| {
        let r = x.rem_euclid(180.0);
        match r {
            _ if !x.is_finite() => f64::NAN,
            0.0 => 0.0,
            90.0 => f64::INFINITY,
            45.0 => 1.0,
            135.0 => -1.0,
            _ => r.to_radians().tan(),
        }
    })))
}

// ---------------------------------------------------------------- functions

fn func2str(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    match arg(&a, 0)? {
        Value::Func(f) => one(Value::Char(match &**f {
            Function::Named(n) => n.clone(),
            Function::Anon { params, body, .. } => format!("@({}){}", params.join(","), crate::unparse::expr(body)),
        })),
        v => Err(Error::msg(format!("func2str needs a function handle, got {}", v.type_name()))),
    }
}

fn str2func(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let s = text(&a, 0)?;
    let s = s.trim();
    if s.starts_with('@') {
        return it.eval_text(s, 1);
    }
    if s.is_empty() || !s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
        return Err(Error::msg(format!("str2func: `{s}` is not a function name")).hint("give a name such as 'sin' or an anonymous function such as '@(x) x + 1'"));
    }
    one(Value::Func(Rc::new(Function::Named(s.to_string()))))
}

fn structfun(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let f = match arg(&a, 0)? {
        Value::Func(f) => f.clone(),
        v => return Err(Error::msg(format!("structfun needs a function handle first, got {}", v.type_name()))),
    };
    let s = match arg(&a, 1)? {
        Value::Struct(s) if s.numel() == 1 => s.clone(),
        _ => return Err(Error::msg("structfun needs a scalar struct").hint("for a struct array use arrayfun")),
    };
    let mut uniform = true;
    let mut k = 2;
    while k < a.len() {
        let key = text(&a, k)?;
        let val = arg(&a, k + 1)?;
        match key.to_lowercase().as_str() {
            "uniformoutput" => uniform = val.is_true(),
            "errorhandler" => {}
            _ => return Err(Error::msg(format!("structfun: unknown option \"{key}\""))),
        }
        k += 2;
    }
    let mut results = Vec::with_capacity(s.fields.len());
    for f_name in &s.fields {
        let v = s.get(0, f_name).cloned().unwrap_or_else(crate::containers::empty);
        let r = it.call_function(&f, vec![v], 1)?.into_iter().next().ok_or_else(|| Error::msg("structfun: the function returned nothing"))?;
        results.push(r);
    }
    if uniform {
        let mut out = Vec::with_capacity(results.len());
        let mut logical = !results.is_empty();
        for (r, name) in results.iter().zip(&s.fields) {
            logical &= matches!(r, Value::Bool(_));
            match r.to_matrix() {
                Ok(m) if m.numel() == 1 => out.push(m.data[0]),
                _ => {
                    return Err(Error::msg(format!("structfun: the result for field `{name}` is not a scalar")).hint("use structfun(f, s, 'UniformOutput', false)"));
                }
            }
        }
        let m = Matrix::col_vec(out);
        return one(if logical { Value::Bool(m) } else { Value::Num(m) });
    }
    let mut out = (*s).clone();
    for (name, r) in s.fields.iter().zip(results) {
        out.set(0, name, r);
    }
    one(Value::Struct(Rc::new(out)))
}

fn bin(a: &[Value], op: BinOp) -> Result<Vec<Value>> {
    one(crate::interp::binary(op, arg(a, 0)?, arg(a, 1)?)?)
}

fn plus(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Add)
}
fn minus(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Sub)
}
fn times(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::ElMul)
}
fn rdivide(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::ElDiv)
}
fn ldivide(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::ElLDiv)
}
fn mtimes(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::MatMul)
}
fn mrdivide(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::MatDiv)
}
fn mldivide(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::MatLDiv)
}
fn power(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::ElPow)
}
fn mpower(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::MatPow)
}
fn eq(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Eq)
}
fn ne(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Ne)
}
fn lt(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Lt)
}
fn le(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Le)
}
fn gt(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Gt)
}
fn ge(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Ge)
}
fn and(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::And)
}
fn or(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    bin(&a, BinOp::Or)
}

/// A unary operator through the language itself (`~x`, `-x`, `+x`, `x'`).
fn unary_expr(it: &mut Interpreter, a: Vec<Value>, build: fn(Box<Expr>) -> Expr) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?.clone();
    one(eval_with(it, vec![v], |e| build(Box::new(e[0].clone())))?)
}

fn not(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    unary_expr(it, a, |e| Expr::Unary(crate::ast::UnOp::Not, e))
}
fn uminus(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    unary_expr(it, a, |e| Expr::Unary(crate::ast::UnOp::Neg, e))
}
fn uplus(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    unary_expr(it, a, |e| Expr::Unary(crate::ast::UnOp::Plus, e))
}
fn ctranspose(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    unary_expr(it, a, Expr::Transpose)
}

// ---------------------------------------------------------------- program control

/// `fmt` with `args` formatted like sprintf (the text alone when there are none, so a
/// message with `%` in it is kept).
fn message(a: &[Value]) -> Result<String> {
    if a.len() == 1 {
        return a[0].as_str().map(str::to_string);
    }
    crate::builtins::sprintf(a)
}

fn assert(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let cond = arg(&a, 0)?;
    let ok = match cond {
        Value::Num(m) | Value::Bool(m) => m.data.iter().all(|&x| x != 0.0 && !x.is_nan()),
        v => v.is_true(),
    };
    if ok {
        return Ok(vec![]);
    }
    if a.len() < 2 {
        return Err(Error::msg("Assertion failed."));
    }
    // assert(cond, 'pkg:id', msg, …) sets an identifier
    let first = a[1].as_str()?;
    let is_id = a.len() > 2 && first.contains(':') && !first.contains(char::is_whitespace) && !first.contains('%');
    let mut e = Error::msg(message(&a[if is_id { 2 } else { 1 }..])?);
    if is_id {
        e.info.identifier = Some(first.to_string());
    }
    Err(Error { col: e.col.or(Some(0)), ..e })
}

fn warning(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.is_empty() {
        return Ok(vec![]);
    }
    let first = a[0].as_str()?;
    // warning('off', id), warning('on', 'all'), warning('query', …): nothing to switch here
    if matches!(first, "on" | "off" | "query" | "error") && a.len() <= 2 {
        return Ok(vec![]);
    }
    let is_id = a.len() > 1 && first.contains(':') && !first.contains(char::is_whitespace) && !first.contains('%');
    let msg = message(&a[if is_id { 1 } else { 0 }..])?;
    it.last_warning = (msg.clone(), if is_id { first.to_string() } else { String::new() });
    it.print(&format!("Warning: {msg}\n"));
    Ok(vec![])
}

fn input(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let prompt = match a.first() {
        Some(_) => text(&a, 0)?,
        None => String::new(),
    };
    let as_text = match a.get(1) {
        Some(_) => text(&a, 1)? == "s",
        None => false,
    };
    it.flush_output();
    use std::io::Write;
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let n = std::io::stdin().read_line(&mut line).map_err(|e| Error::msg(format!("input: {e}")))?;
    if n == 0 {
        return Err(Error::msg("input: there is no console to read from").hint("input works when Numera runs a script in a terminal"));
    }
    let line = line.trim_end_matches(['\n', '\r']).to_string();
    if as_text {
        return one(Value::Char(line));
    }
    if line.trim().is_empty() {
        return one(Value::Num(Matrix::empty()));
    }
    it.eval_text(&line, 1)
}

fn pause(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    // as in MATLAB, the figures are drawn before the wait (a loop of plot and pause animates)
    it.draw_now();
    let secs = match a.first() {
        None => return Ok(vec![]),
        Some(Value::Str(_) | Value::Char(_)) => return Ok(vec![]),
        Some(v) => v.as_scalar()?,
    };
    if secs.is_nan() || secs < 0.0 {
        return Err(Error::msg("pause needs a non-negative number of seconds"));
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs_f64(secs.min(1e7));
    while std::time::Instant::now() < end {
        it.check_interrupt()?;
        let left = end.saturating_duration_since(std::time::Instant::now());
        std::thread::sleep(left.min(std::time::Duration::from_millis(50)));
    }
    Ok(vec![])
}

fn format(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let current = crate::value::num_format();
    let Some(_) = a.first() else {
        crate::value::set_num_format(crate::value::NumFormat::Short);
        return Ok(vec![]);
    };
    let word = text(&a, 0)?;
    match crate::value::NumFormat::parse(&word) {
        Some(f) => crate::value::set_num_format(f),
        // the layout of the output: Numera's is always compact
        None if matches!(word.to_ascii_lowercase().as_str(), "compact" | "loose") => {}
        None => {
            return Err(Error::msg(format!("format: unknown style \"{word}\"")).hint("use short, long, shortG, longG, shortE or longE"));
        }
    }
    // f = format('long') gives the style before
    if nargout > 0 {
        return one(Value::Char(format!("{current:?}")));
    }
    Ok(vec![])
}

fn display(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?;
    // display(x) shows the variable's name; an expression shows as ans
    let name = match a.get(1) {
        Some(_) => text(&a, 1)?,
        None => it.input_name(0).unwrap_or("ans").to_string(),
    };
    let s = v.display(&name);
    it.print(&s);
    Ok(vec![])
}

fn fileread(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = text(&a, 0)?;
    let s = std::fs::read_to_string(&name).map_err(|e| Error::msg(format!("fileread: cannot read `{name}`: {e}")))?;
    one(Value::Char(s))
}

fn tempdir(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let mut d = std::env::temp_dir().to_string_lossy().into_owned();
    if !d.ends_with(std::path::MAIN_SEPARATOR) {
        d.push(std::path::MAIN_SEPARATOR);
    }
    one(Value::Char(d))
}

#[cfg(test)]
mod tests {
    /// Names that the side lists mention for the interpreter or a handle's methods, not
    /// as builtins.
    const NOT_BUILTINS: &[&str] = &[];

    #[test]
    fn every_name_in_the_side_lists_is_a_builtin() {
        let it = crate::Interpreter::new();
        let names = it.builtin_names();
        let lists: &[(&str, &[&str])] = &[
            ("strings::RAW_CHAR", crate::strings::RAW_CHAR),
            ("everyday_text::RAW_TEXT", crate::everyday_text::RAW_TEXT),
            ("strings::RAW_FIRST", crate::strings::RAW_FIRST),
            ("strings::STRING_OUT", crate::strings::STRING_OUT),
            ("strings::CHAR_OUT", crate::strings::CHAR_OUT),
            ("strings::CHAR_SHAPE", crate::strings::CHAR_SHAPE),
            ("time::SAME", crate::time::SAME),
            ("time::DURATION_ONLY", crate::time::DURATION_ONLY),
            ("complex::PARTWISE", crate::complex::PARTWISE),
            ("interp::PURE", crate::interp::PURE),
            ("numtype::KEEP_CLASS", crate::numtype::KEEP_CLASS),
            ("numtype::KEEP_SINGLE", crate::numtype::KEEP_SINGLE),
            ("numtype::STRUCTURAL", crate::numtype::STRUCTURAL),
        ];
        let missing: Vec<String> = lists
            .iter()
            .flat_map(|(list, ns)| ns.iter().filter(|n| !names.iter().any(|b| b == *n) && !NOT_BUILTINS.contains(n)).map(move |n| format!("{n} ({list})")))
            .collect();
        assert!(missing.is_empty(), "named in a list but not registered: {missing:?}");
    }
}
