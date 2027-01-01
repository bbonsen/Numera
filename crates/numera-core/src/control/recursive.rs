//! Recursive (online) estimation: `recursiveARX` and `recursiveLS` objects that update their
//! parameters one sample at a time, and the batch function `rarx`.
//!
//! Every method updates θ from the prediction error ε = y − φᵀθ of the regressor φ
//! (Ljung, System Identification, ch. 11):
//! - forgetting factor λ: K = Pφ / (λ + φᵀPφ), θ += Kε, P = (P − KφᵀP) / λ;
//! - Kalman filter: K = Pφ / (R2 + φᵀPφ), θ += Kε, P = P − KφᵀP + R1;
//! - normalized gradient: θ += γ φ ε / (bias + φᵀφ);
//! - gradient: θ += γ φ ε.
//!
//! The estimated output is the prediction φᵀθ made before the update, as MATLAB's.

#![allow(clippy::needless_range_loop)]

use std::cell::RefCell;
use std::rc::Rc;

use crate::error::{Error, Result};
use crate::handles::{object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    Forgetting,
    Kalman,
    NormGradient,
    Gradient,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Forgetting => "ForgettingFactor",
            Method::Kalman => "KalmanFilter",
            Method::NormGradient => "NormalizedGradient",
            Method::Gradient => "Gradient",
        }
    }
    fn parse(s: &str) -> Result<Method> {
        Ok(match s.to_lowercase().as_str() {
            "forgettingfactor" | "ff" => Method::Forgetting,
            "kalmanfilter" | "kf" => Method::Kalman,
            "normalizedgradient" | "ng" => Method::NormGradient,
            "gradient" | "ug" => Method::Gradient,
            _ => return Err(Error::msg(format!("unknown estimation method \"{s}\"")).hint("methods: \"ForgettingFactor\", \"KalmanFilter\", \"NormalizedGradient\", \"Gradient\"")),
        })
    }
}

/// The update rule and its settings.
#[derive(Clone, Debug)]
pub struct Rule {
    pub method: Method,
    pub lambda: f64,
    pub gain: f64,
    pub bias: f64,
    /// Kalman filter: process noise covariance R1 (np×np) and measurement noise R2
    pub r1: Matrix,
    pub r2: f64,
}

impl Rule {
    fn new(np: usize) -> Rule {
        Rule { method: Method::Forgetting, lambda: 1.0, gain: 1.0, bias: f64::EPSILON, r1: Matrix::eye(np, np).map(|x| 0.1 * x), r2: 1.0 }
    }
}

/// θ and P, updated in place from regressor φ and output y; returns the prediction φᵀθ made
/// before the update.
pub fn update(rule: &Rule, theta: &mut [f64], p: &mut Matrix, phi: &[f64], y: f64, enabled: bool) -> f64 {
    let n = theta.len();
    let yhat: f64 = phi.iter().zip(theta.iter()).map(|(a, b)| a * b).sum();
    if !enabled {
        return yhat;
    }
    let e = y - yhat;
    match rule.method {
        Method::Forgetting | Method::Kalman => {
            let pphi: Vec<f64> = (0..n).map(|i| (0..n).map(|j| p.get(i, j) * phi[j]).sum()).collect();
            let s: f64 = phi.iter().zip(&pphi).map(|(a, b)| a * b).sum();
            let den = if rule.method == Method::Forgetting { rule.lambda + s } else { rule.r2 + s };
            let k: Vec<f64> = pphi.iter().map(|v| v / den).collect();
            for i in 0..n {
                theta[i] += k[i] * e;
            }
            // P − K (Pφ)ᵀ, kept symmetric
            for i in 0..n {
                for j in 0..n {
                    let v = p.get(i, j) - k[i] * pphi[j];
                    let v = if rule.method == Method::Forgetting { v / rule.lambda } else { v + rule.r1.get(i, j) };
                    p.set(i, j, v);
                }
            }
            for i in 0..n {
                for j in 0..i {
                    let m = 0.5 * (p.get(i, j) + p.get(j, i));
                    p.set(i, j, m);
                    p.set(j, i, m);
                }
            }
        }
        Method::NormGradient | Method::Gradient => {
            let scale = if rule.method == Method::Gradient { rule.gain } else { rule.gain / (rule.bias + phi.iter().map(|v| v * v).sum::<f64>()) };
            for i in 0..n {
                theta[i] += scale * phi[i] * e;
            }
        }
    }
    yhat
}

