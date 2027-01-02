//! Symbolic math in the language: the `sym` value type (a matrix of `numera-sym`
//! expressions), its arithmetic and display, and the builtins `syms`, `sym`, `diff`, `int`,
//! `solve`, `simplify`, `factor`, `subs`, `taylor`, `jacobian`, `matlabFunction`, ….
//!
//! The engine itself lives in the `numera-sym` crate; this module only converts between
//! Numera values and expressions.

use crate::ast::{self, BinOp};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use numera_sym::{self as cas, calculus, eval, Cmp, Expr, Func, Node, SymMatrix};
use std::rc::Rc;

// ------------------------------------------------------------------ value helpers

pub fn sym_val(m: SymMatrix) -> Value {
    Value::Sym(Rc::new(m))
}
fn scalar_val(e: Expr) -> Value {
    sym_val(SymMatrix::scalar(e))
}
fn one(v: Value) -> Result<Vec<Value>> {
    Ok(vec![v])
}
fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
/// `'IgnoreAnalyticConstraints', true` among the arguments.
fn ignore_flag(a: &[Value]) -> bool {
    a.iter().enumerate().any(|(i, v)| {
        matches!(v, Value::Str(s) if s.eq_ignore_ascii_case("IgnoreAnalyticConstraints"))
            && match a.get(i + 1) {
                Some(Value::Bool(m)) | Some(Value::Num(m)) => m.data.first().is_some_and(|&x| x != 0.0),
                _ => true,
            }
    })
}

/// The variables of a vector-calculus call: given, else the function's own, else its symbols.
fn field_vars(f: &SymMatrix, a: &[Value]) -> Result<Vec<Expr>> {
    Ok(match a.get(1) {
        Some(v) => vars_of(v, 1)?,
        None if !f.args.is_empty() => f.args.clone(),
        None => symbols_of(f),
    })
}

fn simplify_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    let mut steps = 0usize;
    let mut i = 1;
    while i < a.len() {
        match &a[i] {
            Value::Str(s) if s.eq_ignore_ascii_case("Steps") => {
                steps = match a.get(i + 1) {
                    Some(Value::Num(m)) if m.data.len() == 1 && m.data[0] >= 1.0 => m.data[0].min(1000.0) as usize,
                    _ => return Err(Error::msg("simplify: 'Steps' needs a positive number").hint("e.g. simplify(f, 'Steps', 20)")),
                };
                i += 2;
            }
            Value::Str(s) if s.eq_ignore_ascii_case("IgnoreAnalyticConstraints") => i += 2,
            Value::Str(s) => {
                return Err(Error::msg(format!("simplify: unknown option '{s}'")).hint("options are 'Steps', n and 'IgnoreAnalyticConstraints', true"))
            }
            _ => return Err(Error::msg("simplify takes options as name-value pairs").hint("e.g. simplify(f, 'Steps', 20)")),
        }
    }
    let ignore = ignore_flag(a);
    let run = |e: &Expr| if steps > 0 { cas::rewrite::simplify_steps(e, steps) } else { cas::simplify(e) };
    one(sym_val(f.map(|e| if ignore { cas::rewrite::ignore_analytic(e, || run(e)) } else { run(e) })))
}

fn opt_flag(a: &[Value], name: &str) -> bool {
    a.iter().any(|v| matches!(v, Value::Str(s) if s.eq_ignore_ascii_case(name)))
}
fn err(e: String) -> Error {
    Error::msg(e)
}

/// Convert a value to a symbolic matrix (numbers become exact where they have a short
/// rational form; strings are parsed as expressions).
pub fn to_sym(v: &Value) -> Result<SymMatrix> {
    match v {
        Value::Sym(m) => Ok((**m).clone()),
        Value::Num(m) | Value::Bool(m) => Ok(SymMatrix::new(m.rows, m.cols, m.data.iter().map(|&x| Expr::from_f64(x)).collect())),
        Value::Str(s) => str2sym(s),
        Value::Func(_) => Err(Error::msg("cannot turn a function handle into a symbolic expression")
            .hint("call it with symbolic arguments instead: syms x; f(x)")),
        Value::Sys(_) => Err(Error::msg("use sym(G) to turn a transfer function into an expression")),
        Value::Table(_) => Err(Error::msg("cannot turn a table into a symbolic expression").hint("take a column first, e.g. T.x")),
        Value::Strs(a) => {
            let parts = a.data.iter().map(|s| str2sym(s).map(|m| m.data[0].clone())).collect::<Result<Vec<_>>>()?;
            Ok(SymMatrix::new(a.rows, a.cols, parts))
        }
        Value::Time(t) => Err(crate::time::not_a_number(t.kind)),
        Value::Complex(z) => {
            // a + b·i with the symbolic imaginary unit; exact parts where they have a short form
            let parts = z.re.data.iter().zip(&z.im.data).map(|(&r, &i)| {
                let im = if i == 0.0 { Expr::from_f64(0.0) } else { Expr::from_f64(i) * Expr::i() };
                if r == 0.0 { im } else { Expr::from_f64(r) + im }
            });
            Ok(SymMatrix::new(z.re.rows, z.re.cols, parts.collect()))
        }
        other => Err(Error::msg(format!("cannot turn a {} into a symbolic expression", other.type_name()))),
    }
}

fn sym_arg(a: &[Value], i: usize) -> Result<SymMatrix> {
    to_sym(arg(a, i)?)
}

fn expr_arg(a: &[Value], i: usize) -> Result<Expr> {
    let m = sym_arg(a, i)?;
    if !m.is_scalar() {
        return Err(Error::msg(format!("argument {} must be a single expression, not a {}×{} matrix", i + 1, m.rows, m.cols)));
    }
    Ok(m.data[0].clone())
}

fn var_of(v: &Value, i: usize) -> Result<Expr> {
    let m = to_sym(v)?;
    match m.data.as_slice() {
        [e] if e.as_sym().is_some() => Ok(e.clone()),
        _ => Err(Error::msg(format!("argument {} must be a symbolic variable", i + 1)).hint("make one with syms x or x = sym(\"x\")")),
    }
}

fn vars_of(v: &Value, i: usize) -> Result<Vec<Expr>> {
    let m = to_sym(v)?;
    if m.data.iter().all(|e| e.as_sym().is_some()) && !m.data.is_empty() {
        Ok(m.data)
    } else {
        Err(Error::msg(format!("argument {} must be a vector of symbolic variables", i + 1)).hint("e.g. [x y]"))
    }
}

/// All symbols of a symbolic matrix, sorted by name.
fn symbols_of(m: &SymMatrix) -> Vec<Expr> {
    let mut out: Vec<Expr> = Vec::new();
    for e in &m.data {
        for s in e.symbols() {
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out.sort();
    out
}

/// The default variable, as in MATLAB's `symvar(f, 1)`: `x` if present, otherwise the
/// one-letter name closest to `x`, otherwise the first symbol.
fn default_var(m: &SymMatrix) -> Result<Expr> {
    let syms = symbols_of(m);
    let score = |e: &Expr| -> (u32, bool) {
        let s = e.as_sym().unwrap_or("");
        let c = s.chars().next().unwrap_or('~');
        let one = s.chars().count() == 1 && c.is_ascii_lowercase();
        if !one {
            return (100, true);
        }
        let d = (c as i32 - 'x' as i32).unsigned_abs();
        (d, c < 'x')
    };
    syms.iter()
        .min_by_key(|e| score(e))
        .cloned()
        .ok_or_else(|| Error::msg("the expression has no symbolic variables").hint("name the variable explicitly"))
}

fn map_exprs(m: &SymMatrix, f: impl Fn(&Expr) -> Result<Expr>) -> Result<SymMatrix> {
    Ok(SymMatrix::new(m.rows, m.cols, m.data.iter().map(f).collect::<Result<Vec<_>>>()?))
}

// ------------------------------------------------------------------ display

pub fn display(m: &SymMatrix, name: &str) -> String {
    if m.is_scalar() && !m.args.is_empty() {
        // a symbolic function: f(x) = x^2 + 1
        let args: Vec<String> = m.args.iter().map(|a| a.to_string()).collect();
        return format!("{name}({}) = {}\n", args.join(", "), m.data[0]);
    }
    if m.is_scalar() {
        return format!("{name} = {}\n", m.data[0]);
    }
    if m.numel() == 0 {
        return format!("{name} = [](0×0 sym)\n");
    }
    format!("{name} =\n\n{}\n", format_sym_matrix(m))
}

pub fn format_sym_matrix(m: &SymMatrix) -> String {
    let cells: Vec<String> = m.data.iter().map(|e| e.to_string()).collect();
    let mut widths = vec![0; m.cols];
    for c in 0..m.cols {
        for r in 0..m.rows {
            widths[c] = widths[c].max(cells[c * m.rows + r].chars().count());
        }
    }
    let mut out = String::new();
    for r in 0..m.rows {
        let row: Vec<String> =
            (0..m.cols).map(|c| format!("{:>w$}", cells[c * m.rows + r], w = widths[c])).collect();
        out += &format!("  [{}]\n", row.join(", "));
    }
    out
}

pub fn latex(m: &SymMatrix) -> String {
    if m.is_scalar() {
        return m.data[0].latex();
    }
    let rows: Vec<String> =
        (0..m.rows).map(|r| (0..m.cols).map(|c| m.get(r, c).latex()).collect::<Vec<_>>().join(" & ")).collect();
    format!("\\begin{{bmatrix}} {} \\end{{bmatrix}}", rows.join(" \\\\ "))
}

/// Numeric values of constant expressions, complex where an element is complex
/// (`double(sym(1i)^2)`, `double(solve(x^2 + 1))`).
pub fn to_value(m: &SymMatrix) -> Result<Value> {
    let mut re = Vec::with_capacity(m.numel());
    let mut im = Vec::with_capacity(m.numel());
    for e in &m.data {
        match eval::eval_const(e) {
            Ok(z) => {
                // round-off from evaluating in floating point: (1 + i)^2 is 2i, not 1e-16 + 2i
                // (a part is dropped only next to a much larger other part, so 1e-15 stays)
                // Inf/Inf in complex arithmetic is NaN + NaNi: NaN, as for doubles
                if z.re.is_nan() && z.im.is_nan() {
                    re.push(f64::NAN);
                    im.push(0.0);
                    continue;
                }
                re.push(if z.im != 0.0 && z.re.abs() <= 1e-12 * z.im.abs() { 0.0 } else { z.re });
                im.push(if z.im.abs() <= 1e-12 * z.re.abs().max(1.0) { 0.0 } else { z.im });
            }
            Err(s) => {
                return Err(Error::msg(format!("cannot use a symbolic expression as a number: it still contains {s}"))
                    .hint("substitute values with subs(f, x, 2), or make a function with matlabFunction(f)"))
            }
        }
    }
    Ok(crate::complex::complex_val(Matrix::new(m.rows, m.cols, re), Matrix::new(m.rows, m.cols, im)))
}

/// Numeric values, if every element is a real constant.
pub fn to_matrix(m: &SymMatrix) -> Result<Matrix> {
    let mut data = Vec::with_capacity(m.numel());
    for e in &m.data {
        match eval::eval_const(e) {
            Ok(z) if z.im.abs() <= 1e-12 * z.re.abs().max(1.0) => data.push(z.re),
            Ok(_) => {
                return Err(Error::msg(format!("{e} is complex, but a real number is needed here"))
                    .hint("double(f) gives the complex value; real(f) and imag(f) its parts"))
            }
            Err(s) => {
                return Err(Error::msg(format!("cannot use a symbolic expression as a number: it still contains {s}"))
                    .hint("substitute values with subs(f, x, 2), or make a function with matlabFunction(f)"))
            }
        }
    }
    Ok(Matrix::new(m.rows, m.cols, data))
}

/// Truth value of a symbolic condition: equations hold when both sides simplify to the
/// same thing; numbers are true when non-zero.
pub fn is_true(m: &SymMatrix) -> bool {
    !m.data.is_empty()
        && m.data.iter().all(|e| match e.node() {
            Node::Eq(a, b) => cas::algebra::is_zero(&(a - b)),
            Node::Rel(..) => cas::assume::decide(e) == Some(true),
            _ => eval::eval_const(e).map(|z| z.re != 0.0 || z.im != 0.0).unwrap_or(false),
        })
}

// ------------------------------------------------------------------ operators

/// Arithmetic when one side is symbolic; `None` lets the numeric code handle it.
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    if !matches!(a, Value::Sym(_)) && !matches!(b, Value::Sym(_)) {
        return None;
    }
    Some(binary_sym(op, a, b))
}

fn binary_sym(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    if matches!(a, Value::Sys(_)) || matches!(b, Value::Sys(_)) {
        return Err(Error::msg("cannot combine a symbolic expression with a system").hint("convert with tf(f) or sym(G) first"));
    }
    if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
        return Err(Error::msg("cannot combine a symbolic expression with a string").hint("parse the string with str2sym(\"...\")"));
    }
    let x = to_sym(a)?;
    let y = to_sym(b)?;
    let r = match op {
        BinOp::Add => x.zip(&y, |p, q| p + q),
        BinOp::Sub => x.zip(&y, |p, q| p - q),
        BinOp::ElMul => x.zip(&y, |p, q| p * q),
        BinOp::ElDiv => x.zip(&y, |p, q| p / q),
        BinOp::ElLDiv => x.zip(&y, |p, q| q / p),
        BinOp::ElPow => x.zip(&y, |p, q| Expr::pow(p.clone(), q.clone())),
        BinOp::MatMul => x.matmul(&y),
        BinOp::MatDiv if y.is_scalar() => x.zip(&y, |p, q| p / q),
        BinOp::MatDiv => y.transpose().solve(&x.transpose()).map(|m| m.transpose()),
        BinOp::MatLDiv if x.is_scalar() => x.zip(&y, |p, q| q / p),
        BinOp::MatLDiv => x.solve(&y),
        BinOp::MatPow => mat_pow(&x, &y),
        BinOp::Eq => x.zip(&y, |p, q| Expr::equation(p.clone(), q.clone())),
        BinOp::Ne => x.zip(&y, |p, q| Expr::relation(Cmp::Ne, p.clone(), q.clone())),
        BinOp::Lt => x.zip(&y, |p, q| Expr::relation(Cmp::Lt, p.clone(), q.clone())),
        BinOp::Le => x.zip(&y, |p, q| Expr::relation(Cmp::Le, p.clone(), q.clone())),
        BinOp::Gt => x.zip(&y, |p, q| Expr::relation(Cmp::Gt, p.clone(), q.clone())),
        BinOp::Ge => x.zip(&y, |p, q| Expr::relation(Cmp::Ge, p.clone(), q.clone())),
        _ => {
            return Err(Error::msg("this operator does not work on symbolic expressions")
                .hint("symbolic values support + - * / ^ (and their element-wise forms), == for equations and < <= > >= ~= for conditions"))
        }
    };
    r.map(sym_val).map_err(err)
}

