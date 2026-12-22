//! Integer classes (`int8` … `uint64`) and `single`.
//!
//! A [`TypedArray`] keeps its numbers in a [`Matrix`] of f64 that already hold valid
//! values of the class: whole numbers within the class range for integers, values
//! rounded to f32 for `single`. So shapes, indexing and N-D work come from `Matrix`.
//! int64 and uint64 values beyond 2^53 (`flintmax`), which a double cannot hold, also
//! keep their exact values in [`TypedArray::exact`] (see [`Pool`] for how indexing,
//! assignment and concatenation carry them).
//!
//! Arithmetic follows MATLAB: an integer combined with a double (or single, logical,
//! character) gives the integer class, computed in double, rounded half away from zero
//! and saturated (NaN becomes 0); two different integer classes do not mix; single with
//! double gives single.

use crate::ast::{BinOp, UnOp};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumClass {
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Single,
}

pub const INT_CLASSES: [NumClass; 8] =
    [NumClass::Int8, NumClass::Int16, NumClass::Int32, NumClass::Int64, NumClass::UInt8, NumClass::UInt16, NumClass::UInt32, NumClass::UInt64];

impl NumClass {
    pub fn name(self) -> &'static str {
        match self {
            NumClass::Int8 => "int8",
            NumClass::Int16 => "int16",
            NumClass::Int32 => "int32",
            NumClass::Int64 => "int64",
            NumClass::UInt8 => "uint8",
            NumClass::UInt16 => "uint16",
            NumClass::UInt32 => "uint32",
            NumClass::UInt64 => "uint64",
            NumClass::Single => "single",
        }
    }
    pub fn parse(s: &str) -> Option<NumClass> {
        INT_CLASSES.into_iter().chain([NumClass::Single]).find(|c| c.name() == s)
    }
    pub fn is_int(self) -> bool {
        self != NumClass::Single
    }
    pub fn is_signed(self) -> bool {
        matches!(self, NumClass::Int8 | NumClass::Int16 | NumClass::Int32 | NumClass::Int64)
    }
    pub fn bits(self) -> u32 {
        match self {
            NumClass::Int8 | NumClass::UInt8 => 8,
            NumClass::Int16 | NumClass::UInt16 => 16,
            NumClass::Int32 | NumClass::UInt32 | NumClass::Single => 32,
            NumClass::Int64 | NumClass::UInt64 => 64,
        }
    }
    /// Smallest and largest value of an integer class.
    pub fn range(self) -> (f64, f64) {
        let b = self.bits() as i32;
        if self.is_signed() {
            (-(2f64.powi(b - 1)), 2f64.powi(b - 1) - 1.0)
        } else if self == NumClass::Single {
            (-(f32::MAX as f64), f32::MAX as f64)
        } else {
            (0.0, 2f64.powi(b) - 1.0)
        }
    }
    /// A double as a value of this class.
    pub fn convert(self, x: f64) -> f64 {
        if self == NumClass::Single {
            return x as f32 as f64;
        }
        if x.is_nan() {
            return 0.0;
        }
        let (lo, hi) = self.range();
        x.round().clamp(lo, hi)
    }
    /// int64 or uint64: values a double cannot hold exactly.
    pub fn is_wide(self) -> bool {
        matches!(self, NumClass::Int64 | NumClass::UInt64)
    }
    /// Smallest and largest value of an integer class, exactly.
    pub fn int_range(self) -> (i128, i128) {
        let b = self.bits();
        if self.is_signed() {
            (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1)
        } else {
            (0, (1i128 << b) - 1)
        }
    }
    /// A double as an exact value of this integer class: rounded half away from zero,
    /// saturated, NaN becomes 0.
    pub fn convert_exact(self, x: f64) -> i128 {
        let (lo, hi) = self.int_range();
        (x.round() as i128).clamp(lo, hi)
    }
    /// How a value of this class prints.
    pub fn format(self, x: f64) -> String {
        match self {
            NumClass::Single => crate::value::fmt_num(x),
            c if c.is_signed() => (x as i64).to_string(),
            _ => (x as u64).to_string(),
        }
    }
}

/// An integer or single array.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedArray {
    pub class: NumClass,
    /// The values as doubles: exact, except int64/uint64 values beyond 2^53, which are
    /// the nearest double.
    pub m: Matrix,
    /// For int64/uint64 with a value beyond 2^53: every value exactly, in the order of
    /// `m.data`. None when `m` is exact.
    pub exact: Option<Rc<Vec<i128>>>,
}

/// 2^53: whole numbers up to this size are exact in a double.
const FLINT: i128 = 1 << 53;

