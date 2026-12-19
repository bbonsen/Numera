use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::ast::Expr;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

/// A callable value: `@sin` or `@(x) x.^2`.
#[derive(Debug, PartialEq)]
pub enum Function {
    Named(String),
    Anon { params: Vec<String>, body: Rc<Expr>, captured: HashMap<String, Value> },
}

/// A runtime value. Numeric and logical data are both `Num` (logical = 0/1),
/// matching m-script semantics.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(Matrix),
    /// Logical array (result of comparisons); used for mask indexing.
    Bool(Matrix),
    Str(String),
    Func(Rc<Function>),
}

impl Value {
    pub fn scalar(v: f64) -> Value {
        Value::Num(Matrix::scalar(v))
    }
    pub fn boolean(b: bool) -> Value {
        Value::Bool(Matrix::scalar(if b { 1.0 } else { 0.0 }))
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Num(_) => "double",
            Value::Bool(_) => "logical",
            Value::Str(_) => "string",
            Value::Func(_) => "function_handle",
        }
    }
    /// Numeric view. Strings convert to their character codes, as in MATLAB.
    pub fn to_matrix(&self) -> Result<Matrix> {
        match self {
            Value::Num(m) | Value::Bool(m) => Ok(m.clone()),
            Value::Str(s) => Ok(Matrix::row_vec(s.chars().map(|c| c as u32 as f64).collect())),
            Value::Func(_) => Err(Error::msg("Cannot use a function handle as a number").hint("call it with arguments, e.g. f(1)")),
        }
    }
    pub fn as_matrix(&self) -> Result<&Matrix> {
        match self {
            Value::Num(m) | Value::Bool(m) => Ok(m),
            Value::Str(_) => Err(Error::msg("Expected a number or matrix, got a string")),
            Value::Func(_) => Err(Error::msg("Expected a number or matrix, got a function handle")),
        }
    }
    pub fn as_scalar(&self) -> Result<f64> {
        self.as_matrix()?
            .as_scalar()
            .ok_or_else(|| Error::msg("Expected a scalar value"))
    }
    pub fn as_str(&self) -> Result<&str> {
        match self {
            Value::Str(s) => Ok(s),
            _ => Err(Error::msg("Expected a string")),
        }
    }
    /// Truthiness: non-empty and all elements non-zero.
    pub fn is_true(&self) -> bool {
        match self {
            Value::Num(m) | Value::Bool(m) => !m.is_empty() && m.data.iter().all(|&x| x != 0.0),
            Value::Str(s) => !s.is_empty(),
            Value::Func(_) => true,
        }
    }
    pub fn size(&self) -> (usize, usize) {
        match self {
            Value::Num(m) | Value::Bool(m) => (m.rows, m.cols),
            Value::Str(s) => (1, s.chars().count()),
            Value::Func(_) => (1, 1),
        }
    }

    /// Render as `name = value` the way the REPL shows it.
    pub fn display(&self, name: &str) -> String {
        match self {
            Value::Str(s) => format!("{name} = {s}\n"),
            Value::Func(f) => format!("{name} = {}\n", f.describe()),
            Value::Num(m) | Value::Bool(m) if m.is_empty() => format!("{name} = [](0×0)\n"),
            Value::Num(m) | Value::Bool(m) if m.is_scalar() => format!("{name} = {}\n", fmt_num(m.data[0])),
            Value::Num(m) | Value::Bool(m) => format!("{name} =\n\n{}\n", format_matrix(m)),
        }
    }
}

pub fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Inf".into() } else { "-Inf".into() }
    } else if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else if x.abs() >= 1e5 || x.abs() < 1e-4 {
        format!("{x:.4e}")
    } else {
        format!("{x:.4}")
    }
}

pub fn format_matrix(m: &Matrix) -> String {
    let cells: Vec<String> = m.data.iter().map(|&x| fmt_num(x)).collect();
    let width = cells.iter().map(|s| s.len()).max().unwrap_or(1);
    let mut out = String::new();
    for r in 0..m.rows {
        for c in 0..m.cols {
            let _ = write!(out, "   {:>width$}", cells[c * m.rows + r]);
        }
        out.push('\n');
    }
    out
}

impl Function {
    pub fn describe(&self) -> String {
        match self {
            Function::Named(n) => format!("@{n}"),
            Function::Anon { params, .. } => format!("@({}) <anonymous>", params.join(", ")),
        }
    }
}