fn mat_pow(x: &SymMatrix, y: &SymMatrix) -> std::result::Result<SymMatrix, String> {
    if x.is_scalar() && y.is_scalar() {
        return Ok(SymMatrix::scalar(Expr::pow(x.data[0].clone(), y.data[0].clone())));
    }
    let k = y.data.first().and_then(|e| e.as_integer_small()).filter(|_| y.is_scalar());
    let Some(k) = k else { return Err("`^` needs a square matrix and a whole-number exponent; use .^ for element-wise powers".into()) };
    if x.rows != x.cols {
        return Err("`^` needs a square matrix".into());
    }
    let base = if k < 0 { x.inv()? } else { x.clone() };
    let mut out = SymMatrix::identity(x.rows);
    for _ in 0..k.unsigned_abs() {
        out = out.matmul(&base)?;
    }
    Ok(out.map(cas::expand))
}

pub fn negate(m: &SymMatrix) -> Value {
    sym_val(m.map(|e| e.neg()))
}

pub fn transpose(m: &SymMatrix) -> Value {
    sym_val(m.transpose())
}

/// `[a, b; c, d]` with at least one symbolic element.
pub fn concat(rows: &[Vec<Value>]) -> Result<Value> {
    let mut row_mats = Vec::new();
    for row in rows {
        let parts: Vec<SymMatrix> = row.iter().map(to_sym).collect::<Result<Vec<_>>>()?.into_iter().filter(|m| m.numel() > 0).collect();
        if parts.is_empty() {
            continue;
        }
        let r = parts[0].rows;
        if parts.iter().any(|p| p.rows != r) {
            return Err(Error::msg("Horizontal concatenation: row counts differ"));
        }
        let mut data = Vec::new();
        let mut cols = 0;
        for p in &parts {
            data.extend(p.data.iter().cloned());
            cols += p.cols;
        }
        row_mats.push(SymMatrix::new(r, cols, data));
    }
    if row_mats.is_empty() {
        return Ok(sym_val(SymMatrix::zeros(0, 0)));
    }
    let c = row_mats[0].cols;
    if row_mats.iter().any(|m| m.cols != c) {
        return Err(Error::msg("Vertical concatenation: column counts differ").hint("each row of a matrix must have the same number of elements"));
    }
    let rows: usize = row_mats.iter().map(|m| m.rows).sum();
    let mut out = SymMatrix::zeros(rows, c);
    let mut r0 = 0;
    for m in &row_mats {
        for r in 0..m.rows {
            for col in 0..c {
                out.set(r0 + r, col, m.get(r, col).clone());
            }
        }
        r0 += m.rows;
    }
    Ok(sym_val(out))
}

/// Linear indices `1..n` in the shape of `m`, used to reuse numeric indexing for symbolic
/// matrices.
pub fn index_matrix(rows: usize, cols: usize) -> Matrix {
    Matrix::new(rows, cols, (1..=rows * cols).map(|i| i as f64).collect())
}

/// Pick elements of `m` by the 1-based linear indices in `idx`.
pub fn pick(m: &SymMatrix, idx: &Matrix) -> Value {
    sym_val(SymMatrix::new(idx.rows, idx.cols, idx.data.iter().map(|&i| m.data[i as usize - 1].clone()).collect()))
}

/// Rebuild a matrix after an indexed assignment done on index placeholders: positive
/// values are old elements, negative ones elements of `rhs`, zeros padding.
pub fn rebuild(old: Option<&SymMatrix>, rhs: &SymMatrix, idx: &Matrix) -> Value {
    let data = idx
        .data
        .iter()
        .map(|&v| {
            if v > 0.0 {
                old.map(|m| m.data[v as usize - 1].clone()).unwrap_or_else(Expr::zero)
            } else if v < 0.0 {
                rhs.data[(-v) as usize - 1].clone()
            } else {
                Expr::zero()
            }
        })
        .collect();
    sym_val(SymMatrix::new(idx.rows, idx.cols, data))
}

// ------------------------------------------------------------------ parsing strings

/// Parse a string such as `"x^2 + sin(y)"` into a symbolic expression (or matrix).
pub fn str2sym(s: &str) -> Result<SymMatrix> {
    // integer literals too long for a double stay exact: parsed as placeholders, then replaced
    let mut text = String::new();
    let mut bigs: Vec<(Expr, Expr)> = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let word = start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_' || b[start - 1] == b'.');
        let frac = i < b.len() && matches!(b[i], b'.' | b'e' | b'E' | b'i' | b'j');
        if i - start >= 16 && !word && !frac {
            let name = format!("numera_big_{}", bigs.len());
            bigs.push((Expr::sym(&name), Expr::num(numera_sym::Num::parse(&s[start..i]).unwrap())));
            text.push_str(&name);
        } else if i > start {
            text.push_str(&s[start..i]);
        } else {
            let c = s[i..].chars().next().unwrap();
            text.push(c);
            i += c.len_utf8();
        }
    }
    let text = if bigs.is_empty() { s } else { &text };
    let m = match split_sum(text) {
        Some(parts) => {
            let terms = parts.iter().map(|p| str2sym_plain(p)).collect::<Result<Vec<_>>>()?;
            if terms.iter().any(|t| !t.is_scalar()) {
                return Err(Error::msg("a formula this long must be a single expression, not a matrix"));
            }
            SymMatrix::scalar(Expr::add(terms.into_iter().map(|t| t.data[0].clone()).collect()))
        }
        None => str2sym_plain(text)?,
    };
    Ok(if bigs.is_empty() { m } else { m.map(|e| numera_sym::subs_many(e, &bigs)) })
}

/// A very long sum cut at its own `+` and `-` into pieces the parser accepts (it limits the
/// operations in one statement); `None` for other text, which is parsed as a whole.
fn split_sum(s: &str) -> Option<Vec<&str>> {
    /// Operations in one piece: few enough that its tree needs little stack.
    const PIECE: usize = 300;
    let b = s.as_bytes();
    let is_op = |c: &u8| matches!(c, b'+' | b'-' | b'*' | b'/' | b'^');
    if b.iter().filter(|c| is_op(c)).count() <= 2 * PIECE {
        return None;
    }
    let (mut depth, mut start, mut ops) = (0i32, 0, 0);
    let mut parts = Vec::new();
    // the last character that is not a space, and where it is
    let mut prev: Option<(usize, u8)> = None;
    for (i, c) in b.iter().enumerate() {
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'+' | b'-' if depth == 0 && ops >= PIECE => {
                // after a value, and not the sign of an exponent (1e-5)
                let after_value = prev.is_some_and(|(k, p)| {
                    let exponent = k + 1 == i && matches!(p, b'e' | b'E') && {
                        let word = b[..k].iter().rposition(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))).map_or(0, |w| w + 1);
                        word < k && (b[word].is_ascii_digit() || b[word] == b'.')
                    };
                    (p.is_ascii_alphanumeric() || matches!(p, b'_' | b')' | b'.')) && !exponent
                });
                if after_value {
                    parts.push(s[start..i].trim());
                    (start, ops) = (i, 0);
                }
            }
            b'+' | b'-' | b'*' | b'/' | b'^' | b'.' | b',' | b'_' => {}
            c if c.is_ascii_alphanumeric() => {}
            // strings, matrices, comparisons: not a plain sum
            _ => return None,
        }
        ops += is_op(c) as usize;
        prev = Some((i, *c));
    }
    parts.push(s[start..].trim());
    Some(parts)
}

fn str2sym_plain(s: &str) -> Result<SymMatrix> {
    let stmts = crate::parser::parse(s).map_err(|e| Error::msg(format!("cannot parse \"{s}\" as an expression: {}", e.message)))?;
    match stmts.as_slice() {
        [st] => match &st.kind {
            ast::StmtKind::Expr(e) => ast_to_sym(e),
            _ => Err(Error::msg(format!("\"{s}\" is not an expression")).hint("for equations use ==, e.g. \"x^2 == 2\"")),
        },
        _ => Err(Error::msg(format!("\"{s}\" is not a single expression"))),
    }
}

fn ast_to_sym(e: &ast::Expr) -> Result<SymMatrix> {
    let sc = SymMatrix::scalar;
    Ok(match e {
        ast::Expr::Num(v) => sc(Expr::from_f64(*v)),
        ast::Expr::Ident(n) => sc(match n.as_str() {
            "pi" => Expr::pi(),
            "Inf" | "inf" => Expr::float(f64::INFINITY),
            _ => Expr::sym(n),
        }),
        ast::Expr::Binary(op, a, b) => {
            let (a, b) = (Value::Sym(Rc::new(ast_to_sym(a)?)), Value::Sym(Rc::new(ast_to_sym(b)?)));
            match binary_sym(*op, &a, &b)? {
                Value::Sym(m) => (*m).clone(),
                _ => return Err(Error::msg("unsupported operator in a symbolic expression")),
            }
        }
        ast::Expr::Unary(ast::UnOp::Neg, a) => ast_to_sym(a)?.map(|e| e.neg()),
        ast::Expr::Unary(ast::UnOp::Plus, a) => ast_to_sym(a)?,
        ast::Expr::Transpose(a) => ast_to_sym(a)?.transpose(),
        ast::Expr::Call(f, args) => {
            let ast::Expr::Ident(name) = &**f else { return Err(Error::msg("unsupported call in a symbolic expression")) };
            if args.len() == 2 && cas::special::is_bessel(name) {
                let (nu, x) = (ast_to_sym(&args[0])?, ast_to_sym(&args[1])?);
                return nu.zip(&x, |n, u| cas::special::bessel(name, n.clone(), u.clone())).map_err(|e| Error::msg(format!("{name}: {e}")));
            }
            if args.len() == 2 && matches!(name.as_str(), "nchoosek" | "kroneckerDelta") {
                let (p, q) = (ast_to_sym(&args[0])?, ast_to_sym(&args[1])?);
                return p
                    .zip(&q, |a, b| if name == "nchoosek" { cas::special::nchoosek(a, b).unwrap_or_else(|_| Expr::pfun("nchoosek", vec![a.clone(), b.clone()], vec![0, 0])) } else { Expr::fun(Func::KroneckerDelta, a.clone() - b.clone()) })
                    .map_err(|e| Error::msg(format!("{name}: {e}")));
            }
            if args.len() != 1 {
                return Err(Error::msg(format!("{name} with {} arguments is not supported in a symbolic expression", args.len())));
            }
            let a = ast_to_sym(&args[0])?;
            map_exprs(&a, |u| apply_fun(name, u).ok_or_else(|| Error::msg(format!("unknown function `{name}` in a symbolic expression"))))?
        }
        ast::Expr::Matrix(rows) => {
            let vals: Vec<Vec<Value>> =
                rows.iter().map(|r| r.iter().map(|e| ast_to_sym(e).map(sym_val)).collect::<Result<Vec<_>>>()).collect::<Result<_>>()?;
            match concat(&vals)? {
                Value::Sym(m) => (*m).clone(),
                _ => unreachable!(),
            }
        }
        _ => return Err(Error::msg("unsupported syntax in a symbolic expression")),
    })
}

