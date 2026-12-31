//! `fmincon`: sequential quadratic programming. Each iteration solves a QP built from a
//! damped-BFGS model of the Lagrangian's Hessian and the linearized constraints (with
//! [`active_set`](super::lp::active_set)), then backtracks on an ℓ1 merit function.
//! Bounds hold at every iterate, as with MATLAB's "sqp" algorithm.

use super::lp::{active_set, Problem};
use super::{col, dot, fd_jacobian, fmt, func_arg, mtv, mv, norm2, norm_inf, read_opts, scalar, st, text, to_matrix, Attain, Ctx, Opts};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use std::rc::Rc;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "fmincon",
        "x = fmincon(f, x0, A, b, Aeq, beq, lb, ub, nonlcon, opts) — minimize f(x) subject to A*x <= b, Aeq*x = beq,\n  lb <= x <= ub and c(x) <= 0, ceq(x) = 0 where [c, ceq] = nonlcon(x). Use [] for absent constraints.\n  [x, fval, exitflag, output, lambda, grad, hessian] = fmincon(…): exitflag 1 first-order optimal, 2 small step,\n  0 limit, -1 OutputFcn, -2 no feasible point. SQP with BFGS; SpecifyObjectiveGradient / SpecifyConstraintGradient\n  let f return [f, g] and nonlcon return [c, ceq, GC, GCeq] (gradients as columns).",
        fmincon,
    );
}

/// The nonlinear constraints and their Jacobians (one row per constraint).
struct Nonlin {
    ci: Vec<f64>,
    ce: Vec<f64>,
    ji: Matrix,
    je: Matrix,
}

fn flat(v: Option<&Value>, what: &str) -> Result<Vec<f64>> {
    match v {
        None => Ok(vec![]),
        Some(v) => Ok(to_matrix(v, what)?.data.to_vec()),
    }
}

fn call_nonlcon(c: &mut Ctx, g: &Rc<Function>, x: &[f64], nargout: usize) -> Result<Vec<Value>> {
    let xv = c.xval(x);
    c.it.call_function(g, vec![xv], nargout)
}

fn nonlin_values(c: &mut Ctx, g: Option<&Rc<Function>>, x: &[f64]) -> Result<(Vec<f64>, Vec<f64>)> {
    if let Some(at) = c.attain.take() {
        let r = attain_values(c, &at, g, x);
        c.attain = Some(at);
        return r;
    }
    let Some(g) = g else { return Ok((vec![], vec![])) };
    let r = call_nonlcon(c, g, x, 2)?;
    Ok((flat(r.first(), "c from nonlcon")?, flat(r.get(1), "ceq from nonlcon")?))
}

/// Goal attainment: the user's constraints on x, then F(x) − wγ − goal (and −F(x) − γ for
/// the absolute values) on z = [x; γ].
fn attain_values(c: &mut Ctx, at: &Attain, g: Option<&Rc<Function>>, z: &[f64]) -> Result<(Vec<f64>, Vec<f64>)> {
    let n = z.len() - 1;
    let (mut ci, ce) = nonlin_values(c, g, &z[..n])?;
    let f = c.vector(&z[..n])?;
    ci.extend(attain_rows(at, &f, z[n])?);
    Ok((ci, ce))
}

fn attain_rows(at: &Attain, f: &[f64], gamma: f64) -> Result<Vec<f64>> {
    if f.len() != at.goal.len() {
        return Err(Error::msg(format!("the function returned {} values but there are {} goals", f.len(), at.goal.len())));
    }
    let mut r: Vec<f64> = (0..f.len()).map(|i| f[i] - at.weight[i] * gamma - at.goal[i]).collect();
    r.extend((0..at.abs.min(f.len())).map(|i| -f[i] - at.weight[i] * gamma + at.goal[i]));
    Ok(r)
}

fn attain_nonlin(c: &mut Ctx, at: &Attain, g: Option<&Rc<Function>>, z: &[f64], lb: &[f64], ub: &[f64]) -> Result<Nonlin> {
    let n = z.len() - 1;
    let user = nonlin(c, g, &z[..n], &lb[..n], &ub[..n])?;
    let (f, jf) = c.vector_jac(&z[..n], Some(&lb[..n]), Some(&ub[..n]))?;
    let rows = attain_rows(at, &f, z[n])?;
    let m = f.len();
    let mi = user.ci.len();
    let mut ji = Matrix::zeros(mi + rows.len(), n + 1);
    for i in 0..mi {
        for k in 0..n {
            ji.set(i, k, user.ji.get(i, k));
        }
    }
    for (r, i) in (0..m).chain(0..at.abs.min(m)).enumerate() {
        let sign = if r < m { 1.0 } else { -1.0 };
        for k in 0..n {
            ji.set(mi + r, k, sign * jf.get(i, k));
        }
        ji.set(mi + r, n, -at.weight[i]);
    }
    let mut je = Matrix::zeros(user.ce.len(), n + 1);
    for i in 0..user.ce.len() {
        for k in 0..n {
            je.set(i, k, user.je.get(i, k));
        }
    }
    let mut ci = user.ci;
    ci.extend(rows);
    Ok(Nonlin { ci, ce: user.ce, ji, je })
}