impl TypedArray {
    /// Convert doubles to the class.
    pub fn from_doubles(class: NumClass, m: &Matrix) -> TypedArray {
        if class.is_wide() {
            return TypedArray::from_exact(class, &m.dims(), m.data.iter().map(|&x| class.convert_exact(x)).collect());
        }
        TypedArray { class, m: m.map(|x| class.convert(x)), exact: None }
    }
    /// An integer array from exact values, saturated to the class.
    pub fn from_exact(class: NumClass, dims: &[usize], vals: Vec<i128>) -> TypedArray {
        let (lo, hi) = class.int_range();
        let vals: Vec<i128> = vals.into_iter().map(|v| v.clamp(lo, hi)).collect();
        let m = Matrix::nd(dims, vals.iter().map(|&v| v as f64).collect());
        let exact = vals.iter().any(|v| v.abs() > FLINT).then(|| Rc::new(vals));
        TypedArray { class, m, exact }
    }
    /// Element `k` exactly (an integer class).
    pub fn exact_at(&self, k: usize) -> i128 {
        match &self.exact {
            Some(e) => e[k],
            None => self.m.data[k] as i128,
        }
    }
    /// Element `k` as it prints.
    pub fn format_at(&self, k: usize) -> String {
        match &self.exact {
            Some(e) => e[k].to_string(),
            None => self.class.format(self.m.data[k]),
        }
    }
}

/// The values of a numeric value as exact integers, with its shape: None if one is not
/// a whole number (or NaN), or the value is not numeric.
fn ints(v: &Value) -> Option<(Vec<usize>, Vec<i128>)> {
    match v {
        Value::Typed(t) if t.class.is_int() => Some((t.m.dims(), (0..t.m.data.len()).map(|k| t.exact_at(k)).collect())),
        Value::Typed(_) | Value::Num(_) | Value::Bool(_) | Value::Char(_) => {
            let m = v.as_matrix().ok()?;
            // ±Inf stands in as ±2^100, beyond every class, so the arithmetic saturates
            let big = 1i128 << 100;
            m.data.iter().all(|x| x.fract() == 0.0 || x.is_infinite()).then(|| (m.dims(), m.data.iter().map(|&x| (x as i128).clamp(-big, big)).collect()))
        }
        _ => None,
    }
}

/// Does `v` hold int64/uint64 values that a double cannot?
fn has_exact(v: &Value) -> bool {
    matches!(v, Value::Typed(t) if t.exact.is_some())
}

/// `f(a, b)` element by element on exact integers of a 64-bit class, `a` and `b` of the
/// same shape or one a scalar. None (use doubles) if a value is not whole, the shapes
/// differ otherwise, or `f` gives None.
fn exact_zip(class: NumClass, a: &Value, b: &Value, f: impl Fn(i128, i128) -> Option<i128>) -> Option<Value> {
    let ((da, xa), (db, xb)) = (ints(a)?, ints(b)?);
    let dims = match (xa.len(), xb.len()) {
        (1, _) => db,
        (_, 1) => da.clone(),
        _ if da == db => da,
        _ => return None,
    };
    let n = xa.len().max(xb.len());
    let at = |x: &[i128], k: usize| if x.len() == 1 { x[0] } else { x[k] };
    let vals = (0..n).map(|k| f(at(&xa, k), at(&xb, k))).collect::<Option<Vec<_>>>()?;
    Some(Value::Typed(Rc::new(TypedArray::from_exact(class, &dims, vals))))
}

/// `p / q` rounded half away from zero; integer division by zero gives the class limits
/// (0 for 0/0), as MATLAB does.
fn div_round(p: i128, q: i128) -> i128 {
    if q == 0 {
        return match p.signum() {
            1 => i128::MAX,
            -1 => i128::MIN,
            _ => 0,
        };
    }
    let (d, r) = (p / q, p % q);
    if r.abs() >= q.abs() - r.abs() { d + p.signum() * q.signum() } else { d }
}

/// `p ^ e` for a whole exponent e ≥ 0, saturating; None for e < 0.
fn pow_sat(p: i128, e: i128) -> Option<i128> {
    Some(match (p, e) {
        (_, e) if e < 0 => return None,
        (_, 0) => 1,
        (0 | 1, _) => p,
        (-1, e) => if e % 2 == 0 { 1 } else { -1 },
        // |p| ≥ 2: 130 factors are far past any class limit
        _ => (0..e.min(130)).fold(1i128, |r, _| r.saturating_mul(p)),
    })
}

/// `p / q` rounded toward −∞ (`floor`) or +∞ (`ceil`); by zero as [`div_round`].
fn div_dir(p: i128, q: i128, up: bool) -> i128 {
    if q == 0 {
        return div_round(p, q);
    }
    let d = p / q;
    let inexact = p % q != 0;
    let positive = (p < 0) == (q < 0);
    match (up, inexact, positive) {
        (false, true, false) => d - 1,
        (true, true, true) => d + 1,
        _ => d,
    }
}

/// Structural work (indexing, assignment, concatenation, reshaping) on values of which
/// some are int64/uint64 beyond 2^53: each value is replaced by the positions of its
/// elements in a pool (1, 2, …), the ordinary double code moves the positions about, and
/// [`Pool::finish`] reads the exact values back (position 0, a new element, is 0).
pub(crate) struct Pool {
    class: NumClass,
    vals: Vec<i128>,
}

