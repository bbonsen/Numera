//! Checking identified models against data: `compare` (simulated or k-step predicted output and
//! its fit), `predict` (k-step ahead prediction) and `resid` (prediction errors and their
//! correlation tests).
//!
//! A model without a noise model (y = G u + e: `tf`, `ss`, `tfest`, `oe`) predicts by simulation
//! at every horizon. A model with one (`arx`, `armax`: y = G u + H e, H(∞) = I) predicts through
//! its innovations form x⁺ = A x + B u + K ε, y = C x + D u + ε, realised from [G H]: the
//! one-step predictor runs the Kalman filter with gain K, and a k-step prediction runs it up to
//! k − 1 samples back and then simulates without the measured outputs. The initial state is
//! zero, given, or estimated by least squares (the prediction is affine in it), as MATLAB's
//! default "e".

use super::analysis;
use super::iddata::{iddata_of, IdData, IdInner};
use super::ident::fit_percent;
use super::lti::{self, Kind, Lti};
use crate::containers::{cell_val, CellArray};
use crate::error::{Error, Result};
use crate::handles::object_val;
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Dash, Figure, PlotKind, Series, Style};
use crate::value::{fmt_num, Value};
use std::rc::Rc;

/// How the initial state is chosen.
#[derive(Clone, Debug)]
pub enum Init {
    Zero,
    Estimate,
    Given(Vec<f64>),
}

fn matvec(m: &Matrix, x: &[f64]) -> Vec<f64> {
    (0..m.rows).map(|i| (0..m.cols).map(|j| m.get(i, j) * x[j]).sum()).collect()
}

fn add_to(a: &mut [f64], b: &[f64]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
}

/// Least squares x minimising |r − Φ x| (Φ given by columns), lightly regularised so that a
/// non-minimal realization still gives an answer.
fn lsq_columns(cols: &[Vec<f64>], r: &[f64]) -> Vec<f64> {
    let n = cols.len();
    if n == 0 {
        return Vec::new();
    }
    let mut m = Matrix::zeros(n, n);
    let mut rhs = Matrix::zeros(n, 1);
    for i in 0..n {
        for j in 0..n {
            m.set(i, j, cols[i].iter().zip(&cols[j]).map(|(a, b)| a * b).sum());
        }
        rhs.set(i, 0, cols[i].iter().zip(r).map(|(a, b)| a * b).sum());
    }
    let tr: f64 = (0..n).map(|i| m.get(i, i)).sum::<f64>().max(1e-300);
    for i in 0..n {
        m.set(i, i, m.get(i, i) + 1e-12 * tr / n as f64);
    }
    m.solve(&rhs).map(|x| x.data.into_vec()).unwrap_or_else(|_| vec![0.0; n])
}

/// The predicted (k = Some) or simulated (k = None) outputs of g for the data, one vector per
/// output, and the initial state used.
pub fn response(g: &Lti, y: &[Vec<f64>], u: &[Vec<f64>], ts: f64, k: Option<usize>, init: &Init) -> Result<(Vec<Vec<f64>>, Vec<f64>)> {
    let (ny, nu) = (y.len(), u.len());
    if lti::is_frd(g) || g.is_unc() {
        return Err(Error::msg("this needs a parametric model (tf, ss, zpk or an identified model), not frequency-response data or an uncertain model").hint("use G.NominalValue for an uncertain model"));
    }
    if g.io() != (ny, nu) {
        return Err(Error::msg(format!("the model has {} outputs and {} inputs, the data {ny} and {nu}", g.io().0, g.io().1)));
    }
    if g.is_discrete() && (g.ts - ts).abs() > 1e-9 * ts {
        return Err(Error::msg(format!("the model's sample time ({}) differs from the data's ({})", fmt_num(g.ts), fmt_num(ts))));
    }
    let n = y.first().map_or(0, Vec::len);
    match (&g.noise, k) {
        (Some(h), Some(k)) if k >= 1 => predict_innovations(g, h, y, u, k, init),
        _ => simulate_from(g, u, ts, n, init, y),
    }
}

