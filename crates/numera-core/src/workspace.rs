//! Workspace builtins: `global`, `persistent`, `eval`, `evalin`, `assignin`, and the
//! argument-count checks `narginchk`, `nargoutchk`, `nargin(f)` and `nargout(f)`.
//!
//! Builtins run in the caller's workspace (they push no frame of their own), so
//! `global x` declares x where it is written and `narginchk` reads the caller's nargin.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::{Function, Value};

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn text<'a>(v: &'a Value, what: &str) -> Result<&'a str> {
    v.text().ok_or_else(|| Error::msg(format!("{what} must be text, got a {}", v.type_name())))
}

fn var_name(v: &Value) -> Result<String> {
    let s = text(v, "a variable name")?;
    let ok = s.chars().next().is_some_and(|c| c.is_alphabetic()) && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    if ok {
        Ok(s.to_string())
    } else {
        Err(Error::msg(format!("\"{s}\" is not a valid variable name")).hint("names start with a letter and use letters, digits and _"))
    }
}

/// `'base'` → the base workspace, `'caller'` → one level up.
fn workspace(v: &Value) -> Result<Option<usize>> {
    match text(v, "the workspace")? {
        "base" => Ok(None),
        "caller" => Ok(Some(1)),
        other => Err(Error::msg(format!("unknown workspace \"{other}\"")).hint("use \"base\" or \"caller\"")),
    }
}

/// eval with an optional catch string: run `catch` if `code` fails.
fn eval_with_catch(it: &mut Interpreter, code: &str, catch: Option<&str>, nargout: usize) -> Result<Vec<Value>> {
    match (it.eval_text(code, nargout), catch) {
        (Ok(v), _) => Ok(v),
        (Err(e), Some(c)) => {
            it.last_error = e.full_message();
            it.eval_text(c, nargout)
        }
        (Err(e), None) => Err(e),
    }
}

/// The caller's `nargin` or `nargout`, for narginchk and nargoutchk.
fn count(it: &Interpreter, var: &str, who: &str) -> Result<f64> {
    match it.get_var(var) {
        Some(v) => Ok(v.to_matrix()?.data.first().copied().unwrap_or(0.0)),
        None => Err(Error::msg(format!("{who} can only be used inside a function"))),
    }
}

fn bounds(a: &[Value]) -> Result<(f64, f64)> {
    let lo = arg(a, 0)?.as_scalar()?;
    let hi = arg(a, 1)?.as_scalar()?;
    if lo < 0.0 || lo != lo.round() || (hi.is_finite() && hi != hi.round()) || hi < lo {
        return Err(Error::msg("the limits must be whole numbers with min ≤ max").hint("e.g. narginchk(1, 3), or narginchk(2, Inf)"));
    }
    Ok((lo, hi))
}

/// Declared inputs or outputs of a function: negative when the last is varargin/varargout.
fn declared(names: &[String], var: &str) -> f64 {
    match names.last() {
        Some(l) if l == var => -(names.len() as f64),
        _ => names.len() as f64,
    }
}