impl Pool {
    pub(crate) fn new(class: NumClass) -> Pool {
        Pool { class, vals: Vec::new() }
    }
    /// The positions standing for `v`, or None if `v` is not numeric.
    pub(crate) fn add(&mut self, v: &Value) -> Option<Value> {
        let (dims, vals) = match v {
            Value::Typed(t) if t.class.is_int() => (t.m.dims(), (0..t.m.data.len()).map(|k| t.exact_at(k)).collect()),
            Value::Typed(_) | Value::Num(_) | Value::Bool(_) | Value::Char(_) => {
                let m = v.as_matrix().ok()?;
                (m.dims(), m.data.iter().map(|&x| self.class.convert_exact(x)).collect::<Vec<_>>())
            }
            _ => return None,
        };
        let start = self.vals.len();
        self.vals.extend(vals);
        Some(Value::Num(Matrix::nd(&dims, (start + 1..=self.vals.len()).map(|p| p as f64).collect())))
    }
    /// The exact values at the positions `pos`.
    pub(crate) fn finish(&self, pos: &Matrix) -> Value {
        let vals = pos.data.iter().map(|&p| if p >= 1.0 { self.vals[p as usize - 1] } else { 0 }).collect();
        Value::Typed(Rc::new(TypedArray::from_exact(self.class, &pos.dims(), vals)))
    }
}

/// `f` applied to the numbers of `t` as a matrix, keeping the class: for indexing,
/// transposing and reshaping. Exact int64/uint64 values move with their elements.
pub fn restructure(t: &TypedArray, f: impl FnOnce(Matrix) -> Result<Matrix>) -> Result<Value> {
    if t.exact.is_none() {
        return Ok(rewrap(t, f(t.m.clone())?));
    }
    let mut pool = Pool::new(t.class);
    let pos = pool.add(&Value::Typed(Rc::new(t.clone()))).expect("numeric").to_matrix()?;
    Ok(pool.finish(&f(pos)?))
}

/// The class of a structural result that must keep exact values: the 64-bit class when
/// one of `vals` holds values beyond 2^53.
pub(crate) fn exact_class(vals: &[&Value]) -> Option<NumClass> {
    if !vals.iter().any(|v| has_exact(v)) {
        return None;
    }
    concat_class(vals).filter(|c| c.is_wide())
}

/// A value of `class` from doubles (rounded, saturated).
pub fn typed(class: NumClass, m: &Matrix) -> Value {
    Value::Typed(Rc::new(TypedArray::from_doubles(class, m)))
}

/// A uint8 array, e.g. an image (h×w or h×w×3).
pub fn uint8_val(m: &Matrix) -> Value {
    typed(NumClass::UInt8, m)
}

/// The class of a value, for class names given as text: a [`NumClass`], or None for
/// "double". Other names are an error.
pub fn class_by_name(name: &str) -> Result<Option<NumClass>> {
    match name {
        "double" => Ok(None),
        n => NumClass::parse(n).map(Some).ok_or_else(|| {
            Error::msg(format!("unknown numeric class \"{n}\"")).hint("use \"double\", \"single\", \"int8\" … \"int64\" or \"uint8\" … \"uint64\"")
        }),
    }
}

/// Make `m` a value of `class` (None: double).
pub fn as_class(class: Option<NumClass>, m: &Matrix) -> Value {
    match class {
        None => Value::Num(m.clone()),
        Some(c) => typed(c, m),
    }
}

pub fn class_of(v: &Value) -> Option<NumClass> {
    match v {
        Value::Typed(t) => Some(t.class),
        _ => None,
    }
}

fn as_double(v: &Value) -> Value {
    match v {
        Value::Typed(t) => Value::Num(t.m.clone()),
        v => v.clone(),
    }
}

/// The class two operands combine to, or an error for two different integer classes.
fn result_class(a: &Value, b: &Value, op: &str) -> Result<Option<NumClass>> {
    match (class_of(a), class_of(b)) {
        (Some(x), Some(y)) if x.is_int() && y.is_int() && x != y => Err(Error::msg(format!(
            "Integers can only be combined with integers of the same class, or doubles ({} {op} {})",
            x.name(),
            y.name()
        ))
        .hint(format!("convert one side first, e.g. {}(b)", x.name()))),
        (Some(x), Some(y)) => Ok(Some(if x.is_int() { x } else { y })),
        (Some(x), None) | (None, Some(x)) => Ok(Some(x)),
        (None, None) => Ok(None),
    }
}

/// The leftmost integer class among values, else single if any is single.
pub fn concat_class(vals: &[&Value]) -> Option<NumClass> {
    let classes: Vec<NumClass> = vals.iter().filter_map(|v| class_of(v)).collect();
    classes.iter().copied().find(|c| c.is_int()).or(classes.first().copied())
}

fn op_name(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::MatMul => "*",
        BinOp::ElMul => ".*",
        BinOp::MatDiv => "/",
        BinOp::ElDiv => "./",
        BinOp::MatLDiv => "\\",
        BinOp::ElLDiv => ".\\",
        BinOp::MatPow => "^",
        BinOp::ElPow => ".^",
        _ => "?",
    }
}

