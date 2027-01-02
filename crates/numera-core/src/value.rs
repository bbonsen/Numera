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
    Anon {
        params: Vec<String>,
        body: Rc<Expr>,
        captured: Rc<HashMap<String, Value>>,
        /// The body in a form that runs faster (functions from `matlabFunction`).
        tape: Option<Rc<crate::tape::Tape>>,
    },
}

/// A runtime value. Numeric and logical data are both `Num` (logical = 0/1),
/// matching m-script semantics.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(Matrix),
    /// Logical array (result of comparisons); used for mask indexing.
    Bool(Matrix),
    /// A string scalar (`"abc"`): one element, however long the text.
    Str(String),
    /// A character row vector (`'abc'`): 1×n, one element per character, as in MATLAB.
    Char(String),
    /// A character matrix with several rows (`['ab'; 'cd']`, `char('a', 'bcd')`), as
    /// character codes. One-row character arrays are always [`Value::Char`]; build either
    /// with [`char_value`].
    CharMat(Matrix),
    /// String array (`["a" "b"]`, `string(...)`); a 1×1 one is a plain `Str`.
    Strs(Rc<crate::strings::StrArray>),
    Func(Rc<Function>),
    /// LTI system (transfer function, zero-pole-gain or state space).
    Sys(Rc<crate::control::Lti>),
    /// Table of named numeric or text columns (`readtable`, `table`).
    Table(Rc<crate::data::Table>),
    /// Symbolic expression, or a matrix of them (`syms x`, `sym("x")`).
    Sym(Rc<numera_sym::SymMatrix>),
    /// Struct array (`s.a = 1`, `struct("a", 1)`); a plain struct is 1×1.
    Struct(Rc<crate::containers::StructArray>),
    /// Cell array (`{1, "two", [3 4]}`).
    Cell(Rc<crate::containers::CellArray>),
    /// Handle object (`containers.Map`, `inputParser`): copies share one object.
    Handle(Rc<std::cell::RefCell<crate::handles::Handle>>),
    /// Complex array (`3 + 4i`); always has a non-zero imaginary part somewhere.
    Complex(Rc<crate::complex::ComplexMatrix>),
    /// Datetimes or durations (`datetime("2024-03-01")`, `hours(2)`), in seconds.
    Time(Rc<crate::time::TimeArray>),
    /// Integer (`int8` … `uint64`) or `single` array.
    Typed(Rc<crate::numtype::TypedArray>),
    /// Real sparse matrix (`sparse`, `speye`, `spdiags`), compressed sparse columns.
    Sparse(Rc<crate::sparse::SparseMatrix>),
    /// Complex sparse matrix: real and imaginary parts as sparse matrices (a non-zero imaginary part somewhere).
    SparseComplex(Rc<crate::sparse::complex::ComplexSparse>),
    /// Real array with a physical unit (`90 * unit("km/h")`), see [`crate::units`].
    Quantity(Rc<crate::units::Quantity>),
}

/// Text from character codes (codes that are not characters become `?`).
pub fn codes_text(codes: &[f64]) -> String {
    codes.iter().map(|&c| char::from_u32(c as u32).unwrap_or('?')).collect()
}

/// The rows of a character matrix as text.
pub fn char_rows(m: &Matrix) -> Vec<String> {
    (0..m.rows).map(|r| codes_text(&(0..m.cols).map(|c| m.get(r, c)).collect::<Vec<_>>())).collect()
}

/// A char value from character codes: one row (or empty) is a [`Value::Char`], anything
/// else a [`Value::CharMat`].
pub fn char_value(m: &Matrix) -> Value {
    if m.rows == 1 || m.is_empty() && m.rows == 0 {
        Value::Char(codes_text(&m.data))
    } else {
        Value::CharMat(m.clone())
    }
}

/// Rows of text padded with spaces to one width, as a char value (`char('a', 'bcd')`).
pub fn char_padded(rows: &[String]) -> Value {
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
    let mut m = Matrix::zeros(rows.len(), w);
    for (r, row) in rows.iter().enumerate() {
        let codes: Vec<char> = row.chars().chain(std::iter::repeat(' ')).take(w).collect();
        for (c, ch) in codes.into_iter().enumerate() {
            m.set(r, c, ch as u32 as f64);
        }
    }
    if rows.is_empty() {
        return Value::Char(String::new());
    }
    char_value(&m)
}

fn handle_as_number(v: &Value) -> Error {
    Error::msg(format!("Cannot use a {} as a number", v.type_name())).hint("read its entries or properties, e.g. m(key) or m.Count")
}

/// The character codes of a text, as a row (`double('ab')` is `[97 98]`).
pub fn char_codes(s: &str) -> Matrix {
    if s.is_empty() {
        return Matrix::empty();
    }
    Matrix::row_vec(s.chars().map(|c| c as u32 as f64).collect())
}

