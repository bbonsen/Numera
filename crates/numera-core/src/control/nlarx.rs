//! Nonlinear ARX models (`nlarx`): y(t) = f(φ(t)) with the regressors
//! φ(t) = [y(t−1) … y(t−na), u_c(t−nk_c) … u_c(t−nk_c−nb_c+1)] and f a sigmoid network
//! (MATLAB's idSigmoidNetwork) or linear (idLinear). The regressors are standardized (x), and
//!   f = ȳ + s_y (Lᵀx + d + Σ_k a_k σ(b_kᵀx + c_k)),   σ(z) = 1 / (1 + e^(−z)).
//! The fit minimises the one-step prediction error (MATLAB's default "prediction" focus), which
//! is a regression of y on measured past values: the linear part by least squares, then all
//! parameters by Levenberg–Marquardt from units placed across the data.

#![allow(clippy::needless_range_loop)]

use std::rc::Rc;

use super::iddata::{iddata_of, IdData};
use super::ident::fit_percent;
use super::la;
use crate::error::{Error, Result};
use crate::handles::{object_val, Object};
use crate::matrix::Matrix;
use crate::value::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Fcn {
    Linear,
    Sigmoid(usize),
}

#[derive(Clone, Debug)]
struct Unit {
    a: f64,
    b: Vec<f64>,
    c: f64,
}

