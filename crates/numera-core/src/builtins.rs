//! The standard library of builtin functions.

use crate::error::{Error, Result};
use crate::interp::{hcat, Interpreter};
use crate::matrix::Matrix;
use crate::plot::{Figure, PlotKind, Series};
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
/// (rows, cols) from `f(n)` or `f(r, c)` or `f([r c])`.
fn dims(a: &[Value]) -> Result<(usize, usize)> {
    match a.len() {
        0 => Ok((1, 1)),
        1 => {
            let m = mat(a, 0)?;
            if m.numel() == 2 {
                Ok((m.data[0] as usize, m.data[1] as usize))
            } else {
                let n = usize_arg(a, 0)?;
                Ok((n, n))
            }
        }
        _ => Ok((usize_arg(a, 0)?, usize_arg(a, 1)?)),
    }
}

/// Apply `f` to each column (or to the whole vector), producing a row vector.
fn reduce(m: &Matrix, f: impl Fn(&[f64]) -> f64) -> Matrix {
    if m.rows == 1 || m.cols == 1 {
        return Matrix::scalar(f(&m.data));
    }
    Matrix::row_vec((0..m.cols).map(|c| f(&m.data[c * m.rows..(c + 1) * m.rows])).collect())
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
    it.register("Inf", "Inf — positive infinity", |_, _, _| one(Value::scalar(f64::INFINITY)));
    it.register("inf", "inf — positive infinity", |_, _, _| one(Value::scalar(f64::INFINITY)));
    it.register("NaN", "NaN — not-a-number", |_, _, _| one(Value::scalar(f64::NAN)));
    it.register("nan", "nan — not-a-number", |_, _, _| one(Value::scalar(f64::NAN)));
    it.register("eps", "eps — machine epsilon", |_, _, _| one(Value::scalar(f64::EPSILON)));
    it.register("true", "true — logical 1", |_, _, _| one(Value::boolean(true)));
    it.register("false", "false — logical 0", |_, _, _| one(Value::boolean(false)));

    // ---- construction ----
    it.register("zeros", "zeros(n) / zeros(r, c) — matrix of zeros", |_, a, _| {
        let (r, c) = dims(&a)?;
        num(Matrix::zeros(r, c))
    });
    it.register("ones", "ones(n) / ones(r, c) — matrix of ones", |_, a, _| {
        let (r, c) = dims(&a)?;
        num(Matrix::filled(r, c, 1.0))
    });
    it.register("eye", "eye(n) / eye(r, c) — identity matrix", |_, a, _| {
        let (r, c) = dims(&a)?;
        num(Matrix::eye(r, c))
    });
    it.register("rand", "rand(n) / rand(r, c) — uniform random numbers in [0, 1)", |it, a, _| {
        let (r, c) = dims(&a)?;
        let d = (0..r * c).map(|_| next_f64(it)).collect();
        num(Matrix::new(r, c, d))
    });
    it.register("randn", "randn(n) / randn(r, c) — standard normal random numbers", |it, a, _| {
        let (r, c) = dims(&a)?;
        let d = (0..r * c)
            .map(|_| {
                let u1 = next_f64(it).max(1e-300);
                let u2 = next_f64(it);
                (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
            })
            .collect();
        num(Matrix::new(r, c, d))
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
        num(Matrix::row_vec((0..n).map(|i| x0 + (x1 - x0) * i as f64 / (n - 1) as f64).collect()))
    });
    it.register("diag", "diag(v) — diagonal matrix from a vector; diag(A) — diagonal of a matrix", |_, a, _| {
        let m = mat(&a, 0)?;
        if m.is_vector() {
            let n = m.numel();
            let mut d = Matrix::zeros(n, n);
            for i in 0..n {
                d.set(i, i, m.data[i]);
            }
            num(d)
        } else {
            num(Matrix::col_vec((0..m.rows.min(m.cols)).map(|i| m.get(i, i)).collect()))
        }
    });
    it.register("reshape", "reshape(A, r, c) — same elements, new shape (column-major)", |_, a, _| {
        let m = mat(&a, 0)?;
        let (r, c) = dims(&a[1..])?;
        if r * c != m.numel() {
            return Err(Error::msg(format!("cannot reshape {} elements into {r}×{c}", m.numel())));
        }
        num(Matrix::new(r, c, m.data))
    });
    it.register("repmat", "repmat(A, m, n) — tile A m times down and n times across", |_, a, _| {
        let m = mat(&a, 0)?;
        let (rr, cc) = dims(&a[1..])?;
        let mut out = Matrix::zeros(m.rows * rr, m.cols * cc);
        for bj in 0..cc {
            for bi in 0..rr {
                for c in 0..m.cols {
                    for r in 0..m.rows {
                        out.set(bi * m.rows + r, bj * m.cols + c, m.get(r, c));
                    }
                }
            }
        }
        num(out)
    });

    // ---- shape ----
    it.register("size", "size(A) — [rows cols]; [r, c] = size(A); size(A, dim)", |_, a, nargout| {
        let (r, c) = arg(&a, 0)?.size();
        if a.len() > 1 {
            return one(Value::scalar(if scal(&a, 1)? == 1.0 { r } else { c } as f64));
        }
        if nargout >= 2 {
            return Ok(vec![Value::scalar(r as f64), Value::scalar(c as f64)]);
        }
        num(Matrix::row_vec(vec![r as f64, c as f64]))
    });
    it.register("length", "length(A) — largest dimension", |_, a, _| {
        let (r, c) = arg(&a, 0)?.size();
        one(Value::scalar(if r == 0 || c == 0 { 0 } else { r.max(c) } as f64))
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
        "round" => f64::round, "round(x) — round to nearest integer";
        "fix" => f64::trunc, "fix(x) — round toward zero";
        "sign" => |x: f64| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }, "sign(x) — −1, 0 or 1";
        "deg2rad" => f64::to_radians, "deg2rad(x) — degrees to radians";
        "rad2deg" => f64::to_degrees, "rad2deg(x) — radians to degrees";
    );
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
    it.register("sum", "sum(A) — sum of a vector, or of each column", |_, a, _| num(reduce(&mat(&a, 0)?, |v| v.iter().sum())));
    it.register("prod", "prod(A) — product of a vector, or of each column", |_, a, _| num(reduce(&mat(&a, 0)?, |v| v.iter().product())));
    it.register("mean", "mean(A) — average of a vector, or of each column", |_, a, _| {
        num(reduce(&mat(&a, 0)?, |v| v.iter().sum::<f64>() / v.len() as f64))
    });
    it.register("std", "std(A) — sample standard deviation (n−1)", |_, a, _| {
        num(reduce(&mat(&a, 0)?, |v| {
            let n = v.len() as f64;
            let mu = v.iter().sum::<f64>() / n;
            (v.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt()
        }))
    });
    it.register("var", "var(A) — sample variance (n−1)", |_, a, _| {
        num(reduce(&mat(&a, 0)?, |v| {
            let n = v.len() as f64;
            let mu = v.iter().sum::<f64>() / n;
            v.iter().map(|x| (x - mu).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)
        }))
    });
    it.register("median", "median(A) — median of a vector, or of each column", |_, a, _| {
        num(reduce(&mat(&a, 0)?, |v| {
            let mut s = v.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            let n = s.len();
            if n == 0 { f64::NAN } else if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
        }))
    });
    it.register("any", "any(A) — true if any element is non-zero", |_, a, _| {
        one(Value::Bool(reduce(&mat(&a, 0)?, |v| v.iter().any(|&x| x != 0.0) as u8 as f64)))
    });
    it.register("all", "all(A) — true if all elements are non-zero", |_, a, _| {
        one(Value::Bool(reduce(&mat(&a, 0)?, |v| v.iter().all(|&x| x != 0.0) as u8 as f64)))
    });
    it.register("cumsum", "cumsum(v) — cumulative sum", |_, a, _| {
        let m = mat(&a, 0)?;
        let mut acc = 0.0;
        let mut out = m.clone();
        if m.is_vector() {
            for x in out.data.iter_mut() {
                acc += *x;
                *x = acc;
            }
        } else {
            for c in 0..m.cols {
                acc = 0.0;
                for r in 0..m.rows {
                    acc += m.get(r, c);
                    out.set(r, c, acc);
                }
            }
        }
        num(out)
    });
    for (name, is_max) in [("max", true), ("min", false)] {
        let help = if is_max { "max(A) — largest element (per column); [m, i] = max(v); max(a, b) element-wise" } else { "min(A) — smallest element (per column); [m, i] = min(v); min(a, b) element-wise" };
        it.register(name, help, move |_, a, nargout| {
            let better = move |x: f64, y: f64| if is_max { x > y } else { x < y };
            if a.len() >= 2 {
                return num(mat(&a, 0)?.zip(&mat(&a, 1)?, name, move |x, y| if better(y, x) || x.is_nan() { y } else { x })?);
            }
            let m = mat(&a, 0)?;
            if m.is_empty() {
                return Ok(vec![Value::Num(Matrix::empty()), Value::Num(Matrix::empty())]);
            }
            let pick = |v: &[f64]| {
                let mut bi = 0;
                for (i, &x) in v.iter().enumerate() {
                    if v[bi].is_nan() || better(x, v[bi]) {
                        bi = i;
                    }
                }
                (v[bi], bi as f64 + 1.0)
            };
            let vals = reduce(&m, |v| pick(v).0);
            let idx = reduce(&m, |v| pick(v).1);
            if nargout >= 2 { Ok(vec![Value::Num(vals), Value::Num(idx)]) } else { num(vals) }
        });
    }
    it.register("sort", "sort(v) — ascending sort; sort(v, \"descend\"); [s, i] = sort(v)", |_, a, nargout| {
        let m = mat(&a, 0)?;
        let desc = a.get(1).and_then(|v| v.as_str().ok()).is_some_and(|s| s.eq_ignore_ascii_case("descend"));
        let mut idx: Vec<usize> = (0..m.numel()).collect();
        idx.sort_by(|&i, &j| {
            let o = m.data[i].total_cmp(&m.data[j]);
            if desc { o.reverse() } else { o }
        });
        let shape = |d: Vec<f64>| if m.cols == 1 { Matrix::col_vec(d) } else { Matrix::row_vec(d) };
        let s = shape(idx.iter().map(|&i| m.data[i]).collect());
        if nargout >= 2 {
            Ok(vec![Value::Num(s), Value::Num(shape(idx.iter().map(|&i| i as f64 + 1.0).collect()))])
        } else {
            num(s)
        }
    });
    it.register("find", "find(x) — indices of non-zero elements", |_, a, _| {
        let m = mat(&a, 0)?;
        let d: Vec<f64> = m.data.iter().enumerate().filter(|(_, &x)| x != 0.0).map(|(i, _)| i as f64 + 1.0).collect();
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
    it.register("transpose", "transpose(A) — same as A'", |_, a, _| num(mat(&a, 0)?.transpose()));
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
    it.register("norm", "norm(v) — 2-norm of a vector; norm(A) — Frobenius norm of a matrix (MVP)", |_, a, _| {
        let m = mat(&a, 0)?;
        let p = if a.len() > 1 { scal(&a, 1)? } else { 2.0 };
        let r = if p.is_infinite() { m.data.iter().fold(0.0f64, |acc, x| acc.max(x.abs())) } else if p == 1.0 && m.is_vector() { m.data.iter().map(|x| x.abs()).sum() } else { m.data.iter().map(|x| x * x).sum::<f64>().sqrt() };
        one(Value::scalar(r))
    });
    it.register("eig", "eig(A) — eigenvalues of a symmetric matrix (general matrices: coming soon)", |_, a, _| {
        let m = mat(&a, 0)?;
        let sym = m.rows == m.cols && (0..m.rows).all(|i| (0..m.cols).all(|j| (m.get(i, j) - m.get(j, i)).abs() <= 1e-12 * (1.0 + m.get(i, j).abs())));
        if !sym {
            return Err(Error::msg("only symmetric matrices are supported in this version").hint("general eigenvalues arrive with the faer backend (see ARCHITECTURE.md)"));
        }
        num(Matrix::col_vec(m.eig_symmetric()?))
    });
    it.register("polyval", "polyval(p, x) — evaluate polynomial with coefficients p (highest power first)", |_, a, _| {
        let p = mat(&a, 0)?;
        num(mat(&a, 1)?.map(|x| p.data.iter().fold(0.0, |acc, c| acc * x + c)))
    });
    it.register("conv", "conv(a, b) — convolution / polynomial multiplication", |_, a, _| {
        let (x, y) = (mat(&a, 0)?.data, mat(&a, 1)?.data);
        if x.is_empty() || y.is_empty() {
            return num(Matrix::zeros(1, 0));
        }
        let mut out = vec![0.0; x.len() + y.len() - 1];
        for (i, p) in x.iter().enumerate() {
            for (j, q) in y.iter().enumerate() {
                out[i + j] += p * q;
            }
        }
        num(Matrix::row_vec(out))
    });
    it.register("horzcat", "horzcat(a, b, ...) — same as [a, b, ...]", |_, a, _| {
        let ms: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
        num(hcat(&ms)?)
    });

    // ---- ODE solver ----
    it.register(
        "ode45",
        "[t, y] = ode45(f, [t0 tf], x0) — adaptive Dormand–Prince solver for x' = f(t, x).\n  Each row of y is the state at the matching time in t. Optional 4th arg: [reltol abstol].",
        ode45,
    );

    // ---- output & strings ----
    it.register("disp", "disp(x) — print a value without its name", |it, a, _| {
        let s = match arg(&a, 0)? {
            Value::Str(s) => format!("{s}\n"),
            Value::Func(f) => format!("{}\n", f.describe()),
            v => {
                let m = v.to_matrix()?;
                if m.is_scalar() { format!("{}\n", fmt_num(m.data[0])) } else { format_matrix(&m) }
            }
        };
        it.print(&s);
        Ok(vec![])
    });
    it.register("fprintf", "fprintf(fmt, args...) — formatted print, e.g. fprintf(\"x = %.3f\\n\", x)", |it, a, _| {
        let s = sprintf(&a)?;
        it.print(&s);
        Ok(vec![])
    });
    it.register("printf", "printf(fmt, args...) — same as fprintf", |it, a, _| {
        let s = sprintf(&a)?;
        it.print(&s);
        Ok(vec![])
    });
    it.register("sprintf", "sprintf(fmt, args...) — formatted string", |_, a, _| one(Value::Str(sprintf(&a)?)));
    it.register("num2str", "num2str(x) — number to string", |_, a, _| {
        let m = mat(&a, 0)?;
        one(Value::Str(if m.is_scalar() { fmt_num(m.data[0]) } else { m.data.iter().map(|&x| fmt_num(x)).collect::<Vec<_>>().join("  ") }))
    });
    it.register("mat2str", "mat2str(A) — matrix to its literal, e.g. \"[1 2;3 4]\"", |_, a, _| {
        let m = mat(&a, 0)?;
        let rows: Vec<String> = (0..m.rows).map(|r| (0..m.cols).map(|c| fmt_num(m.get(r, c))).collect::<Vec<_>>().join(" ")).collect();
        one(Value::Str(if m.is_scalar() { rows[0].clone() } else { format!("[{}]", rows.join(";")) }))
    });
    it.register("str2num", "str2num(s) — parse a number", |_, a, _| {
        let s = arg(&a, 0)?.as_str()?;
        one(Value::scalar(s.trim().parse().map_err(|_| Error::msg(format!("`{s}` is not a number")))?))
    });
    it.register("strcat", "strcat(a, b, ...) — concatenate strings", |_, a, _| {
        let mut s = String::new();
        for v in &a {
            match v {
                Value::Str(x) => s.push_str(x),
                v => s.push_str(&fmt_num(v.as_scalar()?)),
            }
        }
        one(Value::Str(s))
    });
    it.register("upper", "upper(s) — uppercase", |_, a, _| one(Value::Str(arg(&a, 0)?.as_str()?.to_uppercase())));
    it.register("lower", "lower(s) — lowercase", |_, a, _| one(Value::Str(arg(&a, 0)?.as_str()?.to_lowercase())));
    it.register("strcmp", "strcmp(a, b) — true if the strings are equal", |_, a, _| {
        one(Value::boolean(matches!((arg(&a, 0)?, arg(&a, 1)?), (Value::Str(x), Value::Str(y)) if x == y)))
    });
    it.register("class", "class(x) — type name", |_, a, _| one(Value::Str(arg(&a, 0)?.type_name().into())));
    it.register("error", "error(msg) — raise an error", |_, a, _| {
        Err(Error::msg(if a.len() > 1 { sprintf(&a)? } else { arg(&a, 0)?.as_str()?.to_string() }))
    });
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
    it.register("clear", "clear — remove all workspace variables", |it, _, _| {
        it.clear_vars();
        Ok(vec![])
    });
    it.register("clc", "clc — clear the console (no-op outside the GUI)", |_, _, _| Ok(vec![]));
    it.register("exist", "exist(\"name\") — 1 if a variable, 2 if a function, else 0", |it, a, _| {
        let n = arg(&a, 0)?.as_str()?;
        let r = if it.get_var(n).is_some() { 1.0 } else if it.builtin_help(n).is_some() { 2.0 } else { 0.0 };
        one(Value::scalar(r))
    });
    it.register("tic", "tic — start a stopwatch", |_, _, _| {
        TIC.with(|t| t.set(Some(std::time::Instant::now())));
        Ok(vec![])
    });
    it.register("toc", "toc — seconds since tic", |it, _, nargout| {
        let s = TIC.with(|t| t.get()).map_or(0.0, |t| t.elapsed().as_secs_f64());
        if nargout == 0 {
            it.print(&format!("Elapsed time is {s:.6} seconds.\n"));
            return Ok(vec![]);
        }
        one(Value::scalar(s))
    });
    it.register("help", "help name — show help for a function; help — list all functions", |it, a, _| {
        let s = match a.first() {
            Some(v) => {
                let n = v.as_str()?;
                match it.builtin_help(n) {
                    Some(h) => format!("{h}\n"),
                    None => format!("No help for `{n}`.\n"),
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
                s
            }
        };
        it.print(&s);
        Ok(vec![])
    });

    // ---- plotting ----
    for (name, kind, help) in [
        ("plot", PlotKind::Line, "plot(x, y, ...) — line plot. Several series: plot(x, [y1; y2]) or plot(x1, y1, x2, y2).\n  Options as name/value pairs: \"title\", \"xlabel\", \"ylabel\", \"legend\" (comma-separated), \"grid\" (\"on\"/\"off\")."),
        ("scatter", PlotKind::Scatter, "scatter(x, y, ...) — scatter plot; same options as plot"),
        ("bar", PlotKind::Bar, "bar(y) / bar(x, y, ...) — bar chart; same options as plot"),
        ("stairs", PlotKind::Stairs, "stairs(x, y, ...) — staircase plot (for discrete-time signals); same options as plot"),
    ] {
        it.register(name, help, move |it, a, _| {
            let fig = make_figure(&a, kind)?;
            it.figures.push(fig);
            Ok(vec![])
        });
    }
}

fn make_figure(a: &[Value], kind: PlotKind) -> Result<Figure> {
    let split = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let (data, opts) = a.split_at(split);
    let mut fig = Figure { grid: true, ..Default::default() };
    let mut pairs: Vec<(Matrix, Matrix)> = Vec::new();
    match data.len() {
        0 => return Err(Error::msg("no data to plot")),
        1 => {
            let y = data[0].to_matrix()?;
            let x = Matrix::row_vec((1..=y.numel().max(if y.is_vector() { 0 } else { y.rows })).map(|i| i as f64).collect());
            pairs.push((x, y));
        }
        n if n % 2 == 0 => {
            for c in data.chunks(2) {
                pairs.push((c[0].to_matrix()?, c[1].to_matrix()?));
            }
        }
        _ => return Err(Error::msg("give x and y data in pairs: plot(x1, y1, x2, y2, ...)")),
    }
    for (x, y) in pairs {
        let n = x.numel();
        if y.numel() == n {
            fig.series.push(Series { x: x.data.clone(), y: y.data.clone(), label: None, kind });
        } else if y.cols == n {
            for r in 0..y.rows {
                fig.series.push(Series { x: x.data.clone(), y: (0..n).map(|c| y.get(r, c)).collect(), label: None, kind });
            }
        } else if y.rows == n {
            for c in 0..y.cols {
                fig.series.push(Series { x: x.data.clone(), y: (0..n).map(|r| y.get(r, c)).collect(), label: None, kind });
            }
        } else {
            return Err(Error::msg(format!("x has {n} elements but y is {}×{}", y.rows, y.cols)).hint("x and y must have matching lengths"));
        }
    }
    let mut i = 0;
    while i < opts.len() {
        let key = opts[i].as_str()?.to_lowercase();
        let val = opts.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?.as_str()?.to_string();
        match key.as_str() {
            "title" => fig.title = Some(val),
            "xlabel" => fig.xlabel = Some(val),
            "ylabel" => fig.ylabel = Some(val),
            "grid" => fig.grid = val != "off",
            "legend" => {
                for (s, l) in fig.series.iter_mut().zip(val.split(',')) {
                    s.label = Some(l.trim().to_string());
                }
            }
            _ => return Err(Error::msg(format!("unknown plot option \"{key}\"")).hint("options: title, xlabel, ylabel, legend, grid")),
        }
        i += 2;
    }
    Ok(fig)
}

/// printf-style formatting; the format is reused until all arguments are consumed.
pub fn sprintf(a: &[Value]) -> Result<String> {
    let fmt = arg(a, 0)?.as_str()?.to_string();
    let mut vals: Vec<Value> = Vec::new();
    for v in &a[1..] {
        match v {
            Value::Str(_) => vals.push(v.clone()),
            other => vals.extend(other.to_matrix()?.data.into_iter().map(Value::scalar)),
        }
    }
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut k = 0;
    loop {
        let mut i = 0;
        let mut used_any = false;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && i + 1 < chars.len() {
                out.push(match chars[i + 1] {
                    'n' => '\n',
                    't' => '\t',
                    '\\' => '\\',
                    o => o,
                });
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
            let mut j = start;
            while j < chars.len() && !chars[j].is_ascii_alphabetic() {
                j += 1;
            }
            let spec: String = chars[start..j].iter().collect();
            let conv = *chars.get(j).ok_or_else(|| Error::msg("incomplete format specifier"))?;
            i = j + 1;
            if k >= vals.len() && !vals.is_empty() {
                return Ok(out);
            }
            let v = vals.get(k);
            k += 1;
            used_any = true;
            let left = spec.starts_with('-');
            let zero = spec.trim_start_matches('-').starts_with('0');
            let spec_t = spec.trim_start_matches(['-', '+', ' ', '0']);
            let (w, p) = match spec_t.split_once('.') {
                Some((w, p)) => (w.parse::<usize>().unwrap_or(0), p.parse::<usize>().ok()),
                None => (spec_t.parse::<usize>().unwrap_or(0), None),
            };
            let body = match (conv, v) {
                (_, None) => String::new(),
                ('s', Some(Value::Str(s))) => s.clone(),
                ('s', Some(v)) => fmt_num(v.as_scalar()?),
                ('c', Some(v)) => match v {
                    Value::Str(s) => s.clone(),
                    v => char::from_u32(v.as_scalar()? as u32).map(String::from).unwrap_or_default(),
                },
                (_, Some(Value::Str(s))) => s.clone(),
                ('d' | 'i' | 'u', Some(v)) => {
                    let x = v.as_scalar()?;
                    if x.fract() == 0.0 { format!("{}", x as i64) } else { fmt_num(x) }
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
                    let x = v.as_scalar()?;
                    let p = p.unwrap_or(6).max(1);
                    if x != 0.0 && (x.abs() < 1e-4 || x.abs() >= 10f64.powi(p as i32)) {
                        format!("{:.*e}", p - 1, x)
                    } else {
                        let s = format!("{:.*}", p.saturating_sub(1 + x.abs().log10().floor().max(0.0) as usize), x);
                        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
                    }
                }
                (o, _) => return Err(Error::msg(format!("unsupported format `%{o}`"))),
            };
            let padded = if body.len() >= w {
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
        Ok(d.data)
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
            x = xn;
            k1 = k[6].clone(); // FSAL
            ts.push(t);
            xs.push(x.clone());
        }
        let factor = if err == 0.0 { 5.0 } else { (0.9 * err.powf(-0.2)).clamp(0.2, 5.0) };
        h *= factor;
    }
    let mut y = Matrix::zeros(ts.len(), n);
    for (r, row) in xs.iter().enumerate() {
        for c in 0..n {
            y.set(r, c, row[c]);
        }
    }
    Ok(vec![Value::Num(Matrix::col_vec(ts)), Value::Num(y)])
}
