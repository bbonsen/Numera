//! Struct arrays and cell arrays.
//!
//! Both are stored column-major like [`Matrix`]: element (r, c) is at `c * rows + r`.
//! A plain struct `s.a = 1` is a 1×1 struct array.

use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::{fmt_num, Value};
use std::fmt::Write;
use std::rc::Rc;

/// A struct array: every element has the same field names, in order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StructArray {
    pub rows: usize,
    pub cols: usize,
    pub fields: Vec<String>,
    /// `elems[k][f]` is field `fields[f]` of element `k`.
    pub elems: Vec<Vec<Value>>,
    /// The full shape of an array with more than two dimensions (empty otherwise); `cols`
    /// is then the product of the sizes after the first, as for [`Matrix`].
    pub nd: Vec<usize>,
    /// The class of an object of a value class (`classdef`); None for a plain struct.
    pub class: Option<Rc<str>>,
}

/// A cell array: a matrix of arbitrary values.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CellArray {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<Value>,
    /// The full shape of an array with more than two dimensions (empty otherwise); `cols`
    /// is then the product of the sizes after the first, as for [`Matrix`].
    pub nd: Vec<usize>,
}

/// The empty matrix `[]`, used to fill new cells and fields.
pub fn empty() -> Value {
    Value::Num(Matrix::empty())
}

/// The 2-D view of a shape: rows, the product of the other sizes, and the full shape when
/// it has more than two dimensions (trailing 1s dropped), as [`Matrix`] keeps it.
pub fn shape_of(dims: &[usize]) -> (usize, usize, Vec<usize>) {
    let mut d = dims.to_vec();
    while d.len() > 2 && d[d.len() - 1] == 1 {
        d.pop();
    }
    match d.len() {
        0 => (1, 1, Vec::new()),
        1 => (d[0], 1, Vec::new()),
        2 => (d[0], d[1], Vec::new()),
        _ => (d[0], d[1..].iter().product(), d),
    }
}

/// `1×2×3` for a shape.
pub fn dims_text(dims: &[usize]) -> String {
    dims.iter().map(usize::to_string).collect::<Vec<_>>().join("×")
}

/// The elements of an r×c column-major array, transposed.
fn transpose_elems<T: Clone>(rows: usize, cols: usize, data: &[T]) -> Vec<T> {
    (0..rows).flat_map(|r| (0..cols).map(move |c| data[c * rows + r].clone())).collect()
}

impl CellArray {
    /// A cell array of any shape.
    pub fn nd(dims: &[usize], data: Vec<Value>) -> CellArray {
        let (rows, cols, nd) = shape_of(dims);
        debug_assert_eq!(rows * cols, data.len());
        CellArray { nd, rows, cols, data }
    }
    /// The full shape (at least two sizes).
    pub fn dims(&self) -> Vec<usize> {
        if self.nd.is_empty() { vec![self.rows, self.cols] } else { self.nd.clone() }
    }
    /// The transpose (`c'` and `c.'` are the same for a cell array: no element is conjugated).
    pub fn transpose(&self) -> CellArray {
        CellArray { nd: Vec::new(), rows: self.cols, cols: self.rows, data: transpose_elems(self.rows, self.cols, &self.data) }
    }
}

impl StructArray {
    /// The full shape (at least two sizes).
    pub fn dims(&self) -> Vec<usize> {
        if self.nd.is_empty() { vec![self.rows, self.cols] } else { self.nd.clone() }
    }
    /// The same elements in the shape `dims`.
    pub fn with_dims(mut self, dims: &[usize]) -> StructArray {
        (self.rows, self.cols, self.nd) = shape_of(dims);
        self
    }
    /// The transpose of a struct array.
    pub fn transpose(&self) -> StructArray {
        StructArray { nd: Vec::new(), class: self.class.clone(), rows: self.cols, cols: self.rows, fields: self.fields.clone(), elems: transpose_elems(self.rows, self.cols, &self.elems) }
    }

