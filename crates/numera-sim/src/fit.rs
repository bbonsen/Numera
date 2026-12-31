//! Fitting a model's parameters to measured data: `simfit`.
//!
//! The parameters are workspace variables that the model's blocks refer to (set after its
//! `init` code, as in a parameter sweep). Each try simulates the model and compares the
//! recorded signals with the data at the data's times; `lsqnonlin` (Levenberg–Marquardt with
//! bounds) minimizes the sum over the outputs of (1 − fit/100)², where fit is the percentage
//! of `compare` (the normalized root-mean-square error: 100 (1 − ‖y − ŷ‖ / ‖y − mean(y)‖)).
//! At the optimum the Jacobian gives each parameter's standard deviation (from the residual
//! variance, as for any nonlinear least squares), the correlations, and the directions that
//! the data does not determine.

use crate::engine::SimResult;
use numera_core::containers::StructArray;
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::strings::{self, StrArray};
use numera_core::value::{Function, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// The name the residual function is registered under while a fit runs.
const RESIDUAL: &str = "simfit_residual__";

struct Problem {
    /// The model's JSON and the folder its data files are relative to.
    json: serde_json::Value,
    base: Option<std::path::PathBuf>,
    names: Vec<String>,
    /// The optimizer works on x / scale.
    scale: Vec<f64>,
    t: Vec<f64>,
    /// Measured outputs: signal name, values at `t`, and ‖y − mean(y)‖.
    outputs: Vec<(String, Vec<f64>, f64)>,
    /// The simulated outputs of the last try.
    last: RefCell<Vec<Vec<f64>>>,
}

impl Problem {
    fn values(&self, z: &[f64]) -> Vec<(String, f64)> {
        self.names.iter().zip(z.iter().zip(&self.scale)).map(|(n, (z, s))| (n.clone(), z * s)).collect()
    }

    fn simulate(&self, it: &mut Interpreter, z: &[f64]) -> Result<Vec<Vec<f64>>> {
        let vals = self.values(z);
        let shown = || vals.iter().map(|(n, v)| format!("{n} = {v}")).collect::<Vec<_>>().join(", ");
        let m = crate::prepare_model_setting(&self.json, it, self.base.as_deref(), &vals).map_err(|e| Error::msg(format!("simfit at {}: {e}", shown())))?;
        let r = crate::simulate(&m).map_err(|e| Error::msg(format!("simfit at {}: {e}", shown())))?;
        self.outputs.iter().map(|(name, _, _)| sample(&r, name, &self.t)).collect()
    }

    fn residual(&self, it: &mut Interpreter, z: &[f64]) -> Result<Vec<f64>> {
        let ys = self.simulate(it, z)?;
        let mut r = Vec::with_capacity(self.t.len() * ys.len());
        for ((_, meas, norm), y) in self.outputs.iter().zip(&ys) {
            r.extend(y.iter().zip(meas).map(|(a, b)| (a - b) / norm));
        }
        *self.last.borrow_mut() = ys;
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
    let y = r.signals.get(name).ok_or_else(|| {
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

/// The data's columns: a struct of column vectors or a table, with `t` (or `time`) and one
/// column per measured signal.
fn columns(v: &Value) -> Result<Vec<(String, Vec<f64>)>> {
    match v {
        Value::Struct(s) if s.numel() == 1 => s.fields.iter().zip(&s.elems[0]).map(|(n, v)| Ok((n.clone(), numbers(v, &format!("data.{n}"))?))).collect(),
        Value::Table(t) => t
            .names
            .iter()
            .zip(&t.cols)
            .filter_map(|(n, c)| match c {
                numera_core::data::Column::Num(x) => Some(Ok((n.clone(), x.clone()))),
                numera_core::data::Column::Time(_, x) => Some(Ok((n.clone(), x.clone()))),
                _ => None,
            })
            .collect(),
        _ => Err(Error::msg("simfit: the data is a struct or a table with t and the measured signals")),
    }
}

/// `[p, info] = simfit(model, data, params, opts)`.
pub fn simfit(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let [model, data, params, rest @ ..] = a.as_slice() else {
        return Err(Error::msg("simfit: needs the model, the data and the parameters").hint("simfit(\"motor.nsim\", data, struct(\"J\", [1e-3 1e-6 1]))"));
    };
    let src = model.as_str().map_err(|_| Error::msg("simfit: the model is a file name or its JSON text"))?.to_string();
    let (mut json, base): (serde_json::Value, Option<std::path::PathBuf>) = if src.trim_start().starts_with('{') {
        (serde_json::from_str(&src).map_err(|e| Error::msg(format!("simfit: invalid model: {e}")))?, None)
    } else {
        let text = std::fs::read_to_string(&src).map_err(|e| Error::msg(format!("simfit: cannot read `{src}`: {e}")))?;
        (serde_json::from_str(&text).map_err(|e| Error::msg(format!("simfit: invalid model: {e}")))?, std::path::Path::new(&src).parent().map(|p| p.to_path_buf()))
    };

    // the parameters: name = [start lower upper] (the bounds optional)
    let Value::Struct(ps) = params else {
        return Err(Error::msg("simfit: the parameters are a struct: struct(\"J\", [start lower upper], …)"));
    };
    if ps.numel() != 1 || ps.fields.is_empty() {
        return Err(Error::msg("simfit: the parameters are one struct with at least one field"));
    }
    let (mut names, mut x0, mut lb, mut ub) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (n, v) in ps.fields.iter().zip(&ps.elems[0]) {
        let x = numbers(v, &format!("the parameter {n}"))?;
        let (s, l, u) = match x.as_slice() {
            [s] => (*s, f64::NEG_INFINITY, f64::INFINITY),
            [s, l] => (*s, *l, f64::INFINITY),
            [s, l, u] => (*s, *l, *u),
            _ => return Err(Error::msg(format!("simfit: the parameter {n} is [start], [start lower] or [start lower upper]"))),
        };
        if !(l <= s && s <= u) || !s.is_finite() {
            return Err(Error::msg(format!("simfit: the start of {n} ({s}) must be finite and within its bounds [{l}, {u}]")));
        }
        names.push(n.clone());
        x0.push(s);
        lb.push(l);
        ub.push(u);
    }

    // options: outputs (the signals to match), the rest go to lsqnonlin
    let mut wanted: Option<Vec<String>> = None;
    let mut lsq_opts: Vec<(String, Value)> = Vec::new();
    if let Some(o) = rest.first() {
        let Value::Struct(o) = o else { return Err(Error::msg("simfit: the options are a struct")) };
        for (n, v) in o.fields.iter().zip(&o.elems[0]) {
            if n == "outputs" {
                wanted = Some(match v {
                    Value::Cell(c) => c.strings().ok_or_else(|| Error::msg("simfit: outputs is a list of signal names"))?.iter().map(|s| s.to_string()).collect(),
                    v => strings::elems(v).ok_or_else(|| Error::msg("simfit: outputs is a list of signal names"))?.2,
                });
            } else {
                lsq_opts.push((n.clone(), v.clone()));
            }
        }
    }

    // the data
    let cols = columns(data)?;
    let ti = cols.iter().position(|(n, _)| n == "t" || n == "time" || n == "Time").ok_or_else(|| Error::msg("simfit: the data needs a column t (or time) of the sample times"))?;
    let t = cols[ti].1.clone();
    if t.len() < 2 || t.windows(2).any(|w| w[1] <= w[0]) || t[0] < 0.0 {
        return Err(Error::msg("simfit: the data's times must increase, from 0 or later"));
    }
    let wanted = wanted.unwrap_or_else(|| cols.iter().enumerate().filter(|&(k, _)| k != ti).map(|(_, (n, _))| n.clone()).collect());
    let mut outputs = Vec::new();
    for w in &wanted {
        let (_, y) = cols.iter().find(|(n, _)| n == w).ok_or_else(|| Error::msg(format!("simfit: the data has no column `{w}`")))?;
        if y.len() != t.len() {
            return Err(Error::msg(format!("simfit: the column {w} has {} values, t has {}", y.len(), t.len())));
        }
        if y.iter().any(|v| !v.is_finite()) {
            return Err(Error::msg(format!("simfit: the column {w} has missing or infinite values")));
        }
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        let mut norm = y.iter().map(|v| (v - mean).powi(2)).sum::<f64>().sqrt();
        if norm == 0.0 {
            // a constant measurement: relative to its size
            norm = (y.iter().map(|v| v * v).sum::<f64>()).sqrt().max(1e-300);
        }
        outputs.push((w.clone(), y.clone(), norm));
    }
    if outputs.is_empty() {
        return Err(Error::msg("simfit: no measured signal to fit: give the data a column named after a signal of the model"));
    }
    let n_res = outputs.len() * t.len();
    if n_res <= names.len() {
        return Err(Error::msg(format!("simfit: {n_res} measured values cannot determine {} parameters", names.len())));
    }

    // the model runs to the last sample, recording at the samples when its solver allows it
    let tmax = *t.last().unwrap();
    json["t_end"] = serde_json::json!(tmax);
    let probe = crate::prepare_model_setting(&json, it, base.as_deref(), &names.iter().cloned().zip(x0.iter().cloned()).collect::<Vec<_>>()).map_err(|e| Error::msg(format!("simfit: {e}")))?;
    if !probe.solver.is_fixed_step() {
        let mut ot = t.clone();
        if ot[0] > 0.0 {
            ot.insert(0, 0.0);
        }
        json["output_times"] = serde_json::json!(ot);
    }

    let scale: Vec<f64> = x0.iter().zip(lb.iter().zip(&ub)).map(|(&s, (&l, &u))| {
        let m = s.abs().max(if l.is_finite() { l.abs() } else { 0.0 }.min(if u.is_finite() { u.abs() } else { f64::INFINITY }));
        if m > 0.0 && m.is_finite() { m } else { 1.0 }
    }).collect();
    let prob = Rc::new(Problem { json, base, names: names.clone(), scale: scale.clone(), t: t.clone(), outputs, last: RefCell::new(Vec::new()) });

    // lsqnonlin on the residual, registered for the length of the fit
    let p2 = prob.clone();
    it.register(RESIDUAL, "(used by simfit while it runs)", move |it, a, _| {
        let z = a.first().ok_or_else(|| Error::msg("simfit: no parameters"))?.to_matrix()?.data.clone();
        let r = p2.residual(it, &z)?;
        let n = r.len();
        Ok(vec![Value::Num(Matrix::new(n, 1, r))])
    });
    let col = |v: Vec<f64>| Value::Num(Matrix::new(v.len(), 1, v));
    let z0: Vec<f64> = x0.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let zl: Vec<f64> = lb.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let zu: Vec<f64> = ub.iter().zip(&scale).map(|(x, s)| x / s).collect();
    let mut args = vec![Value::Func(Rc::new(Function::Named(RESIDUAL.into()))), col(z0), col(zl), col(zu)];
    if !lsq_opts.is_empty() {
        args.push(Value::Struct(Rc::new(StructArray::scalar(lsq_opts))));
    }
    let out = it.call_function(&Function::Named("lsqnonlin".into()), args, 7)?;
    let z = out[0].to_matrix()?.data.clone();
    let exitflag = out.get(3).and_then(|v| v.to_matrix().ok()).map_or(0.0, |m| m.data[0]);
    let iterations = match out.get(4) {
        Some(Value::Struct(s)) => s.get(0, "iterations").and_then(|v| v.to_matrix().ok()).map_or(0.0, |m| m.data[0]),
        _ => 0.0,
    };
    let jac = out.get(6).map(|v| v.to_matrix()).transpose()?;
    // the residual and outputs at the optimum (the last try may have been a probe)
    let r = prob.residual(it, &z)?;
    let ys = prob.last.borrow().clone();

    // fit per output
    let fits: Vec<(String, Value)> = prob.outputs.iter().zip(&ys).map(|((n, meas, norm), y)| {
        let e = y.iter().zip(meas).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
        (n.clone(), Value::scalar(100.0 * (1.0 - e / norm)))
    }).collect();

    // uncertainty from the Jacobian (in z), as cov = σ² (JᵀJ)⁻¹
    let np = names.len();
    let resnorm: f64 = r.iter().map(|v| v * v).sum();
    let dof = (r.len() - np) as f64;
    let sigma2 = resnorm / dof;
    let x: Vec<f64> = z.iter().zip(&scale).map(|(z, s)| z * s).collect();
    let mut std = vec![f64::NAN; np];
    let mut corr = Matrix::zeros(np, np);
    for i in 0..np {
        for j in 0..np {
            corr.set(i, j, if i == j { 1.0 } else { f64::NAN });
        }
    }
    let mut determined = vec![true; np];
    let mut notes: Vec<String> = Vec::new();
    let at_bound: Vec<Option<&str>> = (0..np).map(|k| {
        let tol = 1e-9 * scale[k];
        if (x[k] - lb[k]).abs() <= tol { Some("lower") } else if (x[k] - ub[k]).abs() <= tol { Some("upper") } else { None }
    }).collect();
    if let Some(j) = jac {
        if j.rows == r.len() && j.cols == np {
            let mut jtj = Matrix::zeros(np, np);
            for a in 0..np {
                for b in 0..np {
                    jtj.set(a, b, (0..j.rows).map(|i| j.get(i, a) * j.get(i, b)).sum());
                }
            }
            let (vecs, vals) = jtj.eig_symmetric_vectors().map_err(|e| Error::msg(format!("simfit: {}", e.message)))?;
            let lmax = vals.iter().cloned().fold(0.0, f64::max);
            // directions the data does not see: moving the parameters along one by their whole
            // size (the optimizer's units) changes the outputs by less than 1% of their
            // variation (the residual is normalized by it, so ‖J v‖ = √λ < 0.01), or an
            // eigenvalue at round-off next to the largest. (A finite-difference Jacobian
            // through an adaptive solver carries the solver's error, so an exact zero shows up
            // as a small number, not as 0.)
            let small = |l: f64| l < 1e-4 || l <= 1e-10 * lmax || lmax == 0.0;
            for (k, &l) in vals.iter().enumerate() {
                if small(l) {
                    let mut involved: Vec<usize> = (0..np).filter(|&i| vecs.get(i, k).abs() > 0.3).collect();
                    involved.sort_by(|&a, &b| vecs.get(b, k).abs().total_cmp(&vecs.get(a, k).abs()));
                    for &i in &involved {
                        determined[i] = false;
                    }
                    let list: Vec<&str> = involved.iter().map(|&i| names[i].as_str()).collect();
                    notes.push(if list.len() == 1 {
                        format!("the data cannot determine {}: the outputs do not change with it", list[0])
                    } else {
                        format!("the data cannot determine {} apart: only a combination of them changes the outputs", list.join(" and "))
                    });
                }
            }
            // the covariance over the determined directions (a pseudo-inverse)
            let mut cov = Matrix::zeros(np, np);
            for (k, &l) in vals.iter().enumerate() {
                if !small(l) {
                    for a in 0..np {
                        for b in 0..np {
                            cov.set(a, b, cov.get(a, b) + vecs.get(a, k) * vecs.get(b, k) / l);
                        }
                    }
                }
            }
            for a in 0..np {
                if determined[a] {
                    std[a] = (sigma2 * cov.get(a, a)).sqrt() * scale[a];
                }
            }
            for a in 0..np {
                for b in 0..np {
                    if a != b && determined[a] && determined[b] {
                        corr.set(a, b, cov.get(a, b) / (cov.get(a, a) * cov.get(b, b)).sqrt());
                    }
                }
            }
            for a in 0..np {
                if determined[a] && std[a].is_finite() && std[a] > 0.5 * x[a].abs() {
                    notes.push(format!("{} is poorly determined: ±{} for {} (one standard deviation)", names[a], sig(std[a], 2), sig(x[a], 4)));
                }
                for b in a + 1..np {
                    let c = corr.get(a, b);
                    if c.abs() > 0.99 && determined[a] && determined[b] {
                        notes.push(format!("{} and {} are strongly correlated ({c:.3}): the data mostly fixes a combination of them", names[a], names[b]));
                    }
                }
            }
        }
    }
    for (k, b) in at_bound.iter().enumerate() {
        if let Some(b) = b {
            notes.push(format!("{} is at its {b} bound ({}): the best fit may lie beyond it, and its uncertainty is not meaningful", names[k], x[k]));
        }
    }
    if exitflag <= 0.0 {
        notes.push(format!("the optimizer stopped before converging (exitflag {exitflag}): raise MaxIterations or start closer"));
    }

    let named = |v: &[f64]| Value::Struct(Rc::new(StructArray::scalar(names.iter().cloned().zip(v.iter().map(|&x| Value::scalar(x))).collect())));
    let p = named(&x);
    let mut out = vec![p];
    if nargout >= 2 {
        let ci: Vec<(String, Value)> = names.iter().enumerate().map(|(k, n)| (n.clone(), Value::Num(Matrix::new(1, 2, vec![x[k] - 1.96 * std[k], x[k] + 1.96 * std[k]])))).collect();
        let sim: Vec<(String, Value)> = std::iter::once(("t".to_string(), col(t.clone()))).chain(prob.outputs.iter().zip(&ys).map(|((n, _, _), y)| (n.clone(), col(y.clone())))).collect();
        let info = StructArray::scalar(vec![
            ("fit".into(), Value::Struct(Rc::new(StructArray::scalar(fits)))),
            ("std".into(), named(&std)),
            ("ci95".into(), Value::Struct(Rc::new(StructArray::scalar(ci)))),
            ("determined".into(), Value::Struct(Rc::new(StructArray::scalar(names.iter().cloned().zip(determined.iter().map(|&d| Value::boolean(d))).collect())))),
            ("names".into(), Value::Strs(Rc::new(StrArray { rows: 1, cols: np, data: names.clone() }))),
            ("correlation".into(), Value::Num(corr)),
            ("notes".into(), strings::column(notes)),
            ("resnorm".into(), Value::scalar(resnorm)),
            ("exitflag".into(), Value::scalar(exitflag)),
            ("iterations".into(), Value::scalar(iterations)),
            ("sim".into(), Value::Struct(Rc::new(StructArray::scalar(sim)))),
        ]);
        out.push(Value::Struct(Rc::new(info)));
    }
    Ok(out)
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "simfit",
        "p = simfit(model, data, params) — fit parameters of a block model (physical or not) to measured data.\n  model is a file name or its JSON; its blocks use the parameters as workspace variables (set after its init code).\n  data is a struct or a table with t (the sample times) and one column per measured signal, named as the model's\n  scope, outport or To Workspace block. params is struct(\"J\", [start lower upper], \"b\", [start lower upper], …)\n  (the bounds optional). Inputs come from the workspace, e.g. a From Workspace block reading [t u].\n  [p, info] = simfit(…, opts): opts.outputs picks the signals to match; other fields go to lsqnonlin\n  (MaxIterations, FunctionTolerance, …). info.fit is compare's fit percentage per signal,\n  100 (1 - norm(y - yhat) / norm(y - mean(y))); info.std and info.ci95 the standard deviations and 95% intervals,\n  info.correlation, info.determined (false where the data cannot determine a parameter), info.notes (why),\n  info.sim the simulated signals at the data's times, info.resnorm, info.exitflag and info.iterations.",
        simfit,
    );
}
