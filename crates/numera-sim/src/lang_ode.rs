//! ODE solvers of the language: `ode45`, `ode23`, `ode113`, `ode23s`, `ode15s`, with `odeset`,
//! `odeget` and `deval`, as in MATLAB; `ode15i` and `decic` (and `ode15s` with a singular
//! mass matrix) are in [`dae`].
//!
//! They drive the simulator's single-step integrators ([`crate::ode`]): Dormand–Prince 5(4)
//! for `ode45`, the Shampine–Reichelt Rosenbrock 2(3) method for `ode23s` and Rodas4 for
//! `ode15s` (a one-step stiff method in place of MATLAB's multistep NDFs; it handles the
//! same stiff problems and mass matrices). `ode23` is Bogacki–Shampine 3(2), written here;
//! `ode113` is a variable-order Adams–Bashforth–Moulton method, in [`adams`].
//!
//! Options: RelTol, AbsTol (scalar or per component), MaxStep, InitialStep, Refine, Events,
//! Mass (constant or a function of t or (t, y); singular only for ode15s), MStateDependence and
//! Jacobian (constant or a function of (t, y)). A per-component AbsTol is handled by
//! solving for z = y ./ AbsTol with an absolute tolerance of 1, which gives every component
//! its own error scale AbsTol(i) + RelTol·|y(i)| with the simulator's integrators.

#![allow(clippy::needless_range_loop)]

mod adams;
mod dae;
mod sparse;

use crate::ode::{self, Dense, Rhs, Step};
use faer::Mat;
use numera_core::containers::{struct_val, StructArray};
use numera_core::options::match_name;
use numera_core::value::Function;
use numera_core::{Error, Interpreter, Matrix, Result, Value};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Solver {
    Ode45,
    Ode23,
    Ode113,
    Ode23s,
    Ode15s,
}

impl Solver {
    fn name(self) -> &'static str {
        match self {
            Solver::Ode45 => "ode45",
            Solver::Ode23 => "ode23",
            Solver::Ode113 => "ode113",
            Solver::Ode23s => "ode23s",
            Solver::Ode15s => "ode15s",
        }
    }
    /// Order of the error estimate plus one: the exponent of the step-size control.
    fn exponent(self) -> f64 {
        match self {
            Solver::Ode45 | Solver::Ode113 => 5.0,
            Solver::Ode15s => 4.0,
            Solver::Ode23 | Solver::Ode23s => 3.0,
        }
    }
    fn stiff(self) -> bool {
        matches!(self, Solver::Ode23s | Solver::Ode15s)
    }
}

const OPTIONS: &[&str] = &[
    "AbsTol",
    "BDF",
    "Events",
    "InitialSlope",
    "InitialStep",
    "Jacobian",
    "JConstant",
    "JPattern",
    "Mass",
    "MassSingular",
    "MaxOrder",
    "MaxStep",
    "MinStep",
    "MStateDependence",
    "MvPattern",
    "NonNegative",
    "NormControl",
    "OutputFcn",
    "OutputSel",
    "Refine",
    "RelTol",
    "Stats",
    "Vectorized",
];

pub fn register(it: &mut Interpreter) {
    macro_rules! help {
        ($head:literal) => {
            concat!(
                $head,
                "\n  odefun(t, y) returns dy/dt as a column; tspan = [t0 tf] gives every step (ode45: 4 points per step), more values in tspan give the solution at exactly those times.",
                "\n  Each row of y is the state at the matching time in t. options from odeset: RelTol (1e-3), AbsTol (1e-6), MaxStep, InitialStep, Refine, Events, Mass, MStateDependence, Jacobian.",
                "\n  [t, y, te, ye, ie] = ...(…, options) with Events also returns the events found; sol = ...(…) returns a struct for deval; with no outputs it plots the solution."
            )
        };
    }
    for (solver, help) in [
        (Solver::Ode45, help!("[t, y] = ode45(odefun, tspan, y0, options) — non-stiff ODE solver (Dormand–Prince 5(4)); the first one to try.")),
        (Solver::Ode23, help!("[t, y] = ode23(odefun, tspan, y0, options) — non-stiff ODE solver (Bogacki–Shampine 3(2)); cheaper per step at loose tolerances.")),
        (Solver::Ode113, help!("[t, y] = ode113(odefun, tspan, y0, options) — non-stiff ODE solver (variable-order Adams–Bashforth–Moulton, orders 1–12); efficient at tight tolerances and for costly odefun.")),
        (Solver::Ode23s, help!("[t, y] = ode23s(odefun, tspan, y0, options) — stiff ODE solver (Rosenbrock 2(3), as MATLAB's ode23s).")),
        (Solver::Ode15s, help!("[t, y] = ode15s(odefun, tspan, y0, options) — stiff ODE solver (Rodas4 here: 4th order, L-stable, one-step); for stiff problems and mass matrices.")),
    ] {
        it.register(solver.name(), help, move |it, a, nargout| run(it, solver, a, nargout));
    }
    it.register(
        "odeset",
        "options = odeset(\"Name\", value, ...) — options for the ODE solvers: RelTol, AbsTol, MaxStep, InitialStep, Refine, Events, Mass, MStateDependence, Jacobian, …\n  odeset(old, \"Name\", value) changes some of old's options; odeset(old, new) merges two option structs. Unset options are [].",
        |_, a, _| {
            let mut fields: Vec<(String, Value)> = OPTIONS.iter().map(|n| (n.to_string(), Value::Num(Matrix::empty()))).collect();
            let mut set = |name: &str, v: Value| -> Result<()> {
                let canon = match_name(name, OPTIONS)?.ok_or_else(|| Error::msg(format!("unknown ODE option \"{name}\"")).hint(format!("the options are: {}", OPTIONS.join(", "))))?;
                let slot = fields.iter_mut().find(|(n, _)| n == canon).expect("known option");
                slot.1 = v;
                Ok(())
            };
            let mut i = 0;
            while i < a.len() {
                match &a[i] {
                    Value::Struct(s) => {
                        for name in OPTIONS {
                            if let Some(v) = s.get(0, name) {
                                if !is_empty(v) {
                                    set(name, v.clone())?;
                                }
                            }
                        }
                        i += 1;
                    }
                    v => {
                        let name = v.text().ok_or_else(|| Error::msg("odeset takes option structs and \"Name\", value pairs"))?;
                        let val = a.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{name}\" has no value")))?;
                        set(name, val.clone())?;
                        i += 2;
                    }
                }
            }
            Ok(vec![struct_val(StructArray::scalar(fields))])
        },
    );
    it.register(
        "odeget",
        "v = odeget(options, \"Name\") — an option from odeset ([] if unset); odeget(options, \"Name\", default) gives default when it is unset.",
        |_, a, _| {
            let name = a.get(1).and_then(|v| v.text()).ok_or_else(|| Error::msg("odeget(options, \"Name\") needs the option name"))?;
            let canon = match_name(name, OPTIONS)?.ok_or_else(|| Error::msg(format!("unknown ODE option \"{name}\"")))?;
            let v = match a.first() {
                Some(Value::Struct(s)) => s.get(0, canon).cloned(),
                Some(v) if is_empty(v) => None,
                _ => return Err(Error::msg("the first argument of odeget must be an options struct from odeset")),
            };
            Ok(vec![match v {
                Some(v) if !is_empty(&v) => v,
                _ => a.get(2).cloned().unwrap_or(Value::Num(Matrix::empty())),
            }])
        },
    );
    dae::register(it);
    it.register(
        "deval",
        "y = deval(sol, x) — the solution in sol (from sol = ode45(...) etc.) at the times x, one column per time.\n  deval(sol, x, idx) — only the components idx; [y, yp] = deval(...) also gives the derivatives.",
        deval,
    );
}

