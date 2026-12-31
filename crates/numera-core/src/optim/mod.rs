//! Root finding and optimization, as in MATLAB's Optimization Toolbox and Octave.
//!
//! * scalar: [`fzero`](scalar) (Brent's method), `fminbnd` (golden section with parabolic steps);
//! * unconstrained: `fminsearch` (Nelder–Mead), `fminunc` (BFGS with a Wolfe line search);
//! * systems and least squares: `fsolve` (trust-region dogleg), `lsqnonlin` and
//!   `lsqcurvefit` (Levenberg–Marquardt with bounds);
//! * constrained: `linprog` (two-phase simplex), `quadprog` (active set), `fmincon` (SQP);
//! * mixed-integer and multiobjective: `intlinprog` (branch and bound on `linprog`),
//!   `fminimax` and `fgoalattain` (goal attainment solved with `fmincon`'s SQP).
//!
//! Options come from `optimset` (the classic names: `TolX`, `MaxIter`, …) or `optimoptions`
//! (the newer names: `StepTolerance`, `MaxIterations`, …); every solver reads both. Each
//! returns `[x, fval, exitflag, output, …]` with MATLAB's exit flags and output fields.

use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{fmt_num, Function, Value};
use std::rc::Rc;

mod constrained;
mod goal;
mod lp;
mod lsq;
mod milp;
mod scalar;
mod unc;

pub fn register(it: &mut Interpreter) {
    it.register(
        "optimset",
        "opts = optimset(\"TolX\", 1e-8, \"Display\", \"iter\") — options for fzero, fminsearch, fminunc, fsolve, …\n  Fields: Display (\"off\"|\"iter\"|\"final\"|\"notify\"), TolX, TolFun, TolCon, MaxIter, MaxFunEvals, OutputFcn,\n  GradObj, GradConstr, Jacobian (\"on\"|\"off\"), Algorithm. optimset(old, \"Name\", v) updates, optimset(old, new) merges,\n  optimset(\"fzero\") gives a solver's defaults, optimset() all fields empty.",
        |_, a, _| optimset(&a).map(|v| vec![v]),
    );
    it.register(
        "optimget",
        "v = optimget(opts, \"TolX\") — an option's value, or [] when unset; optimget(opts, name, default) gives default instead.\n  Names are case-insensitive; the newer optimoptions names (StepTolerance, …) find the classic ones and back.",
        |_, a, _| optimget(&a).map(|v| vec![v]),
    );
    it.register(
        "optimoptions",
        "opts = optimoptions(\"fminunc\", \"SpecifyObjectiveGradient\", true, \"Display\", \"iter\") — options for a solver.\n  Names: Algorithm, Display, MaxIterations, MaxFunctionEvaluations, OptimalityTolerance, FunctionTolerance,\n  StepTolerance, ConstraintTolerance, SpecifyObjectiveGradient, SpecifyConstraintGradient, OutputFcn.\n  optimoptions(old, \"Name\", v) updates. The result is a struct with the solver's defaults filled in.",
        |_, a, _| optimoptions(&a).map(|v| vec![v]),
    );
    scalar::register(it);
    unc::register(it);
    lsq::register(it);
    lp::register(it);
    constrained::register(it);
    goal::register(it);
    milp::register(it);
}

// ---------------------------------------------------------------- options

/// The classic option names, as `optimset` lists them.
const OPTIMSET_FIELDS: &[&str] =
    &["Algorithm", "Display", "FinDiffType", "FunValCheck", "GradConstr", "GradObj", "Jacobian", "MaxFunEvals", "MaxIter", "OutputFcn", "TolCon", "TolFun", "TolX"];

/// Classic name ↔ optimoptions name.
const ALIASES: &[(&str, &str)] = &[
    ("TolX", "StepTolerance"),
    ("TolFun", "FunctionTolerance"),
    ("TolFun", "OptimalityTolerance"),
    ("TolCon", "ConstraintTolerance"),
    ("MaxIter", "MaxIterations"),
    ("MaxFunEvals", "MaxFunctionEvaluations"),
    ("GradObj", "SpecifyObjectiveGradient"),
    ("Jacobian", "SpecifyObjectiveGradient"),
    ("GradConstr", "SpecifyConstraintGradient"),
    ("FinDiffType", "FiniteDifferenceType"),
];

