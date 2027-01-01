//! `pdepe` and `pdeval`: 1-D parabolic and elliptic PDE systems with MATLAB's interface,
//! by the method of lines (roadmap phase 8).
//!
//! The problem is
//!
//! ```text
//! c(x,t,u,uₓ) uₜ = x⁻ᵐ ∂/∂x (xᵐ f(x,t,u,uₓ)) + s(x,t,u,uₓ),   a ≤ x ≤ b, m ∈ {0, 1, 2}
//! p(x,t,u) + q(x,t) f(x,t,u,uₓ) = 0   at x = a and x = b
//! ```
//!
//! Space: a second-order finite-volume discretization in the spirit of Skeel & Berzins
//! (1990), which MATLAB's pdepe also uses. c, f and s are evaluated at a point ξ of each
//! interval, with u and uₓ there from the interval's steady profile: linear for m = 0,
//! a + b·ln x for m = 1, a + b/x for m = 2, and a + b·x² on an interval that starts at the
//! origin. ξ is the midpoint for m = 0, (xᵢ₊₁ − xᵢ)/ln(xᵢ₊₁/xᵢ) for m = 1,
//! xᵢxᵢ₊₁·ln(xᵢ₊₁/xᵢ)/(xᵢ₊₁ − xᵢ) for m = 2 and (m+1)/(m+2)·xᵢ₊₁ at the origin. The flux
//! ξᵐf is then exact for the steady radial solutions ln x and 1/x, which are reproduced on
//! any mesh. Each node balances the fluxes at its two intervals against c·uₜ − s
//! integrated (with weight xᵐ) between split points sᵢ, chosen so that the scheme is also
//! exact for u = x² (smooth radial solutions are even near the origin): sᵢᵐ⁺¹ =
//! (xᵢ₊₁² − xᵢ²)·W/2 with W the flux per unit uᵢ₊₁ − uᵢ (sᵢ = ξ at the origin, the midpoint
//! for m = 0).
//!
//! Events: `options.Events = @(m, t, xmesh, umesh) [value, isterminal, direction]` is
//! checked after each step; zeros are located on the step's dense output (Illinois
//! method) and returned by `[sol, tsol, sole, te, ie] = pdepe(…)`. A boundary with q = 0 (Dirichlet) and a component with c = 0
//! (elliptic) give algebraic equations; for m > 0 and a = 0 the boundary condition at the
//! origin is replaced by symmetry (zero flux), as in MATLAB.
//!
//! Time: the resulting system M y' = G(t, y), M diagonal and possibly singular, is
//! integrated by Rodas4 ([`crate::ode::rodas4_mass_step`]) with error control. The
//! Jacobian of G is banded (each node couples to its neighbours) and is formed by
//! grouped central differences (3·npde evaluations of G per side) and factored with
//! faer's sparse LU on a fixed band pattern. The differential rows are divided by their
//! mass (y' = G/M there; the rows with c = 0 or a Dirichlet end stay algebraic), so c may
//! depend on x, t, u and ∂u/∂x within a step with the integrator's full order.

use crate::ode::{self, Dense, Rhs};
use faer::sparse::linalg::solvers::{Lu, SymbolicLu};
use faer::sparse::{SparseColMat, SymbolicSparseColMat};
use numera_core::value::Function;
use numera_core::{Error, Interpreter, Matrix, Result, Value};
use std::rc::Rc;

pub fn register(it: &mut Interpreter) {
    it.register(
        "pdepe",
        "sol = pdepe(m, pdefun, icfun, bcfun, xmesh, tspan) — solve 1-D parabolic/elliptic PDE systems (method of lines, Rodas4 in time).\n  c(x,t,u,uₓ)·uₜ = x⁻ᵐ·(xᵐ·f(x,t,u,uₓ))ₓ + s(x,t,u,uₓ); m = 0 slab, 1 cylinder, 2 sphere.\n  [c, f, s] = pdefun(x, t, u, dudx) (u, dudx are npde×1); u0 = icfun(x); [pl, ql, pr, qr] = bcfun(xl, ul, xr, ur, t) with p + q·f = 0 at each end (q = 0: Dirichlet).\n  sol(i, j, k) is component k at tspan(i), xmesh(j); for one equation sol is a numel(tspan)×numel(xmesh) matrix.\n  pdepe(…, options) reads RelTol (1e-3), AbsTol (1e-6), MaxStep, InitialStep and Events from odeset; [sol, tsol] = pdepe(…) also returns the times.\n  For m > 0, pdefun is evaluated at MATLAB's ξ-points (Skeel–Berzins), so steady solutions like ln r (m = 1) and 1/r (m = 2) are exact on any mesh.\n  Events: [value, isterminal, direction] = events(m, t, xmesh, umesh) with umesh the solution at the mesh points (npde values per point); [sol, tsol, sole, te, ie] = pdepe(…) returns the event solutions, times and indices; a terminal event ends sol and tsol before it.\n  e.g. sol = pdepe(0, @(x,t,u,dudx) deal(1, dudx, 0), @(x) sin(pi*x), @(xl,ul,xr,ur,t) deal(ul, 0, ur, 0), linspace(0,1,21), linspace(0,0.5,11));",
        pdepe,
    );
    it.register(
        "pdeval",
        "[uout, duoutdx] = pdeval(m, xmesh, ui, xout) — evaluate a pdepe solution ui = sol(j, :, k) (one time, one component) and its x-derivative at the points xout (piecewise-linear interpolation)",
        pdeval,
    );
}

