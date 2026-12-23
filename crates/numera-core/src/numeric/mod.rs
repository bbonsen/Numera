//! Everyday numerics of m-script: polynomial fitting and algebra, interpolation and
//! numerical integration (`polyfit`, `interp1`, `spline`, `integral`, …).
//!
//! Each submodule registers its builtins; [`register`] runs after the standard library
//! and before the complex-number extensions, which wrap some of these (`polyval`).

pub(crate) mod interp1d;
mod interpn;
mod poly;
pub(crate) mod quad;

use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use crate::Interpreter;
use std::rc::Rc;

pub fn register(it: &mut Interpreter) {
    poly::register(it);
    interp1d::register(it);
    interpn::register(it);
    quad::register(it);
}

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}
fn mat(a: &[Value], i: usize) -> Result<Matrix> {
    arg(a, i)?.to_matrix()
}
fn num(m: Matrix) -> Result<Vec<Value>> {
    Ok(vec![Value::Num(m)])
}

/// A function argument: a handle, or the name of a function as text.
fn func_arg(a: &[Value], i: usize, what: &str) -> Result<Rc<Function>> {
    match arg(a, i)? {
        Value::Func(f) => Ok(f.clone()),
        Value::Str(n) | Value::Char(n) => Ok(Rc::new(Function::Named(n.clone()))),
        v => Err(Error::msg(format!("{what} must be a function handle, got a {}", v.type_name())).hint("for example @(x) x.^2")),
    }
}

/// Call `f` and return its first output.
fn call1(it: &mut Interpreter, f: &Function, args: Vec<Value>) -> Result<Value> {
    it.call_function(f, args, 1)?.into_iter().next().ok_or_else(|| Error::msg("the function returned nothing"))
}

/// A row vector shaped like `like` (row or column) holding `data`.
fn shaped_like(like: &Matrix, data: Vec<f64>) -> Matrix {
    if like.cols == 1 && like.rows > 1 { Matrix::col_vec(data) } else { Matrix::row_vec(data) }
}