/// Elementary function by name applied to an expression.
fn apply_fun(name: &str, u: &Expr) -> Option<Expr> {
    Some(match name {
        "exp" => u.exp(),
        "sqrt" => u.sqrt(),
        "log10" => u.log() / Expr::int(10).log(),
        "log2" => u.log() / Expr::int(2).log(),
        "factorial" => cas::special::factorial(u).ok()?,
        "harmonic" => cas::special::harmonic(u),
        _ => Expr::fun(Func::from_name(name)?, u.clone()),
    })
}

// ------------------------------------------------------------------ to numeric functions

/// Longest sum translated as one chain of additions.
const LONG_SUM: usize = 200;

/// `v[0] + v[1] - …` in Numera syntax. A longer sum than [`LONG_SUM`] becomes a sum of two
/// halves, so its tree stays shallow: passes over the tree recurse along a chain.
fn sum_to_ast(v: &[Expr]) -> Result<ast::Expr> {
    let bin = |op, a, b| ast::Expr::Binary(op, Box::new(a), Box::new(b));
    if v.len() > LONG_SUM {
        let (a, b) = v.split_at(v.len() / 2);
        return Ok(bin(BinOp::Add, sum_to_ast(a)?, sum_to_ast(b)?));
    }
    let mut acc = sym_to_ast(&v[0])?;
    for t in &v[1..] {
        acc = if t.is_negative_term() { bin(BinOp::Sub, acc, sym_to_ast(&t.neg())?) } else { bin(BinOp::Add, acc, sym_to_ast(t)?) };
    }
    Ok(acc)
}

/// The first pair `c - c*erf(u)` among the terms of a sum: the other terms, `c` and `u`. It is
/// written as `c*erfc(u)`, which keeps its digits where `erf(u)` is near 1.
fn erfc_pair(v: &[Expr]) -> Option<(Vec<Expr>, Expr, Expr)> {
    let erf_term = |t: &Expr| {
        let (c, f) = t.split_coeff();
        match f.node() {
            Node::Fun(numera_sym::Func::Erf, u) => Some((Expr::num(c), u.clone())),
            _ => None,
        }
    };
    let k = v.iter().position(|t| t.as_num().is_some_and(|n| !n.is_zero()))?;
    let j = v.iter().position(|t| erf_term(t).is_some_and(|(c, _)| c.neg() == v[k]))?;
    let (_, u) = erf_term(&v[j])?;
    Some((v.iter().enumerate().filter(|(i, _)| *i != j && *i != k).map(|(_, t)| t.clone()).collect(), v[k].clone(), u))
}

/// Translate an expression to Numera syntax with element-wise operators, so the function
/// works on arrays.
fn sym_to_ast(e: &Expr) -> Result<ast::Expr> {
    use ast::Expr as A;
    let bin = |op, a, b| A::Binary(op, Box::new(a), Box::new(b));
    let call = |f: &str, a: A| A::Call(Box::new(A::Ident(f.to_string())), vec![a]);
    Ok(match e.node() {
        Node::Big(b) => {
            let v = b.to_f64();
            if v < 0.0 {
                A::Unary(ast::UnOp::Neg, Box::new(A::Num(-v)))
            } else {
                A::Num(v)
            }
        }
        Node::Num(n) => {
            let v = n.to_f64();
            if v < 0.0 {
                A::Unary(ast::UnOp::Neg, Box::new(A::Num(-v)))
            } else {
                A::Num(v)
            }
        }
        Node::Sym(s) => A::Ident(s.to_string()),
        Node::Const(numera_sym::Const::Pi) => A::Ident("pi".into()),
        Node::Const(numera_sym::Const::E) => A::Num(std::f64::consts::E),
        Node::Const(numera_sym::Const::I) => {
            return Err(Error::msg("the expression contains the imaginary unit i, and complex numbers are not a value type yet"))
        }
        Node::Add(v) => match erfc_pair(v) {
            Some((rest, c, u)) => {
                let tail = call("erfc", sym_to_ast(&u)?);
                let tail = if c.is_one() { tail } else { bin(BinOp::ElMul, sym_to_ast(&c)?, tail) };
                if rest.is_empty() { tail } else { bin(BinOp::Add, sum_to_ast(&rest)?, tail) }
            }
            None => sum_to_ast(v)?,
        },
        Node::Mul(v) => {
            let mut num = Vec::new();
            let mut den = Vec::new();
            for f in v {
                match f.node() {
                    Node::Pow(b, x) if x.is_negative_term() && !matches!(b.node(), Node::Const(numera_sym::Const::E)) => {
                        den.push(Expr::pow(b.clone(), x.neg()))
                    }
                    _ => num.push(f.clone()),
                }
            }
            let mut acc = if num.is_empty() { A::Num(1.0) } else { sym_to_ast(&num[0])? };
            for f in num.iter().skip(1) {
                acc = bin(BinOp::ElMul, acc, sym_to_ast(f)?);
            }
            for f in &den {
                acc = bin(BinOp::ElDiv, acc, sym_to_ast(f)?);
            }
            acc
        }
        Node::Pow(b, x) => {
            if matches!(b.node(), Node::Const(numera_sym::Const::E)) {
                call("exp", sym_to_ast(x)?)
            } else if *x == Expr::rat(1, 2) {
                call("sqrt", sym_to_ast(b)?)
            } else if x.is_negative_term() {
                bin(BinOp::ElDiv, A::Num(1.0), sym_to_ast(&Expr::pow(b.clone(), x.neg()))?)
            } else {
                bin(BinOp::ElPow, sym_to_ast(b)?, sym_to_ast(x)?)
            }
        }
        Node::Fun(f, a) => call(f.name(), sym_to_ast(a)?),
        Node::Eq(a, b) => bin(BinOp::Sub, sym_to_ast(a)?, sym_to_ast(b)?),
        Node::Rel(o, a, b) => {
            let op = match o {
                Cmp::Lt => BinOp::Lt,
                Cmp::Le => BinOp::Le,
                Cmp::Gt => BinOp::Gt,
                Cmp::Ge => BinOp::Ge,
                Cmp::Ne => BinOp::Ne,
            };
            bin(op, sym_to_ast(a)?, sym_to_ast(b)?)
        }
        Node::Pfun(f, a, k) if cas::special::is_bessel(f) && k.iter().all(|&o| o == 0) => {
            A::Call(Box::new(A::Ident(f.to_string())), vec![sym_to_ast(&a[0])?, sym_to_ast(&a[1])?])
        }
        Node::Pfun(f, a, _) if &**f == "eulergamma" && a.is_empty() => A::Num(cas::eval::EULER_GAMMA),
        Node::Pfun(f, a, k) if matches!(&**f, "gamma" | "factorial" | "harmonic") && a.len() == 1 && k[0] == 0 => call(f, sym_to_ast(&a[0])?),
        Node::Pfun(f, a, k) if &**f == "nchoosek" && a.len() == 2 && k.iter().all(|&o| o == 0) => {
            A::Call(Box::new(A::Ident("nchoosek".into())), vec![sym_to_ast(&a[0])?, sym_to_ast(&a[1])?])
        }
        Node::Ufun(..) | Node::Pfun(..) => return Err(Error::msg(format!("{e} is an unknown function, which has no numeric value"))),
    })
}

fn sym_matrix_to_ast(m: &SymMatrix) -> Result<ast::Expr> {
    if m.is_scalar() {
        return sym_to_ast(&m.data[0]);
    }
    let rows = (0..m.rows).map(|r| (0..m.cols).map(|c| sym_to_ast(m.get(r, c))).collect::<Result<Vec<_>>>()).collect::<Result<Vec<_>>>()?;
    Ok(ast::Expr::Matrix(rows))
}

// ------------------------------------------------------------------ transfer functions

fn poly_coeffs_desc(e: &Expr, s: &Expr) -> Result<Vec<f64>> {
    let c = cas::coeffs(e, s).ok_or_else(|| Error::msg(format!("{e} is not a polynomial in {s}")))?;
    c.iter()
        .rev()
        .map(|k| {
            let z = eval::eval_const(k).map_err(|v| Error::msg(format!("the coefficient {k} still contains {v}")).hint("substitute numbers for the parameters with subs first"))?;
            Ok(z.re)
        })
        .collect()
}

