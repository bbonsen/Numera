//! Nonlinear systems and least squares: `fsolve` (trust-region dogleg, or
//! Levenberg–Marquardt), `lsqnonlin` and `lsqcurvefit` (Levenberg–Marquardt with bounds kept
//! by projection) and `lsqnonneg` (Lawson–Hanson active set).

use super::{bounds, col, dot, fmt, func_arg, mtv, mv, norm2, norm_inf, opt_mat, read_opts, scalar, solve_or_pinv, st, text, Ctx};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "fsolve",
        "x = fsolve(F, x0) — solve the system F(x) = 0 (trust-region dogleg; Algorithm \"levenberg-marquardt\" also works).\n  [x, fval, exitflag, output, jacobian] = fsolve(F, x0, opts). With Jacobian \"on\" (or SpecifyObjectiveGradient true)\n  F returns [F, J]. exitflag 1 solved, 2 or 3 solved (small step / small change), 0 limit, -1 OutputFcn,\n  -2 converged to a point that is not a root, -3 trust region too small.",
        fsolve,
    );
    it.register(
        "lsqnonlin",
        "x = lsqnonlin(F, x0, lb, ub) — minimize sum(F(x).^2) with optional bounds (Levenberg–Marquardt).\n  [x, resnorm, residual, exitflag, output, lambda, jacobian] = lsqnonlin(F, x0, lb, ub, opts).\n  exitflag 1 first-order optimal, 2 small step, 3 small change in resnorm, 0 limit, -1 OutputFcn, -2 lb > ub.",
        lsqnonlin,
    );
    it.register(
        "lsqcurvefit",
        "x = lsqcurvefit(fun, x0, xdata, ydata, lb, ub, opts) — fit parameters x so fun(x, xdata) matches ydata in least squares.\n  [x, resnorm, residual, exitflag, output, lambda, jacobian] = lsqcurvefit(…); residual = fun(x, xdata) - ydata.\n  Same algorithm, exit flags and options as lsqnonlin.",
        lsqcurvefit,
    );
    it.register(
        "lsqnonneg",
        "x = lsqnonneg(C, d) — least squares C*x ≈ d subject to x >= 0 (Lawson–Hanson active set).\n  [x, resnorm, residual, exitflag, output, lambda] = lsqnonneg(C, d, opts): residual = d - C*x, lambda = C'*residual\n  (<= 0 where x is 0). Options TolX (10*eps*norm(C,1)*max(size(C))), MaxIter (3*columns), Display.",
        |it, a, _| lsqnonneg(it, &a),
    );
}

fn sumsq(v: &[f64]) -> f64 {
    dot(v, v)
}

fn clamp(x: &mut [f64], lb: &[f64], ub: &[f64]) {
    for i in 0..x.len() {
        x[i] = x[i].max(lb[i]).min(ub[i]);
    }
}

/// Gradient components that point out of the box at an active bound do not count.
fn projected(g: &[f64], x: &[f64], lb: &[f64], ub: &[f64]) -> Vec<f64> {
    (0..g.len()).map(|i| if (x[i] <= lb[i] && g[i] > 0.0) || (x[i] >= ub[i] && g[i] < 0.0) { 0.0 } else { g[i] }).collect()
}

/// Solve the damped least-squares step [J; √λ I] p = [−F; 0].
fn lm_step(j: &Matrix, f: &[f64], lambda: f64) -> Result<Vec<f64>> {
    let (m, n) = (j.rows, j.cols);
    let mut a = Matrix::zeros(m + n, n);
    for c in 0..n {
        for r in 0..m {
            a.set(r, c, j.get(r, c));
        }
        a.set(m + c, c, lambda.sqrt());
    }
    let mut rhs: Vec<f64> = f.iter().map(|v| -v).collect();
    rhs.extend(std::iter::repeat_n(0.0, n));
    solve_or_pinv(&a, &rhs)
}