    /// A 1×1 struct with the given fields.
    pub fn scalar(fields: Vec<(String, Value)>) -> StructArray {
        let (names, vals) = fields.into_iter().unzip();
        StructArray { nd: Vec::new(), class: None, rows: 1, cols: 1, fields: names, elems: vec![vals] }
    }
    pub fn numel(&self) -> usize {
        self.elems.len()
    }
    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f == name)
    }
    /// Field `name` of element `k`.
    pub fn get(&self, k: usize, name: &str) -> Option<&Value> {
        self.field_index(name).map(|f| &self.elems[k][f])
    }
    /// Set field `name` of element `k`, adding the field (as `[]` elsewhere) if needed.
    pub fn set(&mut self, k: usize, name: &str, v: Value) {
        let f = match self.field_index(name) {
            Some(f) => f,
            None => {
                self.fields.push(name.to_string());
                for e in &mut self.elems {
                    e.push(empty());
                }
                self.fields.len() - 1
            }
        };
        self.elems[k][f] = v;
    }
    /// Element `k` as a 1×1 struct.
    pub fn element(&self, k: usize) -> StructArray {
        StructArray { nd: Vec::new(), class: self.class.clone(), rows: 1, cols: 1, fields: self.fields.clone(), elems: vec![self.elems[k].clone()] }
    }
    /// An element with every field `[]`.
    pub fn blank(&self) -> Vec<Value> {
        vec![empty(); self.fields.len()]
    }
    pub fn remove_field(&mut self, name: &str) -> bool {
        match self.field_index(name) {
            Some(f) => {
                self.fields.remove(f);
                for e in &mut self.elems {
                    e.remove(f);
                }
                true
            }
            None => false,
        }
    }
    /// Error for a missing field, suggesting the closest existing name.
    pub fn no_field(&self, name: &str) -> Error {
        let e = Error::msg(format!("No field `{name}` in this struct"));
        if self.fields.is_empty() {
            return e.hint("the struct has no fields yet; set one with s.name = value");
        }
        e.hint(format!("its fields are: {}", self.fields.join(", ")))
    }
}

impl CellArray {
    pub fn new(rows: usize, cols: usize, data: Vec<Value>) -> CellArray {
        debug_assert_eq!(rows * cols, data.len());
        CellArray { nd: Vec::new(), rows, cols, data }
    }
    pub fn filled(rows: usize, cols: usize) -> CellArray {
        CellArray::new(rows, cols, vec![empty(); rows * cols])
    }
    pub fn row(data: Vec<Value>) -> CellArray {
        CellArray::new(1, data.len(), data)
    }
    pub fn column(data: Vec<Value>) -> CellArray {
        CellArray::new(data.len(), 1, data)
    }
    pub fn numel(&self) -> usize {
        self.data.len()
    }
    pub fn get(&self, r: usize, c: usize) -> &Value {
        &self.data[c * self.rows + r]
    }
    /// The strings in a cell array of strings (`{"a", "b"}`), or None.
    pub fn strings(&self) -> Option<Vec<&str>> {
        self.data.iter().map(|v| v.text()).collect()
    }
}

pub fn cell_val(c: CellArray) -> Value {
    Value::Cell(Rc::new(c))
}

pub fn struct_val(s: StructArray) -> Value {
    Value::Struct(Rc::new(s))
}

/// One-line summary of a value inside a struct or cell display: `5`, `"abc"`,
/// `[1 2 3]`, `[3×3 double]`, `[1×1 struct]`, `{1×2 cell}`.
pub fn summary(v: &Value) -> String {
    match v {
        Value::Num(m) | Value::Bool(m) => {
            let kind = if matches!(v, Value::Bool(_)) { "logical" } else { "double" };
            if m.is_empty() {
                "[]".into()
            } else if m.is_scalar() {
                fmt_num(m.data[0])
            } else if m.rows == 1 && m.cols <= 8 {
                format!("[{}]", m.data.iter().map(|&x| fmt_num(x)).collect::<Vec<_>>().join(" "))
            } else {
                format!("[{}×{} {kind}]", m.rows, m.cols)
            }
        }
        Value::Str(s) => format!("\"{s}\""),
        Value::Char(s) => format!("'{s}'"),
        Value::Struct(s) => format!("[{} struct]", dims_text(&s.dims())),
        Value::Cell(c) => format!("{{{} cell}}", dims_text(&c.dims())),
        Value::Func(f) => f.describe(),
        Value::Complex(z) if z.numel() == 1 => crate::complex::fmt_complex(z.re.data[0], z.im.data[0]),
        other => {
            let (r, c) = other.size();
            format!("[{r}×{c} {}]", other.type_name())
        }
    }
}

pub fn display_struct(s: &StructArray, name: &str) -> String {
    if let Some(class) = &s.class {
        return crate::classes::object_text(name, class, s);
    }
    let mut out = format!("{name} =\n");
    if s.numel() != 1 {
        let _ = writeln!(out, "  {} struct array with fields:", dims_text(&s.dims()));
        for f in &s.fields {
            let _ = writeln!(out, "    {f}");
        }
        return out;
    }
    if s.fields.is_empty() {
        out.push_str("  struct with no fields\n");
        return out;
    }
    out.push_str("  struct with fields:\n");
    let w = s.fields.iter().map(|f| f.chars().count()).max().unwrap_or(0);
    for (f, v) in s.fields.iter().zip(&s.elems[0]) {
        let _ = writeln!(out, "    {f:>w$}: {}", summary(v));
    }
    out
}