impl Value {
    /// The text of a string scalar or a character row.
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::Char(s) => Some(s),
            _ => None,
        }
    }
    pub fn scalar(v: f64) -> Value {
        Value::Num(Matrix::scalar(v))
    }
    pub fn boolean(b: bool) -> Value {
        Value::Bool(Matrix::scalar(if b { 1.0 } else { 0.0 }))
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Num(_) | Value::Complex(_) => "double",
            Value::Bool(_) => "logical",
            Value::Str(_) | Value::Strs(_) => "string",
            Value::Char(_) | Value::CharMat(_) => "char",
            Value::Func(_) => "function_handle",
            Value::Sys(s) => s.type_name(),
            Value::Table(t) => t.kind(),
            Value::Sym(_) => "sym",
            Value::Struct(_) => "struct",
            Value::Handle(h) => h.borrow().class(),
            Value::Cell(_) => "cell",
            Value::Time(t) => t.kind.name(),
            Value::Typed(t) => t.class.name(),
            Value::Sparse(_) | Value::SparseComplex(_) => "double",
            Value::Quantity(_) => "quantity",
        }
    }
    /// Numeric view. Strings convert to their character codes, as in MATLAB.
    pub fn to_matrix(&self) -> Result<Matrix> {
        match self {
            Value::Num(m) | Value::Bool(m) => Ok(m.clone()),
            Value::Typed(t) => Ok(t.m.clone()),
            Value::Sparse(s) => Ok(s.dense().clone()),
            Value::Str(s) | Value::Char(s) => Ok(char_codes(s)),
            Value::CharMat(m) => Ok(m.clone()),
            Value::Strs(_) => Err(crate::strings::not_a_number()),
            Value::Handle(_) => Err(handle_as_number(self)),
            Value::Func(_) => Err(Error::msg("Cannot use a function handle as a number").hint("call it with arguments, e.g. f(1)")),
            Value::Sys(_) => Err(sys_as_number()),
            Value::Table(_) => Err(table_as_number()),
            Value::Sym(m) => crate::symbolic::to_matrix(m),
            Value::Struct(_) | Value::Cell(_) => Err(container_as_number(self)),
            Value::Complex(_) | Value::SparseComplex(_) => Err(complex_as_real()),
            Value::Time(t) => Err(crate::time::not_a_number(t.kind)),
            // a dimensionless quantity (an angle) is its SI value
            Value::Quantity(q) if q.unit.dims() == [0; 7] => Ok(q.si_value()),
            Value::Quantity(q) => Err(crate::units::not_a_number(q)),
        }
    }
    pub fn as_matrix(&self) -> Result<&Matrix> {
        match self {
            Value::Num(m) | Value::Bool(m) => Ok(m),
            Value::Typed(t) => Ok(&t.m),
            Value::Sparse(s) => Ok(s.dense()),
            Value::Str(_) | Value::Strs(_) | Value::Char(_) | Value::CharMat(_) => Err(Error::msg(format!("Expected a number or matrix, got a {}", self.type_name()))),
            Value::Handle(_) => Err(handle_as_number(self)),
            Value::Func(_) => Err(Error::msg("Expected a number or matrix, got a function handle")),
            Value::Sys(_) => Err(sys_as_number()),
            Value::Table(_) => Err(table_as_number()),
            Value::Sym(_) => Err(Error::msg("Expected a number or matrix, got a symbolic expression")
                .hint("convert with double(f), or substitute values with subs(f, x, 2)")),
            Value::Struct(_) | Value::Cell(_) => Err(container_as_number(self)),
            Value::Complex(_) | Value::SparseComplex(_) => Err(complex_as_real()),
            Value::Time(t) => Err(crate::time::not_a_number(t.kind)),
            Value::Quantity(q) => Err(crate::units::not_a_number(q)),
        }
    }
    pub fn as_scalar(&self) -> Result<f64> {
        self.as_matrix()?
            .as_scalar()
            .ok_or_else(|| Error::msg("Expected a scalar value"))
    }
    pub fn as_str(&self) -> Result<&str> {
        match self {
            Value::Str(s) | Value::Char(s) => Ok(s),
            Value::Strs(a) => Err(crate::strings::not_one_string(a)),
            _ => Err(Error::msg("Expected a string")),
        }
    }
    /// Truthiness: non-empty and all elements non-zero.
    pub fn is_true(&self) -> bool {
        match self {
            Value::Num(m) | Value::Bool(m) => !m.is_empty() && m.data.iter().all(|&x| x != 0.0),
            Value::Typed(t) => !t.m.is_empty() && t.m.data.iter().all(|&x| x != 0.0),
            Value::Sparse(s) => s.rows * s.cols > 0 && s.nnz() == s.rows * s.cols,
            Value::SparseComplex(z) => z.rows() * z.cols() > 0 && z.nnz() == z.rows() * z.cols(),
            Value::Str(s) => !s.is_empty(),
            Value::Char(s) => !s.is_empty() && !s.contains('\0'),
            Value::CharMat(m) => !m.is_empty() && m.data.iter().all(|&c| c != 0.0),
            Value::Handle(_) => true,
            Value::Strs(a) => !a.data.is_empty() && a.data.iter().all(|s| !s.is_empty()),
            Value::Func(_) | Value::Sys(_) | Value::Table(_) | Value::Struct(_) => true,
            Value::Cell(c) => c.numel() > 0,
            Value::Complex(z) => z.numel() > 0 && z.re.data.iter().zip(&z.im.data).all(|(&r, &i)| r != 0.0 || i != 0.0),
            Value::Sym(m) => crate::symbolic::is_true(m),
            Value::Time(t) => !t.secs.is_empty() && t.secs.data.iter().all(|&x| x != 0.0),
            Value::Quantity(q) => !q.value.is_empty() && q.value.data.iter().all(|&x| x != 0.0),
        }
    }
    /// The full shape (at least two sizes); `size` gives the 2-D view.
    pub fn dims(&self) -> Vec<usize> {
        match self {
            Value::Num(m) | Value::Bool(m) => m.dims(),
            Value::Typed(t) => t.m.dims(),
            Value::Complex(z) => z.re.dims(),
            Value::Cell(c) => c.dims(),
            Value::Struct(s) => s.dims(),
            v => {
                let (r, c) = v.size();
                vec![r, c]
            }
        }
    }
    pub fn size(&self) -> (usize, usize) {
        match self {
            Value::Num(m) | Value::Bool(m) => (m.rows, m.cols),
            Value::Typed(t) => (t.m.rows, t.m.cols),
            Value::Sparse(s) => (s.rows, s.cols),
            Value::SparseComplex(z) => (z.rows(), z.cols()),
            Value::Str(_) => (1, 1),
            // MATLAB: a map is Count×1, so isempty and length count its entries
            Value::Handle(h) => match &*h.borrow() {
                crate::handles::Handle::Map(m) => (m.entries.len(), 1),
                crate::handles::Handle::Object(o) => o.0.size(),
                _ => (1, 1),
            },
            Value::Char(s) if s.is_empty() => (0, 0),
            Value::Char(s) => (1, s.chars().count()),
            Value::CharMat(m) => (m.rows, m.cols),
            Value::Strs(a) => (a.rows, a.cols),
            Value::Func(_) => (1, 1),
            Value::Sys(s) => s.io(),
            Value::Table(t) => (t.nrows(), t.width()),
            Value::Sym(m) => (m.rows, m.cols),
            Value::Struct(s) => (s.rows, s.cols),
            Value::Cell(c) => (c.rows, c.cols),
            Value::Complex(z) => z.size(),
            Value::Time(t) => (t.secs.rows, t.secs.cols),
            Value::Quantity(q) => (q.value.rows, q.value.cols),
        }
    }

    /// Render as `name = value` the way the REPL shows it.
    pub fn display(&self, name: &str) -> String {
        match self {
            Value::Str(s) if crate::strings::is_missing(s) => format!("{name} = <missing>\n"),
            Value::Str(s) | Value::Char(s) => format!("{name} = {s}\n"),
            // Octave's layout: the rows under the name, between blank lines
            Value::CharMat(m) => format!("{name} =\n\n{}\n", char_rows(m).iter().map(|r| format!("{r}\n")).collect::<String>()),
            Value::Strs(a) => crate::strings::display(a, name),
            Value::Handle(h) => crate::handles::display(&h.borrow(), name),
            Value::Func(f) => format!("{name} = {}\n", f.describe()),
            Value::Sys(s) => s.display(name),
            Value::Table(t) => t.display(name),
            Value::Sym(m) => crate::symbolic::display(m, name),
            Value::Struct(s) => crate::containers::display_struct(s, name),
            Value::Cell(c) => crate::containers::display_cell(c, name),
            Value::Complex(z) => crate::complex::display(z, name),
            Value::Time(t) => crate::time::display(t, name),
            Value::Quantity(q) => crate::units::display(q, name),
            Value::Typed(t) => crate::numtype::display(t, name),
            Value::Sparse(s) => crate::sparse::display(s, name),
            Value::SparseComplex(z) => crate::sparse::complex::display(z, name),
            Value::Num(m) | Value::Bool(m) if m.is_nd() && !m.is_empty() => crate::nd::display_pages(m, name, display_num),
            Value::Num(m) | Value::Bool(m) if m.is_empty() => format!("{name} = []({})\n", m.dims().iter().map(usize::to_string).collect::<Vec<_>>().join("×")),
            Value::Num(m) | Value::Bool(m) if m.is_scalar() => format!("{name} = {}\n", display_num(m.data[0])),
            Value::Num(m) | Value::Bool(m) => format!("{name} =\n\n{}\n", format_matrix(m)),
        }
    }
}

