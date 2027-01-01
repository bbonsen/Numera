//! The standard library of builtin functions.

use crate::complex::complex_val;
use crate::error::{Error, Result};
use crate::interp::{hcat, Interpreter};
use crate::matrix::Matrix;
use crate::nd;
use crate::numtype::{self, NumClass};
use crate::value::{fmt_num, format_matrix, Value};
use std::cell::Cell;

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
fn mat(a: &[Value], i: usize) -> Result<Matrix> {
    arg(a, i)?.to_matrix()
}
fn scal(a: &[Value], i: usize) -> Result<f64> {
    arg(a, i)?.as_scalar()
}
fn usize_arg(a: &[Value], i: usize) -> Result<usize> {
    let v = scal(a, i)?;
    if v < 0.0 || v.fract() != 0.0 {
        return Err(Error::msg(format!("argument {} must be a non-negative whole number", i + 1)));
    }
    Ok(v as usize)
}
fn one(v: Value) -> Result<Vec<Value>> {
    Ok(vec![v])
}
fn num(m: Matrix) -> Result<Vec<Value>> {
    Ok(vec![Value::Num(m)])
}
/// Sizes from `f(n)`, `f(r, c, …)` or `f([r c …])`, and the class from a trailing
/// class name (`zeros(2, 3, "int8")`) or `"like", x` (None: double).
pub(crate) fn dims_class(a: &[Value]) -> Result<(Vec<usize>, Option<NumClass>)> {
    let (a, class) = match a {
        [rest @ .., like, p] if like.text() == Some("like") => (rest, numtype::class_of(p)),
        [rest @ .., c] if c.text().is_some() => (rest, numtype::class_by_name(c.text().unwrap_or_default())?),
        _ => (a, None),
    };
    let whole = |v: f64, i: usize| {
        if v < 0.0 || v.fract() != 0.0 || !v.is_finite() {
            return Err(Error::msg(format!("size {} must be a non-negative whole number", i + 1)));
        }
        if v >= 2f64.powi(53) {
            return Err(Error::msg(format!("size {} is too large ({})", i + 1, fmt_num(v))).hint("an array this large would not fit in memory"));
        }
        Ok(v as usize)
    };
    let sizes = match a {
        [] => return Ok((vec![1, 1], class)),
        [v] => {
            let m = v.to_matrix()?;
            if m.is_scalar() {
                let n = whole(m.data[0], 0)?;
                crate::alloc::numel(&[n, n])?;
                return Ok((vec![n, n], class));
            }
            if !m.is_vector() || m.numel() < 2 {
                return Err(Error::msg("sizes must be whole numbers or a vector such as [2 3]"));
            }
            m.data
        }
        _ => a.iter().map(Value::as_scalar).collect::<Result<Vec<f64>>>()?.into(),
    };
    let sizes = sizes.into_iter().enumerate().map(|(i, v)| whole(v, i)).collect::<Result<Vec<usize>>>()?;
    crate::alloc::numel(&sizes)?;
    Ok((sizes, class))
}

/// Sizes as [`dims_class`], for a function that makes doubles (or logicals) only.
pub(crate) fn dims_nd(a: &[Value]) -> Result<Vec<usize>> {
    match dims_class(a)? {
        (d, None) => Ok(d),
        (_, Some(c)) => Err(Error::msg(format!("this function cannot make {} values", c.name())).hint(format!("convert the result, e.g. {}(x)", c.name()))),
    }
}

/// (rows, cols) for a function that makes two-dimensional arrays only. Further sizes
/// must be 1: dropping one would silently give the wrong shape.
pub(crate) fn dims(a: &[Value]) -> Result<(usize, usize)> {
    let sizes = dims_nd(a)?;
    if sizes[2..].iter().any(|&n| n != 1) {
        let shape = sizes.iter().map(usize::to_string).collect::<Vec<_>>().join("×");
        return Err(Error::msg(format!("this function makes two-dimensional arrays only (asked for {shape})"))
            .hint("zeros, ones, rand, randn, NaN, Inf, true and false make N-D arrays"));
    }
    Ok((sizes[0], sizes[1]))
}

/// Sizes and a floating-point class (double or single) for `rand`, `NaN`, …
fn dims_float(a: &[Value]) -> Result<(Vec<usize>, Option<NumClass>)> {
    let (d, c) = dims_class(a)?;
    if let Some(c) = c.filter(|c| c.is_int()) {
        return Err(Error::msg(format!("this function makes \"double\" or \"single\" values, not {}", c.name())));
    }
    Ok((d, c))
}

/// The dimension argument (1-based in m-script) as a 0-based index.
fn dim_arg(v: &Value) -> Result<usize> {
    let d = v.as_scalar()?;
    if d < 1.0 || d.fract() != 0.0 || !d.is_finite() {
        return Err(Error::msg(format!("the dimension must be a positive whole number, got {}", fmt_num(d))));
    }
    // past the last dimension every size is 1, so `sum(x, 1e18)` is `sum(x, 64)`
    Ok(d.min(crate::nd::MAX_DIMS as f64) as usize - 1)
}

/// The NaN flag of a reduction ("omitnan"/"omitmissing" or "includenan"/"includemissing"),
/// taken out of the arguments: Some(true) to skip NaN values, Some(false) to keep them.
fn split_nan_flag(a: &[Value]) -> Result<(Vec<Value>, Option<bool>)> {
    let mut rest = Vec::with_capacity(a.len());
    let mut flag = None;
    for (i, v) in a.iter().enumerate() {
        match v.text().map(|t| t.to_ascii_lowercase()) {
            Some(t) if i > 0 && (t == "omitnan" || t == "omitmissing") => flag = Some(true),
            Some(t) if i > 0 && (t == "includenan" || t == "includemissing") => flag = Some(false),
            _ => rest.push(v.clone()),
        }
    }
    Ok((rest, flag))
}

/// The values of `v` without NaN when `omit`, else all of them.
fn kept(v: &[f64], omit: bool) -> std::borrow::Cow<'_, [f64]> {
    if omit && v.iter().any(|x| x.is_nan()) { std::borrow::Cow::Owned(v.iter().copied().filter(|x| !x.is_nan()).collect()) } else { std::borrow::Cow::Borrowed(v) }
}

/// Apply `f` to each column (or to the whole vector, or `[]`), producing a row vector.
fn reduce(m: &Matrix, f: impl Fn(&[f64]) -> f64) -> Matrix {
    if m.rows == 1 || m.cols == 1 || (m.rows == 0 && m.cols == 0) {
        return Matrix::scalar(f(&m.data));
    }
    Matrix::row_vec((0..m.cols).map(|c| f(&m.data[c * m.rows..(c + 1) * m.rows])).collect())
}

/// `f(A)` or `f(A, dim)`: reduce along dimension 1 (columns) or 2 (rows).
/// `f(A, dim)` for any dimension, and `f(A, "all")`.
fn reduce_dim(a: &[Value], f: impl Fn(&[f64]) -> f64) -> Result<Matrix> {
    let m = mat(a, 0)?;
    match a.get(1) {
        None if m.is_nd() => Ok(nd::reduce_along(&m, nd::default_dim(&m), f)),
        None => Ok(reduce(&m, f)),
        Some(v) if v.text() == Some("all") => Ok(Matrix::scalar(f(&m.data))),
        Some(v) => match dim_arg(v)? {
            0 if !m.is_nd() => Ok(Matrix::row_vec((0..m.cols).map(|c| f(&m.data[c * m.rows..(c + 1) * m.rows])).collect())),
            1 if !m.is_nd() => Ok(Matrix::col_vec((0..m.rows).map(|r| f(&(0..m.cols).map(|c| m.get(r, c)).collect::<Vec<_>>())).collect())),
            d => Ok(nd::reduce_along(&m, d, f)),
        },
    }
}

/// Whether a running operation goes along the rows: argument `i` is the dimension, by
/// default the first one that is not 1.
/// The dimension (0-based) for a running operation: argument `i`, by default the first
/// that is not 1.
fn running_dim(a: &[Value], i: usize, m: &Matrix) -> Result<usize> {
    match a.get(i) {
        None => Ok(nd::default_dim(m)),
        Some(v) => dim_arg(v),
    }
}

fn next_u64(it: &mut Interpreter) -> u64 {
    let mut x = it.rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    it.rng_state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}
fn next_f64(it: &mut Interpreter) -> f64 {
    (next_u64(it) >> 11) as f64 / (1u64 << 53) as f64
}

