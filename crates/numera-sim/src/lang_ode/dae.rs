//! `ode15i` (implicit DAEs F(t, y, y') = 0), `decic` (consistent initial values) and `ode15s`
//! with a singular mass matrix (M(t, y) y' = f(t, y)), on the BDF solver of [`crate::dae`].

use super::{col, finish, func_of, Jac, Mass, Opts, Run};
use crate::dae::{self, Bdf, BdfOptions, Residual};
use numera_core::value::Function;
use numera_core::{Error, Interpreter, Matrix, Result, Value};
use std::rc::Rc;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "ode15i",
        "[t, y] = ode15i(odefun, tspan, y0, yp0, options) — implicit differential(-algebraic) equations odefun(t, y, yp) = 0 (a column), by variable-order BDF.\n  y0 and yp0 must be consistent (odefun(t0, y0, yp0) = 0): decic finds them. Index-1 problems, stiff ODEs and algebraic equations mixed with differential ones.\n  options from odeset: RelTol, AbsTol, MaxStep, InitialStep, MaxOrder (1–5), Refine, Events (events(t, y, yp)), Jacobian ({dfdy, dfdyp}, or a function [dfdy, dfdyp] = J(t, y, yp)).\n  [t, y, te, ye, ie] = ode15i(…) with Events; sol = ode15i(…) for deval; with no outputs it plots.",
        ode15i,
    );
    it.register(
        "decic",
        "[y0new, yp0new, resnrm] = decic(odefun, t0, y0, fixed_y0, yp0, fixed_yp0, options) — consistent initial values for ode15i: changes the components of y0 and yp0 whose fixed flag is 0 as little as possible so that odefun(t0, y0new, yp0new) = 0.\n  resnrm is the norm of the residual left. Fix at most n of the 2n values.",
        decic_fn,
    );
}

/// The residual of a problem in the language: odefun(t, y, yp), or M(t, y) yp − f(t, y).
struct LangRes<'a> {
    it: &'a mut Interpreter,
    fun: Rc<Function>,
    /// The mass matrix of `ode15s`, or None for odefun(t, y, yp).
    mass: Option<&'a Mass>,
    jac: &'a Jac,
    err: Option<Error>,
}

impl LangRes<'_> {
    fn eval(&mut self, t: f64, y: &[f64], yp: &[f64]) -> Result<Vec<f64>> {
        let n = y.len();
        let Some(mass) = self.mass else {
            let r = self.it.call_function(&self.fun, vec![Value::scalar(t), col(y), col(yp)], 1)?;
            let r = r.into_iter().next().ok_or_else(|| Error::msg("odefun(t, y, yp) returned nothing"))?.to_matrix()?;
            if r.numel() != n {
                return Err(Error::msg(format!("odefun(t, y, yp) returned {} values but y has {n}", r.numel())).hint("return one residual per element of y0, as a column"));
            }
            return Ok(r.data.into_vec());
        };
        let r = self.it.call_function(&self.fun, vec![Value::scalar(t), col(y)], 1)?;
        let f = r.into_iter().next().ok_or_else(|| Error::msg("odefun(t, y) returned nothing"))?.to_matrix()?;
        if f.numel() != n {
            return Err(Error::msg(format!("odefun(t, y) returned {} values but the state has {n}", f.numel())));
        }
        let m = mass_at(self.it, mass, t, y)?;
        Ok((0..n).map(|i| (0..n).map(|j| m.get(i, j) * yp[j]).sum::<f64>() - f.data[i]).collect())
    }
}