pub fn display_cell(c: &CellArray, name: &str) -> String {
    if c.numel() == 0 {
        return format!("{name} = {{}}({})\n", dims_text(&c.dims()));
    }
    if !c.nd.is_empty() {
        // one page at a time, as Octave shows N-D arrays: name(:,:,k)
        let d = c.dims();
        let page = d[0] * d[1];
        let mut out = format!("{name} =\n  {} cell array\n\n", dims_text(&d));
        for (k, chunk) in c.data.chunks(page.max(1)).enumerate() {
            let mut sub = Vec::new();
            let mut rest = k;
            for &n in &d[2..] {
                sub.push((rest % n + 1).to_string());
                rest /= n;
            }
            let shown = display_cell(&CellArray::new(d[0], d[1], chunk.to_vec()), &format!("{name}(:,:,{})", sub.join(",")));
            out.push_str(&shown);
            out.push('\n');
        }
        return out;
    }
    let cells: Vec<String> = c.data.iter().map(|v| if matches!(v, Value::Cell(_)) { summary(v) } else { format!("{{{}}}", summary(v)) }).collect();
    let mut widths = vec![0; c.cols];
    for col in 0..c.cols {
        for r in 0..c.rows {
            widths[col] = widths[col].max(cells[col * c.rows + r].chars().count());
        }
    }
    let mut out = format!("{name} =\n  {}×{} cell array\n", c.rows, c.cols);
    for r in 0..c.rows {
        for (col, w) in widths.iter().enumerate() {
            let _ = write!(out, "    {:<w$}", cells[col * c.rows + r]);
        }
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        out.push('\n');
    }
    out
}

/// Positions `1..=n` in the shape of a container, so container indexing can reuse
/// numeric indexing: index this matrix, then pick the elements it names.
pub fn index_matrix(rows: usize, cols: usize) -> Matrix {
    Matrix::new(rows, cols, (1..=rows * cols).map(|i| i as f64).collect())
}

/// [`index_matrix`] in any shape.
pub fn index_matrix_nd(dims: &[usize]) -> Matrix {
    let n: usize = dims.iter().product();
    Matrix::nd(dims, (1..=n).map(|i| i as f64).collect())
}

/// Concatenate blocks given as `(rows, cols, column-major data)`: blocks in a row side by
/// side, rows of blocks on top of each other. Empty blocks are skipped, as in `[[] 1 2]`.
pub fn cat2d<T: Clone>(rows: Vec<Vec<(usize, usize, Vec<T>)>>) -> Result<(usize, usize, Vec<T>)> {
    let mut stacked: Vec<(usize, usize, Vec<T>)> = Vec::new();
    for row in rows {
        let blocks: Vec<_> = row.into_iter().filter(|b| !b.2.is_empty()).collect();
        let Some(first) = blocks.first() else { continue };
        let r = first.0;
        if let Some(bad) = blocks.iter().find(|b| b.0 != r) {
            return Err(Error::msg(format!("Horizontal concatenation: row counts differ ({r} vs {})", bad.0)));
        }
        let cols = blocks.iter().map(|b| b.1).sum();
        let data = blocks.into_iter().flat_map(|b| b.2).collect();
        stacked.push((r, cols, data));
    }
    let Some(first) = stacked.first() else { return Ok((0, 0, Vec::new())) };
    let c = first.1;
    if stacked.iter().any(|b| b.1 != c) {
        return Err(Error::msg("Vertical concatenation: column counts differ").hint("each row must have the same number of elements"));
    }
    let rows: usize = stacked.iter().map(|b| b.0).sum();
    let mut data = Vec::with_capacity(rows * c);
    for col in 0..c {
        for b in &stacked {
            data.extend_from_slice(&b.2[col * b.0..(col + 1) * b.0]);
        }
    }
    Ok((rows, c, data))
}