const SOLVERS: &[&str] =
    &["fzero", "fminbnd", "fminsearch", "fminunc", "fsolve", "lsqnonlin", "lsqcurvefit", "lsqnonneg", "linprog", "quadprog", "fmincon", "intlinprog", "fminimax", "fgoalattain"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Display {
    Off,
    Iter,
    Final,
    Notify,
}

/// A limit that may grow with the number of variables (`200*numberOfVariables`).
#[derive(Clone, Copy)]
pub(crate) enum Lim {
    Fixed(usize),
    PerVar(usize),
    None,
}

impl Lim {
    fn get(self, n: usize) -> usize {
        match self {
            Lim::Fixed(k) => k,
            Lim::PerVar(k) => k * n.max(1),
            Lim::None => usize::MAX,
        }
    }
    fn text(self) -> Value {
        match self {
            Lim::Fixed(k) => Value::scalar(k as f64),
            Lim::PerVar(k) => Value::Str(format!("{k}*numberOfVariables")),
            Lim::None => Value::scalar(f64::INFINITY),
        }
    }
}

/// A solver's default options.
#[derive(Clone, Copy)]
pub(crate) struct Defaults {
    pub tol_x: f64,
    pub tol_fun: f64,
    pub tol_opt: f64,
    pub tol_con: f64,
    pub max_iter: Lim,
    pub max_fev: Lim,
    pub algorithm: &'static str,
}

pub(crate) fn defaults(solver: &str) -> Defaults {
    let base = Defaults { tol_x: 1e-6, tol_fun: 1e-6, tol_opt: 1e-6, tol_con: 1e-6, max_iter: Lim::Fixed(400), max_fev: Lim::PerVar(100), algorithm: "" };
    match solver {
        "fzero" => Defaults { tol_x: f64::EPSILON, max_iter: Lim::None, max_fev: Lim::None, algorithm: "bisection, interpolation", ..base },
        "fminbnd" => Defaults { tol_x: 1e-4, max_iter: Lim::Fixed(500), max_fev: Lim::Fixed(500), algorithm: "golden section search, parabolic interpolation", ..base },
        "fminsearch" => Defaults { tol_x: 1e-4, tol_fun: 1e-4, max_iter: Lim::PerVar(200), max_fev: Lim::PerVar(200), algorithm: "Nelder-Mead simplex direct search", ..base },
        "fminunc" => Defaults { algorithm: "quasi-newton", ..base },
        "fsolve" => Defaults { algorithm: "trust-region-dogleg", ..base },
        "lsqnonlin" | "lsqcurvefit" => Defaults { algorithm: "levenberg-marquardt", ..base },
        "lsqnonneg" => Defaults { tol_x: 0.0, max_iter: Lim::PerVar(3), max_fev: Lim::None, algorithm: "active-set", ..base },
        "linprog" => Defaults { tol_opt: 1e-7, max_iter: Lim::None, max_fev: Lim::None, algorithm: "simplex", ..base },
        "quadprog" => Defaults { tol_opt: 1e-8, max_iter: Lim::Fixed(200), max_fev: Lim::None, algorithm: "active-set", ..base },
        "fmincon" => Defaults { tol_x: 1e-10, max_fev: Lim::PerVar(100), algorithm: "sqp", ..base },
        "fminimax" | "fgoalattain" => Defaults { tol_x: 1e-10, max_fev: Lim::PerVar(100), algorithm: "sqp", ..base },
        "intlinprog" => Defaults { max_iter: Lim::None, max_fev: Lim::None, algorithm: "branch and bound", ..base },
        _ => base,
    }
}

/// Options as a solver uses them.
#[derive(Clone)]
pub(crate) struct Opts {
    pub display: Display,
    pub tol_x: f64,
    pub tol_fun: f64,
    pub tol_opt: f64,
    pub tol_con: f64,
    pub max_iter: usize,
    pub max_fev: usize,
    pub output_fcn: Vec<Rc<Function>>,
    pub grad_obj: bool,
    pub grad_con: bool,
    pub algorithm: String,
    /// Central finite differences (FiniteDifferenceType "central"); forward by default.
    pub central: bool,
}

/// A field of an options struct, case-insensitive, skipping empty ones.
fn field<'a>(s: &'a StructArray, names: &[&str]) -> Option<&'a Value> {
    for n in names {
        if let Some(i) = s.fields.iter().position(|f| f.eq_ignore_ascii_case(n)) {
            let v = &s.elems[0][i];
            if !matches!(v, Value::Num(m) if m.is_empty()) {
                return Some(v);
            }
        }
    }
    None
}