fn func_of(v: &Value, what: &str) -> Result<Rc<Function>> {
    match v {
        Value::Func(f) => Ok(f.clone()),
        Value::Str(n) | Value::Char(n) => Ok(Rc::new(Function::Named(n.clone()))),
        v => Err(Error::msg(format!("pdepe: {what} must be a function handle, got a {}", v.type_name()))),
    }
}

fn vec_arg(v: &Value, what: &str) -> Result<Vec<f64>> {
    let m = v.to_matrix().map_err(|_| Error::msg(format!("pdepe: {what} must be a numeric vector")))?;
    Ok(m.data.into_vec())
}

struct Opts {
    rtol: f64,
    atol: f64,
    max_step: Option<f64>,
    initial_step: Option<f64>,
    events: Option<Rc<Function>>,
}

fn read_opts(v: Option<&Value>) -> Result<Opts> {
    let mut o = Opts { rtol: 1e-3, atol: 1e-6, max_step: None, initial_step: None, events: None };
    let Some(Value::Struct(s)) = v else {
        return match v {
            None => Ok(o),
            Some(Value::Num(m)) if m.is_empty() => Ok(o),
            Some(v) => Err(Error::msg(format!("pdepe: options must come from odeset, got a {}", v.type_name()))),
        };
    };
    if s.numel() != 1 {
        return Err(Error::msg("pdepe: options must be a single struct (from odeset)"));
    }
    for (k, name) in s.fields.iter().enumerate() {
        let v = &s.elems[0][k];
        if matches!(v, Value::Num(m) if m.is_empty()) {
            continue;
        }
        match name.as_str() {
            "RelTol" => o.rtol = v.as_scalar()?,
            "AbsTol" => o.atol = v.to_matrix()?.data.iter().cloned().fold(f64::INFINITY, f64::min),
            "MaxStep" => o.max_step = Some(v.as_scalar()?),
            "InitialStep" => o.initial_step = Some(v.as_scalar()?),
            "Events" => o.events = Some(func_of(v, "the Events function")?),
            "Stats" | "Refine" | "NormControl" | "OutputFcn" => {}
            other => return Err(Error::msg(format!("pdepe: the option {other} does not apply to pdepe")).hint("pdepe reads RelTol, AbsTol, MaxStep and InitialStep")),
        }
    }
    Ok(o)
}

/// The discretized problem: G(t, y) and the diagonal of M(t, y), y node-major
/// (y[j*npde + k] is component k at node j).
struct Mol<'a> {
    it: &'a mut Interpreter,
    m: i32,
    pdefun: Rc<Function>,
    bcfun: Rc<Function>,
    extra: Vec<Value>,
    x: Vec<f64>,
    /// the evaluation point of each interval, and where its two nodes' volumes meet
    xi: Vec<f64>,
    split: Vec<f64>,
    npde: usize,
    /// q = 0 at the left / right end, per component (decided at t0)
    alg_left: Vec<bool>,
    alg_right: Vec<bool>,
    /// symmetry at x = 0 (m > 0): no boundary condition on the left
    origin: bool,
    err: Option<Error>,
    evals: usize,
    /// the algebraic rows, once known: G is then divided by the mass on the other rows, so
    /// the system is y' = G/M there (c may depend on u and t within a step) and the mass 1/0
    alg: Option<Vec<bool>>,
}

fn col(v: &[f64]) -> Value {
    Value::Num(Matrix::col_vec(v.to_vec()))
}