fn is_empty(v: &Value) -> bool {
    matches!(v, Value::Num(m) if m.numel() == 0)
}

fn func_of(v: &Value, what: &str) -> Result<Rc<Function>> {
    match v {
        Value::Func(f) => Ok(f.clone()),
        Value::Str(n) | Value::Char(n) => Ok(Rc::new(Function::Named(n.clone()))),
        v => Err(Error::msg(format!("{what} must be a function handle, got a {}", v.type_name()))),
    }
}

/// How many parameters an anonymous function declares (None for a named function).
fn param_count(f: &Function) -> Option<usize> {
    match f {
        Function::Anon { params, .. } => Some(params.len()),
        Function::Named(_) => None,
    }
}

enum Mass {
    None,
    Const(Matrix),
    /// M(t), or M(t, y) when the flag is set.
    Func(Rc<Function>, bool),
}

enum Jac {
    None,
    Const(Matrix),
    Func(Rc<Function>),
    /// {dfdy, dfdyp}: constant partial derivatives of an implicit problem (ode15i).
    Pair(Matrix, Matrix),
}

struct Opts {
    rtol: f64,
    atol: Vec<f64>,
    max_step: Option<f64>,
    initial_step: Option<f64>,
    refine: Option<usize>,
    events: Option<Rc<Function>>,
    mass: Mass,
    jac: Jac,
    max_order: Option<usize>,
    /// MassSingular: Some(true) "yes", Some(false) "no", None "maybe".
    mass_singular: Option<bool>,
    /// JPattern, a sparse Jacobian or a sparse mass matrix: ode15s's sparse path.
    sparse: sparse::SparseOpts,
}