fn opt_number(v: &Value, name: &str, n: usize) -> Result<f64> {
    if let Some(t) = v.text() {
        // "200*numberOfVariables", as optimset("fminsearch") gives it
        let t = t.replace(' ', "");
        if let Some(k) = t.strip_suffix("*numberOfVariables").or_else(|| t.strip_suffix("*numberofvariables")) {
            if let Ok(k) = k.parse::<f64>() {
                return Ok(k * n.max(1) as f64);
            }
        }
        return Err(Error::msg(format!("option {name} must be a number, got \"{t}\"")));
    }
    v.as_scalar().map_err(|_| Error::msg(format!("option {name} must be a number")))
}

fn opt_flag(v: &Value) -> bool {
    match v.text() {
        Some(t) => t.eq_ignore_ascii_case("on") || t.eq_ignore_ascii_case("true"),
        None => v.is_true(),
    }
}

fn limit(x: f64) -> usize {
    if !x.is_finite() || x >= usize::MAX as f64 {
        usize::MAX
    } else {
        x.max(0.0) as usize
    }
}

/// Read the options argument (a struct from optimset/optimoptions, or `[]`).
pub(crate) fn read_opts(v: Option<&Value>, solver: &str, n: usize) -> Result<Opts> {
    let d = defaults(solver);
    let mut o = Opts {
        display: Display::Notify,
        tol_x: d.tol_x,
        tol_fun: d.tol_fun,
        tol_opt: d.tol_opt,
        tol_con: d.tol_con,
        max_iter: d.max_iter.get(n),
        max_fev: d.max_fev.get(n),
        output_fcn: Vec::new(),
        grad_obj: false,
        grad_con: false,
        algorithm: d.algorithm.to_string(),
        central: false,
    };
    let s = match v {
        None => return Ok(o),
        Some(Value::Num(m)) if m.is_empty() => return Ok(o),
        Some(Value::Struct(s)) if s.numel() == 1 => s,
        Some(v) => {
            return Err(Error::msg(format!("options must be a struct from optimset or optimoptions, got a {}", v.type_name()))
                .hint("e.g. optimset(\"TolX\", 1e-8)"))
        }
    };
    if let Some(v) = field(s, &["Display"]) {
        let t = v.text().ok_or_else(|| Error::msg("option Display must be text"))?.to_ascii_lowercase();
        o.display = match t.as_str() {
            "off" | "none" => Display::Off,
            "iter" | "iter-detailed" => Display::Iter,
            "final" | "final-detailed" => Display::Final,
            "notify" | "notify-detailed" => Display::Notify,
            _ => return Err(Error::msg(format!("unknown Display \"{t}\"")).hint("use \"off\", \"iter\", \"final\" or \"notify\"")),
        };
    }
    if let Some(v) = field(s, &["StepTolerance", "TolX"]) {
        o.tol_x = opt_number(v, "TolX", n)?;
    }
    if let Some(v) = field(s, &["FunctionTolerance", "TolFun"]) {
        o.tol_fun = opt_number(v, "TolFun", n)?;
    }
    if let Some(v) = field(s, &["OptimalityTolerance", "TolFun"]) {
        o.tol_opt = opt_number(v, "TolFun", n)?;
    }
    if let Some(v) = field(s, &["ConstraintTolerance", "TolCon"]) {
        o.tol_con = opt_number(v, "TolCon", n)?;
    }
    if let Some(v) = field(s, &["MaxIterations", "MaxIter"]) {
        o.max_iter = limit(opt_number(v, "MaxIter", n)?);
    }
    if let Some(v) = field(s, &["MaxFunctionEvaluations", "MaxFunEvals"]) {
        o.max_fev = limit(opt_number(v, "MaxFunEvals", n)?);
    }
    let grad_names: &[&str] = if matches!(solver, "fsolve" | "lsqnonlin" | "lsqcurvefit") {
        &["SpecifyObjectiveGradient", "Jacobian"]
    } else {
        &["SpecifyObjectiveGradient", "GradObj"]
    };
    if let Some(v) = field(s, grad_names) {
        o.grad_obj = opt_flag(v);
    }
    if let Some(v) = field(s, &["SpecifyConstraintGradient", "GradConstr"]) {
        o.grad_con = opt_flag(v);
    }
    if let Some(v) = field(s, &["FiniteDifferenceType", "FinDiffType"]) {
        o.central = v.text().is_some_and(|t| t.eq_ignore_ascii_case("central"));
    }
    if let Some(v) = field(s, &["Algorithm"]) {
        o.algorithm = v.text().ok_or_else(|| Error::msg("option Algorithm must be text"))?.to_string();
    }
    if let Some(v) = field(s, &["OutputFcn"]) {
        o.output_fcn = match v {
            Value::Func(f) => vec![f.clone()],
            Value::Cell(c) => c
                .data
                .iter()
                .map(|v| match v {
                    Value::Func(f) => Ok(f.clone()),
                    _ => Err(Error::msg("OutputFcn must be a function handle or a cell array of them")),
                })
                .collect::<Result<_>>()?,
            v if v.text().is_some() => vec![Rc::new(Function::Named(v.text().unwrap_or_default().to_string()))],
            _ => return Err(Error::msg("OutputFcn must be a function handle or a cell array of them")),
        };
    }
    Ok(o)
}