fn simulate_from(g: &Lti, u: &[Vec<f64>], ts: f64, n: usize, init: &Init, y: &[Vec<f64>]) -> Result<(Vec<Vec<f64>>, Vec<f64>)> {
    let t: Vec<f64> = (0..n).map(|k| k as f64 * ts).collect();
    let nu = u.len();
    let um = Matrix::new(n, nu, u.concat());
    let nx = if g.is_lft() { 0 } else { g.without_delays().ss_data()?.0.rows };
    let cols = |m: &Matrix| -> Vec<Vec<f64>> { (0..m.cols).map(|c| m.data[c * m.rows..(c + 1) * m.rows].to_vec()).collect() };
    let x0 = match init {
        Init::Zero => vec![0.0; nx],
        Init::Given(v) => {
            if v.len() != nx {
                return Err(Error::msg(format!("the initial state needs {nx} values (the model's states), got {}", v.len())));
            }
            v.clone()
        }
        Init::Estimate => {
            let base = analysis::simulate(g, &um, &t, None)?;
            let r: Vec<f64> = y.concat().iter().zip(&base.data).map(|(a, b)| a - b).collect();
            let zero = Matrix::zeros(n, nu);
            let mut phi = Vec::with_capacity(nx);
            for j in 0..nx {
                let mut e = vec![0.0; nx];
                e[j] = 1.0;
                phi.push(analysis::simulate(g, &zero, &t, Some(&e))?.data.into_vec());
            }
            lsq_columns(&phi, &r)
        }
    };
    let out = analysis::simulate(g, &um, &t, if nx == 0 { None } else { Some(&x0) })?;
    Ok((cols(&out), x0))
}

/// The innovations form (A, Bu, K, C, Du) of y = G u + H e, from a minimal realization of [G H].
type Innovations = (Matrix, Matrix, Matrix, Matrix, Matrix);

fn innovations(g: &Lti, h: &Lti) -> Result<Innovations> {
    if g.has_delay() || h.has_delay() {
        return Err(Error::msg("prediction with a noise model needs a model without time delays").hint("absorb the delays first, e.g. with c2d or a model whose numerator carries them"));
    }
    let (ny, nu) = g.io();
    let plain = Lti { noise: None, ..g.clone() };
    let hn = Lti { noise: None, ..h.clone() };
    let both = if nu == 0 { hn } else { lti::concat(&[vec![plain, hn]])? };
    let ss = lti::minreal(&both.to_kind(Kind::Ss)?, 1e-9)?;
    let (a, b, c, d) = ss.ss_data()?;
    let part = |m: &Matrix, c0: usize, c1: usize| {
        let mut out = Matrix::zeros(m.rows, c1 - c0);
        for i in 0..m.rows {
            for j in c0..c1 {
                out.set(i, j - c0, m.get(i, j));
            }
        }
        out
    };
    let de = part(&d, nu, nu + ny);
    for i in 0..ny {
        for j in 0..ny {
            let want = if i == j { 1.0 } else { 0.0 };
            if (de.get(i, j) - want).abs() > 1e-8 {
                return Err(Error::msg("the noise model H must have H(∞) = I (a monic noise model)"));
            }
        }
    }
    Ok((a.clone(), part(&b, 0, nu), part(&b, nu, nu + ny), c, part(&d, 0, nu)))
}

