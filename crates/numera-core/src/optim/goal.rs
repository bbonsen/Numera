//! Multiobjective optimization: `fminimax` (minimize the largest of several objectives)
//! and `fgoalattain` (bring several objectives below goals, as far as weights allow).
//!
//! Both are the goal attainment problem of Gembicki, as in MATLAB: minimize γ over
//! z = [x; γ] subject to F(x) − weight·γ <= goal and the user's constraints. It is solved
//! with `fmincon`'s SQP iterations; the objectives' derivatives are finite differences.

use super::constrained::sqp;
use super::lp::{read_problem, Problem};
use super::{col, func_arg, read_opts, scalar, Attain};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use std::rc::Rc;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "fminimax",
        "x = fminimax(fun, x0, A, b, Aeq, beq, lb, ub, nonlcon, opts) — minimize the largest value of the vector fun(x) subject to A*x <= b, Aeq*x = beq, lb <= x <= ub and [c, ceq] = nonlcon(x) with c <= 0, ceq = 0. Use [] for absent constraints.\n  [x, fval, maxfval, exitflag, output, lambda] = fminimax(…): fval = fun(x), maxfval its largest value; exitflag 1 or 2 converged, 0 limit, -2 no feasible point.\n  The option AbsoluteMaxObjectiveCount k minimizes the largest |F(i)| of the first k values. Solved as goal attainment with SQP.\n  Example: fminimax(@(x) [x^2; (x - 2)^2], 0) gives 1.",
        |it, a, _| fminimax(it, &a),
    );
    it.register(
        "fgoalattain",
        "x = fgoalattain(fun, x0, goal, weight, A, b, Aeq, beq, lb, ub, nonlcon, opts) — bring the objectives fun(x) to the goals: minimize γ such that fun(x) − weight.*γ <= goal, with the constraints of fmincon.\n  A weight of 0 makes that goal a hard limit; weight = abs(goal) asks for the same fraction of every goal. Use [] for absent constraints.\n  [x, fval, attainfactor, exitflag, output, lambda] = fgoalattain(…): fval = fun(x), attainfactor = γ (negative: the goals are overachieved).\n  Example: fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0], [0; 0], [1; 1]) gives [1; 0].",
        |it, a, _| fgoalattain(it, &a),
    );
}

/// [x; γ] constraints: the user's columns, and none on γ.
fn widen(p: Problem) -> Problem {
    let add_col = |m: &Matrix| {
        let mut w = Matrix::zeros(m.rows, m.cols + 1);
        for r in 0..m.rows {
            for c in 0..m.cols {
                w.set(r, c, m.get(r, c));
            }
        }
        w
    };
    let mut lb = p.lb;
    lb.push(f64::NEG_INFINITY);
    let mut ub = p.ub;
    ub.push(f64::INFINITY);
    Problem { n: p.n + 1, a: add_col(&p.a), b: p.b, aeq: add_col(&p.aeq), beq: p.beq, lb, ub }
}

fn values(it: &mut Interpreter, f: &Function, x: &Matrix) -> Result<Matrix> {
    let r = it.call_function(f, vec![Value::Num(x.clone())], 1)?;
    r.into_iter().next().ok_or_else(|| Error::msg("the objective function returned nothing"))?.to_matrix()
}

fn vector_arg(a: &[Value], i: usize, m: usize, what: &str) -> Result<Vec<f64>> {
    let v = a.get(i).ok_or_else(|| Error::msg(format!("missing {what}")))?.to_matrix()?.data;
    match v.len() {
        1 => Ok(vec![v[0]; m]),
        k if k == m => Ok(v.to_vec()),
        k => Err(Error::msg(format!("{what} has {k} values but the function has {m}"))),
    }
}