/// `a op b` when either side is an integer or single array.
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    if !matches!(a, Value::Typed(_)) && !matches!(b, Value::Typed(_)) {
        return None;
    }
    Some(binary_typed(op, a, b))
}

fn binary_typed(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    for v in [a, b] {
        if !matches!(v, Value::Num(_) | Value::Bool(_) | Value::Char(_) | Value::Typed(_) | Value::Complex(_)) {
            return Err(Error::msg(format!("Cannot combine a {} with a {}", a.type_name(), b.type_name())));
        }
    }
    // comparisons and logical operators work across integer classes: int8(5) > int16(3)
    if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or) {
        if (has_exact(a) || has_exact(b)) && matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            let cmp = move |p: i128, q: i128| match op {
                BinOp::Eq => p == q,
                BinOp::Ne => p != q,
                BinOp::Lt => p < q,
                BinOp::Le => p <= q,
                BinOp::Gt => p > q,
                _ => p >= q,
            };
            // compare in the uint64 range, which holds every int64 and uint64 value
            if let Some(Value::Typed(t)) = exact_zip(NumClass::UInt64, a, b, |p, q| Some(cmp(p, q) as i128)) {
                return Ok(Value::Bool(t.m.clone()));
            }
        }
        return crate::interp::binary(op, &as_double(a), &as_double(b));
    }
    let class = result_class(a, b, op_name(op))?.expect("a typed side");
    let (x, y) = (as_double(a), as_double(b));
    let scalar = |v: &Value| v.size() == (1, 1);
    let mut op = op;
    if class.is_int() {
        if matches!(a, Value::Complex(_)) || matches!(b, Value::Complex(_)) {
            return Err(Error::msg("Complex integers are not supported").hint("convert with double(x) first"));
        }
        // matrix operations need a scalar side, then they are element-wise
        op = match op {
            BinOp::MatMul if scalar(a) || scalar(b) => BinOp::ElMul,
            BinOp::MatDiv if scalar(b) => BinOp::ElDiv,
            BinOp::MatLDiv if scalar(a) => BinOp::ElLDiv,
            BinOp::MatPow if scalar(a) && scalar(b) => BinOp::ElPow,
            BinOp::MatMul | BinOp::MatDiv | BinOp::MatLDiv | BinOp::MatPow => {
                return Err(Error::msg(format!("`{}` with integers needs a scalar operand", op_name(op)))
                    .hint("use the element-wise form (.* ./ .^), or convert with double(x)"))
            }
            o => o,
        };
    }
    // int64 and uint64 are computed exactly when both sides are whole numbers
    if class.is_wide() {
        let exact = match op {
            BinOp::Add => exact_zip(class, a, b, |p, q| Some(p.saturating_add(q))),
            BinOp::Sub => exact_zip(class, a, b, |p, q| Some(p.saturating_sub(q))),
            BinOp::ElMul => exact_zip(class, a, b, |p, q| Some(p.saturating_mul(q))),
            BinOp::ElDiv => exact_zip(class, a, b, |p, q| Some(div_round(p, q))),
            BinOp::ElLDiv => exact_zip(class, a, b, |p, q| Some(div_round(q, p))),
            BinOp::ElPow => exact_zip(class, a, b, pow_sat),
            _ => None,
        };
        if let Some(v) = exact {
            return Ok(v);
        }
    }
    Ok(match crate::interp::binary(op, &x, &y)? {
        Value::Num(m) => typed(class, &m),
        Value::Complex(z) if class.is_int() => {
            let _ = z;
            return Err(Error::msg("The result is complex, which integers cannot hold").hint("convert with double(x) first"));
        }
        v => v, // logical results, complex singles (kept as complex doubles)
    })
}

/// `-x` and `~x` for an integer or single array.
pub fn unary(op: UnOp, t: &TypedArray) -> Value {
    match op {
        UnOp::Neg if t.exact.is_some() => Value::Typed(Rc::new(TypedArray::from_exact(t.class, &t.m.dims(), (0..t.m.data.len()).map(|k| -t.exact_at(k)).collect()))),
        UnOp::Neg => typed(t.class, &t.m.map(|x| -x)),
        UnOp::Not => Value::Bool(t.m.map(|x| (x == 0.0) as u8 as f64)),
        UnOp::Plus => Value::Typed(Rc::new(t.clone())),
    }
}

/// The same class with new numbers that are already valid for it (indexing, reshaping).
pub fn rewrap(t: &TypedArray, m: Matrix) -> Value {
    Value::Typed(Rc::new(TypedArray { class: t.class, m, exact: None }))
}

/// Concatenation `[a, b; …]` with an integer or single among the values.
pub(crate) fn concat(evaluated: &[Vec<Value>], numeric: impl Fn(Vec<Vec<Value>>) -> Result<Value>) -> Option<Result<Value>> {
    let all: Vec<&Value> = evaluated.iter().flatten().collect();
    if let Some(class) = exact_class(&all) {
        let mut pool = Pool::new(class);
        let pos: Option<Vec<Vec<Value>>> = evaluated.iter().map(|r| r.iter().map(|v| pool.add(v)).collect()).collect();
        if let Some(pos) = pos {
            return Some(numeric(pos).and_then(|v| Ok(pool.finish(&v.to_matrix()?))));
        }
    }
    let class = concat_class(&all)?;
    let plain: Vec<Vec<Value>> = evaluated.iter().map(|r| r.iter().map(as_double).collect()).collect();
    Some(numeric(plain).and_then(|v| Ok(typed(class, &v.to_matrix()?))))
}