/// k-step predictions from the innovations form with initial state x0 (outputs × samples).
fn kstep(inn: &Innovations, y: &[Vec<f64>], u: &[Vec<f64>], k: usize, x0: &[f64]) -> Vec<Vec<f64>> {
    let (a, bu, kg, c, du) = inn;
    let n = y.first().map_or(0, Vec::len);
    let (ny, nu, nx) = (y.len(), u.len(), a.rows);
    let ut = |t: usize| (0..nu).map(|j| u[j][t]).collect::<Vec<f64>>();
    // one-step predicted states x̂(t | t − 1), and the open-loop states from zero
    let mut xs = vec![x0.to_vec()];
    let mut zf = vec![vec![0.0; nx]];
    let mut out = vec![vec![0.0; n]; ny];
    for t in 0..n {
        let ukk = ut(t);
        let mut yp = matvec(c, &xs[t]);
        add_to(&mut yp, &matvec(du, &ukk));
        let innov: Vec<f64> = (0..ny).map(|i| y[i][t] - yp[i]).collect();
        let mut xn = matvec(a, &xs[t]);
        add_to(&mut xn, &matvec(bu, &ukk));
        add_to(&mut xn, &matvec(kg, &innov));
        xs.push(xn);
        let mut zn = matvec(a, &zf[t]);
        add_to(&mut zn, &matvec(bu, &ukk));
        zf.push(zn);
        if k == 1 {
            for i in 0..ny {
                out[i][t] = yp[i];
            }
        }
    }
    if k == 1 {
        return out;
    }
    // A^(k−1), and A^t x0 for the first samples
    let mut ak = super::la::eye(nx);
    if k <= n {
        for _ in 1..k {
            ak = ak.matmul(a).unwrap_or_else(|_| super::la::eye(nx));
        }
    }
    let mut free = x0.to_vec();
    for t in 0..n {
        let z: Vec<f64> = if t + 1 >= k {
            let s0 = t + 1 - k;
            let d: Vec<f64> = xs[s0].iter().zip(&zf[s0]).map(|(p, q)| p - q).collect();
            let mut z = matvec(&ak, &d);
            add_to(&mut z, &zf[t]);
            z
        } else {
            let mut z = free.clone();
            add_to(&mut z, &zf[t]);
            z
        };
        let mut yp = matvec(c, &z);
        add_to(&mut yp, &matvec(du, &ut(t)));
        for i in 0..ny {
            out[i][t] = yp[i];
        }
        free = matvec(a, &free);
    }
    out
}

fn predict_innovations(g: &Lti, h: &Lti, y: &[Vec<f64>], u: &[Vec<f64>], k: usize, init: &Init) -> Result<(Vec<Vec<f64>>, Vec<f64>)> {
    let inn = innovations(g, h)?;
    let nx = inn.0.rows;
    let x0 = match init {
        Init::Zero => vec![0.0; nx],
        Init::Given(v) => {
            if v.len() != nx {
                return Err(Error::msg(format!("the initial state needs {nx} values (the states of the predictor), got {}", v.len())));
            }
            v.clone()
        }
        Init::Estimate => {
            let base = kstep(&inn, y, u, k, &vec![0.0; nx]);
            let r: Vec<f64> = y.concat().iter().zip(base.concat()).map(|(a, b)| a - b).collect();
            let zy: Vec<Vec<f64>> = y.iter().map(|v| vec![0.0; v.len()]).collect();
            let zu: Vec<Vec<f64>> = u.iter().map(|v| vec![0.0; v.len()]).collect();
            let phi: Vec<Vec<f64>> = (0..nx)
                .map(|j| {
                    let mut e = vec![0.0; nx];
                    e[j] = 1.0;
                    kstep(&inn, &zy, &zu, k, &e).concat()
                })
                .collect();
            lsq_columns(&phi, &r)
        }
    };
    Ok((kstep(&inn, y, u, k, &x0), x0))
}

// ---------------------------------------------------------------- builtins

fn data_arg(v: Option<&Value>, fname: &str) -> Result<IdData> {
    v.and_then(iddata_of).ok_or_else(|| Error::msg(format!("{fname} needs the data as an iddata object")).hint("data = iddata(y, u, Ts)"))
}

fn init_arg(v: &Value) -> Result<Init> {
    if let Some(s) = v.text() {
        return match s.to_lowercase().as_str() {
            "z" | "zero" => Ok(Init::Zero),
            "e" | "estimate" => Ok(Init::Estimate),
            other => Err(Error::msg(format!("unknown initial condition \"{other}\"")).hint("\"e\" (estimate, the default), \"z\" (zero) or a vector of initial states")),
        };
    }
    Ok(Init::Given(v.to_matrix()?.data.into_vec()))
}

/// The horizon: a positive whole number, or Inf (simulation).
fn horizon(v: &Value) -> Result<Option<usize>> {
    let k = v.as_scalar()?;
    if k == f64::INFINITY {
        return Ok(None);
    }
    if !(k >= 1.0 && k.fract() == 0.0) {
        return Err(Error::msg("the prediction horizon must be a positive whole number or Inf"));
    }
    Ok(Some(k as usize))
}