/// What the estimator fits: an ARX model or a plain linear regression.
#[derive(Clone, Debug)]
enum Structure {
    Arx { na: usize, nb: Vec<usize>, nk: Vec<usize> },
    Ls { np: usize },
}

#[derive(Clone, Debug)]
struct State {
    theta: Vec<f64>,
    p: Matrix,
    /// past outputs, newest first, and past inputs per channel, newest first
    ypast: Vec<f64>,
    upast: Vec<Vec<f64>>,
    rule: Rule,
    enabled: bool,
    /// the starting values, for reset
    theta0: Vec<f64>,
    p0: Matrix,
}

#[derive(Clone, Debug)]
pub struct Recursive {
    what: Structure,
    st: Rc<RefCell<State>>,
}

impl Recursive {
    fn np(&self) -> usize {
        match &self.what {
            Structure::Arx { na, nb, .. } => na + nb.iter().sum::<usize>(),
            Structure::Ls { np } => *np,
        }
    }

    /// A = [1 a1 … a_na] and B (one row per input, nk leading zeros) from θ.
    fn ab(&self, theta: &[f64]) -> (Vec<f64>, Vec<Vec<f64>>) {
        let Structure::Arx { na, nb, nk } = &self.what else { return (vec![1.0], vec![]) };
        let mut a = vec![1.0];
        a.extend_from_slice(&theta[..*na]);
        let mut off = *na;
        let b = nb
            .iter()
            .zip(nk)
            .map(|(&n, &k)| {
                let mut row = vec![0.0; k];
                row.extend_from_slice(&theta[off..off + n]);
                off += n;
                row
            })
            .collect();
        (a, b)
    }