/// `cur(args) = rhs` with an integer or single side: the variable keeps its class (a new
/// one takes the class of the right side).
pub(crate) fn assign_class(cur: &Option<Value>, rhs: &Value) -> Option<NumClass> {
    match cur {
        Some(Value::Typed(t)) => Some(t.class),
        None => class_of(rhs),
        Some(Value::Num(m)) if m.is_empty() => class_of(rhs),
        Some(_) => None,
    }
}

pub(crate) fn plain(v: Option<Value>) -> Option<Value> {
    v.map(|v| as_double(&v))
}

/// How an integer or single array prints.
pub fn display(t: &TypedArray, name: &str) -> String {
    let m = &t.m;
    if m.is_empty() {
        return format!("{name} = []({})\n", m.dims().iter().map(usize::to_string).collect::<Vec<_>>().join("×"));
    }
    if m.is_scalar() {
        return format!("{name} = {}\n", t.format_at(0));
    }
    if m.is_nd() {
        return crate::nd::display_pages(m, name, |x| t.class.format(x));
    }
    format!("{name} =\n\n{}\n", grid(t))
}

/// The rows of a 2-D integer or single array (no name).
pub fn grid(t: &TypedArray) -> String {
    let m = &t.m;
    let cells: Vec<String> = (0..m.data.len()).map(|k| t.format_at(k)).collect();
    let width = cells.iter().map(|s| s.len()).max().unwrap_or(1);
    let gap = if t.class.is_int() { "  " } else { "   " };
    let mut out = String::new();
    for r in 0..m.rows {
        for c in 0..m.cols {
            out.push_str(gap);
            out.push_str(&format!("{:>width$}", cells[c * m.rows + r]));
        }
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------- builtins

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn text_arg<'a>(a: &'a [Value], i: usize, what: &str) -> Result<&'a str> {
    arg(a, i)?.text().ok_or_else(|| Error::msg(format!("{what} must be given as text, e.g. \"int8\"")))
}

/// The class named by `cls` or by `"like", p`, from argument `i` on.
fn class_arg(a: &[Value], i: usize) -> Result<Option<NumClass>> {
    match a.get(i).and_then(Value::text) {
        Some("like") => Ok(class_of(arg(a, i + 1)?)),
        Some(n) => class_by_name(n),
        None => Err(Error::msg("give the class as text, e.g. \"int8\", or \"like\", x")),
    }
}

/// Bits of an integer value as an unsigned pattern of the class width (two's complement
/// for signed classes); doubles must be whole numbers from 0 to flintmax.
fn to_bits(x: f64, class: Option<NumClass>) -> Result<u64> {
    match class {
        Some(c) if c.is_int() => {
            let mask = if c.bits() == 64 { u64::MAX } else { (1u64 << c.bits()) - 1 };
            Ok(if c.is_signed() { (x as i64 as u64) & mask } else { x as u64 })
        }
        Some(_) | None => {
            if x < 0.0 || x.fract() != 0.0 || x > 9007199254740992.0 {
                return Err(Error::msg("bit operations on doubles need whole numbers from 0 to flintmax (2^53)").hint("or convert to an integer class, e.g. uint32(x)"));
            }
            Ok(x as u64)
        }
    }
}

fn from_bits(b: u64, class: Option<NumClass>) -> f64 {
    match class {
        Some(c) if c.is_int() && c.is_signed() => {
            let shift = 64 - c.bits();
            (((b << shift) as i64) >> shift) as f64
        }
        _ => b as f64,
    }
}

fn bit_class(a: &Value, b: &Value, name: &str) -> Result<Option<NumClass>> {
    let c = result_class(a, b, name)?;
    if c == Some(NumClass::Single) {
        return Err(Error::msg(format!("{name} needs integer or double arguments, got a single")));
    }
    Ok(c)
}