/// `[a, b; c, d]` where some values are cell or struct arrays.
pub fn concat(rows: Vec<Vec<Value>>) -> Result<Value> {
    // handle objects join as arrays of handles
    if rows.iter().flatten().any(crate::classes::is_user_handle) {
        let rows = rows.into_iter().map(|r| r.into_iter().map(crate::classes::handle_form).collect()).collect();
        return concat(rows).map(crate::classes::from_handle_form);
    }
    let is_empty_num = |v: &Value| matches!(v, Value::Num(m) if m.is_empty());
    if rows.iter().flatten().any(|v| matches!(v, Value::Cell(_))) {
        let blocks = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .filter(|v| !is_empty_num(v))
                    .map(|v| match v {
                        Value::Cell(c) => (c.rows, c.cols, c.data.clone()),
                        v => (1, 1, vec![v]),
                    })
                    .collect()
            })
            .collect();
        let (r, c, data) = cat2d(blocks)?;
        return Ok(cell_val(CellArray::new(r, c, data)));
    }
    let mut fields: Vec<String> = Vec::new();
    // objects of a value class join only objects of the same class: [p1, p2]
    let class = rows.iter().flatten().find_map(|v| match v {
        Value::Struct(s) => Some(s.class.clone()),
        _ => None,
    });
    let class = class.flatten();
    for v in rows.iter().flatten() {
        match v {
            Value::Struct(s) => {
                if s.class != class {
                    let name = |c: &Option<Rc<str>>| c.as_deref().map_or("struct".to_string(), |c| format!("{c} object"));
                    return Err(Error::msg(format!("Cannot concatenate a {} with a {}", name(&class), name(&s.class))));
                }
                for f in &s.fields {
                    if !fields.contains(f) {
                        fields.push(f.clone());
                    }
                }
            }
            v if is_empty_num(v) => {}
            v => return Err(Error::msg(format!("Cannot concatenate a struct with a {}", v.type_name()))),
        }
    }
    let blocks = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .filter_map(|v| match v {
                    Value::Struct(s) => {
                        let elems = (0..s.numel()).map(|k| fields.iter().map(|f| s.get(k, f).cloned().unwrap_or_else(empty)).collect()).collect();
                        Some((s.rows, s.cols, elems))
                    }
                    _ => None,
                })
                .collect()
        })
        .collect();
    let (r, c, elems) = cat2d::<Vec<Value>>(blocks)?;
    Ok(struct_val(StructArray { nd: Vec::new(), class, rows: r, cols: c, fields, elems }))
}

/// Structural equality for `isequal`: numbers compare by value (so `true` equals 1),
/// structs ignore field order.
pub fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Num(x) | Value::Bool(x), Value::Num(y) | Value::Bool(y)) => x.rows == y.rows && x.cols == y.cols && x.data == y.data,
        // the class does not matter: isequal(int8(1), 1) is true
        (Value::Typed(_), Value::Num(_) | Value::Bool(_) | Value::Typed(_)) | (Value::Num(_) | Value::Bool(_), Value::Typed(_)) => {
            let (x, y) = (a.as_matrix().unwrap(), b.as_matrix().unwrap());
            if x.dims() != y.dims() {
                return false;
            }
            // int64/uint64 beyond 2^53 compare exactly
            if let (Value::Typed(p), Value::Typed(q)) = (a, b) {
                if (p.exact.is_some() || q.exact.is_some()) && p.class.is_int() && q.class.is_int() {
                    return (0..x.data.len()).all(|k| p.exact_at(k) == q.exact_at(k));
                }
            }
            x.data == y.data
        }
        (Value::Str(x) | Value::Char(x), Value::Str(y) | Value::Char(y)) => x == y,
        (Value::Complex(x), Value::Complex(y)) => x == y,
        (Value::Cell(x), Value::Cell(y)) => x.rows == y.rows && x.cols == y.cols && x.data.iter().zip(&y.data).all(|(p, q)| values_equal(p, q)),
        (Value::Struct(x), Value::Struct(y)) => {
            x.rows == y.rows
                && x.cols == y.cols
                && x.fields.len() == y.fields.len()
                && x.fields.iter().all(|f| y.field_index(f).is_some())
                && (0..x.numel()).all(|k| x.fields.iter().all(|f| values_equal(x.get(k, f).unwrap(), y.get(k, f).unwrap())))
        }
        _ => a == b,
    }
}

// ---------------- builtins ----------------

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn struct_arg(a: &[Value], i: usize) -> Result<&StructArray> {
    match arg(a, i)? {
        Value::Struct(s) => Ok(s),
        v => Err(Error::msg(format!("expected a struct, got a {}", v.type_name()))),
    }
}

fn cell_arg(a: &[Value], i: usize) -> Result<&CellArray> {
    match arg(a, i)? {
        Value::Cell(c) => Ok(c),
        v => Err(Error::msg(format!("expected a cell array, got a {}", v.type_name())).hint("make one with braces: {1, 2, 3}")),
    }
}

/// A field name argument: a string.
fn name_arg(a: &[Value], i: usize) -> Result<&str> {
    match arg(a, i)? {
        Value::Str(s) | Value::Char(s) => Ok(s),
        v => Err(Error::msg(format!("a field name must be a string, got a {}", v.type_name()))),
    }
}

/// Split trailing `"UniformOutput", false` style options off a cellfun/arrayfun argument list.
fn uniform_option(a: &mut Vec<Value>) -> Result<bool> {
    const NAMES: &[&str] = &["UniformOutput"];
    let (positional, opts) = crate::options::positional_and_options(a, 2, NAMES)?;
    *a = positional;
    Ok(opts.flag("UniformOutput", true))
}