fn canonical<'a>(name: &str, list: &[&'a str]) -> Option<&'a str> {
    list.iter().copied().find(|f| f.eq_ignore_ascii_case(name))
}

fn empty_options() -> StructArray {
    StructArray::scalar(OPTIMSET_FIELDS.iter().map(|f| (f.to_string(), crate::containers::empty())).collect())
}

fn optimset(a: &[Value]) -> Result<Value> {
    let mut s = empty_options();
    let mut rest = a;
    match a.first() {
        None => return Ok(struct_val(s)),
        Some(Value::Struct(old)) => {
            merge(&mut s, old)?;
            rest = &a[1..];
            if let Some(Value::Struct(new)) = rest.first() {
                merge(&mut s, new)?;
                rest = &rest[1..];
            }
        }
        Some(v) if a.len() == 1 && v.text().is_some() => {
            let solver = v.text().unwrap_or_default();
            let solver = canonical(solver, SOLVERS)
                .ok_or_else(|| Error::msg(format!("unknown solver \"{solver}\"")).hint(format!("solvers: {}", SOLVERS.join(", "))))?;
            let d = defaults(solver);
            let set = |s: &mut StructArray, k: &str, v: Value| s.set(0, k, v);
            set(&mut s, "Display", Value::Str("notify".into()));
            set(&mut s, "TolX", Value::scalar(d.tol_x));
            if !matches!(solver, "fzero" | "fminbnd" | "lsqnonneg") {
                set(&mut s, "TolFun", Value::scalar(if solver == "fminsearch" { d.tol_fun } else { d.tol_opt }));
            }
            set(&mut s, "MaxIter", d.max_iter.text());
            set(&mut s, "MaxFunEvals", d.max_fev.text());
            if matches!(solver, "fmincon" | "linprog" | "quadprog") {
                set(&mut s, "TolCon", Value::scalar(d.tol_con));
            }
            return Ok(struct_val(s));
        }
        _ => {}
    }
    if !rest.len().is_multiple_of(2) {
        return Err(Error::msg("options come in name-value pairs, but one value is missing").hint("e.g. optimset(\"TolX\", 1e-8)"));
    }
    for p in rest.chunks(2) {
        let name = p[0].text().ok_or_else(|| Error::msg(format!("option names must be text, got a {}", p[0].type_name())))?;
        let key = canonical(name, OPTIMSET_FIELDS).ok_or_else(|| {
            let e = Error::msg(format!("unknown option \"{name}\""));
            match ALIASES.iter().find(|(_, new)| new.eq_ignore_ascii_case(name)) {
                Some((old, _)) => e.hint(format!("optimset calls it \"{old}\"; or use optimoptions")),
                None => e.hint(format!("optimset options: {}", OPTIMSET_FIELDS.join(", "))),
            }
        })?;
        s.set(0, key, p[1].clone());
    }
    Ok(struct_val(s))
}

/// Copy the non-empty fields of `src` into `dst`.
fn merge(dst: &mut StructArray, src: &StructArray) -> Result<()> {
    if src.numel() != 1 {
        return Err(Error::msg("options must be a 1×1 struct"));
    }
    for (i, f) in src.fields.iter().enumerate() {
        let v = &src.elems[0][i];
        if matches!(v, Value::Num(m) if m.is_empty()) {
            continue;
        }
        let key = canonical(f, OPTIMSET_FIELDS)
            .map(str::to_string)
            .or_else(|| ALIASES.iter().find(|(_, new)| new.eq_ignore_ascii_case(f)).map(|(old, _)| old.to_string()));
        if let Some(k) = key {
            dst.set(0, &k, v.clone());
        }
    }
    Ok(())
}

