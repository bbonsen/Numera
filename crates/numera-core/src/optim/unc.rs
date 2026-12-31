//! Unconstrained minimization: `fminsearch` (the Nelder–Mead simplex of Lagarias et al.,
//! as MATLAB runs it) and `fminunc` (BFGS quasi-Newton with a strong-Wolfe line search).

use super::{col, dot, fmt, func_arg, norm2, norm_inf, read_opts, scalar, st, text, Ctx};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "fminsearch",
        "x = fminsearch(f, x0) — a local minimum of f near x0, without derivatives (Nelder–Mead simplex).\n  [x, fval, exitflag, output] = fminsearch(f, x0, opts): exitflag 1 converged, 0 limit reached, -1 stopped by OutputFcn.\n  Options TolX and TolFun (1e-4), MaxIter and MaxFunEvals (200*numberOfVariables), Display, OutputFcn.",
        fminsearch,
    );
    it.register(
        "fminunc",
        "x = fminunc(f, x0) — a local minimum of a smooth f (BFGS quasi-Newton with a Wolfe line search).\n  [x, fval, exitflag, output, grad, hessian] = fminunc(f, x0, opts). With GradObj \"on\" (or SpecifyObjectiveGradient true)\n  f returns [f, g]; otherwise the gradient comes from finite differences. exitflag 1 small gradient, 2 small step,\n  0 limit reached, -1 stopped by OutputFcn, -3 objective below -1e20.",
        fminunc,
    );
}