/// Shared body of cellfun and arrayfun: call `f` on element k of every input.
fn map_elements(
    it: &mut Interpreter,
    f: &Value,
    shape: &[usize],
    n: usize,
    nargout: usize,
    uniform: bool,
    elem: &dyn Fn(usize) -> Vec<Value>,
) -> Result<Vec<Value>> {
    let nout = nargout.max(1);
    let mut outs: Vec<Vec<Value>> = vec![Vec::with_capacity(n); nout];
    for k in 0..n {
        let r = match f {
            Value::Func(func) => it.call_function(func, elem(k).into_iter().map(crate::classes::from_handle_form).collect(), nout)?,
            Value::Str(name) | Value::Char(name) => it.call_named(name, elem(k).into_iter().map(crate::classes::from_handle_form).collect(), nout)?,
            v => return Err(Error::msg(format!("the first argument must be a function handle, got a {}", v.type_name())).hint("e.g. cellfun(@numel, c)")),
        };
        if r.len() < nout {
            return Err(Error::msg(format!("the function returned {} values for element {}, but {nout} are needed", r.len(), k + 1)));
        }
        for (o, v) in outs.iter_mut().zip(r) {
            o.push(v);
        }
    }
    outs.into_iter()
        .map(|vals| {
            if !uniform {
                return Ok(cell_val(CellArray::nd(shape, vals)));
            }
            // 1×1 structs with the same fields make a struct array, as in MATLAB
            if let Some(Value::Struct(first)) = vals.first() {
                if vals.iter().all(|v| matches!(v, Value::Struct(s) if s.numel() == 1)) {
                    let fields = first.fields.clone();
                    let mut elems = Vec::with_capacity(vals.len());
                    for (k, v) in vals.iter().enumerate() {
                        let Value::Struct(s) = v else { unreachable!() };
                        elems.push(same_fields(&fields, s, 0).ok_or_else(|| Error::msg(format!("element {} gave a struct with other fields than element 1", k + 1)))?);
                    }
                    return Ok(struct_val(StructArray { nd: Vec::new(), class: None, rows: 0, cols: 0, fields, elems }.with_dims(shape)));
                }
            }
            let all_bool = !vals.is_empty() && vals.iter().all(|v| matches!(v, Value::Bool(_)));
            let mut data = Vec::with_capacity(vals.len());
            for (k, v) in vals.iter().enumerate() {
                match v {
                    Value::Num(m) | Value::Bool(m) if m.is_scalar() => data.push(m.data[0]),
                    _ => {
                        return Err(Error::msg(format!("element {} gave a {} instead of one number", k + 1, v.type_name()))
                            .hint("pass \"UniformOutput\", false to collect the results in a cell array"))
                    }
                }
            }
            let m = Matrix::nd(shape, data);
            Ok(if all_bool { Value::Bool(m) } else { Value::Num(m) })
        })
        .collect()
}

use crate::interp::Interpreter;