fn function_counts(it: &mut Interpreter, v: &Value, outputs: bool) -> Result<f64> {
    let name = match v {
        Value::Func(f) => match &**f {
            Function::Anon { params, .. } => return Ok(if outputs { 1.0 } else { declared(params, "varargin") }),
            Function::Named(n) => n.clone(),
        },
        v => text(v, "the function")?.to_string(),
    };
    match it.find_user_function(&name) {
        Some(f) => Ok(if outputs { declared(&f.outputs, "varargout") } else { declared(&f.params, "varargin") }),
        None if it.has_builtin(&name) => Ok(-1.0),
        None => Err(Error::msg(format!("`{name}` is not a function"))),
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "global",
        "global x y — share variables between workspaces: every function (and the base workspace) that declares x global sees the same x.\n  A new global starts as []. clear global forgets them.",
        |it, a, _| {
            if a.is_empty() {
                let names = it.global_names();
                if !names.is_empty() {
                    it.print(&format!("{}\n", names.join("  ")));
                }
            }
            for v in &a {
                it.declare_global(&var_name(v)?);
            }
            Ok(vec![])
        },
    );
    it.register(
        "persistent",
        "persistent n — inside a function: n keeps its value from one call to the next. It starts as [], so initialise it with\n  if isempty(n), n = 0; end",
        |it, a, _| {
            for v in &a {
                it.declare_persistent(&var_name(v)?)?;
            }
            Ok(vec![])
        },
    );
    it.register(
        "eval",
        "eval(code) — run text as code in the current workspace; x = eval(expr) gives the value of an expression;\n  eval(try_code, catch_code) runs catch_code if try_code fails",
        |it, a, nargout| {
            let code = text(arg(&a, 0)?, "the code")?.to_string();
            let catch = a.get(1).map(|c| text(c, "the catch code").map(str::to_string)).transpose()?;
            eval_with_catch(it, &code, catch.as_deref(), nargout)
        },
    );
    it.register(
        "evalin",
        "evalin(ws, code) — eval code in another workspace: \"base\" (the command line) or \"caller\" (the function that called this one);\n  evalin(ws, code, catch_code) runs catch_code there if code fails",
        |it, a, nargout| {
            let level = workspace(arg(&a, 0)?)?;
            let code = text(arg(&a, 1)?, "the code")?.to_string();
            let catch = a.get(2).map(|c| text(c, "the catch code").map(str::to_string)).transpose()?;
            it.in_workspace(level, |it| eval_with_catch(it, &code, catch.as_deref(), nargout))
        },
    );
    it.register("assignin", "assignin(ws, name, value) — set a variable in the \"base\" or \"caller\" workspace", |it, a, _| {
        let level = workspace(arg(&a, 0)?)?;
        let name = var_name(arg(&a, 1)?)?;
        let v = arg(&a, 2)?.clone();
        it.in_workspace(level, |it| {
            it.set_var(&name, v);
            Ok(())
        })?;
        Ok(vec![])
    });
    it.register("narginchk", "narginchk(min, max) — inside a function: error unless it was called with min to max inputs (max may be Inf)", |it, a, _| {
        let (lo, hi) = bounds(&a)?;
        let n = count(it, "nargin", "narginchk")?;
        if n < lo {
            return Err(Error::msg("Not enough input arguments."));
        }
        if n > hi {
            return Err(Error::msg("Too many input arguments."));
        }
        Ok(vec![])
    });
    it.register("nargoutchk", "nargoutchk(min, max) — inside a function: error unless it was called with min to max outputs (max may be Inf)", |it, a, _| {
        let (lo, hi) = bounds(&a)?;
        let n = count(it, "nargout", "nargoutchk")?;
        if n < lo {
            return Err(Error::msg("Not enough output arguments."));
        }
        if n > hi {
            return Err(Error::msg("Too many output arguments."));
        }
        Ok(vec![])
    });
    it.register(
        "nargin",
        "nargin — inside a function: how many inputs it was called with. nargin(f) — how many inputs function f declares\n  (negative when the last is varargin: -n means n-1 named inputs plus varargin)",
        |it, a, _| match a.first() {
            Some(v) => Ok(vec![Value::scalar(function_counts(it, v, false)?)]),
            None => Err(Error::msg("nargin is only defined inside a function").hint("use nargin(\"name\") for the inputs a function declares")),
        },
    );
    it.register(
        "nargout",
        "nargout — inside a function: how many outputs were requested. nargout(f) — how many outputs function f declares\n  (negative when the last is varargout)",
        |it, a, _| match a.first() {
            Some(v) => Ok(vec![Value::scalar(function_counts(it, v, true)?)]),
            None => Err(Error::msg("nargout is only defined inside a function").hint("use nargout(\"name\") for the outputs a function declares")),
        },
    );
}