fn read_opts(v: Option<&Value>, n: usize) -> Result<Opts> {
    let mut o = Opts { rtol: 1e-3, atol: vec![1e-6], max_step: None, initial_step: None, refine: None, events: None, mass: Mass::None, jac: Jac::None, max_order: None, mass_singular: None, sparse: sparse::SparseOpts::default() };
    let s = match v {
        None => return Ok(o),
        Some(v) if is_empty(v) => return Ok(o),
        // the old form: [reltol abstol]
        Some(Value::Num(m)) => {
            o.rtol = m.data[0];
            if let Some(&a) = m.data.get(1) {
                o.atol = vec![a];
            }
            return Ok(o);
        }
        Some(Value::Struct(s)) => s.clone(),
        Some(v) => return Err(Error::msg(format!("options must come from odeset, got a {}", v.type_name()))),
    };
    let get = |name: &str| s.get(0, name).filter(|v| !is_empty(v));
    let num = |name: &str| -> Result<Option<f64>> { get(name).map(|v| v.as_scalar()).transpose() };
    if let Some(r) = num("RelTol")? {
        if r <= 0.0 {
            return Err(Error::msg("RelTol must be positive"));
        }
        o.rtol = r.max(100.0 * f64::EPSILON);
    }
    if let Some(a) = get("AbsTol") {
        let a = a.to_matrix()?.data.into_vec();
        if a.len() != 1 && a.len() != n {
            return Err(Error::msg(format!("AbsTol must be a scalar or have one value per state ({n}), got {}", a.len())));
        }
        if a.iter().any(|&v| v <= 0.0) {
            return Err(Error::msg("AbsTol must be positive"));
        }
        o.atol = a;
    }
    o.max_step = num("MaxStep")?;
    o.initial_step = num("InitialStep")?;
    o.refine = num("Refine")?.map(|r| r.max(1.0) as usize);
    if let Some(e) = get("Events") {
        o.events = Some(func_of(e, "the Events option")?);
    }
    let state_dependent = match get("MStateDependence").and_then(|v| v.text().map(str::to_ascii_lowercase)) {
        Some(s) if s == "none" => Some(false),
        Some(_) => Some(true),
        None => None,
    };
    if let Some(Value::Sparse(m)) = get("Mass") {
        // kept sparse for ode15s (the other solvers get the full matrix in `run`)
        o.sparse.mass = Some(m.clone());
    } else if let Some(m) = get("Mass") {
        o.mass = match m {
            Value::Func(f) => {
                let dep = state_dependent.unwrap_or(param_count(f) != Some(1));
                Mass::Func(f.clone(), dep)
            }
            v => {
                let m = v.to_matrix()?;
                if m.rows != n || m.cols != n {
                    return Err(Error::msg(format!("the mass matrix must be {n}×{n}, got {}×{}", m.rows, m.cols)));
                }
                Mass::Const(m)
            }
        };
    }
    if let Some(k) = num("MaxOrder")? {
        if !(1.0..=5.0).contains(&k) || k.fract() != 0.0 {
            return Err(Error::msg("MaxOrder must be 1, 2, 3, 4 or 5"));
        }
        o.max_order = Some(k as usize);
    }
    o.mass_singular = match get("MassSingular").and_then(|v| v.text().map(str::to_ascii_lowercase)) {
        Some(s) if s == "yes" => Some(true),
        Some(s) if s == "no" => Some(false),
        _ => None,
    };
    if let Some(p) = get("JPattern") {
        o.sparse.pattern = Some(match p {
            Value::Sparse(s) => s.clone(),
            v => Rc::new(numera_core::sparse::SparseMatrix::from_dense(&v.to_matrix()?)),
        });
    }
    if let Some(Value::Sparse(j)) = get("Jacobian") {
        o.sparse.jac = Some(j.clone());
    } else if let Some(j) = get("Jacobian") {
        o.jac = match j {
            Value::Func(f) => Jac::Func(f.clone()),
            Value::Cell(c) => {
                if c.numel() != 2 {
                    return Err(Error::msg("a Jacobian cell must be {dfdy, dfdyp}"));
                }
                let (a, b) = (c.data[0].to_matrix()?, c.data[1].to_matrix()?);
                if a.rows != n || a.cols != n || b.rows != n || b.cols != n {
                    return Err(Error::msg(format!("dfdy and dfdyp must be {n}×{n}")));
                }
                Jac::Pair(a, b)
            }
            v => {
                let m = v.to_matrix()?;
                if m.rows != n || m.cols != n {
                    return Err(Error::msg(format!("the Jacobian must be {n}×{n}, got {}×{}", m.rows, m.cols)));
                }
                Jac::Const(m)
            }
        };
    }
    Ok(o)
}

/// The problem as the integrators see it: z' = f(t, z) with z = y ./ scale.
struct Sys<'a> {
    it: &'a mut Interpreter,
    fun: Rc<Function>,
    scale: Vec<f64>,
    mass: &'a Mass,
    err: Option<Error>,
}

fn col(v: &[f64]) -> Value {
    Value::Num(Matrix::col_vec(v.to_vec()))
}

fn mass_singular() -> Error {
    Error::msg("the mass matrix is singular: the equations are differential-algebraic").hint("solve them with ode15s (it takes a singular Mass), or with ode15i in the form F(t, y, yp) = 0")
}

impl Sys<'_> {
    fn y_of(&self, z: &[f64]) -> Vec<f64> {
        z.iter().zip(&self.scale).map(|(z, s)| z * s).collect()
    }

    /// M(t, y), or None without a mass matrix.
    fn mass_at(&mut self, t: f64, y: &[f64]) -> Result<Option<Matrix>> {
        Ok(match self.mass {
            Mass::None => None,
            Mass::Const(m) => Some(m.clone()),
            Mass::Func(f, dep) => {
                let args = if *dep { vec![Value::scalar(t), col(y)] } else { vec![Value::scalar(t)] };
                let m = self.it.call_function(f, args, 1)?.into_iter().next().ok_or_else(|| Error::msg("Mass returned nothing"))?.to_matrix()?;
                if m.rows != y.len() || m.cols != y.len() {
                    return Err(Error::msg(format!("Mass returned a {}×{} matrix for {} states", m.rows, m.cols, y.len())));
                }
                Some(m)
            }
        })
    }

    /// dy/dt in y units (mass matrix applied).
    fn dydt(&mut self, t: f64, y: &[f64]) -> Result<Vec<f64>> {
        let n = y.len();
        let r = self.it.call_function(&self.fun, vec![Value::scalar(t), col(y)], 1)?;
        let d = r.into_iter().next().ok_or_else(|| Error::msg("odefun(t, y) returned nothing"))?.to_matrix()?;
        if d.numel() != n {
            return Err(Error::msg(format!("odefun(t, y) returned {} values but the state has {n}", d.numel())).hint("return a column with one derivative per element of y0"));
        }
        match self.mass_at(t, y)? {
            None => Ok(d.data.into_vec()),
            Some(m) => Ok(m.solve(&Matrix::col_vec(d.data.into_vec())).map_err(|_| mass_singular())?.data.into_vec()),
        }
    }

    fn eval(&mut self, t: f64, z: &[f64]) -> Result<Vec<f64>> {
        let y = self.y_of(z);
        let d = self.dydt(t, &y)?;
        Ok(d.iter().zip(&self.scale).map(|(d, s)| d / s).collect())
    }
}

impl Rhs for Sys<'_> {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]) {
        match self.eval(t, x) {
            Ok(v) => dx.copy_from_slice(&v),
            Err(e) => {
                self.err.get_or_insert(e);
                dx.fill(f64::NAN);
            }
        }
    }
}