pub fn register(it: &mut Interpreter) {
    it.register(
        "struct",
        "s = struct(\"a\", 1, \"b\", \"text\") — a struct with fields a and b; struct() has no fields.\n  A cell value makes a struct array: struct(\"x\", {1, 2}) is 1×2.",
        |_, a, _| {
            // struct([]): a 0×0 struct array with no fields
            if let [Value::Num(m)] = a.as_slice() {
                if m.is_empty() {
                    return Ok(vec![struct_val(StructArray::default())]);
                }
            }
            if a.len() % 2 != 0 {
                return Err(Error::msg("struct needs name, value pairs").hint("e.g. struct(\"a\", 1, \"b\", 2)"));
            }
            // a cell value spreads over the elements; every cell must have the same size
            let mut shape: Option<Vec<usize>> = None;
            for v in a.iter().skip(1).step_by(2) {
                if let Value::Cell(c) = v {
                    if c.numel() != 1 {
                        match &shape {
                            Some(s) if *s != c.dims() => return Err(Error::msg("the cell values given to struct must all have the same size")),
                            _ => shape = Some(c.dims()),
                        }
                    }
                }
            }
            let (rows, cols, nd) = shape_of(&shape.unwrap_or(vec![1, 1]));
            let mut fields = Vec::new();
            for k in (0..a.len()).step_by(2) {
                fields.push(name_arg(&a, k)?.to_string());
            }
            let elems = (0..rows * cols)
                .map(|e| {
                    a.iter()
                        .skip(1)
                        .step_by(2)
                        .map(|v| match v {
                            Value::Cell(c) if c.numel() == 1 => c.data[0].clone(),
                            Value::Cell(c) => c.data[e].clone(),
                            v => v.clone(),
                        })
                        .collect()
                })
                .collect();
            Ok(vec![struct_val(StructArray { nd, class: None, rows, cols, fields, elems })])
        },
    );
    it.register("fieldnames", "fieldnames(s) — the field names of a struct, as a cell column", |_, a, _| {
        let s = struct_arg(&a, 0)?;
        Ok(vec![cell_val(CellArray::column(s.fields.iter().map(|f| Value::Char(f.clone())).collect()))])
    });
    it.register("isfield", "isfield(s, \"name\") — true if s has that field; isfield(s, {\"a\", \"b\"}) checks each", |_, a, _| {
        let has = |name: &Value| matches!((arg(&a, 0), name), (Ok(Value::Struct(s)), Value::Str(n)) if s.field_index(n).is_some());
        match arg(&a, 1)? {
            Value::Cell(c) => Ok(vec![Value::Bool(Matrix::new(c.rows, c.cols, c.data.iter().map(|n| has(n) as u8 as f64).collect()))]),
            n => Ok(vec![Value::boolean(has(n))]),
        }
    });
    it.register("rmfield", "rmfield(s, \"name\") — s without that field", |_, a, _| {
        let mut s = struct_arg(&a, 0)?.clone();
        let names: Vec<String> = match arg(&a, 1)? {
            Value::Cell(c) => c.strings().ok_or_else(|| Error::msg("field names must be strings"))?.into_iter().map(String::from).collect(),
            _ => vec![name_arg(&a, 1)?.to_string()],
        };
        for n in names {
            if !s.remove_field(&n) {
                return Err(s.no_field(&n));
            }
        }
        Ok(vec![struct_val(s)])
    });
    it.register("getfield", "getfield(s, \"name\") — the same as s.name", |_, a, _| {
        let s = struct_arg(&a, 0)?;
        let n = name_arg(&a, 1)?;
        s.get(0, n).cloned().filter(|_| s.numel() > 0).map(|v| vec![v]).ok_or_else(|| s.no_field(n))
    });
    it.register("setfield", "setfield(s, \"name\", v) — a copy of s with s.name = v", |_, a, _| {
        let mut s = struct_arg(&a, 0)?.clone();
        if s.numel() != 1 {
            return Err(Error::msg("setfield needs a single struct, not a struct array"));
        }
        s.set(0, name_arg(&a, 1)?, arg(&a, 2)?.clone());
        Ok(vec![struct_val(s)])
    });
    it.register("isstruct", "isstruct(x) — true for a struct", |_, a, _| Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Struct(_)))]));
    it.register("struct2cell", "struct2cell(s) — the field values of a struct, as a cell column", |_, a, _| {
        let s = struct_arg(&a, 0)?;
        if s.numel() != 1 {
            return Err(Error::msg("struct2cell needs a single struct, not a struct array"));
        }
        Ok(vec![cell_val(CellArray::column(s.elems[0].clone()))])
    });
    it.register(
        "cell2struct",
        "cell2struct(c, fields, dim) — a struct array from a cell array: dimension dim of c (1 by default) runs over the fields, the other over the elements",
        |_, a, _| {
            let c = cell_arg(&a, 0)?;
            let fields: Vec<String> = match arg(&a, 1)? {
                Value::Cell(f) => f.strings().ok_or_else(|| Error::msg("cell2struct: the field names must be strings"))?.into_iter().map(String::from).collect(),
                Value::Strs(f) => f.data.clone(),
                Value::Str(f) | Value::Char(f) => vec![f.clone()],
                v => return Err(Error::msg(format!("cell2struct: the field names must be strings, got a {}", v.type_name()))),
            };
            let dim = match a.get(2) {
                None => 1,
                Some(v) => match v.as_matrix().ok().filter(|m| m.is_scalar()).map(|m| m.data[0]) {
                    Some(d) if d == 1.0 || d == 2.0 => d as usize,
                    _ => return Err(Error::msg("cell2struct: the dimension must be 1 or 2")),
                },
            };
            let (nf, ne) = if dim == 1 { (c.rows, c.cols) } else { (c.cols, c.rows) };
            if nf != fields.len() {
                return Err(Error::msg(format!("cell2struct: {} field names for {nf} values along dimension {dim}", fields.len())));
            }
            let elems = (0..ne).map(|e| (0..nf).map(|f| if dim == 1 { c.get(f, e) } else { c.get(e, f) }.clone()).collect()).collect();
            Ok(vec![struct_val(StructArray { nd: Vec::new(), class: None, rows: ne, cols: 1, fields, elems })])
        },
    );
    it.register("cell", "cell(n) — n×n cell array of []; cell(r, c) — r×c; cell(r, c, p, …) — N-D", |_, a, _| {
        let d = crate::builtins::dims_nd(&a)?;
        let n = crate::alloc::numel_of(&d, std::mem::size_of::<Value>())?;
        Ok(vec![cell_val(CellArray::nd(&d, crate::alloc::filled(n, empty())?))])
    });
    it.register("iscell", "iscell(x) — true for a cell array", |_, a, _| Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Cell(_)))]));
    it.register("iscellstr", "iscellstr(c) — true for a cell array of strings", |_, a, _| {
        Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Cell(c) if c.strings().is_some()))])
    });
    it.register(
        "cellfun",
        "cellfun(f, c) — apply f to every element of c; numbers come back as a matrix.\n  cellfun(f, c, \"UniformOutput\", false) collects any results in a cell array.\n  More cells give f more arguments: cellfun(@(a, b) a + b, c1, c2).",
        |it, mut a, nargout| {
            let uniform = uniform_option(&mut a)?;
            let f = arg(&a, 0)?.clone();
            let cells: Vec<CellArray> = (1..a.len().max(2)).map(|i| cell_arg(&a, i).cloned()).collect::<Result<_>>()?;
            let shape = cells[0].dims();
            if cells.iter().any(|c| c.dims() != shape) {
                return Err(Error::msg("all cell arrays given to cellfun must have the same size"));
            }
            map_elements(it, &f, &shape, cells[0].numel(), nargout, uniform, &|k| cells.iter().map(|c| c.data[k].clone()).collect())
        },
    );
    it.register(
        "arrayfun",
        "arrayfun(f, A) — apply f to every element of an array (numbers, or a struct array).\n  arrayfun(f, A, \"UniformOutput\", false) collects any results in a cell array.",
        |it, mut a, nargout| {
            let uniform = uniform_option(&mut a)?;
            let f = arg(&a, 0)?.clone();
            let inputs: Vec<Value> = a[1..].to_vec();
            if inputs.is_empty() {
                return Err(Error::msg("missing argument 2"));
            }
            let shape = inputs[0].dims();
            if inputs.iter().any(|v| v.dims() != shape) {
                return Err(Error::msg("all arrays given to arrayfun must have the same size"));
            }
            let elem = |k: usize| -> Vec<Value> {
                inputs
                    .iter()
                    .map(|v| match v {
                        Value::Struct(s) => struct_val(s.element(k)),
                        Value::Cell(c) => cell_val(CellArray::row(vec![c.data[k].clone()])),
                        Value::Bool(m) => Value::boolean(m.data[k] != 0.0),
                        Value::Char(s) => Value::Char(s.chars().nth(k).map(String::from).unwrap_or_default()),
                        Value::Str(_) => v.clone(),
                        v => v.to_matrix().map(|m| Value::scalar(m.data[k])).unwrap_or_else(|_| v.clone()),
                    })
                    .collect()
            };
            let n = shape.iter().product();
            map_elements(it, &f, &shape, n, nargout, uniform, &elem)
        },
    );
    it.register("num2cell", "num2cell(A) — a cell array with each element of A in its own cell", |_, a, _| {
        let m = arg(&a, 0)?.to_matrix()?;
        Ok(vec![cell_val(CellArray::nd(&m.dims(), m.data.iter().map(|&x| Value::scalar(x)).collect()))])
    });
    it.register("cell2mat", "cell2mat(c) — join the matrices in a cell array into one matrix", |_, a, _| {
        let c = cell_arg(&a, 0)?;
        let mut blocks = Vec::new();
        for r in 0..c.rows {
            let mut row = Vec::new();
            for col in 0..c.cols {
                let m = c.get(r, col).to_matrix()?;
                row.push((m.rows, m.cols, m.data.into_vec()));
            }
            blocks.push(row);
        }
        let (r, cc, data) = cat2d(blocks)?;
        Ok(vec![Value::Num(Matrix::new(r, cc, data))])
    });
    it.register("isequal", "isequal(a, b, …) — true if all values have the same size and contents", |_, a, _| {
        let first = arg(&a, 0)?;
        arg(&a, 1)?;
        Ok(vec![Value::boolean(a[1..].iter().all(|b| values_equal(first, b)))])
    });
    it.register("rethrow", "rethrow(err) — raise a caught error again (err from `catch err`)", |_, a, _| {
        let s = struct_arg(&a, 0)?;
        let text = |f: &str| s.get(0, f).and_then(|v| v.text()).unwrap_or_default().to_string();
        let mut e = Error::msg(text("message"));
        let id = text("identifier");
        if !id.is_empty() {
            e.info.identifier = Some(id);
        }
        Err(e)
    });
    it.register("deal", "[a, b] = deal(x, y) — copy inputs to outputs; [a, b] = deal(x) gives x to each", |_, a, nargout| {
        let n = nargout.max(1);
        match a.len() {
            0 => Err(Error::msg("missing argument 1")),
            1 => Ok(vec![a[0].clone(); n]),
            k if k == n || nargout <= 1 => Ok(a),
            k => Err(Error::msg(format!("deal got {k} inputs for {n} outputs")).hint("give one input, or one per output")),
        }
    });
    it.register("lasterr", "lasterr — the message of the last error caught by try/catch", |it, _, _| Ok(vec![Value::Str(it.last_error.clone())]));
}