    fn b_value(b: &[Vec<f64>]) -> Value {
        let w = b.iter().map(Vec::len).max().unwrap_or(0);
        let mut m = Matrix::zeros(b.len(), w);
        for (i, row) in b.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                m.set(i, j, *v);
            }
        }
        Value::Num(m)
    }

    /// One sample of the ARX regressor from the stored past and the current input.
    fn arx_phi(&self, st: &State, u: &[f64]) -> Vec<f64> {
        let Structure::Arx { na, nb, nk } = &self.what else { unreachable!() };
        let mut phi: Vec<f64> = (0..*na).map(|i| -st.ypast.get(i).copied().unwrap_or(0.0)).collect();
        for (c, (&n, &k)) in nb.iter().zip(nk).enumerate() {
            for j in 0..n {
                // u(t − k − j): lag 0 is the current sample
                let lag = k + j;
                phi.push(if lag == 0 { u[c] } else { st.upast[c].get(lag - 1).copied().unwrap_or(0.0) });
            }
        }
        phi
    }

    /// Process samples (rows of y and of u, or of the regressors H): the estimated outputs.
    fn run(&self, y: &Matrix, x: &Matrix) -> Result<Vec<f64>> {
        let n = y.numel();
        let mut st = self.st.borrow_mut();
        let mut out = Vec::with_capacity(n);
        match &self.what {
            Structure::Arx { na, nb, nk } => {
                let nu = nb.len();
                let x = if x.rows == n && x.cols == nu {
                    x.clone()
                } else if nu == 1 && x.numel() == n {
                    Matrix::col_vec(x.data.to_vec())
                } else {
                    return Err(Error::msg(format!("the input u needs {n} sample(s) of {nu} channel(s), got {}×{}", x.rows, x.cols)));
                };
                let depth_u: Vec<usize> = nb.iter().zip(nk).map(|(&b, &k)| (b + k).max(1)).collect();
                for t in 0..n {
                    let u: Vec<f64> = (0..nu).map(|c| x.get(t, c)).collect();
                    let phi = self.arx_phi(&st, &u);
                    let s = &mut *st;
                    out.push(update(&s.rule, &mut s.theta, &mut s.p, &phi, y.data[t], s.enabled));
                    s.ypast.insert(0, y.data[t]);
                    s.ypast.truncate(*na);
                    for c in 0..nu {
                        s.upast[c].insert(0, u[c]);
                        s.upast[c].truncate(depth_u[c]);
                    }
                }
            }
            Structure::Ls { np } => {
                let x = if x.rows == n && x.cols == *np {
                    x.clone()
                } else if n == 1 && x.numel() == *np {
                    Matrix::row_vec(x.data.to_vec())
                } else {
                    return Err(Error::msg(format!("the regressors H need {n} row(s) of {np} values, got {}×{}", x.rows, x.cols)));
                };
                for t in 0..n {
                    let phi: Vec<f64> = (0..*np).map(|j| x.get(t, j)).collect();
                    let s = &mut *st;
                    out.push(update(&s.rule, &mut s.theta, &mut s.p, &phi, y.data[t], s.enabled));
                }
            }
        }
        Ok(out)
    }

    /// `[A, B, yhat] = obj(y, u)` or `[theta, yhat] = obj(y, H)`.
    pub fn step(&self, args: &[Value]) -> Result<Vec<Value>> {
        if args.len() != 2 {
            return Err(Error::msg(match self.what {
                Structure::Arx { .. } => "call it as [A, B, yhat] = obj(y, u)",
                Structure::Ls { .. } => "call it as [theta, yhat] = obj(y, H)",
            }));
        }
        let y = args[0].to_matrix()?;
        let x = args[1].to_matrix()?;
        if y.numel() == 0 {
            return Err(Error::msg("y needs at least one sample"));
        }
        let yh = self.run(&y, &x)?;
        let yhat = if yh.len() == 1 { Value::scalar(yh[0]) } else { Value::Num(Matrix::col_vec(yh)) };
        let st = self.st.borrow();
        Ok(match &self.what {
            Structure::Arx { .. } => {
                let (a, b) = self.ab(&st.theta);
                vec![Value::Num(Matrix::row_vec(a)), Self::b_value(&b), yhat]
            }
            Structure::Ls { .. } => vec![Value::Num(Matrix::col_vec(st.theta.clone())), yhat],
        })
    }

    pub fn reset(&self) {
        let mut st = self.st.borrow_mut();
        st.theta = st.theta0.clone();
        st.p = st.p0.clone();
        st.ypast.clear();
        for u in &mut st.upast {
            u.clear();
        }
    }
}

