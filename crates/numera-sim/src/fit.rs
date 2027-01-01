//! Fitting a model's parameters to measured data: `simfit`.
//!
//! The parameters are workspace variables that the model's blocks refer to (set after its
//! `init` code, as in a parameter sweep). Each try simulates the model once per experiment and
//! compares the recorded signals with the data at the data's times; `lsqnonlin`
//! (Levenberg–Marquardt with bounds) minimizes the sum over the experiments and outputs of
//! w² (1 − fit/100)², where fit is the percentage of `compare` (the normalized
//! root-mean-square error: 100 (1 − ‖y − ŷ‖ / ‖y − mean(y)‖)) and w a weight (1 by default).
//!
//! Experiments: several runs of one model, each with its own data and its own workspace
//! values (`vars`, e.g. the input a From Workspace block reads). A parameter is shared by all
//! of them, or (`each`) has a value per experiment: that is how initial conditions are fitted.
//!
//! At the optimum the Jacobian gives each parameter's standard deviation (from the residual
//! variance, as for any nonlinear least squares), the correlations, and the directions that
//! the data does not determine.

use crate::engine::SimResult;
use numera_core::containers::{CellArray, StructArray};
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::strings::{self, StrArray};
use numera_core::value::{Function, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// The name the residual function is registered under while a fit runs.
const RESIDUAL: &str = "simfit_residual__";
/// The name the caller's OutputFcn is wrapped under while a fit runs.
const OUTPUT: &str = "simfit_output__";

/// One fitted quantity.
struct Param {
    name: String,
    start: f64,
    lower: f64,
    upper: f64,
    /// One value per experiment.
    each: bool,
}

/// One measured output of an experiment.
struct Output {
    /// The model's signal and the data's column.
    signal: String,
    column: String,
    y: Vec<f64>,
    /// ‖y − mean(y)‖ (‖y‖ for a constant measurement).
    norm: f64,
    weight: f64,
}

struct Experiment {
    /// The model with this run's stop time and output times.
    json: serde_json::Value,
    t: Vec<f64>,
    outputs: Vec<Output>,
    /// Workspace values for this run only.
    vars: Vec<(String, Value)>,
    /// The model with tighter tolerances (an adaptive solver), for the Jacobian.
    tight: Option<serde_json::Value>,
}

struct Problem {
    base: Option<std::path::PathBuf>,
    params: Vec<Param>,
    experiments: Vec<Experiment>,
    /// For entry k of the optimizer's vector: its parameter and experiment (None: shared).
    entries: Vec<(usize, Option<usize>)>,
    /// The optimizer works on x / scale.
    scale: Vec<f64>,
    /// The simulated outputs of the last try, per experiment and output.
    last: RefCell<Vec<Vec<Vec<f64>>>>,
}

impl Problem {
    /// The label of an entry: `J`, or `w0(2)` for experiment 2 of an `each` parameter.
    fn label(&self, k: usize) -> String {
        let (p, e) = self.entries[k];
        match e {
            Some(e) => format!("{}({})", self.params[p].name, e + 1),
            None => self.params[p].name.clone(),
        }
    }

    /// The parameter values experiment `e` runs with.
    fn values(&self, z: &[f64], e: usize) -> Vec<(String, f64)> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, (_, ex))| ex.is_none_or(|x| x == e))
            .map(|(k, &(p, _))| (self.params[p].name.clone(), z[k] * self.scale[k]))
            .collect()
    }

    fn simulate(&self, it: &mut Interpreter, z: &[f64], e: usize) -> Result<Vec<Vec<f64>>> {
        let ex = &self.experiments[e];
        let vals = self.values(z, e);
        let shown = || {
            let v = vals.iter().map(|(n, v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ");
            if self.experiments.len() > 1 { format!("experiment {} with {v}", e + 1) } else { v }
        };
        // this run's workspace values, restored afterwards
        let saved: Vec<(String, Option<Value>)> = ex.vars.iter().map(|(n, _)| (n.clone(), it.get_var(n).cloned())).collect();
        for (n, v) in &ex.vars {
            it.set_var(n, v.clone());
        }
        let m = crate::prepare_model_setting(&ex.json, it, self.base.as_deref(), &vals);
        for (n, old) in saved {
            match old {
                Some(v) => it.set_var(&n, v),
                None => it.clear_var(&n),
            }
        }
        let m = m.map_err(|err| Error::msg(format!("simfit at {}: {err}", shown())))?;
        let r = crate::simulate(&m).map_err(|err| Error::msg(format!("simfit at {}: {err}", shown())))?;
        ex.outputs.iter().map(|o| sample(&r, &o.signal, &ex.t)).collect()
    }

/// The Jacobian of the residual at z (in the optimizer's units), by central differences with
    /// a step of 1e-4 (one-sided at a bound), with the experiments' tightened tolerances.
    fn jacobian(&self, it: &mut Interpreter, z: &[f64], lb: &[f64], ub: &[f64]) -> Result<Matrix> {
        let tight = Problem {
            base: self.base.clone(),
            params: Vec::new(),
            experiments: self.experiments.iter().map(|e| Experiment { json: e.tight.clone().unwrap_or_else(|| e.json.clone()), t: e.t.clone(), outputs: e.outputs.iter().map(|o| Output { signal: o.signal.clone(), column: o.column.clone(), y: o.y.clone(), norm: o.norm, weight: o.weight }).collect(), vars: e.vars.clone(), tight: None }).collect(),
            entries: self.entries.clone(),
            scale: self.scale.clone(),
            last: RefCell::new(Vec::new()),
        };
        // labels and values need the parameters' names
        let tight = Problem { params: self.params.iter().map(|p| Param { name: p.name.clone(), start: p.start, lower: p.lower, upper: p.upper, each: p.each }).collect(), ..tight };
        let n = z.len();
        let mut cols: Vec<Vec<f64>> = Vec::with_capacity(n);
        let r0 = tight.residual(it, z)?;
        for k in 0..n {
            let h = 1e-4 * z[k].abs().max(1.0);
            let (lo, hi) = (z[k] - h, z[k] + h);
            let at = |it: &mut Interpreter, v: f64| -> Result<Vec<f64>> {
                let mut zz = z.to_vec();
                zz[k] = v;
                tight.residual(it, &zz)
            };
            let col: Vec<f64> = if lo >= lb[k] && hi <= ub[k] {
                let (a, b) = (at(it, hi)?, at(it, lo)?);
                a.iter().zip(&b).map(|(a, b)| (a - b) / (2.0 * h)).collect()
            } else if hi <= ub[k] {
                at(it, hi)?.iter().zip(&r0).map(|(a, b)| (a - b) / h).collect()
            } else {
                r0.iter().zip(&at(it, lo)?).map(|(a, b)| (a - b) / h).collect()
            };
            cols.push(col);
        }
        let m = r0.len();
        let mut j = Matrix::zeros(m, n);
        for (k, c) in cols.iter().enumerate() {
            for (i, v) in c.iter().enumerate() {
                j.set(i, k, *v);
            }
        }
        Ok(j)
    }

    fn residual(&self, it: &mut Interpreter, z: &[f64]) -> Result<Vec<f64>> {
        let mut r = Vec::new();
        let mut all = Vec::with_capacity(self.experiments.len());
        for (e, ex) in self.experiments.iter().enumerate() {
            let ys = self.simulate(it, z, e)?;
            for (o, y) in ex.outputs.iter().zip(&ys) {
                // a sample that is NaN is missing (a recorded point before its first message)
                r.extend(y.iter().zip(&o.y).filter(|(_, b)| !b.is_nan()).map(|(a, b)| o.weight * (a - b) / o.norm));
            }
            all.push(ys);
        }
        *self.last.borrow_mut() = all;
        Ok(r)
    }
}

/// x with n significant digits, for a message.
fn sig(x: f64, n: i32) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let d = (n - 1 - x.abs().log10().floor() as i32).max(0) as usize;
    let s = format!("{x:.d$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A recorded signal at the times `t`, linearly interpolated (at an event, where a time
/// appears twice, the value after it).
fn sample(r: &SimResult, name: &str, t: &[f64]) -> Result<Vec<f64>> {
    // a recording read with nrecread names element j of a vector point `block_j`; the model's
    // signal is `block[j]`
    let element = name.rsplit_once('_').filter(|(b, j)| !b.is_empty() && !j.is_empty() && j.bytes().all(|c| c.is_ascii_digit())).map(|(b, j)| format!("{b}[{j}]"));
    let y = r.signals.get(name).or_else(|| element.as_ref().and_then(|e| r.signals.get(e))).ok_or_else(|| {
        let names: Vec<&str> = r.signals.keys().map(|s| s.as_str()).collect();
        Error::msg(format!("simfit: the model records no signal `{name}` (it records {})", names.join(", "))).hint("name a scope, an outport or a To Workspace block's signal")
    })?;
    let ts = &r.t;
    let mut k = 0;
    Ok(t.iter()
        .map(|&tk| {
            while k + 1 < ts.len() && ts[k + 1] <= tk {
                k += 1;
            }
            if k + 1 >= ts.len() || ts[k] >= tk {
                return y[k];
            }
            let w = (tk - ts[k]) / (ts[k + 1] - ts[k]);
            y[k] + w * (y[k + 1] - y[k])
        })
        .collect())
}

fn numbers(v: &Value, what: &str) -> Result<Vec<f64>> {
    let m = v.to_matrix().map_err(|_| Error::msg(format!("simfit: {what} must be numbers")))?;
    Ok(m.data.to_vec())
}

/// An experiment's columns and workspace values: a struct of column vectors (with `vars`, a
/// struct of workspace values for the run) or a table, with `t` (or `time`) and one column
/// per measured signal.
/// An experiment's named columns and its workspace values.
type Columns = (Vec<(String, Vec<f64>)>, Vec<(String, Value)>);

fn columns(v: &Value, what: &str) -> Result<Columns> {
    match v {
        Value::Struct(s) if s.numel() == 1 => {
            let mut cols = Vec::new();
            let mut vars = Vec::new();
            for (n, v) in s.fields.iter().zip(&s.elems[0]) {
                if n == "vars" {
                    let Value::Struct(vs) = v else { return Err(Error::msg(format!("simfit: {what}.vars is a struct of workspace values"))) };
                    if vs.numel() != 1 {
                        return Err(Error::msg(format!("simfit: {what}.vars is one struct")));
                    }
                    vars.extend(vs.fields.iter().cloned().zip(vs.elems[0].iter().cloned()));
                } else {
                    cols.push((n.clone(), numbers(v, &format!("{what}.{n}"))?));
                }
            }
            Ok((cols, vars))
        }
        Value::Table(t) => Ok((
            t.names
                .iter()
                .zip(&t.cols)
                .filter_map(|(n, c)| match c {
                    numera_core::data::Column::Num(x) => Some((n.clone(), x.to_vec())),
                    numera_core::data::Column::Time(_, x) => Some((n.clone(), x.to_vec())),
                    _ => None,
                })
                .collect(),
            Vec::new(),
        )),
        _ => Err(Error::msg(format!("simfit: {what} is a struct or a table with t and the measured signals"))),
    }
}

fn number_field(s: &StructArray, f: &str, what: &str) -> Result<Option<f64>> {
    match s.get(0, f) {
        None => Ok(None),
        Some(v) => {
            let x = numbers(v, what)?;
            match x.as_slice() {
                [x] => Ok(Some(*x)),
                _ => Err(Error::msg(format!("simfit: {what} is one number"))),
            }
        }
    }
}

/// The parameters: name = [start lower upper] (the bounds optional), or
/// struct("start", s, "lower", l, "upper", u, "each", true).
fn read_params(params: &Value) -> Result<Vec<Param>> {
    let Value::Struct(ps) = params else {
        return Err(Error::msg("simfit: the parameters are a struct: struct(\"J\", [start lower upper], …)"));
    };
    if ps.numel() != 1 || ps.fields.is_empty() {
        return Err(Error::msg("simfit: the parameters are one struct with at least one field"));
    }
    let mut out = Vec::new();
    for (n, v) in ps.fields.iter().zip(&ps.elems[0]) {
        let (start, lower, upper, each) = match v {
            Value::Struct(s) => {
                for f in &s.fields {
                    if !matches!(f.as_str(), "start" | "lower" | "upper" | "each") {
                        return Err(Error::msg(format!("simfit: the parameter {n} has an unknown field `{f}`")).hint("use start, lower, upper and each"));
                    }
                }
                let start = number_field(s, "start", &format!("{n}.start"))?.ok_or_else(|| Error::msg(format!("simfit: the parameter {n} needs a start")))?;
                let each = match s.get(0, "each") {
                    None => false,
                    Some(v) => v.to_matrix().map(|m| m.data.first().copied().unwrap_or(0.0) != 0.0).map_err(|_| Error::msg(format!("simfit: {n}.each is true or false")))?,
                };
                (start, number_field(s, "lower", &format!("{n}.lower"))?.unwrap_or(f64::NEG_INFINITY), number_field(s, "upper", &format!("{n}.upper"))?.unwrap_or(f64::INFINITY), each)
            }
            v => match numbers(v, &format!("the parameter {n}"))?.as_slice() {
                [s] => (*s, f64::NEG_INFINITY, f64::INFINITY, false),
                [s, l] => (*s, *l, f64::INFINITY, false),
                [s, l, u] => (*s, *l, *u, false),
                _ => return Err(Error::msg(format!("simfit: the parameter {n} is [start], [start lower], [start lower upper] or a struct"))),
            },
        };
        if !(lower <= start && start <= upper) || !start.is_finite() {
            return Err(Error::msg(format!("simfit: the start of {n} ({start}) must be finite and within its bounds [{lower}, {upper}]")));
        }
        out.push(Param { name: n.clone(), start, lower, upper, each });
    }
    Ok(out)
}

/// Options: outputs (names, or a struct from the model's signal to the data's column),
/// weights (a struct by signal); the rest go to lsqnonlin.
type Opts = (Option<Vec<(String, String)>>, Vec<(String, f64)>, Vec<(String, Value)>);

fn read_opts(o: Option<&Value>) -> Result<Opts> {
    let (mut outputs, mut weights, mut lsq) = (None, Vec::new(), Vec::new());
    let Some(o) = o else { return Ok((outputs, weights, lsq)) };
    let Value::Struct(o) = o else { return Err(Error::msg("simfit: the options are a struct")) };
    for (n, v) in o.fields.iter().zip(&o.elems[0]) {
        match n.as_str() {
            "outputs" => {
                outputs = Some(match v {
                    Value::Struct(m) if m.numel() == 1 => m
                        .fields
                        .iter()
                        .zip(&m.elems[0])
                        .map(|(sig, col)| Ok((sig.clone(), strings::elems(col).and_then(|e| e.2.into_iter().next()).ok_or_else(|| Error::msg(format!("simfit: outputs.{sig} names a data column")))?)))
                        .collect::<Result<_>>()?,
                    Value::Cell(c) => c.strings().ok_or_else(|| Error::msg("simfit: outputs is a list of signal names"))?.iter().map(|s| (s.to_string(), s.to_string())).collect(),
                    v => strings::elems(v).ok_or_else(|| Error::msg("simfit: outputs is a list of signal names"))?.2.into_iter().map(|s| (s.clone(), s)).collect(),
                })
            }
            "weights" => {
                let Value::Struct(w) = v else { return Err(Error::msg("simfit: weights is a struct: a number per signal")) };
                for (sig, x) in w.fields.iter().zip(&w.elems[0]) {
                    let x = numbers(x, &format!("weights.{sig}"))?;
                    match x.as_slice() {
                        [x] if *x >= 0.0 => weights.push((sig.clone(), *x)),
                        _ => return Err(Error::msg(format!("simfit: weights.{sig} is one number, 0 or more"))),
                    }
                }
            }
            _ => lsq.push((n.clone(), v.clone())),
        }
    }
    Ok((outputs, weights, lsq))
}

/// `[p, info] = simfit(model, data, params, opts)`.
pub fn simfit(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let [model, data, params, rest @ ..] = a.as_slice() else {
        return Err(Error::msg("simfit: needs the model, the data and the parameters").hint("simfit(\"motor.nsim\", data, struct(\"J\", [1e-3 1e-6 1]))"));
    };
    let src = model.as_str().map_err(|_| Error::msg("simfit: the model is a file name or its JSON text"))?.to_string();
    let (json, base): (serde_json::Value, Option<std::path::PathBuf>) = if src.trim_start().starts_with('{') {
        (serde_json::from_str(&src).map_err(|e| Error::msg(format!("simfit: invalid model: {e}")))?, None)
    } else {
        let text = std::fs::read_to_string(&src).map_err(|e| Error::msg(format!("simfit: cannot read `{src}`: {e}")))?;
        (serde_json::from_str(&text).map_err(|e| Error::msg(format!("simfit: invalid model: {e}")))?, std::path::Path::new(&src).parent().map(|p| p.to_path_buf()))
    };
    let params = read_params(params)?;
    let (wanted, weights, lsq_opts) = read_opts(rest.first())?;

    // the experiments
    let runs: Vec<Value> = match data {
        Value::Cell(c) => c.data.to_vec(),
        d => vec![d.clone()],
    };
    if runs.is_empty() {
        return Err(Error::msg("simfit: no experiments in the data"));
    }
    let several = runs.len() > 1 || matches!(data, Value::Cell(_));
    let start_vals: Vec<(String, f64)> = params.iter().map(|p| (p.name.clone(), p.start)).collect();
    let mut experiments = Vec::new();
    for (e, run) in runs.iter().enumerate() {
        let what = if several { format!("data{{{}}}", e + 1) } else { "data".to_string() };
        let (cols, vars) = columns(run, &what)?;
        let ti = cols.iter().position(|(n, _)| n == "t" || n == "time" || n == "Time").ok_or_else(|| Error::msg(format!("simfit: {what} needs a column t (or time) of the sample times")))?;
        let t = cols[ti].1.clone();
        if t.len() < 2 || t.windows(2).any(|w| w[1] <= w[0]) || t[0] < 0.0 {
            return Err(Error::msg(format!("simfit: the times of {what} must increase, from 0 or later")));
        }
        let pairs: Vec<(String, String)> = wanted.clone().unwrap_or_else(|| cols.iter().enumerate().filter(|&(k, _)| k != ti).map(|(_, (n, _))| (n.clone(), n.clone())).collect());
        let mut outputs = Vec::new();
        for (signal, column) in pairs {
            let (_, y) = cols.iter().find(|(n, _)| *n == column).ok_or_else(|| Error::msg(format!("simfit: {what} has no column `{column}`")))?;
            if y.len() != t.len() {
                return Err(Error::msg(format!("simfit: the column {column} of {what} has {} values, t has {}", y.len(), t.len())));
            }
            // NaN is a missing sample, left out of the fit (as compare does); infinity is an error
            if y.iter().any(|v| v.is_infinite()) {
                return Err(Error::msg(format!("simfit: the column {column} of {what} has infinite values")));
            }
            let known: Vec<f64> = y.iter().copied().filter(|v| !v.is_nan()).collect();
            if known.len() < 2 {
                return Err(Error::msg(format!("simfit: the column {column} of {what} has fewer than two values that are not NaN")));
            }
            let mean = known.iter().sum::<f64>() / known.len() as f64;
            let mut norm = known.iter().map(|v| (v - mean).powi(2)).sum::<f64>().sqrt();
            if norm == 0.0 {
                // a constant measurement: relative to its size
                norm = (known.iter().map(|v| v * v).sum::<f64>()).sqrt().max(1e-300);
            }
            let weight = weights.iter().find(|(s, _)| *s == signal).map_or(1.0, |w| w.1);
            outputs.push(Output { signal, column, y: y.clone(), norm, weight });
        }
        if outputs.is_empty() {
            return Err(Error::msg(format!("simfit: {what} has no measured signal to fit: give it a column named after a signal of the model")));
        }
        // the model runs to the last sample, recording at the samples when its solver allows it
        let mut json = json.clone();
        let tmax = *t.last().unwrap();
        json["t_end"] = serde_json::json!(tmax);
        // a column named after a control on the model's top level (a knob, slider, toggle or push
        // button moved during a recorded live run) drives that control with its values, held
        // from sample to sample (NaN samples left out)
        if let Some(blocks) = json["blocks"].as_array_mut() {
            for (name, col) in cols.iter().enumerate().filter(|&(k, _)| k != ti).map(|(_, (n, c))| (n, c)) {
                if outputs.iter().any(|o: &Output| &o.column == name) {
                    continue;
                }
                let Some(b) = blocks.iter_mut().find(|b| b["id"].as_str() == Some(name.as_str()) && matches!(b["type"].as_str(), Some("knob" | "slider" | "toggle" | "push_button"))) else { continue };
                let rows: Vec<serde_json::Value> = t.iter().zip(col).filter(|(_, v)| v.is_finite()).map(|(t, v)| serde_json::json!([t, v])).collect();
                if rows.is_empty() {
                    continue;
                }
                let mut nb = serde_json::json!({"id": name, "type": "from_workspace", "data": rows, "interp": "previous"});
                for key in ["pos", "size", "rotation"] {
                    if let Some(v) = b.get(key) {
                        nb[key] = v.clone();
                    }
                }
                *b = nb;
            }
        }
        let saved: Vec<(String, Option<Value>)> = vars.iter().map(|(n, _)| (n.clone(), it.get_var(n).cloned())).collect();
        for (n, v) in &vars {
            it.set_var(n, v.clone());
        }
        let probe = crate::prepare_model_setting(&json, it, base.as_deref(), &start_vals);
        for (n, old) in saved {
            match old {
                Some(v) => it.set_var(&n, v),
                None => it.clear_var(&n),
            }
        }
        let probe = probe.map_err(|err| Error::msg(format!("simfit: {}{err}", if several { format!("experiment {}: ", e + 1) } else { String::new() })))?;
        if !probe.solver.is_fixed_step() {
            let mut ot = t.clone();
            if ot[0] > 0.0 {
                ot.insert(0, 0.0);
            }
            json["output_times"] = serde_json::json!(ot);
        }
        // the Jacobian's runs: an adaptive solver at tolerances 100 times tighter, at most 1e-10
        let tight = (!probe.solver.is_fixed_step()).then(|| {
            let (rt, at) = (json["rtol"].as_f64().unwrap_or(1e-6), json["atol"].as_f64().unwrap_or(1e-8));
            let mut j = json.clone();
            j["rtol"] = serde_json::json!((rt * 1e-2).max(1e-10).min(rt));
            j["atol"] = serde_json::json!((at * 1e-2).max(1e-14).min(at));
            j
        });
        experiments.push(Experiment { json, t, outputs, vars, tight });
    }
    let ne = experiments.len();

    // the optimizer's entries: a shared parameter once, an `each` one per experiment
    let mut entries = Vec::new();
    for (p, par) in params.iter().enumerate() {
        if par.each {
            entries.extend((0..ne).map(|e| (p, Some(e))));
        } else {
            entries.push((p, None));
        }
    }
    let n_res: usize = experiments.iter().flat_map(|e| &e.outputs).map(|o| o.y.iter().filter(|v| !v.is_nan()).count()).sum();
    if n_res <= entries.len() {
        return Err(Error::msg(format!("simfit: {n_res} measured values cannot determine {} parameters", entries.len())));
    }
    let scale: Vec<f64> = entries
        .iter()
        .map(|&(p, _)| {
            let par = &params[p];
            let bound = if par.lower.is_finite() { par.lower.abs() } else { 0.0 }.min(if par.upper.is_finite() { par.upper.abs() } else { f64::INFINITY });
            let m = par.start.abs().max(bound);
            if m > 0.0 && m.is_finite() { m } else { 1.0 }
        })
        .collect();
    let x0: Vec<f64> = entries.iter().map(|&(p, _)| params[p].start).collect();
    let lb: Vec<f64> = entries.iter().map(|&(p, _)| params[p].lower).collect();
    let ub: Vec<f64> = entries.iter().map(|&(p, _)| params[p].upper).collect();
    let prob = Rc::new(Problem { base, params, experiments, entries, scale: scale.clone(), last: RefCell::new(Vec::new()) });

    // lsqnonlin on the residual, registered for the length of the fit
    let p2 = prob.clone();
    it.register(RESIDUAL, "(used by simfit while it runs)", move |it, a, _| {
        let z = a.first().ok_or_else(|| Error::msg("simfit: no parameters"))?.to_matrix()?.data.to_vec();
        let r = p2.residual(it, &z)?;
        let n = r.len();
        Ok(vec![Value::Num(Matrix::new(n, 1, r))])
    });
    let col = |v: Vec<f64>| Value::Num(Matrix::new(v.len(), 1, v));
    let z0: Vec<f64> = x0.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let zl: Vec<f64> = lb.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let zu: Vec<f64> = ub.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let mut args = vec![Value::Func(Rc::new(Function::Named(RESIDUAL.into()))), col(z0), col(zl.clone()), col(zu.clone())];
    // the caller's OutputFcn sees the parameters in their own units (in the order of
    // info.names), not the optimizer's scaled ones; optimValues and state as lsqnonlin gives them
    let mut lsq_opts = lsq_opts;
    if let Some(k) = lsq_opts.iter().position(|(n, _)| n == "OutputFcn") {
        let fns: Vec<Value> = match &lsq_opts[k].1 {
            Value::Cell(c) => c.data.to_vec(),
            v => vec![v.clone()],
        };
        if fns.iter().any(|f| !matches!(f, Value::Func(_))) {
            return Err(Error::msg("simfit: OutputFcn must be a function handle or a cell array of them"));
        }
        let sc = scale.clone();
        it.register(OUTPUT, "(used by simfit while it runs)", move |it, a, _| {
            let z = a.first().ok_or_else(|| Error::msg("simfit: no parameters"))?.to_matrix()?.data.to_vec();
            let x: Vec<f64> = z.iter().zip(&sc).map(|(z, s)| z * s).collect();
            let n = x.len();
            let mut stop = false;
            for f in &fns {
                let Value::Func(f) = f else { unreachable!() };
                let mut args = vec![Value::Num(Matrix::new(n, 1, x.clone()))];
                args.extend(a.iter().skip(1).cloned());
                let r = it.call_function(f, args, 1)?;
                stop |= r.first().is_some_and(Value::is_true);
            }
            Ok(vec![Value::boolean(stop)])
        });
        lsq_opts[k].1 = Value::Func(Rc::new(Function::Named(OUTPUT.into())));
    }
    if !lsq_opts.is_empty() {
        args.push(Value::Struct(Rc::new(StructArray::scalar(lsq_opts))));
    }
    let out = it.call_function(&Function::Named("lsqnonlin".into()), args, 7)?;
    let z = out[0].to_matrix()?.data.to_vec();
    let exitflag = out.get(3).and_then(|v| v.to_matrix().ok()).map_or(0.0, |m| m.data[0]);
    let iterations = match out.get(4) {
        Some(Value::Struct(s)) => s.get(0, "iterations").and_then(|v| v.to_matrix().ok()).map_or(0.0, |m| m.data[0]),
        _ => 0.0,
    };
    // the residual and outputs at the optimum (the last try may have been a probe)
    let r = prob.residual(it, &z)?;
    let ys = prob.last.borrow().clone();
    // the Jacobian at the optimum, by central differences of a size that the solver's error
    // does not swamp (lsqnonlin's forward differences take steps of about 1e-8, comparable
    // with an adaptive solver's error, which made the answer depend on where the fit stopped)
    let jac = Some(prob.jacobian(it, &z, &zl, &zu)?);

    // uncertainty from the Jacobian (in z), as cov = σ² (JᵀJ)⁺
    let nk = prob.entries.len();
    let resnorm: f64 = r.iter().map(|v| v * v).sum();
    let sigma2 = resnorm / (r.len() - nk) as f64;
    let x: Vec<f64> = z.iter().zip(&scale).map(|(z, s)| z * s).collect();
    let mut std = vec![f64::NAN; nk];
    let mut corr = Matrix::zeros(nk, nk);
    for i in 0..nk {
        for j in 0..nk {
            corr.set(i, j, if i == j { 1.0 } else { f64::NAN });
        }
    }
    let mut determined = vec![true; nk];
    let mut notes: Vec<String> = Vec::new();
    if let Some(j) = jac {
        // a parameter whose own column barely moves the outputs: moving it by its whole size
        // (the optimizer's units) changes them by less than 1% of their variation (the
        // residual is normalized by it)
        let norms: Vec<f64> = (0..nk).map(|k| (0..j.rows).map(|i| j.get(i, k).powi(2)).sum::<f64>().sqrt()).collect();
        let live: Vec<usize> = (0..nk).filter(|&k| norms[k] >= 0.01).collect();
        for k in 0..nk {
            if norms[k] < 0.01 {
                determined[k] = false;
                notes.push(format!("the data cannot determine {}: the outputs do not change with it", prob.label(k)));
            }
        }
        // the others: the Gram matrix of their columns normalized to length 1 (a correlation
        // matrix of their effects, independent of their scales). A small eigenvalue is a
        // combination of them that the outputs do not see: they act only together, as two
        // inertias on one shaft do through their sum
        let nl = live.len();
        let mut g = Matrix::zeros(nl, nl);
        for (a, &ka) in live.iter().enumerate() {
            for (b, &kb) in live.iter().enumerate() {
                g.set(a, b, (0..j.rows).map(|i| j.get(i, ka) * j.get(i, kb)).sum::<f64>() / (norms[ka] * norms[kb]));
            }
        }
        let mut cov = Matrix::zeros(nk, nk);
        if nl > 0 {
            let (vecs, vals) = g.eig_symmetric_vectors().map_err(|e| Error::msg(format!("simfit: {}", e.message)))?;
            let small = |l: f64| l < 1e-6;
            for (e, &l) in vals.iter().enumerate() {
                if small(l) {
                    let mut involved: Vec<usize> = (0..nl).filter(|&a| vecs.get(a, e).abs() > 0.3).collect();
                    involved.sort_by(|&a, &b| vecs.get(b, e).abs().total_cmp(&vecs.get(a, e).abs()));
                    for &a in &involved {
                        determined[live[a]] = false;
                    }
                    let list: Vec<String> = involved.iter().map(|&a| prob.label(live[a])).collect();
                    notes.push(if list.len() == 1 {
                        format!("the data cannot determine {}: the outputs do not change with it", list[0])
                    } else {
                        format!("the data cannot determine {} apart: only a combination of them changes the outputs", list.join(" and "))
                    });
                }
            }
            // cov = D⁻¹ G⁺ D⁻¹ over the determined directions (a pseudo-inverse)
            for (e, &l) in vals.iter().enumerate() {
                if !small(l) {
                    for a in 0..nl {
                        for b in 0..nl {
                            let (ka, kb) = (live[a], live[b]);
                            cov.set(ka, kb, cov.get(ka, kb) + vecs.get(a, e) * vecs.get(b, e) / (l * norms[ka] * norms[kb]));
                        }
                    }
                }
            }
        }
        for a in 0..nk {
            if determined[a] {
                std[a] = (sigma2 * cov.get(a, a)).sqrt() * scale[a];
            }
        }
        for a in 0..nk {
            for b in 0..nk {
                if a != b && determined[a] && determined[b] {
                    corr.set(a, b, cov.get(a, b) / (cov.get(a, a) * cov.get(b, b)).sqrt());
                }
            }
        }
        for a in 0..nk {
            // relative to the value, or to the parameter's scale (its start or bounds) where the
            // value is at or near 0
            if determined[a] && std[a].is_finite() && std[a] > 0.5 * x[a].abs().max(scale[a]) {
                notes.push(format!("{} is poorly determined: ±{} for {} (one standard deviation)", prob.label(a), sig(std[a], 2), sig(x[a], 4)));
            }
            for b in a + 1..nk {
                let c = corr.get(a, b);
                if c.abs() > 0.99 && determined[a] && determined[b] {
                    notes.push(format!("{} and {} are strongly correlated ({c:.3}): the data mostly fixes a combination of them", prob.label(a), prob.label(b)));
                }
            }
        }
    }
    for k in 0..nk {
        let tol = 1e-9 * scale[k];
        let b = if (x[k] - lb[k]).abs() <= tol { Some("lower") } else if (x[k] - ub[k]).abs() <= tol { Some("upper") } else { None };
        if let Some(b) = b {
            notes.push(format!("{} is at its {b} bound ({}): the best fit may lie beyond it, and its uncertainty is not meaningful", prob.label(k), x[k]));
        }
    }
    if exitflag <= 0.0 {
        notes.push(if exitflag == -1.0 {
            "stopped by OutputFcn: the values are the best so far".to_string()
        } else {
            format!("the optimizer stopped before converging (exitflag {exitflag}): raise MaxIterations or start closer")
        });
    }

    // per parameter: a number, or a row with one per experiment
    let row = |v: Vec<f64>| if v.len() == 1 { Value::scalar(v[0]) } else { Value::Num(Matrix::new(1, v.len(), v)) };
    let per_param = |f: &dyn Fn(usize) -> f64| -> Value {
        Value::Struct(Rc::new(StructArray::scalar(
            prob.params.iter().enumerate().map(|(p, par)| (par.name.clone(), row((0..nk).filter(|&k| prob.entries[k].0 == p).map(f).collect()))).collect(),
        )))
    };
    let mut result = vec![per_param(&|k| x[k])];
    if nargout >= 2 {
        let ci = Value::Struct(Rc::new(StructArray::scalar(
            prob.params
                .iter()
                .enumerate()
                .map(|(p, par)| {
                    let ks: Vec<usize> = (0..nk).filter(|&k| prob.entries[k].0 == p).collect();
                    let mut m = Matrix::zeros(ks.len(), 2);
                    for (i, &k) in ks.iter().enumerate() {
                        m.set(i, 0, x[k] - 1.96 * std[k]);
                        m.set(i, 1, x[k] + 1.96 * std[k]);
                    }
                    (par.name.clone(), Value::Num(m))
                })
                .collect(),
        )));
        let det = Value::Struct(Rc::new(StructArray::scalar(
            prob.params
                .iter()
                .enumerate()
                .map(|(p, par)| {
                    let d: Vec<bool> = (0..nk).filter(|&k| prob.entries[k].0 == p).map(|k| determined[k]).collect();
                    (par.name.clone(), if d.len() == 1 { Value::boolean(d[0]) } else { Value::Bool(Matrix::new(1, d.len(), d.iter().map(|&b| b as u8 as f64).collect())) })
                })
                .collect(),
        )));
        // fit per signal (a row over the experiments), and the simulated signals per experiment
        let mut signals: Vec<String> = Vec::new();
        for ex in &prob.experiments {
            for o in &ex.outputs {
                if !signals.contains(&o.signal) {
                    signals.push(o.signal.clone());
                }
            }
        }
        let fits = signals
            .iter()
            .map(|s| {
                let v: Vec<f64> = prob
                    .experiments
                    .iter()
                    .zip(&ys)
                    .map(|(ex, y)| {
                        ex.outputs.iter().zip(y).find(|(o, _)| o.signal == *s).map_or(f64::NAN, |(o, y)| {
                            let e = y.iter().zip(&o.y).filter(|(_, b)| !b.is_nan()).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
                            100.0 * (1.0 - e / o.norm)
                        })
                    })
                    .collect();
                (s.clone(), row(v))
            })
            .collect();
        let sims: Vec<Value> = prob
            .experiments
            .iter()
            .zip(&ys)
            .map(|(ex, y)| {
                let fields = std::iter::once(("t".to_string(), col(ex.t.clone()))).chain(ex.outputs.iter().zip(y).map(|(o, y)| (o.signal.clone(), col(y.clone())))).collect();
                Value::Struct(Rc::new(StructArray::scalar(fields)))
            })
            .collect();
        let sim = if several { Value::Cell(Rc::new(CellArray::row(sims))) } else { sims.into_iter().next().unwrap() };
        let labels: Vec<String> = (0..nk).map(|k| prob.label(k)).collect();
        let columns_used: Vec<String> = prob.experiments[0].outputs.iter().map(|o| o.column.clone()).collect();
        let info = StructArray::scalar(vec![
            ("fit".into(), Value::Struct(Rc::new(StructArray::scalar(fits)))),
            ("std".into(), per_param(&|k| std[k])),
            ("ci95".into(), ci),
            ("determined".into(), det),
            ("names".into(), Value::Strs(Rc::new(StrArray { rows: 1, cols: nk, data: labels }))),
            ("columns".into(), Value::Strs(Rc::new(StrArray { rows: 1, cols: columns_used.len(), data: columns_used }))),
            ("correlation".into(), Value::Num(corr)),
            ("notes".into(), Value::Cell(Rc::new(CellArray::column(notes.into_iter().map(|n| strings::column(vec![n])).collect())))),
            ("resnorm".into(), Value::scalar(resnorm)),
            ("exitflag".into(), Value::scalar(exitflag)),
            ("iterations".into(), Value::scalar(iterations)),
            ("sim".into(), sim),
        ]);
        result.push(Value::Struct(Rc::new(info)));
    }
    Ok(result)
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "simfit",
        "p = simfit(model, data, params) — fit parameters of a block model (physical or not) to measured data.\n  model is a file name or its JSON; its blocks use the parameters as workspace variables (set after its init code).\n  data is a struct or a table with t (the sample times) and one column per measured signal, named as the model's\n  scope, outport or To Workspace block (a recorded run read into a table works as it is; NaN samples, such as a\n  recorded point before its first message, are left out, and a column named after a knob, slider, toggle or\n  push button drives it, as it was moved during the recorded run); a cell array of them is\n  several experiments, and a struct's field vars holds workspace values for that run only (vars.Vin = [t u] for a\n  From Workspace input). params is struct(\"J\", [start lower upper], …) (the bounds optional), or\n  struct(\"w0\", struct(\"start\", 0, \"lower\", -10, \"upper\", 10, \"each\", true)) for one value per experiment\n  (initial conditions).\n  [p, info] = simfit(…, opts): opts.outputs picks the signals to match (names, or struct(\"w\", \"speed\") for a\n  model signal and the data column it is measured in), opts.weights weighs them (struct(\"w\", 2)); other fields go\n  to lsqnonlin (MaxIterations, Display, OutputFcn, …; an OutputFcn(x, optimValues, state) gets x in the parameters' own\n  units, in the order of info.names, and optimValues.fval is the resnorm; returning true stops with the values so far). info.fit is compare's fit percentage per signal (one per\n  experiment), 100 (1 - norm(y - yhat) / norm(y - mean(y))); info.std and info.ci95 the standard deviations and\n  95% intervals, info.correlation (over info.names), info.determined (false where the data cannot determine a\n  parameter), info.notes (why), info.sim the simulated signals at the data's times (a cell array for several\n  experiments), info.resnorm, info.exitflag and info.iterations.",
        simfit,
    );
}