thread_local! {
    static TIC: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

macro_rules! elementwise {
    ($it:expr, $( $name:literal => $f:expr, $help:literal ;)*) => {
        $( $it.register($name, $help, |_, a, _| num(mat(&a, 0)?.map($f))); )*
    };
}

pub fn register_all(it: &mut Interpreter) {
    // ---- constants ----
    it.register("pi", "pi — the constant π", |_, _, _| one(Value::scalar(std::f64::consts::PI)));
    it.register("e", "e — Euler's number", |_, _, _| one(Value::scalar(std::f64::consts::E)));
    for (name, help, x) in [
        ("Inf", "Inf — positive infinity; Inf(n) / Inf(r, c) — a matrix filled with it", f64::INFINITY),
        ("inf", "inf — positive infinity; inf(n) / inf(r, c) — a matrix filled with it", f64::INFINITY),
        ("NaN", "NaN — not-a-number; NaN(n) / NaN(r, c) — a matrix filled with it", f64::NAN),
        ("nan", "nan — not-a-number; nan(n) / nan(r, c) — a matrix filled with it", f64::NAN),
    ] {
        it.register(name, help, move |_, a, _| {
            let (d, class) = dims_float(&a)?;
            one(numtype::as_class(class, &Matrix::nd(&d, crate::alloc::filled(crate::alloc::numel(&d)?, x)?)))
        });
    }
    it.register("eps", "eps — machine epsilon, the gap between 1 and the next number; eps(x) — the gap at x (element-wise)", |_, a, _| match a.first() {
        None => one(Value::scalar(f64::EPSILON)),
        Some(Value::Str(s)) if s == "double" => one(Value::scalar(f64::EPSILON)),
        Some(Value::Str(s)) if s == "single" => one(numtype::typed(NumClass::Single, &Matrix::scalar(f32::EPSILON as f64))),
        Some(Value::Str(s)) => Err(Error::msg(format!("unknown class \"{s}\"")).hint("use \"double\" or \"single\"")),
        Some(Value::Typed(t)) if t.class == NumClass::Single => one(numtype::typed(NumClass::Single, &t.m.map(|x| {
            let x = (x as f32).abs();
            if !x.is_finite() { f64::NAN } else { (x.next_up() - x) as f64 }
        }))),
        Some(_) => num(mat(&a, 0)?.map(|x| {
            let x = x.abs();
            if !x.is_finite() {
                f64::NAN
            } else if x == f64::MAX {
                x - x.next_down()
            } else {
                x.next_up() - x
            }
        })),
    });
    for (name, help, x) in [
        ("true", "true — logical 1; true(n) / true(r, c) — a logical matrix of ones", 1.0),
        ("false", "false — logical 0; false(n) / false(r, c) — a logical matrix of zeros", 0.0),
    ] {
        it.register(name, help, move |_, a, _| {
            let d = dims_nd(&a)?;
            one(Value::Bool(Matrix::nd(&d, crate::alloc::filled(crate::alloc::numel(&d)?, x)?)))
        });
    }

    // ---- construction ----
    it.register("zeros", "zeros(n) / zeros(r, c) / zeros(r, c, p, …) — array of zeros; zeros(…, \"int8\") or zeros(…, \"like\", x) — of that class", |_, a, _| {
        let (d, class) = dims_class(&a)?;
        one(numtype::as_class(class, &Matrix::nd(&d, crate::alloc::filled(crate::alloc::numel(&d)?, 0.0)?)))
    });
    it.register("ones", "ones(n) / ones(r, c) / ones(r, c, p, …) — array of ones; ones(…, \"uint8\") or ones(…, \"like\", x) — of that class", |_, a, _| {
        let (d, class) = dims_class(&a)?;
        one(numtype::as_class(class, &Matrix::nd(&d, crate::alloc::filled(crate::alloc::numel(&d)?, 1.0)?)))
    });
    it.register("eye", "eye(n) / eye(r, c) — identity matrix; eye(n, \"int32\") — of that class", |_, a, _| {
        let (d, class) = dims_class(&a)?;
        if d[2..].iter().any(|&n| n != 1) {
            return Err(Error::msg("eye makes two-dimensional arrays only").hint("e.g. eye(3) or eye(2, 4)"));
        }
        one(numtype::as_class(class, &Matrix::eye(d[0], d[1])))
    });
    it.register("rand", "rand(n) / rand(r, c) / rand(r, c, p, …) — uniform random numbers in [0, 1); rand(…, \"single\")", |it, a, _| {
        let (dm, class) = dims_float(&a)?;
        let d = crate::alloc::generate(crate::alloc::numel(&dm)?, |_| next_f64(it))?;
        one(numtype::as_class(class, &Matrix::nd(&dm, d)))
    });
    it.register("randn", "randn(n) / randn(r, c) / randn(r, c, p, …) — standard normal random numbers; randn(…, \"single\")", |it, a, _| {
        let (dm, class) = dims_float(&a)?;
        let d = crate::alloc::generate(crate::alloc::numel(&dm)?, |_| {
            let u1 = next_f64(it).max(1e-300);
            let u2 = next_f64(it);
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        })?;
        one(numtype::as_class(class, &Matrix::nd(&dm, d)))
    });
    it.register("rng", "rng(seed) — seed the random number generator", |it, a, _| {
        it.rng_state = (scal(&a, 0)? as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        Ok(vec![])
    });
    it.register("linspace", "linspace(a, b, n=100) — n evenly spaced points from a to b", |_, a, _| {
        let (x0, x1) = (scal(&a, 0)?, scal(&a, 1)?);
        let n = if a.len() > 2 { usize_arg(&a, 2)? } else { 100 };
        if n == 1 {
            return num(Matrix::scalar(x1));
        }
        crate::alloc::numel(&[n])?;
        num(Matrix::row_vec(crate::alloc::generate(n, |i| x0 + (x1 - x0) * i as f64 / (n - 1) as f64)?))
    });
    it.register("diag", "diag(v) — diagonal matrix from a vector; diag(A) — diagonal of a matrix; diag(v, k), diag(A, k) — the k-th diagonal (k > 0: above)", |_, a, _| {
        let m = mat(&a, 0)?;
        let k = if a.len() > 1 { scal(&a, 1)? } else { 0.0 };
        if k.fract() != 0.0 || !k.is_finite() {
            return Err(Error::msg("the diagonal number must be a whole number"));
        }
        let (down, right) = ((-k).max(0.0) as usize, k.max(0.0) as usize);
        if m.is_vector() {
            let n = m.numel() + down + right;
            let mut d = Matrix::zeros(n, n);
            for (i, &v) in m.data.iter().enumerate() {
                d.set(i + down, i + right, v);
            }
            num(d)
        } else {
            let n = m.rows.saturating_sub(down).min(m.cols.saturating_sub(right));
            num(Matrix::col_vec((0..n).map(|i| m.get(i + down, i + right)).collect()))
        }
    });
    it.register("reshape", "reshape(A, r, c, …) / reshape(A, [r c …]) — same elements, new shape (column-major); one size may be [] to fit the rest", |_, a, _| {
        let m = mat(&a, 0)?;
        let n = m.numel();
        // one size may be [] (worked out from the others)
        let free = a[1..].iter().position(|v| v.to_matrix().is_ok_and(|x| x.is_empty()));
        let mut d = if a.len() > 2 {
            a[1..].iter().map(|v| if v.to_matrix().is_ok_and(|x| x.is_empty()) { Ok(1) } else { usize_arg(std::slice::from_ref(v), 0) }).collect::<Result<Vec<usize>>>()?
        } else {
            dims_nd(&a[1..])?
        };
        if a.len() == 2 && mat(&a, 1)?.is_scalar() {
            return Err(Error::msg("reshape needs at least two sizes").hint("e.g. reshape(A, 2, 3) or reshape(A, [2 3])"));
        }
        if let Some(k) = free {
            let rest: usize = d.iter().enumerate().filter(|&(i, _)| i != k).map(|(_, &x)| x).product();
            if rest == 0 || n % rest != 0 {
                return Err(Error::msg(format!("cannot reshape {n} elements with the other sizes {}", d.iter().enumerate().filter(|&(i, _)| i != k).map(|(_, x)| x.to_string()).collect::<Vec<_>>().join("×"))));
            }
            d[k] = n / rest;
        }
        if d.iter().product::<usize>() != n {
            return Err(Error::msg(format!("cannot reshape {n} elements into {}", d.iter().map(usize::to_string).collect::<Vec<_>>().join("×"))));
        }
        num(m.with_dims(&d))
    });
    it.register("repmat", "repmat(A, m, n, …) / repmat(A, [m n …]) — tile A m times down, n times across, …", |_, a, _| {
        let m = mat(&a, 0)?;
        let reps = dims_nd(&a[1..])?;
        let n = reps.len().max(m.ndims());
        let src: Vec<usize> = (0..n).map(|i| m.dim(i)).collect();
        let out_d: Vec<usize> = (0..n).map(|i| src[i].saturating_mul(reps.get(i).copied().unwrap_or(1))).collect();
        let total = crate::alloc::numel(&out_d)?;
        let mut data = crate::alloc::reserve(total)?;
        let mut ctr = vec![0usize; n];
        for k in 0..total {
            if k % (1 << 24) == (1 << 24) - 1 {
                crate::interrupt::check()?;
            }
            let mut p = 0;
            let mut stride = 1;
            for i in 0..n {
                p += (ctr[i] % src[i]) * stride;
                stride *= src[i];
            }
            data.push(m.data[p]);
            for i in 0..n {
                ctr[i] += 1;
                if ctr[i] < out_d[i] {
                    break;
                }
                ctr[i] = 0;
            }
        }
        num(Matrix::nd(&out_d, data))
    });

    // ---- shape ----
    it.register("size", "size(A) — the size of each dimension, [rows cols …]; [r, c] = size(A) (the last output takes the remaining dimensions); size(A, dim), size(A, [d1 d2])", |_, a, nargout| {
        let d = arg(&a, 0)?.dims();
        let at = |k: usize| d.get(k).copied().unwrap_or(1) as f64;
        if a.len() > 1 {
            let ks = mat(&a, 1)?;
            let mut out = Vec::new();
            for &k in &ks.data {
                if k < 1.0 || k.fract() != 0.0 {
                    return Err(Error::msg("the dimension must be a positive whole number"));
                }
                out.push(at(k as usize - 1));
            }
            return num(Matrix::row_vec(out));
        }
        if nargout >= 2 {
            let mut out: Vec<Value> = (0..nargout - 1).map(|k| Value::scalar(at(k))).collect();
            out.push(Value::scalar(d.iter().skip(nargout - 1).product::<usize>() as f64));
            return Ok(out);
        }
        num(Matrix::row_vec(d.iter().map(|&x| x as f64).collect()))
    });
    it.register("ndims", "ndims(A) — number of dimensions (2 for a matrix, 3 for a 2×3×4 array)", |_, a, _| {
        one(Value::scalar(arg(&a, 0)?.dims().len() as f64))
    });
    it.register("length", "length(A) — largest dimension", |_, a, _| {
        let d = arg(&a, 0)?.dims();
        one(Value::scalar(if d.contains(&0) { 0 } else { d.into_iter().max().unwrap_or(0) } as f64))
    });
    it.register("numel", "numel(A) — number of elements", |_, a, _| {
        let (r, c) = arg(&a, 0)?.size();
        one(Value::scalar((r * c) as f64))
    });
    it.register("isempty", "isempty(A) — true if A has no elements", |_, a, _| {
        let (r, c) = arg(&a, 0)?.size();
        one(Value::boolean(r * c == 0))
    });

    // ---- element-wise math ----
    elementwise!(it,
        "abs" => f64::abs, "abs(x) — absolute value";
        "sqrt" => f64::sqrt, "sqrt(x) — square root";
        "exp" => f64::exp, "exp(x) — exponential";
        "log" => f64::ln, "log(x) — natural logarithm";
        "log10" => f64::log10, "log10(x) — base-10 logarithm";
        "log2" => f64::log2, "log2(x) — base-2 logarithm";
        "sin" => f64::sin, "sin(x) — sine (radians)";
        "cos" => f64::cos, "cos(x) — cosine (radians)";
        "tan" => f64::tan, "tan(x) — tangent (radians)";
        "asin" => f64::asin, "asin(x) — inverse sine";
        "acos" => f64::acos, "acos(x) — inverse cosine";
        "atan" => f64::atan, "atan(x) — inverse tangent";
        "sinh" => f64::sinh, "sinh(x) — hyperbolic sine";
        "cosh" => f64::cosh, "cosh(x) — hyperbolic cosine";
        "tanh" => f64::tanh, "tanh(x) — hyperbolic tangent";
        "floor" => f64::floor, "floor(x) — round toward −∞";
        "ceil" => f64::ceil, "ceil(x) — round toward +∞";
        "fix" => f64::trunc, "fix(x) — round toward zero";
        "sign" => |x: f64| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }, "sign(x) — −1, 0 or 1";
        "deg2rad" => f64::to_radians, "deg2rad(x) — degrees to radians";
        "rad2deg" => f64::to_degrees, "rad2deg(x) — radians to degrees";
    );
    it.register("round", "round(x) — round to nearest integer; round(x, n) — to n decimals (n < 0: tens, hundreds, …)", |_, a, _| {
        let m = mat(&a, 0)?;
        if a.len() < 2 {
            return num(m.map(f64::round));
        }
        let n = scal(&a, 1)?;
        if n.fract() != 0.0 || n.abs() > 300.0 {
            return Err(Error::msg("the number of decimals must be a whole number"));
        }
        let p = 10f64.powi(n.abs() as i32);
        num(m.map(|x| {
            let r = if n >= 0.0 { (x * p).round() / p } else { (x / p).round() * p };
            // x * p overflows only when x has no digits that far down
            if r.is_finite() { r } else { x }
        }))
    });
    it.register("isnan", "isnan(x) — true where x is NaN", |_, a, _| {
        one(Value::Bool(mat(&a, 0)?.map(|x| x.is_nan() as u8 as f64)))
    });
    it.register("mod", "mod(a, b) — remainder with the sign of b", |_, a, _| {
        num(mat(&a, 0)?.zip(&mat(&a, 1)?, "mod", |x, y| if y == 0.0 { x } else { x - (x / y).floor() * y })?)
    });
    it.register("rem", "rem(a, b) — remainder with the sign of a", |_, a, _| {
        num(mat(&a, 0)?.zip(&mat(&a, 1)?, "rem", |x, y| if y == 0.0 { x } else { x - (x / y).trunc() * y })?)
    });
    it.register("atan2", "atan2(y, x) — four-quadrant inverse tangent", |_, a, _| {
        num(mat(&a, 0)?.zip(&mat(&a, 1)?, "atan2", f64::atan2)?)
    });
    it.register("hypot", "hypot(a, b) — sqrt(a.^2 + b.^2) without overflow", |_, a, _| {
        num(mat(&a, 0)?.zip(&mat(&a, 1)?, "hypot", f64::hypot)?)
    });

    // ---- reductions ----
    it.register("sum", "sum(A) — sum of a vector, or of each column; sum(A, 2) — of each row; sum(A, \"all\").\n  sum(..., \"omitnan\") skips NaN values (\"includenan\", the default, keeps them)", |_, a, _| {
        let (a, flag) = split_nan_flag(&a)?;
        let omit = flag.unwrap_or(false);
        // from +0, so that sum([]) is 0 and 1/sum([]) is Inf
        num(reduce_dim(&a, |v| kept(v, omit).iter().fold(0.0, |s, x| s + x))?)
    });
    it.register("prod", "prod(A) — product of a vector, or of each column; prod(A, 2) — of each row", |_, a, _| num(reduce_dim(&a, |v| v.iter().product())?));
    it.register("mean", "mean(A) — average of a vector, or of each column; mean(A, 2) — of each row; mean(A, \"all\").\n  mean(..., \"omitnan\") averages the values that are not NaN", |_, a, _| {
        let (a, flag) = split_nan_flag(&a)?;
        let omit = flag.unwrap_or(false);
        num(reduce_dim(&a, |v| {
            let v = kept(v, omit);
            v.iter().fold(0.0, |s, x| s + x) / v.len() as f64
        })?)
    });
    for (name, help) in [
        ("std", "std(A) — sample standard deviation (n−1), per column; std(A, 1) divides by n; std(A, 0, 2) — of each row;\n  std(..., \"omitnan\") leaves NaN values out"),
        ("var", "var(A) — sample variance (n−1), per column; var(A, 1) divides by n; var(A, 0, 2) — of each row;\n  var(..., \"omitnan\") leaves NaN values out"),
    ] {
        it.register(name, help, move |_, a, _| {
            let (a, flag) = split_nan_flag(&a)?;
            let omit = flag.unwrap_or(false);
            let w = match a.get(1) {
                None => 0.0,
                Some(v) if v.to_matrix()?.is_empty() => 0.0,
                Some(_) => scal(&a, 1)?,
            };
            if w != 0.0 && w != 1.0 {
                return Err(Error::msg("the weight must be 0 (divide by n−1) or 1 (divide by n)").hint(format!("for the deviation of each row write {name}(A, 0, 2)")));
            }
            let mut args = vec![arg(&a, 0)?.clone()];
            args.extend(a.get(2).cloned());
            num(reduce_dim(&args, |v| {
                let v = kept(v, omit);
                let n = v.len() as f64;
                let mu = v.iter().sum::<f64>() / n;
                let var = v.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / if w == 1.0 { n } else { (n - 1.0).max(1.0) };
                if name == "std" { var.sqrt() } else { var }
            })?)
        });
    }
    it.register("median", "median(A) — median of a vector, or of each column; median(A, 2) — of each row; median(A, \"all\").\n  A NaN value makes the median NaN, unless median(..., \"omitnan\")", |_, a, _| {
        let (a, flag) = split_nan_flag(&a)?;
        let omit = flag.unwrap_or(false);
        num(reduce_dim(&a, |v| {
            if !omit && v.iter().any(|x| x.is_nan()) {
                return f64::NAN;
            }
            let mut s = kept(v, omit).into_owned();
            s.sort_by(|a, b| a.total_cmp(b));
            let n = s.len();
            if n == 0 { f64::NAN } else if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
        })?)
    });
    it.register("any", "any(A) — true if any element is non-zero (per column for a matrix; any(A, 2) per row)", |_, a, _| {
        one(Value::Bool(reduce_dim(&a, |v| v.iter().any(|&x| x != 0.0) as u8 as f64)?))
    });
    it.register("all", "all(A) — true if all elements are non-zero (per column for a matrix; all(A, 2) per row)", |_, a, _| {
        one(Value::Bool(reduce_dim(&a, |v| v.iter().all(|&x| x != 0.0) as u8 as f64)?))
    });
    it.register("xor", "xor(a, b) — true where exactly one of a and b is non-zero", |_, a, _| {
        one(Value::Bool(mat(&a, 0)?.zip(&mat(&a, 1)?, "xor", |p, q| ((p != 0.0) != (q != 0.0)) as u8 as f64)?))
    });
    for (name, help, start, f) in [
        ("cumsum", "cumsum(A) — cumulative sum of a vector, or down each column; cumsum(A, dim) — along that dimension", 0.0, (|a, x| a + x) as fn(f64, f64) -> f64),
        ("cumprod", "cumprod(A) — cumulative product of a vector, or down each column; cumprod(A, dim) — along that dimension", 1.0, |a, x| a * x),
    ] {
        it.register(name, help, move |_, a, _| {
            let m = mat(&a, 0)?;
            let d = running_dim(&a, 1, &m)?;
            num(nd::along(&m, d, |line| {
                let mut acc = start;
                for x in line {
                    acc = f(acc, *x);
                    *x = acc;
                }
            }))
        });
    }
    for (name, is_max) in [("max", true), ("min", false)] {
        let help = if is_max {
            "max(A) — largest element (per column); [m, i] = max(v) also gives its position.\n  max(A, [], 1) per column, max(A, [], 2) per row, max(A, [], \"all\") of the whole matrix; max(a, b) element-wise.\n  NaN values are skipped; max(..., \"includenan\") returns NaN where there is one"
        } else {
            "min(A) — smallest element (per column); [m, i] = min(v) also gives its position.\n  min(A, [], 1) per column, min(A, [], 2) per row, min(A, [], \"all\") of the whole matrix; min(a, b) element-wise.\n  NaN values are skipped; min(..., \"includenan\") returns NaN where there is one"
        };
        it.register(name, help, move |_, a, nargout| {
            // NaN is skipped by default; "includenan" makes it win
            let (a, flag) = split_nan_flag(&a)?;
            let include = flag == Some(false);
            let better = move |x: f64, y: f64| if is_max { x > y } else { x < y };
            let m = mat(&a, 0)?;
            let along = match a.len() {
                0 | 1 => None,
                // max(A, [], "includenan"): the flag took the place of the dimension
                2 if flag.is_some() && mat(&a, 1)?.is_empty() => None,
                2 => {
                    return num(m.zip(&mat(&a, 1)?, name, move |x, y| {
                        if include && (x.is_nan() || y.is_nan()) {
                            f64::NAN
                        } else if better(y, x) || x.is_nan() {
                            y
                        } else {
                            x
                        }
                    })?);
                }
                3 if !mat(&a, 1)?.is_empty() => {
                    return Err(Error::msg("the second argument must be [] when a dimension is given").hint(format!("write {name}(A, [], 2)")));
                }
                3 => match &a[2] {
                    Value::Str(s) if s == "all" => Some(0),
                    Value::Str(s) => return Err(Error::msg(format!("unknown option \"{s}\"")).hint("use a dimension (1, 2, …) or \"all\"")),
                    d => Some(dim_arg(d)? + 1),
                },
                _ => return Err(Error::msg("too many arguments").hint(format!("use {name}(A), {name}(a, b) or {name}(A, [], dim)"))),
            };
            let along = if along.is_none() && m.is_nd() { Some(nd::default_dim(&m) + 1) } else { along };
            if m.is_empty() && !m.is_nd() && along.is_none_or(|d| d <= 2) {
                // nothing to choose from: the reduced dimension becomes 0 (or 1 if only the other is 0)
                let e = match along {
                    Some(1) => Matrix::zeros(m.rows.min(1), m.cols),
                    Some(2) => Matrix::zeros(m.rows, m.cols.min(1)),
                    _ => Matrix::empty(),
                };
                return Ok(if nargout >= 2 { vec![Value::Num(e.clone()), Value::Num(e)] } else { vec![Value::Num(e)] });
            }
            let pick = |v: &[f64]| {
                if include {
                    if let Some(i) = v.iter().position(|x| x.is_nan()) {
                        return (f64::NAN, i as f64 + 1.0);
                    }
                }
                let mut bi = 0;
                for (i, &x) in v.iter().enumerate() {
                    if v[bi].is_nan() || better(x, v[bi]) {
                        bi = i;
                    }
                }
                (v[bi], bi as f64 + 1.0)
            };
            let per = |m: &Matrix, f: &dyn Fn(&[f64]) -> f64| match along {
                None => reduce(m, f),
                Some(0) => Matrix::scalar(f(&m.data)),
                Some(1) if !m.is_nd() => Matrix::row_vec(m.data.chunks(m.rows).map(f).collect()),
                Some(2) if !m.is_nd() => Matrix::col_vec(m.transpose().data.chunks(m.cols).map(f).collect()),
                Some(d) => nd::reduce_along(m, d - 1, |v| if v.is_empty() { f64::NAN } else { f(v) }),
            };
            let vals = per(&m, &|v| pick(v).0);
            if nargout >= 2 { Ok(vec![Value::Num(vals), Value::Num(per(&m, &|v| pick(v).1))]) } else { num(vals) }
        });
    }
    it.register("sort", "sort(v) — ascending sort; a matrix is sorted per column, sort(A, dim) along any dimension (N-D arrays too); add \"descend\" to reverse; [s, i] = sort(v) also gives the indices along that dimension. NaN goes last (first with \"descend\")", |_, a, nargout| {
        let m = mat(&a, 0)?;
        let (mut desc, mut dims) = (false, vec![a[0].clone()]);
        for v in &a[1..] {
            match v {
                Value::Str(s) | Value::Char(s) if s.eq_ignore_ascii_case("descend") => desc = true,
                Value::Str(s) | Value::Char(s) if s.eq_ignore_ascii_case("ascend") => desc = false,
                Value::Str(s) | Value::Char(s) => return Err(Error::msg(format!("unknown order \"{s}\"")).hint("use \"ascend\" or \"descend\"")),
                v => dims.push(v.clone()),
            }
        }
        crate::arity::at_most("sort", 2, dims.len())?;
        let dim = running_dim(&dims, 1, &m)?;
        let mut idx = Vec::new();
        let s = nd::along(&m, dim, |line| {
            let mut order: Vec<usize> = (0..line.len()).collect();
            // a stable sort: equal values keep their order, as in MATLAB
            order.sort_by(|&i, &j| {
                let o = line[i].total_cmp(&line[j]);
                if desc { o.reverse() } else { o }
            });
            let sorted: Vec<f64> = order.iter().map(|&i| line[i]).collect();
            line.copy_from_slice(&sorted);
            idx.push(order);
        });
        if nargout < 2 {
            return one(Value::Num(s));
        }
        // the positions, in the same order of lines as `along` visits them
        let mut lines = idx.into_iter();
        let pos = nd::along(&m, dim, |line| {
            let order = lines.next().expect("one order per line");
            for (p, i) in line.iter_mut().zip(order) {
                *p = i as f64 + 1.0;
            }
        });
        Ok(vec![Value::Num(s), Value::Num(pos)])
    });
    it.register("find", "find(x) — indices of non-zero elements; find(x, n) — the first n", |_, a, _| {
        let m = mat(&a, 0)?;
        let n = if a.len() > 1 { usize_arg(&a, 1)? } else { usize::MAX };
        let d: Vec<f64> = m.data.iter().enumerate().filter(|(_, &x)| x != 0.0).map(|(i, _)| i as f64 + 1.0).take(n).collect();
        num(if m.rows == 1 { Matrix::row_vec(d) } else { Matrix::col_vec(d) })
    });
    it.register("trapz", "trapz(x, y) — trapezoidal integral of y over x; trapz(y) uses unit spacing", |_, a, _| {
        let (x, y) = if a.len() >= 2 { (mat(&a, 0)?.data, mat(&a, 1)?.data) } else {
            let y = mat(&a, 0)?.data;
            ((1..=y.len()).map(|i| i as f64).collect(), y)
        };
        if x.len() != y.len() {
            return Err(Error::msg("x and y must have the same length"));
        }
        one(Value::scalar(x.windows(2).zip(y.windows(2)).map(|(xw, yw)| (xw[1] - xw[0]) * (yw[0] + yw[1]) / 2.0).sum()))
    });

    // ---- linear algebra ----
    it.register("inv", "inv(A) — matrix inverse (prefer A\\b for solving systems)", |_, a, _| num(mat(&a, 0)?.inv()?));
    it.register("det", "det(A) — determinant", |_, a, _| one(Value::scalar(mat(&a, 0)?.det()?)));
    it.register("trace", "trace(A) — sum of the diagonal", |_, a, _| {
        let m = mat(&a, 0)?;
        one(Value::scalar((0..m.rows.min(m.cols)).map(|i| m.get(i, i)).sum()))
    });
    it.register("transpose", "transpose(A) — same as A'", |_, a, _| match a.first() {
        Some(Value::Cell(c)) => one(Value::Cell(std::rc::Rc::new(c.transpose()))),
        Some(Value::Struct(s)) => one(Value::Struct(std::rc::Rc::new(s.transpose()))),
        _ => num(mat(&a, 0)?.transpose()),
    });
    it.register("dot", "dot(a, b) — dot product of two vectors", |_, a, _| {
        let (x, y) = (mat(&a, 0)?, mat(&a, 1)?);
        if x.numel() != y.numel() {
            return Err(Error::msg("vectors must have the same length"));
        }
        one(Value::scalar(x.data.iter().zip(&y.data).map(|(p, q)| p * q).sum()))
    });
    it.register("cross", "cross(a, b) — cross product of two 3-vectors", |_, a, _| {
        let (x, y) = (mat(&a, 0)?, mat(&a, 1)?);
        if x.numel() != 3 || y.numel() != 3 {
            return Err(Error::msg("cross needs two 3-element vectors"));
        }
        let (x, y) = (&x.data, &y.data);
        let d = vec![x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        num(if mat(&a, 0)?.cols == 1 { Matrix::col_vec(d) } else { Matrix::row_vec(d) })
    });
    it.register(
        "norm",
        "norm(v) — length of a vector; norm(A) — largest singular value of a matrix.\n  norm(x, p) with p = 1, 2, Inf or \"fro\".",
        |_, a, _| {
            let m = mat(&a, 0)?;
            let p = match a.get(1) {
                Some(v) if v.text().is_some_and(|s| s.eq_ignore_ascii_case("fro")) => -1.0,
                Some(v) if v.text().is_some_and(|s| s.eq_ignore_ascii_case("inf")) => f64::INFINITY,
                Some(_) => scal(&a, 1)?,
                None => 2.0,
            };
            let abs = |x: &f64| x.abs();
            let r = if p == -1.0 {
                scaled_pnorm(&m.data, 2.0)
            } else if m.is_vector() || m.is_empty() {
                if p.is_infinite() {
                    m.data.iter().map(abs).fold(0.0, f64::max)
                } else if p == 1.0 {
                    m.data.iter().map(abs).sum()
                } else if p > 0.0 {
                    scaled_pnorm(&m.data, p)
                } else {
                    return Err(Error::msg("p must be positive, Inf or \"fro\""));
                }
            } else if p == 2.0 {
                m.singular_values()?.first().copied().unwrap_or(0.0)
            } else if p == 1.0 {
                (0..m.cols).map(|c| (0..m.rows).map(|r| m.get(r, c).abs()).sum::<f64>()).fold(0.0, f64::max)
            } else if p.is_infinite() {
                (0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c).abs()).sum::<f64>()).fold(0.0, f64::max)
            } else {
                return Err(Error::msg("matrix norms support p = 1, 2, Inf or \"fro\""));
            };
            one(Value::scalar(r))
        },
    );
    it.register(
        "eig",
        "eig(A) — eigenvalues (complex where needed); [V, D] = eig(A) — eigenvectors in V, eigenvalues on the diagonal of D.\n  eig(A, B) — generalized eigenvalues, A*v = lambda*B*v (Inf where B is singular); [V, D] = eig(A, B) gives A*V = B*V*D.\n  eig(A, \"parts\") returns the eigenvalues as [real, imaginary] columns.",
        |_, a, nargout| {
            let m = mat(&a, 0)?;
            let (b, option) = match &a[1..] {
                [] => (None, None),
                [o @ Value::Str(_)] => (None, Some(o)),
                [_] => (Some(mat(&a, 1)?), None),
                [_, o] => (Some(mat(&a, 1)?), Some(o)),
                _ => return Err(Error::msg("too many arguments").hint("use eig(A), eig(A, B) or eig(A, B, \"parts\")")),
            };
            let parts = match option {
                None => false,
                Some(Value::Str(s)) if s == "parts" => true,
                Some(_) => return Err(Error::msg("unknown option").hint("the only option is \"parts\"")),
            };
            if parts {
                return num(pairs_matrix(&match &b {
                    Some(b) => m.eigen_generalized(b)?.2,
                    None => m.eigenvalues()?,
                }));
            }
            if b.is_none() && m.is_symmetric() {
                if nargout >= 2 {
                    let (v, vals) = m.eig_symmetric_vectors()?;
                    return Ok(vec![Value::Num(v), Value::Num(diag_matrix(&vals))]);
                }
                return num(Matrix::col_vec(m.eig_symmetric()?));
            }
            let (vr, vi, vals) = match &b {
                Some(b) => m.eigen_generalized(b)?,
                None => m.eigen_general()?,
            };
            if all_real(&vals) {
                let re: Vec<f64> = vals.iter().map(|v| v.0).collect();
                if nargout >= 2 {
                    return Ok(vec![Value::Num(vr), Value::Num(diag_matrix(&re))]);
                }
                return num(Matrix::col_vec(re));
            }
            if nargout >= 2 {
                let re: Vec<f64> = vals.iter().map(|v| v.0).collect();
                let im: Vec<f64> = vals.iter().map(|v| v.1).collect();
                return Ok(vec![complex_val(vr, vi), complex_val(diag_matrix(&re), diag_matrix(&im))]);
            }
            one(crate::complex::from_pairs(&vals))
        },
    );
    it.register("svd", "s = svd(A) — singular values, largest first; [U, S, V] = svd(A) — A = U*S*V'", |_, a, nargout| {
        let m = mat(&a, 0)?;
        if nargout >= 2 {
            let (u, s, v) = m.svd()?;
            let mut sm = Matrix::zeros(m.rows, m.cols);
            for (i, x) in s.iter().enumerate() {
                sm.set(i, i, *x);
            }
            return Ok(vec![Value::Num(u), Value::Num(sm), Value::Num(v)]);
        }
        num(Matrix::col_vec(m.singular_values()?))
    });
    it.register("rank", "rank(A) — number of independent rows/columns (singular values above max(size(A)) * eps * norm(A));\n  rank(A, tol) counts singular values above tol", |_, a, _| {
        let m = mat(&a, 0)?;
        let s = m.singular_values()?;
        let tol = if a.len() > 1 { scal(&a, 1)? } else { m.rank_tol(&s) };
        one(Value::scalar(s.iter().filter(|&&x| x > tol).count() as f64))
    });
    it.register("cond", "cond(A) — 2-norm condition number (largest / smallest singular value)", |_, a, _| {
        let s = mat(&a, 0)?.singular_values()?;
        let r = match (s.first(), s.last()) {
            (Some(&hi), Some(&lo)) if lo > 0.0 => hi / lo,
            (Some(_), Some(_)) => f64::INFINITY,
            _ => 0.0,
        };
        one(Value::scalar(r))
    });
    it.register("pinv", "pinv(A) — pseudoinverse; pinv(A) * b is the least-squares, minimum-norm solution", |_, a, _| {
        num(mat(&a, 0)?.pinv()?)
    });
    it.register("chol", "R = chol(A) — Cholesky factor: upper triangular R with R' * R = A (A symmetric positive definite)", |_, a, _| {
        num(mat(&a, 0)?.chol()?)
    });
    it.register("lu", "[L, U, P] = lu(A) — LU with partial pivoting: P*A = L*U. With two outputs, L is permuted so A = L*U.", |_, a, nargout| {
        let (l, u, p) = mat(&a, 0)?.lu()?;
        match nargout {
            3.. => Ok(vec![Value::Num(l), Value::Num(u), Value::Num(p)]),
            _ => Ok(vec![Value::Num(p.transpose().matmul(&l)?), Value::Num(u)]),
        }
    });
    it.register("expm", "expm(A) — matrix exponential e^A (e.g. for x(t) = expm(A*t) * x0); A may be complex", |_, a, _| match a.first() {
        Some(v @ Value::Complex(_)) => one(crate::linalg_more::expm_complex(&crate::linalg::CM::from_value(v)?)?.to_value()),
        _ => num(expm(&mat(&a, 0)?)?),
    });
    it.register(
        "roots",
        "roots(p) — roots of the polynomial with coefficients p (highest power first), complex where needed.\n  roots(p, \"parts\") returns them as [real, imaginary] columns.",
        |_, a, _| {
            let p: Vec<f64> = mat(&a, 0)?.data.into_iter().skip_while(|&c| c == 0.0).collect();
            let parts = match a.get(1) {
                None => false,
                Some(Value::Str(s)) if s == "parts" => true,
                Some(_) => return Err(Error::msg("unknown option").hint("the only option is \"parts\"")),
            };
            // trailing zeros are roots at 0
            let nz = p.iter().rev().take_while(|&&c| c == 0.0).count();
            let core = &p[..p.len() - nz];
            let n = core.len().saturating_sub(1);
            let mut vals: Vec<(f64, f64)> = Vec::new();
            if n > 0 {
                let mut comp = Matrix::zeros(n, n);
                for j in 0..n {
                    comp.set(0, j, -core[j + 1] / core[0]);
                }
                for i in 1..n {
                    comp.set(i, i - 1, 1.0);
                }
                vals = comp.eigenvalues()?;
            }
            vals.extend(std::iter::repeat_n((0.0, 0.0), nz));
            if parts {
                return num(pairs_matrix(&vals));
            }
            one(crate::complex::from_pairs(&vals))
        },
    );
    it.register("poly", "poly(A) — characteristic polynomial of a square matrix; poly(r) — polynomial with roots r (complex roots in conjugate pairs)", |_, a, _| {
        let v = arg(&a, 0)?;
        let (rows, cols) = v.size();
        let vals: Vec<(f64, f64)> = if rows == cols && rows > 1 {
            v.to_matrix()?.eigenvalues()?
        } else {
            crate::complex::to_pairs(v)?
        };
        num(Matrix::row_vec(poly_from_roots(&vals)))
    });
    it.register("polyval", "polyval(p, x) — evaluate polynomial with coefficients p (highest power first)", |_, a, _| {
        let p = mat(&a, 0)?;
        num(mat(&a, 1)?.map(|x| p.data.iter().fold(0.0, |acc, c| acc * x + c)))
    });
    it.register("horzcat", "horzcat(a, b, ...) — same as [a, b, ...]; puts tables side by side", |_, a, _| {
        if let Some(r) = crate::data::combine::concat(std::slice::from_ref(&a.to_vec())) {
            return r.map(|v| vec![v]);
        }
        let ms: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
        num(hcat(&nd::skip_empties(ms))?)
    });
    nd::register(it);

    // ---- ODE solver ----
    it.register(
        "ode45",
        "[t, y] = ode45(f, [t0 tf], x0) — adaptive Dormand–Prince solver for x' = f(t, x).\n  Each row of y is the state at the matching time in t. Optional 4th arg: [reltol abstol].",
        ode45,
    );

    // ---- output & strings ----
    it.register(
        "latex",
        "latex(x) — LaTeX source for a value: numbers, matrices, structs, cells, tables, systems.\n  latex(x, \".3f\") with a number format (.3f, .4g, .2e, eng, si, d; a unit may follow: \".1f mm\").\n  latex(p, \"s\") — the polynomial p (highest power first) in s.\n  Use it in labels and formulas: show(sprintf('A = %s', latex(A)))",
        |_, a, _| {
            use crate::notebook::values::{value_latex_fmt, NumFmt};
            let v = arg(&a, 0)?;
            if let Value::Str(s) = v {
                crate::arity::at_most("latex of text", 1, a.len())?;
                return one(Value::Str(s.clone()));
            }
            crate::arity::at_most("latex", 2, a.len())?;
            let fmt = match a.get(1) {
                Some(f) if matches!(v, Value::Quantity(_)) || is_format_arg(f.as_str()?) => NumFmt::parse(f.as_str()?).map_err(Error::msg)?,
                Some(var) => return one(Value::Str(crate::tex::latex_poly(&v.to_matrix()?.data, var.as_str()?))),
                None => NumFmt::default(),
            };
            one(Value::Str(value_latex_fmt(v, &fmt).map_err(Error::msg)?))
        },
    );
    it.register(
        "show",
        "show(f) — display a typeset formula, written in LaTeX math: show('\\frac{d}{dt} x = A x + B u').\n  show('text with $math$') mixes text and math; show(x) typesets a value (matrix, struct, cell, table, system, …);\n  show('A', A) shows A = [...]; a number format may follow: show('g', g, \".3f m/s^2\").\n  Tip: use single quotes, or keep LaTeX inside $…$ in double quotes, so backslashes stay as written.",
        |it, a, _| {
            use crate::notebook::values::{value_latex_fmt, NumFmt};
            let as_tex = |v: &Value, fmt: &NumFmt| -> Result<String> {
                match v {
                    Value::Str(s) => Ok(s.clone()),
                    other => value_latex_fmt(other, fmt).map_err(Error::msg),
                }
            };
            let fmt_at = |k: usize| -> Result<NumFmt> { a.get(k).map_or(Ok(NumFmt::default()), |f| NumFmt::parse(f.as_str()?).map_err(Error::msg)) };
            let named = a.len() >= 2 && matches!(a[0], Value::Str(_) | Value::Char(_)) && !(a.len() == 2 && matches!(&a[1], Value::Str(f) if is_format_arg(f)));
            let src = match a.len() {
                0 => return Err(Error::msg("show needs a formula or a value").hint("for example show('e^{i\\pi} + 1 = 0')")),
                1 => as_tex(&a[0], &NumFmt::default())?,
                2 | 3 if named => format!("{} = {}", a[0].as_str()?, as_tex(&a[1], &fmt_at(2)?)?),
                2 => as_tex(&a[0], &fmt_at(1)?)?,
                _ => return Err(Error::msg("use show(x), show(x, format), show('name', x) or show('name', x, format)")),
            };
            it.push_formula(src);
            Ok(vec![])
        },
    );
    it.register(
        "typeset",
        "typeset on — show results as typeset formulas (matrices, structs, systems, …) instead of text; typeset off — back to text.\n  typeset alone tells which is on. Values that cannot be typeset are still shown as text.",
        |it, a, _| {
            match a.first().map(Value::as_str).transpose()?.map(str::to_ascii_lowercase).as_deref() {
                Some("on") => it.set_typeset_results(true),
                Some("off") => it.set_typeset_results(false),
                None => {
                    let on = it.typeset_results();
                    it.print(&format!("typeset {}\n", if on { "on" } else { "off" }));
                }
                Some(o) => return Err(Error::msg(format!("typeset {o}: use typeset on or typeset off"))),
            }
            Ok(vec![])
        },
    );
    it.register("disp", "disp(x) — print a value without its name", |it, a, _| {
        let s = match arg(&a, 0)? {
            Value::Str(s) if crate::strings::is_missing(s) => "<missing>\n".to_string(),
            Value::Str(s) | Value::Char(s) => format!("{s}\n"),
            Value::CharMat(m) => crate::value::char_rows(m).iter().map(|r| format!("{r}\n")).collect(),
            Value::Strs(a) => crate::strings::grid(a, ""),
            Value::Time(t) => {
                let texts = crate::time::texts(t);
                if t.secs.is_scalar() { format!("{}\n", texts[0]) } else { crate::time::grid(t, &texts, "") }
            }
            Value::Func(f) => format!("{}\n", f.describe()),
            // a calendar duration or categorical array: its display without the name
            v @ Value::Handle(_) if crate::calendar::of(v).is_some() || crate::data::categorical::of(v).is_some() => {
                let d = v.display("x");
                match d.split_once("\n\n") {
                    Some((_, rest)) => rest.to_string(),
                    None => d.trim_start_matches("x = ").to_string(),
                }
            }
            Value::Sys(s) => s.display(""),
            Value::Table(t) => t.display(""),
            Value::Complex(z) => crate::complex::plain(z),
            Value::Quantity(q) => crate::units::disp(q),
            v @ (Value::Struct(_) | Value::Cell(_)) => {
                let d = v.display("");
                d.split_once('\n').map_or(d.clone(), |(_, rest)| rest.to_string())
            }
            Value::Typed(t) if t.m.is_scalar() => format!("{}\n", t.format_at(0)),
            Value::Typed(t) if t.m.is_nd() => crate::nd::display_pages(&t.m, "", |x| t.class.format(x)).split_once('\n').map_or(String::new(), |(_, r)| r.trim_start_matches('\n').to_string()),
            Value::Typed(t) => numtype::grid(t),
            Value::Sparse(sp) => crate::sparse::grid(sp),
            Value::SparseComplex(z) => crate::sparse::complex::grid(z),
            v => {
                let m = v.to_matrix()?;
                if m.is_scalar() {
                    format!("{}\n", crate::value::display_num(m.data[0]))
                } else if m.is_nd() {
                    crate::nd::display_pages(&m, "", crate::value::display_num).split_once('\n').map_or(String::new(), |(_, r)| r.trim_start_matches('\n').to_string())
                } else {
                    format_matrix(&m)
                }
            }
        };
        it.print(&s);
        Ok(vec![])
    });
    it.register("fprintf", "fprintf(fmt, args...) — formatted print, e.g. fprintf(\"x = %.3f\\n\", x); %tex prints a value as LaTeX", |it, a, _| {
        let s = sprintf(&a)?;
        it.print(&s);
        Ok(vec![])
    });
    it.register("printf", "printf(fmt, args...) — same as fprintf", |it, a, _| {
        let s = sprintf(&a)?;
        it.print(&s);
        Ok(vec![])
    });
    it.register("sprintf", "sprintf(fmt, args...) — formatted string.\n  %tex puts a whole value in as LaTeX math ($…$ unless already inside math), e.g. sprintf('G(s) = %tex', G); %.3tex with three decimals.", |_, a, _| one(Value::Str(sprintf(&a)?)));
    it.register("num2str", "num2str(x) — number to string; num2str(x, n) — n significant digits; num2str(x, \"%.2f\") — with a format", |_, a, _| {
        // int64/uint64 with every digit
        if let (Some(Value::Typed(t)), None) = (a.first(), a.get(1)) {
            if t.class.is_wide() {
                return one(Value::Str((0..t.m.data.len()).map(|k| t.format_at(k)).collect::<Vec<_>>().join("  ")));
            }
        }
        let m = mat(&a, 0)?;
        if let Some(how) = a.get(1) {
            let fmt = match how {
                Value::Str(f) => f.clone(),
                _ => format!("%.{}g", usize_arg(&a, 1)?.clamp(1, 17)),
            };
            let texts = m.data.iter().map(|&x| sprintf(&[Value::Str(fmt.clone()), Value::scalar(x)])).collect::<Result<Vec<_>>>()?;
            return one(Value::Str(texts.join("  ")));
        }
        one(Value::Str(if m.is_scalar() { fmt_num(m.data[0]) } else { m.data.iter().map(|&x| fmt_num(x)).collect::<Vec<_>>().join("  ") }))
    });
    it.register("mat2str", "mat2str(A) — matrix to its literal, e.g. \"[1 2;3 4]\"", |_, a, _| {
        let m = mat(&a, 0)?;
        // each number as written, up to 15 significant digits, as MATLAB does: 4.5, not 4.5000
        let lit = |x: f64| {
            if x.is_nan() || x.is_infinite() || (x == x.trunc() && x.abs() < 1e15) {
                return fmt_num(x);
            }
            let s = format!("{x:.14e}");
            let v: f64 = s.parse().unwrap_or(x);
            let t = if v.abs() < 1e-4 || v.abs() >= 1e15 { format!("{v:e}") } else { format!("{v}") };
            if t.len() <= 18 { t } else { s }
        };
        let rows: Vec<String> = (0..m.rows).map(|r| (0..m.cols).map(|c| lit(m.get(r, c))).collect::<Vec<_>>().join(" ")).collect();
        one(Value::Str(if m.is_scalar() { rows[0].clone() } else { format!("[{}]", rows.join(";")) }))
    });
    it.register("str2num", "str2num(s) — the number or matrix written in s, e.g. str2num(\"[1 2 3]\")", |it, a, _| {
        let s = arg(&a, 0)?.as_str()?;
        if let Ok(x) = s.trim().parse::<f64>() {
            return one(Value::scalar(x));
        }
        // like MATLAB, evaluate the text as an expression (a number or matrix literal)
        let bad = || Error::msg(format!("`{s}` is not a number or matrix"));
        let stmts = crate::parser::parse(&format!("[{s}]")).map_err(|_| bad())?;
        match stmts.as_slice() {
            [crate::ast::Stmt { kind: crate::ast::StmtKind::Expr(e), .. }] => one(it.eval_expr(e).map_err(|_| bad())?),
            _ => Err(bad()),
        }
    });
    it.register(
        "strcmp",
        "strcmp(a, b) — true if the texts are equal; with a string array or cell array, one answer per element\n  (one text is compared with every element; a missing string equals nothing)",
        |_, a, _| {
            // each side as (shape, texts): None for a cell element that is not text
            let parts = |v: &Value| -> Option<(usize, usize, Vec<Option<String>>)> {
                Some(match v {
                    Value::Str(s) | Value::Char(s) => (1, 1, vec![Some(s.clone())]),
                    Value::Strs(x) => (x.rows, x.cols, x.data.iter().map(|s| Some(s.clone())).collect()),
                    Value::Cell(c) => (c.rows, c.cols, c.data.iter().map(|e| e.text().map(str::to_string)).collect()),
                    _ => return None,
                })
            };
            let (x, y) = (arg(&a, 0)?, arg(&a, 1)?);
            let (Some((r1, c1, p)), Some((r2, c2, q))) = (parts(x), parts(y)) else { return one(Value::boolean(false)) };
            let eq = |s: &Option<String>, t: &Option<String>| matches!((s, t), (Some(s), Some(t)) if s == t && !crate::strings::is_missing(s));
            let arrays = |v: &Value| matches!(v, Value::Strs(_) | Value::Cell(_));
            if !arrays(x) && !arrays(y) {
                return one(Value::boolean(eq(&p[0], &q[0])));
            }
            let (rows, cols, out): (usize, usize, Vec<f64>) = if q.len() == 1 && !arrays(y) || q.len() == 1 && p.len() != 1 {
                (r1, c1, p.iter().map(|s| eq(s, &q[0]) as u8 as f64).collect())
            } else if p.len() == 1 && (!arrays(x) || q.len() != 1) {
                (r2, c2, q.iter().map(|t| eq(&p[0], t) as u8 as f64).collect())
            } else if p.len() == q.len() {
                (r1, c1, p.iter().zip(&q).map(|(s, t)| eq(s, t) as u8 as f64).collect())
            } else {
                return Err(Error::msg(format!("strcmp: the arrays have {} and {} elements", p.len(), q.len())).hint("compare arrays of the same size, or one text with an array"));
            };
            one(Value::Bool(Matrix::new(rows, cols, out)))
        },
    );
    it.register("class", "class(x) — type name", |_, a, _| one(Value::Str(arg(&a, 0)?.type_name().into())));
    it.register(
        "error",
        "error(msg) — raise an error; error(fmt, values…) formats like sprintf.\n  error(\"pkg:id\", fmt, values…) also sets the identifier that err.identifier shows in catch.",
        |_, a, _| {
            if let Value::Struct(s) = arg(&a, 0)? {
                let text = |f: &str| s.get(0, f).and_then(Value::text).unwrap_or_default().to_string();
                let mut e = Error::msg(text("message"));
                e.info.identifier = Some(text("identifier")).filter(|i| !i.is_empty());
                return Err(e);
            }
            let first = arg(&a, 0)?.as_str()?;
            let is_id = a.len() > 1 && first.contains(':') && !first.contains(char::is_whitespace) && !first.contains('%');
            if is_id {
                let mut e = Error::msg(sprintf(&a[1..])?);
                e.info.identifier = Some(first.to_string());
                return Err(e);
            }
            Err(Error::msg(if a.len() > 1 { sprintf(&a)? } else { first.to_string() }))
        },
    );
    it.register("feval", "feval(f, args...) — call a function by handle or name", |it, a, nargout| {
        let f = arg(&a, 0)?.clone();
        let rest = a[1..].to_vec();
        match f {
            Value::Func(f) => it.call_function(&f, rest, nargout),
            Value::Str(n) => it.call_named(&n, rest, nargout),
            _ => Err(Error::msg("first argument must be a function handle or name")),
        }
    });

    // ---- workspace ----
    it.register("who", "who — list workspace variables", |it, _, _| {
        let vars = it.variables();
        let mut s = String::new();
        for (n, v) in vars {
            let (r, c) = v.size();
            s.push_str(&format!("  {n:<16} {r}×{c} {}\n", v.type_name()));
        }
        it.print(&s);
        Ok(vec![])
    });
    it.register("whos", "whos — list workspace variables", |it, _, n| it.call_named("who", vec![], n));
    it.register("clear", "clear — remove all workspace variables; clear x y — only those; clear global — forget global variables;\n  clear functions — reset persistent variables; clear all — all of these", |it, a, _| {
        let names = a.iter().map(Value::as_str).collect::<Result<Vec<_>>>().map_err(|_| Error::msg("clear takes variable names").hint("write clear x, or clear(\"x\")"))?;
        if let Some(n) = names.iter().find(|n| n.contains(['*', '?']) || n.starts_with('-') && **n != "-all") {
            return Err(Error::msg(format!("clear does not support \"{n}\"")).hint("name the variables, e.g. clear x y"));
        }
        if names.is_empty() || names == ["all"] || names == ["-all"] {
            it.clear_vars();
        }
        if names == ["all"] || names == ["-all"] {
            it.clear_globals();
            it.clear_persistents();
            return Ok(vec![]);
        }
        match names.first().copied() {
            Some("global" | "-global") => {
                it.clear_globals();
                return Ok(vec![]);
            }
            Some("functions" | "-functions") => {
                it.clear_persistents();
                return Ok(vec![]);
            }
            _ => {}
        }
        for n in names {
            it.clear_var(n);
        }
        Ok(vec![])
    });
    it.register("clc", "clc — clear the console (no-op outside the GUI)", |_, _, _| Ok(vec![]));
    it.register("exist", "exist(\"name\") — what a name is: 1 a variable, 2 a function file or file, 5 a built-in function,\n  7 a folder, 0 nothing (a function defined in the running code also gives 2)\n  exist(\"name\", kind) looks only for that kind: \"var\", \"builtin\", \"file\" or \"dir\"", |it, a, _| {
        let n = arg(&a, 0)?.as_str()?.to_string();
        let kind = match a.get(1) {
            None => None,
            Some(v) => Some(v.as_str()?.to_string()),
        };
        let var = || it.get_var(&n).is_some();
        let r = match kind.as_deref() {
            Some("var") => if var() { 1 } else { 0 },
            Some("builtin") => if it.builtin_help(&n).is_some() { 5 } else { 0 },
            Some("dir") => if std::path::Path::new(&n).is_dir() { 7 } else { 0 },
            Some("file") => {
                if std::path::Path::new(&n).is_dir() {
                    7
                } else if it.find_file(&n).is_some() || std::path::Path::new(&n).is_file() {
                    2
                } else {
                    0
                }
            }
            Some(_) => return Err(Error::msg("the kinds to ask for are \"var\", \"builtin\", \"file\" and \"dir\"").hint("or leave it out: exist(\"name\")")),
            None => {
                if var() {
                    1
                } else if it.has_function(&n) || it.find_file(&n).is_some() {
                    2
                } else if it.builtin_help(&n).is_some() {
                    5
                } else if std::path::Path::new(&n).is_dir() {
                    7
                } else if std::path::Path::new(&n).is_file() {
                    2
                } else {
                    0
                }
            }
        };
        one(Value::scalar(r as f64))
    });
    it.register("run", "run(\"script.nm\") — run a script file in the current workspace", |it, a, _| {
        let path = arg(&a, 0)?.as_str()?.to_string();
        let src = std::fs::read_to_string(&path).map_err(|e| Error::msg(format!("cannot read `{path}`: {e}")))?;
        it.exec_source_at(&src, Some(std::path::Path::new(&path))).map_err(|e| Error { message: format!("in {path}: {}", e.message), ..e })?;
        Ok(vec![])
    });
    it.register("pwd", "pwd — the current folder (relative file paths start here)", |it, _, nargout| {
        let d = std::env::current_dir().map_err(|e| Error::msg(e.to_string()))?.to_string_lossy().into_owned();
        if nargout == 0 {
            it.print(&format!("{d}\n"));
            return Ok(vec![]);
        }
        one(Value::Str(d))
    });
    it.register("cd", "cd(\"folder\") — change the current folder; cd — show it", |it, a, nargout| {
        let Some(v) = a.first() else { return it.call_named("pwd", vec![], nargout) };
        let p = v.as_str()?;
        std::env::set_current_dir(p).map_err(|e| Error::msg(format!("cannot change to `{p}`: {e}")))?;
        it.refresh_path();
        Ok(vec![])
    });
    // `t = tic` gives a time stamp (microseconds since the first tic, as uint64) for toc(t)
    fn micros() -> f64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_micros() as f64
    }
    it.register("tic", "tic — start a stopwatch; t = tic gives a time stamp for toc(t)", |_, _, nargout| {
        let now = micros();
        TIC.with(|t| t.set(Some(std::time::Instant::now())));
        if nargout > 0 {
            return one(numtype::typed(NumClass::UInt64, &Matrix::scalar(now)));
        }
        Ok(vec![])
    });
    it.register("toc", "toc — seconds since tic; toc(t) — seconds since t = tic", |it, a, nargout| {
        let s = match a.first() {
            Some(t) => (micros() - t.as_scalar()?) / 1e6,
            None => TIC.with(|t| t.get()).map_or(0.0, |t| t.elapsed().as_secs_f64()),
        };
        if nargout == 0 {
            it.print(&format!("Elapsed time is {s:.6} seconds.\n"));
            return Ok(vec![]);
        }
        one(Value::scalar(s))
    });
    it.register("help", "help name — show help for a function; help — list all functions\n  For your own function files, the help is the comment right after the `function` line\n  (or the comment block at the top of the file).", help);
    it.register("doc", "doc name — open the help for a function (in the app, the help window; elsewhere the same as help)", help);

    // ---- plotting and tables ----
    crate::plot_cmds::register(it);
    crate::imaging::register(it);
    crate::geo_cmds::register(it);
    crate::data::builtins::register(it);
    crate::strings::register(it);
    crate::textfmt::register(it);
    crate::fileio::register(it);

    crate::control::register(it);
    crate::linalg_cmds::register(it);
    crate::linalg_more::register(it);
    crate::linalg_qz::register(it);
    crate::signal::register(it);
}

