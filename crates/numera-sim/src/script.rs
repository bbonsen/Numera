//! User code in models: script blocks and chart actions.
//!
//! The simulator runs the code with the Numera interpreter ([`Host`]), so the whole language
//! is available. The code generator translates a scalar subset to C ([`CTranslator`]):
//! numbers, arithmetic and comparisons, `&&`/`||`/`~`, `if`/`elseif`/`else`, `for` over a
//! range, `while`, `break`/`continue`, and the common math functions. Anything else is
//! reported as an error at code generation time, naming the construct.
//!
//! Variables declared as vectors (a chart's vector data) become C arrays: elements are read
//! and written as `x(k)` (and `x(end)`), `x(:) = e` fills them, `x = e` computes `e` element
//! by element (with scalars applying to every element), `x = [a b c]` sets them one by one,
//! and `sum`, `numel`, `length`, `min` and `max` of one vector give scalars. In C an index
//! outside the vector is clamped to it; the simulator stops with an error there instead.
//! Graphical functions of a chart are called as C functions.

use numera_core::ast::{BinOp, Expr, LValue, Stmt, StmtKind, UnOp};
use numera_core::{Interpreter, Matrix, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;

/// Names that user variables cannot have: the time `t` and the words the language reserves.
const RESERVED: &[&str] = &[
    "t", "if", "elseif", "else", "end", "for", "while", "break", "continue", "return", "function", "true", "false", "pi", "Inf", "inf",
    "NaN", "nan", "eps",
];

/// Check that `name` can be a variable of user code.
pub fn check_name(name: &str, what: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.contains("__");
    if !ok {
        return Err(format!("{what} `{name}` must be a valid name (letters, digits and _, not starting with a digit)"));
    }
    if RESERVED.contains(&name) {
        return Err(format!("{what} `{name}` is a reserved name"));
    }
    Ok(())
}

/// Check that every name is valid and that no name is used twice.
pub fn check_names(groups: &[(&str, Vec<&str>)]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (what, names) in groups {
        for n in names {
            check_name(n, what)?;
            if !seen.insert(*n) {
                return Err(format!("the name `{n}` is used twice (inputs, outputs, parameters, state and variables need distinct names)"));
            }
        }
    }
    Ok(())
}

/// Parse user code, with the location in the message on error.
pub fn parse(code: &str, what: &str) -> Result<Vec<Stmt>, String> {
    numera_core::parser::parse(code).map_err(|e| format!("{what}: {}", e.message))
}

/// A scalar or a column vector as a Numera value.
pub fn value_of(v: &[f64]) -> Value {
    if v.len() == 1 {
        Value::scalar(v[0])
    } else {
        Value::Num(Matrix::col_vec(v.to_vec()))
    }
}

/// The elements of a numeric value, which must have `n` of them.
pub fn elements(v: &Value, n: usize, what: &str) -> Result<Vec<f64>, String> {
    let m = v.to_matrix().map_err(|_| format!("{what} must be numeric"))?;
    if m.data.len() != n {
        return Err(format!("{what} must have {n} element(s), not {}", m.data.len()));
    }
    Ok(m.data.into_vec())
}

/// Runs user code with the Numera interpreter. Each piece of code becomes a function of
/// its variables, so every call starts from a clean scope.
pub struct Host {
    it: Interpreter,
    n: usize,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    pub fn new() -> Host {
        Host { it: Interpreter::new(), n: 0 }
    }

    /// Define `[outputs] = f(params)` with `body`; returns the function's name.
    pub fn define(&mut self, params: &[&str], outputs: &[&str], body: &str) -> Result<String, String> {
        self.n += 1;
        let name = format!("nm__block{}", self.n);
        let src = format!("function [{}] = {name}({})\n{body}\nend\n", outputs.join(", "), params.join(", "));
        self.it.exec_source(&src).map_err(|e| e.message)?;
        Ok(name)
    }

    /// Define `[outputs] = name(params)` with `body` under the given name.
    pub fn define_named(&mut self, name: &str, params: &[&str], outputs: &[&str], body: &str) -> Result<(), String> {
        let src = format!("function [{}] = {name}({})\n{body}\nend\n", outputs.join(", "), params.join(", "));
        self.it.exec_source(&src).map_err(|e| e.message)
    }

    /// A number not given out before (for unique names).
    pub fn next_id(&mut self) -> usize {
        self.n += 1;
        self.n
    }

    /// Call a defined function with scalar or vector arguments.
    pub fn call(&mut self, name: &str, args: Vec<Value>, nout: usize) -> Result<Vec<Value>, String> {
        let f = numera_core::value::Function::Named(name.to_string());
        let out = self.it.call_function(&f, args, nout.max(1)).map_err(|e| e.message)?;
        // what the code printed (disp, a missing semicolon) is not shown anywhere
        let _ = self.it.run("");
        Ok(out)
    }
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Host({} functions)", self.n)
    }
}