fn optimget(a: &[Value]) -> Result<Value> {
    let s = match a.first() {
        Some(Value::Struct(s)) if s.numel() == 1 => s,
        Some(Value::Num(m)) if m.is_empty() => return Ok(a.get(2).cloned().unwrap_or_else(crate::containers::empty)),
        _ => return Err(Error::msg("the first argument must be an options struct from optimset or optimoptions")),
    };
    let name = a.get(1).and_then(Value::text).ok_or_else(|| Error::msg("the second argument must be an option name, e.g. \"TolX\""))?;
    let mut names = vec![name.to_string()];
    for (old, new) in ALIASES {
        if old.eq_ignore_ascii_case(name) {
            names.push(new.to_string());
        } else if new.eq_ignore_ascii_case(name) {
            names.push(old.to_string());
        }
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(match field(s, &refs) {
        Some(v) => v.clone(),
        None => a.get(2).cloned().unwrap_or_else(crate::containers::empty),
    })
}

/// optimoptions names (and the classic ones they replace).
const OPTIMOPTIONS_FIELDS: &[&str] = &[
    "AbsoluteMaxObjectiveCount",
    "Algorithm",
    "ConstraintTolerance",
    "Display",
    "FiniteDifferenceType",
    "FunctionTolerance",
    "IntegerTolerance",
    "MaxFunctionEvaluations",
    "MaxIterations",
    "MaxNodes",
    "OptimalityTolerance",
    "OutputFcn",
    "SpecifyConstraintGradient",
    "SpecifyObjectiveGradient",
    "StepTolerance",
];

fn optimoptions(a: &[Value]) -> Result<Value> {
    let (mut s, rest) = match a.first() {
        Some(Value::Struct(old)) if old.numel() == 1 => ((**old).clone(), &a[1..]),
        Some(v) if v.text().is_some() => {
            let name = v.text().unwrap_or_default();
            let solver = canonical(name, SOLVERS)
                .ok_or_else(|| Error::msg(format!("unknown solver \"{name}\"")).hint(format!("solvers: {}", SOLVERS.join(", "))))?;
            (solver_options(solver), &a[1..])
        }
        _ => return Err(Error::msg("the first argument must be a solver name, e.g. optimoptions(\"fminunc\", …)")),
    };
    if rest.len() % 2 != 0 {
        return Err(Error::msg("options come in name-value pairs, but one value is missing"));
    }
    for p in rest.chunks(2) {
        let name = p[0].text().ok_or_else(|| Error::msg("option names must be text"))?;
        let key = canonical(name, OPTIMOPTIONS_FIELDS)
            .or_else(|| ALIASES.iter().find(|(old, _)| old.eq_ignore_ascii_case(name)).map(|(_, new)| *new))
            .ok_or_else(|| Error::msg(format!("unknown option \"{name}\"")).hint(format!("options: {}", OPTIMOPTIONS_FIELDS.join(", "))))?;
        let mut v = p[1].clone();
        if key.starts_with("Specify") {
            v = Value::boolean(opt_flag(&v));
        }
        s.set(0, key, v);
        // the classic TolFun sets both tolerances
        if name.eq_ignore_ascii_case("TolFun") {
            s.set(0, "OptimalityTolerance", p[1].clone());
        }
    }
    Ok(struct_val(s))
}

fn solver_options(solver: &'static str) -> StructArray {
    let d = defaults(solver);
    let mut f: Vec<(String, Value)> = vec![("Solver".into(), Value::Str(solver.into()))];
    let mut add = |k: &str, v: Value| f.push((k.to_string(), v));
    if !d.algorithm.is_empty() && !matches!(solver, "fzero" | "fminbnd" | "fminsearch" | "lsqnonneg") {
        add("Algorithm", Value::Str(d.algorithm.into()));
    }
    let constrained = matches!(solver, "fmincon" | "linprog" | "quadprog" | "intlinprog" | "fminimax" | "fgoalattain");
    if constrained {
        add("ConstraintTolerance", Value::scalar(d.tol_con));
    }
    add("Display", Value::Str("notify".into()));
    if matches!(solver, "fminsearch" | "fsolve" | "lsqnonlin" | "lsqcurvefit" | "fminunc" | "fmincon") {
        add("FunctionTolerance", Value::scalar(d.tol_fun));
    }
    if !matches!(solver, "linprog" | "quadprog" | "lsqnonneg" | "intlinprog") {
        add("MaxFunctionEvaluations", d.max_fev.text());
    }
    add("MaxIterations", d.max_iter.text());
    if !matches!(solver, "fzero" | "fminbnd" | "fminsearch" | "lsqnonneg") {
        add("OptimalityTolerance", Value::scalar(d.tol_opt));
    }
    if !matches!(solver, "linprog" | "quadprog" | "lsqnonneg" | "intlinprog") {
        add("OutputFcn", crate::containers::empty());
    }
    if solver == "fmincon" {
        add("SpecifyConstraintGradient", Value::boolean(false));
    }
    if solver == "fminimax" {
        add("AbsoluteMaxObjectiveCount", Value::scalar(0.0));
    }
    if solver == "intlinprog" {
        add("IntegerTolerance", Value::scalar(1e-5));
        add("MaxNodes", Value::scalar(1e7));
    }
    if matches!(solver, "fminunc" | "fsolve" | "lsqnonlin" | "lsqcurvefit" | "fmincon") {
        add("SpecifyObjectiveGradient", Value::boolean(false));
    }
    if !matches!(solver, "linprog" | "quadprog" | "intlinprog") {
        add("StepTolerance", Value::scalar(d.tol_x));
    }
    StructArray::scalar(f)
}

// ---------------------------------------------------------------- arguments

/// The function argument: a handle or the name of a function.
pub(crate) fn func_arg(a: &[Value], i: usize, what: &str) -> Result<Rc<Function>> {
    match a.get(i) {
        Some(Value::Func(f)) => Ok(f.clone()),
        Some(v) if v.text().is_some() => Ok(Rc::new(Function::Named(v.text().unwrap_or_default().to_string()))),
        Some(v) => Err(Error::msg(format!("{what} must be a function handle, e.g. @(x) x.^2 - 2, got a {}", v.type_name()))),
        None => Err(Error::msg(format!("missing {what}"))),
    }
}

/// A numeric argument, or None when absent or `[]`.
pub(crate) fn opt_mat(a: &[Value], i: usize) -> Result<Option<Matrix>> {
    match a.get(i) {
        None => Ok(None),
        Some(v) => {
            let m = v.to_matrix().map_err(|_| Error::msg(format!("argument {} must be numeric, got a {}", i + 1, v.type_name())))?;
            Ok(if m.is_empty() { None } else { Some(m) })
        }
    }
}

/// Bounds as n values (`[]` → ±Inf); a scalar applies to every variable.
pub(crate) fn bounds(a: &[Value], i: usize, n: usize, fill: f64, what: &str) -> Result<Vec<f64>> {
    match opt_mat(a, i)? {
        None => Ok(vec![fill; n]),
        Some(m) if m.numel() == n => Ok(m.data.to_vec()),
        Some(m) if m.numel() == 1 => Ok(vec![m.data[0]; n]),
        Some(m) => Err(Error::msg(format!("{what} has {} values but there are {n} variables", m.numel()))),
    }
}

// ---------------------------------------------------------------- calling the user's functions

/// The objective with everything a solver needs to call it and report progress.
pub(crate) struct Ctx<'a> {
    pub it: &'a mut Interpreter,
    pub f: Rc<Function>,
    /// Extra arguments after x (lsqcurvefit's xdata).
    pub extra: Vec<Value>,
    pub shape: (usize, usize),
    pub fev: usize,
    pub opts: Opts,
    pub solver: &'static str,
    /// Shape of the last vector the function returned (fsolve's fval keeps it).
    pub out_shape: (usize, usize),
    /// Subtracted from every vector value (lsqcurvefit's ydata).
    pub shift: Option<Vec<f64>>,
    /// Goal attainment (fminimax, fgoalattain): the variables are [x; γ], the objective
    /// is γ and the function's values become constraints.
    pub attain: Option<Rc<Attain>>,
}