/// ∫_a^b x^m dx
fn wint(a: f64, b: f64, m: i32) -> f64 {
    (b.powi(m + 1) - a.powi(m + 1)) / (m + 1) as f64
}

/// The ξ-point of [a, b] (Skeel & Berzins).
pub fn xi_point(a: f64, b: f64, m: i32) -> f64 {
    match m {
        0 => 0.5 * (a + b),
        _ if a <= 0.0 => (m + 1) as f64 / (m + 2) as f64 * b,
        1 => (b - a) / (b / a).ln(),
        _ => a * b * (b / a).ln() / (b - a),
    }
}

/// Where the volumes of the nodes a and b meet (see the module notes).
pub fn split_point(a: f64, b: f64, m: i32) -> f64 {
    let w = match m {
        0 => return 0.5 * (a + b),
        _ if a <= 0.0 => return xi_point(a, b, m),
        1 => 1.0 / (b / a).ln(),
        _ => a * b / (b - a),
    };
    ((b * b - a * a) * w / 2.0).powf(1.0 / (m + 1) as f64)
}

/// u and uₓ at p in [a, b] from the steady profile through (a, ua) and (b, ub).
fn profile(m: i32, a: f64, b: f64, ua: f64, ub: f64, p: f64) -> (f64, f64) {
    let d = ub - ua;
    match m {
        0 => (ua + d * (p - a) / (b - a), d / (b - a)),
        _ if a <= 0.0 => (ua + d * (p / b).powi(2), 2.0 * p * d / (b * b)),
        1 => {
            let l = (b / a).ln();
            (ua + d * (p / a).ln() / l, d / (p * l))
        }
        _ => (ua + d * (b / p) * (p - a) / (b - a), d * a * b / ((b - a) * p * p)),
    }
}

impl Mol<'_> {
    fn nodes(&self) -> usize {
        self.x.len()
    }

    fn vec_out(&self, v: Option<Value>, what: &str) -> Result<Vec<f64>> {
        let m = v.ok_or_else(|| Error::msg(format!("pdepe: pdefun returned no {what}")).hint("pdefun must return [c, f, s]"))?.to_matrix()?;
        if m.numel() == 1 && self.npde > 1 {
            return Ok(vec![m.data[0]; self.npde]);
        }
        if m.numel() != self.npde {
            return Err(Error::msg(format!("pdepe: pdefun returned {} values of {what} for {} equations", m.numel(), self.npde)));
        }
        Ok(m.data.into_vec())
    }

    /// c, f, s on interval i at time t.
    fn cfs(&mut self, i: usize, t: f64, y: &[f64]) -> Result<[Vec<f64>; 3]> {
        let n = self.npde;
        let (xa, xb) = (self.x[i], self.x[i + 1]);
        let p = self.xi[i];
        let (um, du): (Vec<f64>, Vec<f64>) = (0..n).map(|k| profile(self.m, xa, xb, y[i * n + k], y[(i + 1) * n + k], p)).unzip();
        let mut args = vec![Value::scalar(self.xi[i]), Value::scalar(t), col(&um), col(&du)];
        args.extend(self.extra.iter().cloned());
        let out = self.it.call_function(&self.pdefun, args, 3)?;
        let mut it = out.into_iter();
        Ok([self.vec_out(it.next(), "c")?, self.vec_out(it.next(), "f")?, self.vec_out(it.next(), "s")?])
    }

    /// [pl, ql, pr, qr] at time t.
    fn bc(&mut self, t: f64, y: &[f64]) -> Result<[Vec<f64>; 4]> {
        let n = self.npde;
        let nn = self.nodes();
        let mut args = vec![Value::scalar(self.x[0]), col(&y[..n]), Value::scalar(self.x[nn - 1]), col(&y[(nn - 1) * n..]), Value::scalar(t)];
        args.extend(self.extra.iter().cloned());
        let out = self.it.call_function(&self.bcfun, args, 4)?;
        if out.len() < 4 {
            return Err(Error::msg("pdepe: bcfun must return [pl, ql, pr, qr]"));
        }
        let mut r: [Vec<f64>; 4] = Default::default();
        for (k, v) in out.into_iter().take(4).enumerate() {
            let m = v.to_matrix()?;
            r[k] = if m.numel() == 1 && n > 1 { vec![m.data[0]; n] } else { m.data.into_vec() };
            if r[k].len() != n {
                return Err(Error::msg(format!("pdepe: bcfun returned {} values for {} equations", r[k].len(), n)));
            }
        }
        Ok(r)
    }

    /// G(t, y) and, when asked, the mass diagonal.
    fn eval(&mut self, t: f64, y: &[f64], mass: Option<&mut Vec<f64>>) -> Result<Vec<f64>> {
        self.evals += 1;
        let n = self.npde;
        let nn = self.nodes();
        let m = self.m;
        let mut g = vec![0.0; nn * n];
        let mut md = vec![0.0; nn * n];
        for i in 0..nn - 1 {
            let [c, f, s] = self.cfs(i, t, y)?;
            let (xa, xb) = (self.x[i], self.x[i + 1]);
            let sp = self.split[i];
            let (wl, wr) = (wint(xa, sp, m), wint(sp, xb, m));
            let xmm = self.xi[i].powi(m);
            for k in 0..n {
                // node i (left end of the interval) gains the flux at xm, node i+1 loses it
                g[i * n + k] += xmm * f[k] + s[k] * wl;
                md[i * n + k] += c[k] * wl;
                g[(i + 1) * n + k] += -xmm * f[k] + s[k] * wr;
                md[(i + 1) * n + k] += c[k] * wr;
            }
        }
        let [pl, ql, pr, qr] = self.bc(t, y)?;
        let (xa, xb) = (self.x[0], self.x[nn - 1]);
        for k in 0..n {
            if !self.origin {
                if self.alg_left[k] {
                    g[k] = pl[k];
                    md[k] = 0.0;
                } else {
                    // flux into the domain at a: -xᵃ f(a) = xᵃ pl/ql
                    g[k] += xa.powi(m) * pl[k] / ql[k];
                }
            }
            let r = (nn - 1) * n + k;
            if self.alg_right[k] {
                g[r] = pr[k];
                md[r] = 0.0;
            } else {
                g[r] -= xb.powi(m) * pr[k] / qr[k];
            }
        }
        if let Some(alg) = &self.alg {
            for (r, &a) in alg.iter().enumerate() {
                if a {
                    md[r] = 0.0;
                } else if md[r] == 0.0 || !md[r].is_finite() {
                    return Err(Error::msg(format!("pdepe: c of equation {} became {} at x = {} (t = {t})", r % n + 1, md[r], self.x[r / n]))
                        .hint("an equation is parabolic (c ≠ 0) or elliptic (c = 0) throughout; c may not reach 0 where it started non-zero"));
                } else {
                    g[r] /= md[r];
                    md[r] = 1.0;
                }
            }
        }
        if let Some(out) = mass {
            *out = md;
        }
        Ok(g)
    }
}