/// A function the translated code can call (a chart's graphical function): `c_name(inputs…,
/// real_t *out2, …)` returns the first output and writes the others through pointers.
#[derive(Debug, Clone)]
pub struct CFunc {
    pub c_name: String,
    pub n_in: usize,
    pub n_out: usize,
    /// Which inputs are vectors (C arrays): a vector variable is passed by name there.
    pub vec_in: Vec<bool>,
    /// The width each vector input must have (0: any).
    pub in_w: Vec<usize>,
    /// The width of each output (1: a scalar). A vector output is written through a pointer
    /// argument, the first one too (the function then returns 0).
    pub out_w: Vec<usize>,
}

static NO_VECTORS: std::sync::LazyLock<HashMap<String, usize>> = std::sync::LazyLock::new(HashMap::new);
static NO_FUNCS: std::sync::LazyLock<HashMap<String, CFunc>> = std::sync::LazyLock::new(HashMap::new);

/// Translates user code to C. Variables become `v_<name>` so they cannot clash with C
/// names; the time is `t`.
pub struct CTranslator<'a> {
    /// Variables that exist before the code runs (inputs, outputs, state, parameters).
    pub known: &'a HashSet<String>,
    /// Where the code comes from, for messages.
    pub what: &'a str,
    /// The known variables that are vectors (C arrays), with their number of elements.
    pub vectors: &'a HashMap<String, usize>,
    /// Functions the code can call, by the name used in the code.
    pub funcs: &'a HashMap<String, CFunc>,
}

/// Names assigned anywhere in `stmts` (including loop variables).
pub fn assigned(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for s in stmts {
        match &s.kind {
            StmtKind::Assign(lv, _) => {
                for l in lv {
                    if let LValue::Var(n) | LValue::Path(n, _) = l {
                        out.insert(n.clone());
                    }
                }
            }
            StmtKind::OpAssign(LValue::Var(n) | LValue::Path(n, _), _) => {
                out.insert(n.clone());
            }
            StmtKind::If(arms, other) => {
                for (_, b) in arms {
                    assigned(b, out);
                }
                if let Some(b) = other {
                    assigned(b, out);
                }
            }
            StmtKind::For(v, _, b) => {
                out.insert(v.clone());
                assigned(b, out);
            }
            StmtKind::While(_, b) | StmtKind::DoUntil(b, _) => assigned(b, out),
            StmtKind::Unwind(body, cleanup) => {
                assigned(body, out);
                assigned(cleanup, out);
            }
            StmtKind::Switch(_, cases, other) => {
                for (_, b) in cases {
                    assigned(b, out);
                }
                if let Some(b) = other {
                    assigned(b, out);
                }
            }
            StmtKind::Try(body, err, handler) => {
                assigned(body, out);
                out.extend(err.clone());
                assigned(handler, out);
            }
            _ => {}
        }
    }
}

fn c_lit(v: f64) -> String {
    if v.is_nan() {
        "NAN".into()
    } else if v.is_infinite() {
        if v > 0.0 { "INFINITY".into() } else { "(-INFINITY)".into() }
    } else {
        format!("{v:?}")
    }
}

/// `e` with every `end` replaced by the number `w` (for indexing a vector of w elements).
fn replace_end(e: &Expr, w: usize) -> Expr {
    let r = |x: &Expr| Box::new(replace_end(x, w));
    match e {
        Expr::End => Expr::Num(w as f64),
        Expr::At(_, x) => replace_end(x, w),
        Expr::Binary(op, a, b) => Expr::Binary(*op, r(a), r(b)),
        Expr::Unary(op, a) => Expr::Unary(*op, r(a)),
        Expr::Transpose(a) => Expr::Transpose(r(a)),
        Expr::DotTranspose(a) => Expr::DotTranspose(r(a)),
        Expr::Matrix(rows) => Expr::Matrix(rows.iter().map(|row| row.iter().map(|x| replace_end(x, w)).collect()).collect()),
        // `end` inside another index belongs to that index
        e => e.clone(),
    }
}

impl<'a> CTranslator<'a> {
    /// A translator for scalar code (no vectors, no functions).
    pub fn scalar(known: &'a HashSet<String>, what: &'a str) -> CTranslator<'a> {
        CTranslator { known, what, vectors: &NO_VECTORS, funcs: &NO_FUNCS }
    }
}