/// Dense output of one step.
enum StepDense {
    Sim(Dense),
    /// Cubic Hermite through (z0, f0) and (z1, f1).
    Hermite { z0: Vec<f64>, f0: Vec<f64>, z1: Vec<f64>, f1: Vec<f64>, h: f64 },
    /// The Adams–Moulton polynomial of an ode113 step.
    Adams { z0: Vec<f64>, h: f64, nodes: Vec<f64>, fs: Vec<Vec<f64>> },
}

impl StepDense {
    fn eval(&self, s: f64, out: &mut [f64]) {
        match self {
            StepDense::Sim(d) => d.eval(s, out),
            StepDense::Hermite { z0, f0, z1, f1, h } => hermite(z0, f0, z1, f1, *h, s, out),
            StepDense::Adams { z0, h, nodes, fs } => adams::dense(z0, *h, nodes, fs, s, out),
        }
    }
}

fn hermite(z0: &[f64], f0: &[f64], z1: &[f64], f1: &[f64], h: f64, s: f64, out: &mut [f64]) {
    let (s2, s3) = (s * s, s * s * s);
    let (h00, h10, h01, h11) = (2.0 * s3 - 3.0 * s2 + 1.0, s3 - 2.0 * s2 + s, -2.0 * s3 + 3.0 * s2, s3 - s2);
    for i in 0..out.len() {
        out[i] = h00 * z0[i] + h10 * h * f0[i] + h01 * z1[i] + h11 * h * f1[i];
    }
}

/// One Bogacki–Shampine 3(2) step (FSAL).
fn bs23_step(f: &mut dyn Rhs, t: f64, x: &[f64], f0: &[f64], h: f64, rtol: f64, atol: f64) -> Step {
    let n = x.len();
    let stage = |c: &[(f64, &[f64])]| -> Vec<f64> { (0..n).map(|i| x[i] + h * c.iter().map(|(a, k)| a * k[i]).sum::<f64>()).collect() };
    let mut k2 = vec![0.0; n];
    f.f(t + 0.5 * h, &stage(&[(0.5, f0)]), &mut k2);
    let mut k3 = vec![0.0; n];
    f.f(t + 0.75 * h, &stage(&[(0.75, &k2)]), &mut k3);
    let x1 = stage(&[(2.0 / 9.0, f0), (1.0 / 3.0, &k2), (4.0 / 9.0, &k3)]);
    let mut k4 = vec![0.0; n];
    f.f(t + h, &x1, &mut k4);
    let e: Vec<f64> = (0..n).map(|i| h * (-5.0 / 72.0 * f0[i] + 1.0 / 12.0 * k2[i] + 1.0 / 9.0 * k3[i] - 1.0 / 8.0 * k4[i])).collect();
    let err = ode::err_norm(&e, x, &x1, rtol, atol);
    Step { x1, f1: k4, err, dense: Dense::None }
}

/// ∂f/∂z and ∂f/∂t for the stiff solvers: from the Jacobian option when there is one (and
/// the mass matrix does not depend on the state), by finite differences otherwise.
fn jacobian(sys: &mut Sys, jac: &Jac, solver: Solver, t: f64, z: &[f64], f0: &[f64]) -> Result<(Mat<f64>, Vec<f64>)> {
    let n = z.len();
    let user = match jac {
        Jac::None => None,
        Jac::Pair(..) => return Err(Error::msg("a Jacobian {dfdy, dfdyp} is for ode15i; give the other solvers ∂f/∂y")),
        _ if matches!(sys.mass, Mass::Func(_, true)) => None,
        Jac::Const(m) => Some(m.clone()),
        Jac::Func(f) => {
            let y = sys.y_of(z);
            let m = sys.it.call_function(f, vec![Value::scalar(t), col(&y)], 1)?.into_iter().next().ok_or_else(|| Error::msg("Jacobian returned nothing"))?.to_matrix()?;
            if m.rows != n || m.cols != n {
                return Err(Error::msg(format!("the Jacobian function returned a {}×{} matrix for {n} states", m.rows, m.cols)));
            }
            Some(m)
        }
    };
    let Some(mut j) = user else {
        let r = ode::jacobian(sys, t, z, f0, solver == Solver::Ode15s);
        return match sys.err.take() {
            Some(e) => Err(e),
            None => Ok(r),
        };
    };
    let y = sys.y_of(z);
    if let Some(m) = sys.mass_at(t, &y)? {
        j = m.solve(&j).map_err(|_| mass_singular())?;
    }
    let jz = Mat::<f64>::from_fn(n, n, |r, c| j.get(r, c) * sys.scale[c] / sys.scale[r]);
    let dt = f64::EPSILON.sqrt() * t.abs().max(1.0);
    let fp = sys.eval(t + dt, z)?;
    let ft = (0..n).map(|i| (fp[i] - f0[i]) / dt).collect();
    Ok((jz, ft))
}

/// Everything a run produces, in y units.
#[derive(Default)]
struct Run {
    t: Vec<f64>,
    y: Vec<Vec<f64>>,
    /// The steps, with derivatives, for deval.
    xs: Vec<f64>,
    ys: Vec<Vec<f64>>,
    yps: Vec<Vec<f64>>,
    /// The solution at 1/4, 1/2 and 3/4 of each step, from the solver's own interpolant, so
    /// that deval is accurate between long steps (empty: deval uses cubic Hermite).
    mids: Vec<Vec<f64>>,
    te: Vec<f64>,
    ye: Vec<Vec<f64>>,
    ie: Vec<usize>,
}