/// Goal attainment: F(x) − weight·γ <= goal; the first `abs` values also as −F(x).
pub(crate) struct Attain {
    pub goal: Vec<f64>,
    pub weight: Vec<f64>,
    pub abs: usize,
}

impl<'a> Ctx<'a> {
    pub fn new(it: &'a mut Interpreter, f: Rc<Function>, shape: (usize, usize), opts: Opts, solver: &'static str) -> Self {
        Ctx { it, f, extra: Vec::new(), shape, fev: 0, opts, solver, out_shape: (0, 0), shift: None, attain: None }
    }

    pub fn xval(&self, x: &[f64]) -> Value {
        // in goal attainment x ends with γ, which the user's functions do not see
        Value::Num(Matrix::new(self.shape.0, self.shape.1, x[..self.shape.0 * self.shape.1].to_vec()))
    }

    fn call(&mut self, x: &[f64], nargout: usize) -> Result<Vec<Value>> {
        self.fev += 1;
        let mut args = vec![self.xval(x)];
        args.extend(self.extra.iter().cloned());
        let f = self.f.clone();
        let r = self.it.call_function(&f, args, nargout)?;
        if r.len() < nargout {
            return Err(Error::msg(format!("the function returned {} values but {nargout} are needed", r.len())));
        }
        Ok(r)
    }