fn with_outputs(d: &IdData, yh: Vec<Vec<f64>>) -> Value {
    let n = d.0.y.rows;
    object_val(IdData(Rc::new(IdInner {
        y: Matrix::new(n, yh.len(), yh.concat()),
        u: d.0.u.clone(),
        ts: d.0.ts,
        out_names: d.0.out_names.clone(),
        in_names: d.0.in_names.clone(),
    })))
}

fn times(d: &IdData) -> Vec<f64> {
    (0..d.0.y.rows).map(|k| k as f64 * d.0.ts).collect()
}

fn options(a: &[Value], mut i: usize, fname: &str, init: &mut Init, maxlag: Option<&mut usize>) -> Result<()> {
    let mut maxlag = maxlag;
    while i < a.len() {
        let name = a[i].text().ok_or_else(|| Error::msg(format!("{fname}: argument {} should be an option name", i + 1)))?.to_lowercase();
        let v = a.get(i + 1).ok_or_else(|| Error::msg(format!("{fname}: option \"{name}\" needs a value")))?;
        match (name.as_str(), maxlag.as_deref_mut()) {
            ("initialcondition", _) => *init = init_arg(v)?,
            ("maxlag", Some(m)) => *m = lag_arg(v)?,
            (other, _) => return Err(Error::msg(format!("{fname}: unknown option \"{other}\"")).hint(if fname == "resid" { "options: \"MaxLag\", \"InitialCondition\"" } else { "option: \"InitialCondition\" (\"e\", \"z\" or a vector)" })),
        }
        i += 2;
    }
    Ok(())
}

fn lag_arg(v: &Value) -> Result<usize> {
    let m = v.as_scalar()?;
    if !(m >= 1.0 && m.fract() == 0.0) {
        return Err(Error::msg("MaxLag must be a positive whole number"));
    }
    Ok(m as usize)
}

fn panel(title: String, ylabel: &str) -> Figure {
    Figure { title: Some(title), xlabel: Some("time [s]".into()), ylabel: Some(ylabel.into()), grid: true, ..Default::default() }
}

/// One model's compared outputs, fits and initial state.
type Compared = (Vec<Vec<f64>>, Vec<f64>, Vec<f64>);

/// [y, fit, x0] = compare(data, sys1, sys2, …, k, "InitialCondition", ic)
/// A model compare and predict take: linear, or nonlinear ARX.
enum Mdl {
    Lin(Rc<Lti>),
    Nl(super::nlarx::Nlarx),
}

fn model_of(v: &Value) -> Option<Mdl> {
    match v {
        Value::Sys(g) => Some(Mdl::Lin(g.clone())),
        _ => super::nlarx::of(v).map(Mdl::Nl),
    }
}

fn respond(m: &Mdl, y: &[Vec<f64>], u: &[Vec<f64>], ts: f64, k: Option<usize>, init: &Init) -> Result<(Vec<Vec<f64>>, Vec<f64>)> {
    match m {
        Mdl::Lin(g) => response(g, y, u, ts, k, init),
        Mdl::Nl(nl) => {
            if (nl.ts() - ts).abs() > 1e-9 * ts.abs().max(1.0) {
                return Err(Error::msg(format!("the model has Ts = {} and the data Ts = {ts}", nl.ts())));
            }
            // the first samples (the largest lag) start the model from the measured outputs
            Ok((nl.response(y, u, k)?, Vec::new()))
        }
    }
}