/// Event function values, terminal flags and directions at (t, y).
fn events_at(it: &mut Interpreter, ev: &Function, t: f64, y: &[f64]) -> Result<(Vec<f64>, Vec<bool>, Vec<f64>)> {
    let r = it.call_function(ev, vec![Value::scalar(t), col(y)], 3)?;
    if r.len() < 3 {
        return Err(Error::msg("the Events function must return [value, isterminal, direction]"));
    }
    let v = r[0].to_matrix()?.data.into_vec();
    let spread = |m: Matrix, what: &str| -> Result<Vec<f64>> {
        match m.numel() {
            1 => Ok(vec![m.data[0]; v.len()]),
            k if k == v.len() => Ok(m.data.into_vec()),
            k => Err(Error::msg(format!("the Events function returned {} values but {k} {what}", v.len()))),
        }
    };
    let term = spread(r[1].to_matrix()?, "isterminal flags")?.into_iter().map(|x| x != 0.0).collect();
    let dir = spread(r[2].to_matrix()?, "directions")?;
    Ok((v, term, dir))
}

fn run(it: &mut Interpreter, solver: Solver, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = solver.name();
    let fun = func_of(a.first().ok_or_else(|| Error::msg(format!("{name} needs a function, a time span and an initial state")))?, "the first argument")
        .map_err(|e| e.hint("for example @(t, y) -y"))?;
    let tspan = a.get(1).ok_or_else(|| Error::msg("missing tspan, e.g. [0 10]"))?.to_matrix()?.data.into_vec();
    let y0 = a.get(2).ok_or_else(|| Error::msg("missing the initial state y0"))?.to_matrix()?.data.into_vec();
    if a.len() > 4 {
        return Err(Error::msg(format!("{name} takes (odefun, tspan, y0, options); extra parameters are not supported")).hint("capture them in the function instead: @(t, y) f(t, y, p)"));
    }
    if tspan.len() < 2 {
        return Err(Error::msg("tspan must have at least two values, [t0 tf]"));
    }
    let (t0, tf) = (tspan[0], tspan[tspan.len() - 1]);
    if t0 == tf {
        return Err(Error::msg("the first and last values of tspan must differ"));
    }
    let dir = if tf > t0 { 1.0 } else { -1.0 };
    if tspan.windows(2).any(|w| dir * (w[1] - w[0]) <= 0.0) {
        return Err(Error::msg("tspan must be strictly increasing or strictly decreasing"));
    }
    let n = y0.len();
    if n == 0 {
        return Err(Error::msg("y0 is empty"));
    }
    let mut o = read_opts(a.get(3), n)?;
    if solver != Solver::Ode15s {
        // only ode15s keeps sparse matrices sparse
        if let Some(m) = o.sparse.mass.take() {
            o.mass = Mass::Const(m.dense().clone());
        }
        if let Some(j) = o.sparse.jac.take() {
            o.jac = Jac::Const(j.dense().clone());
        }
        o.sparse.pattern = None;
    }
    if solver == Solver::Ode15s && dae::mass_is_singular(it, &o, tspan[0], &y0)? {
        let r = dae::mass_dae(it, &fun, &tspan, &y0, &o)?;
        return finish(it, name, r, n, o.events.is_some(), nargout);
    }
    let r = integrate(it, solver, &fun, &tspan, &y0, &o)?;
    finish(it, name, r, n, o.events.is_some(), nargout)
}

/// The outputs of a solver: [t, y, te, ye, ie], a solution struct, or a plot.
fn finish(it: &mut Interpreter, name: &str, r: Run, n: usize, has_events: bool, nargout: usize) -> Result<Vec<Value>> {
    let mut tcol = Matrix::col_vec(r.t.clone());
    let mut ymat = Matrix::zeros(r.t.len(), n);
    for (row, y) in r.y.iter().enumerate() {
        for c in 0..n {
            ymat.set(row, c, y[c]);
        }
    }
    if nargout == 0 {
        it.call_named("plot", vec![Value::Num(std::mem::replace(&mut tcol, Matrix::empty())), Value::Num(ymat)], 0)?;
        return Ok(vec![]);
    }
    if nargout == 1 {
        let m = r.xs.len();
        let grid = |v: &[Vec<f64>]| {
            let mut out = Matrix::zeros(n, v.len());
            for (c, y) in v.iter().enumerate() {
                for k in 0..n {
                    out.set(k, c, y[k]);
                }
            }
            out
        };
        let mut fields = vec![
            ("solver".to_string(), Value::Str(name.into())),
            ("x".to_string(), Value::Num(Matrix::row_vec(r.xs.clone()))),
            ("y".to_string(), Value::Num(grid(&r.ys))),
            ("yp".to_string(), Value::Num(grid(&r.yps))),
        ];
        if !r.mids.is_empty() && r.mids.len() == 3 * m.saturating_sub(1) {
            fields.push(("idata".into(), struct_val(StructArray::scalar(vec![("ymid".into(), Value::Num(grid(&r.mids)))]))));
        }
        if has_events {
            fields.push(("xe".into(), Value::Num(Matrix::row_vec(r.te.clone()))));
            fields.push(("ye".into(), Value::Num(grid(&r.ye))));
            fields.push(("ie".into(), Value::Num(Matrix::row_vec(r.ie.iter().map(|&i| i as f64 + 1.0).collect()))));
        }
        fields.push(("stats".into(), struct_val(StructArray::scalar(vec![("nsteps".into(), Value::scalar(m.saturating_sub(1) as f64))]))));
        return Ok(vec![struct_val(StructArray::scalar(fields))]);
    }
    let mut ye = Matrix::zeros(r.te.len(), n);
    for (row, y) in r.ye.iter().enumerate() {
        for c in 0..n {
            ye.set(row, c, y[c]);
        }
    }
    Ok(vec![
        Value::Num(tcol),
        Value::Num(ymat),
        Value::Num(Matrix::col_vec(r.te.clone())),
        Value::Num(ye),
        Value::Num(Matrix::col_vec(r.ie.iter().map(|&i| i as f64 + 1.0).collect())),
    ])
}