fn sym_to_tf(it: &mut Interpreter, e: &Expr, rest: &[Value]) -> Result<Vec<Value>> {
    let syms = e.symbols();
    let s = match syms.as_slice() {
        [] => Expr::sym("s"),
        [v] => v.clone(),
        _ => {
            return Err(Error::msg(format!("tf needs an expression in one variable, but this one has {}", syms.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")))
                .hint("substitute numbers for the parameters with subs first"))
        }
    };
    let (n, d) = cas::algebra::cancel_parts(e);
    let mut args = vec![Value::Num(Matrix::row_vec(poly_coeffs_desc(&n, &s)?)), Value::Num(Matrix::row_vec(poly_coeffs_desc(&d, &s)?))];
    args.extend(rest.iter().cloned());
    it.call_named("tf", args, 1)
}

fn tf_to_sym(it: &mut Interpreter, g: &Value) -> Result<Expr> {
    let ts = match g {
        Value::Sys(s) => s.ts,
        _ => 0.0,
    };
    let r = it.call_named("tfdata", vec![g.clone()], 2)?;
    let var = Expr::sym(if ts > 0.0 { "z" } else { "s" });
    let poly = |v: &Value| -> Result<Expr> {
        let m = v.to_matrix()?;
        let n = m.data.len();
        Ok(Expr::add(m.data.iter().enumerate().map(|(i, &c)| Expr::from_f64(c) * var.powi((n - 1 - i) as i128)).collect()))
    };
    let (n, d) = (poly(&r[0])?, poly(&r[1])?);
    Ok(cas::cancel(&(n / d)))
}

// ------------------------------------------------------------------ overloads

const ELEMENTWISE: &[&str] =
    &["sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "exp", "log", "log10", "log2", "sqrt", "abs", "sign", "heaviside", "dirac", "erf"];

/// Symbolic versions of numeric builtins, used when an argument is symbolic.
pub fn overload(it: &mut Interpreter, name: &str, a: &[Value], nargout: usize) -> Option<Result<Vec<Value>>> {
    if !a.iter().any(|v| matches!(v, Value::Sym(_))) {
        return None;
    }
    if ELEMENTWISE.contains(&name) && a.len() == 1 {
        return Some((|| {
            if a.len() != 1 {
                return Err(Error::msg(format!("{name} takes one argument")));
            }
            let m = sym_arg(a, 0)?;
            one(sym_val(map_exprs(&m, |u| Ok(apply_fun(name, u).unwrap()))?))
        })());
    }
    let r = match name {
        "diff" => sym_diff(a),
        "disp" => (|| {
            let m = sym_arg(a, 0)?;
            let s = if m.is_scalar() { format!("{}\n", m.data[0]) } else { format_sym_matrix(&m) };
            it.print(&s);
            Ok(vec![])
        })(),
        "latex" => (|| {
            crate::arity::at_most("latex of an expression", 1, a.len())?;
            one(Value::Str(latex(&sym_arg(a, 0)?)))
        })(),
        "show" => (|| {
            let src = match a {
                [v] => latex(&to_sym(v)?),
                [n, v] => format!("{} = {}", n.as_str()?, latex(&to_sym(v)?)),
                _ => return Err(Error::msg("use show(f) or show('name', f)")),
            };
            it.push_formula(src);
            Ok(vec![])
        })(),
        "det" => (|| one(scalar_val(sym_arg(a, 0)?.det().map_err(err)?)))(),
        "inv" => (|| one(sym_val(sym_arg(a, 0)?.inv().map_err(err)?)))(),
        "transpose" => (|| one(transpose(&sym_arg(a, 0)?)))(),
        "trace" => (|| {
            let m = sym_arg(a, 0)?;
            one(scalar_val(Expr::add((0..m.rows.min(m.cols)).map(|i| m.get(i, i).clone()).collect())))
        })(),
        "sum" | "prod" => (|| {
            let mut m = sym_arg(a, 0)?;
            let dim = a.get(1).map(Value::as_scalar).transpose()?;
            if dim.is_some_and(|d| d != 1.0 && d != 2.0) {
                return Err(Error::msg("dimension must be 1 or 2"));
            }
            if dim == Some(2.0) {
                m = m.transpose();
            }
            let fold = |v: Vec<Expr>| if name == "sum" { Expr::add(v) } else { Expr::mul(v) };
            if dim.is_none() && (m.rows == 1 || m.cols == 1) {
                return one(scalar_val(fold(m.data.clone())));
            }
            let cols = (0..m.cols).map(|c| fold((0..m.rows).map(|r| m.get(r, c).clone()).collect())).collect();
            let sums = SymMatrix::new(1, m.cols, cols);
            one(sym_val(if dim == Some(2.0) { sums.transpose() } else { sums }))
        })(),
        "isequal" => (|| {
            let x = sym_arg(a, 0)?;
            sym_arg(a, 1)?;
            for i in 1..a.len() {
                let y = sym_arg(a, i)?;
                if (x.rows, x.cols) != (y.rows, y.cols) || !x.data.iter().zip(&y.data).all(|(p, q)| cas::algebra::is_zero(&(p - q))) {
                    return one(Value::boolean(false));
                }
            }
            one(Value::boolean(true))
        })(),
        "horzcat" => concat(&[a.to_vec()]).map(|v| vec![v]),
        "vertcat" => concat(&a.iter().map(|v| vec![v.clone()]).collect::<Vec<_>>()).map(|v| vec![v]),
        "tf" => (|| {
            let e = expr_arg(a, 0)?;
            sym_to_tf(it, &e, &a[1..])
        })(),
        "num2str" | "char" | "string" => (|| {
            crate::arity::at_most("num2str of an expression", 1, a.len())?;
            let m = sym_arg(a, 0)?;
            one(Value::Str(if m.is_scalar() { m.data[0].to_string() } else { format_sym_matrix(&m).trim_end().to_string() }))
        })(),
        _ => return None,
    };
    let _ = nargout;
    Some(r)
}

fn sym_diff(a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    let mut vars: Vec<Expr> = Vec::new();
    let mut n = 1usize;
    for (i, v) in a.iter().enumerate().skip(1) {
        match v {
            Value::Num(m) if m.is_scalar() => {
                let k = m.data[0];
                if k < 0.0 || k.fract() != 0.0 {
                    return Err(Error::msg("the derivative order must be a non-negative whole number"));
                }
                n = k as usize;
            }
            _ => vars.push(var_of(v, i)?),
        }
    }
    if vars.is_empty() {
        vars.push(default_var(&f)?);
    }
    let mut out = f;
    if vars.len() == 1 {
        for _ in 0..n {
            let next = out.map(|e| cas::diff(e, &vars[0]));
            // once the derivative is 0 it stays 0: `diff(f, 1e18)` ends there
            if next == out {
                break;
            }
            out = next;
            crate::interrupt::check()?;
        }
    } else {
        for v in &vars {
            out = out.map(|e| cas::diff(e, v));
        }
    }
    one(sym_val(out))
}

// ------------------------------------------------------------------ builtins

fn taylor_args(a: &[Value], f: &SymMatrix) -> Result<(Expr, Expr, usize)> {
    let mut x = None;
    let mut at = Expr::zero();
    let mut order = 6usize;
    let mut i = 1;
    let mut positional = 0;
    while i < a.len() {
        if let Value::Str(s) = &a[i] {
            let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("missing value after '{s}'")))?;
            match s.to_lowercase().as_str() {
                "order" => order = v.as_scalar()? as usize,
                "expansionpoint" => at = expr_from(v)?,
                _ => return Err(Error::msg(format!("unknown option '{s}'")).hint("use 'Order' or 'ExpansionPoint'")),
            }
            i += 2;
            continue;
        }
        match positional {
            0 => x = Some(var_of(&a[i], i)?),
            1 => at = expr_from(&a[i])?,
            2 => order = a[i].as_scalar()? as usize,
            _ => return Err(Error::msg("too many arguments")),
        }
        positional += 1;
        i += 1;
    }
    let x = match x {
        Some(x) => x,
        None => default_var(f)?,
    };
    Ok((x, at, order))
}

fn expr_from(v: &Value) -> Result<Expr> {
    let m = to_sym(v)?;
    if !m.is_scalar() {
        return Err(Error::msg("expected a single value"));
    }
    Ok(m.data[0].clone())
}

fn int_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    let (x, bounds) = match a.len() {
        1 => (default_var(&f)?, None),
        2 => (var_of(&a[1], 1)?, None),
        3 => (default_var(&f)?, Some((expr_from(&a[1])?, expr_from(&a[2])?))),
        _ => (var_of(&a[1], 1)?, Some((expr_from(&a[2])?, expr_from(&a[3])?))),
    };
    let out = map_exprs(&f, |e| {
        let hint = "for a number, make a function with matlabFunction(f) and integrate it with trapz";
        match &bounds {
            None => cas::integrate(e, &x).map(|r| cas::simplify(&r)).ok_or_else(|| {
                let why = match cas::calculus::non_elementary_conditions(e, &x) {
                    None => String::new(),
                    Some(conds) => {
                        let params: Vec<String> = e.symbols().into_iter().filter(|s| *s != x).map(|s| s.to_string()).collect();
                        let mut w = String::from(" (it has no elementary antiderivative");
                        if !params.is_empty() {
                            w += &format!(" for generic values of {}", params.join(", "));
                        }
                        if !conds.is_empty() {
                            let c: Vec<String> = conds.iter().map(|c| format!("{c} ≠ 0")).collect();
                            w += &format!("; the proof assumes {}", c.join(", "));
                        }
                        w + ")"
                    }
                };
                Error::msg(format!("could not find a closed-form integral of {e} with respect to {x}{why}")).hint(hint)
            }),
            Some((lo, hi)) => calculus::definite_value(e, &x, lo, hi).map_err(|m| Error::msg(format!("int: {m}")).hint(hint)),
        }
    })?;
    one(sym_val(out))
}

/// The name-value options of `solve` (from the first text argument on): `ReturnConditions`
/// and `PrincipalValue`.
fn solve_options(a: &[Value]) -> Result<(usize, bool, bool)> {
    let Some(first) = a.iter().skip(1).position(|v| matches!(v, Value::Str(_))).map(|i| i + 1) else {
        return Ok((a.len(), false, false));
    };
    let (mut conditions, mut principal) = (false, false);
    let mut i = first;
    while i < a.len() {
        let name = a[i].as_str().map_err(|_| Error::msg("solve: options come in name-value pairs").hint("solve(eq, x, 'ReturnConditions', true)"))?;
        let on = match a.get(i + 1) {
            Some(v) => v.is_true(),
            None => return Err(Error::msg(format!("solve: option '{name}' needs a value")).hint("e.g. 'ReturnConditions', true")),
        };
        if name.eq_ignore_ascii_case("ReturnConditions") {
            conditions = on;
        } else if name.eq_ignore_ascii_case("PrincipalValue") {
            principal = on;
        } else {
            return Err(Error::msg(format!("solve: unknown option '{name}'")).hint("the options are 'ReturnConditions' and 'PrincipalValue'"));
        }
        i += 2;
    }
    Ok((first, conditions, principal))
}

fn solve_builtin(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let (nargs, conditions, principal) = solve_options(a)?;
    let a = &a[..nargs];
    let eqs = sym_arg(a, 0)?;
    let vars = match a.get(1) {
        Some(v) => vars_of(v, 1)?,
        None => {
            if eqs.numel() == 1 {
                vec![default_var(&eqs)?]
            } else {
                symbols_of(&eqs)
            }
        }
    };
    // an inequality in one unknown: the condition on it (x < 1 | 2 < x); with
    // 'ReturnConditions' as MATLAB gives it, [x, x, condition]
    if eqs.numel() == 1 && vars.len() == 1 && matches!(eqs.data[0].node(), Node::Rel(..)) {
        let c = cas::conditions::solve_inequality(&eqs.data[0], &vars[0]).map_err(|e| Error::msg(format!("solve: {e}")))?;
        if conditions {
            let x = vars[0].clone();
            return Ok(match nargout {
                0 | 1 => {
                    let fields = vec![(x.to_string(), scalar_val(x.clone())), ("parameters".into(), scalar_val(x.clone())), ("conditions".into(), scalar_val(c))];
                    vec![Value::Struct(Rc::new(crate::containers::StructArray::scalar(fields)))]
                }
                _ => vec![scalar_val(x.clone()), scalar_val(x), scalar_val(c)],
            });
        }
        return one(scalar_val(c));
    }
    if conditions {
        return solve_with_conditions(&eqs, &vars, nargout, principal);
    }
    if eqs.numel() == 1 && vars.len() == 1 {
        let mut s = cas::solve(&eqs.data[0], &vars[0]).map_err(Error::msg)?;
        if principal {
            s.truncate(1);
        }
        let n = s.len();
        return one(sym_val(SymMatrix::new(n, 1, s)));
    }
    let mut sols = cas::solve::solve_system(&eqs.data, &vars).map_err(|e| {
        let hint = if e.contains("infinitely many") {
            "for the solutions in terms of parameters: solve(eqs, vars, 'ReturnConditions', true)"
        } else {
            "solve handles one equation, linear systems and polynomial systems: solve([x^2 + y^2 == 25, x - y == 1], [x y])"
        };
        Error::msg(format!("solve: {e}")).hint(hint)
    })?;
    if principal {
        sols.truncate(1);
    }
    // one column of solutions per unknown
    let cols: Vec<Value> = (0..vars.len())
        .map(|k| {
            let c: Vec<Expr> = sols.iter().map(|s| s[k].clone()).collect();
            let n = c.len();
            sym_val(SymMatrix::new(n, 1, c))
        })
        .collect();
    if nargout > 1 {
        return Ok(cols);
    }
    // one output: a struct with a field per unknown, as MATLAB returns
    one(unknowns_struct(&vars, cols))
}

/// `solve(..., 'ReturnConditions', true)`: the solutions with their parameters and conditions,
/// as `[x, y, params, conds]` or a struct with the fields `x`, `y`, `parameters`, `conditions`.
fn solve_with_conditions(eqs: &SymMatrix, vars: &[Expr], nargout: usize, principal: bool) -> Result<Vec<Value>> {
    let mut c = cas::conditions::solve_conditions(&eqs.data, vars).map_err(|e| Error::msg(format!("solve: {e}")))?;
    if principal {
        c.solutions.truncate(1);
        c.conditions.truncate(1);
    }
    let column = |v: Vec<Expr>| {
        let n = v.len();
        sym_val(SymMatrix::new(n, 1, v))
    };
    let mut cols: Vec<Value> = (0..vars.len()).map(|k| column(c.solutions.iter().map(|s| s[k].clone()).collect())).collect();
    let np = c.parameters.len();
    let params = sym_val(SymMatrix::new(1, np, c.parameters));
    let conds = column(c.conditions);
    if nargout > 1 {
        if nargout != vars.len() + 2 {
            return Err(Error::msg(format!("solve with 'ReturnConditions' gives {} outputs: one per unknown, the parameters and the conditions", vars.len() + 2)));
        }
        cols.push(params);
        cols.push(conds);
        return Ok(cols);
    }
    let mut fields: Vec<(String, Value)> = vars.iter().map(|v| v.to_string()).zip(cols).collect();
    fields.push(("parameters".into(), params));
    fields.push(("conditions".into(), conds));
    one(Value::Struct(Rc::new(crate::containers::StructArray::scalar(fields))))
}