impl Residual for LangRes<'_> {
    fn res(&mut self, t: f64, y: &[f64], yp: &[f64], out: &mut [f64]) -> bool {
        match self.eval(t, y, yp) {
            Ok(r) if r.iter().all(|x| x.is_finite()) => {
                out.copy_from_slice(&r);
                true
            }
            Ok(_) => false,
            Err(e) => {
                self.err.get_or_insert(e);
                false
            }
        }
    }

    fn jac(&mut self, t: f64, y: &[f64], yp: &[f64]) -> Option<(Vec<f64>, Vec<f64>)> {
        if self.mass.is_some() {
            return None;
        }
        let n = y.len();
        let flat = |m: &Matrix| -> Vec<f64> { (0..n * n).map(|q| m.get(q / n, q % n)).collect() };
        match self.jac {
            Jac::Pair(a, b) => Some((flat(a), flat(b))),
            Jac::Func(f) => {
                let f = f.clone();
                let r = match self.it.call_function(&f, vec![Value::scalar(t), col(y), col(yp)], 2) {
                    Ok(r) => r,
                    Err(e) => {
                        self.err.get_or_insert(e);
                        return None;
                    }
                };
                let mats: Vec<Matrix> = r.iter().take(2).filter_map(|v| v.to_matrix().ok()).collect();
                if mats.len() != 2 || mats.iter().any(|m| m.rows != n || m.cols != n) {
                    self.err.get_or_insert(Error::msg(format!("the Jacobian function must return [dfdy, dfdyp], both {n}×{n}")));
                    return None;
                }
                Some((flat(&mats[0]), flat(&mats[1])))
            }
            _ => None,
        }
    }
}

fn mass_at(it: &mut Interpreter, mass: &Mass, t: f64, y: &[f64]) -> Result<Matrix> {
    let n = y.len();
    let m = match mass {
        Mass::None => Matrix::eye(n, n),
        Mass::Const(m) => m.clone(),
        Mass::Func(f, dep) => {
            let args = if *dep { vec![Value::scalar(t), col(y)] } else { vec![Value::scalar(t)] };
            it.call_function(f, args, 1)?.into_iter().next().ok_or_else(|| Error::msg("Mass returned nothing"))?.to_matrix()?
        }
    };
    if m.rows != n || m.cols != n {
        return Err(Error::msg(format!("Mass returned a {}×{} matrix for {n} states", m.rows, m.cols)));
    }
    Ok(m)
}

/// Whether ode15s must treat the mass matrix as singular: MassSingular, or its smallest
/// singular value at the start.
pub(super) fn mass_is_singular(it: &mut Interpreter, o: &Opts, t0: f64, y0: &[f64]) -> Result<bool> {
    if matches!(o.mass, Mass::None) {
        return Ok(false);
    }
    if let Some(s) = o.mass_singular {
        return Ok(s);
    }
    let m = mass_at(it, &o.mass, t0, y0)?;
    let (_, s, _) = m.svd()?;
    let big = s.iter().cloned().fold(0.0, f64::max);
    Ok(s.iter().any(|&x| x <= 1e-12 * big.max(f64::MIN_POSITIVE)))
}

fn bdf_options(o: &Opts, span: f64) -> BdfOptions {
    BdfOptions {
        rtol: o.rtol,
        atol: o.atol.clone(),
        h0: o.initial_step,
        hmax: o.max_step.unwrap_or(0.1 * span).abs().min(span),
        max_order: o.max_order.unwrap_or(5),
    }
}

/// Event values, terminal flags and directions: events(t, y) or events(t, y, yp).
fn events_at(it: &mut Interpreter, ev: &Function, with_yp: bool, t: f64, y: &[f64], yp: &[f64]) -> Result<(Vec<f64>, Vec<bool>, Vec<f64>)> {
    if !with_yp {
        return super::events_at(it, ev, t, y);
    }
    let r = it.call_function(ev, vec![Value::scalar(t), col(y), col(yp)], 3)?;
    if r.len() < 3 {
        return Err(Error::msg("the Events function must return [value, isterminal, direction]"));
    }
    let v = r[0].to_matrix()?.data.into_vec();
    let spread = |m: Matrix| -> Result<Vec<f64>> {
        match m.numel() {
            1 => Ok(vec![m.data[0]; v.len()]),
            k if k == v.len() => Ok(m.data.into_vec()),
            k => Err(Error::msg(format!("the Events function returned {} values but {k} flags", v.len()))),
        }
    };
    let term = spread(r[1].to_matrix()?)?.into_iter().map(|x| x != 0.0).collect();
    let dir = spread(r[2].to_matrix()?)?;
    Ok((v, term, dir))
}