impl Rhs for Mol<'_> {
    fn f(&mut self, t: f64, x: &[f64], dx: &mut [f64]) {
        if self.err.is_some() {
            dx.iter_mut().for_each(|v| *v = f64::NAN);
            return;
        }
        match self.eval(t, x, None) {
            Ok(g) => dx.copy_from_slice(&g),
            Err(e) => {
                self.err = Some(e);
                dx.iter_mut().for_each(|v| *v = f64::NAN);
            }
        }
    }
}

/// The band pattern (each node couples to itself and its neighbours) in CSC form.
fn band_pattern(nn: usize, n: usize) -> (Vec<usize>, Vec<usize>) {
    let mut colptr = vec![0];
    let mut rowind = Vec::new();
    for j in 0..nn {
        for _k in 0..n {
            let lo = j.saturating_sub(1);
            let hi = (j + 1).min(nn - 1);
            for node in lo..=hi {
                for kr in 0..n {
                    rowind.push(node * n + kr);
                }
            }
            colptr.push(rowind.len());
        }
    }
    (colptr, rowind)
}

/// Banded Jacobian ∂G/∂y by grouped central differences, as values on the band
/// pattern, and ∂G/∂t.
fn jacobian(sys: &mut Mol, t: f64, y: &[f64], colptr: &[usize], rowind: &[usize]) -> Result<(Vec<f64>, Vec<f64>)> {
    let n = sys.npde;
    let nn = sys.nodes();
    let dim = nn * n;
    let rel = f64::EPSILON.cbrt();
    let ymax = y.iter().fold(0.0f64, |a, &b| a.max(b.abs()));
    let mut vals = vec![0.0; rowind.len()];
    let mut yp = y.to_vec();
    let groups = 3.min(nn);
    for r in 0..groups {
        for k in 0..n {
            let mut deltas = vec![0.0; nn];
            for j in (r..nn).step_by(3) {
                let idx = j * n + k;
                let d = rel * y[idx].abs().max(1e-3 * ymax).max(1e-8);
                deltas[j] = d;
                yp[idx] = y[idx] + d;
            }
            let gp = sys.eval(t, &yp, None)?;
            for j in (r..nn).step_by(3) {
                let idx = j * n + k;
                yp[idx] = y[idx] - deltas[j];
            }
            let gm = sys.eval(t, &yp, None)?;
            for j in (r..nn).step_by(3) {
                let idx = j * n + k;
                yp[idx] = y[idx];
                let c = idx;
                for p in colptr[c]..colptr[c + 1] {
                    let row = rowind[p];
                    vals[p] = (gp[row] - gm[row]) / (2.0 * deltas[j]);
                }
            }
        }
    }
    let dt = rel * t.abs().max(1.0);
    let gp = sys.eval(t + dt, y, None)?;
    let gm = sys.eval(t - dt, y, None)?;
    let ft = (0..dim).map(|i| (gp[i] - gm[i]) / (2.0 * dt)).collect();
    Ok((vals, ft))
}