    /// f(x) for a scalar objective.
    pub fn scalar(&mut self, x: &[f64]) -> Result<f64> {
        if self.attain.is_some() {
            return Ok(x[x.len() - 1]);
        }
        let r = self.call(x, 1)?;
        to_scalar(&r[0])
    }

    /// f(x) and its gradient: the user's, when GradObj is on, else central differences.
    pub fn scalar_grad(&mut self, x: &[f64], lb: Option<&[f64]>, ub: Option<&[f64]>) -> Result<(f64, Vec<f64>)> {
        if self.attain.is_some() {
            let mut g = vec![0.0; x.len()];
            g[x.len() - 1] = 1.0;
            return Ok((x[x.len() - 1], g));
        }
        if self.opts.grad_obj {
            let r = self.call(x, 2)?;
            let g = to_vec(&r[1], "the gradient")?;
            if g.len() != x.len() {
                return Err(Error::msg(format!("the gradient has {} values but there are {} variables", g.len(), x.len())));
            }
            return Ok((to_scalar(&r[0])?, g));
        }
        let f0 = self.scalar(x)?;
        let central = self.opts.central;
        let jac = fd_jacobian(x, &[f0], lb, ub, central, |xx| Ok(vec![self.scalar(xx)?]))?;
        Ok((f0, jac.data.to_vec()))
    }

    /// F(x) for a vector-valued function, as a flat list.
    pub fn vector(&mut self, x: &[f64]) -> Result<Vec<f64>> {
        let r = self.call(x, 1)?;
        let m = to_matrix(&r[0], "the function value")?;
        self.shifted(m)
    }

    fn shifted(&mut self, m: Matrix) -> Result<Vec<f64>> {
        self.out_shape = (m.rows, m.cols);
        match &self.shift {
            None => Ok(m.data.to_vec()),
            Some(y) if y.len() == m.numel() => Ok(m.data.iter().zip(y).map(|(a, b)| a - b).collect()),
            Some(y) => Err(Error::msg(format!("fun(x, xdata) returned {} values but ydata has {}", m.numel(), y.len()))),
        }
    }

    /// F(x) and its Jacobian (rows: components of F; columns: variables).
    pub fn vector_jac(&mut self, x: &[f64], lb: Option<&[f64]>, ub: Option<&[f64]>) -> Result<(Vec<f64>, Matrix)> {
        if self.opts.grad_obj {
            let r = self.call(x, 2)?;
            let m = to_matrix(&r[0], "the function value")?;
            let j = to_matrix(&r[1], "the Jacobian")?;
            if j.rows != m.numel() || j.cols != x.len() {
                return Err(Error::msg(format!(
                    "the Jacobian is {}×{} but should be {}×{} (one row per function value, one column per variable)",
                    j.rows,
                    j.cols,
                    m.numel(),
                    x.len()
                )));
            }
            return Ok((self.shifted(m)?, j));
        }
        let f0 = self.vector(x)?;
        let shape = self.out_shape;
        let central = self.opts.central;
        let j = fd_jacobian(x, &f0, lb, ub, central, |xx| {
            let v = self.vector(xx)?;
            if v.len() != f0.len() {
                return Err(Error::msg(format!("the function returned {} values at one point and {} at another", f0.len(), v.len())));
            }
            Ok(v)
        })?;
        self.out_shape = shape;
        Ok((f0, j))
    }

    /// Call the OutputFcn(s); true when one asks to stop.
    pub fn output(&mut self, x: &[f64], iter: usize, fval: f64, state: &str) -> Result<bool> {
        if self.opts.output_fcn.is_empty() {
            return Ok(false);
        }
        let ov = struct_val(StructArray::scalar(vec![
            ("iteration".into(), Value::scalar(iter as f64)),
            ("funccount".into(), Value::scalar(self.fev as f64)),
            ("fval".into(), Value::scalar(fval)),
        ]));
        let mut stop = false;
        for f in self.opts.output_fcn.clone() {
            let r = self.it.call_function(&f, vec![self.xval(x), ov.clone(), Value::Str(state.into())], 1)?;
            stop |= r.first().is_some_and(Value::is_true);
        }
        Ok(stop)
    }

    pub fn iter_display(&self) -> bool {
        self.opts.display == Display::Iter
    }

    pub fn print(&mut self, s: &str) {
        self.it.print(s);
        self.it.print("\n");
    }

    /// Print the exit message as the Display option asks.
    pub fn report(&mut self, flag: i32, msg: &str) {
        let show = match self.opts.display {
            Display::Off => false,
            Display::Iter | Display::Final => true,
            Display::Notify => flag <= 0,
        };
        if show {
            self.it.print(&format!("{}: {msg}\n", self.solver));
        }
    }
}

