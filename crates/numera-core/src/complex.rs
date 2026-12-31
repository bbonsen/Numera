//! Complex numbers: `3 + 4i`, arithmetic, `abs`/`angle`/`real`/`imag`/`conj`, display.
//!
//! A complex array is a pair of real matrices. Results whose imaginary parts are all zero
//! become real again, as in MATLAB, so `(1 + 2i) * (1 - 2i)` is the real number 5.

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::fmt::Write;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct ComplexMatrix {
    pub re: Matrix,
    pub im: Matrix,
}

impl ComplexMatrix {
    pub fn numel(&self) -> usize {
        self.re.numel()
    }
    pub fn size(&self) -> (usize, usize) {
        (self.re.rows, self.re.cols)
    }
}

/// A complex scalar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct C {
    pub re: f64,
    pub im: f64,
}

impl C {
    pub fn new(re: f64, im: f64) -> C {
        C { re, im }
    }
    fn add(self, o: C) -> C {
        C::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: C) -> C {
        C::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: C) -> C {
        if self.im == 0.0 && o.im == 0.0 {
            return C::new(self.re * o.re, 0.0);
        }
        C::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
    fn div(self, o: C) -> C {
        if o.im == 0.0 {
            return C::new(self.re / o.re, self.im / o.re);
        }
        // Smith's algorithm avoids overflow in |o|²
        if o.re.abs() >= o.im.abs() {
            let r = o.im / o.re;
            let d = o.re + o.im * r;
            C::new((self.re + self.im * r) / d, (self.im - self.re * r) / d)
        } else {
            let r = o.re / o.im;
            let d = o.re * r + o.im;
            C::new((self.re * r + self.im) / d, (self.im * r - self.re) / d)
        }
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    fn exp(self) -> C {
        let e = self.re.exp();
        if self.im == 0.0 {
            return C::new(e, 0.0);
        }
        C::new(e * self.im.cos(), e * self.im.sin())
    }
    fn ln(self) -> C {
        C::new(self.abs().ln(), self.arg())
    }
    fn sqrt(self) -> C {
        if self.im == 0.0 && self.re >= 0.0 {
            return C::new(self.re.sqrt(), 0.0);
        }
        let r = self.abs();
        let re = ((r + self.re) / 2.0).sqrt();
        let im = ((r - self.re) / 2.0).sqrt();
        C::new(re, if self.im < 0.0 { -im } else { im })
    }
    fn pow(self, p: C) -> C {
        if p.im == 0.0 && self.im == 0.0 && (self.re >= 0.0 || p.re.fract() == 0.0) {
            return C::new(self.re.powf(p.re), 0.0);
        }
        if p.im == 0.0 && p.re.fract() == 0.0 && p.re.abs() <= 64.0 {
            // exact repeated multiplication for small integer powers
            let mut acc = C::new(1.0, 0.0);
            for _ in 0..p.re.abs() as u32 {
                acc = acc.mul(self);
            }
            return if p.re < 0.0 { C::new(1.0, 0.0).div(acc) } else { acc };
        }
        if self.re == 0.0 && self.im == 0.0 {
            return if p.re > 0.0 { C::new(0.0, 0.0) } else { C::new(f64::INFINITY, 0.0) };
        }
        p.mul(self.ln()).exp()
    }
    fn sin(self) -> C {
        C::new(self.re.sin() * self.im.cosh(), self.re.cos() * self.im.sinh())
    }
    fn cos(self) -> C {
        C::new(self.re.cos() * self.im.cosh(), -(self.re.sin() * self.im.sinh()))
    }
    fn tan(self) -> C {
        self.sin().div(self.cos())
    }
    fn sinh(self) -> C {
        C::new(self.re.sinh() * self.im.cos(), self.re.cosh() * self.im.sin())
    }
    fn cosh(self) -> C {
        C::new(self.re.cosh() * self.im.cos(), self.re.sinh() * self.im.sin())
    }
    fn tanh(self) -> C {
        self.sinh().div(self.cosh())
    }
    /// asin z = −i·ln(iz + √(1 − z²))
    fn asin(self) -> C {
        let iz = C::new(-self.im, self.re);
        let w = iz.add(C::new(1.0, 0.0).sub(self.mul(self)).sqrt()).ln();
        C::new(w.im, -w.re)
    }
    fn acos(self) -> C {
        C::new(std::f64::consts::FRAC_PI_2, 0.0).sub(self.asin())
    }
    /// atan z = (i/2)·(ln(1 − iz) − ln(1 + iz))
    fn atan(self) -> C {
        let iz = C::new(-self.im, self.re);
        let d = C::new(1.0, 0.0).sub(iz).ln().sub(C::new(1.0, 0.0).add(iz).ln());
        C::new(-d.im / 2.0, d.re / 2.0)
    }
    fn asinh(self) -> C {
        self.add(self.mul(self).add(C::new(1.0, 0.0)).sqrt()).ln()
    }
    fn acosh(self) -> C {
        if self.im == 0.0 && self.re < 1.0 {
            // exact on the real line: i·acos(x) on [-1, 1), acosh(-x) + iπ below
            return if self.re >= -1.0 { C::new(0.0, self.re.acos()) } else { C::new((-self.re).acosh(), std::f64::consts::PI) };
        }
        let one = C::new(1.0, 0.0);
        self.add(self.add(one).sqrt().mul(self.sub(one).sqrt())).ln()
    }
    fn atanh(self) -> C {
        if self.im == 0.0 && self.re.abs() > 1.0 {
            // real x beyond ±1: the branch approached from above, as C99 and Octave do
            return C::new(0.5 * ((1.0 + self.re) / (1.0 - self.re)).abs().ln(), std::f64::consts::FRAC_PI_2);
        }
        let one = C::new(1.0, 0.0);
        let d = one.add(self).ln().sub(one.sub(self).ln());
        C::new(d.re / 2.0, d.im / 2.0)
    }
    fn log10(self) -> C {
        let l = self.ln();
        C::new(l.re / std::f64::consts::LN_10, l.im / std::f64::consts::LN_10)
    }
    fn log2(self) -> C {
        let l = self.ln();
        C::new(l.re / std::f64::consts::LN_2, l.im / std::f64::consts::LN_2)
    }
    fn sign(self) -> C {
        let r = self.abs();
        if r == 0.0 { C::new(0.0, 0.0) } else { C::new(self.re / r, self.im / r) }
    }
    /// MATLAB's order for complex values: by magnitude, then by angle.
    fn order(self, o: C) -> std::cmp::Ordering {
        self.abs().total_cmp(&o.abs()).then(self.arg().total_cmp(&o.arg()))
    }
}

/// Determinant by LU with partial pivoting.
fn det(z: &(Matrix, Matrix)) -> Result<C> {
    let n = z.0.rows;
    if n != z.0.cols {
        return Err(Error::msg("det needs a square matrix"));
    }
    let mut a: Vec<C> = (0..n * n).map(|k| C::new(z.0.data[k], z.1.data[k])).collect();
    let at = |r: usize, c: usize| c * n + r;
    let mut d = C::new(1.0, 0.0);
    for k in 0..n {
        let p = (k..n).max_by(|&x, &y| a[at(x, k)].abs().total_cmp(&a[at(y, k)].abs())).unwrap();
        if a[at(p, k)].abs() == 0.0 {
            return Ok(C::new(0.0, 0.0));
        }
        if p != k {
            for c in 0..n {
                a.swap(at(p, c), at(k, c));
            }
            d = C::new(-d.re, -d.im);
        }
        let piv = a[at(k, k)];
        d = d.mul(piv);
        for r in k + 1..n {
            let f = a[at(r, k)].div(piv);
            for c in k..n {
                a[at(r, c)] = a[at(r, c)].sub(f.mul(a[at(k, c)]));
            }
        }
    }
    Ok(d)
}

/// A complex function of a real argument that leaves the real line outside `domain`
/// (asin(2), log(-1)): Some(complex result) when any element is outside it.
fn off_domain(a: &[Value], domain: fn(f64) -> bool, f: fn(C) -> C) -> Option<Result<Vec<Value>>> {
    match a.first() {
        Some(v @ Value::Complex(_)) => Some(parts(v).map(|z| vec![map(&z, f)])),
        Some(v @ (Value::Num(_) | Value::Bool(_))) => {
            let m = v.as_matrix().ok()?;
            if m.data.iter().all(|&x| domain(x) || x.is_nan()) {
                return None;
            }
            Some(parts(v).map(|z| vec![map(&z, f)]))
        }
        _ => None,
    }
}

/// A numeric value from real and imaginary parts: real if every imaginary part is 0.
pub fn complex_val(re: Matrix, im: Matrix) -> Value {
    if im.data.iter().all(|&x| x == 0.0) {
        Value::Num(re)
    } else {
        Value::Complex(Rc::new(ComplexMatrix { re, im }))
    }
}

/// Real and imaginary parts of a numeric value.
pub fn parts(v: &Value) -> Result<(Matrix, Matrix)> {
    match v {
        Value::Complex(z) => Ok((z.re.clone(), z.im.clone())),
        Value::SparseComplex(z) => Ok((z.re.dense().clone(), z.im.dense().clone())),
        v => {
            let m = v.to_matrix()?;
            let z = m.map(|_| 0.0); // the same shape, N-D too
            Ok((m, z))
        }
    }
}

/// A column of complex values from (re, im) pairs.
pub fn from_pairs(v: &[(f64, f64)]) -> Value {
    complex_val(Matrix::col_vec(v.iter().map(|p| p.0).collect()), Matrix::col_vec(v.iter().map(|p| p.1).collect()))
}

/// (re, im) pairs of every element of a numeric value.
pub fn to_pairs(v: &Value) -> Result<Vec<(f64, f64)>> {
    let (re, im) = parts(v)?;
    Ok(re.data.into_iter().zip(im.data).collect())
}

pub fn fmt_complex(re: f64, im: f64) -> String {
    let sign = if im < 0.0 { '-' } else { '+' };
    format!("{} {sign} {}i", crate::value::fmt_num(re), crate::value::fmt_num(im.abs()))
}

/// A complex number as values are displayed, in the current `format`.
fn display_complex(re: f64, im: f64) -> String {
    let sign = if im < 0.0 { '-' } else { '+' };
    format!("{} {sign} {}i", crate::value::display_num(re), crate::value::display_num(im.abs()))
}

fn cells(z: &ComplexMatrix) -> Vec<String> {
    z.re.data.iter().zip(&z.im.data).map(|(&r, &i)| display_complex(r, i)).collect()
}

fn rows_text(z: &ComplexMatrix) -> String {
    let c = cells(z);
    let w = c.iter().map(|s| s.chars().count()).max().unwrap_or(1);
    let (rows, cols) = z.size();
    let mut out = String::new();
    for r in 0..rows {
        for col in 0..cols {
            let _ = write!(out, "   {:>w$}", c[col * rows + r]);
        }
        out.push('\n');
    }
    out
}

/// Builtins that act on the real and imaginary parts of a complex value separately.
pub(crate) const PARTWISE: &[&str] = &["sum", "mean", "cumsum", "diff", "reshape", "circshift", "repmat", "diag", "trace", "transpose", "round", "fix", "floor", "ceil", "trapz", "permute", "ipermute", "squeeze", "flip", "fliplr", "flipud", "rot90"];

pub fn display(z: &ComplexMatrix, name: &str) -> String {
    if z.numel() == 1 {
        return format!("{name} = {}\n", display_complex(z.re.data[0], z.im.data[0]));
    }
    if z.re.is_nd() && z.numel() > 0 {
        return crate::nd::display_page_cells(&z.re.dims(), &cells(z), name);
    }
    format!("{name} =\n\n{}\n", rows_text(z))
}

/// `disp(z)`: the value without its name.
pub fn plain(z: &ComplexMatrix) -> String {
    if z.numel() == 1 {
        return format!("{}\n", display_complex(z.re.data[0], z.im.data[0]));
    }
    if z.re.is_nd() && z.numel() > 0 {
        let text = crate::nd::display_page_cells(&z.re.dims(), &cells(z), "ans");
        return text.strip_prefix("ans =\n\n").unwrap_or(&text).to_string();
    }
    rows_text(z)
}

// ---------------- arithmetic ----------------

/// Element-wise op with MATLAB broadcasting on complex operands.
fn zip(a: &(Matrix, Matrix), b: &(Matrix, Matrix), op: &str, f: impl Fn(C, C) -> C) -> Result<Value> {
    // broadcast element positions with the real rules (N-D too), then combine the elements
    let ia = a.0.map(|_| 0.0).same_shape((0..a.0.numel()).map(|k| k as f64).collect());
    let ib = b.0.map(|_| 0.0).same_shape((0..b.0.numel()).map(|k| k as f64).collect());
    let from_a = ia.zip(&ib, op, |x, _| x)?; // checks sizes, gives the result shape
    let from_b = ia.zip(&ib, op, |_, y| y)?;
    let n = from_a.numel();
    let (mut re, mut im) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for (&ka, &kb) in from_a.data.iter().zip(&from_b.data) {
        let (ka, kb) = (ka as usize, kb as usize);
        let z = f(C::new(a.0.data[ka], a.1.data[ka]), C::new(b.0.data[kb], b.1.data[kb]));
        re.push(z.re);
        im.push(z.im);
    }
    Ok(complex_val(from_a.same_shape(re), from_a.same_shape(im)))
}

/// Element-wise comparison or logic on complex operands.
fn zip_bool(a: &(Matrix, Matrix), b: &(Matrix, Matrix), op: &str, f: impl Fn(C, C) -> bool) -> Result<Value> {
    let v = zip(a, b, op, |x, y| C::new(f(x, y) as u8 as f64, 0.0))?;
    Ok(Value::Bool(v.to_matrix()?))
}

fn sub(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    a.zip(b, "-", |p, q| p - q)
}
fn add(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    a.zip(b, "+", |p, q| p + q)
}

fn matmul(a: &(Matrix, Matrix), b: &(Matrix, Matrix)) -> Result<(Matrix, Matrix)> {
    let re = sub(&a.0.matmul(&b.0)?, &a.1.matmul(&b.1)?)?;
    let im = add(&a.0.matmul(&b.1)?, &a.1.matmul(&b.0)?)?;
    Ok((re, im))
}

/// Solve A X = B for complex A and B through the real system [Ar -Ai; Ai Ar].
fn solve(a: &(Matrix, Matrix), b: &(Matrix, Matrix)) -> Result<(Matrix, Matrix)> {
    let (m, n) = (a.0.rows, a.0.cols);
    let k = b.0.cols;
    if b.0.rows != m {
        return Err(Error::msg(format!("Dimension mismatch in `\\`: {m}×{n} \\ {}×{k}", b.0.rows)));
    }
    let mut big = Matrix::zeros(2 * m, 2 * n);
    let mut rhs = Matrix::zeros(2 * m, k);
    for c in 0..n {
        for r in 0..m {
            let (x, y) = (a.0.get(r, c), a.1.get(r, c));
            big.set(r, c, x);
            big.set(r, c + n, -y);
            big.set(r + m, c, y);
            big.set(r + m, c + n, x);
        }
    }
    for c in 0..k {
        for r in 0..m {
            rhs.set(r, c, b.0.get(r, c));
            rhs.set(r + m, c, b.1.get(r, c));
        }
    }
    let x = big.solve(&rhs)?;
    let mut re = Matrix::zeros(n, k);
    let mut im = Matrix::zeros(n, k);
    for c in 0..k {
        for r in 0..n {
            re.set(r, c, x.get(r, c));
            im.set(r, c, x.get(r + n, c));
        }
    }
    Ok((re, im))
}

fn transpose(z: &(Matrix, Matrix)) -> (Matrix, Matrix) {
    (z.0.transpose(), z.1.transpose())
}

/// Binary operators when either side is complex (or a real power needs a complex result).
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    let x = parts(a)?;
    let y = parts(b)?;
    let scalar = |m: &(Matrix, Matrix)| m.0.is_scalar();
    Ok(match op {
        BinOp::Add => zip(&x, &y, "+", C::add)?,
        BinOp::Sub => zip(&x, &y, "-", C::sub)?,
        BinOp::ElMul => zip(&x, &y, ".*", C::mul)?,
        BinOp::ElDiv => zip(&x, &y, "./", C::div)?,
        BinOp::ElLDiv => zip(&x, &y, ".\\", |p, q| q.div(p))?,
        BinOp::ElPow => zip(&x, &y, ".^", C::pow)?,
        BinOp::MatMul if scalar(&x) || scalar(&y) => zip(&x, &y, "*", C::mul)?,
        BinOp::MatMul => {
            if x.0.cols != y.0.rows {
                return Err(Error::msg(format!("Inner matrix dimensions must agree: {}×{} * {}×{}", x.0.rows, x.0.cols, y.0.rows, y.0.cols))
                    .hint("did you mean element-wise `.*`?"));
            }
            let (re, im) = matmul(&x, &y)?;
            complex_val(re, im)
        }
        BinOp::MatDiv if scalar(&y) => zip(&x, &y, "/", C::div)?,
        BinOp::MatDiv => {
            // A / B = (B.' \ A.').'
            let (re, im) = transpose(&solve(&transpose(&y), &transpose(&x))?);
            complex_val(re, im)
        }
        BinOp::MatLDiv if scalar(&x) => zip(&x, &y, "\\", |p, q| q.div(p))?,
        BinOp::MatLDiv => {
            let (re, im) = solve(&x, &y)?;
            complex_val(re, im)
        }
        BinOp::MatPow if scalar(&x) && scalar(&y) => zip(&x, &y, "^", C::pow)?,
        BinOp::MatPow => {
            let p = match (y.0.as_scalar(), y.1.as_scalar()) {
                (Some(p), Some(0.0)) if p.fract() == 0.0 => p,
                _ => return Err(Error::msg("`^` needs a square matrix and an integer exponent").hint("use `.^` for element-wise power")),
            };
            if x.0.rows != x.0.cols {
                return Err(Error::msg("Matrix power requires a square matrix").hint("use `.^` for element-wise power"));
            }
            let n = x.0.rows;
            let mut base = if p < 0.0 { solve(&x, &(Matrix::eye(n, n), Matrix::zeros(n, n)))? } else { x };
            let mut acc = (Matrix::eye(n, n), Matrix::zeros(n, n));
            let mut e = p.abs() as u64;
            while e > 0 {
                if e & 1 == 1 {
                    acc = matmul(&acc, &base)?;
                }
                base = matmul(&base, &base)?;
                e >>= 1;
            }
            complex_val(acc.0, acc.1)
        }
        BinOp::Eq => zip_bool(&x, &y, "==", |p, q| p == q)?,
        BinOp::Ne => zip_bool(&x, &y, "~=", |p, q| p != q)?,
        // ordering compares real parts, as in MATLAB
        BinOp::Lt => zip_bool(&x, &y, "<", |p, q| p.re < q.re)?,
        BinOp::Le => zip_bool(&x, &y, "<=", |p, q| p.re <= q.re)?,
        BinOp::Gt => zip_bool(&x, &y, ">", |p, q| p.re > q.re)?,
        BinOp::Ge => zip_bool(&x, &y, ">=", |p, q| p.re >= q.re)?,
        BinOp::And => zip_bool(&x, &y, "&", |p, q| (p.re != 0.0 || p.im != 0.0) && (q.re != 0.0 || q.im != 0.0))?,
        BinOp::Or => zip_bool(&x, &y, "|", |p, q| (p.re != 0.0 || p.im != 0.0) || (q.re != 0.0 || q.im != 0.0))?,
        BinOp::AndAnd | BinOp::OrOr => unreachable!(),
    })
}

/// True when a real `x .^ y` has a complex answer: a negative base to a fractional power.
pub fn real_pow_is_complex(x: &Matrix, y: &Matrix) -> bool {
    x.data.iter().any(|&b| b < 0.0) && y.data.iter().any(|&p| p.fract() != 0.0 && p.is_finite())
}

/// Element-wise function of a complex value.
fn map(z: &(Matrix, Matrix), f: impl Fn(C) -> C) -> Value {
    let mut re = z.0.clone();
    let mut im = z.0.clone();
    for k in 0..z.0.numel() {
        let w = f(C::new(z.0.data[k], z.1.data[k]));
        re.data[k] = w.re;
        im.data[k] = w.im;
    }
    complex_val(re, im)
}

fn real_map(z: &(Matrix, Matrix), f: impl Fn(C) -> f64) -> Matrix {
    z.0.same_shape(z.0.data.iter().zip(&z.1.data).map(|(&r, &i)| f(C::new(r, i))).collect())
}

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

/// Wrap the builtin `name` so a complex first argument is handled by `f`, and anything
/// else goes to the original real version unchanged.
/// A complex-aware extension of a builtin: Some(result) if it handled the call.
type Extension = fn(&mut Interpreter, &[Value], usize, &crate::interp::BuiltinFn) -> Option<Result<Vec<Value>>>;

fn extend(it: &mut Interpreter, name: &str, help: &'static str, f: Extension) {
    let Some(old) = it.builtin_fn(name) else { return };
    it.register(name, help, move |it, a, nargout| match f(it, &a, nargout, &old) {
        Some(r) => r,
        None => old(it, a, nargout),
    });
}

/// Apply a builtin that is linear in its first argument (sum, reshape, …) to the real
/// and imaginary parts separately.
fn partwise(it: &mut Interpreter, a: &[Value], nargout: usize, old: &crate::interp::BuiltinFn) -> Option<Result<Vec<Value>>> {
    let Some(Value::Complex(z)) = a.first() else { return None };
    let mut run = |m: &Matrix| -> Result<Matrix> {
        let mut args = a.to_vec();
        args[0] = Value::Num(m.clone());
        let r = old(it, args, nargout.max(1))?;
        r.into_iter().next().ok_or_else(|| Error::msg("no result"))?.to_matrix()
    };
    Some((|| {
        let re = run(&z.re)?;
        let im = run(&z.im)?;
        Ok(vec![complex_val(re, im)])
    })())
}

pub fn register(it: &mut Interpreter) {
    let unit = || Value::Complex(Rc::new(ComplexMatrix { re: Matrix::scalar(0.0), im: Matrix::scalar(1.0) }));
    it.register("i", "i — the imaginary unit (also j and 1i); write 3 + 4i for complex numbers", move |_, _, _| Ok(vec![unit()]));
    it.register("j", "j — the imaginary unit, the same as i", move |_, _, _| Ok(vec![unit()]));
    it.register("complex", "complex(a, b) — the complex number a + b·i (element-wise)", |_, a, _| {
        let re = arg(&a, 0)?.to_matrix()?;
        let im = match a.get(1) {
            Some(v) => v.to_matrix()?,
            None => re.map(|_| 0.0),
        };
        let im = if im.is_scalar() && !re.is_scalar() { re.map(|_| im.data[0]) } else { im };
        let re = if re.is_scalar() && !im.is_scalar() { im.map(|_| re.data[0]) } else { re };
        if re.dims() != im.dims() {
            return Err(Error::msg("the real and imaginary parts must have the same size"));
        }
        Ok(vec![complex_val(re, im)])
    });
    it.register("real", "real(z) — real part", |_, a, _| Ok(vec![Value::Num(parts(arg(&a, 0)?)?.0)]));
    it.register("imag", "imag(z) — imaginary part", |_, a, _| Ok(vec![Value::Num(parts(arg(&a, 0)?)?.1)]));
    it.register("conj", "conj(z) — complex conjugate", |_, a, _| {
        let (re, im) = parts(arg(&a, 0)?)?;
        Ok(vec![complex_val(re, im.map(|x| -x))])
    });
    it.register("angle", "angle(z) — phase angle in radians, between -π and π", |_, a, _| {
        Ok(vec![Value::Num(real_map(&parts(arg(&a, 0)?)?, C::arg))])
    });
    it.register("isreal", "isreal(x) — true unless x is complex", |_, a, _| Ok(vec![Value::boolean(!matches!(arg(&a, 0)?, Value::Complex(_)))]));
    it.register("iscomplex", "iscomplex(x) — true if x is complex", |_, a, _| Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Complex(_)))]));

    extend(it, "abs", "abs(x) — absolute value; for complex z, the magnitude |z|", |_, a, _, _| match a.first() {
        Some(Value::Complex(z)) => Some(Ok(vec![Value::Num(real_map(&(z.re.clone(), z.im.clone()), C::abs))])),
        _ => None,
    });
    extend(it, "exp", "exp(x) — exponential (complex z too: exp(1i*pi) = -1)", |_, a, _, _| match a.first() {
        Some(Value::Complex(z)) => Some(Ok(vec![map(&(z.re.clone(), z.im.clone()), C::exp)])),
        _ => None,
    });
    extend(it, "sqrt", "sqrt(x) — square root; negative numbers give complex results: sqrt(-4) = 2i", |_, a, _, _| off_domain(a, |x| x >= 0.0, C::sqrt));
    extend(it, "log", "log(x) — natural logarithm; negative numbers give complex results: log(-1) = πi", |_, a, _, _| off_domain(a, |x| x >= 0.0, C::ln));
    extend(it, "log10", "log10(x) — base-10 logarithm (complex for negative or complex x)", |_, a, _, _| off_domain(a, |x| x >= 0.0, C::log10));
    extend(it, "log2", "log2(x) — base-2 logarithm (complex for negative or complex x)", |_, a, _, _| off_domain(a, |x| x >= 0.0, C::log2));
    extend(it, "asin", "asin(x) — inverse sine; complex for |x| > 1 or complex x", |_, a, _, _| off_domain(a, |x| x.abs() <= 1.0, C::asin));
    extend(it, "acos", "acos(x) — inverse cosine; complex for |x| > 1 or complex x", |_, a, _, _| off_domain(a, |x| x.abs() <= 1.0, C::acos));
    type F = fn(C) -> C;
    let complex_only: [(&str, F); 7] = [("sin", C::sin), ("cos", C::cos), ("tan", C::tan), ("sinh", C::sinh), ("cosh", C::cosh), ("tanh", C::tanh), ("atan", C::atan)];
    for (name, f) in complex_only {
        if let Some(old) = it.builtin_fn(name) {
            let help = it.builtin_help(name).unwrap_or("");
            it.register(name, help, move |it, a, nargout| match a.first() {
                Some(v @ Value::Complex(_)) => Ok(vec![map(&parts(v)?, f)]),
                _ => old(it, a, nargout),
            });
        }
    }
    // inverse hyperbolic functions, real where they can be
    type InverseHyperbolic = (&'static str, &'static str, F, fn(f64) -> f64, fn(f64) -> bool);
    let inverse_hyperbolic: [InverseHyperbolic; 3] = [
        ("asinh", "asinh(x) — inverse hyperbolic sine (complex x too)", C::asinh, f64::asinh, |_| true),
        ("acosh", "acosh(x) — inverse hyperbolic cosine; complex for x < 1", C::acosh, f64::acosh, |x| x >= 1.0),
        ("atanh", "atanh(x) — inverse hyperbolic tangent; complex for |x| > 1", C::atanh, f64::atanh, |x| x.abs() <= 1.0),
    ];
    for (name, help, f, real, domain) in inverse_hyperbolic {
        it.register(name, help, move |_, a, _| {
            let v = arg(&a, 0)?;
            if let Value::Complex(_) = v {
                return Ok(vec![map(&parts(v)?, f)]);
            }
            let m = v.to_matrix()?;
            if m.data.iter().all(|&x| domain(x) || x.is_nan()) {
                Ok(vec![Value::Num(m.map(real))])
            } else {
                Ok(vec![map(&parts(v)?, f)])
            }
        });
    }
    extend(it, "sign", "sign(x) — −1, 0 or 1; for complex z, z/|z|", |_, a, _, _| match a.first() {
        Some(v @ Value::Complex(_)) => Some(parts(v).map(|z| vec![map(&z, C::sign)])),
        _ => None,
    });
    for (name, f) in [("isnan", (|z: C| z.re.is_nan() || z.im.is_nan()) as fn(C) -> bool), ("isinf", |z: C| z.re.is_infinite() || z.im.is_infinite()), ("isfinite", |z: C| z.re.is_finite() && z.im.is_finite())] {
        let help = it.builtin_help(name).unwrap_or(match name {
            "isinf" => "isinf(x) — true where x is Inf or -Inf",
            _ => "isfinite(x) — true where x is neither Inf nor NaN",
        });
        it.register(name, help, move |_, a, _| {
            let z = parts(arg(&a, 0)?)?;
            Ok(vec![Value::Bool(real_map(&z, |c| f(c) as u8 as f64))])
        });
    }
    extend(it, "det", "det(A) — determinant (complex A too)", |_, a, _, _| match a.first() {
        Some(v @ Value::Complex(_)) => Some(parts(v).and_then(|z| det(&z)).map(|d| vec![complex_val(Matrix::scalar(d.re), Matrix::scalar(d.im))])),
        _ => None,
    });
    extend(it, "inv", "inv(A) — matrix inverse, complex A too (prefer A\\b for solving systems)", |_, a, _, _| match a.first() {
        Some(v @ Value::Complex(_)) => Some((|| {
            let z = parts(v)?;
            let n = z.0.rows;
            if n != z.0.cols {
                return Err(Error::msg("inv needs a square matrix"));
            }
            let (re, im) = solve(&z, &(Matrix::eye(n, n), Matrix::zeros(n, n)))?;
            Ok(vec![complex_val(re, im)])
        })()),
        _ => None,
    });
    extend(it, "norm", "norm(v) — 2-norm of a vector (complex too) or a matrix", |_, a, _, _| match (a.first(), a.len()) {
        (Some(Value::Complex(z)), 1) if z.re.rows == 1 || z.re.cols == 1 => {
            Some(Ok(vec![Value::scalar(z.re.data.iter().zip(&z.im.data).map(|(r, i)| r * r + i * i).sum::<f64>().sqrt())]))
        }
        (Some(Value::Complex(_)), _) => Some(Err(Error::msg("norm of a complex matrix is not supported yet").hint("norm(abs(A)) gives a bound; vectors work"))),
        _ => None,
    });
    extend(it, "dot", "dot(a, b) — dot product of two vectors, sum(conj(a) .* b) for complex input", |_, a, _, _| {
        if !a.iter().any(|v| matches!(v, Value::Complex(_))) {
            return None;
        }
        Some((|| {
            let x = parts(arg(a, 0)?)?;
            let y = parts(arg(a, 1)?)?;
            if x.0.numel() != y.0.numel() {
                return Err(Error::msg("dot needs two vectors of the same length"));
            }
            let s = (0..x.0.numel()).fold(C::new(0.0, 0.0), |acc, k| acc.add(C::new(x.0.data[k], -x.1.data[k]).mul(C::new(y.0.data[k], y.1.data[k]))));
            Ok(vec![complex_val(Matrix::scalar(s.re), Matrix::scalar(s.im))])
        })())
    });
    extend(it, "polyval", "polyval(p, x) — evaluate a polynomial (highest power first; complex p or x too)", |_, a, _, _| {
        if !a.iter().take(2).any(|v| matches!(v, Value::Complex(_))) {
            return None;
        }
        Some((|| {
            let p = to_pairs(arg(a, 0)?)?;
            let x = parts(arg(a, 1)?)?;
            Ok(vec![map(&x, |z| p.iter().fold(C::new(0.0, 0.0), |acc, &(r, i)| acc.mul(z).add(C::new(r, i))))])
        })())
    });
    for (name, is_max) in [("max", true), ("min", false)] {
        if let (Some(old), Some(help)) = (it.builtin_fn(name), it.builtin_help(name)) {
            it.register(name, help, move |it, a, nargout| match (a.first(), a.len()) {
                (Some(Value::Complex(z)), 1) => {
                    // by magnitude, then angle (as MATLAB); per column for a matrix
                    let (rows, cols) = z.size();
                    let (n, groups) = if rows == 1 || cols == 1 { (rows * cols, 1) } else { (rows, cols) };
                    let (mut re, mut im, mut idx) = (vec![], vec![], vec![]);
                    for g in 0..groups {
                        let cs: Vec<C> = (0..n).map(|k| C::new(z.re.data[g * n + k], z.im.data[g * n + k])).collect();
                        let best = (0..n).reduce(|b, k| {
                            let o = cs[k].order(cs[b]);
                            if (is_max && o.is_gt()) || (!is_max && o.is_lt()) { k } else { b }
                        });
                        let Some(b) = best else { return Ok(vec![Value::Num(Matrix::empty())]) };
                        re.push(cs[b].re);
                        im.push(cs[b].im);
                        idx.push((b + 1) as f64);
                    }
                    let shape = |v: Vec<f64>| Matrix::row_vec(v);
                    let mut out = vec![complex_val(shape(re), shape(im))];
                    if nargout > 1 {
                        out.push(Value::Num(shape(idx)));
                    }
                    Ok(out)
                }
                (Some(Value::Complex(_)), _) => Err(Error::msg(format!("{name} of complex values takes one argument"))),
                _ => old(it, a, nargout),
            });
        }
    }
    extend(it, "sort", "sort(v) — ascending sort; sort(v, \"descend\"); [s, i] = sort(v); complex values by magnitude, then angle\n  String arrays and cell arrays of text sort by character codes, missing strings last (\"MissingPlacement\", \"first\" puts them first)", |_, a, nargout, _| {
        let Some(Value::Complex(z)) = a.first() else { return None };
        if z.re.rows != 1 && z.re.cols != 1 {
            return Some(Err(Error::msg("sort of a complex matrix is not supported yet; sort a vector")));
        }
        let descend = matches!(a.get(1), Some(Value::Str(s)) if s.eq_ignore_ascii_case("descend"));
        let cs: Vec<C> = (0..z.numel()).map(|k| C::new(z.re.data[k], z.im.data[k])).collect();
        let mut order: Vec<usize> = (0..cs.len()).collect();
        order.sort_by(|&x, &y| if descend { cs[y].order(cs[x]) } else { cs[x].order(cs[y]) });
        let pick = |f: fn(&C) -> f64| Matrix::new(z.re.rows, z.re.cols, order.iter().map(|&k| f(&cs[k])).collect());
        let mut out = vec![complex_val(pick(|c| c.re), pick(|c| c.im))];
        if nargout > 1 {
            out.push(Value::Num(Matrix::new(z.re.rows, z.re.cols, order.iter().map(|&k| (k + 1) as f64).collect())));
        }
        Some(Ok(out))
    });
    extend(it, "prod", "prod(v) — product of elements (per column for a matrix; complex too)", |_, a, _, _| {
        let Some(Value::Complex(z)) = a.first() else { return None };
        if a.len() > 1 {
            return Some(Err(Error::msg("prod of complex numbers along a chosen dimension is not supported yet").hint("transpose first: prod(z.')")));
        }
        let (rows, cols) = z.size();
        let (rows, cols, len) = if rows == 1 || cols == 1 { (1, 1, rows * cols) } else { (1, cols, rows) };
        let mut re = Matrix::zeros(rows, cols);
        let mut im = Matrix::zeros(rows, cols);
        for c in 0..cols {
            let mut acc = C::new(1.0, 0.0);
            for k in 0..len {
                acc = acc.mul(C::new(z.re.data[c * len + k], z.im.data[c * len + k]));
            }
            re.data[c] = acc.re;
            im.data[c] = acc.im;
        }
        Some(Ok(vec![complex_val(re, im)]))
    });
    extend(it, "num2str", "num2str(x) — number to string (complex too: \"3 + 4i\"); num2str(x, n) — n significant digits; num2str(x, \"%.2f\") — with a format", |_, a, _, _| match a.first() {
        Some(Value::Complex(z)) if z.numel() == 1 && a.len() == 1 => Some(Ok(vec![Value::Str(fmt_complex(z.re.data[0], z.im.data[0]))])),
        _ => None,
    });
    // functions that act on real and imaginary parts separately
    extend(it, "cat", "cat(dim, A, B, …) — join arrays along dimension dim (complex too)", |it, a, nargout, old| {
        if !a.iter().skip(1).any(|v| matches!(v, Value::Complex(_))) {
            return None;
        }
        // join the real parts and the imaginary parts separately
        let mut half = |imag: bool| -> Result<Matrix> {
            let mut args = vec![a[0].clone()];
            for v in &a[1..] {
                let (re, im) = parts(v)?;
                args.push(Value::Num(if imag { im } else { re }));
            }
            old(it, args, nargout.max(1))?.into_iter().next().ok_or_else(|| Error::msg("no result"))?.to_matrix()
        };
        Some((|| Ok(vec![complex_val(half(false)?, half(true)?)]))())
    });
    for &name in PARTWISE {
        if let Some(help) = it.builtin_help(name) {
            extend(it, name, help, partwise);
        }
    }
}