fn complex_as_real() -> Error {
    Error::msg("Expected a real number, got a complex one").hint("take a real part with real(z), imag(z) or abs(z)")
}

fn container_as_number(v: &Value) -> Error {
    match v {
        Value::Cell(_) => Error::msg("Cannot use a cell array as a number").hint("take an element out with braces: c{1}"),
        _ => Error::msg("Cannot use a struct as a number").hint("take a field out with s.name"),
    }
}

fn table_as_number() -> Error {
    Error::msg("Cannot use a table as a number")
        .hint("take a column with T.name, or all numeric columns with table2array(T)")
}

fn sys_as_number() -> Error {
    Error::msg("Cannot use a system (tf, zpk or ss) as a number")
        .hint("get numbers out with tfdata, ssdata, dcgain or pole; combine systems with * + - / and feedback")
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

/// How numbers are shown (`format long`, `format shortG`, …): see [`display_num`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NumFormat {
    /// 5 significant digits (the default)
    #[default]
    Short,
    /// 16 significant digits
    Long,
    /// up to 5 significant digits, fixed or exponent, whichever is shorter
    ShortG,
    /// up to 15 significant digits, fixed or exponent, whichever is shorter
    LongG,
    /// 5 significant digits as an exponent
    ShortE,
    /// 16 significant digits as an exponent
    LongE,
}