fn nonlin(c: &mut Ctx, g: Option<&Rc<Function>>, x: &[f64], lb: &[f64], ub: &[f64]) -> Result<Nonlin> {
    if let Some(at) = c.attain.take() {
        let r = attain_nonlin(c, &at, g, x, lb, ub);
        c.attain = Some(at);
        return r;
    }
    let n = x.len();
    let Some(gf) = g else {
        return Ok(Nonlin { ci: vec![], ce: vec![], ji: Matrix::zeros(0, n), je: Matrix::zeros(0, n) });
    };
    if c.opts.grad_con {
        let r = call_nonlcon(c, gf, x, 4)?;
        let ci = flat(r.first(), "c from nonlcon")?;
        let ce = flat(r.get(1), "ceq from nonlcon")?;
        let jac = |v: Option<&Value>, m: usize, what: &str| -> Result<Matrix> {
            let gm = match v {
                Some(v) => to_matrix(v, what)?,
                None => Matrix::zeros(n, 0),
            };
            if m == 0 {
                return Ok(Matrix::zeros(0, n));
            }
            if gm.rows != n || gm.cols != m {
                return Err(Error::msg(format!("{what} is {}×{} but should be {n}×{m} (one column per constraint)", gm.rows, gm.cols)));
            }
            Ok(gm.transpose())
        };
        let ji = jac(r.get(2), ci.len(), "GC from nonlcon")?;
        let je = jac(r.get(3), ce.len(), "GCeq from nonlcon")?;
        return Ok(Nonlin { ci, ce, ji, je });
    }
    let (ci, ce) = nonlin_values(c, g, x)?;
    let mi = ci.len();
    let mut both = ci.clone();
    both.extend(&ce);
    let central = c.opts.central;
    let j = fd_jacobian(x, &both, Some(lb), Some(ub), central, |xx| {
        let (a, b) = nonlin_values(c, g, xx)?;
        let mut v = a;
        v.extend(b);
        if v.len() != both.len() {
            return Err(Error::msg("nonlcon returned a different number of constraints at another point"));
        }
        Ok(v)
    })?;
    let rows = |r0: usize, r1: usize| {
        let mut m = Matrix::zeros(r1 - r0, n);
        for k in 0..n {
            for i in r0..r1 {
                m.set(i - r0, k, j.get(i, k));
            }
        }
        m
    };
    Ok(Nonlin { ji: rows(0, mi), je: rows(mi, both.len()), ci, ce })
}

/// ℓ1 constraint violation (sum) and the largest single violation.
fn violations(p: &Problem, x: &[f64], ci: &[f64], ce: &[f64]) -> (f64, f64) {
    let mut sum = 0.0;
    let mut max = 0.0f64;
    let mut add = |v: f64| {
        if v > 0.0 {
            sum += v;
            max = max.max(v);
        }
    };
    for (r, b) in mv(&p.a, x).iter().zip(&p.b) {
        add(r - b);
    }
    for (r, b) in mv(&p.aeq, x).iter().zip(&p.beq) {
        add((r - b).abs());
    }
    for &v in ci {
        add(v);
    }
    for &v in ce {
        add(v.abs());
    }
    (sum, max)
}

fn stack(a: &Matrix, b: &Matrix) -> Matrix {
    let n = a.cols.max(b.cols);
    let mut m = Matrix::zeros(a.rows + b.rows, n);
    for k in 0..n {
        for i in 0..a.rows {
            m.set(i, k, a.get(i, k));
        }
        for i in 0..b.rows {
            m.set(a.rows + i, k, b.get(i, k));
        }
    }
    m
}

struct Multipliers {
    ineqlin: Vec<f64>,
    eqlin: Vec<f64>,
    ineqnonlin: Vec<f64>,
    eqnonlin: Vec<f64>,
    lower: Vec<f64>,
    upper: Vec<f64>,
}