fn unknowns_struct(vars: &[Expr], cols: Vec<Value>) -> Value {
    let fields = vars.iter().map(|v| v.to_string()).zip(cols).collect();
    Value::Struct(Rc::new(crate::containers::StructArray::scalar(fields)))
}

fn subs_builtin(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    if a.len() == 1 {
        // substitute workspace values
        let mut pairs = Vec::new();
        for s in symbols_of(&f) {
            if let Some(v) = it.get_var(s.as_sym().unwrap()) {
                let m = to_sym(v)?;
                if m.is_scalar() && m.data[0] != s {
                    pairs.push((s, m.data[0].clone()));
                }
            }
        }
        return one(sym_val(f.map(|e| cas::subs_many(e, &pairs))));
    }
    let (old, new) = if a.len() == 2 { (SymMatrix::scalar(default_var(&f)?), sym_arg(a, 1)?) } else { (sym_arg(a, 1)?, sym_arg(a, 2)?) };
    if old.numel() == 1 && new.numel() > 1 && f.is_scalar() {
        // evaluate at each value
        let e = &f.data[0];
        return one(sym_val(new.map(|v| cas::subs(e, &old.data[0], v))));
    }
    if old.numel() != new.numel() {
        return Err(Error::msg(format!("subs: {} old values but {} new ones", old.numel(), new.numel())));
    }
    let pairs: Vec<(Expr, Expr)> = old.data.iter().cloned().zip(new.data.iter().cloned()).collect();
    // a power of a symbol replaces higher powers too: subs(x^4 + x^2, x^2, y) = y^2 + y
    let f = f.map(|e| pairs.iter().fold(e.clone(), |acc, (o, n)| cas::algebra::subs_power(&acc, o, n)));
    one(sym_val(f.map(|e| cas::subs_many(e, &pairs))))
}

fn coeffs_builtin(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let f = expr_arg(a, 0)?;
    let all = opt_flag(a, "all");
    if let Some(Value::Str(s)) = a.iter().skip(1).find(|v| matches!(v, Value::Str(s) if !s.eq_ignore_ascii_case("all"))) {
        return Err(Error::msg(format!("unknown option '{s}'")).hint("the only option is 'All'"));
    }
    if a.len() == 3 && !all {
        return Err(Error::msg("the third argument of coeffs can only be 'All'"));
    }
    let x = match a.get(1) {
        Some(Value::Str(_)) | None => default_var(&SymMatrix::scalar(f.clone()))?,
        Some(v) => var_of(v, 1)?,
    };
    let c = cas::coeffs(&f, &x).ok_or_else(|| Error::msg(format!("{f} is not a polynomial in {x}")))?;
    if all {
        let v: Vec<Expr> = c.into_iter().rev().collect();
        let n = v.len();
        return one(sym_val(SymMatrix::new(1, n, v)));
    }
    let (cs, ts): (Vec<Expr>, Vec<Expr>) = c.iter().enumerate().filter(|(_, k)| !k.is_zero()).map(|(i, k)| (k.clone(), x.powi(i as i128))).unzip();
    let n = cs.len();
    let mut out = vec![sym_val(SymMatrix::new(1, n, cs))];
    if nargout > 1 {
        out.push(sym_val(SymMatrix::new(1, n, ts)));
    }
    Ok(out)
}

fn matlab_function(a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    // a symbolic function keeps its own argument order: f(t, x) → @(t, x)
    let mut vars = if f.args.is_empty() { symbols_of(&f) } else { f.args.clone() };
    let mut i = 1;
    while i < a.len() {
        match &a[i] {
            Value::Str(s) if s.eq_ignore_ascii_case("vars") => {
                vars = vars_of(arg(a, i + 1)?, i + 1)?;
                i += 2;
            }
            Value::Str(s) => return Err(Error::msg(format!("unknown option '{s}'")).hint("the only option is 'Vars'")),
            _ if i > 1 => return Err(Error::msg("give the variables as one list").hint("matlabFunction(f, 'Vars', [t x])")),
            v => {
                vars = vars_of(v, i)?;
                i += 1;
            }
        }
    }
    let body = sym_matrix_to_ast(&f)?;
    let params: Vec<String> = vars.iter().map(|v| v.as_sym().unwrap().to_string()).collect();
    let tape = crate::tape::Tape::compile(&params, &body).map(Rc::new);
    one(Value::Func(Rc::new(Function::Anon { params, body: Rc::new(body), captured: Default::default(), tape })))
}

fn sym_builtin(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let v = arg(a, 0)?;
    if a.len() > 1 && !matches!((v, &a[1]), (Value::Str(_), Value::Num(_))) {
        return Err(Error::msg("the second argument of sym is a size: sym(\"a\", [2 2])").hint("for an assumption write syms x positive, or assume(x, 'positive')"));
    }
    match v {
        Value::Str(s) => {
            let is_name = s.chars().next().is_some_and(|c| c.is_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || c == '_');
            if let Some(Value::Num(dims)) = a.get(1) {
                // sym("a", [2 2]) → matrix of symbols a1_1 …
                if !is_name {
                    return Err(Error::msg("the first argument must be a name for the matrix elements"));
                }
                let (r, c) = match dims.data.as_slice() {
                    [n] => (*n as usize, 1),
                    [r, c] => (*r as usize, *c as usize),
                    _ => return Err(Error::msg("give the size as n or [rows cols]")),
                };
                // each element is an expression of about 100 bytes
                crate::alloc::numel_of(&[r, c], 100)?;
                let mut m = SymMatrix::zeros(r, c);
                for i in 0..r {
                    for j in 0..c {
                        let name = if c == 1 { format!("{s}{}", i + 1) } else if r == 1 { format!("{s}{}", j + 1) } else { format!("{s}{}_{}", i + 1, j + 1) };
                        m.set(i, j, Expr::sym(&name));
                    }
                }
                return one(sym_val(m));
            }
            if is_name {
                return one(scalar_val(match s.as_str() {
                    "pi" => Expr::pi(),
                    _ => Expr::sym(s),
                }));
            }
            one(sym_val(str2sym(s)?))
        }
        Value::Sys(_) => one(scalar_val(tf_to_sym(it, v)?)),
        _ => one(sym_val(to_sym(v)?)),
    }
}

fn simple(name: &'static str, f: fn(&Expr) -> Expr) -> impl Fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>> {
    move |_, a, _| {
        let m = sym_arg(&a, 0).map_err(|e| Error { message: format!("{name}: {}", e.message), ..e })?;
        one(sym_val(m.map(f)))
    }
}