fn pdepe(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    if a.len() < 6 {
        return Err(Error::msg("pdepe needs m, pdefun, icfun, bcfun, xmesh and tspan").hint("sol = pdepe(m, @pdefun, @icfun, @bcfun, xmesh, tspan)"));
    }
    let m = a[0].as_scalar()?;
    if ![0.0, 1.0, 2.0].contains(&m) {
        return Err(Error::msg(format!("pdepe: m must be 0 (slab), 1 (cylinder) or 2 (sphere), got {}", numera_core::value::fmt_num(m))));
    }
    let m = m as i32;
    let pdefun = func_of(&a[1], "pdefun")?;
    let icfun = func_of(&a[2], "icfun")?;
    let bcfun = func_of(&a[3], "bcfun")?;
    let x = vec_arg(&a[4], "xmesh")?;
    let tspan = vec_arg(&a[5], "tspan")?;
    if x.len() < 3 {
        return Err(Error::msg("pdepe: xmesh needs at least 3 points"));
    }
    if x.windows(2).any(|w| w[1] <= w[0]) {
        return Err(Error::msg("pdepe: xmesh must be strictly increasing"));
    }
    if m > 0 && x[0] < 0.0 {
        return Err(Error::msg("pdepe: for m > 0 the mesh must lie in x ≥ 0"));
    }
    if tspan.len() < 3 {
        return Err(Error::msg("pdepe: tspan needs at least 3 times").hint("e.g. linspace(0, 1, 11)"));
    }
    if tspan.windows(2).any(|w| w[1] <= w[0]) {
        return Err(Error::msg("pdepe: tspan must be strictly increasing"));
    }
    let opts = read_opts(a.get(6))?;
    let extra: Vec<Value> = a.iter().skip(7).cloned().collect();
    let nn = x.len();

    // initial values
    let mut y0 = Vec::new();
    let mut npde = 0;
    for (j, &xj) in x.iter().enumerate() {
        let mut args = vec![Value::scalar(xj)];
        args.extend(extra.iter().cloned());
        let u = it.call_function(&icfun, args, 1)?.into_iter().next().ok_or_else(|| Error::msg("pdepe: icfun returned nothing"))?.to_matrix()?;
        if j == 0 {
            npde = u.numel();
            if npde == 0 {
                return Err(Error::msg("pdepe: icfun returned an empty value"));
            }
        } else if u.numel() != npde {
            return Err(Error::msg(format!("pdepe: icfun returned {} values at x = {xj}, {} at x = {}", u.numel(), npde, x[0])));
        }
        y0.extend(u.data);
    }
    let n = npde;
    let origin = m > 0 && x[0] == 0.0;
    let xi: Vec<f64> = x.windows(2).map(|w| xi_point(w[0], w[1], m)).collect();
    let split: Vec<f64> = x.windows(2).map(|w| split_point(w[0], w[1], m)).collect();
    let mut sys = Mol { it, m, pdefun, bcfun, extra, x: x.clone(), xi, split, npde: n, alg_left: vec![false; n], alg_right: vec![false; n], origin, err: None, evals: 0, alg: None };
    let t0 = tspan[0];
    let [_, ql, _, qr] = sys.bc(t0, &y0)?;
    sys.alg_left = ql.iter().map(|&q| q == 0.0).collect();
    sys.alg_right = qr.iter().map(|&q| q == 0.0).collect();

    let (colptr, rowind) = band_pattern(nn, n);
    let dim = nn * n;
    let symbolic_mat = SymbolicSparseColMat::new_checked(dim, dim, colptr.clone(), None, rowind.clone());
    let symbolic = SymbolicLu::try_new(symbolic_mat.as_ref()).map_err(|e| Error::msg(format!("pdepe: sparse LU setup failed: {e:?}")))?;
    let factor = |vals: Vec<f64>| -> Option<Lu<usize, f64>> {
        let mat = SparseColMat::new(symbolic_mat.clone(), vals);
        Lu::try_new_with_symbolic(symbolic.clone(), mat.as_ref()).ok()
    };
    let diag_pos: Vec<usize> = (0..dim).map(|c| (colptr[c]..colptr[c + 1]).find(|&p| rowind[p] == c).expect("diagonal in band")).collect();

    // consistent initial values for the algebraic equations (Newton on those unknowns)
    let mut mass = Vec::new();
    let mut y = y0;
    sys.eval(t0, &y, Some(&mut mass))?;
    let alg: Vec<bool> = mass.iter().map(|&v| v == 0.0).collect();
    // from here on y' = G/M on the differential rows: exact when c depends on u or t
    sys.alg = Some(alg.clone());
    let g0 = sys.eval(t0, &y, Some(&mut mass))?;
    if alg.iter().any(|&b| b) {
        let mut g = g0;
        for _ in 0..10 {
            let gn = (0..dim).filter(|&i| alg[i]).map(|i| g[i].abs()).fold(0.0, f64::max);
            let scale = y.iter().fold(0.0f64, |a, &b| a.max(b.abs())).max(1.0);
            if gn <= 1e-10 * scale {
                break;
            }
            let (jv, _) = jacobian(&mut sys, t0, &y, &colptr, &rowind)?;
            // differential rows become identity rows (their unknowns stay put)
            let vals: Vec<f64> = (0..dim).flat_map(|c| (colptr[c]..colptr[c + 1]).map(move |p| (c, p))).map(|(c, p)| {
                let r = rowind[p];
                if alg[r] { jv[p] } else if r == c { 1.0 } else { 0.0 }
            }).collect();
            let Some(lu) = factor(vals) else { break };
            let mut rhs = faer::Mat::<f64>::from_fn(dim, 1, |i, _| if alg[i] { -g[i] } else { 0.0 });
            use faer::linalg::solvers::Solve;
            lu.solve_in_place(rhs.as_mut());
            for i in 0..dim {
                if alg[i] {
                    y[i] += rhs[(i, 0)];
                }
            }
            g = sys.eval(t0, &y, None)?;
        }
    }

    // time stepping
    let tf = tspan[tspan.len() - 1];
    let span = tf - t0;
    let max_step = opts.max_step.unwrap_or(0.1 * span).abs().min(span);
    let mut h = opts.initial_step.unwrap_or(1e-4 * span).min(max_step).max(1e-12 * span);
    let mut t = t0;
    let mut out: Vec<Vec<f64>> = vec![y.clone()];
    let mut next = 1usize;
    let mut f0 = sys.eval(t, &y, Some(&mut mass))?;
    let gamma = ode::rodas4_gamma();
    let mut steps = 0usize;
    let mut stopped = false;
    // events: the values at the start of the step, and what was found
    let mut ev = opts.events.as_ref().map(|f| Events { f: f.clone(), m, xmesh: Value::Num(Matrix::row_vec(x.clone())), last: Vec::new(), te: Vec::new(), ye: Vec::new(), ie: Vec::new() });
    if let Some(e) = ev.as_mut() {
        e.last = e.call(sys.it, t, &y)?.0;
    }
    let mut terminal_at: Option<f64> = None;
    while next < tspan.len() {
        let hmin = 16.0 * f64::EPSILON * t.abs().max(span);
        let left = tf - t;
        if 1.1 * h >= left {
            h = left;
        }
        let (jv, ft) = jacobian(&mut sys, t, &y, &colptr, &rowind)?;
        // retry this step with smaller h until accepted
        loop {
            let mut wv: Vec<f64> = jv.iter().map(|v| -v).collect();
            for c in 0..dim {
                wv[diag_pos[c]] += mass[c] / (h * gamma);
            }
            let lu = factor(wv);
            let step = lu.as_ref().and_then(|lu| {
                let solve = |r: &[f64]| -> Option<Vec<f64>> {
                    use faer::linalg::solvers::Solve;
                    let mut b = faer::Mat::<f64>::from_fn(dim, 1, |i, _| r[i]);
                    lu.solve_in_place(b.as_mut());
                    Some((0..dim).map(|i| b[(i, 0)]).collect())
                };
                ode::rodas4_mass_step(&mut sys, t, &y, &f0, &mass, &solve, &ft, h, opts.rtol, opts.atol)
            });
            if let Some(e) = sys.err.take() {
                return Err(e);
            }
            steps += 1;
            if steps > 200_000 {
                return Err(Error::msg("pdepe: too many steps").hint("check the problem, or loosen RelTol/AbsTol"));
            }
            let err = step.as_ref().map_or(f64::INFINITY, |s| s.err);
            if err.is_nan() || err > 1.0 {
                let fac = if err.is_finite() { (0.9 * err.powf(-0.25)).clamp(0.1, 0.9) } else { 0.25 };
                h *= fac;
                if h < hmin {
                    sys.it.print(&format!(
                        "warning: pdepe: unable to meet integration tolerances without reducing the step size below the smallest value allowed ({hmin:.3e}) at time t = {t}\n"
                    ));
                    stopped = true;
                    break;
                }
                continue;
            }
            let step = step.expect("accepted step");
            let mut tnew = t + h;
            if let Some(e) = ev.as_mut() {
                let at = |s: f64| -> Vec<f64> {
                    let mut o = vec![0.0; dim];
                    match &step.dense {
                        Dense::Rodas { .. } => step.dense.eval(s, &mut o),
                        _ => o.iter_mut().enumerate().for_each(|(i, v)| *v = y[i] + s * (step.x1[i] - y[i])),
                    }
                    o
                };
                if let Some(te) = e.check(sys.it, t, h, &step.x1, &at)? {
                    terminal_at = Some(te);
                    tnew = te;
                }
            }
            // outputs inside this step
            while next < tspan.len() && tspan[next] <= tnew + 1e-12 * span.abs() && !(terminal_at.is_some() && tspan[next] > tnew) {
                let s = ((tspan[next] - t) / h).clamp(0.0, 1.0);
                let mut o = vec![0.0; dim];
                match &step.dense {
                    Dense::Rodas { .. } => step.dense.eval(s, &mut o),
                    _ => o.copy_from_slice(&step.x1),
                }
                if (tspan[next] - tnew).abs() <= 1e-12 * span.abs() {
                    o.copy_from_slice(&step.x1);
                }
                out.push(o);
                next += 1;
            }
            if terminal_at.is_some() {
                stopped = true;
                break;
            }
            t = tnew;
            y = step.x1;
            f0 = sys.eval(t, &y, Some(&mut mass))?;
            let fac = (0.9 * err.max(1e-10).powf(-0.25)).clamp(0.2, 5.0);
            h = (h * fac).min(max_step);
            break;
        }
        if stopped {
            break;
        }
    }

    let nt = out.len();
    let mut res = vec![layout(&out, nn, n)];
    if nargout >= 2 {
        res.push(Value::Num(Matrix::col_vec(tspan[..nt].to_vec())));
    }
    if nargout >= 3 {
        let e = ev.ok_or_else(|| Error::msg("pdepe: [sol, tsol, sole, te, ie] needs an Events function in the options").hint("options = odeset(\"Events\", @(m, t, xmesh, umesh) …)"))?;
        res.push(if e.ye.is_empty() { Value::Num(Matrix::zeros(0, 0)) } else { layout(&e.ye, nn, n) });
        res.push(Value::Num(Matrix::col_vec(e.te)));
        res.push(Value::Num(Matrix::col_vec(e.ie)));
    }
    Ok(res)
}