/// ∇L = ∇f + A'λ + Aeq'μ + Jc'λc + Jceq'μc − λlo + λup.
fn grad_lagrangian(g: &[f64], p: &Problem, nl: &Nonlin, m: &Multipliers) -> Vec<f64> {
    let mut r = g.to_vec();
    for v in [mtv(&p.a, &m.ineqlin), mtv(&p.aeq, &m.eqlin), mtv(&nl.ji, &m.ineqnonlin), mtv(&nl.je, &m.eqnonlin)] {
        for (ri, vi) in r.iter_mut().zip(v) {
            *ri += vi;
        }
    }
    for j in 0..r.len() {
        r[j] += m.upper[j] - m.lower[j];
    }
    r
}

fn fmincon(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = func_arg(&a, 0, "the objective")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    let n = x0.numel();
    if n == 0 {
        return Err(Error::msg("x0 must not be empty"));
    }
    let p = super::lp::read_problem(&a, 2, n)?;
    let nonlcon = match a.get(8) {
        None => None,
        Some(Value::Num(m)) if m.is_empty() => None,
        Some(_) => Some(func_arg(&a, 8, "nonlcon")?),
    };
    let opts = read_opts(a.get(9), "fmincon", n)?;
    sqp(it, f, (x0.rows, x0.cols), x0.data.to_vec(), p, nonlcon, opts, "fmincon", None)
}