fn help(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let s = match a.first() {
        Some(v) => {
            let n = v.as_str()?.to_string();
            // a function file shadows the built-in of the same name, so its help comes first
            match (it.user_help(&n), it.builtin_help(&n)) {
                (Some(u), Some(_)) => format!("{u}\n  (this shadows the built-in {n}; `which {n}` shows where it is)\n"),
                (Some(u), None) => format!("{u}\n"),
                (None, Some(h)) => format!("{h}\n"),
                (None, None) => {
                    let mut s = format!("No help for `{n}`: it is not a function, and no {n}.nm is on the path.\n");
                    if let Some(sug) = it.suggest(&n) {
                        s.push_str(&format!("Did you mean `{sug}`?\n"));
                    }
                    s
                }
            }
        }
        None => {
            let names = it.builtin_names();
            let mut s = String::from("Available functions (type `help(\"name\")` for details):\n");
            for chunk in names.chunks(8) {
                s.push_str("  ");
                s.push_str(&chunk.iter().map(|n| format!("{n:<10}")).collect::<String>());
                s.push('\n');
            }
            let mine: Vec<String> = it.user_functions().into_iter().map(|f| f.name).collect();
            if !mine.is_empty() {
                s.push_str("\nYour functions (on the path and in the current folder):\n");
                for chunk in mine.chunks(8) {
                    s.push_str("  ");
                    s.push_str(&chunk.iter().map(|n| format!("{n:<10}")).collect::<String>());
                    s.push('\n');
                }
            }
            s
        }
    };
    it.print(&s);
    Ok(vec![])
}