/// The spacing of doubles at x (MATLAB's eps(x)).
fn eps_at(x: f64) -> f64 {
    let x = x.abs();
    if x < f64::MIN_POSITIVE {
        return f64::from_bits(1);
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    2f64.powi(x.log2().floor() as i32 - 52)
}

fn fminsearch(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let n = x0.numel();
    if n == 0 {
        return Err(Error::msg("x0 must not be empty"));
    }
    let opts = read_opts(a.get(2), "fminsearch", n)?;
    let mut c = Ctx::new(it, f, (x0.rows, x0.cols), opts, "fminsearch");
    let (tolx, tolf, maxfun, maxiter) = (c.opts.tol_x, c.opts.tol_fun, c.opts.max_fev, c.opts.max_iter);
    let (rho, chi, psi, sigma) = (1.0, 2.0, 0.5, 0.5);
    let mut v: Vec<Vec<f64>> = vec![x0.data.to_vec()];
    let mut fv = vec![c.scalar(&x0.data)?];
    for j in 0..n {
        let mut y = x0.data.clone();
        y[j] = if y[j] != 0.0 { 1.05 * y[j] } else { 0.00025 };
        fv.push(c.scalar(&y)?);
        v.push(y.to_vec());
    }
    let sort = |v: &mut Vec<Vec<f64>>, fv: &mut Vec<f64>| {
        let mut idx: Vec<usize> = (0..fv.len()).collect();
        idx.sort_by(|&i, &j| fv[i].partial_cmp(&fv[j]).unwrap_or_else(|| fv[i].is_nan().cmp(&fv[j].is_nan())));
        *v = idx.iter().map(|&i| v[i].clone()).collect();
        *fv = idx.iter().map(|&i| fv[i]).collect();
    };
    sort(&mut v, &mut fv);
    let mut iters = 1usize;
    let mut flag = 1;
    if c.iter_display() {
        c.print(" Iteration   Func-count     min f(x)         Procedure");
        let line = format!("{:>6} {:>12} {:>16}   initial simplex", iters, c.fev, fmt(fv[0]));
        c.print(&line);
    }
    if c.output(&v[0], iters, fv[0], "init")? {
        flag = -1;
    }
    while flag == 1 {
        if c.fev >= maxfun || iters >= maxiter {
            flag = 0;
            break;
        }
        let fspread = fv[1..].iter().fold(0.0f64, |m, &f| m.max((fv[0] - f).abs()));
        let xspread = v[1..].iter().fold(0.0f64, |m, y| y.iter().zip(&v[0]).fold(m, |m, (a, b)| m.max((a - b).abs())));
        let vmax = v[0].iter().fold(f64::NEG_INFINITY, |m, &x| m.max(x));
        if fspread <= tolf.max(10.0 * eps_at(fv[0])) && xspread <= tolx.max(10.0 * eps_at(vmax)) {
            break;
        }
        let xbar: Vec<f64> = (0..n).map(|i| v[..n].iter().map(|y| y[i]).sum::<f64>() / n as f64).collect();
        let worst = v[n].clone();
        let comb = |a: f64, b: f64| -> Vec<f64> { (0..n).map(|i| a * xbar[i] + b * worst[i]).collect() };
        let xr = comb(1.0 + rho, -rho);
        let fxr = c.scalar(&xr)?;
        let mut how;
        let mut shrink = false;
        if fxr < fv[0] {
            let xe = comb(1.0 + rho * chi, -rho * chi);
            let fxe = c.scalar(&xe)?;
            if fxe < fxr {
                v[n] = xe;
                fv[n] = fxe;
                how = "expand";
            } else {
                v[n] = xr;
                fv[n] = fxr;
                how = "reflect";
            }
        } else if fxr < fv[n - 1] {
            v[n] = xr;
            fv[n] = fxr;
            how = "reflect";
        } else if fxr < fv[n] {
            let xc = comb(1.0 + psi * rho, -psi * rho);
            let fxc = c.scalar(&xc)?;
            how = "contract outside";
            if fxc <= fxr {
                v[n] = xc;
                fv[n] = fxc;
            } else {
                shrink = true;
            }
        } else {
            let xcc = comb(1.0 - psi, psi);
            let fxcc = c.scalar(&xcc)?;
            how = "contract inside";
            if fxcc < fv[n] {
                v[n] = xcc;
                fv[n] = fxcc;
            } else {
                shrink = true;
            }
        }
        if shrink {
            how = "shrink";
            for j in 1..=n {
                let y: Vec<f64> = (0..n).map(|i| v[0][i] + sigma * (v[j][i] - v[0][i])).collect();
                fv[j] = c.scalar(&y)?;
                v[j] = y;
            }
        }
        sort(&mut v, &mut fv);
        iters += 1;
        if c.iter_display() {
            let line = format!("{:>6} {:>12} {:>16}   {how}", iters, c.fev, fmt(fv[0]));
            c.print(&line);
        }
        if c.output(&v[0], iters, fv[0], "iter")? {
            flag = -1;
        }
    }
    let msg = match flag {
        1 => format!(
            "Optimization terminated: the current x satisfies the termination criteria using TolX of {} and F(X) satisfies the convergence criteria using TolFun of {}",
            fmt(tolx),
            fmt(tolf)
        ),
        0 if c.fev >= maxfun => format!("Exiting: Maximum number of function evaluations has been exceeded - increase MaxFunEvals option. Current function value: {}", fmt(fv[0])),
        0 => format!("Exiting: Maximum number of iterations has been exceeded - increase MaxIter option. Current function value: {}", fmt(fv[0])),
        _ => "Optimization terminated prematurely by user (OutputFcn)".to_string(),
    };
    c.output(&v[0], iters, fv[0], "done")?;
    c.report(flag, &msg);
    let out = st(vec![
        ("iterations", scalar(iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("algorithm", text("Nelder-Mead simplex direct search")),
        ("message", text(&msg)),
    ]);
    let x = c.xval(&v[0]);
    Ok(vec![x, scalar(fv[0]), scalar(flag as f64), out])
}

/// The result of a line search.
pub(crate) struct Step {
    pub alpha: f64,
    pub f: f64,
    pub g: Vec<f64>,
}

/// Line search for the strong Wolfe conditions (Nocedal & Wright, algorithms 3.5 and 3.6).
/// None when no point with sufficient decrease was found.
pub(crate) fn wolfe(c: &mut Ctx, x: &[f64], f0: f64, g0: &[f64], p: &[f64], a1: f64) -> Result<Option<Step>> {
    let (c1, c2) = (1e-4, 0.9);
    let d0 = dot(g0, p);
    let mut eval = |c: &mut Ctx, a: f64| -> Result<Step> {
        let xa: Vec<f64> = x.iter().zip(p).map(|(xi, pi)| xi + a * pi).collect();
        let (f, g) = c.scalar_grad(&xa, None, None)?;
        Ok(Step { alpha: a, f, g })
    };
    let armijo = |s: &Step| s.f <= f0 + c1 * s.alpha * d0;
    let mut prev = Step { alpha: 0.0, f: f0, g: g0.to_vec() };
    let mut a = a1;
    let zoom = |c: &mut Ctx, eval: &mut dyn FnMut(&mut Ctx, f64) -> Result<Step>, mut lo: Step, mut hi: Step| -> Result<Option<Step>> {
        for _ in 0..40 {
            let (dlo, dhi) = (dot(&lo.g, p), dot(&hi.g, p));
            // cubic interpolation, kept inside the middle 80 % of the interval
            let (a0, a1) = (lo.alpha, hi.alpha);
            let d1 = dlo + dhi - 3.0 * (lo.f - hi.f) / (a0 - a1);
            let disc = d1 * d1 - dlo * dhi;
            let mut at = if disc >= 0.0 && hi.f.is_finite() {
                let d2 = (a1 - a0).signum() * disc.sqrt();
                a1 - (a1 - a0) * (dhi + d2 - d1) / (dhi - dlo + 2.0 * d2)
            } else {
                0.5 * (a0 + a1)
            };
            let (l, h) = (a0.min(a1), a0.max(a1));
            if !at.is_finite() || at < l + 0.1 * (h - l) || at > h - 0.1 * (h - l) {
                at = 0.5 * (a0 + a1);
            }
            let s = eval(c, at)?;
            if !armijo(&s) || s.f >= lo.f || !s.f.is_finite() {
                hi = s;
            } else {
                let ds = dot(&s.g, p);
                if ds.abs() <= -c2 * d0 {
                    return Ok(Some(s));
                }
                if ds * (hi.alpha - lo.alpha) >= 0.0 {
                    hi = std::mem::replace(&mut lo, s);
                } else {
                    lo = s;
                }
            }
            if (hi.alpha - lo.alpha).abs() < 1e-14 * lo.alpha.abs().max(1e-14) {
                break;
            }
        }
        Ok(if lo.alpha > 0.0 && lo.f < f0 { Some(lo) } else { None })
    };
    for i in 0..40 {
        let s = eval(c, a)?;
        if !s.f.is_finite() {
            // stepped into a region where f is undefined: come back
            a = 0.5 * (prev.alpha + a);
            if a < 1e-16 {
                return Ok(None);
            }
            continue;
        }
        if !armijo(&s) || (i > 0 && s.f >= prev.f) {
            return zoom(c, &mut eval, prev, s);
        }
        let ds = dot(&s.g, p);
        if ds.abs() <= -c2 * d0 {
            return Ok(Some(s));
        }
        if ds >= 0.0 {
            return zoom(c, &mut eval, s, prev);
        }
        a *= 2.0;
        prev = s;
    }
    Ok(if prev.alpha > 0.0 { Some(prev) } else { None })
}

fn fminunc(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let n = x0.numel();
    if n == 0 {
        return Err(Error::msg("x0 must not be empty"));
    }
    let opts = read_opts(a.get(2), "fminunc", n)?;
    let mut c = Ctx::new(it, f, (x0.rows, x0.cols), opts, "fminunc");
    let mut x = x0.data.clone();
    let (mut fx, mut g) = c.scalar_grad(&x, None, None)?;
    if !fx.is_finite() {
        return Err(Error::msg("the objective at x0 must be finite and real"));
    }
    let gscale = norm_inf(&g).max(1.0);
    // inverse Hessian approximation
    let mut h = Matrix::eye(n, n);
    let mut fresh = true;
    let mut iters = 0usize;
    let mut last_step = 0.0;
    let mut last_alpha = 0.0;
    let flag;
    if c.iter_display() {
        c.print("                                                        First-order\n Iteration  Func-count       f(x)        Step-size       optimality");
        let line = format!("{:>6} {:>12} {:>16} {:>14} {:>14}", 0, c.fev, fmt(fx), "", fmt(norm_inf(&g)));
        c.print(&line);
    }
    let stop0 = c.output(&x, 0, fx, "init")?;
    loop {
        if stop0 {
            flag = -1;
            break;
        }
        if norm_inf(&g) <= c.opts.tol_opt * gscale {
            flag = 1;
            break;
        }
        if fx < -1e20 {
            flag = -3;
            break;
        }
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            break;
        }
        let mut p: Vec<f64> = super::mv(&h, &g).into_iter().map(|v| -v).collect();
        if dot(&p, &g) >= 0.0 {
            h = Matrix::eye(n, n);
            fresh = true;
            p = g.iter().map(|v| -v).collect();
        }
        let a1 = if iters == 0 { (1.0 / norm_inf(&g)).min(1.0) } else { 1.0 };
        let step = match wolfe(&mut c, &x, fx, &g, &p, a1)? {
            Some(s) => s,
            None if !fresh => {
                // the quasi-Newton model went stale: restart from steepest descent
                h = Matrix::eye(n, n);
                fresh = true;
                continue;
            }
            None => {
                flag = 2;
                break;
            }
        };
        let s: Vec<f64> = p.iter().map(|v| step.alpha * v).collect();
        let y: Vec<f64> = step.g.iter().zip(&g).map(|(a, b)| a - b).collect();
        for (xi, si) in x.iter_mut().zip(&s) {
            *xi += si;
        }
        let df = fx - step.f;
        fx = step.f;
        g = step.g;
        iters += 1;
        last_step = norm2(&s);
        last_alpha = step.alpha;
        let sy = dot(&s, &y);
        if sy > 1e-12 * norm2(&s) * norm2(&y) {
            if fresh {
                let scale = sy / dot(&y, &y);
                h = Matrix::eye(n, n).map(|v| v * scale);
            }
            bfgs_inverse(&mut h, &s, &y, sy);
            fresh = false;
        }
        if c.iter_display() {
            let line = format!("{:>6} {:>12} {:>16} {:>14} {:>14}", iters, c.fev, fmt(fx), fmt(step.alpha), fmt(norm_inf(&g)));
            c.print(&line);
        }
        if c.output(&x, iters, fx, "iter")? {
            flag = -1;
            break;
        }
        if norm_inf(&g) <= c.opts.tol_opt * gscale {
            flag = 1;
            break;
        }
        if last_step < c.opts.tol_x * (1.0 + norm2(&x)) || df.abs() == 0.0 {
            flag = 2;
            break;
        }
    }
    let msg = match flag {
        1 => "Local minimum found: the size of the gradient is less than the optimality tolerance".to_string(),
        2 => "Local minimum possible: the size of the current step is less than the step tolerance".to_string(),
        0 if c.fev >= c.opts.max_fev => format!("Solver stopped prematurely: the number of function evaluations exceeded MaxFunctionEvaluations ({})", c.opts.max_fev),
        0 => format!("Solver stopped prematurely: the number of iterations exceeded MaxIterations ({})", c.opts.max_iter),
        -3 => "Problem appears unbounded: the objective fell below -1e20".to_string(),
        _ => "Solver stopped by the output function".to_string(),
    };
    c.output(&x, iters, fx, "done")?;
    c.report(flag, &msg);
    let out = st(vec![
        ("iterations", scalar(iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("stepsize", scalar(last_step)),
        ("lssteplength", scalar(last_alpha)),
        ("firstorderopt", scalar(norm_inf(&g))),
        ("algorithm", text("quasi-newton")),
        ("message", text(&msg)),
    ]);
    let hess = h.inv().unwrap_or_else(|_| Matrix::filled(n, n, f64::NAN));
    let xv = c.xval(&x);
    Ok(vec![xv, scalar(fx), scalar(flag as f64), out, col(g), Value::Num(hess)])
}

/// BFGS update of an inverse Hessian: H ← (I − ρ s yᵀ) H (I − ρ y sᵀ) + ρ s sᵀ.
pub(crate) fn bfgs_inverse(h: &mut Matrix, s: &[f64], y: &[f64], sy: f64) {
    let n = s.len();
    let rho = 1.0 / sy;
    let hy = super::mv(h, y);
    let yhy = dot(y, &hy);
    for j in 0..n {
        for i in 0..n {
            let v = h.get(i, j) - rho * (hy[i] * s[j] + s[i] * hy[j]) + (rho * rho * yhy + rho) * s[i] * s[j];
            h.set(i, j, v);
        }
    }
}