impl CTranslator<'_> {
    /// Number of elements of `e` when it is a vector variable.
    fn vec_width(&self, e: &Expr) -> Option<usize> {
        match e.strip() {
            Expr::Ident(n) => self.vectors.get(n).copied(),
            _ => None,
        }
    }
    /// Number of elements of a vector expression: that of the first vector it uses as a whole
    /// (a vector variable, or the vector a graphical function returns); the lanes check the rest.
    fn expr_width(&self, e: &Expr) -> Option<usize> {
        match e.strip() {
            Expr::Ident(n) => self.vectors.get(n).copied(),
            Expr::Binary(_, a, b) => self.expr_width(a).or_else(|| self.expr_width(b)),
            Expr::Unary(_, a) | Expr::Transpose(a) | Expr::DotTranspose(a) => self.expr_width(a),
            Expr::Call(f, args) => match f.strip() {
                Expr::Ident(f) if self.funcs.contains_key(f) => self.funcs[f].out_w.first().copied().filter(|&w| w > 1),
                Expr::Ident(f) if self.vectors.contains_key(f) => None,
                Expr::Ident(f) if matches!(f.as_str(), "sum" | "numel" | "length") || (matches!(f.as_str(), "min" | "max") && args.len() == 1) => None,
                _ => args.iter().find_map(|x| self.expr_width(x)),
            },
            _ => None,
        }
    }
    /// Does `e` use a vector as a whole (not indexed)?
    fn has_vec(&self, e: &Expr) -> bool {
        match e.strip() {
            Expr::Ident(n) => self.vectors.contains_key(n),
            Expr::Binary(_, a, b) => self.has_vec(a) || self.has_vec(b),
            Expr::Unary(_, a) | Expr::Transpose(a) | Expr::DotTranspose(a) => self.has_vec(a),
            Expr::Matrix(rows) => rows.iter().flatten().any(|x| self.has_vec(x)),
            Expr::Call(f, args) => match f.strip() {
                // a graphical function whose first output is a vector
                Expr::Ident(f) if self.funcs.get(f).is_some_and(|cf| cf.out_w.first().is_some_and(|&w| w > 1)) => true,
                Expr::Ident(f) if self.vectors.contains_key(f) || self.funcs.contains_key(f) => false,
                Expr::Ident(f) if matches!(f.as_str(), "sum" | "numel" | "length") || (matches!(f.as_str(), "min" | "max") && args.len() == 1) => false,
                _ => args.iter().any(|x| self.has_vec(x)),
            },
            _ => false,
        }
    }
    /// C for element `k` of a vector expression of `w` elements (scalars apply to every element).
    fn lane(&self, e: &Expr, vars: &HashSet<String>, k: usize, w: usize) -> Result<String, String> {
        self.expr_in(e, vars, Some((k, w)))
    }
    /// C statements that set the vector variable `n` (w elements) to the value of `e`.
    #[allow(clippy::too_many_arguments)]
    fn assign_vector(&self, n: &str, w: usize, e: &Expr, fill: bool, vars: &HashSet<String>, pad: &str, out: &mut String) -> Result<(), String> {
        let vals: Vec<String> = match e.strip() {
            Expr::Matrix(rows) if !fill && !(rows.len() == 1 && rows[0].len() == 1) => {
                let xs: Vec<&Expr> = rows.iter().flatten().collect();
                if xs.len() != w {
                    return Err(format!("{}: `{n}` has {w} elements, but the value given has {}", self.what, xs.len()));
                }
                xs.iter().map(|x| self.expr(x, vars)).collect::<Result<_, _>>()?
            }
            e => {
                if !fill && !self.has_vec(e) {
                    return self.err(format!("assigning a scalar to the vector `{n}` (fill it with {n}(:) = …)"));
                }
                (0..w).map(|k| self.lane(e, vars, k, w)).collect::<Result<_, _>>()?
            }
        };
        // computed first, so the value may use the old elements
        let _ = writeln!(out, "{pad}{{
{pad}    real_t nm_v[{w}];");
        for (k, v) in vals.iter().enumerate() {
            let _ = writeln!(out, "{pad}    nm_v[{k}] = {v};");
        }
        let _ = writeln!(out, "{pad}    {{ int nm_e; for (nm_e = 0; nm_e < {w}; ++nm_e) v_{n}[nm_e] = nm_v[nm_e]; }}
{pad}}}");
        Ok(())
    }
    /// C for an assignment to `lv` (one target) of `e`.
    fn assign_one(&self, lv: &LValue, e: &Expr, vars: &HashSet<String>, pad: &str, out: &mut String) -> Result<(), String> {
        match lv {
            LValue::Var(n) => match self.vectors.get(n) {
                Some(&w) => self.assign_vector(n, w, e, false, vars, pad, out),
                None => {
                    let _ = writeln!(out, "{pad}v_{n} = {};", self.expr(e, vars)?);
                    Ok(())
                }
            },
            LValue::Path(n, acc) => {
                let (Some(&w), [numera_core::ast::Access::Paren(ix)]) = (self.vectors.get(n), acc.as_slice()) else {
                    return self.err("assigning to an element or a field of something that is not a vector variable");
                };
                match ix.as_slice() {
                    [i] if matches!(i.strip(), Expr::Colon) => self.assign_vector(n, w, e, true, vars, pad, out),
                    [i] => {
                        let i = self.expr(&replace_end(i, w), vars)?;
                        let _ = writeln!(out, "{pad}v_{n}[nm_ix({i}, {w})] = {};", self.expr(e, vars)?);
                        Ok(())
                    }
                    _ => self.err(format!("indexing the vector `{n}` with more than one index")),
                }
            }
            LValue::Ignore => self.err("`~`"),
        }
    }
    /// `[a, b] = f(…)` with a graphical function f.
    fn assign_call(&self, lv: &[LValue], e: &Expr, vars: &HashSet<String>, pad: &str, out: &mut String) -> Result<bool, String> {
        let Expr::Call(f, args) = e.strip() else { return Ok(false) };
        let Expr::Ident(f) = f.strip() else { return Ok(false) };
        let Some(cf) = self.funcs.get(f) else { return Ok(false) };
        if lv.len() > cf.n_out {
            return Err(format!("{}: `{f}` has {} output(s), not {}", self.what, cf.n_out, lv.len()));
        }
        let mut a: Vec<String> = self.call_args(f, cf, args, vars)?;
        let ow = |j: usize| cf.out_w.get(j).copied().unwrap_or(1);
        // scalar outputs go through temporaries; a vector output is written into its variable
        let mut targets = Vec::new();
        for (j, l) in lv.iter().enumerate() {
            let t = match l {
                LValue::Var(n) if ow(j) > 1 => match self.vectors.get(n) {
                    Some(&w) if w == ow(j) => format!("v_{n}"),
                    _ => return Err(format!("{}: output {} of `{f}` is a vector of {}, but `{n}` {}", self.what, j + 1, ow(j), self.vectors.get(n).map_or("is not a vector".to_string(), |w| format!("has {w} elements")))),
                },
                LValue::Var(n) if !self.vectors.contains_key(n) => format!("v_{n}"),
                LValue::Ignore => String::new(),
                _ => return self.err("a graphical function's output assigned to something other than a variable"),
            };
            if ow(j) > 1 {
                a.push(if t.is_empty() { "NULL".into() } else { t.clone() });
            } else if j > 0 {
                a.push(if t.is_empty() { "NULL".into() } else { format!("&nm_o{j}") });
            }
            targets.push(t);
        }
        a.extend((lv.len().max(1)..cf.n_out).map(|_| "NULL".to_string()));
        if lv.is_empty() && ow(0) > 1 {
            a.insert(cf.n_in, "NULL".into());
        }
        let _ = writeln!(out, "{pad}{{");
        for j in 1..lv.len() {
            if ow(j) == 1 {
                let _ = writeln!(out, "{pad}    real_t nm_o{j} = 0.0; (void)nm_o{j};");
            }
        }
        let first = if targets[0].is_empty() || ow(0) > 1 { String::new() } else { format!("{} = ", targets[0]) };
        let _ = writeln!(out, "{pad}    {first}{}({});", cf.c_name, a.join(", "));
        for (j, t) in targets.iter().enumerate().skip(1) {
            if !t.is_empty() && ow(j) == 1 {
                let _ = writeln!(out, "{pad}    {t} = nm_o{j};");
            }
        }
        let _ = writeln!(out, "{pad}}}");
        Ok(true)
    }
    fn call_args(&self, f: &str, cf: &CFunc, args: &[Expr], vars: &HashSet<String>) -> Result<Vec<String>, String> {
        if args.len() != cf.n_in {
            return Err(format!("{}: `{f}` takes {} input(s), not {}", self.what, cf.n_in, args.len()));
        }
        args.iter()
            .enumerate()
            .map(|(k, x)| {
                let want = cf.in_w.get(k).copied().unwrap_or(0);
                match x.strip() {
                    Expr::Ident(n) if cf.vec_in.get(k).copied().unwrap_or(false) && self.vectors.contains_key(n) => {
                        if want > 0 && self.vectors[n] != want {
                            return Err(format!("{}: input {} of `{f}` is a vector of {want}, but `{n}` has {} elements", self.what, k + 1, self.vectors[n]));
                        }
                        Ok(format!("v_{n}"))
                    }
                    _ if want > 0 => Err(format!("{}: input {} of `{f}` is a vector of {want}: give it a vector variable", self.what, k + 1)),
                    _ => self.expr(x, vars),
                }
            })
            .collect()
    }

    fn err<T>(&self, msg: impl std::fmt::Display) -> Result<T, String> {
        Err(format!("{}: {msg} is not supported in generated C code (it supports scalar arithmetic, if, switch, for, while and math functions)", self.what))
    }

    /// Translate a statement list; `vars` holds every variable name in scope.
    pub fn stmts(&self, stmts: &[Stmt], vars: &HashSet<String>, indent: usize, out: &mut String) -> Result<(), String> {
        let pad = "    ".repeat(indent);
        for s in stmts {
            match &s.kind {
                StmtKind::Assign(lv, e) => {
                    if self.assign_call(lv, e, vars, &pad, out)? {
                        continue;
                    }
                    match lv.as_slice() {
                        [LValue::Var(n)] if !self.vectors.contains_key(n) => {
                            let _ = writeln!(out, "{pad}v_{n} = {};", self.expr(e, vars)?);
                        }
                        [l @ (LValue::Var(_) | LValue::Path(..))] if !self.vectors.is_empty() => self.assign_one(l, e, vars, &pad, out)?,
                        _ => return self.err("assigning to an element, a field or several outputs"),
                    }
                }
                // `x += e`, `k++`: the value is already `x + (e)`
                StmtKind::OpAssign(lv, e) => match lv {
                    LValue::Var(n) if !self.vectors.contains_key(n) => {
                        let _ = writeln!(out, "{pad}v_{n} = {};", self.expr(e, vars)?);
                    }
                    l @ (LValue::Var(_) | LValue::Path(..)) if !self.vectors.is_empty() => self.assign_one(l, e, vars, &pad, out)?,
                    _ => return self.err("assigning to an element or a field"),
                },
                StmtKind::Expr(_) => {
                    // an expression on its own only displays its value in the simulator
                    let _ = writeln!(out, "{pad}/* (expression statement on line {} skipped) */", s.line);
                }
                StmtKind::If(arms, other) => {
                    for (j, (cond, body)) in arms.iter().enumerate() {
                        let kw = if j == 0 { "if" } else { "} else if" };
                        let _ = writeln!(out, "{pad}{kw} ({} != 0.0) {{", self.expr(cond, vars)?);
                        self.stmts(body, vars, indent + 1, out)?;
                    }
                    if let Some(body) = other {
                        let _ = writeln!(out, "{pad}}} else {{");
                        self.stmts(body, vars, indent + 1, out)?;
                    }
                    let _ = writeln!(out, "{pad}}}");
                }
                StmtKind::For(v, range, body) => {
                    let Expr::Range(a, step, b) = range.strip() else {
                        return self.err("a for loop over something other than a range a:b or a:s:b");
                    };
                    let a = self.expr(a, vars)?;
                    let st = match step {
                        Some(s) => self.expr(s, vars)?,
                        None => "1.0".into(),
                    };
                    let b = self.expr(b, vars)?;
                    // same element count as the interpreter's ranges
                    let _ = writeln!(out, "{pad}{{");
                    let _ = writeln!(out, "{pad}    const real_t r0 = {a}, rs = {st}, r1 = {b};");
                    let _ = writeln!(out, "{pad}    const long rn = (rs == 0.0 || (r1 - r0) / rs < 0.0) ? 0 : (long)floor((r1 - r0) / rs + 1e-10) + 1;");
                    let _ = writeln!(out, "{pad}    long ri;");
                    let _ = writeln!(out, "{pad}    for (ri = 0; ri < rn; ++ri) {{");
                    let _ = writeln!(out, "{pad}        v_{v} = r0 + (real_t)ri * rs;");
                    self.stmts(body, vars, indent + 2, out)?;
                    let _ = writeln!(out, "{pad}    }}\n{pad}}}");
                }
                StmtKind::While(cond, body) => {
                    let _ = writeln!(out, "{pad}while ({} != 0.0) {{", self.expr(cond, vars)?);
                    self.stmts(body, vars, indent + 1, out)?;
                    let _ = writeln!(out, "{pad}}}");
                }
                StmtKind::Break => {
                    let _ = writeln!(out, "{pad}break;");
                }
                StmtKind::Continue => {
                    let _ = writeln!(out, "{pad}continue;");
                }
                StmtKind::Switch(on, cases, other) => {
                    // an if chain, so `break` inside still leaves the surrounding loop
                    let _ = writeln!(out, "{pad}{{\n{pad}    const real_t sw = {};", self.expr(on, vars)?);
                    let _ = writeln!(out, "{pad}    (void)sw;");
                    for (j, (case, body)) in cases.iter().enumerate() {
                        // `case {1, 2}` matches any of the values
                        let values: Vec<&Expr> = match case.strip() {
                            Expr::Cell(rows) => rows.iter().flatten().collect(),
                            one => vec![one],
                        };
                        let tests: Vec<String> = values.iter().map(|v| Ok(format!("sw == {}", self.expr(v, vars)?))).collect::<Result<_, String>>()?;
                        let test = if tests.is_empty() { "0".into() } else { tests.join(" || ") };
                        let _ = writeln!(out, "{pad}    {} ({test}) {{", if j == 0 { "if" } else { "} else if" });
                        self.stmts(body, vars, indent + 2, out)?;
                    }
                    if let Some(body) = other {
                        let _ = writeln!(out, "{pad}    {} {{", if cases.is_empty() { "if (1)" } else { "} else" });
                        self.stmts(body, vars, indent + 2, out)?;
                    }
                    if !cases.is_empty() || other.is_some() {
                        let _ = writeln!(out, "{pad}    }}");
                    }
                    let _ = writeln!(out, "{pad}}}");
                }
                StmtKind::DoUntil(body, cond) => {
                    // C's do-while: `continue` goes to the test, as in the interpreter
                    let _ = writeln!(out, "{pad}do {{");
                    self.stmts(body, vars, indent + 1, out)?;
                    let _ = writeln!(out, "{pad}}} while (!({} != 0.0));", self.expr(cond, vars)?);
                }
                StmtKind::Try(..) => return self.err("try/catch"),
                StmtKind::Unwind(..) => return self.err("unwind_protect"),
                StmtKind::Return => return self.err("return"),
                StmtKind::Function(_) => return self.err("a function definition"),
                StmtKind::Classdef(_) => return self.err("a classdef"),
            }
        }
        Ok(())
    }

    /// Translate an expression to a C expression of type real_t.
    pub fn expr(&self, e: &Expr, vars: &HashSet<String>) -> Result<String, String> {
        self.expr_in(e, vars, None)
    }

    /// [`Self::expr`], or with `lane = (k, w)` element k of a vector expression of w elements.
    fn expr_in(&self, e: &Expr, vars: &HashSet<String>, lane: Option<(usize, usize)>) -> Result<String, String> {
        let sub = |x: &Expr| self.expr_in(x, vars, lane);
        Ok(match e {
            Expr::Num(v) => c_lit(*v),
            Expr::Ident(n) if vars.contains(n) && self.vectors.contains_key(n) => {
                let w = self.vectors[n];
                match lane {
                    Some((k, lw)) if lw == w => format!("v_{n}[{k}]"),
                    Some((_, lw)) => return Err(format!("{}: `{n}` has {w} elements, but the vector computed here has {lw}", self.what)),
                    None => return self.err(format!("using the vector `{n}` as a whole here (index it as {n}(k), or use sum, numel, min or max)")),
                }
            }
            Expr::Ident(n) => match n.as_str() {
                _ if vars.contains(n) => format!("v_{n}"),
                "t" => "t".into(),
                "pi" => "3.14159265358979323846".into(),
                "true" => "1.0".into(),
                "false" => "0.0".into(),
                "Inf" | "inf" => "INFINITY".into(),
                "NaN" | "nan" => "NAN".into(),
                "eps" => "2.220446049250313e-16".into(),
                _ => return Err(format!("{}: unknown variable `{n}`", self.what)),
            },
            Expr::Matrix(rows) if rows.len() == 1 && rows[0].len() == 1 => sub(&rows[0][0])?,
            Expr::Binary(op, a, b) => {
                if matches!(op, BinOp::MatMul | BinOp::MatDiv | BinOp::MatLDiv | BinOp::MatPow) && self.has_vec(a) && self.has_vec(b) {
                    return self.err("a matrix product, division or power of two vectors (use .* ./ .^ for element by element)");
                }
                let (a, b) = (sub(a)?, sub(b)?);
                match op {
                    BinOp::Add => format!("({a} + {b})"),
                    BinOp::Sub => format!("({a} - {b})"),
                    BinOp::MatMul | BinOp::ElMul => format!("({a} * {b})"),
                    BinOp::MatDiv | BinOp::ElDiv => format!("({a} / {b})"),
                    BinOp::MatLDiv | BinOp::ElLDiv => format!("({b} / {a})"),
                    BinOp::MatPow | BinOp::ElPow => format!("pow({a}, {b})"),
                    BinOp::Eq => format!("({a} == {b} ? 1.0 : 0.0)"),
                    BinOp::Ne => format!("({a} != {b} ? 1.0 : 0.0)"),
                    BinOp::Lt => format!("({a} < {b} ? 1.0 : 0.0)"),
                    BinOp::Le => format!("({a} <= {b} ? 1.0 : 0.0)"),
                    BinOp::Gt => format!("({a} > {b} ? 1.0 : 0.0)"),
                    BinOp::Ge => format!("({a} >= {b} ? 1.0 : 0.0)"),
                    BinOp::And | BinOp::AndAnd => format!("(({a} != 0.0 && {b} != 0.0) ? 1.0 : 0.0)"),
                    BinOp::Or | BinOp::OrOr => format!("(({a} != 0.0 || {b} != 0.0) ? 1.0 : 0.0)"),
                }
            }
            Expr::Unary(op, a) => {
                let a = sub(a)?;
                match op {
                    UnOp::Neg => format!("(-{a})"),
                    UnOp::Plus => a,
                    UnOp::Not => format!("({a} == 0.0 ? 1.0 : 0.0)"),
                }
            }
            Expr::Transpose(a) | Expr::DotTranspose(a) | Expr::At(_, a) => sub(a)?,
            Expr::Call(f, args) => {
                let Expr::Ident(f) = f.strip() else { return self.err("calling a computed function") };
                if let (true, Some(&w)) = (vars.contains(f), self.vectors.get(f)) {
                    let [i] = args.as_slice() else { return self.err(format!("indexing the vector `{f}` with more than one index")) };
                    if matches!(i.strip(), Expr::Colon) {
                        return self.err(format!("`{f}(:)` in an expression (use `{f}`)"));
                    }
                    return Ok(format!("v_{f}[nm_ix({}, {w})]", self.expr(&replace_end(i, w), vars)?));
                }
                if vars.contains(f) {
                    return self.err(format!("indexing `{f}(…)`"));
                }
                if let Some(cf) = self.funcs.get(f) {
                    if let Some(&w) = cf.out_w.first().filter(|&&w| w > 1) {
                        // element k of the vector it returns (`<name>_e`, see chart.rs)
                        return match lane {
                            Some((k, lw)) if lw == w => {
                                let mut a = self.call_args(f, cf, args, vars)?;
                                a.push(k.to_string());
                                Ok(format!("{}_e({})", cf.c_name, a.join(", ")))
                            }
                            Some((_, lw)) => Err(format!("{}: `{f}` returns a vector of {w}, but the vector computed here has {lw}", self.what)),
                            None => self.err(format!("using the vector that `{f}` returns as a whole here (assign it to a vector, or use it in a vector expression)")),
                        };
                    }
                    let mut a = self.call_args(f, cf, args, vars)?;
                    a.extend((1..cf.n_out).map(|_| "NULL".to_string()));
                    return Ok(format!("{}({})", cf.c_name, a.join(", ")));
                }
                // reductions of one vector
                if let ("sum" | "numel" | "length" | "min" | "max", [x]) = (f.as_str(), args.as_slice()) {
                    if let Some(w) = self.vec_width(x) {
                        let Expr::Ident(n) = x.strip() else { unreachable!() };
                        return Ok(match f.as_str() {
                            "sum" => format!("nm_vsum(v_{n}, {w})"),
                            "min" => format!("nm_vmin(v_{n}, {w})"),
                            "max" => format!("nm_vmax(v_{n}, {w})"),
                            _ => format!("{w}.0"),
                        });
                    }
                    if !self.has_vec(x) {
                        return Ok(match f.as_str() {
                            "numel" | "length" => "1.0".into(),
                            _ => self.expr(x, vars)?,
                        });
                    }
                    // a vector expression (`sum(u .* w)`, `max(f(u))`): over its elements
                    let Some(w) = self.expr_width(x) else {
                        return self.err(format!("`{f}` of a vector expression (give it a vector variable)"));
                    };
                    if matches!(f.as_str(), "numel" | "length") {
                        return Ok(format!("{w}.0"));
                    }
                    let ls: Vec<String> = (0..w).map(|k| self.lane(x, vars, k, w)).collect::<Result<_, _>>()?;
                    return Ok(match f.as_str() {
                        "sum" => format!("({})", ls.join(" + ")),
                        m => ls.into_iter().reduce(|a, b| format!("nm_{m}({a}, {b})")).unwrap_or_default(),
                    });
                }
                let a: Vec<String> = args.iter().map(&sub).collect::<Result<_, _>>()?;
                let one = |c: &str| -> Result<String, String> {
                    if a.len() != 1 {
                        return Err(format!("{}: {f} takes one argument here", self.what));
                    }
                    Ok(format!("{c}({})", a[0]))
                };
                let two = |c: &str| -> Result<String, String> {
                    if a.len() != 2 {
                        return Err(format!("{}: {f} takes two arguments here", self.what));
                    }
                    Ok(format!("{c}({}, {})", a[0], a[1]))
                };
                match f.as_str() {
                    "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "exp" | "log" | "log10" | "log2" | "sqrt"
                    | "floor" | "ceil" | "round" => one(f)?,
                    "abs" => one("fabs")?,
                    "fix" => one("trunc")?,
                    "sign" => one("nm_sign")?,
                    "atan2" | "hypot" => two(f)?,
                    "power" => two("pow")?,
                    "mod" => two("nm_mod")?,
                    "rem" => two("nm_rem")?,
                    "min" => two("nm_min")?,
                    "max" => two("nm_max")?,
                    _ => return self.err(format!("the function `{f}`")),
                }
            }
            Expr::Str(_) | Expr::DStr(_) => return self.err("text"),
            Expr::Range(..) => return self.err("a range"),
            Expr::Matrix(_) => return self.err("a matrix or vector"),
            Expr::AnonFn(..) | Expr::FuncHandle(_) => return self.err("a function handle"),
            Expr::Field(..) | Expr::DynField(..) => return self.err("a field"),
            Expr::Cell(_) | Expr::CellIndex(..) => return self.err("a cell array"),
            Expr::Imag(_) => return self.err("a complex number"),
            Expr::Colon | Expr::End => return self.err("`:` or `end`"),
        })
    }

    /// C statements for `code`: declares its local variables (those it assigns that are not
    /// already known), then runs it.
    pub fn block(&self, code: &[Stmt], indent: usize, out: &mut String) -> Result<(), String> {
        let mut locals = BTreeSet::new();
        assigned(code, &mut locals);
        let pad = "    ".repeat(indent);
        let mut vars = self.known.clone();
        for l in &locals {
            if !self.known.contains(l) {
                check_name(l, "variable")?;
                let _ = writeln!(out, "{pad}real_t v_{l} = 0.0; (void)v_{l};");
                vars.insert(l.clone());
            }
        }
        self.stmts(code, &vars, indent, out)
    }
}