struct LsqResult {
    x: Vec<f64>,
    f: Vec<f64>,
    j: Matrix,
    flag: i32,
    iters: usize,
    first_order: f64,
    msg: String,
}

/// Levenberg–Marquardt on sum(F.^2), steps projected onto the bounds.
fn levenberg_marquardt(c: &mut Ctx, x0: &[f64], lb: &[f64], ub: &[f64]) -> Result<LsqResult> {
    let mut x = x0.to_vec();
    clamp(&mut x, lb, ub);
    let (mut f, mut j) = c.vector_jac(&x, Some(lb), Some(ub))?;
    let mut lambda = 0.01;
    let opt0 = norm_inf(&projected(&mtv(&j, &f), &x, lb, ub)).max(1.0);
    let mut iters = 0;
    let flag;
    if c.iter_display() {
        c.print("                                        First-order                     Norm of\n Iteration  Func-count    Resnorm      optimality       Lambda           step");
        let line = format!("{:>6} {:>12} {:>14} {:>14} {:>12}", 0, c.fev, fmt(sumsq(&f)), fmt(2.0 * norm_inf(&mtv(&j, &f))), fmt(lambda));
        c.print(&line);
    }
    if c.output(&x, 0, sumsq(&f), "init")? {
        return Ok(finish(x, f, j, -1, 0, lb, ub));
    }
    loop {
        let g = projected(&mtv(&j, &f), &x, lb, ub);
        if norm_inf(&g) <= 1e-4 * c.opts.tol_opt * opt0 {
            flag = 1;
            break;
        }
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            break;
        }
        let r = sumsq(&f);
        let p = lm_step(&j, &f, lambda)?;
        let mut xn: Vec<f64> = x.iter().zip(&p).map(|(a, b)| a + b).collect();
        clamp(&mut xn, lb, ub);
        let step: Vec<f64> = xn.iter().zip(&x).map(|(a, b)| a - b).collect();
        let fnew = c.vector(&xn)?;
        let rn = sumsq(&fnew);
        if rn.is_finite() && rn < r {
            let (fx, jx) = if c.opts.grad_obj { c.vector_jac(&xn, Some(lb), Some(ub))? } else { (fnew.clone(), c.vector_jac(&xn, Some(lb), Some(ub))?.1) };
            x = xn;
            f = fx;
            j = jx;
            lambda = (lambda / 10.0).max(1e-15);
            iters += 1;
            if c.iter_display() {
                let line = format!("{:>6} {:>12} {:>14} {:>14} {:>12} {:>14}", iters, c.fev, fmt(rn), fmt(2.0 * norm_inf(&mtv(&j, &f))), fmt(lambda), fmt(norm2(&step)));
                c.print(&line);
            }
            if c.output(&x, iters, rn, "iter")? {
                flag = -1;
                break;
            }
            if norm_inf(&projected(&mtv(&j, &f), &x, lb, ub)) <= 1e-4 * c.opts.tol_opt * opt0 {
                flag = 1;
                break;
            }
            if norm2(&step) < c.opts.tol_x * (f64::EPSILON.sqrt() + norm2(&x)) {
                flag = 2;
                break;
            }
            if r - rn <= c.opts.tol_fun * r {
                flag = 3;
                break;
            }
            if rn == 0.0 {
                flag = 1;
                break;
            }
        } else {
            lambda *= 10.0;
            if lambda > 1e16 || norm2(&step) < f64::EPSILON * (1.0 + norm2(&x)) {
                flag = 2;
                break;
            }
        }
    }
    Ok(finish(x, f, j, flag, iters, lb, ub))
}