pub fn register(it: &mut Interpreter) {
    cas::special::set_bessel_numeric(bessel_numeric);
    register_phase2(it);
    it.register(
        "syms",
        "syms x y z — create symbolic variables (in a script: syms x y). Then arithmetic builds expressions:\n  syms x; f = x^2 + sin(x); diff(f, x)",
        |it, a, _| {
            if a.is_empty() {
                return Err(Error::msg("syms needs variable names").hint("e.g. syms x y"));
            }
            syms_builtin(it, &a)
        },
    );
    it.register(
        "sym",
        "sym(\"x\") — a symbolic variable; sym(\"x^2 + 1\") — parse an expression; sym(0.1) — exact number 1/10;\n  sym(\"a\", [2 2]) — matrix of symbols a1_1 …; sym(G) — transfer function G as a rational expression in s",
        |it, a, _| sym_builtin(it, &a),
    );
    it.register("str2sym", "str2sym(\"x^2 + sin(y)\") — parse a string as a symbolic expression", |_, a, _| {
        one(sym_val(str2sym(arg(&a, 0)?.as_str()?)?))
    });
    if it.builtin_help("diff").is_none() {
        it.register(
            "diff",
            "diff(f, x) — derivative of a symbolic expression; diff(f, x, n) — n-th derivative; diff(f, x, y) — mixed partial.\n  diff(v) for a numeric vector — differences v(2:end) - v(1:end-1)",
            |_, a, _| {
                if let Some(Value::Num(m)) = a.first() {
                    crate::arity::at_most("diff of numbers", 2, a.len())?;
                    let k = match a.get(1) {
                        Some(v) => v.as_scalar()? as usize,
                        None => 1,
                    };
                    let mut v = m.data.clone();
                    // each difference is one shorter: past the length nothing is left
                    for _ in 0..k.min(v.len()) {
                        v = v.windows(2).map(|w| w[1] - w[0]).collect();
                    }
                    return Ok(vec![Value::Num(if m.rows == 1 { Matrix::row_vec(v.to_vec()) } else { Matrix::col_vec(v.to_vec()) })]);
                }
                sym_diff(&a)
            },
        );
    }
    it.register(
        "int",
        "int(f) or int(f, x) — antiderivative; int(f, x, a, b) — definite integral.\n  Handles polynomials, rational functions (partial fractions), exp/sin/cos/log of linear arguments,\n  integration by parts for polynomial × exp/sin/cos/log, and substitution; then the Risch algorithm\n  for towers of exp, log, atan, sin, cos and tan (asin, acos and square roots of quadratics through\n  u = sin(t) and Euler substitutions; other radicals of one base, with logarithms for square, cube, fourth and sixth roots (residues of\n  either sign, also at infinity, also in a number field: 1/(x*sqrt(x^3 + 2))), and square roots of several bases, through the algebraic Risch algorithm;\n  one radical of a linear fractional function of x or of exp(c*x) next to exp and log through t = b^(1/n): exp(x^(1/3)), sqrt(exp(x) + 1)),\n  which also proves when there is no elementary antiderivative (exp(x^2), 1/log(x),\n  x^x, sin(x^2), asin(x)/x, atan(x)/x, 1/sqrt(x^3 + 1); with parameters for generic values). Residues of degree\n  three or more give rootsum(p, z, g): g summed over the roots z of p (also in place of floats).",
        |_, a, _| int_builtin(&a),
    );
    it.register(
        "simplify",
        "simplify(f) — simplest equivalent form (cancels fractions, factors, uses sin^2 + cos^2 = 1);\n  simplify(f, 'Steps', n) — search longer, also through exp and sin/cos forms (cosh(x)^2 - sinh(x)^2 → 1);\n  simplify(f, 'IgnoreAnalyticConstraints', true) — treat every symbol as positive (sqrt(x^2) → x, log(a*b) → log(a) + log(b))",
        |_, a, _| simplify_builtin(&a),
    );
    it.register(
        "rewrite",
        "rewrite(f, target) — write f with other functions: 'exp' (trig and hyperbolic as exponentials), 'sincos', 'sin', 'cos',\n  'tan' (half-angle tangents), 'sinhcosh', 'log' (inverse trig as logarithms)",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let target = match a.get(1) {
                Some(Value::Str(s)) => s.to_lowercase(),
                _ => return Err(Error::msg("rewrite(f, target): give the target as text").hint("e.g. rewrite(sin(x), 'exp')")),
            };
            one(map_result(&f, |e| cas::rewrite::rewrite(e, &target))?)
        },
    );
    it.register(
        "combine",
        "combine(f) or combine(f, 'log') — log(a) + 2*log(b) → log(a*b^2) for positive arguments; combine(f, 'sincos') — products of sin/cos as sums;\n  combine(f, 'log', 'IgnoreAnalyticConstraints', true) — combine logs whatever the signs",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let how = match a.get(1) {
                Some(Value::Str(s)) if !s.eq_ignore_ascii_case("IgnoreAnalyticConstraints") => s.to_lowercase(),
                _ => "log".to_string(),
            };
            let ignore = ignore_flag(&a);
            one(map_result(&f, |e| {
                if ignore {
                    cas::rewrite::ignore_analytic(e, || cas::rewrite::combine(e, &how))
                } else {
                    cas::rewrite::combine(e, &how)
                }
            })?)
        },
    );
    it.register("expand", "expand(f) — multiply out products and powers of sums; expands sin/cos of sums", simple("expand", cas::expand));
    it.register(
        "factor",
        "factor(f) — factor a polynomial over the rationals: factor(x^3 - 4*x) gives x*(x - 2)*(x + 2).\n  Rational functions are factored in numerator and denominator; with several variables, common and repeated factors are pulled out.",
        simple("factor", cas::factor),
    );
    it.register("cancel", "cancel(f) — one fraction with common factors cancelled", simple("cancel", cas::cancel));
    it.register("collect", "collect(f, x) — group terms by powers of x: collect(a*x + b*x, x) gives x*(a + b)", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let x = match a.get(1) {
            Some(v) => var_of(v, 1)?,
            None => default_var(&f)?,
        };
        one(sym_val(f.map(|e| cas::collect(e, &x))))
    });
    it.register(
        "coeffs",
        "coeffs(p, x) — non-zero coefficients of a polynomial, lowest power first; [c, t] = coeffs(p, x) also gives the terms.\n  coeffs(p, x, 'All') — all coefficients, highest power first",
        |_, a, n| coeffs_builtin(&a, n),
    );
    it.register("numden", "[n, d] = numden(f) — numerator and denominator after cancelling", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let parts: Vec<(Expr, Expr)> = f.data.iter().map(cas::algebra::cancel_parts).collect();
        let n = SymMatrix::new(f.rows, f.cols, parts.iter().map(|p| p.0.clone()).collect());
        let d = SymMatrix::new(f.rows, f.cols, parts.iter().map(|p| p.1.clone()).collect());
        Ok(vec![sym_val(n), sym_val(d)])
    });
    it.register(
        "subs",
        "subs(f, x, v) — replace x by v (a number, expression or array of values); subs(f, [x y], [1 2]);\n  subs(f) — use the values of workspace variables with the same names",
        |it, a, _| subs_builtin(it, &a),
    );
    it.register(
        "solve",
        "solve(eq, x) — solutions of one equation (eq can be lhs == rhs or an expression equal to 0), as a column.\n  Exact for linear and quadratic equations, polynomials over the rationals up to degree 4 (radicals) and\n  equations like exp(x) == 2; numeric roots for higher-degree polynomials.\n  solve([eq1, eq2], [x y]) — linear systems; [x0, y0] = solve(...) returns each unknown separately.\n  [s, p, c] = solve(eq, x, 'ReturnConditions', true) — with parameters and the conditions on them\n  (sqrt(x) == a needs 0 <= real(a); x^(1/3) == a needs -pi/3 < angle(a) <= pi/3)",
        |_, a, n| solve_builtin(&a, n),
    );
    it.register(
        "taylor",
        "taylor(f, x) — Taylor polynomial around 0 up to x^5; taylor(f, x, a) — around a;\n  taylor(f, x, 'ExpansionPoint', a, 'Order', n) — terms up to (x - a)^(n-1)",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let (x, at, order) = taylor_args(&a, &f)?;
            one(sym_val(map_exprs(&f, |e| cas::taylor(e, &x, &at, order).map_err(err))?))
        },
    );
    it.register("jacobian", "jacobian(F, [x y]) — Jacobian matrix of a vector function F", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = match a.get(1) {
            Some(v) => vars_of(v, 1)?,
            None => symbols_of(&f),
        };
        one(sym_val(f.jacobian(&vars)))
    });
    it.register(
        "gbasis",
        "gbasis(P, [x y], 'MonomialOrder', 'lexicographic') — reduced Gröbner basis of the polynomials P (default order 'degreeInverseLexicographic')",
        |_, a, _| {
            let p = sym_arg(&a, 0)?;
            let mut order = cas::gbasis::Order::GRevLex;
            let mut vars: Option<Vec<Expr>> = None;
            let mut i = 1;
            while i < a.len() {
                if let Ok(name) = a[i].as_str() {
                    if !name.eq_ignore_ascii_case("MonomialOrder") {
                        return Err(Error::msg(format!("gbasis has no option '{name}'")).hint("the option is 'MonomialOrder', 'lexicographic' or 'degreeInverseLexicographic'"));
                    }
                    let v = a.get(i + 1).ok_or_else(|| Error::msg("'MonomialOrder' needs a value"))?.as_str()?;
                    order = match v.to_ascii_lowercase().as_str() {
                        "lexicographic" | "lex" => cas::gbasis::Order::Lex,
                        "degreeinverselexicographic" | "grevlex" => cas::gbasis::Order::GRevLex,
                        _ => return Err(Error::msg(format!("unknown monomial order '{v}'")).hint("use 'lexicographic' or 'degreeInverseLexicographic'")),
                    };
                    i += 2;
                } else {
                    vars = Some(vars_of(&a[i], i)?);
                    i += 1;
                }
            }
            let vars = vars.unwrap_or_else(|| symbols_of(&p));
            let g = cas::gbasis::gbasis(&p.data, &vars, order).map_err(|m| err(format!("gbasis: {m}")).hint("gbasis takes polynomials with exact coefficients in the listed variables"))?;
            let n = g.len();
            one(sym_val(SymMatrix::new(1, n, g)))
        },
    );
    it.register("gradient", "gradient(f, [x y z]) — column of partial derivatives of a scalar f (variables default to f's own)", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = field_vars(&f, &a)?;
        if !f.is_scalar() {
            return Err(Error::msg("gradient takes a scalar expression").hint("for a vector function use jacobian(F, vars)"));
        }
        let n = vars.len();
        let mut g = SymMatrix::new(n, 1, vars.iter().map(|v| cas::simplify(&calculus::diff(&f.data[0], v))).collect());
        g.args = f.args.clone();
        one(sym_val(g))
    });
    it.register("divergence", "divergence(V, [x y z]) — sum of dV_i/dx_i of a vector field", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = field_vars(&f, &a)?;
        if f.numel() != vars.len() {
            return Err(Error::msg(format!("divergence: the field has {} components but there are {} variables", f.numel(), vars.len())));
        }
        let mut d = SymMatrix::scalar(cas::simplify(&Expr::add(f.data.iter().zip(&vars).map(|(c, v)| calculus::diff(c, v)).collect())));
        d.args = f.args.clone();
        one(sym_val(d))
    });
    it.register("curl", "curl(V, [x y z]) — curl of a three-dimensional vector field", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = field_vars(&f, &a)?;
        if f.numel() != 3 || vars.len() != 3 {
            return Err(Error::msg("curl needs a field with three components and three variables").hint("e.g. curl([y; -x; 0], [x y z])"));
        }
        let (v, x) = (&f.data, &vars);
        let d = |i: usize, j: usize| calculus::diff(&v[i], &x[j]);
        let c = [d(2, 1) - d(1, 2), d(0, 2) - d(2, 0), d(1, 0) - d(0, 1)];
        let mut m = SymMatrix::new(3, 1, c.iter().map(cas::simplify).collect());
        m.args = f.args.clone();
        one(sym_val(m))
    });
    it.register("laplacian", "laplacian(f, [x y z]) — sum of second partial derivatives of a scalar f", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = field_vars(&f, &a)?;
        let mut m = f.map(|e| cas::simplify(&Expr::add(vars.iter().map(|v| calculus::diff(&calculus::diff(e, v), v)).collect())));
        m.args = f.args.clone();
        one(sym_val(m))
    });
    it.register("hessian", "hessian(f, [x y]) — matrix of second derivatives of a scalar expression", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let vars = match a.get(1) {
            Some(v) => vars_of(v, 1)?,
            None => symbols_of(&f),
        };
        let g = f.jacobian(&vars).transpose();
        one(sym_val(g.jacobian(&vars)))
    });
    for (name, doc, right) in [
        ("lhs", "lhs(eqn) — the left side of an equation or inequality (an expression is its own left side)", false),
        ("rhs", "rhs(eqn) — the right side of an equation or inequality (0 for an expression)", true),
    ] {
        it.register(name, doc, move |_, a, _| {
            let m = sym_arg(&a, 0)?;
            let side = |e: &Expr| match e.node() {
                Node::Eq(l, r) | Node::Rel(_, l, r) => if right { r.clone() } else { l.clone() },
                _ => if right { Expr::zero() } else { e.clone() },
            };
            one(sym_val(SymMatrix::new(m.rows, m.cols, m.data.iter().map(side).collect())))
        });
    }
    it.register("symvar", "symvar(f) — the symbolic variables in f, sorted by name", |_, a, _| {
        let v = symbols_of(&sym_arg(&a, 0)?);
        let n = v.len();
        one(sym_val(SymMatrix::new(1, n, v)))
    });
    it.register(
        "double",
        "double(x) — numeric value: evaluates a symbolic expression without variables (sym(pi)/2 → 1.5708)",
        |_, a, _| {
            let v = arg(&a, 0)?;
            Ok(vec![match v {
                Value::Sym(m) => to_value(m)?,
                v @ Value::Complex(_) => v.clone(),
                v => Value::Num(match v {
                    // a string is read as a number (MATLAB); characters give their codes
                    Value::Str(s) => Matrix::scalar(s.trim().parse().unwrap_or(f64::NAN)),
                    other => other.to_matrix()?,
                }),
            }])
        },
    );
    it.register(
        "vpa",
        "vpa(f) — evaluate numbers, constants and functions of them to digits() significant digits (32 by default);\n  vpa(f, d) — to d digits: vpa(pi, 50). Exponents stay exact (vpa(x^2/3) = 0.333…*x^2)",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let d = match a.get(1) {
                None => cas::bigfloat::digits(),
                Some(Value::Num(m)) if m.data.len() == 1 && m.data[0] >= 1.0 && m.data[0] <= 100_000.0 => m.data[0] as u32,
                Some(_) => return Err(Error::msg("vpa(f, d): d must be a number of digits between 1 and 100000").hint("e.g. vpa(pi, 50)")),
            };
            one(sym_val(f.map(|e| cas::vpa(e, d))))
        },
    );
    it.register("digits", "digits(d) — set the default precision of vpa to d significant digits; digits() — the current value", |_, a, _| {
        let old = cas::bigfloat::digits();
        match a.first() {
            None => Ok(vec![Value::Num(Matrix::scalar(old as f64))]),
            Some(Value::Num(m)) if m.data.len() == 1 && m.data[0] >= 1.0 && m.data[0] <= 100_000.0 => {
                cas::bigfloat::set_digits(m.data[0] as u32);
                Ok(vec![])
            }
            Some(_) => Err(Error::msg("digits(d): d must be a whole number between 1 and 100000")),
        }
    });
    it.register(
        "matlabFunction",
        "matlabFunction(f) — a numeric function handle @(x, y, ...) computing f element-wise (variables in alphabetical order);\n  matlabFunction(f, 'Vars', [t x]) — choose the argument order;\n  matlabFunction([f g]) — both in one function, which computes their shared parts once",
        |_, a, _| matlab_function(&a),
    );
    it.register("sym2poly", "sym2poly(p) — numeric coefficients of a polynomial, highest power first", |_, a, _| {
        let f = expr_arg(&a, 0)?;
        let x = default_var(&SymMatrix::scalar(f.clone())).unwrap_or_else(|_| Expr::sym("x"));
        Ok(vec![Value::Num(Matrix::row_vec(poly_coeffs_desc(&f, &x)?))])
    });
    it.register("poly2sym", "poly2sym(c, x) — polynomial with coefficients c (highest power first) in x (default x)", |_, a, _| {
        let c = sym_arg(&a, 0)?;
        let x = match a.get(1) {
            Some(v) => var_of(v, 1)?,
            None => Expr::sym("x"),
        };
        let n = c.numel();
        one(scalar_val(Expr::add(c.data.iter().enumerate().map(|(i, k)| k * &x.powi((n - 1 - i) as i128)).collect())))
    });
    it.register("isAlways", "isAlways(eq) — true if the equation holds identically (after simplification)", |_, a, _| {
        one(Value::boolean(is_true(&sym_arg(&a, 0)?)))
    });
}

// ------------------------------------------------------------------ phase 4.2: functions, limits, transforms, ODEs, assumptions