/// C helpers used by translated code (same results as the interpreter for scalars).
pub const C_HELPERS: &str = r#"/* Helpers for translated script and chart code (Numera semantics for scalars). */
static inline real_t nm_sign(real_t x) { return x > 0.0 ? 1.0 : (x < 0.0 ? -1.0 : 0.0); }
static inline real_t nm_mod(real_t a, real_t b) { return b == 0.0 ? a : a - floor(a / b) * b; }
static inline real_t nm_rem(real_t a, real_t b) { return b == 0.0 ? a : a - trunc(a / b) * b; }
static inline real_t nm_min(real_t a, real_t b) { return isnan(a) ? b : (isnan(b) ? a : (b < a ? b : a)); }
static inline real_t nm_max(real_t a, real_t b) { return isnan(a) ? b : (isnan(b) ? a : (b > a ? b : a)); }
/* Vectors (a chart's vector data): 1-based index k of n elements, clamped to the vector. */
static inline int nm_ix(real_t k, int n) { return !(k >= 1.0) ? 0 : (k >= (real_t)n ? n - 1 : (int)k - 1); }
static inline real_t nm_vsum(const real_t *v, int n) { real_t s = 0.0; int k; for (k = 0; k < n; ++k) s += v[k]; return s; }
static inline real_t nm_vmin(const real_t *v, int n) { real_t m = v[0]; int k; for (k = 1; k < n; ++k) m = nm_min(m, v[k]); return m; }
static inline real_t nm_vmax(const real_t *v, int n) { real_t m = v[0]; int k; for (k = 1; k < n; ++k) m = nm_max(m, v[k]); return m; }
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compound_assignment_in_c() {
        let known: HashSet<String> = ["y".to_string()].into();
        let tr = CTranslator::scalar(&known, "test");
        let mut out = String::new();
        tr.block(&parse("k = 1; k += 2; k++; y = k;", "test").unwrap(), 0, &mut out).unwrap();
        assert!(out.contains("v_k = (v_k + 2.0);") || out.contains("v_k = v_k + 2"), "{out}");
        assert!(out.contains("v_y = v_k;"), "{out}");
        let mut out = String::new();
        let err = tr.block(&parse("y(2) += 1;", "test").unwrap(), 0, &mut out).unwrap_err();
        assert!(err.contains("element"), "{err}");
    }
}