/// The fields of element `k` of `s` in the order `fields`, or None when `s` has other fields.
fn same_fields(fields: &[String], s: &StructArray, k: usize) -> Option<Vec<Value>> {
    if s.fields.len() != fields.len() {
        return None;
    }
    fields.iter().map(|f| s.get(k, f).cloned()).collect()
}

/// Builtins that only move elements about, which also take cell and struct arrays: they
/// run on element positions, as [`crate::numtype::Pool`] does for exact integers.
const SHAPES: &[&str] = &["reshape", "repmat", "permute", "ipermute", "squeeze", "circshift", "cat", "horzcat", "vertcat"];

/// The elements of the cell or struct arrays given to a shape builtin.
#[derive(Default)]
struct Elems {
    cells: Option<Vec<Value>>,
    structs: Option<(Vec<String>, Vec<Vec<Value>>)>,
    /// The class of the objects joined (all the same), or None for plain structs.
    class: Option<Rc<str>>,
}

impl Elems {
    /// The positions standing for `v` (from 1), or an error for a value that cannot join.
    fn add(&mut self, name: &str, v: &Value) -> Result<Value> {
        if crate::classes::is_user_handle(v) {
            return self.add(name, &crate::classes::handle_form(v.clone()));
        }
        let start;
        let dims = v.dims();
        match v {
            Value::Cell(c) if self.structs.is_none() => {
                let cells = self.cells.get_or_insert_with(Vec::new);
                start = cells.len();
                cells.extend(c.data.iter().cloned());
            }
            Value::Struct(s) if self.cells.is_none() => {
                let first = self.structs.is_none();
                if first {
                    self.class = s.class.clone();
                } else if self.class != s.class {
                    let kind = |c: &Option<Rc<str>>| c.as_deref().map_or("struct".to_string(), |c| format!("{c} object"));
                    return Err(Error::msg(format!("{name}: cannot join a {} and a {}", kind(&self.class), kind(&s.class))));
                }
                let (fields, elems) = self.structs.get_or_insert_with(|| (s.fields.clone(), Vec::new()));
                if elems.is_empty() && fields.is_empty() {
                    *fields = s.fields.clone();
                }
                start = elems.len();
                for k in 0..s.numel() {
                    elems.push(same_fields(fields, s, k).ok_or_else(|| Error::msg(format!("{name}: the structs have different fields")))?);
                }
            }
            // [] joins anything
            Value::Num(m) if m.is_empty() => return Ok(v.clone()),
            v => {
                let kind = if self.cells.is_some() { "a cell array" } else { "a struct" };
                return Err(Error::msg(format!("{name}: cannot join {kind} and a {}", v.type_name())));
            }
        }
        let n: usize = dims.iter().product();
        Ok(Value::Num(Matrix::nd(&dims, (start + 1..=start + n).map(|p| p as f64).collect())))
    }

