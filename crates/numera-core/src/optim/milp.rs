//! `intlinprog`: mixed-integer linear programs by branch and bound on the simplex method of
//! `linprog`. Each node is the LP relaxation with tightened bounds; the node with the
//! lowest bound is taken next, and the most fractional integer variable is branched on.

use super::lp::{read_problem, simplex, violation, Problem};
use super::{col, dot, opt_mat, read_opts, scalar, st, text, Display};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "intlinprog",
        "x = intlinprog(f, intcon, A, b, Aeq, beq, lb, ub, x0, opts) — minimize f'*x subject to A*x <= b, Aeq*x = beq, lb <= x <= ub, with the variables listed in intcon (indices) whole numbers.\n  Use [] for absent constraints; x0 is accepted and not used. [x, fval, exitflag, output] = intlinprog(…): exitflag 1 optimal, 2 stopped at the node limit with a feasible point,\n  0 stopped with none, -2 infeasible, -3 unbounded; output has numnodes, numfeaspoints, absolutegap, relativegap, constrviolation and message.\n  Options: MaxNodes (1e7), IntegerTolerance (1e-5), Display. Branch and bound on linprog's simplex.\n  Example: intlinprog([-1; -2], [1 2], [2 1; 1 2], [4; 4], [], [], [0; 0], []) gives [0; 2].",
        intlinprog,
    );
}

fn option(v: Option<&Value>, name: &str) -> Result<Option<f64>> {
    let Some(Value::Struct(s)) = v else { return Ok(None) };
    match s.fields.iter().position(|f| f.eq_ignore_ascii_case(name)) {
        Some(i) if !matches!(&s.elems[0][i], Value::Num(m) if m.is_empty()) => Ok(Some(s.elems[0][i].as_scalar()?)),
        _ => Ok(None),
    }
}

struct Node {
    lb: Vec<f64>,
    ub: Vec<f64>,
    bound: f64,
}

fn intlinprog(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let f = opt_mat(&a, 0)?.ok_or_else(|| Error::msg("missing the cost vector f"))?.data;
    let n = f.len();
    let intcon: Vec<usize> = opt_mat(&a, 1)?
        .map(|m| m.data)
        .unwrap_or_default()
        .into_iter()
        .map(|k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= n { Ok(k as usize - 1) } else { Err(Error::msg(format!("intcon: {k} is not the index of a variable (1 to {n})"))) })
        .collect::<Result<_>>()?;
    let p = read_problem(&a, 2, n)?;
    // the options come ninth (old form) or tenth (after x0)
    let ov = match a.get(8) {
        Some(v @ Value::Struct(_)) => Some(v),
        _ => a.get(9),
    };
    let opts = read_opts(ov, "intlinprog", n)?;
    let max_nodes = option(ov, "MaxNodes")?.unwrap_or(1e7).max(1.0) as usize;
    let tol = option(ov, "IntegerTolerance")?.unwrap_or(1e-5);
    // integer variables get whole-number bounds at once
    let (mut lb, mut ub) = (p.lb.clone(), p.ub.clone());
    for &j in &intcon {
        lb[j] = (lb[j] - tol).ceil();
        ub[j] = (ub[j] + tol).floor();
    }
    let lp_iter = (10 * (p.a.rows + p.aeq.rows + n)).max(100) * 10;
    let with_bounds = |lb: &[f64], ub: &[f64]| Problem { n, a: p.a.clone(), b: p.b.clone(), aeq: p.aeq.clone(), beq: p.beq.clone(), lb: lb.to_vec(), ub: ub.to_vec() };
    let mut open = vec![Node { lb, ub, bound: f64::NEG_INFINITY }];
    let mut best: Option<(Vec<f64>, f64)> = None;
    let (mut nodes, mut feas) = (0usize, 0usize);
    let mut status = 1;
    let mut unbounded = false;
    while !open.is_empty() {
        if nodes >= max_nodes {
            status = 0;
            break;
        }
        // the node with the lowest bound
        let k = (0..open.len()).min_by(|&i, &j| open[i].bound.total_cmp(&open[j].bound)).expect("not empty");
        let node = open.swap_remove(k);
        if let Some((_, fb)) = &best {
            if node.bound >= fb - 1e-9 * fb.abs().max(1.0) {
                continue;
            }
        }
        nodes += 1;
        let s = simplex(&f, &with_bounds(&node.lb, &node.ub), lp_iter);
        match s.status {
            1 => {}
            -3 => {
                unbounded = true;
                break;
            }
            _ => continue,
        }
        let val = dot(&f, &s.x);
        if let Some((_, fb)) = &best {
            if val >= fb - 1e-9 * fb.abs().max(1.0) {
                continue;
            }
        }
        // the most fractional integer variable
        let frac = intcon.iter().map(|&j| (j, (s.x[j] - s.x[j].round()).abs())).filter(|&(_, d)| d > tol).max_by(|a, b| a.1.total_cmp(&b.1));
        match frac {
            None => {
                let mut x = s.x.clone();
                for &j in &intcon {
                    x[j] = x[j].round();
                }
                feas += 1;
                let v = dot(&f, &x);
                best = Some((x, v));
            }
            Some((j, _)) => {
                let v = s.x[j];
                let mut down = Node { lb: node.lb.clone(), ub: node.ub.clone(), bound: val };
                down.ub[j] = v.floor();
                let mut up = Node { lb: node.lb, ub: node.ub, bound: val };
                up.lb[j] = v.ceil();
                open.push(down);
                open.push(up);
            }
        }
    }
    let lower = open.iter().map(|n| n.bound).fold(f64::INFINITY, f64::min);
    let (flag, msg) = if unbounded {
        (-3, "The problem is unbounded".to_string())
    } else {
        match (&best, status) {
            (Some(_), 1) => (1, "Optimal solution found".to_string()),
            (Some(_), _) => (2, "Solver stopped at the node limit with a feasible point".to_string()),
            (None, 1) => (-2, "No feasible point found".to_string()),
            (None, _) => (0, "Solver stopped at the node limit without a feasible point".to_string()),
        }
    };
    if matches!(opts.display, Display::Final | Display::Iter) || (flag <= 0 && opts.display == Display::Notify) {
        it.print(&format!("intlinprog: {msg}\n"));
    }
    let (x, fval, gap, viol) = match &best {
        Some((x, v)) => {
            let gap = if flag == 1 || !lower.is_finite() { 0.0 } else { (v - lower).max(0.0) };
            (col(x.clone()), scalar(*v), gap, violation(&p, x).max(0.0))
        }
        None => (crate::containers::empty(), crate::containers::empty(), f64::NAN, f64::NAN),
    };
    let rel = best.as_ref().map_or(f64::NAN, |(_, v)| gap / v.abs().max(1.0));
    let out = st(vec![
        ("relativegap", scalar(rel)),
        ("absolutegap", scalar(gap)),
        ("numfeaspoints", scalar(feas as f64)),
        ("numnodes", scalar(nodes as f64)),
        ("constrviolation", scalar(viol)),
        ("message", text(&msg)),
    ]);
    Ok(vec![x, fval, scalar(flag as f64), out])
}