/// sol(i, j, k): time i, node j, component k (a matrix for one component).
fn layout(out: &[Vec<f64>], nn: usize, n: usize) -> Value {
    let nt = out.len();
    let mut data = vec![0.0; nt * nn * n];
    for (i, yi) in out.iter().enumerate() {
        for j in 0..nn {
            for k in 0..n {
                data[(k * nn + j) * nt + i] = yi[j * n + k];
            }
        }
    }
    Value::Num(Matrix::nd(&[nt, nn, n], data))
}

/// The Events function and what it found.
struct Events {
    f: Rc<Function>,
    m: i32,
    xmesh: Value,
    last: Vec<f64>,
    te: Vec<f64>,
    ye: Vec<Vec<f64>>,
    ie: Vec<f64>,
}

impl Events {
    /// [value, isterminal, direction] at (t, y).
    fn call(&self, it: &mut Interpreter, t: f64, y: &[f64]) -> Result<(Vec<f64>, Vec<bool>, Vec<f64>)> {
        let out = it.call_function(&self.f, vec![Value::scalar(self.m as f64), Value::scalar(t), self.xmesh.clone(), col(y)], 3)?;
        let mut o = out.into_iter();
        let v = o.next().ok_or_else(|| Error::msg("pdepe: the Events function returned nothing")).and_then(|v| v.to_matrix())?.data.into_vec();
        let k = v.len();
        let get = |x: Option<Value>, what: &str| -> Result<Vec<f64>> {
            let d = match x {
                Some(x) => x.to_matrix()?.data.into_vec(),
                None => vec![0.0; k],
            };
            match d.len() {
                l if l == k => Ok(d),
                1 => Ok(vec![d[0]; k]),
                l => Err(Error::msg(format!("pdepe: the Events function returned {l} values of {what} for {k} events"))),
            }
        };
        let term = get(o.next(), "isterminal")?.into_iter().map(|x| x != 0.0).collect();
        let dir = get(o.next(), "direction")?;
        Ok((v, term, dir))
    }