pub fn register(it: &mut Interpreter) {
    for class in INT_CLASSES.into_iter().chain([NumClass::Single]) {
        let help: &'static str = match class {
            NumClass::Int8 => "int8(x) — convert to 8-bit signed integers (−128…127), rounding and saturating",
            NumClass::Int16 => "int16(x) — convert to 16-bit signed integers (−32768…32767), rounding and saturating",
            NumClass::Int32 => "int32(x) — convert to 32-bit signed integers, rounding and saturating",
            NumClass::Int64 => "int64(x) — convert to 64-bit signed integers, rounding and saturating (exact over the whole range)",
            NumClass::UInt8 => "uint8(x) — convert to 8-bit unsigned integers (0…255), rounding and saturating",
            NumClass::UInt16 => "uint16(x) — convert to 16-bit unsigned integers (0…65535), rounding and saturating",
            NumClass::UInt32 => "uint32(x) — convert to 32-bit unsigned integers, rounding and saturating",
            NumClass::UInt64 => "uint64(x) — convert to 64-bit unsigned integers, rounding and saturating (exact over the whole range)",
            NumClass::Single => "single(x) — convert to single precision (32-bit floating point)",
        };
        it.register(class.name(), help, move |_, a, _| {
            let v = arg(&a, 0)?;
            if let Value::Complex(_) = v {
                return Err(Error::msg(format!("{}: complex numbers are not supported", class.name())).hint("take real(z) or abs(z) first"));
            }
            Ok(vec![convert(class, v)?])
        });
    }
    for (name, max) in [("intmax", true), ("intmin", false)] {
        let help = if max {
            "intmax(cls) — largest value of an integer class, e.g. intmax(\"uint8\") is 255 (default \"int32\"); intmax(\"like\", x)"
        } else {
            "intmin(cls) — smallest value of an integer class, e.g. intmin(\"int8\") is −128 (default \"int32\"); intmin(\"like\", x)"
        };
        it.register(name, help, move |_, a, _| {
            let class = if a.is_empty() { Some(NumClass::Int32) } else { class_arg(&a, 0)? };
            match class {
                Some(c) if c.is_int() => {
                    let (lo, hi) = c.int_range();
                    Ok(vec![Value::Typed(Rc::new(TypedArray::from_exact(c, &[1, 1], vec![if max { hi } else { lo }])))])
                }
                _ => Err(Error::msg(format!("{name} needs an integer class, e.g. {name}(\"int16\")")).hint("for floating point use realmax / realmin, or flintmax")),
            }
        });
    }
    it.register("flintmax", "flintmax — largest consecutive whole number in double (2^53); flintmax(\"single\") — in single (2^24)", |_, a, _| {
        Ok(vec![match a.first().and_then(Value::text) {
            None | Some("double") => Value::scalar(9007199254740992.0),
            Some("single") => typed(NumClass::Single, &Matrix::scalar(16777216.0)),
            Some(s) => return Err(Error::msg(format!("flintmax: unknown class \"{s}\"")).hint("use \"double\" or \"single\"")),
        }])
    });
    for (name, is_max) in [("realmax", true), ("realmin", false)] {
        let help = if is_max { "realmax — largest finite double; realmax(\"single\")" } else { "realmin — smallest positive normal double; realmin(\"single\")" };
        it.register(name, help, move |_, a, _| {
            Ok(vec![match (a.first().and_then(Value::text), is_max) {
                (None | Some("double"), true) => Value::scalar(f64::MAX),
                (None | Some("double"), false) => Value::scalar(f64::MIN_POSITIVE),
                (Some("single"), true) => typed(NumClass::Single, &Matrix::scalar(f32::MAX as f64)),
                (Some("single"), false) => typed(NumClass::Single, &Matrix::scalar(f32::MIN_POSITIVE as f64)),
                (Some(s), _) => return Err(Error::msg(format!("{name}: unknown class \"{s}\"")).hint("use \"double\" or \"single\"")),
            }])
        });
    }
    it.register("cast", "cast(x, cls) — convert x to the class cls (\"int8\", \"single\", \"double\", \"logical\", \"char\", …); cast(x, \"like\", p) — to the class of p", |_, a, _| {
        let v = arg(&a, 0)?;
        let target = match text_arg(&a, 1, "the class")? {
            "like" => arg(&a, 2)?.type_name().to_string(),
            s => s.to_string(),
        };
        let m = v.to_matrix()?;
        Ok(vec![match target.as_str() {
            "logical" => {
                if m.data.iter().any(|x| x.is_nan()) {
                    return Err(Error::msg("NaN cannot be converted to logical"));
                }
                Value::Bool(m.map(|x| (x != 0.0) as u8 as f64))
            }
            "char" => Value::Char(m.data.iter().map(|&x| char::from_u32(x as u32).unwrap_or('\u{FFFD}')).collect()),
            cls => match class_by_name(cls)? {
                Some(c) => convert(c, v)?,
                None => Value::Num(m),
            },
        }])
    });
    it.register("idivide", "idivide(a, b) — integer division rounding toward zero; idivide(a, b, opt) with opt \"fix\", \"round\", \"floor\" or \"ceil\"", |_, a, _| {
        let (x, y) = (arg(&a, 0)?, arg(&a, 1)?);
        let class = match result_class(x, y, "idivide")? {
            Some(c) if c.is_int() => c,
            _ => return Err(Error::msg("idivide needs at least one integer argument").hint("e.g. idivide(int32(7), int32(2))")),
        };
        let opt = if a.len() > 2 { text_arg(&a, 2, "the rounding option")? } else { "fix" };
        let round: fn(f64) -> f64 = match opt {
            "fix" => f64::trunc,
            "round" => f64::round,
            "floor" => f64::floor,
            "ceil" => f64::ceil,
            o => return Err(Error::msg(format!("idivide: unknown option \"{o}\"")).hint("use \"fix\", \"round\", \"floor\" or \"ceil\"")),
        };
        if class.is_wide() {
            let exact = match opt {
                "fix" => exact_zip(class, x, y, |p, q| Some(if q == 0 { div_round(p, q) } else { p / q })),
                "round" => exact_zip(class, x, y, |p, q| Some(div_round(p, q))),
                "floor" => exact_zip(class, x, y, |p, q| Some(div_dir(p, q, false))),
                _ => exact_zip(class, x, y, |p, q| Some(div_dir(p, q, true))),
            };
            if let Some(v) = exact {
                return Ok(vec![v]);
            }
        }
        let q = x.to_matrix()?.zip(&y.to_matrix()?, "idivide", |p, q| round(p / q))?;
        Ok(vec![typed(class, &q)])
    });
    type BitOp = fn(u64, u64) -> u64;
    let ops: [(&str, &'static str, BitOp); 3] = [
        ("bitand", "bitand(a, b) — bitwise AND of integers (or whole doubles from 0 to 2^53)", |p, q| p & q),
        ("bitor", "bitor(a, b) — bitwise OR of integers (or whole doubles from 0 to 2^53)", |p, q| p | q),
        ("bitxor", "bitxor(a, b) — bitwise exclusive OR of integers (or whole doubles from 0 to 2^53)", |p, q| p ^ q),
    ];
    for (name, help, f) in ops {
        it.register(name, help, move |_, a, _| {
            let (x, y) = (arg(&a, 0)?, arg(&a, 1)?);
            let class = bit_class(x, y, name)?;
            if let Some(c) = class.filter(|c| c.is_wide()) {
                // two's complement bits of the 64-bit pattern
                let bits = |v: i128| v as u64;
                let back = move |b: u64| if c.is_signed() { b as i64 as i128 } else { b as i128 };
                if let Some(v) = exact_zip(c, x, y, |p, q| Some(back(f(bits(p), bits(q))))) {
                    return Ok(vec![v]);
                }
            }
            let err = std::cell::RefCell::new(None);
            let m = x.to_matrix()?.zip(&y.to_matrix()?, name, |p, q| match (to_bits(p, class), to_bits(q, class)) {
                (Ok(p), Ok(q)) => from_bits(f(p, q), class),
                (Err(e), _) | (_, Err(e)) => {
                    err.borrow_mut().get_or_insert(e);
                    0.0
                }
            })?;
            if let Some(e) = err.into_inner() {
                return Err(e);
            }
            Ok(vec![as_class(class, &m)])
        });
    }
    it.register("bitshift", "bitshift(a, k) — shift the bits of a left by k (right for k < 0); bits shifted out of the class are lost", |_, a, _| {
        let x = arg(&a, 0)?;
        let class = match class_of(x) {
            Some(NumClass::Single) => return Err(Error::msg("bitshift needs integer or double arguments, got a single")),
            c => c,
        };
        let (bits, signed) = match class {
            Some(c) => (c.bits(), c.is_signed()),
            None => (53, false),
        };
        if let Some(c) = class.filter(|c| c.is_wide()) {
            let shift = move |p: i128, k: i128| {
                let b = p as u64;
                let width = if signed { 63 } else { 64 };
                let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
                let shifted = if !(-64..64).contains(&k) { 0 } else if k >= 0 { b << k } else { b >> (-k) };
                let sign = if signed { b & (1u64 << 63) } else { 0 };
                let r = (shifted & mask) | sign;
                Some(if signed { r as i64 as i128 } else { r as i128 })
            };
            if let Some(v) = exact_zip(c, x, arg(&a, 1)?, shift) {
                return Ok(vec![v]);
            }
        }
        let err = std::cell::RefCell::new(None);
        let m = x.to_matrix()?.zip(&arg(&a, 1)?.to_matrix()?, "bitshift", |p, k| {
            let b = match to_bits(p, class) {
                Ok(b) => b,
                Err(e) => {
                    err.borrow_mut().get_or_insert(e);
                    return 0.0;
                }
            };
            let width = if signed { bits - 1 } else { bits };
            let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
            let k = k as i64;
            let shifted = if k >= 64 || k <= -64 { 0 } else if k >= 0 { b << k } else { b >> (-k) };
            // the sign bit of a signed class stays as it was
            let sign = if signed { b & (1u64 << (bits - 1)) } else { 0 };
            from_bits((shifted & mask) | sign, class)
        })?;
        if let Some(e) = err.into_inner() {
            return Err(e);
        }
        Ok(vec![as_class(class, &m)])
    });

    wrap_class_preserving(it);
}