fn integrate(it: &mut Interpreter, solver: Solver, fun: &Rc<Function>, tspan: &[f64], y0: &[f64], o: &Opts) -> Result<Run> {
    let n = y0.len();
    let (t0, tf) = (tspan[0], tspan[tspan.len() - 1]);
    let dir = if tf > t0 { 1.0 } else { -1.0 };
    let span = (tf - t0).abs();
    let scale: Vec<f64> = (0..n).map(|i| if o.atol.len() == 1 { o.atol[0] } else { o.atol[i] }).collect();
    let rtol = o.rtol;
    let mut sys = Sys { it, fun: fun.clone(), scale, mass: &o.mass, err: None };
    let mut z: Vec<f64> = y0.iter().zip(&sys.scale).map(|(y, s)| y / s).collect();
    let mut t = t0;
    let mut f0 = sys.eval(t, &z)?;
    // ode15s with a sparse iteration matrix (JPattern, sparse Jacobian or mass matrix)
    let sp = if solver == Solver::Ode15s && o.sparse.active() { Some(sparse::setup(&o.sparse, &sys.scale)?) } else { None };
    if let Some(c) = sp.as_ref().filter(|c| c.has_mass()) {
        f0 = c.rate(&f0);
    }
    let mut sjac: Option<(numera_core::sparse::SparseMatrix, Vec<f64>)> = None;
    let max_step = o.max_step.unwrap_or(0.1 * span).abs().min(span);
    let mut h = match o.initial_step {
        Some(h) => h.abs(),
        None => ode::initial_step(&z, &f0, rtol, 1.0),
    }
    .min(max_step)
    .max(16.0 * f64::EPSILON * t0.abs().max(span));
    let refine = if tspan.len() > 2 { 1 } else { o.refine.unwrap_or(if solver == Solver::Ode45 { 4 } else { 1 }) };

    let mut run = Run::default();
    let to_y = |sys: &Sys, z: &[f64]| sys.y_of(z);
    let to_yp = |sys: &Sys, f: &[f64]| f.iter().zip(&sys.scale).map(|(f, s)| f * s).collect::<Vec<f64>>();
    run.t.push(t0);
    run.y.push(y0.to_vec());
    run.xs.push(t0);
    run.ys.push(y0.to_vec());
    run.yps.push(to_yp(&sys, &f0));
    let mut next_out = 1; // index into tspan for a list of output times
    let mut gprev = match &o.events {
        Some(ev) => Some(events_at(sys.it, ev, t0, y0)?),
        None => None,
    };
    let p = solver.exponent();
    let mut jac: Option<(Mat<f64>, Vec<f64>)> = None;
    let mut steps = 0usize;
    let mut tmp = vec![0.0; n];
    let mut hist = adams::History { t: vec![t0], f: vec![f0.clone()], order: 1, fails: 0 };
    loop {
        sys.it.check_interrupt()?;
        let left = dir * (tf - t);
        if left <= 0.0 {
            break;
        }
        let hmin = 16.0 * f64::EPSILON * t.abs().max(1e-300);
        h = h.min(max_step);
        if 1.1 * h >= left {
            h = left;
        }
        if let Some(c) = &sp {
            if sjac.is_none() {
                sjac = Some(sparse::jacobian(&mut sys, c, &o.jac, t, &z, &f0)?);
            }
        } else if solver.stiff() && jac.is_none() {
            jac = Some(jacobian(&mut sys, &o.jac, solver, t, &z, &f0)?);
        }
        let hs = dir * h;
        let mut ab: Option<adams::AdamsStep> = None;
        let step = match solver {
            Solver::Ode113 => {
                let s = adams::step(&mut sys, &hist, t, &z, hs, rtol, 1.0);
                let st = Step { x1: s.y1.clone(), f1: s.f1.clone(), err: s.err, dense: Dense::None };
                ab = Some(s);
                Some(st)
            }
            Solver::Ode45 => Some(ode::dopri_step(&mut sys, t, &z, &f0, hs, rtol, 1.0)),
            Solver::Ode23 => Some(bs23_step(&mut sys, t, &z, &f0, hs, rtol, 1.0)),
            Solver::Ode23s => {
                let (j, ft) = jac.as_ref().expect("jacobian");
                ode::rosenbrock_step(&mut sys, t, &z, &f0, j, ft, hs, rtol, 1.0)
            }
            Solver::Ode15s if sp.is_some() => {
                let (j, ft) = sjac.as_ref().expect("sparse jacobian");
                sparse::rodas4_step(&mut sys, sp.as_ref().expect("sparse"), t, &z, &f0, j, ft, hs, rtol)?
            }
            Solver::Ode15s => {
                let (j, ft) = jac.as_ref().expect("jacobian");
                ode::rodas4_step(&mut sys, t, &z, &f0, j, ft, hs, rtol, 1.0)
            }
        };
        if let Some(e) = sys.err.take() {
            return Err(e);
        }
        steps += 1;
        if steps > 5_000_000 {
            return Err(Error::msg(format!("{}: too many steps", solver.name())).hint(if solver.stiff() { "check the problem and tolerances" } else { "the problem may be stiff: try ode15s or ode23s" }));
        }
        let err = step.as_ref().map_or(f64::INFINITY, |s| s.err);
        if err.is_nan() || err > 1.0 {
            let fac = match &ab {
                _ if !err.is_finite() => 0.25,
                Some(s) => {
                    hist.order = s.next_order;
                    hist.fails += 1;
                    s.factor
                }
                None => (0.9 * err.powf(-1.0 / p)).clamp(0.1, 0.9),
            };
            h *= fac;
            if h < hmin {
                sys.it.print(&format!(
                    "warning: {}: unable to meet integration tolerances without reducing the step size below the smallest value allowed ({:.3e}) at time t = {t}\n",
                    solver.name(),
                    hmin
                ));
                break;
            }
            continue;
        }
        let step = step.expect("accepted step");
        let tnew = t + hs;
        let dense = match step.dense {
            Dense::None if ab.is_some() => {
                let s = ab.as_ref().expect("adams step");
                StepDense::Adams { z0: z.clone(), h: hs, nodes: s.nodes.clone(), fs: s.fs.clone() }
            }
            Dense::None => StepDense::Hermite { z0: z.clone(), f0: f0.clone(), z1: step.x1.clone(), f1: step.f1.clone(), h: hs },
            d => StepDense::Sim(d),
        };
        // events in this step: locate each crossing on the dense output
        let mut stop_at: Option<f64> = None;
        if let (Some(ev), Some((gp, _, _))) = (&o.events, &gprev) {
            let y1 = to_y(&sys, &step.x1);
            let (g1, term, edir) = events_at(sys.it, ev, tnew, &y1)?;
            let mut found: Vec<(f64, usize)> = Vec::new();
            for i in 0..g1.len().min(gp.len()) {
                let (a, b) = (gp[i], g1[i]);
                let up = a < 0.0 && b >= 0.0;
                let down = a > 0.0 && b <= 0.0;
                if (up && edir[i] >= 0.0) || (down && edir[i] <= 0.0) {
                    // Illinois regula falsi on s in [0, 1]
                    let (mut sl, mut sr, mut gl, mut gr) = (0.0, 1.0, a, b);
                    let mut side = 0;
                    for _ in 0..100 {
                        if (sr - sl) * h <= 4.0 * f64::EPSILON * t.abs().max(tnew.abs()).max(h) {
                            break;
                        }
                        let mut s = sr - gr * (sr - sl) / (gr - gl);
                        if !(s > sl && s < sr) {
                            s = 0.5 * (sl + sr);
                        }
                        dense.eval(s, &mut tmp);
                        let ys = to_y(&sys, &tmp);
                        let gs = events_at(sys.it, ev, t + s * hs, &ys)?.0[i];
                        if gs == 0.0 {
                            sr = s;
                            break;
                        }
                        if gs.signum() == gr.signum() {
                            sr = s;
                            gr = gs;
                            if side == 1 {
                                gl /= 2.0;
                            }
                            side = 1;
                        } else {
                            sl = s;
                            gl = gs;
                            if side == -1 {
                                gr /= 2.0;
                            }
                            side = -1;
                        }
                    }
                    found.push((sr, i));
                }
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (s, i) in found {
                if let Some(st) = stop_at {
                    if s > st {
                        break;
                    }
                }
                dense.eval(s, &mut tmp);
                run.te.push(t + s * hs);
                run.ye.push(to_y(&sys, &tmp));
                run.ie.push(i);
                if term[i] && stop_at.is_none() {
                    stop_at = Some(s);
                }
            }
            gprev = Some((g1, term, edir));
        }
        let smax = stop_at.unwrap_or(1.0);
        // output
        if tspan.len() > 2 {
            while next_out < tspan.len() && dir * (tspan[next_out] - (t + smax * hs)) <= 0.0 {
                let s = (tspan[next_out] - t) / hs;
                if s >= 1.0 && stop_at.is_none() {
                    tmp.copy_from_slice(&step.x1);
                } else {
                    dense.eval(s, &mut tmp);
                }
                run.t.push(tspan[next_out]);
                run.y.push(to_y(&sys, &tmp));
                next_out += 1;
            }
        } else {
            for k in 1..refine {
                let s = k as f64 / refine as f64;
                if s >= smax {
                    break;
                }
                dense.eval(s, &mut tmp);
                run.t.push(t + s * hs);
                run.y.push(to_y(&sys, &tmp));
            }
            if stop_at.is_none() {
                run.t.push(tnew);
                run.y.push(to_y(&sys, &step.x1));
            }
        }
        if let Some(s) = stop_at {
            // a terminal event ends the run at the event
            let te = *run.te.last().expect("event");
            dense.eval(s, &mut tmp);
            let ye = to_y(&sys, &tmp);
            if run.t.last() != Some(&te) {
                run.t.push(te);
                run.y.push(ye.clone());
            }
            let fe = sys.eval(te, &tmp)?;
            for q in [0.25, 0.5, 0.75] {
                dense.eval(q * s, &mut tmp);
                run.mids.push(to_y(&sys, &tmp));
            }
            run.xs.push(te);
            run.ys.push(ye);
            run.yps.push(to_yp(&sys, &fe));
            break;
        }
        for q in [0.25, 0.5, 0.75] {
            dense.eval(q, &mut tmp);
            run.mids.push(to_y(&sys, &tmp));
        }
        t = tnew;
        z = step.x1;
        f0 = step.f1;
        run.xs.push(t);
        run.ys.push(to_y(&sys, &z));
        run.yps.push(to_yp(&sys, &f0));
        jac = None;
        sjac = None;
        let fac = match &ab {
            Some(s) => {
                hist.t.push(t);
                hist.f.push(f0.clone());
                if hist.t.len() > adams::MAX_ORDER + 1 {
                    hist.t.remove(0);
                    hist.f.remove(0);
                }
                hist.order = s.next_order;
                hist.fails = 0;
                s.factor
            }
            None if err == 0.0 => 5.0,
            None => (0.9 * err.powf(-1.0 / p)).clamp(0.2, 5.0),
        };
        h *= fac;
    }
    Ok(run)
}

fn deval(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    // deval(sol, x) or deval(x, sol)
    let (s, x) = match (a.first(), a.get(1)) {
        (Some(Value::Struct(s)), Some(x)) => (s.clone(), x.to_matrix()?),
        (Some(x), Some(Value::Struct(s))) => (s.clone(), x.to_matrix()?),
        _ => return Err(Error::msg("deval needs a solution struct from sol = ode45(...) and the times")),
    };
    let field = |name: &str| -> Result<Matrix> { s.get(0, name).ok_or_else(|| Error::msg("deval needs the struct returned by sol = ode45(...) (or another ODE solver)"))?.to_matrix() };
    let (xs, ys, yps) = (field("x")?.data, field("y")?, field("yp")?);
    let n = ys.rows;
    let mids = match s.get(0, "idata") {
        Some(Value::Struct(d)) => d.get(0, "ymid").map(|v| v.to_matrix()).transpose()?.filter(|m| m.rows == n && m.cols == 3 * xs.len().saturating_sub(1)),
        _ => None,
    };
    let idx: Vec<usize> = match a.get(2) {
        Some(v) => v.to_matrix()?.data.iter().map(|&i| if i >= 1.0 && i as usize <= n { Ok(i as usize - 1) } else { Err(Error::msg(format!("component index {i} is out of range 1..{n}"))) }).collect::<Result<_>>()?,
        None => (0..n).collect(),
    };
    let m = xs.len();
    let (lo, hi) = (xs[0].min(xs[m - 1]), xs[0].max(xs[m - 1]));
    let mut y = Matrix::zeros(idx.len(), x.numel());
    let mut yp = Matrix::zeros(idx.len(), x.numel());
    let dir = if m > 1 && xs[m - 1] < xs[0] { -1.0 } else { 1.0 };
    for (c, &q) in x.data.iter().enumerate() {
        if q < lo - 1e-12 * hi.abs().max(1.0) || q > hi + 1e-12 * hi.abs().max(1.0) {
            return Err(Error::msg(format!("deval: t = {q} is outside the solution's interval [{lo}, {hi}]")));
        }
        // step k with x(k) <= q <= x(k+1) along the direction of integration
        let k = if m < 2 { 0 } else { xs.partition_point(|&v| dir * (v - q) <= 0.0).saturating_sub(1).min(m - 2) };
        if m < 2 {
            for (r, &i) in idx.iter().enumerate() {
                y.set(r, c, ys.get(i, 0));
                yp.set(r, c, yps.get(i, 0));
            }
            continue;
        }
        let h = xs[k + 1] - xs[k];
        let s = (q - xs[k]) / h;
        if let Some(mids) = &mids {
            for (r, &i) in idx.iter().enumerate() {
                let vals = [ys.get(i, k), mids.get(i, 3 * k), mids.get(i, 3 * k + 1), mids.get(i, 3 * k + 2), ys.get(i, k + 1), h * yps.get(i, k), h * yps.get(i, k + 1)];
                let (v, d) = sextic(&vals, s);
                y.set(r, c, v);
                yp.set(r, c, d / h);
            }
            continue;
        }
        let (s2, s3) = (s * s, s * s * s);
        for (r, &i) in idx.iter().enumerate() {
            let (z0, z1, f0, f1) = (ys.get(i, k), ys.get(i, k + 1), yps.get(i, k), yps.get(i, k + 1));
            y.set(r, c, (2.0 * s3 - 3.0 * s2 + 1.0) * z0 + (s3 - 2.0 * s2 + s) * h * f0 + (-2.0 * s3 + 3.0 * s2) * z1 + (s3 - s2) * h * f1);
            let d = ((6.0 * s2 - 6.0 * s) * z0 + (-6.0 * s2 + 6.0 * s) * z1) / h + (3.0 * s2 - 4.0 * s + 1.0) * f0 + (3.0 * s2 - 2.0 * s) * f1;
            yp.set(r, c, d);
        }
    }
    let mut out = vec![Value::Num(y)];
    if nargout >= 2 {
        out.push(Value::Num(yp));
    }
    Ok(out)
}

/// The degree-6 polynomial p on [0, 1] with p(0), p(1/4), p(1/2), p(3/4), p(1) and p'(0),
/// p'(1) given in `v` (in that order): its value and derivative at s.
fn sextic(v: &[f64; 7], s: f64) -> (f64, f64) {
    // conditions × monomials s^0..s^6, solved by Gaussian elimination with partial pivoting
    let mut a = [[0.0f64; 8]; 7];
    for (row, &x) in [0.0f64, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
        for p in 0..7 {
            a[row][p] = x.powi(p as i32);
        }
    }
    for (row, x) in [(5, 0.0f64), (6, 1.0)] {
        for p in 1..7 {
            a[row][p] = p as f64 * x.powi(p as i32 - 1);
        }
    }
    for row in 0..7 {
        a[row][7] = v[row];
    }
    for c in 0..7 {
        let piv = (c..7).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs())).expect("rows");
        a.swap(c, piv);
        for r in c + 1..7 {
            let f = a[r][c] / a[c][c];
            for k in c..8 {
                a[r][k] -= f * a[c][k];
            }
        }
    }
    let mut coef = [0.0; 7];
    for c in (0..7).rev() {
        coef[c] = (a[c][7] - (c + 1..7).map(|k| a[c][k] * coef[k]).sum::<f64>()) / a[c][c];
    }
    let (mut val, mut der) = (0.0, 0.0);
    for p in (0..7).rev() {
        val = val * s + coef[p];
    }
    for p in (1..7).rev() {
        der = der * s + p as f64 * coef[p];
    }
    (val, der)
}