pub(crate) fn compare_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let d = data_arg(a.first(), "compare")?;
    let mut gs: Vec<Mdl> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut i = 1;
    while let Some(g) = a.get(i).and_then(model_of) {
        gs.push(g);
        // the legend names a model by its variable, as MATLAB does
        names.push(it.input_name(i).map_or_else(|| format!("model {i}"), str::to_string));
        i += 1;
    }
    if gs.is_empty() {
        return Err(Error::msg("compare(data, sys) needs at least one model after the data"));
    }
    let mut k = None;
    if let Some(v) = a.get(i) {
        if v.text().is_none() {
            k = horizon(v)?;
            i += 1;
        }
    }
    let mut init = Init::Estimate;
    options(&a, i, "compare", &mut init, None)?;
    let (y, u) = (IdData::channels(&d.0.y), IdData::channels(&d.0.u));
    let mut results = Vec::new();
    for g in &gs {
        let (yh, x0) = respond(g, &y, &u, d.0.ts, k, &init)?;
        let fit: Vec<f64> = y.iter().zip(&yh).map(|(a, b)| fit_percent(a, b)).collect();
        results.push((yh, fit, x0));
    }
    if nargout == 0 {
        let t = times(&d);
        let what = match k {
            None => "Simulated response comparison".to_string(),
            Some(1) => "1-step predicted response comparison".to_string(),
            Some(k) => format!("{k}-step predicted response comparison"),
        };
        let mut panels = Vec::new();
        for (o, name) in d.0.out_names.iter().enumerate() {
            let mut p = panel(name.clone(), "amplitude");
            p.series.push(Series { x: t.clone(), y: y[o].clone(), label: Some(format!("data ({name})")), kind: PlotKind::Line });
            p.styles.push(Style { color: Some("#7f7f7f".into()), ..Default::default() });
            for (m, (yh, fit, _)) in results.iter().enumerate() {
                let who = if gs.len() > 1 || it.input_name(m + 1).is_some() { names[m].clone() } else { "model".to_string() };
                p.series.push(Series { x: t.clone(), y: yh[o].clone(), label: Some(format!("{who}: {:.2} %", fit[o])), kind: PlotKind::Line });
                p.styles.push(Style::default());
            }
            panels.push(p);
        }
        let fig = if panels.len() == 1 {
            let mut p = panels.pop().unwrap_or_default();
            p.title = Some(what);
            p
        } else {
            Figure { title: Some(what), panels, ..Default::default() }
        };
        it.push_figure(fig);
        return Ok(vec![]);
    }
    let pack = |f: &dyn Fn(&Compared) -> Value| -> Value {
        if results.len() == 1 {
            f(&results[0])
        } else {
            cell_val(CellArray::new(results.len(), 1, results.iter().map(f).collect()))
        }
    };
    Ok(vec![
        pack(&|r| with_outputs(&d, r.0.clone())),
        pack(&|r| Value::Num(Matrix::col_vec(r.1.clone()))),
        pack(&|r| Value::Num(Matrix::col_vec(r.2.clone()))),
    ])
}

/// [yp, x0] = predict(sys, data, k, "InitialCondition", ic)
pub(crate) fn predict_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (g, d) = match (a.first().and_then(model_of), a.get(1).and_then(model_of)) {
        (Some(g), _) => (g, data_arg(a.get(1), "predict")?),
        (None, Some(g)) => (g, data_arg(a.first(), "predict")?),
        _ => return Err(Error::msg("predict(sys, data, k) needs a model and an iddata object")),
    };
    let mut i = 2;
    let mut k = Some(1);
    if let Some(v) = a.get(2) {
        if v.text().is_none() {
            k = horizon(v)?;
            i = 3;
        }
    }
    let mut init = Init::Estimate;
    options(&a, i, "predict", &mut init, None)?;
    let (y, u) = (IdData::channels(&d.0.y), IdData::channels(&d.0.u));
    let (yh, x0) = respond(&g, &y, &u, d.0.ts, k, &init)?;
    if nargout == 0 {
        let t = times(&d);
        let what = match k {
            None => "Simulated response".to_string(),
            Some(k) => format!("{k}-step ahead predicted response"),
        };
        let mut panels = Vec::new();
        for (o, name) in d.0.out_names.iter().enumerate() {
            let mut p = panel(name.clone(), "amplitude");
            p.series.push(Series { x: t.clone(), y: y[o].clone(), label: Some(format!("data ({name})")), kind: PlotKind::Line });
            p.styles.push(Style { color: Some("#7f7f7f".into()), ..Default::default() });
            p.series.push(Series { x: t.clone(), y: yh[o].clone(), label: Some("prediction".into()), kind: PlotKind::Line });
            p.styles.push(Style::default());
            panels.push(p);
        }
        let fig = if panels.len() == 1 {
            let mut p = panels.pop().unwrap_or_default();
            p.title = Some(what);
            p
        } else {
            Figure { title: Some(what), panels, ..Default::default() }
        };
        it.push_figure(fig);
        return Ok(vec![]);
    }
    Ok(vec![with_outputs(&d, yh), Value::Num(Matrix::col_vec(x0))])
}