fn finish(x: Vec<f64>, f: Vec<f64>, j: Matrix, flag: i32, iters: usize, lb: &[f64], ub: &[f64]) -> LsqResult {
    let first_order = 2.0 * norm_inf(&projected(&mtv(&j, &f), &x, lb, ub));
    let msg = match flag {
        1 => "Local minimum found: the first-order optimality measure is less than the optimality tolerance".to_string(),
        2 => "Local minimum possible: the size of the current step is less than the step tolerance".to_string(),
        3 => "Local minimum possible: the change in the sum of squares is less than the function tolerance".to_string(),
        0 => "Solver stopped prematurely: the iteration or function evaluation limit was reached".to_string(),
        _ => "Solver stopped by the output function".to_string(),
    };
    LsqResult { x, f, j, flag, iters, first_order, msg }
}

/// The lsqnonlin / lsqcurvefit outputs.
fn lsq_outputs(c: &mut Ctx, r: LsqResult, lb: &[f64], ub: &[f64]) -> Vec<Value> {
    c.report(r.flag, &r.msg);
    let n = r.x.len();
    let g: Vec<f64> = mtv(&r.j, &r.f).iter().map(|v| 2.0 * v).collect();
    let tol = 1e-12;
    let lower: Vec<f64> = (0..n).map(|i| if r.x[i] - lb[i] <= tol * (1.0 + lb[i].abs()) { g[i].max(0.0) } else { 0.0 }).collect();
    let upper: Vec<f64> = (0..n).map(|i| if ub[i] - r.x[i] <= tol * (1.0 + ub[i].abs()) { (-g[i]).max(0.0) } else { 0.0 }).collect();
    let out = st(vec![
        ("firstorderopt", scalar(r.first_order)),
        ("iterations", scalar(r.iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("stepsize", scalar(0.0)),
        ("algorithm", text("levenberg-marquardt")),
        ("message", text(&r.msg)),
    ]);
    let resid = Value::Num(Matrix::new(c.out_shape.0, c.out_shape.1, r.f.clone()));
    let lambda = st(vec![("lower", col(lower)), ("upper", col(upper))]);
    vec![c.xval(&r.x), scalar(sumsq(&r.f)), resid, scalar(r.flag as f64), out, lambda, Value::Num(r.j)]
}

fn check_bounds(lb: &[f64], ub: &[f64]) -> Option<String> {
    (0..lb.len()).find(|&i| lb[i] > ub[i]).map(|i| format!("Exiting: the bounds are inconsistent: lb({}) = {} > ub({}) = {}", i + 1, fmt(lb[i]), i + 1, fmt(ub[i])))
}

fn inconsistent(c: &mut Ctx, msg: &str, nout: usize) -> Vec<Value> {
    c.report(-2, msg);
    let e = crate::containers::empty();
    let mut v = vec![e.clone(), e.clone(), e.clone(), scalar(-2.0), st(vec![("message", text(msg))])];
    while v.len() < nout {
        v.push(e.clone());
    }
    v
}

fn lsqnonlin(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the residual function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let n = x0.numel();
    let lb = bounds(&a, 2, n, f64::NEG_INFINITY, "lb")?;
    let ub = bounds(&a, 3, n, f64::INFINITY, "ub")?;
    let opts = read_opts(a.get(4), "lsqnonlin", n)?;
    let mut c = Ctx::new(it, f, (x0.rows, x0.cols), opts, "lsqnonlin");
    if let Some(m) = check_bounds(&lb, &ub) {
        return Ok(inconsistent(&mut c, &m, 7));
    }
    let r = levenberg_marquardt(&mut c, &x0.data, &lb, &ub)?;
    c.output(&r.x, r.iters, sumsq(&r.f), "done")?;
    Ok(lsq_outputs(&mut c, r, &lb, &ub))
}

fn lsqcurvefit(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the model function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let xdata = a.get(2).ok_or_else(|| Error::msg("missing xdata"))?.clone();
    let ydata = a.get(3).ok_or_else(|| Error::msg("missing ydata"))?.to_matrix()?;
    let n = x0.numel();
    let lb = bounds(&a, 4, n, f64::NEG_INFINITY, "lb")?;
    let ub = bounds(&a, 5, n, f64::INFINITY, "ub")?;
    let opts = read_opts(a.get(6), "lsqcurvefit", n)?;
    // residual(x) = fun(x, xdata) - ydata
    let mut c = Ctx::new(it, f, (x0.rows, x0.cols), opts, "lsqcurvefit");
    c.extra = vec![xdata];
    if let Some(m) = check_bounds(&lb, &ub) {
        return Ok(inconsistent(&mut c, &m, 7));
    }
    c.shift = Some(ydata.data.clone());
    let r = levenberg_marquardt(&mut c, &x0.data, &lb, &ub)?;
    c.output(&r.x, r.iters, sumsq(&r.f), "done")?;
    Ok(lsq_outputs(&mut c, r, &lb, &ub))
}

fn fsolve(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the function")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let n = x0.numel();
    let opts = read_opts(a.get(2), "fsolve", n)?;
    let mut c = Ctx::new(it, f, (x0.rows, x0.cols), opts, "fsolve");
    let lm = c.opts.algorithm.eq_ignore_ascii_case("levenberg-marquardt");
    let (inf_lo, inf_hi) = (vec![f64::NEG_INFINITY; n], vec![f64::INFINITY; n]);
    let (x, fx, j, mut flag, iters, mut msg, algo) = if lm {
        let r = levenberg_marquardt(&mut c, &x0.data, &inf_lo, &inf_hi)?;
        (r.x, r.f, r.j, r.flag, r.iters, r.msg, "levenberg-marquardt")
    } else {
        let r = dogleg(&mut c, &x0.data)?;
        (r.x, r.f, r.j, r.flag, r.iters, r.msg, "trust-region-dogleg")
    };
    // a stop that is not at a root is not a solution
    let small = sumsq(&fx) <= c.opts.tol_fun.sqrt();
    if flag > 0 && !small {
        flag = -2;
        msg = "No solution found: the solver stopped at a point where the sum of squares is not near zero (a local minimum of sum(F.^2)?)".into();
    } else if flag > 0 {
        msg = match flag {
            1 => "Equation solved: the sum of squares is near zero and the first-order optimality measure is small".into(),
            2 => "Equation solved: the last step was smaller than the step tolerance and the sum of squares is near zero".into(),
            _ => "Equation solved: the change in the sum of squares was below the function tolerance and the sum is near zero".into(),
        };
    }
    c.output(&x, iters, sumsq(&fx), "done")?;
    c.report(flag, &msg);
    let first = norm_inf(&mtv(&j, &fx)) * 2.0;
    let out = st(vec![
        ("iterations", scalar(iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("algorithm", text(algo)),
        ("firstorderopt", scalar(first)),
        ("message", text(&msg)),
    ]);
    let fval = Value::Num(Matrix::new(c.out_shape.0, c.out_shape.1, fx));
    Ok(vec![c.xval(&x), fval, scalar(flag as f64), out, Value::Num(j)])
}

/// Powell's dogleg trust-region method for F(x) = 0.
fn dogleg(c: &mut Ctx, x0: &[f64]) -> Result<LsqResult> {
    let n = x0.len();
    let (lo, hi) = (vec![f64::NEG_INFINITY; n], vec![f64::INFINITY; n]);
    let mut x = x0.to_vec();
    let (mut f, mut j) = c.vector_jac(&x, None, None)?;
    if f.iter().any(|v| !v.is_finite()) {
        return Err(Error::msg("F(x0) must be finite and real"));
    }
    let mut delta = norm2(&x).max(1.0);
    let opt0 = norm_inf(&mtv(&j, &f)).max(1.0);
    let mut iters = 0;
    let flag;
    if c.iter_display() {
        c.print("                                         Norm of      First-order   Trust-region\n Iteration  Func-count     f(x)          step         optimality    radius");
        let line = format!("{:>6} {:>12} {:>14} {:>14} {:>14} {:>12}", 0, c.fev, fmt(sumsq(&f)), "", fmt(norm_inf(&mtv(&j, &f))), fmt(delta));
        c.print(&line);
    }
    if c.output(&x, 0, sumsq(&f), "init")? {
        return Ok(finish(x, f, j, -1, 0, &lo, &hi));
    }
    loop {
        let g = mtv(&j, &f);
        let r = sumsq(&f);
        if r == 0.0 || norm_inf(&g) <= 1e-4 * c.opts.tol_opt * opt0 {
            flag = 1;
            break;
        }
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            break;
        }
        // Gauss–Newton step
        let neg_f: Vec<f64> = f.iter().map(|v| -v).collect();
        let pgn = match j.solve(&Matrix::col_vec(neg_f.clone())) {
            Ok(p) if p.data.iter().all(|v| v.is_finite()) => p.data,
            _ => lm_step(&j, &f, 1e-8 * norm_inf(&g).max(1e-300))?,
        };
        let p = if norm2(&pgn) <= delta {
            pgn
        } else {
            let jg = mv(&j, &g);
            let t = dot(&g, &g) / dot(&jg, &jg).max(1e-300);
            let pc: Vec<f64> = g.iter().map(|v| -t * v).collect();
            if norm2(&pc) >= delta {
                let s = delta / norm2(&g);
                g.iter().map(|v| -s * v).collect()
            } else {
                // from the Cauchy point towards the Gauss–Newton point, to the boundary
                let d: Vec<f64> = pgn.iter().zip(&pc).map(|(a, b)| a - b).collect();
                let (aa, bb, cc) = (dot(&d, &d), 2.0 * dot(&pc, &d), dot(&pc, &pc) - delta * delta);
                let tau = (-bb + (bb * bb - 4.0 * aa * cc).max(0.0).sqrt()) / (2.0 * aa);
                pc.iter().zip(&d).map(|(a, b)| a + tau * b).collect()
            }
        };
        let xn: Vec<f64> = x.iter().zip(&p).map(|(a, b)| a + b).collect();
        let fnew = c.vector(&xn)?;
        let rn = sumsq(&fnew);
        let jp = mv(&j, &p);
        let pred = r - f.iter().zip(&jp).map(|(a, b)| (a + b) * (a + b)).sum::<f64>();
        let ratio = if pred > 0.0 && rn.is_finite() { (r - rn) / pred } else { -1.0 };
        let pn = norm2(&p);
        if ratio < 0.25 {
            delta = 0.25 * pn;
        } else if ratio > 0.75 && pn >= 0.99 * delta {
            delta = (2.0 * delta).max(2.0 * pn);
        }
        if ratio > 1e-4 {
            let (fx, jx) = if c.opts.grad_obj { c.vector_jac(&xn, None, None)? } else { (fnew.clone(), c.vector_jac(&xn, None, None)?.1) };
            x = xn;
            f = fx;
            j = jx;
            iters += 1;
            if c.iter_display() {
                let line = format!("{:>6} {:>12} {:>14} {:>14} {:>14} {:>12}", iters, c.fev, fmt(rn), fmt(pn), fmt(norm_inf(&mtv(&j, &f))), fmt(delta));
                c.print(&line);
            }
            if c.output(&x, iters, rn, "iter")? {
                flag = -1;
                break;
            }
            if rn == 0.0 || norm_inf(&mtv(&j, &f)) <= 1e-4 * c.opts.tol_opt * opt0 {
                flag = 1;
                break;
            }
            if pn < c.opts.tol_x * (f64::EPSILON.sqrt() + norm2(&x)) {
                flag = 2;
                break;
            }
            if r - rn <= c.opts.tol_fun * r && rn <= c.opts.tol_fun.sqrt() {
                flag = 3;
                break;
            }
        } else if delta < c.opts.tol_x * (f64::EPSILON.sqrt() + norm2(&x)) {
            flag = -3;
            break;
        }
    }
    let mut r = finish(x, f, j, flag, iters, &lo, &hi);
    if flag == -3 {
        r.msg = "No solution found: the trust-region radius became too small".into();
    }
    Ok(r)
}

fn lsqnonneg(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let cm = a.first().ok_or_else(|| Error::msg("missing the matrix C"))?.to_matrix()?;
    let d = a.get(1).ok_or_else(|| Error::msg("missing the vector d"))?.to_matrix()?;
    if d.numel() != cm.rows {
        return Err(Error::msg(format!("d has {} values but C has {} rows", d.numel(), cm.rows)));
    }
    let n = cm.cols;
    let opts = read_opts(a.get(2), "lsqnonneg", n)?;
    let norm1 = (0..n).map(|j| (0..cm.rows).map(|i| cm.get(i, j).abs()).sum::<f64>()).fold(0.0, f64::max);
    let tol = if opt_mat(a, 2)?.is_some() && opts.tol_x > 0.0 { opts.tol_x } else { 10.0 * f64::EPSILON * norm1 * cm.rows.max(n) as f64 };
    let d = d.data;
    let mut x = vec![0.0; n];
    let mut passive = vec![false; n];
    let resid = |x: &[f64]| -> Vec<f64> { mv(&cm, x).iter().zip(&d).map(|(cx, di)| di - cx).collect() };
    let mut w = mtv(&cm, &resid(&x));
    let mut iters = 0usize;
    let mut flag = 1;
    // least squares on the passive columns
    let sub_solve = |passive: &[bool]| -> Result<Vec<f64>> {
        let idx: Vec<usize> = (0..n).filter(|&j| passive[j]).collect();
        let mut sub = Matrix::zeros(cm.rows, idx.len());
        for (k, &j) in idx.iter().enumerate() {
            for i in 0..cm.rows {
                sub.set(i, k, cm.get(i, j));
            }
        }
        let zs = if sub.rows >= sub.cols { solve_or_pinv(&sub, &d)? } else { mv(&sub.pinv()?, &d) };
        let mut z = vec![0.0; n];
        for (k, &j) in idx.iter().enumerate() {
            z[j] = zs[k];
        }
        Ok(z)
    };
    'outer: while (0..n).any(|j| !passive[j] && w[j] > tol) {
        let t = (0..n).filter(|&j| !passive[j]).max_by(|&i, &j| w[i].total_cmp(&w[j])).unwrap_or(0);
        passive[t] = true;
        let mut z = sub_solve(&passive)?;
        while (0..n).any(|j| passive[j] && z[j] <= tol) {
            iters += 1;
            if iters > opts.max_iter {
                flag = 0;
                x = z;
                break 'outer;
            }
            let alpha = (0..n).filter(|&j| passive[j] && z[j] <= tol).map(|j| x[j] / (x[j] - z[j])).fold(f64::INFINITY, f64::min);
            for j in 0..n {
                x[j] += alpha * (z[j] - x[j]);
            }
            for j in 0..n {
                if passive[j] && x[j].abs() < tol {
                    passive[j] = false;
                    x[j] = 0.0;
                }
            }
            z = sub_solve(&passive)?;
        }
        x = z;
        w = mtv(&cm, &resid(&x));
    }
    let r = resid(&x);
    let lambda = mtv(&cm, &r);
    let msg = if flag == 1 { "Optimization terminated" } else { "Exiting: iteration count exceeded; increase MaxIter" };
    if matches!(opts.display, super::Display::Final | super::Display::Iter) || (flag <= 0 && opts.display == super::Display::Notify) {
        it.print(&format!("lsqnonneg: {msg}\n"));
    }
    let out = st(vec![("iterations", scalar(iters as f64)), ("algorithm", text("active-set")), ("message", text(msg))]);
    Ok(vec![col(x), scalar(sumsq(&r)), col(r), scalar(flag as f64), out, col(lambda)])
}