    /// The cell or struct array with the elements at the positions `pos`.
    fn finish(self, name: &str, pos: &Matrix) -> Result<Value> {
        let d = pos.dims();
        let _ = name;
        let pick = |p: f64| p as usize - 1;
        if let Some((fields, elems)) = self.structs {
            let elems = pos.data.iter().map(|&p| elems[pick(p)].clone()).collect();
            return Ok(crate::classes::from_handle_form(struct_val(StructArray { nd: Vec::new(), class: self.class, rows: pos.rows, cols: pos.cols, fields, elems }.with_dims(&d))));
        }
        let cells = self.cells.unwrap_or_default();
        Ok(cell_val(CellArray::nd(&d, pos.data.iter().map(|&p| cells[pick(p)].clone()).collect())))
    }
}

/// Let the shape builtins take cell and struct arrays. Called after every builtin is
/// registered, so it wraps the final versions.
pub(crate) fn wrap_shapes(it: &mut Interpreter) {
    for &name in SHAPES {
        let Some(orig) = it.builtin_fn(name) else { continue };
        let help = it.builtin_help(name).unwrap_or("");
        it.register(name, help, move |it, a, nargout| {
            let cat = matches!(name, "cat" | "horzcat" | "vertcat");
            // the array is the first argument; for the cat family every one after the dimension
            let data = |i: usize| if cat { !(name == "cat" && i == 0) } else { i == 0 };
            if !a.iter().enumerate().any(|(i, v)| data(i) && (matches!(v, Value::Cell(_) | Value::Struct(_)) || crate::classes::is_user_handle(v))) {
                return orig(it, a, nargout);
            }
            let mut elems = Elems::default();
            let mut args = Vec::with_capacity(a.len());
            for (i, v) in a.iter().enumerate() {
                args.push(if data(i) { elems.add(name, v)? } else { v.clone() });
            }
            let mut out = orig(it, args, nargout.min(1))?;
            let pos = out.first().map(|v| v.to_matrix()).transpose()?.unwrap_or_else(Matrix::empty);
            out.truncate(1);
            out[0] = elems.finish(name, &pos)?;
            Ok(out)
        });
    }
}