impl Object for Recursive {
    fn class(&self) -> &'static str {
        match self.what {
            Structure::Arx { .. } => "recursiveARX",
            Structure::Ls { .. } => "recursiveLS",
        }
    }
    fn display(&self, name: &str) -> String {
        let st = self.st.borrow();
        let f = |v: &[f64]| v.iter().map(|x| crate::control::lti::fmt_c(*x)).collect::<Vec<_>>().join(" ");
        let mut s = format!("{name} =\n  {} with properties:\n\n", self.class());
        match &self.what {
            Structure::Arx { .. } => {
                let (a, b) = self.ab(&st.theta);
                s.push_str(&format!("                   A: [{}]\n", f(&a)));
                for (i, row) in b.iter().enumerate() {
                    s.push_str(&format!("{:>20}: [{}]\n", if b.len() == 1 { "B".to_string() } else { format!("B (input {})", i + 1) }, f(row)));
                }
            }
            Structure::Ls { .. } => s.push_str(&format!("          Parameters: [{}]\n", f(&st.theta))),
        }
        s.push_str(&format!("    EstimationMethod: '{}'\n", st.rule.method.name()));
        match st.rule.method {
            Method::Forgetting => s.push_str(&format!("    ForgettingFactor: {}\n", crate::control::lti::fmt_c(st.rule.lambda))),
            Method::Kalman => s.push_str(&format!("     NoiseCovariance: {}\n", crate::control::lti::fmt_c(st.rule.r2))),
            _ => s.push_str(&format!("      AdaptationGain: {}\n", crate::control::lti::fmt_c(st.rule.gain))),
        }
        s.push_str(&format!("   EstimationEnabled: {}\n", st.enabled));
        s
    }
    fn describe(&self) -> String {
        format!("{}, {} parameters", self.class(), self.np())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let st = self.st.borrow();
        let (a, b) = self.ab(&st.theta);
        let (a0, b0) = self.ab(&st.theta0);
        let arx = matches!(self.what, Structure::Arx { .. });
        Some(match name {
            "A" if arx => Value::Num(Matrix::row_vec(a)),
            "B" if arx => Self::b_value(&b),
            "InitialA" if arx => Value::Num(Matrix::row_vec(a0)),
            "InitialB" if arx => Self::b_value(&b0),
            "Parameters" if !arx => Value::Num(Matrix::col_vec(st.theta.clone())),
            "InitialParameters" if !arx => Value::Num(Matrix::col_vec(st.theta0.clone())),
            "NumberOfParameters" if !arx => Value::scalar(self.np() as f64),
            "ParameterCovariance" => Value::Num(st.p.clone()),
            "InitialParameterCovariance" => Value::Num(st.p0.clone()),
            "EstimationMethod" => Value::Char(st.rule.method.name().into()),
            "ForgettingFactor" => Value::scalar(st.rule.lambda),
            "AdaptationGain" => Value::scalar(st.rule.gain),
            "NormalizationBias" => Value::scalar(st.rule.bias),
            "NoiseCovariance" => Value::scalar(st.rule.r2),
            "ProcessNoiseCovariance" => Value::Num(st.rule.r1.clone()),
            "EstimationEnabled" => Value::boolean(st.enabled),
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        let r = (|| -> Result<()> {
            let mut st = self.st.borrow_mut();
            match name {
                "EstimationEnabled" => st.enabled = v.as_scalar()? != 0.0,
                "ForgettingFactor" => {
                    let l = v.as_scalar()?;
                    if !(l > 0.0 && l <= 1.0) {
                        return Err(Error::msg("the forgetting factor must be in (0, 1]"));
                    }
                    st.rule.lambda = l;
                }
                "AdaptationGain" => st.rule.gain = v.as_scalar()?,
                "NoiseCovariance" => st.rule.r2 = v.as_scalar()?,
                _ => return Err(Error::msg(format!("the property {name} cannot be changed after creation")).hint("settable: EstimationEnabled, ForgettingFactor, AdaptationGain, NoiseCovariance")),
            }
            Ok(())
        })();
        Some(r)
    }
    fn callable(&self) -> bool {
        true
    }
    fn call(&self, _it: &mut Interpreter, args: Vec<Value>, _nargout: usize) -> Option<Result<Vec<Value>>> {
        Some(self.step(&args))
    }
    fn index(&self, _it: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        Some(self.step(&args).map(|v| v.into_iter().next().unwrap_or_else(|| Value::Num(Matrix::zeros(0, 0)))))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Name-value options shared by the estimators, from index `i` on.
/// The parsed options: the rule, InitialParameters, InitialParameterCovariance and (InitialA, InitialB).
type Options = (Rule, Option<Vec<f64>>, Option<Matrix>, Option<(Vec<f64>, Matrix)>);

fn options(a: &[Value], i: usize, np: usize, fname: &str) -> Result<Options> {
    let mut rule = Rule::new(np);
    let mut theta0 = None;
    let mut p0 = None;
    let mut ab0: Option<(Vec<f64>, Matrix)> = None;
    let mut k = i;
    while k < a.len() {
        let key = match &a[k] {
            Value::Str(s) | Value::Char(s) => s.to_lowercase(),
            _ => return Err(Error::msg(format!("{fname}: expected an option name at argument {}", k + 1))),
        };
        let v = a.get(k + 1).ok_or_else(|| Error::msg(format!("missing the value of \"{key}\"")))?;
        match key.as_str() {
            "estimationmethod" => {
                rule.method = Method::parse(&match v {
                    Value::Str(s) | Value::Char(s) => s.clone(),
                    _ => return Err(Error::msg("EstimationMethod must be text")),
                })?
            }
            "forgettingfactor" => {
                rule.lambda = v.as_scalar()?;
                if !(rule.lambda > 0.0 && rule.lambda <= 1.0) {
                    return Err(Error::msg("the forgetting factor must be in (0, 1]"));
                }
            }
            "adaptationgain" => rule.gain = v.as_scalar()?,
            "normalizationbias" => rule.bias = v.as_scalar()?,
            "noisecovariance" => rule.r2 = v.as_scalar()?,
            "processnoisecovariance" => {
                let m = v.to_matrix()?;
                rule.r1 = if m.numel() == 1 { Matrix::eye(np, np).map(|x| x * m.data[0]) } else if m.rows == np && m.cols == np { m } else { return Err(Error::msg(format!("ProcessNoiseCovariance must be a scalar or {np}×{np}"))) };
            }
            "initialparametercovariance" => {
                let m = v.to_matrix()?;
                p0 = Some(if m.numel() == 1 { Matrix::eye(np, np).map(|x| x * m.data[0]) } else if m.numel() == np && m.rows.min(m.cols) == 1 { { let mut d = Matrix::zeros(np, np); for (j, x) in m.data.iter().enumerate() { d.set(j, j, *x); } d } } else if m.rows == np && m.cols == np { m } else { return Err(Error::msg(format!("InitialParameterCovariance must be a scalar, a vector of {np} or {np}×{np}"))) });
            }
            "initialparameters" => {
                let m = v.to_matrix()?;
                if m.numel() != np {
                    return Err(Error::msg(format!("InitialParameters needs {np} values")));
                }
                theta0 = Some(m.data.to_vec());
            }
            "initiala" => ab0.get_or_insert((vec![], Matrix::zeros(0, 0))).0 = v.to_matrix()?.data.to_vec(),
            "initialb" => ab0.get_or_insert((vec![], Matrix::zeros(0, 0))).1 = v.to_matrix()?,
            _ => {
                return Err(Error::msg(format!("unknown option \"{key}\"")).hint(
                    "options: EstimationMethod, ForgettingFactor, AdaptationGain, NormalizationBias, NoiseCovariance, ProcessNoiseCovariance, InitialParameterCovariance, InitialParameters (recursiveLS), InitialA and InitialB (recursiveARX)",
                ))
            }
        }
        k += 2;
    }
    Ok((rule, theta0, p0, ab0))
}

fn whole(v: &Value, what: &str) -> Result<Vec<usize>> {
    let m = v.to_matrix()?;
    if m.data.iter().any(|&x| !(0.0..=100.0).contains(&x) || x.fract() != 0.0) {
        return Err(Error::msg(format!("{what} must be whole numbers from 0 to 100")));
    }
    Ok(m.data.iter().map(|&x| x as usize).collect())
}

/// `[na nb nk]` with nb and nk one per input: (na, nb, nk).
fn arx_orders(v: &Value) -> Result<(usize, Vec<usize>, Vec<usize>)> {
    let o = whole(v, "the orders [na nb nk]")?;
    if o.len() < 3 || (o.len() - 1) % 2 != 0 {
        return Err(Error::msg("give the orders as [na nb nk], with nb and nk one per input ([na nb1 nb2 nk1 nk2])"));
    }
    let m = (o.len() - 1) / 2;
    Ok((o[0], o[1..1 + m].to_vec(), o[1 + m..].to_vec()))
}

fn make(what: Structure, rule: Rule, theta0: Vec<f64>, p0: Matrix) -> Recursive {
    let nu = match &what {
        Structure::Arx { nb, .. } => nb.len(),
        Structure::Ls { .. } => 0,
    };
    let st = State { theta: theta0.clone(), p: p0.clone(), ypast: vec![], upast: vec![vec![]; nu], rule, enabled: true, theta0, p0 };
    Recursive { what, st: Rc::new(RefCell::new(st)) }
}

/// `obj = recursiveARX([na nb nk], ...)`.
pub fn recursive_arx(a: &[Value]) -> Result<Value> {
    let o = a.first().ok_or_else(|| Error::msg("recursiveARX needs the orders [na nb nk]"))?;
    let (na, nb, nk) = arx_orders(o)?;
    let np = na + nb.iter().sum::<usize>();
    if np == 0 {
        return Err(Error::msg("the model has no parameters: na and nb are all zero"));
    }
    let (rule, theta0, p0, ab0) = options(a, 1, np, "recursiveARX")?;
    if theta0.is_some() {
        return Err(Error::msg("recursiveARX takes InitialA and InitialB, not InitialParameters"));
    }
    let mut th = vec![0.0; np];
    if let Some((ia, ib)) = ab0 {
        if !ia.is_empty() {
            if ia.len() != na + 1 || ia[0] != 1.0 {
                return Err(Error::msg(format!("InitialA must be [1 a1 … a{na}] ({} values starting with 1)", na + 1)));
            }
            th[..na].copy_from_slice(&ia[1..]);
        }
        if ib.numel() > 0 {
            let mut off = na;
            for (c, (&n, &k)) in nb.iter().zip(&nk).enumerate() {
                if ib.rows != nb.len() || ib.cols < k + n {
                    return Err(Error::msg(format!("InitialB needs one row per input with nk zeros and then nb values ({} columns for input {})", k + n, c + 1)));
                }
                for j in 0..n {
                    th[off + j] = ib.get(c, k + j);
                }
                off += n;
            }
        }
    }
    let p0 = p0.unwrap_or_else(|| Matrix::eye(np, np).map(|x| x * 1e4));
    Ok(object_val(make(Structure::Arx { na, nb, nk }, rule, th, p0)))
}

/// `obj = recursiveLS(np, ...)` or `recursiveLS(np, theta0, ...)`.
pub fn recursive_ls(a: &[Value]) -> Result<Value> {
    let np = a.first().ok_or_else(|| Error::msg("recursiveLS needs the number of parameters"))?.as_scalar()?;
    if !(np >= 1.0 && np.fract() == 0.0) {
        return Err(Error::msg("the number of parameters must be a positive whole number"));
    }
    let np = np as usize;
    let (start, i) = match a.get(1) {
        Some(Value::Str(_) | Value::Char(_)) | None => (None, 1),
        Some(v) => {
            let m = v.to_matrix()?;
            if m.numel() != np {
                return Err(Error::msg(format!("the initial parameters need {np} values")));
            }
            (Some(m.data.to_vec()), 2)
        }
    };
    let (rule, theta0, p0, ab0) = options(a, i, np, "recursiveLS")?;
    if ab0.is_some() {
        return Err(Error::msg("recursiveLS takes InitialParameters, not InitialA or InitialB"));
    }
    let th = theta0.or(start).unwrap_or_else(|| vec![0.0; np]);
    let p0 = p0.unwrap_or_else(|| Matrix::eye(np, np).map(|x| x * 1e4));
    Ok(object_val(make(Structure::Ls { np }, rule, th, p0)))
}

/// The estimator in `v`, if it is one.
pub fn of(v: &Value) -> Option<Recursive> {
    crate::handles::object_ref::<Recursive>(v)
}

/// `[thm, yhat, P, phi] = rarx(z, [na nb nk], adm, adg, th0, P0)`: the ARX parameters estimated
/// recursively over the data, one row of thm per sample (θ = [a1 … a_na b1 … b_nb]).
pub fn rarx(a: &[Value]) -> Result<Vec<Value>> {
    let (y, u) = match a.first() {
        Some(v) if crate::control::iddata::iddata_of(v).is_some() => {
            let d = crate::control::iddata::iddata_of(v).unwrap_or_else(|| unreachable!());
            (d.0.y.clone(), d.0.u.clone())
        }
        Some(v) => {
            let z = v.to_matrix()?;
            if z.cols < 1 {
                return Err(Error::msg("rarx needs data z = [y u]"));
            }
            (crate::matrix::Matrix::new(z.rows, 1, z.data[..z.rows].to_vec()), Matrix::new(z.rows, z.cols - 1, z.data[z.rows..].to_vec()))
        }
        None => return Err(Error::msg("rarx needs data: rarx(z, [na nb nk], adm, adg)")),
    };
    if y.cols != 1 {
        return Err(Error::msg("rarx handles one output"));
    }
    let (na, nb, nk) = arx_orders(a.get(1).ok_or_else(|| Error::msg("rarx needs the orders [na nb nk]"))?)?;
    if nb.len() != u.cols {
        return Err(Error::msg(format!("the data has {} input(s) but the orders give {}", u.cols, nb.len())));
    }
    let np = na + nb.iter().sum::<usize>();
    let mut rule = Rule::new(np);
    let adm = match a.get(2) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        None => "ff".into(),
        _ => return Err(Error::msg("adm must be \"ff\", \"kf\", \"ng\" or \"ug\"")),
    };
    rule.method = Method::parse(&adm)?;
    if let Some(v) = a.get(3) {
        let g = v.to_matrix()?;
        match rule.method {
            Method::Forgetting => rule.lambda = v.as_scalar()?,
            Method::Kalman => rule.r1 = if g.numel() == 1 { Matrix::eye(np, np).map(|x| x * g.data[0]) } else { g },
            _ => rule.gain = v.as_scalar()?,
        }
    } else if rule.method == Method::Forgetting {
        rule.lambda = 1.0;
    }
    let th0 = match a.get(4) {
        Some(v) => v.to_matrix()?.data.to_vec(),
        None => vec![0.0; np],
    };
    if th0.len() != np {
        return Err(Error::msg(format!("th0 needs {np} values")));
    }
    let p0 = match a.get(5) {
        Some(v) => v.to_matrix()?,
        None => Matrix::eye(np, np).map(|x| x * 1e4),
    };
    let est = make(Structure::Arx { na, nb, nk }, rule, th0, p0);
    let n = y.rows;
    let mut thm = Matrix::zeros(n, np);
    let mut yhat = Vec::with_capacity(n);
    let mut phi_last = vec![0.0; np];
    for t in 0..n {
        let urow = Matrix::new(1, u.cols, (0..u.cols).map(|c| u.get(t, c)).collect());
        phi_last = est.arx_phi(&est.st.borrow(), &urow.data);
        yhat.push(est.run(&Matrix::scalar(y.get(t, 0)), &urow)?[0]);
        let st = est.st.borrow();
        for j in 0..np {
            thm.set(t, j, st.theta[j]);
        }
    }
    let p = est.st.borrow().p.clone();
    Ok(vec![Value::Num(thm), Value::Num(Matrix::col_vec(yhat)), Value::Num(p), Value::Num(Matrix::col_vec(phi_last))])
}