fn is_name(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

const ATTRIBUTES: &[&str] = &["real", "positive", "negative", "nonnegative", "integer", "rational", "complex", "clear"];

/// `syms x y`, `syms x positive`, `syms y(t)`.
fn syms_builtin(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let words: Vec<&str> = a.iter().map(|v| v.as_str()).collect::<Result<Vec<_>>>().map_err(|_| Error::msg("syms takes variable names").hint("write syms x y, or x = sym(\"x\")"))?;
    let attrs: Vec<&str> = words.iter().copied().filter(|w| ATTRIBUTES.contains(w)).collect();
    for w in words.iter().copied().filter(|w| !ATTRIBUTES.contains(w)) {
        if let Some((f, rest)) = w.split_once('(') {
            // a symbolic function y(t): its variable becomes a symbol too
            let inner = rest.strip_suffix(')').ok_or_else(|| Error::msg(format!("`{w}` is not a valid function declaration")))?;
            let vars: Vec<&str> = inner.split(',').map(|v| v.trim()).collect();
            if !is_name(f) || vars.iter().any(|v| !is_name(v)) {
                return Err(Error::msg(format!("`{w}` is not a valid function declaration")).hint("e.g. syms y(t)"));
            }
            if vars.len() > 1 {
                // f(x, y): an unknown function of several variables
                let xs: Vec<Expr> = vars.iter().map(|v| Expr::sym(v)).collect();
                for (v, x) in vars.iter().zip(&xs) {
                    if it.get_var(v).is_none() {
                        it.set_var(v, scalar_val(x.clone()));
                    }
                }
                let mut m = SymMatrix::scalar(Expr::pfun(f, xs.clone(), vec![0; xs.len()]));
                m.args = xs;
                it.set_var(f, sym_val(m));
                continue;
            }
            let t = Expr::sym(vars[0]);
            if it.get_var(vars[0]).is_none() {
                it.set_var(vars[0], scalar_val(t.clone()));
            }
            let mut m = SymMatrix::scalar(Expr::ufun(f, t.clone(), 0));
            m.args = vec![t];
            it.set_var(f, sym_val(m));
            continue;
        }
        if !is_name(w) {
            return Err(Error::msg(format!("`{w}` is not a valid variable name")));
        }
        // `syms x` clears earlier assumptions on x, as in MATLAB
        cas::assume::clear(w);
        for at in &attrs {
            if *at != "complex" {
                cas::assume::assume_attribute(w, at).map_err(err)?;
            }
        }
        it.set_var(w, scalar_val(Expr::sym(w)));
    }
    Ok(vec![])
}

/// `f(args)` for a symbolic function value: substitute the arguments.
pub fn call_symfun(f: &SymMatrix, vals: &[Value]) -> Result<Value> {
    if vals.len() != f.args.len() {
        return Err(Error::msg(format!("this symbolic function takes {} argument(s)", f.args.len())));
    }
    let mut pairs = Vec::new();
    for (x, v) in f.args.iter().zip(vals) {
        let m = to_sym(v)?;
        if !m.is_scalar() {
            // f([1 2 3]) evaluates element-wise
            if f.args.len() == 1 && f.is_scalar() {
                return Ok(sym_val(m.map(|e| cas::subs(&f.data[0], x, e))));
            }
            return Err(Error::msg("give one value per argument"));
        }
        pairs.push((x.clone(), m.data[0].clone()));
    }
    Ok(sym_val(SymMatrix::new(f.rows, f.cols, f.data.iter().map(|e| cas::subs_many(e, &pairs)).collect())))
}

/// `f(x) = expr` with `x` a symbolic variable defines a symbolic function.
pub fn symfun_def(vars: Vec<Value>, rhs: &Value) -> Option<Result<Value>> {
    let mut args = Vec::new();
    for v in &vars {
        match v {
            Value::Sym(m) if m.is_scalar() && m.args.is_empty() && m.data[0].as_sym().is_some() => args.push(m.data[0].clone()),
            _ => return None,
        }
    }
    Some(to_sym(rhs).map(|mut m| {
        m.args = args;
        sym_val(m)
    }))
}

fn named_var(name: &str, f: &SymMatrix, fallback: impl FnOnce() -> Result<Expr>) -> Result<Expr> {
    let v = Expr::sym(name);
    if symbols_of(f).contains(&v) {
        Ok(v)
    } else {
        fallback()
    }
}

/// The variable for a transform: `t` (or `n`) if present, otherwise the default variable.
fn transform_vars(a: &[Value], f: &SymMatrix, from: &str, to: &str, alt_to: &str) -> Result<(Expr, Expr)> {
    let (x, y) = match a.len() {
        1 => {
            let x = named_var(from, f, || default_var(f).or_else(|_| Ok(Expr::sym(from))))?;
            let y = if x.as_sym() == Some(to) { Expr::sym(alt_to) } else { Expr::sym(to) };
            (x, y)
        }
        2 => {
            let y = var_of(&a[1], 1)?;
            let x = named_var(from, f, || default_var(f).or_else(|_| Ok(Expr::sym(from))))?;
            (x, y)
        }
        _ => (var_of(&a[1], 1)?, var_of(&a[2], 2)?),
    };
    Ok((x, y))
}

fn map_result(m: &SymMatrix, f: impl Fn(&Expr) -> std::result::Result<Expr, String>) -> Result<Value> {
    let data = m.data.iter().map(&f).collect::<std::result::Result<Vec<_>, String>>().map_err(err)?;
    Ok(sym_val(SymMatrix::new(m.rows, m.cols, data)))
}

fn sys_or_sym(it: &mut Interpreter, v: &Value) -> Result<SymMatrix> {
    match v {
        Value::Sys(_) => Ok(SymMatrix::scalar(tf_to_sym(it, v)?)),
        _ => to_sym(v),
    }
}

fn limit_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let f = sym_arg(a, 0)?;
    let mut rest: Vec<&Value> = a.iter().skip(1).collect();
    let mut dir = cas::Dir::Both;
    if let Some(Value::Str(s)) = rest.last() {
        dir = match s.to_ascii_lowercase().as_str() {
            "left" => cas::Dir::Left,
            "right" => cas::Dir::Right,
            _ => return Err(Error::msg(format!("unknown direction '{s}'")).hint("use 'left' or 'right'")),
        };
        rest.pop();
    }
    let (x, at) = match rest.as_slice() {
        [] => (default_var(&f)?, Expr::zero()),
        [p] => (default_var(&f)?, to_sym(p)?.data.first().cloned().ok_or_else(|| Error::msg("empty limit point"))?),
        [_, _, _, ..] => return Err(Error::msg("use limit(f, x, a) or limit(f, x, a, 'left')")),
        [v, p] => (var_of(v, 1)?, to_sym(p)?.data.first().cloned().ok_or_else(|| Error::msg("empty limit point"))?),
    };
    one(map_result(&f, |e| cas::limit(e, &x, &at, dir))?)
}

/// Split dsolve arguments into equations (with y(t)) and conditions (with y(t0)).
fn dsolve_builtin(a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let mut eqs = Vec::new();
    let mut conds = Vec::new();
    for v in a {
        let m = to_sym(v)?;
        for e in m.data {
            let mut is_eq = false;
            e.map(&mut |n: &Expr| {
                if let Node::Ufun(_, arg, _) = n.node() {
                    if arg.as_sym().is_some() {
                        is_eq = true;
                    }
                }
                n.clone()
            });
            if is_eq {
                eqs.push(e);
            } else {
                conds.push(e);
            }
        }
    }
    let sols = cas::dsolve(&eqs, &conds).map_err(|m| {
        let hint = if m.contains("conditions") {
            "check the conditions: drop or change one, or leave them out to see the general solution"
        } else {
            "declare the unknown with syms y(t) and write derivatives as diff(y, t)"
        };
        err(format!("dsolve: {m}")).hint(hint)
    })?;
    if sols.len() == 1 {
        let v = &sols[0].values;
        return one(sym_val(SymMatrix::new(v.len(), 1, v.clone())));
    }
    if nargout > 1 {
        return Ok(sols.iter().map(|s| scalar_val(s.values[0].clone())).collect());
    }
    // one output for a system: a struct with a field per unknown
    let names: Vec<Expr> = sols.iter().map(|s| Expr::sym(&s.name)).collect();
    one(unknowns_struct(&names, sols.iter().map(|s| scalar_val(s.values[0].clone())).collect()))
}

fn assume_builtin(a: &[Value], replace: bool) -> Result<Vec<Value>> {
    match a {
        [c] => {
            let m = to_sym(c)?;
            for e in &m.data {
                if replace {
                    // assume(x > 0) replaces earlier assumptions on x
                    if let Node::Rel(_, l, r) = e.node() {
                        for s in l.symbols().into_iter().chain(r.symbols()) {
                            cas::assume::clear(s.as_sym().unwrap());
                        }
                    }
                }
                cas::assume::assume_relation(e, false).map_err(err)?;
            }
            Ok(vec![])
        }
        [x, Value::Str(attr)] => {
            let m = to_sym(x)?;
            for e in &m.data {
                let name = e.as_sym().ok_or_else(|| Error::msg("assume(x, 'attribute') needs a symbolic variable"))?;
                if replace {
                    cas::assume::clear(name);
                }
                if attr != "complex" {
                    cas::assume::assume_attribute(name, attr).map_err(|m| err(m).hint("use 'real', 'positive', 'negative', 'nonnegative', 'integer' or 'clear'"))?;
                }
            }
            Ok(vec![])
        }
        _ => Err(Error::msg("use assume(x > 0) or assume(x, 'positive')")),
    }
}

fn assumptions_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let only: Option<Vec<Expr>> = match a.first() {
        Some(v) => Some(symbols_of(&to_sym(v)?)),
        None => None,
    };
    // conditions read better as text than as parsed expressions
    let mut texts = Vec::new();
    for (name, p) in cas::assume::list() {
        if only.as_ref().is_some_and(|o| !o.contains(&Expr::sym(&name))) {
            continue;
        }
        texts.extend(p.describe(&name));
    }
    let data: Vec<Expr> = texts
        .iter()
        .map(|t| match t.split_once(' ') {
            Some((a, rest)) => {
                let (op, b) = rest.split_once(' ').unwrap_or((rest, ""));
                let cmp = match op {
                    "<" => Some(Cmp::Lt),
                    "<=" => Some(Cmp::Le),
                    "~=" => Some(Cmp::Ne),
                    _ => None,
                };
                let side = |s: &str| s.parse::<i128>().map(Expr::int).unwrap_or_else(|_| Expr::sym(s));
                match cmp {
                    Some(c) => Expr::relation(c, side(a), side(b)),
                    None => Expr::sym(t),
                }
            }
            None => Expr::sym(t),
        })
        .collect();
    one(sym_val(SymMatrix::new(1, data.len(), data)))
}

/// Element-wise numeric or symbolic step/delta functions.
fn step_like(name: &'static str, f: Func, num: fn(f64) -> f64) -> impl Fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>> {
    move |_, a, _| match arg(&a, 0)? {
        Value::Num(m) | Value::Bool(m) => Ok(vec![Value::Num(m.map(num))]),
        v => {
            let m = to_sym(v).map_err(|e| Error { message: format!("{name}: {}", e.message), ..e })?;
            one(sym_val(m.map(|e| Expr::fun(f, e.clone()))))
        }
    }
}