/// Builtins whose result keeps the class of an integer or single argument.
pub(crate) const KEEP_CLASS: &[&str] = &[
    "abs", "sign", "round", "floor", "ceil", "fix", "mod", "rem", "sum", "prod", "cumsum", "cumprod", "max", "min", "sort", "reshape", "repmat",
    "permute", "ipermute", "squeeze", "cat", "horzcat", "vertcat", "transpose", "diag", "flip", "fliplr", "flipud", "circshift", "unique", "diff", "rot90",
];

/// Builtins whose result is single for a single argument (integers give double).
pub(crate) const KEEP_SINGLE: &[&str] = &[
    "sqrt", "exp", "log", "log10", "log2", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "atan2", "hypot", "mean", "median",
    "std", "var", "deg2rad", "rad2deg",
];

/// Unwrap integer and single arguments for the original builtin, and give its first
/// numeric output the class back.
fn wrap_class_preserving(it: &mut Interpreter) {
    for (names, single_only) in [(KEEP_CLASS, false), (KEEP_SINGLE, true)] {
        for &name in names {
            let Some(orig) = it.builtin_fn(name) else { continue };
            let help = it.builtin_help(name).unwrap_or("");
            it.register(name, help, move |it, a, nargout| {
                if !a.iter().any(|v| matches!(v, Value::Typed(_))) {
                    return orig(it, a, nargout);
                }
                if let Some(out) = crate::int64::call(name, &a, nargout) {
                    return out;
                }
                if let Some(out) = exact_builtin(it, name, &a, nargout, &orig) {
                    return out;
                }
                let class = concat_class(&a.iter().collect::<Vec<_>>());
                let Some(class) = class.filter(|c| !single_only || !c.is_int()) else {
                    return orig(it, a.into_iter().map(|v| as_double(&v)).collect(), nargout);
                };
                if class.is_int() {
                    // two different integer classes do not mix
                    let ints: Vec<NumClass> = a.iter().filter_map(class_of).filter(|c| c.is_int()).collect();
                    if let Some(other) = ints.iter().find(|&&c| c != class) {
                        return Err(Error::msg(format!("{name}: integers of different classes ({} and {})", class.name(), other.name()))
                            .hint(format!("convert one first, e.g. {}(b)", class.name())));
                    }
                }
                let mut out = orig(it, a.into_iter().map(|v| as_double(&v)).collect(), nargout)?;
                if let Some(Value::Num(m)) = out.first() {
                    out[0] = typed(class, m);
                }
                Ok(out)
            });
        }
    }
}