/// Whether the text is a number format (`.3f`, `%g`, `eng`, `si Hz`) rather than a variable name.
fn is_format_arg(s: &str) -> bool {
    let t = s.trim_start();
    t.starts_with(['%', '.']) || ["eng", "si", "d"].iter().any(|k| t == *k || t.starts_with(&format!("{k} ")))
        || t.split_whitespace().next().is_some_and(|w| w.len() > 1 && w.starts_with(|c: char| c.is_ascii_digit()))
}

/// printf-style formatting; the format is reused until all arguments are consumed.
pub fn sprintf(a: &[Value]) -> Result<String> {
    let fmt = arg(a, 0)?.as_str()?.to_string();
    let mut vals: Vec<Value> = Vec::new();
    // `%tex` takes a whole argument: the argument that starts at an element, and how many elements it has
    let mut whole: std::collections::HashMap<usize, (&Value, usize)> = std::collections::HashMap::new();
    for v in &a[1..] {
        let start = vals.len();
        match v {
            // characters stay text for %s and %c, and become their codes for a number
            // conversion (`sprintf('%d', 'a')` is 97): see below
            Value::Str(s) if crate::strings::is_missing(s) => vals.push(Value::Str("<missing>".into())),
            Value::Str(_) | Value::Char(_) => vals.push(v.clone()),
            // each string of a string array is one argument
            Value::Strs(x) => vals.extend(x.data.iter().map(|s| Value::Str(if crate::strings::is_missing(s) { "<missing>".into() } else { s.clone() }))),
            Value::CharMat(_) => vals.push(Value::Char(v.to_matrix()?.data.iter().map(|&x| char::from_u32(x as u32).unwrap_or('?')).collect())),
            // int64/uint64 elements stay exact for the integer conversions
            Value::Typed(t) if t.class.is_wide() => {
                vals.extend((0..t.m.data.len()).map(|k| Value::Typed(std::rc::Rc::new(crate::numtype::TypedArray::from_exact(t.class, &[1, 1], vec![t.exact_at(k)])))))
            }
            Value::Num(_) | Value::Bool(_) | Value::Typed(_) | Value::Sparse(_) => vals.extend(v.to_matrix()?.data.into_iter().map(Value::scalar)),
            // the numbers in their own unit (%tex writes the unit too)
            Value::Quantity(q) => vals.extend(q.value.data.iter().map(|&x| Value::scalar(x))),
            // only %tex can use these (and %s gives a clear error)
            other => match other.to_matrix() {
                Ok(m) if !matches!(other, Value::Complex(_)) => vals.extend(m.data.into_iter().map(Value::scalar)),
                _ => vals.push(other.clone()),
            },
        }
        whole.insert(start, (v, vals.len() - start));
    }
    let chars: Vec<char> = fmt.chars().collect();
    // Inside $…$ (LaTeX math) backslashes are kept as written, so '$\theta$' stays LaTeX.
    let mut dollars = Vec::new();
    let mut j = 0;
    while j < chars.len() {
        match chars[j] {
            '\\' => j += 1,
            '$' => dollars.push(j),
            _ => {}
        }
        j += 1;
    }
    let in_math = |i: usize| dollars.as_chunks::<2>().0.iter().any(|[a, b]| *a < i && i < *b);
    let mut out = String::new();
    let mut k = 0;
    loop {
        let mut i = 0;
        let mut used_any = false;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && i + 1 < chars.len() && !in_math(i) {
                match chars[i + 1] {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    '\\' | '"' | '\'' | '$' | '%' => out.push(chars[i + 1]),
                    // anything else (such as LaTeX's \frac) is kept as written
                    o => {
                        out.push('\\');
                        out.push(o);
                    }
                }
                i += 2;
                continue;
            }
            if c != '%' {
                out.push(c);
                i += 1;
                continue;
            }
            if chars.get(i + 1) == Some(&'%') {
                out.push('%');
                i += 2;
                continue;
            }
            let start = i + 1;
            let (spec, conv, j) = FmtSpec::parse(&chars, start)?;
            i = j + 1;
            if k >= vals.len() && !vals.is_empty() {
                return Ok(out);
            }
            let spec_text: String = chars[start..j].iter().collect();
            if conv == 't' && chars.get(j + 1) == Some(&'e') && chars.get(j + 2) == Some(&'x') {
                // %tex: the value as LaTeX, in $…$ unless the format is already in math there
                i = j + 3;
                used_any = true;
                let v = match whole.get(&k) {
                    Some(&(v, n)) => {
                        k += n.max(1);
                        Some(v)
                    }
                    None => {
                        k += 1;
                        vals.get(k - 1)
                    }
                };
                let Some(v) = v else { continue };
                let prec = spec_text.rsplit_once('.').and_then(|(_, p)| p.parse::<usize>().ok());
                let nf = crate::notebook::values::NumFmt { style: prec.map_or(Default::default(), crate::notebook::values::Style::Fixed), unit: None };
                let tex = crate::notebook::values::value_latex_fmt(v, &nf).map_err(|e| Error::msg(format!("%tex: {e}")))?;
                if in_math(start) {
                    out.push_str(&tex);
                } else {
                    out.push('$');
                    out.push_str(&tex);
                    out.push('$');
                }
                continue;
            }
            // `%*d`, `%.*f`: the width and precision come from the arguments
            let star = |k: &mut usize| -> Result<Option<usize>> {
                let v = vals.get(*k).map(Value::as_scalar).transpose()?;
                *k += 1;
                Ok(v.map(|x| x.max(0.0) as usize))
            };
            let w = if spec.star_width { star(&mut k)?.unwrap_or(0) } else { spec.width };
            let p = if spec.star_prec { star(&mut k)? } else { spec.prec };
            let (left, zero, plus) = (spec.left, spec.zero, spec.plus);
            // characters given to a number conversion become their codes, one per element
            if !matches!(conv, 's' | 'c') {
                if let Some(Value::Char(t)) = vals.get(k) {
                    let codes: Vec<Value> = t.chars().map(|ch| Value::scalar(ch as u32 as f64)).collect();
                    vals.splice(k..k + 1, codes);
                }
            }
            let v = vals.get(k);
            k += 1;
            used_any = true;
            let body = match (conv, v) {
                (_, None) => String::new(),
                ('s', Some(Value::Str(s) | Value::Char(s))) => match p {
                    Some(p) => s.chars().take(p).collect(),
                    None => s.clone(),
                },
                // a whole number for %s is a character code, as in MATLAB
                ('s', Some(v)) if v.as_scalar().is_ok_and(|x| x.fract() == 0.0 && (0.0..1114112.0).contains(&x)) => {
                    char::from_u32(v.as_scalar()? as u32).map(String::from).unwrap_or_default()
                }
                ('s', Some(v)) => fmt_num(v.as_scalar()?),
                ('c', Some(v)) => match v {
                    Value::Str(s) | Value::Char(s) => s.clone(),
                    v => char::from_u32(v.as_scalar()? as u32).map(String::from).unwrap_or_default(),
                },
                (_, Some(Value::Str(s))) => s.clone(),
                ('d' | 'i' | 'u', Some(Value::Typed(t))) if t.class.is_wide() => t.exact_at(0).to_string(),
                ('f' | 'F' | 'e' | 'E' | 'g' | 'G', Some(Value::Typed(t))) if t.class.is_wide() && t.exact.is_some() => crate::int64::format(conv, t.exact_at(0), p),
                ('x' | 'X' | 'o', Some(Value::Typed(t))) if t.class.is_wide() && t.exact_at(0) >= 0 => {
                    let n = t.exact_at(0);
                    match conv {
                        'x' => format!("{n:x}"),
                        'X' => format!("{n:X}"),
                        _ => format!("{n:o}"),
                    }
                }
                ('d' | 'i' | 'u', Some(v)) => {
                    let x = v.as_scalar()?;
                    if x.fract() == 0.0 && x.is_finite() { format!("{}", x as i64) } else { sprintf_non_integer(x) }
                }
                ('x' | 'X' | 'o', Some(v)) => {
                    let x = v.as_scalar()?;
                    if x.fract() == 0.0 && x.is_finite() && x >= 0.0 {
                        let n = x as u64;
                        match conv {
                            'x' => format!("{n:x}"),
                            'X' => format!("{n:X}"),
                            _ => format!("{n:o}"),
                        }
                    } else {
                        // MATLAB writes a negative or fractional value as %e
                        sprintf_non_integer(x)
                    }
                }
                ('f' | 'F', Some(v)) => format!("{:.*}", p.unwrap_or(6), v.as_scalar()?),
                ('e' | 'E', Some(v)) => {
                    let s = format!("{:.*e}", p.unwrap_or(6), v.as_scalar()?);
                    // Rust prints 1.5e3; C prints 1.5e+03
                    let s = match s.split_once('e') {
                        Some((m, e)) => {
                            let (sign, digits) = if let Some(d) = e.strip_prefix('-') { ('-', d) } else { ('+', e) };
                            format!("{m}e{sign}{digits:0>2}")
                        }
                        None => s,
                    };
                    if conv == 'E' { s.to_uppercase() } else { s }
                }
                ('g' | 'G', Some(v)) => {
                    let s = crate::value::g_format(v.as_scalar()?, p.unwrap_or(6));
                    if conv == 'G' { s.to_uppercase() } else { s }
                }
                (o, _) => return Err(Error::msg(format!("unsupported format `%{o}`"))),
            };
            let body = if plus && matches!(conv, 'd' | 'i' | 'f' | 'F' | 'e' | 'E' | 'g' | 'G') && !body.starts_with('-') { format!("+{body}") } else { body };
            let padded = if body.chars().count() >= w {
                body
            } else if left {
                format!("{body:<w$}")
            } else if zero && conv != 's' {
                let neg = body.starts_with('-');
                let digits = body.trim_start_matches('-');
                format!("{}{:0>width$}", if neg { "-" } else { "" }, digits, width = w - neg as usize)
            } else {
                format!("{body:>w$}")
            };
            out.push_str(&padded);
        }
        if !used_any || k >= vals.len() {
            break;
        }
    }
    Ok(out)
}