impl NumFormat {
    pub fn parse(s: &str) -> Option<NumFormat> {
        Some(match s.to_ascii_lowercase().as_str() {
            "short" => NumFormat::Short,
            "long" => NumFormat::Long,
            "shortg" => NumFormat::ShortG,
            "longg" => NumFormat::LongG,
            "shorte" => NumFormat::ShortE,
            "longe" => NumFormat::LongE,
            _ => return None,
        })
    }
}

thread_local! {
    static FORMAT: std::cell::Cell<NumFormat> = const { std::cell::Cell::new(NumFormat::Short) };
}

/// Set how displayed numbers look (the `format` command).
pub fn set_num_format(f: NumFormat) {
    FORMAT.with(|c| c.set(f));
}

pub fn num_format() -> NumFormat {
    FORMAT.with(|c| c.get())
}

/// A number as `1.5e+03`: C's exponent with a sign and two digits at least.
fn c_exp(x: f64, decimals: usize) -> String {
    let s = format!("{x:.decimals$e}");
    match s.split_once('e') {
        Some((m, e)) => {
            let (sign, digits) = if let Some(d) = e.strip_prefix('-') { ('-', d) } else { ('+', e) };
            format!("{m}e{sign}{digits:0>2}")
        }
        None => s,
    }
}

/// C's `%g` with `p` significant digits: fixed or exponent by the exponent of the rounded
/// value (fixed when it is from -4 to p - 1), trailing zeros removed.
pub(crate) fn g_format(x: f64, p: usize) -> String {
    if !x.is_finite() {
        return if x.is_nan() { "NaN".into() } else if x > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    let p = p.max(1);
    let trim = |m: &str| if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.').to_string() } else { m.to_string() };
    let e = c_exp(x, p - 1);
    let (m, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let x_exp: i32 = exp.parse().unwrap_or(0);
    if x_exp < -4 || x_exp >= p as i32 {
        format!("{}e{exp}", trim(m))
    } else {
        trim(&format!("{x:.*}", (p as i32 - 1 - x_exp) as usize))
    }
}

/// A number as values are displayed, in the current [`NumFormat`]. Whole numbers show
/// as they are in every format.
pub fn display_num(x: f64) -> String {
    let f = num_format();
    if f == NumFormat::Short || !x.is_finite() || (x == x.trunc() && x.abs() < 1e15) {
        return fmt_num(x);
    }
    match f {
        NumFormat::Long if (1e-4..1e5).contains(&x.abs()) => {
            let exp = x.abs().log10().floor() as i32;
            format!("{x:.*}", (15 - exp).max(0) as usize)
        }
        NumFormat::Long | NumFormat::LongE => c_exp(x, 15),
        NumFormat::ShortE => c_exp(x, 4),
        NumFormat::ShortG => g_format(x, 5),
        NumFormat::LongG => g_format(x, 15),
        NumFormat::Short => unreachable!(),
    }
}

pub fn format_matrix(m: &Matrix) -> String {
    let cells: Vec<String> = m.data.iter().map(|&x| display_num(x)).collect();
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