/// An option of the options struct that the shared reader does not know.
fn extra_option(v: Option<&Value>, names: &[&str]) -> Result<Option<f64>> {
    let Some(Value::Struct(s)) = v else { return Ok(None) };
    for n in names {
        if let Some(i) = s.fields.iter().position(|f| f.eq_ignore_ascii_case(n)) {
            let v = &s.elems[0][i];
            if !matches!(v, Value::Num(m) if m.is_empty()) {
                return Ok(Some(v.as_scalar()?));
            }
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn solve(it: &mut Interpreter, a: &[Value], f: Rc<Function>, x0: Matrix, goal: Vec<f64>, weight: Vec<f64>, abs: usize, first: usize, solver: &'static str) -> Result<(Vec<Value>, Matrix)> {
    let n = x0.numel();
    let p = widen(read_problem(a, first, n)?);
    let nonlcon = match a.get(first + 6) {
        None => None,
        Some(Value::Num(m)) if m.is_empty() => None,
        Some(_) => Some(func_arg(a, first + 6, "nonlcon")?),
    };
    let mut opts = read_opts(a.get(first + 7), solver, n + 1)?;
    opts.grad_obj = false;
    // γ starts where every goal holds at x0
    let f0 = values(it, &f, &x0)?;
    let gamma0 = (0..goal.len())
        .flat_map(|i| {
            let w = weight[i];
            let mut v = vec![];
            if w != 0.0 {
                v.push((f0.data[i] - goal[i]) / w);
                if i < abs {
                    v.push((goal[i] - f0.data[i]) / w);
                }
            }
            v
        })
        .fold(f64::NEG_INFINITY, f64::max);
    let mut z0 = x0.data.clone();
    z0.push(if gamma0.is_finite() { gamma0 } else { 0.0 });
    let attain = Rc::new(Attain { goal, weight, abs });
    let out = sqp(it, f.clone(), (x0.rows, x0.cols), z0.to_vec(), p, nonlcon, opts, solver, Some(attain))?;
    let x = out[0].to_matrix()?;
    let fx = values(it, &f, &x)?;
    Ok((out, fx))
}

/// lambda without γ's bound multipliers.
fn trim_lambda(v: &Value, n: usize) -> Value {
    let Value::Struct(s) = v else { return v.clone() };
    let mut s = (**s).clone();
    for name in ["lower", "upper"] {
        if let Some(i) = s.fields.iter().position(|f| f == name) {
            if let Ok(m) = s.elems[0][i].to_matrix() {
                s.elems[0][i] = col(m.data.into_iter().take(n).collect());
            }
        }
    }
    Value::Struct(Rc::new(s))
}

fn fminimax(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let f = func_arg(a, 0, "the objective")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    if x0.numel() == 0 {
        return Err(Error::msg("x0 must not be empty"));
    }
    let m = values(it, &f, &x0)?.numel();
    let abs = extra_option(a.get(9), &["AbsoluteMaxObjectiveCount", "MinAbsMax"])?.unwrap_or(0.0).max(0.0) as usize;
    let (out, fx) = solve(it, a, f, x0.clone(), vec![0.0; m], vec![1.0; m], abs, 2, "fminimax")?;
    let maxf = fx.data.iter().enumerate().map(|(i, &v)| if i < abs { v.abs() } else { v }).fold(f64::NEG_INFINITY, f64::max);
    Ok(vec![out[0].clone(), Value::Num(fx), scalar(maxf), out[2].clone(), out[3].clone(), trim_lambda(&out[4], x0.numel())])
}

fn fgoalattain(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let f = func_arg(a, 0, "the objective")?;
    let x0 = a.get(1).ok_or_else(|| Error::msg("missing the start point x0"))?.to_matrix()?;
    if x0.numel() == 0 {
        return Err(Error::msg("x0 must not be empty"));
    }
    let m = values(it, &f, &x0)?.numel();
    let goal = vector_arg(a, 2, m, "goal")?;
    let weight = vector_arg(a, 3, m, "weight")?;
    if weight.iter().all(|&w| w == 0.0) {
        return Err(Error::msg("fgoalattain needs at least one nonzero weight"));
    }
    let (out, fx) = solve(it, a, f, x0.clone(), goal.clone(), weight.clone(), 0, 4, "fgoalattain")?;
    // the attainment factor: how far the worst weighted goal is missed
    let gamma = (0..m).filter(|&i| weight[i] != 0.0).map(|i| (fx.data[i] - goal[i]) / weight[i]).fold(f64::NEG_INFINITY, f64::max);
    Ok(vec![out[0].clone(), Value::Num(fx), scalar(gamma), out[2].clone(), out[3].clone(), trim_lambda(&out[4], x0.numel())])
}