/// Builtins that only move elements about: with int64/uint64 values beyond 2^53 they run
/// on element positions (see [`Pool`]). For the `cat` family every array argument is data.
pub(crate) const STRUCTURAL: &[&str] =
    &["reshape", "repmat", "permute", "ipermute", "squeeze", "transpose", "diag", "flip", "fliplr", "flipud", "circshift", "rot90", "cat", "horzcat", "vertcat"];

/// A class-keeping builtin on int64/uint64 values beyond 2^53, computed exactly where
/// that is done here; None to use doubles.
fn exact_builtin(it: &mut Interpreter, name: &str, a: &[Value], nargout: usize, orig: &crate::interp::BuiltinFn) -> Option<Result<Vec<Value>>> {
    let class = exact_class(&a.iter().collect::<Vec<_>>())?;
    let one = |v: Value| Some(Ok(vec![v]));
    match (name, a) {
        ("round" | "floor" | "ceil" | "fix", [x]) => one(x.clone()),
        ("abs", [x]) => exact_zip(class, x, &Value::scalar(0.0), |p, _| Some(p.abs())).and_then(one),
        ("sign", [x]) => exact_zip(class, x, &Value::scalar(0.0), |p, _| Some(p.signum())).and_then(one),
        ("mod", [x, y]) => exact_zip(class, x, y, |p, q| {
            // the remainder takes the sign of q
            let r = if q == 0 { p } else { p % q };
            Some(if q != 0 && r != 0 && (r < 0) != (q < 0) { r + q } else { r })
        })
        .and_then(one),
        ("rem", [x, y]) => exact_zip(class, x, y, |p, q| Some(if q == 0 { p } else { p % q })).and_then(one),
        _ if STRUCTURAL.contains(&name) => {
            let mut pool = Pool::new(class);
            let cat = matches!(name, "cat" | "horzcat" | "vertcat");
            let mut args = Vec::with_capacity(a.len());
            for (i, v) in a.iter().enumerate() {
                // the array is the first argument; for the cat family every one after the dimension
                let data = if cat { !(name == "cat" && i == 0) } else { i == 0 };
                args.push(if data { pool.add(v)? } else { v.clone() });
            }
            Some(orig(it, args, nargout).map(|mut out| {
                if let Some(Value::Num(m)) = out.first() {
                    out[0] = pool.finish(m);
                }
                out
            }))
        }
        _ => None,
    }
}

/// `int64(v)`, `cast(v, "uint8")` …: `v` in `class`; int64/uint64 values convert exactly.
fn convert(class: NumClass, v: &Value) -> Result<Value> {
    if let Value::Typed(t) = v {
        if t.exact.is_some() && class.is_int() {
            let vals = (0..t.m.data.len()).map(|k| t.exact_at(k)).collect();
            return Ok(Value::Typed(Rc::new(TypedArray::from_exact(class, &t.m.dims(), vals))));
        }
    }
    Ok(typed(class, &v.to_matrix()?))
}