    /// Check the step [t, t + h]; record the events in it and return the time of a
    /// terminal one.
    fn check(&mut self, it: &mut Interpreter, t: f64, h: f64, y1: &[f64], at: &dyn Fn(f64) -> Vec<f64>) -> Result<Option<f64>> {
        let (v1, term, dir) = self.call(it, t + h, y1)?;
        let v0 = std::mem::replace(&mut self.last, v1.clone());
        let mut found: Vec<(f64, usize)> = Vec::new();
        for (i, (&a, &b)) in v0.iter().zip(&v1).enumerate() {
            let crosses = (a < 0.0 && b >= 0.0 && dir[i] >= 0.0) || (a > 0.0 && b <= 0.0 && dir[i] <= 0.0);
            if !crosses {
                continue;
            }
            // Illinois on s ∈ [0, 1]
            let (mut sa, mut sb, mut fa, mut fb) = (0.0f64, 1.0f64, a, b);
            let mut side = 0;
            for _ in 0..60 {
                if (sb - sa) * h.abs() <= 4.0 * f64::EPSILON * (t.abs() + h.abs()) {
                    break;
                }
                let sm = (sa * fb - sb * fa) / (fb - fa);
                let sm = if sm.is_finite() && sm > sa && sm < sb { sm } else { 0.5 * (sa + sb) };
                let fm = self.call(it, t + sm * h, &at(sm))?.0[i];
                if fm == 0.0 {
                    sb = sm;
                    break;
                }
                if (fm < 0.0) == (fa < 0.0) {
                    sa = sm;
                    fa = fm;
                    if side == -1 {
                        fb *= 0.5;
                    }
                    side = -1;
                } else {
                    sb = sm;
                    fb = fm;
                    if side == 1 {
                        fa *= 0.5;
                    }
                    side = 1;
                }
            }
            found.push((sb, i));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (s, i) in found {
            self.te.push(t + s * h);
            self.ye.push(at(s));
            self.ie.push((i + 1) as f64);
            if term[i] {
                return Ok(Some(t + s * h));
            }
        }
        Ok(None)
    }
}

fn pdeval(_: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    if a.len() < 4 {
        return Err(Error::msg("pdeval needs m, xmesh, ui and xout"));
    }
    let x = vec_arg(&a[1], "xmesh")?;
    let u = vec_arg(&a[2], "ui")?;
    if u.len() != x.len() {
        return Err(Error::msg(format!("pdeval: ui has {} values for {} mesh points", u.len(), x.len())).hint("pass one time and one component, e.g. sol(end, :, 1)"));
    }
    let xo = a[3].to_matrix()?;
    let mut uo = Vec::with_capacity(xo.numel());
    let mut du = Vec::with_capacity(xo.numel());
    for &p in &xo.data {
        if p < x[0] || p > x[x.len() - 1] {
            return Err(Error::msg(format!("pdeval: xout = {p} lies outside the mesh [{}, {}]", x[0], x[x.len() - 1])));
        }
        let i = match x.windows(2).position(|w| p <= w[1]) {
            Some(i) => i,
            None => x.len() - 2,
        };
        let s = (u[i + 1] - u[i]) / (x[i + 1] - x[i]);
        uo.push(u[i] + s * (p - x[i]));
        du.push(s);
    }
    Ok(vec![Value::Num(Matrix::new(xo.rows, xo.cols, uo)), Value::Num(Matrix::new(xo.rows, xo.cols, du))])
}