/// A non-whole value given to an integer conversion (`%d`, `%x`): written as `%e`, as
/// MATLAB does (`sprintf('%d', 1.5)` is 1.500000e+00).
fn sprintf_non_integer(x: f64) -> String {
    if !x.is_finite() {
        return fmt_num(x);
    }
    let s = format!("{x:.6e}");
    match s.split_once('e') {
        Some((m, e)) => {
            let (sign, digits) = if let Some(d) = e.strip_prefix('-') { ('-', d) } else { ('+', e) };
            format!("{m}e{sign}{digits:0>2}")
        }
        None => s,
    }
}

/// One conversion of a printf/scanf format after its `%`: flags, width (a number or `*`),
/// precision and the conversion letter. Shared by `sprintf` and `sscanf`.
#[derive(Default, Debug)]
pub(crate) struct FmtSpec {
    pub left: bool,
    pub zero: bool,
    pub plus: bool,
    /// `%*d` in sprintf; in sscanf, `%*d` reads a value and skips it
    pub star_width: bool,
    pub width: usize,
    pub star_prec: bool,
    pub prec: Option<usize>,
}

impl FmtSpec {
    /// Parse the conversion starting at `start` (just after `%`): the spec, the conversion
    /// letter and the letter's position.
    pub(crate) fn parse(chars: &[char], start: usize) -> Result<(FmtSpec, char, usize)> {
        let mut spec = FmtSpec::default();
        let mut j = start;
        while let Some(&c) = chars.get(j) {
            match c {
                '-' => spec.left = true,
                '0' => spec.zero = true,
                '+' => spec.plus = true,
                ' ' | '#' => {}
                _ => break,
            }
            j += 1;
        }
        let number = |j: &mut usize| -> Option<usize> {
            let s = *j;
            while chars.get(*j).is_some_and(char::is_ascii_digit) {
                *j += 1;
            }
            (*j > s).then(|| chars[s..*j].iter().collect::<String>().parse().unwrap_or(0))
        };
        if chars.get(j) == Some(&'*') {
            spec.star_width = true;
            j += 1;
        } else {
            spec.width = number(&mut j).unwrap_or(0);
        }
        if chars.get(j) == Some(&'.') {
            j += 1;
            if chars.get(j) == Some(&'*') {
                spec.star_prec = true;
                j += 1;
            } else {
                spec.prec = Some(number(&mut j).unwrap_or(0));
            }
        }
        // length modifiers (`%ld`, `%lu`) change nothing here
        while matches!(chars.get(j), Some('l' | 'h')) {
            j += 1;
        }
        match chars.get(j) {
            Some(&c) if c.is_ascii_alphabetic() => Ok((spec, c, j)),
            _ => Err(Error::msg("incomplete format specifier").hint("e.g. %d, %5.2f, %s, %x")),
        }
    }
}