/// The SQP iterations from x0; gives fmincon's outputs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sqp(
    it: &mut Interpreter,
    f: Rc<Function>,
    shape: (usize, usize),
    x0: Vec<f64>,
    p: Problem,
    nonlcon: Option<Rc<Function>>,
    opts: Opts,
    solver: &'static str,
    attain: Option<Rc<Attain>>,
) -> Result<Vec<Value>> {
    let n = x0.len();
    let mut c = Ctx::new(it, f, shape, opts, solver);
    c.attain = attain;
    let (lb, ub) = (p.lb.clone(), p.ub.clone());
    if let Some(i) = (0..n).find(|&i| lb[i] > ub[i]) {
        let msg = format!("Exiting: the bounds are inconsistent: lb({}) > ub({})", i + 1, i + 1);
        c.report(-2, &msg);
        let e = crate::containers::empty();
        return Ok(vec![e.clone(), e.clone(), scalar(-2.0), st(vec![("message", text(&msg))]), e.clone(), e.clone(), e]);
    }
    let mut x: Vec<f64> = (0..n).map(|i| x0[i].max(lb[i]).min(ub[i])).collect();
    let (mut fx, mut g) = c.scalar_grad(&x, Some(&lb), Some(&ub))?;
    if !fx.is_finite() {
        return Err(Error::msg("the objective at x0 must be finite and real"));
    }
    let mut nl = nonlin(&mut c, nonlcon.as_ref(), &x, &lb, &ub)?;
    let gscale = norm_inf(&g).max(1.0);
    let mut b = Matrix::eye(n, n);
    let mut mu = 1.0f64;
    let zero_m = |nl: &Nonlin| Multipliers {
        ineqlin: vec![0.0; p.a.rows],
        eqlin: vec![0.0; p.aeq.rows],
        ineqnonlin: vec![0.0; nl.ci.len()],
        eqnonlin: vec![0.0; nl.ce.len()],
        lower: vec![0.0; n],
        upper: vec![0.0; n],
    };
    let mut lam = zero_m(&nl);
    let mut iters = 0usize;
    let mut last_step = 0.0;
    let mut first_order = f64::NAN;
    let mut flag;
    if c.iter_display() {
        c.print("                                                          Norm of      First-order\n Iter  Func-count        Fval         Feasibility      Step         optimality");
    }
    let mut stop = c.output(&x, 0, fx, "init")?;
    loop {
        let (_, viol_max) = violations(&p, &x, &nl.ci, &nl.ce);
        if stop {
            flag = -1;
            break;
        }
        if iters >= c.opts.max_iter || c.fev >= c.opts.max_fev {
            flag = 0;
            break;
        }
        // the QP subproblem in the step d
        let qp = Problem {
            n,
            a: stack(&p.a, &nl.ji),
            b: mv(&p.a, &x).iter().zip(&p.b).map(|(ax, bi)| bi - ax).chain(nl.ci.iter().map(|v| -v)).collect(),
            aeq: stack(&p.aeq, &nl.je),
            beq: mv(&p.aeq, &x).iter().zip(&p.beq).map(|(ax, bi)| bi - ax).chain(nl.ce.iter().map(|v| -v)).collect(),
            lb: (0..n).map(|i| lb[i] - x[i]).collect(),
            ub: (0..n).map(|i| ub[i] - x[i]).collect(),
        };
        let zeros = vec![0.0; n];
        let s = active_set(&b, &g, &qp, Some(&zeros), 50 * (n + qp.a.rows + qp.aeq.rows).max(10));
        let d: Vec<f64> = if s.status == 1 {
            let mi = p.a.rows;
            let me = p.aeq.rows;
            lam = Multipliers {
                ineqlin: s.ineqlin[..mi].to_vec(),
                ineqnonlin: s.ineqlin[mi..].to_vec(),
                eqlin: s.eqlin[..me].to_vec(),
                eqnonlin: s.eqlin[me..].to_vec(),
                lower: s.lower.clone(),
                upper: s.upper.clone(),
            };
            s.x
        } else {
            // inconsistent linearization: a projected steepest-descent step on the merit function
            let mut dg = g.clone();
            let sgn = |v: f64| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
            let wi: Vec<f64> = mv(&p.a, &x).iter().zip(&p.b).map(|(r, bi)| if r > bi { mu } else { 0.0 }).collect();
            let we: Vec<f64> = mv(&p.aeq, &x).iter().zip(&p.beq).map(|(r, bi)| mu * sgn(r - bi)).collect();
            let wci: Vec<f64> = nl.ci.iter().map(|&v| if v > 0.0 { mu } else { 0.0 }).collect();
            let wce: Vec<f64> = nl.ce.iter().map(|&v| mu * sgn(v)).collect();
            for v in [mtv(&p.a, &wi), mtv(&p.aeq, &we), mtv(&nl.ji, &wci), mtv(&nl.je, &wce)] {
                for (a, b) in dg.iter_mut().zip(v) {
                    *a += b;
                }
            }
            (0..n).map(|i| (x[i] - dg[i]).max(lb[i]).min(ub[i]) - x[i]).collect()
        };
        let gl = grad_lagrangian(&g, &p, &nl, &lam);
        first_order = norm_inf(&gl);
        if iters == 0 && c.iter_display() {
            let line = format!("{:>4} {:>10} {:>16} {:>14} {:>14} {:>14}", 0, c.fev, fmt(fx), fmt(viol_max), "", fmt(first_order));
            c.print(&line);
        }
        let dn = norm_inf(&d);
        if s.status == 1 && dn <= c.opts.tol_x * (1.0 + norm_inf(&x)) {
            flag = if viol_max <= c.opts.tol_con { if first_order <= c.opts.tol_opt * gscale { 1 } else { 2 } } else { -2 };
            break;
        }
        // ℓ1 merit function and backtracking
        let lam_max = [&lam.ineqlin, &lam.eqlin, &lam.ineqnonlin, &lam.eqnonlin].iter().flat_map(|v| v.iter()).fold(0.0f64, |m, v| m.max(v.abs()));
        mu = mu.max(1.1 * lam_max + 1e-3);
        let (v1, _) = violations(&p, &x, &nl.ci, &nl.ce);
        let phi0 = fx + mu * v1;
        let slope = dot(&g, &d) - mu * v1;
        let mut alpha = 1.0;
        let accepted = loop {
            let xt: Vec<f64> = (0..n).map(|i| (x[i] + alpha * d[i]).max(lb[i]).min(ub[i])).collect();
            let ft = c.scalar(&xt)?;
            let (cit, cet) = nonlin_values(&mut c, nonlcon.as_ref(), &xt)?;
            let (vt, _) = violations(&p, &xt, &cit, &cet);
            let phit = ft + mu * vt;
            if phit.is_finite() && (phit <= phi0 + 1e-4 * alpha * slope.min(0.0) || (slope >= 0.0 && phit < phi0)) {
                break Some(xt);
            }
            // quadratic interpolation of the merit function, kept within [0.1, 0.5] of the step
            let denom = 2.0 * (phit - phi0 - slope * alpha);
            let next = if phit.is_finite() && slope < 0.0 && denom > 0.0 { -slope * alpha * alpha / denom } else { 0.5 * alpha };
            alpha = next.clamp(0.1 * alpha, 0.5 * alpha);
            if alpha < 1e-12 || c.fev >= c.opts.max_fev {
                break None;
            }
        };
        let Some(xn) = accepted else {
            let (_, vm) = violations(&p, &x, &nl.ci, &nl.ce);
            flag = if vm <= c.opts.tol_con { 2 } else { -2 };
            break;
        };
        let (fnew, gnew) = c.scalar_grad(&xn, Some(&lb), Some(&ub))?;
        let nln = nonlin(&mut c, nonlcon.as_ref(), &xn, &lb, &ub)?;
        // damped BFGS on the Lagrangian's Hessian (Powell)
        let sv: Vec<f64> = xn.iter().zip(&x).map(|(a, b)| a - b).collect();
        let mut yv: Vec<f64> = gnew.iter().zip(&g).map(|(a, b)| a - b).collect();
        for (jn, jo, l) in [(&nln.ji, &nl.ji, &lam.ineqnonlin), (&nln.je, &nl.je, &lam.eqnonlin)] {
            if l.len() == jn.rows && l.len() == jo.rows {
                let (a1, a0) = (mtv(jn, l), mtv(jo, l));
                for i in 0..n {
                    yv[i] += a1[i] - a0[i];
                }
            }
        }
        let bs = mv(&b, &sv);
        let sbs = dot(&sv, &bs);
        let sy = dot(&sv, &yv);
        if sbs > 1e-300 {
            let r: Vec<f64> = if sy >= 0.2 * sbs {
                yv.clone()
            } else {
                let th = 0.8 * sbs / (sbs - sy);
                yv.iter().zip(&bs).map(|(y, b)| th * y + (1.0 - th) * b).collect()
            };
            let sr = dot(&sv, &r);
            if sr > 1e-300 {
                for j in 0..n {
                    for i in 0..n {
                        b.set(i, j, b.get(i, j) + r[i] * r[j] / sr - bs[i] * bs[j] / sbs);
                    }
                }
            }
        }
        last_step = norm2(&sv);
        let df = (fx - fnew).abs();
        x = xn;
        fx = fnew;
        g = gnew;
        nl = nln;
        if lam.ineqnonlin.len() != nl.ci.len() || lam.eqnonlin.len() != nl.ce.len() {
            lam = zero_m(&nl);
        }
        iters += 1;
        let (_, vm) = violations(&p, &x, &nl.ci, &nl.ce);
        first_order = norm_inf(&grad_lagrangian(&g, &p, &nl, &lam));
        if c.iter_display() {
            let line = format!("{:>4} {:>10} {:>16} {:>14} {:>14} {:>14}", iters, c.fev, fmt(fx), fmt(vm), fmt(last_step), fmt(first_order));
            c.print(&line);
        }
        stop = c.output(&x, iters, fx, "iter")?;
        if vm <= c.opts.tol_con && first_order <= c.opts.tol_opt * gscale {
            flag = 1;
            break;
        }
        if vm <= c.opts.tol_con && last_step < c.opts.tol_x * (1.0 + norm2(&x)) && df <= c.opts.tol_fun * (1.0 + fx.abs()) {
            flag = 2;
            break;
        }
    }
    let (_, viol) = violations(&p, &x, &nl.ci, &nl.ce);
    let bviol = (0..n).fold(0.0f64, |m, i| m.max(lb[i] - x[i]).max(x[i] - ub[i]));
    let viol = viol.max(bviol);
    if flag == 0 && viol > c.opts.tol_con {
        flag = -2;
    }
    let msg = match flag {
        1 => "Local minimum found that satisfies the constraints: the first-order optimality measure and the constraint violation are within tolerance".to_string(),
        2 => "Local minimum possible: the size of the current step is less than the step tolerance and the constraints are satisfied".to_string(),
        0 => "Solver stopped prematurely: the iteration or function evaluation limit was reached".to_string(),
        -1 => "Solver stopped by the output function".to_string(),
        _ => format!("Converged to an infeasible point: the constraint violation is {}", fmt(viol)),
    };
    c.output(&x, iters, fx, "done")?;
    c.report(flag, &msg);
    let out = st(vec![
        ("iterations", scalar(iters as f64)),
        ("funcCount", scalar(c.fev as f64)),
        ("constrviolation", scalar(viol)),
        ("stepsize", scalar(last_step)),
        ("algorithm", text("sqp")),
        ("firstorderopt", scalar(first_order)),
        ("message", text(&msg)),
    ]);
    let lambda = st(vec![
        ("lower", col(lam.lower)),
        ("upper", col(lam.upper)),
        ("ineqlin", col(lam.ineqlin)),
        ("eqlin", col(lam.eqlin)),
        ("ineqnonlin", col(lam.ineqnonlin)),
        ("eqnonlin", col(lam.eqnonlin)),
    ]);
    let xv = c.xval(&x);
    Ok(vec![xv, scalar(fx), scalar(flag as f64), out, lambda, col(g), Value::Num(b)])
}