pub(crate) fn to_matrix(v: &Value, what: &str) -> Result<Matrix> {
    match v {
        Value::Complex(_) => Err(Error::msg(format!("{what} is complex; the solvers work with real values"))),
        _ => v.to_matrix().map_err(|_| Error::msg(format!("{what} must be numeric, got a {}", v.type_name()))),
    }
}

fn to_scalar(v: &Value) -> Result<f64> {
    let m = to_matrix(v, "the objective")?;
    if m.numel() != 1 {
        return Err(Error::msg(format!("the objective must return a scalar, got a {}×{} value", m.rows, m.cols))
            .hint("for a vector of residuals use lsqnonlin or fsolve; to minimize their squares, return sum(r.^2)"));
    }
    Ok(m.data[0])
}

fn to_vec(v: &Value, what: &str) -> Result<Vec<f64>> {
    Ok(to_matrix(v, what)?.data.to_vec())
}

/// Finite-difference Jacobian: forward differences (backward next to an upper bound), or
/// with `central` central differences where both neighbours lie inside the bounds.
pub(crate) fn fd_jacobian(
    x: &[f64],
    f0: &[f64],
    lb: Option<&[f64]>,
    ub: Option<&[f64]>,
    central: bool,
    mut f: impl FnMut(&[f64]) -> Result<Vec<f64>>,
) -> Result<Matrix> {
    let (n, m) = (x.len(), f0.len());
    let mut j = Matrix::zeros(m, n);
    let mut xx = x.to_vec();
    for k in 0..n {
        let lo = lb.map_or(f64::NEG_INFINITY, |b| b[k]);
        let hi = ub.map_or(f64::INFINITY, |b| b[k]);
        let hc = f64::EPSILON.cbrt() * x[k].abs().max(1.0);
        let col: Vec<f64> = if central && x[k] - hc >= lo && x[k] + hc <= hi {
            xx[k] = x[k] + hc;
            let fp = f(&xx)?;
            xx[k] = x[k] - hc;
            let fm = f(&xx)?;
            (0..m).map(|i| (fp[i] - fm[i]) / (2.0 * hc)).collect()
        } else {
            let h = f64::EPSILON.sqrt() * x[k].abs().max(1.0);
            let h = if x[k] + h <= hi { h } else { -h };
            xx[k] = x[k] + h;
            let fp = f(&xx)?;
            (0..m).map(|i| (fp[i] - f0[i]) / h).collect()
        };
        xx[k] = x[k];
        for (i, v) in col.into_iter().enumerate() {
            j.set(i, k, v);
        }
    }
    Ok(j)
}

// ---------------------------------------------------------------- small dense helpers

pub(crate) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
pub(crate) fn norm2(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}
pub(crate) fn norm_inf(a: &[f64]) -> f64 {
    a.iter().fold(0.0, |m, v| m.max(v.abs()))
}
/// A x.
pub(crate) fn mv(a: &Matrix, x: &[f64]) -> Vec<f64> {
    let mut y = vec![0.0; a.rows];
    for c in 0..a.cols {
        let xc = x[c];
        if xc != 0.0 {
            for (r, yr) in y.iter_mut().enumerate() {
                *yr += a.data[c * a.rows + r] * xc;
            }
        }
    }
    y
}
/// Aᵀ x.
pub(crate) fn mtv(a: &Matrix, x: &[f64]) -> Vec<f64> {
    (0..a.cols).map(|c| dot(&a.data[c * a.rows..(c + 1) * a.rows], x)).collect()
}
/// A column vector (−0 shown as 0).
pub(crate) fn col(v: Vec<f64>) -> Value {
    Value::Num(Matrix::col_vec(v.into_iter().map(|x| x + 0.0).collect()))
}
pub(crate) fn scalar(v: f64) -> Value {
    Value::scalar(v)
}
pub(crate) fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}
pub(crate) fn st(fields: Vec<(&str, Value)>) -> Value {
    struct_val(StructArray::scalar(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}
pub(crate) fn fmt(x: f64) -> String {
    fmt_num(x)
}
/// Solve A x = b, with a pseudo-inverse fallback for a singular or rank-deficient A.
pub(crate) fn solve_or_pinv(a: &Matrix, b: &[f64]) -> Result<Vec<f64>> {
    let rhs = Matrix::col_vec(b.to_vec());
    match a.solve(&rhs) {
        Ok(x) if x.data.iter().all(|v| v.is_finite()) => Ok(x.data.to_vec()),
        _ => Ok(mv(&a.pinv()?, b)),
    }
}