fn ode45(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = match arg(&a, 0)? {
        Value::Func(f) => f.clone(),
        Value::Str(n) => std::rc::Rc::new(crate::value::Function::Named(n.clone())),
        _ => return Err(Error::msg("first argument must be a function handle, e.g. @(t, x) -x")),
    };
    let tspan = mat(&a, 1)?;
    if tspan.numel() < 2 {
        return Err(Error::msg("tspan must be [t0 tf]"));
    }
    let (t0, tf) = (tspan.data[0], tspan.data[tspan.numel() - 1]);
    let x0 = mat(&a, 2)?;
    let (rtol, atol) = match a.get(3) {
        Some(v) => {
            let m = v.to_matrix()?;
            (m.data[0], *m.data.get(1).unwrap_or(&1e-6))
        }
        None => (1e-3, 1e-6),
    };
    let n = x0.numel();
    let mut call = |t: f64, x: &[f64]| -> Result<Vec<f64>> {
        let r = it.call_function(&f, vec![Value::scalar(t), Value::Num(Matrix::col_vec(x.to_vec()))], 1)?;
        let d = r.into_iter().next().ok_or_else(|| Error::msg("f(t, x) returned nothing"))?.to_matrix()?;
        if d.numel() != n {
            return Err(Error::msg(format!("f(t, x) returned {} values but the state has {n}", d.numel())));
        }
        Ok(d.data.to_vec())
    };
    // Dormand–Prince 5(4) coefficients
    const C: [f64; 7] = [0.0, 1.0 / 5.0, 3.0 / 10.0, 4.0 / 5.0, 8.0 / 9.0, 1.0, 1.0];
    const A: [[f64; 6]; 7] = [
        [0.0; 6],
        [1.0 / 5.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [3.0 / 40.0, 9.0 / 40.0, 0.0, 0.0, 0.0, 0.0],
        [44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0, 0.0, 0.0, 0.0],
        [19372.0 / 6561.0, -25360.0 / 2187.0, 64448.0 / 6561.0, -212.0 / 729.0, 0.0, 0.0],
        [9017.0 / 3168.0, -355.0 / 33.0, 46732.0 / 5247.0, 49.0 / 176.0, -5103.0 / 18656.0, 0.0],
        [35.0 / 384.0, 0.0, 500.0 / 1113.0, 125.0 / 192.0, -2187.0 / 6784.0, 11.0 / 84.0],
    ];
    const B: [f64; 7] = [35.0 / 384.0, 0.0, 500.0 / 1113.0, 125.0 / 192.0, -2187.0 / 6784.0, 11.0 / 84.0, 0.0];
    const E: [f64; 7] = [71.0 / 57600.0, 0.0, -71.0 / 16695.0, 71.0 / 1920.0, -17253.0 / 339200.0, 22.0 / 525.0, -1.0 / 40.0];

    let dir = if tf >= t0 { 1.0 } else { -1.0 };
    let mut t = t0;
    let mut x = x0.data.clone();
    let mut ts = vec![t];
    let mut xs = vec![x.clone()];
    let mut h = dir * ((tf - t0).abs() / 100.0).max(1e-12);
    let mut k1 = call(t, &x)?;
    let mut steps = 0;
    while dir * (tf - t) > 1e-12 * (tf - t0).abs() {
        steps += 1;
        if steps > 1_000_000 {
            return Err(Error::msg("too many steps; the problem may be stiff").hint("a stiff solver (ode15s) is on the roadmap"));
        }
        if dir * (t + h - tf) > 0.0 {
            h = tf - t;
        }
        let mut k: Vec<Vec<f64>> = vec![k1.clone()];
        for s in 1..7 {
            let xi: Vec<f64> = (0..n).map(|i| x[i] + h * (0..s).map(|j| A[s][j] * k[j][i]).sum::<f64>()).collect();
            k.push(call(t + C[s] * h, &xi)?);
        }
        let xn: Vec<f64> = (0..n).map(|i| x[i] + h * (0..7).map(|j| B[j] * k[j][i]).sum::<f64>()).collect();
        let err = (0..n)
            .map(|i| {
                let e = h * (0..7).map(|j| E[j] * k[j][i]).sum::<f64>();
                let sc = atol + rtol * x[i].abs().max(xn[i].abs());
                (e / sc).powi(2)
            })
            .sum::<f64>()
            .sqrt()
            / (n as f64).sqrt();
        if err <= 1.0 || h.abs() < 1e-14 {
            t += h;
            x = xn.into();
            k1 = k[6].clone(); // FSAL
            ts.push(t);
            xs.push(x.clone());
        }
        let factor = if err == 0.0 { 5.0 } else { (0.9 * err.powf(-0.2)).clamp(0.2, 5.0) };
        h *= factor;
    }
    let mut y = Matrix::zeros(ts.len(), n);
    for (r, row) in xs.iter().enumerate() {
        for (c, &v) in row.iter().take(n).enumerate() {
            y.set(r, c, v);
        }
    }
    Ok(vec![Value::Num(Matrix::col_vec(ts)), Value::Num(y)])
}

fn diag_matrix(v: &[f64]) -> Matrix {
    let mut d = Matrix::zeros(v.len(), v.len());
    for (i, x) in v.iter().enumerate() {
        d.set(i, i, *x);
    }
    d
}

fn pairs_matrix(v: &[(f64, f64)]) -> Matrix {
    let mut m = Matrix::zeros(v.len(), 2);
    for (i, (re, im)) in v.iter().enumerate() {
        m.set(i, 0, *re);
        m.set(i, 1, *im);
    }
    m
}

/// True if every value's imaginary part is negligible.
fn all_real(v: &[(f64, f64)]) -> bool {
    v.iter().all(|(re, im)| im.abs() <= 1e-10 * re.abs().max(1.0))
}

/// Real polynomial coefficients (highest power first) with the given roots.
/// Complex roots are paired with their conjugates.
fn poly_from_roots(roots: &[(f64, f64)]) -> Vec<f64> {
    let mul = |p: &[f64], q: &[f64]| {
        let mut out = vec![0.0; p.len() + q.len() - 1];
        for (i, a) in p.iter().enumerate() {
            for (j, b) in q.iter().enumerate() {
                out[i + j] += a * b;
            }
        }
        out
    };
    let mut p = vec![1.0];
    for &(re, im) in roots {
        if im.abs() <= 1e-10 * re.abs().max(1.0) {
            p = mul(&p, &[1.0, -re]);
        } else if im > 0.0 {
            // (x - λ)(x - conj λ) = x² - 2 re x + |λ|²
            p = mul(&p, &[1.0, -2.0 * re, re * re + im * im]);
        }
    }
    p
}

/// Matrix exponential by scaling and squaring with a degree-6 Padé approximant.
pub(crate) fn expm(a: &Matrix) -> Result<Matrix> {
    if a.rows != a.cols {
        return Err(Error::msg("expm needs a square matrix"));
    }
    let n = a.rows;
    let norm1 = (0..n).map(|c| (0..n).map(|r| a.get(r, c).abs()).sum::<f64>()).fold(0.0, f64::max);
    let s = if norm1 > 0.5 { (norm1 / 0.5).log2().ceil() as i32 } else { 0 };
    let x = a.map(|v| v / 2f64.powi(s));
    // Padé(6,6): N = sum c_k X^k, D = sum (-1)^k c_k X^k
    let c = [1.0, 0.5, 5.0 / 44.0, 1.0 / 66.0, 1.0 / 792.0, 1.0 / 15840.0, 1.0 / 665280.0];
    let id = Matrix::eye(n, n);
    let mut xk = id.clone();
    let mut num = id.map(|v| v * c[0]);
    let mut den = num.clone();
    for (k, ck) in c.iter().enumerate().skip(1) {
        xk = xk.matmul(&x)?;
        let term = xk.map(|v| v * ck);
        num = num.zip(&term, "+", |p, q| p + q)?;
        den = den.zip(&term, "+", |p, q| if k % 2 == 1 { p - q } else { p + q })?;
    }
    let mut e = den.solve(&num)?;
    for _ in 0..s {
        e = e.matmul(&e)?;
    }
    Ok(e)
}

/// (Σ |x|^p)^(1/p) computed as m (Σ |x/m|^p)^(1/p) with m = max |x|, so that neither
/// [1e200 1e200] overflows nor [1e-200 1e-200] underflows. NaN anywhere gives NaN.
fn scaled_pnorm(x: &[f64], p: f64) -> f64 {
    if x.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let m = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if m == 0.0 || m.is_infinite() {
        return m;
    }
    if p == 2.0 {
        return m * x.iter().map(|v| (v / m) * (v / m)).sum::<f64>().sqrt();
    }
    m * x.iter().map(|v| (v.abs() / m).powf(p)).sum::<f64>().powf(1.0 / p)
}