/// Σ_t a(t) b(t − τ) / N for τ ≥ 0 (and a(t) b(t + |τ|) for τ < 0).
fn xcov(a: &[f64], b: &[f64], tau: isize) -> f64 {
    let n = a.len();
    let mut s = 0.0;
    for (t, at) in a.iter().enumerate() {
        let tb = t as isize - tau;
        if tb >= 0 && (tb as usize) < n {
            s += at * b[tb as usize];
        }
    }
    s / n as f64
}

/// 99 % two-sided normal quantile.
const Z99: f64 = 2.5758293035489;

/// [E, R] = resid(data, sys) (or resid(sys, data)), resid(data, sys, "corr", M), "MaxLag", M
pub(crate) fn resid_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (g, d) = match (a.first(), a.get(1)) {
        (Some(Value::Sys(g)), v) => (g.clone(), data_arg(v, "resid")?),
        (v, Some(Value::Sys(g))) => (g.clone(), data_arg(v, "resid")?),
        _ => return Err(Error::msg("resid(data, sys) needs an iddata object and a model")),
    };
    let mut i = 2;
    let mut maxlag = 25usize;
    if let Some(s) = a.get(2).and_then(Value::text) {
        if s.eq_ignore_ascii_case("corr") {
            i = 3;
            if let Some(v) = a.get(3) {
                if v.text().is_none() {
                    maxlag = lag_arg(v)?;
                    i = 4;
                }
            }
        } else if s.eq_ignore_ascii_case("ir") || s.eq_ignore_ascii_case("fr") {
            return Err(Error::msg(format!("resid: the \"{s}\" test is not available")).hint("use \"corr\" (the correlation test, the default)"));
        }
    }
    let mut init = Init::Estimate;
    options(&a, i, "resid", &mut init, Some(&mut maxlag))?;
    let (y, u) = (IdData::channels(&d.0.y), IdData::channels(&d.0.u));
    let n = d.0.y.rows;
    if n < 2 {
        return Err(Error::msg("resid needs at least two samples"));
    }
    let maxlag = maxlag.min(n - 1);
    let (yh, _) = response(&g, &y, &u, d.0.ts, Some(1), &init)?;
    let e: Vec<Vec<f64>> = y.iter().zip(&yh).map(|(a, b)| a.iter().zip(b).map(|(p, q)| p - q).collect()).collect();
    if nargout == 0 {
        let lags: Vec<f64> = (0..=maxlag).map(|l| l as f64).collect();
        let both: Vec<f64> = (-(maxlag as isize)..=maxlag as isize).map(|l| l as f64).collect();
        let band_style = Style { color: Some("#d62728".into()), dash: Some(Dash::Dashed), ..Default::default() };
        let mut panels = Vec::new();
        let rho = |v: &[f64], tau: isize| {
            let r0 = xcov(v, v, 0);
            if r0 == 0.0 { 0.0 } else { xcov(v, v, tau) / r0 }
        };
        for (o, name) in d.0.out_names.iter().enumerate() {
            let mut p = panel(format!("Autocorrelation of residuals for {name}"), "correlation");
            p.xlabel = Some("lag [samples]".into());
            let r: Vec<f64> = (0..=maxlag).map(|l| rho(&e[o], l as isize)).collect();
            p.series.push(Series { x: lags.clone(), y: r, label: None, kind: PlotKind::Stem });
            p.styles.push(Style::default());
            let b = Z99 / (n as f64).sqrt();
            for s in [b, -b] {
                p.series.push(Series { x: vec![0.0, maxlag as f64], y: vec![s, s], label: None, kind: PlotKind::Line });
                p.styles.push(band_style.clone());
            }
            panels.push(p);
        }
        for (o, oname) in d.0.out_names.iter().enumerate() {
            for (j, iname) in d.0.in_names.iter().enumerate() {
                let mut p = panel(format!("Cross-correlation of {iname} and residuals for {oname}"), "correlation");
                p.xlabel = Some("lag [samples]".into());
                let scale = (xcov(&e[o], &e[o], 0) * xcov(&u[j], &u[j], 0)).sqrt();
                let r: Vec<f64> = both.iter().map(|&l| if scale == 0.0 { 0.0 } else { xcov(&e[o], &u[j], l as isize) / scale }).collect();
                let var: f64 = (-(maxlag as isize)..=maxlag as isize).map(|l| rho(&e[o], l) * rho(&u[j], l)).sum::<f64>() / n as f64;
                let b = Z99 * var.max(0.0).sqrt();
                p.series.push(Series { x: both.clone(), y: r, label: None, kind: PlotKind::Stem });
                p.styles.push(Style::default());
                for s in [b, -b] {
                    p.series.push(Series { x: vec![-(maxlag as f64), maxlag as f64], y: vec![s, s], label: None, kind: PlotKind::Line });
                    p.styles.push(band_style.clone());
                }
                panels.push(p);
            }
        }
        let fig = if panels.len() == 1 { panels.pop().unwrap_or_default() } else { Figure { title: Some("Residual correlations (99 % confidence bands)".into()), panels, ..Default::default() } };
        it.push_figure(fig);
        return Ok(vec![]);
    }
    // R(k + 1, i, j) = Σ_t z_i(t) z_j(t − k) / N with z = [e u]
    let z: Vec<&Vec<f64>> = e.iter().chain(u.iter()).collect();
    let nz = z.len();
    let mut r = vec![0.0; (maxlag + 1) * nz * nz];
    for j in 0..nz {
        for i in 0..nz {
            for l in 0..=maxlag {
                r[l + (maxlag + 1) * (i + nz * j)] = xcov(z[i], z[j], l as isize);
            }
        }
    }
    let rv = if nz == 1 { Matrix::col_vec(r) } else { Matrix::nd(&[maxlag + 1, nz, nz], r) };
    Ok(vec![with_outputs(&d, e), Value::Num(rv)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kstep_of_an_arx_model() {
        // y[k] = 0.8 y[k−1] + u[k−1] + e[k]: G = 1/(z − 0.8), H = z/(z − 0.8)
        let g0 = Lti::tf(&[0.0, 1.0], &[1.0, -0.8], 1.0).unwrap();
        let h = Lti::tf(&[1.0, 0.0], &[1.0, -0.8], 1.0).unwrap();
        let g = Lti { noise: Some(Rc::new(h)), ..g0 };
        let u: Vec<f64> = (0..40).map(|k| ((k * 7) % 5) as f64 - 2.0).collect();
        let e: Vec<f64> = (0..40).map(|k| ((k * 3) % 7) as f64 * 0.1 - 0.3).collect();
        let mut y = vec![0.0; 40];
        for k in 0..40 {
            y[k] = e[k] + if k > 0 { 0.8 * y[k - 1] + u[k - 1] } else { 0.0 };
        }
        let (p1, _) = response(&g, std::slice::from_ref(&y), std::slice::from_ref(&u), 1.0, Some(1), &Init::Zero).unwrap();
        // one-step prediction: 0.8 y[k−1] + u[k−1]
        for k in 1..40 {
            assert!((p1[0][k] - (0.8 * y[k - 1] + u[k - 1])).abs() < 1e-9, "k = {k}");
        }
        let (p2, _) = response(&g, std::slice::from_ref(&y), std::slice::from_ref(&u), 1.0, Some(2), &Init::Zero).unwrap();
        // two steps: 0.8 (0.8 y[k−2] + u[k−2]) + u[k−1]
        for k in 2..40 {
            let want = 0.8 * (0.8 * y[k - 2] + u[k - 2]) + u[k - 1];
            assert!((p2[0][k] - want).abs() < 1e-9, "k = {k}");
        }
    }
}