#[derive(Clone, Debug)]
struct Inner {
    na: usize,
    nb: Vec<usize>,
    nk: Vec<usize>,
    ts: f64,
    fcn: Fcn,
    mu: Vec<f64>,
    sd: Vec<f64>,
    ymu: f64,
    ysd: f64,
    lin: Vec<f64>,
    off: f64,
    units: Vec<Unit>,
    fit: f64,
    out_name: String,
    in_names: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Nlarx(Rc<Inner>);

fn sigma(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

impl Inner {
    fn nr(&self) -> usize {
        self.na + self.nb.iter().sum::<usize>()
    }
    /// The first sample whose regressors are all inside the data.
    fn t0(&self) -> usize {
        let ulag = self.nb.iter().zip(&self.nk).map(|(&b, &k)| if b == 0 { 0 } else { k + b - 1 }).max().unwrap_or(0);
        self.na.max(ulag)
    }
    /// φ(t) from the outputs `y` (only samples before t are read) and the inputs.
    fn phi(&self, y: &[f64], u: &[Vec<f64>], t: usize) -> Vec<f64> {
        let mut p: Vec<f64> = (1..=self.na).map(|i| y[t - i]).collect();
        for (c, (&b, &k)) in self.nb.iter().zip(&self.nk).enumerate() {
            for j in 0..b {
                p.push(u[c][t - k - j]);
            }
        }
        p
    }
    fn eval(&self, phi: &[f64]) -> f64 {
        let x: Vec<f64> = phi.iter().zip(self.mu.iter().zip(&self.sd)).map(|(v, (m, s))| (v - m) / s).collect();
        let mut f = self.off + self.lin.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>();
        for un in &self.units {
            f += un.a * sigma(un.b.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>() + un.c);
        }
        self.ymu + self.ysd * f
    }
    /// k-step ahead predictions (None: pure simulation). The first t0 samples, and the samples
    /// before each prediction's start, are the measured ones.
    fn response(&self, y: &[f64], u: &[Vec<f64>], k: Option<usize>) -> Vec<f64> {
        let n = y.len();
        let t0 = self.t0();
        let mut out = y.to_vec();
        match k {
            None => {
                for t in t0..n {
                    let p = self.phi(&out, u, t);
                    out[t] = self.eval(&p);
                }
            }
            Some(k) => {
                let mut buf = y.to_vec();
                for t in t0..n {
                    // start from measured data up to t − k, then k steps of the model
                    let s = t.saturating_sub(k - 1).max(t0);
                    buf[..s].copy_from_slice(&y[..s]);
                    for q in s..=t {
                        let p = self.phi(&buf, u, q);
                        buf[q] = self.eval(&p);
                    }
                    out[t] = buf[t];
                }
            }
        }
        out
    }
}

impl Nlarx {
    /// k-step predictions (None: simulation) for the data's outputs and inputs.
    pub fn response(&self, y: &[Vec<f64>], u: &[Vec<f64>], k: Option<usize>) -> Result<Vec<Vec<f64>>> {
        let s = &self.0;
        if y.len() != 1 {
            return Err(Error::msg("a nonlinear ARX model has one output"));
        }
        if u.len() != s.nb.len() {
            return Err(Error::msg(format!("the model has {} input(s), the data {}", s.nb.len(), u.len())));
        }
        if y[0].len() <= s.t0() {
            return Err(Error::msg(format!("the data needs more than {} samples (the largest lag)", s.t0())));
        }
        Ok(vec![s.response(&y[0], u, k)])
    }
    pub fn ts(&self) -> f64 {
        self.0.ts
    }
    fn regressor_names(&self) -> Vec<String> {
        let s = &self.0;
        let mut v: Vec<String> = (1..=s.na).map(|i| format!("{}(t-{i})", s.out_name)).collect();
        for (c, (&b, &k)) in s.nb.iter().zip(&s.nk).enumerate() {
            for j in 0..b {
                let lag = k + j;
                v.push(if lag == 0 { format!("{}(t)", s.in_names[c]) } else { format!("{}(t-{lag})", s.in_names[c]) });
            }
        }
        v
    }
    fn fcn_name(&self) -> String {
        match self.0.fcn {
            Fcn::Linear => "linear (idLinear)".into(),
            Fcn::Sigmoid(n) => format!("sigmoid network with {n} unit{} (idSigmoidNetwork)", if n == 1 { "" } else { "s" }),
        }
    }
}

impl Object for Nlarx {
    fn class(&self) -> &'static str {
        "idnlarx"
    }
    fn display(&self, name: &str) -> String {
        let s = &self.0;
        let lead = if name.is_empty() { String::new() } else { format!("{name} = ") };
        format!(
            "{lead}nonlinear ARX model: 1 output, {} input{} (Ts = {})\n  Regressors: {}\n  Output function: {}\n  Fit to estimation data: {:.2} % (one-step prediction)\n",
            s.nb.len(),
            if s.nb.len() == 1 { "" } else { "s" },
            crate::control::lti::fmt_c(s.ts),
            self.regressor_names().join(", "),
            self.fcn_name(),
            s.fit
        )
    }
    fn describe(&self) -> String {
        format!("idnlarx, {} regressors", self.0.nr())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let s = &self.0;
        let row = |v: &[usize]| Value::Num(Matrix::row_vec(v.iter().map(|&x| x as f64).collect()));
        Some(match name {
            "Ts" => Value::scalar(s.ts),
            "na" => Value::scalar(s.na as f64),
            "nb" => row(&s.nb),
            "nk" => row(&s.nk),
            "Regressors" => crate::containers::cell_val(crate::containers::CellArray::new(s.nr(), 1, self.regressor_names().into_iter().map(Value::Char).collect())),
            "OutputFcn" => Value::Char(match s.fcn {
                Fcn::Linear => "idLinear".into(),
                Fcn::Sigmoid(_) => "idSigmoidNetwork".into(),
            }),
            "NumberOfUnits" => Value::scalar(s.units.len() as f64),
            "FitPercent" => Value::scalar(s.fit),
            "OutputName" => Value::Char(s.out_name.clone()),
            "InputName" => crate::containers::cell_val(crate::containers::CellArray::new(s.in_names.len(), 1, s.in_names.iter().cloned().map(Value::Char).collect())),
            _ => return None,
        })
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The model in `v`, if it is one.
pub fn of(v: &Value) -> Option<Nlarx> {
    crate::handles::object_ref::<Nlarx>(v)
}

/// A small fixed-seed generator: the same data gives the same model everywhere.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn normal(&mut self) -> f64 {
        let (u1, u2) = (self.next().max(1e-300), self.next());
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Least squares with a small ridge on the columns from `ridge_from` on.
fn ridge_lsq(cols: &[Vec<f64>], z: &[f64], ridge_from: usize, rho: f64) -> Result<Vec<f64>> {
    let p = cols.len();
    let mut ata = Matrix::zeros(p, p);
    let mut atb = Matrix::zeros(p, 1);
    for i in 0..p {
        for j in 0..=i {
            let v: f64 = cols[i].iter().zip(&cols[j]).map(|(a, b)| a * b).sum();
            ata.set(i, j, v);
            ata.set(j, i, v);
        }
        atb.set(i, 0, cols[i].iter().zip(z).map(|(a, b)| a * b).sum());
        let extra = if i >= ridge_from { rho } else { 1e-12 * (1.0 + ata.get(i, i)) };
        ata.set(i, i, ata.get(i, i) + extra);
    }
    Ok(la::solve(&ata, &atb)?.data.to_vec())
}

/// The orders: na, then nb and nk per input.
type Orders = (usize, Vec<usize>, Vec<usize>);

fn fit(y: &[f64], u: &[Vec<f64>], (na, nb, nk): Orders, ts: f64, fcn: Fcn, names: (String, Vec<String>)) -> Result<Nlarx> {
    let nr = na + nb.iter().sum::<usize>();
    if nr == 0 {
        return Err(Error::msg("the model has no regressors: na and nb are all zero"));
    }
    let mut m = Inner { na, nb, nk, ts, fcn: fcn.clone(), mu: vec![0.0; nr], sd: vec![1.0; nr], ymu: 0.0, ysd: 1.0, lin: vec![0.0; nr], off: 0.0, units: vec![], fit: 0.0, out_name: names.0, in_names: names.1 };
    let t0 = m.t0();
    let n = y.len();
    let rows: Vec<Vec<f64>> = (t0..n).map(|t| m.phi(y, u, t)).collect();
    let nn = rows.len();
    let nunits = match fcn {
        Fcn::Linear => 0,
        Fcn::Sigmoid(k) => k,
    };
    let npar = nr + 1 + nunits * (nr + 2);
    if nn < npar.max(nr + 2) {
        return Err(Error::msg(format!("{nn} usable samples are too few for {npar} parameters")).hint("use more data, fewer units or lower orders"));
    }
    // standardize
    let mean = |v: &mut dyn Iterator<Item = f64>| v.sum::<f64>() / nn as f64;
    for j in 0..nr {
        m.mu[j] = mean(&mut rows.iter().map(|r| r[j]));
        let var = rows.iter().map(|r| (r[j] - m.mu[j]).powi(2)).sum::<f64>() / nn as f64;
        m.sd[j] = if var > 0.0 { var.sqrt() } else { 1.0 };
    }
    let target: Vec<f64> = y[t0..].to_vec();
    m.ymu = mean(&mut target.iter().copied());
    let vy = target.iter().map(|v| (v - m.ymu).powi(2)).sum::<f64>() / nn as f64;
    m.ysd = if vy > 0.0 { vy.sqrt() } else { 1.0 };
    let x: Vec<Vec<f64>> = rows.iter().map(|r| r.iter().enumerate().map(|(j, v)| (v - m.mu[j]) / m.sd[j]).collect()).collect();
    let z: Vec<f64> = target.iter().map(|v| (v - m.ymu) / m.ysd).collect();
    // the linear part
    let mut cols: Vec<Vec<f64>> = (0..nr).map(|j| x.iter().map(|r| r[j]).collect()).collect();
    cols.push(vec![1.0; nn]);
    let th = ridge_lsq(&cols, &z, usize::MAX, 0.0)?;
    m.lin = th[..nr].to_vec();
    m.off = th[nr];
    if nunits > 0 {
        // units: random directions, each sigmoid's transition through a data point
        let mut rng = Lcg(0x5eed_1234_abcd_0001 ^ (nn as u64));
        for _ in 0..nunits {
            let mut b: Vec<f64> = (0..nr).map(|_| rng.normal()).collect();
            let nb = b.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
            let scale = 1.0 + 2.0 * rng.next();
            b.iter_mut().for_each(|v| *v *= scale / nb);
            let r = &x[((rng.next() * nn as f64) as usize).min(nn - 1)];
            let c = -b.iter().zip(r).map(|(a, q)| a * q).sum::<f64>();
            m.units.push(Unit { a: 0.0, b, c });
        }
        // linear weights of everything for these units, then all parameters together
        let rho = 1e-6 * nn as f64;
        let mut cols2 = cols.clone();
        for un in &m.units {
            cols2.push(x.iter().map(|r| sigma(un.b.iter().zip(r).map(|(a, q)| a * q).sum::<f64>() + un.c)).collect());
        }
        let th = ridge_lsq(&cols2, &z, nr + 1, rho)?;
        m.lin = th[..nr].to_vec();
        m.off = th[nr];
        for (k, un) in m.units.iter_mut().enumerate() {
            un.a = th[nr + 1 + k];
        }
        levenberg(&mut m, &x, &z, rho)?;
    }
    let yh = m.response(y, u, Some(1));
    m.fit = fit_percent(&y[t0..], &yh[t0..]);
    Ok(Nlarx(Rc::new(m)))
}

/// Parameters as one vector: lin, off, then (a, b, c) per unit.
fn pack(m: &Inner) -> Vec<f64> {
    let mut p = m.lin.clone();
    p.push(m.off);
    for un in &m.units {
        p.push(un.a);
        p.extend_from_slice(&un.b);
        p.push(un.c);
    }
    p
}

fn unpack(m: &mut Inner, p: &[f64]) {
    let nr = m.lin.len();
    m.lin.copy_from_slice(&p[..nr]);
    m.off = p[nr];
    let mut i = nr + 1;
    for un in &mut m.units {
        un.a = p[i];
        un.b.copy_from_slice(&p[i + 1..i + 1 + nr]);
        un.c = p[i + 1 + nr];
        i += nr + 2;
    }
}

/// Residuals (standardized) and, when asked, the Jacobian of f (rows: samples).
fn residuals(m: &Inner, x: &[Vec<f64>], z: &[f64], jac: bool) -> (Vec<f64>, Option<Matrix>) {
    let nr = m.lin.len();
    let np = nr + 1 + m.units.len() * (nr + 2);
    let mut r = Vec::with_capacity(x.len());
    let mut j = jac.then(|| Matrix::zeros(x.len(), np));
    for (t, xt) in x.iter().enumerate() {
        let mut f = m.off + m.lin.iter().zip(xt).map(|(a, b)| a * b).sum::<f64>();
        if let Some(j) = j.as_mut() {
            for q in 0..nr {
                j.set(t, q, xt[q]);
            }
            j.set(t, nr, 1.0);
        }
        let mut col = nr + 1;
        for un in &m.units {
            let s = sigma(un.b.iter().zip(xt).map(|(a, b)| a * b).sum::<f64>() + un.c);
            f += un.a * s;
            if let Some(j) = j.as_mut() {
                let ds = un.a * s * (1.0 - s);
                j.set(t, col, s);
                for q in 0..nr {
                    j.set(t, col + 1 + q, ds * xt[q]);
                }
                j.set(t, col + 1 + nr, ds);
            }
            col += nr + 2;
        }
        r.push(z[t] - f);
    }
    (r, j)
}

fn levenberg(m: &mut Inner, x: &[Vec<f64>], z: &[f64], rho: f64) -> Result<()> {
    let nr = m.lin.len();
    let cost = |m: &Inner| -> f64 {
        let (r, _) = residuals(m, x, z, false);
        r.iter().map(|v| v * v).sum::<f64>() + rho * pack(m)[nr + 1..].iter().map(|v| v * v).sum::<f64>()
    };
    let mut lam = 1e-3;
    let mut c0 = cost(m);
    for _ in 0..150 {
        let (r, j) = residuals(m, x, z, true);
        let j = j.unwrap_or_else(|| Matrix::zeros(0, 0));
        let p = pack(m);
        let np = p.len();
        // normal equations JᵀJ δ = Jᵀr − ρ θ_nl (ridge on the network parameters)
        let mut a = Matrix::zeros(np, np);
        let mut g = Matrix::zeros(np, 1);
        for q in 0..np {
            for s in 0..=q {
                let v: f64 = (0..r.len()).map(|t| j.get(t, q) * j.get(t, s)).sum();
                a.set(q, s, v);
                a.set(s, q, v);
            }
            let reg = if q > nr { rho } else { 0.0 };
            g.set(q, 0, (0..r.len()).map(|t| j.get(t, q) * r[t]).sum::<f64>() - reg * p[q]);
            a.set(q, q, a.get(q, q) + reg);
        }
        let mut improved = false;
        for _ in 0..12 {
            let mut al = a.clone();
            for q in 0..np {
                al.set(q, q, a.get(q, q) * (1.0 + lam) + 1e-12);
            }
            let Ok(d) = la::solve(&al, &g) else {
                lam *= 10.0;
                continue;
            };
            let trial: Vec<f64> = p.iter().zip(d.data.iter()).map(|(a, b)| a + b).collect();
            let mut mt = m.clone();
            unpack(&mut mt, &trial);
            let c1 = cost(&mt);
            if c1 < c0 {
                let rel = (c0 - c1) / c0.max(1e-300);
                *m = mt;
                c0 = c1;
                lam = (lam / 3.0).max(1e-9);
                improved = true;
                if rel < 1e-10 {
                    return Ok(());
                }
                break;
            }
            lam *= 10.0;
        }
        if !improved {
            break;
        }
    }
    Ok(())
}

/// `idSigmoidNetwork(n)` and `idLinear`: the output-function choice as a small struct.
pub fn fcn_value(kind: &str, units: Option<usize>) -> Value {
    let mut fields = vec![("Type".to_string(), Value::Char(kind.into()))];
    if let Some(n) = units {
        fields.push(("NumberOfUnits".to_string(), Value::scalar(n as f64)));
    }
    crate::containers::struct_val(crate::containers::StructArray::scalar(fields))
}

fn parse_fcn(v: &Value) -> Result<Fcn> {
    let unsupported = |n: &str| Error::msg(format!("the output function {n} is not available")).hint("use idSigmoidNetwork (\"sigmoidnet\", optionally with a number of units) or idLinear (\"linear\")");
    if let Some(t) = v.text() {
        return match t.to_lowercase().as_str() {
            "idsigmoidnetwork" | "sigmoidnet" => Ok(Fcn::Sigmoid(10)),
            "idlinear" | "linear" => Ok(Fcn::Linear),
            other => Err(unsupported(other)),
        };
    }
    if let Value::Struct(s) = v {
        let kind = s.get(0, "Type").and_then(|t| t.text()).unwrap_or_default();
        return match kind {
            "idSigmoidNetwork" => {
                let n = s.get(0, "NumberOfUnits").map(|v| v.as_scalar()).transpose()?.unwrap_or(10.0);
                if !((1.0..=100.0).contains(&n) && n.fract() == 0.0) {
                    return Err(Error::msg("the number of units must be a whole number from 1 to 100"));
                }
                Ok(Fcn::Sigmoid(n as usize))
            }
            "idLinear" => Ok(Fcn::Linear),
            _ => Err(unsupported("in this struct")),
        };
    }
    Err(unsupported("given"))
}

/// `sys = nlarx(data, [na nb nk])`, `nlarx(data, orders, fcn)`, `nlarx(y, u, Ts, orders, fcn)`.
pub fn nlarx_builtin(a: &[Value]) -> Result<Value> {
    let (y, u, ts, names, i) = match a.first() {
        Some(v) if iddata_of(v).is_some() => {
            let d = iddata_of(v).unwrap_or_else(|| unreachable!());
            (IdData::channels(&d.0.y), IdData::channels(&d.0.u), d.0.ts, (d.0.out_names.clone(), d.0.in_names.clone()), 1)
        }
        _ => {
            let get = |k: usize, what: &str| -> Result<Matrix> { a.get(k).ok_or_else(|| Error::msg(format!("nlarx(y, u, Ts, orders) needs {what}")).hint("or nlarx(data, orders) with data = iddata(y, u, Ts)"))?.to_matrix() };
            let (y, u) = (get(0, "the output y")?, get(1, "the input u")?);
            let col = |m: Matrix| if m.rows == 1 && m.cols > 1 { m.transpose() } else { m };
            let (y, u) = (col(y), col(u));
            let ts = get(2, "the sample time Ts")?.as_scalar().ok_or_else(|| Error::msg("the sample time Ts must be one number"))?;
            let on = (0..y.cols).map(|k| format!("y{}", k + 1)).collect();
            let inn = (0..u.cols).map(|k| format!("u{}", k + 1)).collect();
            (IdData::channels(&y), IdData::channels(&u), ts, (on, inn), 3)
        }
    };
    if y.len() != 1 {
        return Err(Error::msg("nlarx handles one output").hint("fit one model per output: nlarx(data(:, k, :), orders)"));
    }
    if u.is_empty() {
        return Err(Error::msg("nlarx needs input data"));
    }
    if !(ts > 0.0 && ts.is_finite()) {
        return Err(Error::msg("the sample time Ts must be a positive number"));
    }
    let o = a.get(i).ok_or_else(|| Error::msg("nlarx needs the orders [na nb nk]"))?.to_matrix()?;
    if o.data.iter().any(|&x| !(0.0..=50.0).contains(&x) || x.fract() != 0.0) {
        return Err(Error::msg("the orders must be whole numbers from 0 to 50"));
    }
    let nu = u.len();
    if o.numel() != 1 + 2 * nu {
        return Err(Error::msg(format!("give the orders as [na nb nk] with one nb and nk per input: {} numbers for {nu} input(s)", 1 + 2 * nu)));
    }
    let na = o.data[0] as usize;
    let nb: Vec<usize> = o.data[1..1 + nu].iter().map(|&x| x as usize).collect();
    let nk: Vec<usize> = o.data[1 + nu..].iter().map(|&x| x as usize).collect();
    let fcn = match a.get(i + 1) {
        Some(v) => parse_fcn(v)?,
        None => Fcn::Sigmoid(10),
    };
    if a.len() > i + 2 {
        return Err(Error::msg("nlarx takes the data, the orders and the output function"));
    }
    Ok(object_val(fit(&y[0], &u, (na, nb, nk), ts, fcn, (names.0[0].clone(), names.1))?))
}
