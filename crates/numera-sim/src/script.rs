//! User code in models: script blocks and chart actions.
//!
//! The simulator runs the code with the Numera interpreter ([`Host`]), so the whole language
//! is available. The code generator translates a scalar subset to C ([`CTranslator`]):
//! numbers, arithmetic and comparisons, `&&`/`||`/`~`, `if`/`elseif`/`else`, `for` over a
//! range, `while`, `break`/`continue`, and the common math functions. Anything else is
//! reported as an error at code generation time, naming the construct.

use numera_core::ast::{BinOp, Expr, LValue, Stmt, StmtKind, UnOp};
use numera_core::{Interpreter, Matrix, Value};
use std::collections::{BTreeSet, HashSet};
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
    Ok(m.data)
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

/// Translates user code to C. Variables become `v_<name>` so they cannot clash with C
/// names; the time is `t`.
pub struct CTranslator<'a> {
    /// Variables that exist before the code runs (inputs, outputs, state, parameters).
    pub known: &'a HashSet<String>,
    /// Where the code comes from, for messages.
    pub what: &'a str,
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

impl CTranslator<'_> {
    fn err<T>(&self, msg: impl std::fmt::Display) -> Result<T, String> {
        Err(format!("{}: {msg} is not supported in generated C code (it supports scalar arithmetic, if, switch, for, while and math functions)", self.what))
    }

    /// Translate a statement list; `vars` holds every variable name in scope.
    pub fn stmts(&self, stmts: &[Stmt], vars: &HashSet<String>, indent: usize, out: &mut String) -> Result<(), String> {
        let pad = "    ".repeat(indent);
        for s in stmts {
            match &s.kind {
                StmtKind::Assign(lv, e) => {
                    let [LValue::Var(n)] = lv.as_slice() else {
                        return self.err("assigning to an element, a field or several outputs");
                    };
                    let _ = writeln!(out, "{pad}v_{n} = {};", self.expr(e, vars)?);
                }
                // `x += e`, `k++`: the value is already `x + (e)`
                StmtKind::OpAssign(lv, e) => {
                    let LValue::Var(n) = lv else {
                        return self.err("assigning to an element or a field");
                    };
                    let _ = writeln!(out, "{pad}v_{n} = {};", self.expr(e, vars)?);
                }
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
            }
        }
        Ok(())
    }

    /// Translate an expression to a C expression of type real_t.
    pub fn expr(&self, e: &Expr, vars: &HashSet<String>) -> Result<String, String> {
        Ok(match e {
            Expr::Num(v) => c_lit(*v),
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
            Expr::Matrix(rows) if rows.len() == 1 && rows[0].len() == 1 => self.expr(&rows[0][0], vars)?,
            Expr::Binary(op, a, b) => {
                let (a, b) = (self.expr(a, vars)?, self.expr(b, vars)?);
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
                let a = self.expr(a, vars)?;
                match op {
                    UnOp::Neg => format!("(-{a})"),
                    UnOp::Plus => a,
                    UnOp::Not => format!("({a} == 0.0 ? 1.0 : 0.0)"),
                }
            }
            Expr::Transpose(a) | Expr::DotTranspose(a) | Expr::At(_, a) => self.expr(a, vars)?,
            Expr::Call(f, args) => {
                let Expr::Ident(f) = f.strip() else { return self.err("calling a computed function") };
                if vars.contains(f) {
                    return self.err(format!("indexing `{f}(…)`"));
                }
                let a: Vec<String> = args.iter().map(|x| self.expr(x, vars)).collect::<Result<_, _>>()?;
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
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compound_assignment_in_c() {
        let known: HashSet<String> = ["y".to_string()].into();
        let tr = CTranslator { known: &known, what: "test" };
        let mut out = String::new();
        tr.block(&parse("k = 1; k += 2; k++; y = k;", "test").unwrap(), 0, &mut out).unwrap();
        assert!(out.contains("v_k = (v_k + 2.0);") || out.contains("v_k = v_k + 2"), "{out}");
        assert!(out.contains("v_y = v_k;"), "{out}");
        let mut out = String::new();
        let err = tr.block(&parse("y(2) += 1;", "test").unwrap(), 0, &mut out).unwrap_err();
        assert!(err.contains("element"), "{err}");
    }
}