/// Integrate with the BDF solver from a consistent (y0, yp0); the output as the other solvers
/// give it.
fn integrate(res: &mut LangRes, name: &str, tspan: &[f64], y0: &[f64], yp0: &[f64], o: &Opts, with_yp: bool) -> Result<Run> {
    let (t0, tf) = (tspan[0], tspan[tspan.len() - 1]);
    let dir = if tf > t0 { 1.0 } else { -1.0 };
    let mut b = Bdf::new(t0, y0, yp0, tf, bdf_options(o, (tf - t0).abs()));
    let refine = if tspan.len() > 2 { 1 } else { o.refine.unwrap_or(1) };
    let mut run = Run::default();
    run.t.push(t0);
    run.y.push(y0.to_vec());
    run.xs.push(t0);
    run.ys.push(y0.to_vec());
    run.yps.push(yp0.to_vec());
    let mut next_out = 1;
    let mut gprev = match &o.events {
        Some(ev) => Some(events_at(res.it, ev, with_yp, t0, y0, yp0)?),
        None => None,
    };
    loop {
        res.it.check_interrupt()?;
        let t = b.t();
        if dir * (tf - t) <= 0.0 {
            break;
        }
        let r = b.step(res, tf);
        if let Some(e) = res.err.take() {
            return Err(e);
        }
        if let Err(m) = r {
            res.it.print(&format!("warning: {name}: {m}; the solution stops there\n"));
            break;
        }
        if b.stats.steps > 5_000_000 {
            return Err(Error::msg(format!("{name}: too many steps")));
        }
        let t1 = b.t();
        let h = t1 - t;
        // events on the interpolating polynomial
        let mut stop_at: Option<f64> = None;
        if let (Some(ev), Some((gp, _, _))) = (&o.events, &gprev) {
            let (g1, term, edir) = events_at(res.it, ev, with_yp, t1, b.y(), b.yp())?;
            let mut found: Vec<(f64, usize)> = Vec::new();
            for i in 0..g1.len().min(gp.len()) {
                let (a, c) = (gp[i], g1[i]);
                let up = a < 0.0 && c >= 0.0;
                let down = a > 0.0 && c <= 0.0;
                if (up && edir[i] >= 0.0) || (down && edir[i] <= 0.0) {
                    let (mut sl, mut sr, mut gl, mut gr) = (0.0, 1.0, a, c);
                    let mut side = 0;
                    for _ in 0..100 {
                        if (sr - sl) * h.abs() <= 4.0 * f64::EPSILON * t.abs().max(t1.abs()).max(h.abs()) {
                            break;
                        }
                        let mut s = sr - gr * (sr - sl) / (gr - gl);
                        if !(s > sl && s < sr) {
                            s = 0.5 * (sl + sr);
                        }
                        let (ys, yps) = b.interpolate(t + s * h);
                        let gs = events_at(res.it, ev, with_yp, t + s * h, &ys, &yps)?.0[i];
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
                if stop_at.is_some_and(|st| s > st) {
                    break;
                }
                run.te.push(t + s * h);
                run.ye.push(b.interpolate(t + s * h).0);
                run.ie.push(i);
                if term[i] && stop_at.is_none() {
                    stop_at = Some(s);
                }
            }
            gprev = Some((g1, term, edir));
        }
        let smax = stop_at.unwrap_or(1.0);
        if tspan.len() > 2 {
            while next_out < tspan.len() && dir * (tspan[next_out] - (t + smax * h)) <= 0.0 {
                let y = if tspan[next_out] == t1 { b.y().to_vec() } else { b.interpolate(tspan[next_out]).0 };
                run.t.push(tspan[next_out]);
                run.y.push(y);
                next_out += 1;
            }
        } else {
            for k in 1..refine {
                let s = k as f64 / refine as f64;
                if s >= smax {
                    break;
                }
                run.t.push(t + s * h);
                run.y.push(b.interpolate(t + s * h).0);
            }
            if stop_at.is_none() {
                run.t.push(t1);
                run.y.push(b.y().to_vec());
            }
        }
        if let Some(s) = stop_at {
            let te = t + s * h;
            let (ye, ype) = b.interpolate(te);
            if run.t.last() != Some(&te) {
                run.t.push(te);
                run.y.push(ye.clone());
            }
            run.xs.push(te);
            run.ys.push(ye);
            run.yps.push(ype);
            break;
        }
        run.xs.push(t1);
        run.ys.push(b.y().to_vec());
        run.yps.push(b.yp().to_vec());
    }
    Ok(run)
}

fn tspan_of(v: Option<&Value>) -> Result<Vec<f64>> {
    let tspan = v.ok_or_else(|| Error::msg("missing tspan, e.g. [0 10]"))?.to_matrix()?.data.into_vec();
    if tspan.len() < 2 {
        return Err(Error::msg("tspan must have at least two values, [t0 tf]"));
    }
    let dir = if tspan[tspan.len() - 1] > tspan[0] { 1.0 } else { -1.0 };
    if tspan.windows(2).any(|w| dir * (w[1] - w[0]) <= 0.0) {
        return Err(Error::msg("tspan must be strictly increasing or strictly decreasing"));
    }
    Ok(tspan)
}

/// The largest residual entry, against the size of y and yp.
fn inconsistency(r: &[f64], y: &[f64], yp: &[f64]) -> f64 {
    let big = |v: &[f64]| v.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    big(r) / (1.0 + big(y).max(big(yp)))
}

fn ode15i(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let fun = func_of(a.first().ok_or_else(|| Error::msg("ode15i needs odefun(t, y, yp), tspan, y0 and yp0"))?, "the first argument").map_err(|e| e.hint("for example @(t, y, yp) yp + y"))?;
    let tspan = tspan_of(a.get(1))?;
    let y0 = a.get(2).ok_or_else(|| Error::msg("missing the initial state y0"))?.to_matrix()?.data.into_vec();
    let yp0 = a.get(3).ok_or_else(|| Error::msg("missing the initial slope yp0").hint("[y0, yp0] = decic(odefun, t0, y0, fixed_y0, yp0, fixed_yp0) finds consistent ones"))?.to_matrix()?.data.into_vec();
    if a.len() > 5 {
        return Err(Error::msg("ode15i takes (odefun, tspan, y0, yp0, options)").hint("capture extra parameters in the function: @(t, y, yp) f(t, y, yp, p)"));
    }
    let n = y0.len();
    if n == 0 || yp0.len() != n {
        return Err(Error::msg(format!("y0 and yp0 must have the same, non-zero length (got {} and {})", n, yp0.len())));
    }
    let o = super::read_opts(a.get(4), n)?;
    if !matches!(o.mass, Mass::None) {
        return Err(Error::msg("ode15i has no Mass option: write M*yp into the residual"));
    }
    let mut res = LangRes { it, fun, mass: None, jac: &o.jac, err: None };
    let r0 = res.eval(tspan[0], &y0, &yp0)?;
    if inconsistency(&r0, &y0, &yp0) > o.rtol.max(1e-6) {
        return Err(Error::msg(format!("ode15i needs consistent initial values: odefun(t0, y0, yp0) is {:.3e}, not 0", r0.iter().fold(0.0f64, |a, x| a.max(x.abs()))))
            .hint("[y0, yp0] = decic(odefun, t0, y0, fixed_y0, yp0, fixed_yp0) adjusts them"));
    }
    let run = integrate(&mut res, "ode15i", &tspan, &y0, &yp0, &o, true)?;
    finish(it, "ode15i", run, n, o.events.is_some(), nargout)
}

/// ode15s with a singular mass matrix: M(t, y) y' = f(t, y) as the DAE M y' − f = 0, starting
/// from values made consistent: the differential components of y0 are kept, the algebraic
/// ones (the columns of M that are zero) and y' found.
pub(super) fn mass_dae(it: &mut Interpreter, fun: &Rc<Function>, tspan: &[f64], y0: &[f64], o: &Opts) -> Result<Run> {
    let n = y0.len();
    let m0 = mass_at(it, &o.mass, tspan[0], y0)?;
    let algebraic: Vec<bool> = (0..n).map(|j| (0..n).all(|i| m0.get(i, j) == 0.0)).collect();
    let mut res = LangRes { it, fun: fun.clone(), mass: Some(&o.mass), jac: &Jac::None, err: None };
    let fixed: Vec<bool> = algebraic.iter().map(|a| !a).collect();
    let r = dae::decic(&mut res, tspan[0], y0, &fixed, &vec![0.0; n], &vec![false; n], 1e-10);
    if let Some(e) = res.err.take() {
        return Err(e);
    }
    let (y, yp, rn) = r.map_err(Error::msg)?;
    if inconsistency(&[rn], &y, &yp) > o.rtol.max(1e-6) {
        return Err(Error::msg("ode15s: no consistent initial values near y0 for the singular mass matrix").hint("check the algebraic equations at t0, or give y0 that satisfies them"));
    }
    integrate(&mut res, "ode15s", tspan, &y, &yp, o, false)
}

fn flags(v: Option<&Value>, n: usize, what: &str) -> Result<Vec<bool>> {
    let m = v.ok_or_else(|| Error::msg(format!("decic needs {what}")))?.to_matrix()?;
    match m.numel() {
        0 => Ok(vec![false; n]),
        k if k == n => Ok(m.data.iter().map(|&x| x != 0.0).collect()),
        k => Err(Error::msg(format!("{what} must have {n} values (1 keeps a component, 0 lets it change), got {k}"))),
    }
}

fn decic_fn(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    if a.len() < 6 {
        return Err(Error::msg("decic(odefun, t0, y0, fixed_y0, yp0, fixed_yp0, options)"));
    }
    let fun = func_of(&a[0], "the first argument")?;
    let t0 = a[1].as_scalar()?;
    let y0 = a[2].to_matrix()?.data.into_vec();
    let n = y0.len();
    let fy = flags(a.get(3), n, "fixed_y0")?;
    let yp0 = a[4].to_matrix()?.data.into_vec();
    if yp0.len() != n {
        return Err(Error::msg(format!("yp0 must have {n} values like y0, got {}", yp0.len())));
    }
    let fyp = flags(a.get(5), n, "fixed_yp0")?;
    let fixed = fy.iter().chain(&fyp).filter(|&&f| f).count();
    if fixed > n {
        return Err(Error::msg(format!("decic: {fixed} values are fixed, but at most {n} can be (the number of equations)")));
    }
    let o = super::read_opts(a.get(6), n)?;
    let mut res = LangRes { it, fun, mass: None, jac: &o.jac, err: None };
    let r = dae::decic(&mut res, t0, &y0, &fy, &yp0, &fyp, 1e-3 * o.rtol);
    if let Some(e) = res.err.take() {
        return Err(e);
    }
    let (y, yp, rn) = r.map_err(Error::msg)?;
    let mut out = vec![Value::Num(Matrix::col_vec(y)), Value::Num(Matrix::col_vec(yp))];
    if nargout >= 3 {
        out.push(Value::scalar(rn));
    }
    Ok(out)
}