fn register_phase2(it: &mut Interpreter) {
    it.register(
        "limit",
        "limit(f, x, a) — limit of f as x → a (a may be Inf or -Inf); limit(f, x, a, 'left') / 'right' — one-sided;\n  limit(f, a) and limit(f) use the default variable (and a = 0). A two-sided limit whose sides differ is NaN.",
        |_, a, _| limit_builtin(&a),
    );
    it.register(
        "symsum",
        "symsum(f, n, a, b) — the sum of f for n = a, a+1, …, b: exact for integer bounds up to 10000 terms apart;\n  closed forms for polynomial × geometric terms, rational terms (telescoping, or with harmonic numbers),\n  hypergeometric terms by Gosper's algorithm (factorial, nchoosek, c^n; also to Inf),\n  definite binomial sums by Zeilberger's algorithm (sum of nchoosek(n, k)^2 for k = 0..n is nchoosek(2n, n);
  answers made of several such terms through recurrences solved by Hyper: sum of nchoosek(n, k)/(k + 1) is (2^(n+1) - 1)/(n + 1);
  each closed form is checked at the first values of n, and a value that differs there is added with kroneckerDelta:
  sum of (-1)^k*nchoosek(n, k) for k = 0..n is kroneckerDelta(n)),
  p(n)·c^n/n! and 1/n^(2m) to Inf;\n  otherwise (b = Inf, or symbolic bounds) an unevaluated sum that differentiates term by term and that double adds up numerically.\n  symsum(f, a, b) sums over the default variable.",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let (n, lo, hi) = match a.len() {
                3 => (default_var(&f)?, expr_arg(&a, 1)?, expr_arg(&a, 2)?),
                4 => (var_of(&a[1], 1)?, expr_arg(&a, 2)?, expr_arg(&a, 3)?),
                _ => return Err(Error::msg("use symsum(f, n, a, b)")),
            };
            one(map_result(&f, |e| cas::sum::symsum(e, &n, &lo, &hi))?)
        },
    );
    it.register(
        "harmonic",
        "harmonic(n) — the harmonic number 1 + 1/2 + … + 1/n, element-wise: exact for symbolic whole numbers,\n  harmonic(n) kept for a symbol (symsum(1/k, k, 1, n) gives it), psi(x + 1) + γ for real x.",
        |_, a, _| match arg(&a, 0)? {
            Value::Num(m) | Value::Bool(m) => Ok(vec![Value::Num(m.map(|x| cas::eval::harmonic(x).unwrap_or(f64::NAN)))]),
            v => {
                let m = to_sym(v).map_err(|e| Error { message: format!("harmonic: {}", e.message), ..e })?;
                one(sym_val(m.map(cas::special::harmonic)))
            }
        },
    );
    it.register(
        "laplace",
        "laplace(f) — Laplace transform of f(t) as a function of s; laplace(f, s) or laplace(f, t, s) name the variables.\n  Polynomials, exp, sin, cos, sinh, cosh and their products, heaviside(t - a), dirac(t - a), and derivatives of y(t).",
        |_, a, _| {
            let f = sym_arg(&a, 0)?;
            let (t, s) = transform_vars(&a, &f, "t", "s", "z")?;
            one(map_result(&f, |e| cas::laplace(e, &t, &s))?)
        },
    );
    it.register(
        "ilaplace",
        "ilaplace(F) — inverse Laplace transform of F(s) as a function of t (partial fractions over exact poles; e^(-a s) gives steps);\n  ilaplace(G) for a transfer function G gives its impulse response; ilaplace(G/s) its step response",
        |it, a, _| {
            let f = sys_or_sym(it, arg(&a, 0)?)?;
            let (s, t) = transform_vars(&a, &f, "s", "t", "x")?;
            one(map_result(&f, |e| cas::ilaplace(e, &s, &t))?)
        },
    );
    it.register("ztrans", "ztrans(f) — Z transform of f(n) as a function of z; ztrans(f, z) or ztrans(f, n, z) name the variables", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let (n, z) = transform_vars(&a, &f, "n", "z", "w")?;
        one(map_result(&f, |e| cas::ztrans(e, &n, &z))?)
    });
    it.register(
        "iztrans",
        "iztrans(F) — inverse Z transform of F(z) as a function of n (for n ≥ 0); iztrans(Gd) for a discrete transfer function",
        |it, a, _| {
            let f = sys_or_sym(it, arg(&a, 0)?)?;
            let (z, n) = transform_vars(&a, &f, "z", "n", "k")?;
            one(map_result(&f, |e| cas::iztrans(e, &z, &n))?)
        },
    );
    it.register("partfrac", "partfrac(f, x) — partial fraction decomposition over the rationals", |_, a, _| {
        let f = sym_arg(&a, 0)?;
        let x = match a.get(1) {
            Some(v) => var_of(v, 1)?,
            None => default_var(&f)?,
        };
        one(map_result(&f, |e| cas::partfrac(e, &x))?)
    });
    it.register(
        "dsolve",
        "dsolve(eq) or dsolve(eq, cond1, cond2, …) — solve an ordinary differential equation for y(t):\n  syms y(t); dsolve(diff(y, t, 2) + 3*diff(y, t) + 2*y == 0, y(0) == 1, subs(diff(y, t), t, 0) == 0)\n  Linear equations with constant coefficients (any order), first-order linear and separable equations,\n  and linear systems with constant coefficients ([x, y] = dsolve(eq1, eq2, …)). Constants are C1, C2, …",
        |_, a, n| dsolve_builtin(&a, n),
    );
    it.register(
        "pdsolve",
        "pdsolve(eq) — separate the variables of a linear PDE for u(x, t) with constant coefficients, second order in x\n  and without mixed derivatives (heat, wave, Laplace equations): syms u(x, t) k; pdsolve(diff(u, t) == k*diff(u, x, 2))\n  gives X(x)·T(t) with the separation constant lambda and constants C1, C2, …\n  [u, params, conds] = pdsolve(eq, u(0, t) == 0, u(L, t) == 0) — with zero values (or zero x-derivatives,\n  subs(diff(u, x), x, 0) == 0) at both ends: the n-th mode, its parameter n and the conditions on n\n  pdsolve(eq, u(0, t) == 0, u(L, t) == 0, u(x, 0) == f(x)) — also an initial condition (for the wave equation a second one,\n  subs(diff(u, t), t, 0) == g(x)): the whole solution, a finite sum of modes or a Fourier series symsum(…, n, 1, Inf)",
        |_, a, n| {
            let mut eqs = Vec::new();
            for v in &a {
                eqs.extend(to_sym(v)?.data);
            }
            let Some((eq, bcs)) = eqs.split_first() else { return Err(err("pdsolve needs an equation".into())) };
            let s = cas::pde::pdsolve(eq, bcs).map_err(|m| err(format!("pdsolve: {m}")).hint("declare the unknown with syms u(x, t) and write derivatives as diff(u, x, 2)"))?;
            if n >= 2 {
                let np = s.parameters.len();
                let mut out = vec![scalar_val(s.value), sym_val(SymMatrix::new(1, np, s.parameters))];
                if n >= 3 {
                    out.push(sym_val(SymMatrix::new(s.conditions.len(), 1, s.conditions)));
                }
                return Ok(out);
            }
            one(scalar_val(s.value))
        },
    );
    it.register(
        "assume",
        "assume(x > 0) — set an assumption (replacing earlier ones on x); assume(x, 'positive'), 'real', 'integer', 'clear'.\n  simplify uses them: with x > 0, sqrt(x^2) is x and log(x^2) is 2*log(x); solve drops solutions that break them",
        |_, a, _| assume_builtin(&a, true),
    );
    it.register("assumeAlso", "assumeAlso(x < 5) — add an assumption, keeping earlier ones", |_, a, _| assume_builtin(&a, false));
    it.register("assumptions", "assumptions() — the current assumptions; assumptions(x) — those on x", |_, a, _| assumptions_builtin(&a));
    it.register(
        "heaviside",
        "heaviside(x) — unit step: 0 for x < 0, 1/2 at 0, 1 for x > 0 (numeric or symbolic)",
        step_like("heaviside", Func::Heaviside, |x| if x > 0.0 { 1.0 } else if x < 0.0 { 0.0 } else { 0.5 }),
    );
    let dirac0 = step_like("dirac", Func::Dirac, |x| if x == 0.0 { f64::INFINITY } else { 0.0 });
    it.register(
        "dirac",
        "dirac(x) — Dirac delta: Inf at 0, otherwise 0 (numeric); symbolic dirac(t - a) for laplace and int;\n  dirac(n, x) — its n-th derivative",
        move |it, a, n| {
            if a.len() != 2 {
                return dirac0(it, a, n);
            }
            let k = match &a[0] {
                Value::Num(m) if m.data.len() == 1 && m.data[0] >= 0.0 && m.data[0].fract() == 0.0 => m.data[0] as u32,
                _ => return Err(Error::msg("dirac(n, x): n must be a nonnegative integer").hint("e.g. dirac(1, t) is the derivative of dirac(t)")),
            };
            match &a[1] {
                Value::Num(m) => Ok(vec![Value::Num(m.map(|x| if x == 0.0 { f64::INFINITY } else { 0.0 }))]),
                v => one(sym_val(to_sym(v)?.map(|e| if k == 0 { Expr::fun(Func::Dirac, e.clone()) } else { Expr::ufun("dirac", e.clone(), k) }))),
            }
        },
    );
    it.register(
        "erf",
        "erf(x) — error function 2/sqrt(pi)·∫₀ˣ exp(-t²) dt (numeric or symbolic); erfc(x) = 1 - erf(x)",
        step_like("erf", Func::Erf, cas::eval::erf),
    );
    it.register(
        "sinint",
        "sinint(x) — sine integral Si(x) = ∫₀ˣ sin(t)/t dt (numeric or symbolic)",
        step_like("sinint", Func::SinInt, cas::special::sinint),
    );
    it.register(
        "cosint",
        "cosint(x) — cosine integral Ci(x) = γ + log(x) + ∫₀ˣ (cos(t) − 1)/t dt, for x > 0 (numeric or symbolic)",
        step_like("cosint", Func::CosInt, cas::special::cosint),
    );
    it.register("erfc", "erfc(x) — complementary error function 1 - erf(x), accurate also where it is tiny (numeric or symbolic)", |_, a, _| match arg(&a, 0)? {
        Value::Num(m) | Value::Bool(m) => Ok(vec![Value::Num(m.map(cas::eval::erfc))]),
        v => one(sym_val(to_sym(v)?.map(|e| Expr::one() - Expr::fun(Func::Erf, e.clone())))),
    });
    it.register("kroneckerDelta", "kroneckerDelta(m) or kroneckerDelta(m, n) — 1 when m == n (or m == 0), otherwise 0", |_, a, _| {
        let v = match a.as_slice() {
            [m] => m.clone(),
            [m, n] => match (m, n) {
                (Value::Num(p), Value::Num(q)) => Value::Num(p.zip(q, "kroneckerDelta", |x, y| x - y)?),
                _ => binary_sym(BinOp::Sub, m, n)?,
            },
            _ => return Err(Error::msg("use kroneckerDelta(m) or kroneckerDelta(m, n)")),
        };
        match &v {
            Value::Num(m) => Ok(vec![Value::Num(m.map(|x| if x == 0.0 { 1.0 } else { 0.0 }))]),
            _ => one(sym_val(to_sym(&v)?.map(|e| Expr::fun(Func::KroneckerDelta, e.clone())))),
        }
    });
}

/// `besselj(nu, x)` and its kin with a symbolic argument (the numeric builtins in
/// `stats::special` hand these over).
pub fn bessel_sym(name: &str, a: &[Value]) -> Result<Vec<Value>> {
    if a.len() != 2 {
        return Err(Error::msg(format!("{name}(nu, x) takes two arguments")));
    }
    let (nu, x) = (to_sym(&a[0])?, to_sym(&a[1])?);
    let m = nu.zip(&x, |n, u| cas::special::bessel(name, n.clone(), u.clone())).map_err(|e| Error::msg(format!("{name}: {e}")))?;
    one(sym_val(m))
}

/// `factorial(n)` and `nchoosek(n, k)` of symbolic numbers: exact, element-wise.
pub fn combinatorial_sym(name: &str, a: &[Value]) -> Result<Vec<Value>> {
    let err = |m: String| Error::msg(format!("{name}: {m}"));
    let m = match (name, a) {
        ("factorial", [n]) => {
            let n = to_sym(n)?;
            let data = n.data.iter().map(cas::special::factorial).collect::<std::result::Result<Vec<_>, _>>().map_err(err)?;
            SymMatrix::new(n.rows, n.cols, data)
        }
        ("nchoosek", [n, k]) => {
            let (n, k) = (to_sym(n)?, to_sym(k)?);
            if !n.is_scalar() || !k.is_scalar() {
                return Err(Error::msg("nchoosek of symbolic numbers takes two scalars"));
            }
            SymMatrix::scalar(cas::special::nchoosek(n.get(0, 0), k.get(0, 0)).map_err(err)?)
        }
        _ => return Err(Error::msg(format!("{name}: wrong number of arguments"))),
    };
    one(sym_val(m))
}

/// The numeric Bessel functions, for numera-sym's own evaluation.
fn bessel_numeric(name: &str, nu: f64, x: f64) -> f64 {
    use crate::stats::special as s;
    match name {
        "besselj" => s::besselj(nu, x),
        "bessely" => s::bessely(nu, x),
        "besseli" => s::besseli(nu, x),
        "besselk" => s::besselk(nu, x),
        _ => f64::NAN,
    }
}
