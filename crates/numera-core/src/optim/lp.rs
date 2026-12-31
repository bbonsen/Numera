//! `linprog` (dense two-phase simplex with Bland's rule against cycling) and `quadprog`
//! (primal active-set method for convex quadratic programs). Both are also the building
//! blocks of `fmincon`'s SQP iterations.

use super::{bounds, col, dot, mtv, mv, norm_inf, opt_mat, read_opts, scalar, solve_or_pinv, st, text, Display, Opts};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

pub(super) fn register(it: &mut Interpreter) {
    it.register(
        "linprog",
        "x = linprog(f, A, b, Aeq, beq, lb, ub, opts) — minimize f'*x subject to A*x <= b, Aeq*x = beq, lb <= x <= ub.\n  Use [] for absent constraints; variables are free unless bounded. [x, fval, exitflag, output, lambda] = linprog(…):\n  exitflag 1 optimal, 0 iteration limit, -2 infeasible, -3 unbounded; lambda has ineqlin, eqlin, lower, upper.\n  Two-phase simplex.",
        linprog,
    );
    it.register(
        "quadprog",
        "x = quadprog(H, f, A, b, Aeq, beq, lb, ub, x0, opts) — minimize 0.5*x'*H*x + f'*x subject to linear constraints and bounds.\n  [x, fval, exitflag, output, lambda] = quadprog(…): exitflag 1 optimal, 0 iteration limit, -2 infeasible, -3 unbounded.\n  Active-set method for convex problems (H positive semidefinite).",
        quadprog,
    );
}

/// A linear or quadratic program in MATLAB's form.
pub(crate) struct Problem {
    pub n: usize,
    pub a: Matrix,
    pub b: Vec<f64>,
    pub aeq: Matrix,
    pub beq: Vec<f64>,
    pub lb: Vec<f64>,
    pub ub: Vec<f64>,
}

/// The solution of an LP or QP, with MATLAB's multiplier signs (all >= 0 except eqlin).
pub(crate) struct Solution {
    pub x: Vec<f64>,
    pub status: i32,
    pub iters: usize,
    pub ineqlin: Vec<f64>,
    pub eqlin: Vec<f64>,
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
}

pub(crate) fn read_problem(a: &[Value], first: usize, n: usize) -> Result<Problem> {
    let mat = |i: usize, rhs: usize, what: &str| -> Result<(Matrix, Vec<f64>)> {
        let m = opt_mat(a, i)?.unwrap_or_else(|| Matrix::zeros(0, n));
        let r = opt_mat(a, rhs)?.map(|m| m.data).unwrap_or_default();
        let m = if m.rows == 0 { Matrix::zeros(0, n) } else { m };
        if m.cols != n {
            return Err(Error::msg(format!("{what} has {} columns but there are {n} variables", m.cols)));
        }
        if r.len() != m.rows {
            return Err(Error::msg(format!("{what} has {} rows but its right-hand side has {} values", m.rows, r.len())));
        }
        Ok((m, r.to_vec()))
    };
    let (am, b) = mat(first, first + 1, "A")?;
    let (aeq, beq) = mat(first + 2, first + 3, "Aeq")?;
    let lb = bounds(a, first + 4, n, f64::NEG_INFINITY, "lb")?;
    let ub = bounds(a, first + 5, n, f64::INFINITY, "ub")?;
    Ok(Problem { n, a: am, b, aeq, beq, lb, ub })
}

fn empty_solution(p: &Problem, status: i32) -> Solution {
    Solution { x: vec![], status, iters: 0, ineqlin: vec![0.0; p.a.rows], eqlin: vec![0.0; p.aeq.rows], lower: vec![0.0; p.n], upper: vec![0.0; p.n] }
}

/// The largest violation of the constraints at x.
pub(crate) fn violation(p: &Problem, x: &[f64]) -> f64 {
    let mut v = 0.0f64;
    for (r, b) in mv(&p.a, x).iter().zip(&p.b) {
        v = v.max(r - b);
    }
    for (r, b) in mv(&p.aeq, x).iter().zip(&p.beq) {
        v = v.max((r - b).abs());
    }
    for i in 0..p.n {
        v = v.max(p.lb[i] - x[i]).max(x[i] - p.ub[i]);
    }
    v
}

// ---------------------------------------------------------------- simplex

/// Solve min f'x over a [`Problem`] by the two-phase simplex method.
pub(crate) fn simplex(f: &[f64], p: &Problem, max_iter: usize) -> Solution {
    let n = p.n;
    if (0..n).any(|i| p.lb[i] > p.ub[i]) {
        return empty_solution(p, -2);
    }
    // x = off + Σ coef · y_k, every y_k >= 0
    let mut off = vec![0.0; n];
    let mut cols: Vec<(usize, f64)> = Vec::new(); // y column → (variable, coefficient)
    let mut ub_rows: Vec<(usize, f64)> = Vec::new(); // y_k <= u
    for j in 0..n {
        let (l, u) = (p.lb[j], p.ub[j]);
        if l.is_finite() {
            off[j] = l;
            cols.push((j, 1.0));
            if u.is_finite() {
                ub_rows.push((cols.len() - 1, u - l));
            }
        } else if u.is_finite() {
            off[j] = u;
            cols.push((j, -1.0));
        } else {
            cols.push((j, 1.0));
            cols.push((j, -1.0));
        }
    }
    let ny = cols.len();
    let (mi, me, mu) = (p.a.rows, p.aeq.rows, ub_rows.len());
    let m = mi + me + mu;
    let nslack = mi + mu;
    // columns: y (ny), slacks (nslack), artificials (m), then the right-hand side
    let width = ny + nslack + m + 1;
    let rhs_col = width - 1;
    let mut t = vec![vec![0.0; width]; m];
    let mut sign = vec![1.0; m];
    let a_off = mv(&p.a, &off);
    let aeq_off = mv(&p.aeq, &off);
    for i in 0..mi {
        for (k, &(j, cf)) in cols.iter().enumerate() {
            t[i][k] = p.a.get(i, j) * cf;
        }
        t[i][ny + i] = 1.0;
        t[i][rhs_col] = p.b[i] - a_off[i];
    }
    for i in 0..me {
        let r = mi + i;
        for (k, &(j, cf)) in cols.iter().enumerate() {
            t[r][k] = p.aeq.get(i, j) * cf;
        }
        t[r][rhs_col] = p.beq[i] - aeq_off[i];
    }
    for (q, &(k, u)) in ub_rows.iter().enumerate() {
        let r = mi + me + q;
        t[r][k] = 1.0;
        t[r][ny + mi + q] = 1.0;
        t[r][rhs_col] = u;
    }
    let mut basis = vec![0usize; m];
    let mut need_phase1 = false;
    for r in 0..m {
        if t[r][rhs_col] < 0.0 {
            for v in t[r].iter_mut() {
                *v = -*v;
            }
            sign[r] = -1.0;
        }
        t[r][ny + nslack + r] = 1.0;
        let slack = if r < mi { Some(ny + r) } else if r >= mi + me { Some(ny + mi + (r - mi - me)) } else { None };
        match slack {
            Some(s) if sign[r] > 0.0 => basis[r] = s,
            _ => {
                basis[r] = ny + nslack + r;
                need_phase1 = true;
            }
        }
    }
    let art0 = ny + nslack;
    let scale = t.iter().flat_map(|r| r.iter()).fold(1.0f64, |m, v| m.max(v.abs()));
    let tol = 1e-9 * scale;
    let mut iters = 0usize;

    // phase 1: minimize the sum of the artificials in the basis
    if need_phase1 {
        let mut c1 = vec![0.0; width - 1];
        for r in 0..m {
            if basis[r] >= art0 {
                c1[basis[r]] = 1.0;
            }
        }
        match run_simplex(&mut t, &mut basis, &c1, art0, rhs_col, tol, max_iter, &mut iters) {
            Run::Optimal => {}
            Run::Limit => return Solution { status: 0, ..empty_solution(p, 0) },
            Run::Unbounded => return empty_solution(p, -2),
        }
        let infeas: f64 = (0..m).filter(|&r| basis[r] >= art0).map(|r| t[r][rhs_col]).sum();
        if infeas > 1e-7 * scale.max(1.0) {
            return Solution { iters, ..empty_solution(p, -2) };
        }
        // drive the remaining (zero) artificials out of the basis
        for r in 0..m {
            if basis[r] >= art0 {
                if let Some(k) = (0..art0).find(|&k| t[r][k].abs() > tol) {
                    pivot(&mut t, r, k);
                    basis[r] = k;
                }
            }
        }
    }
    // phase 2
    let mut c2 = vec![0.0; width - 1];
    for (k, &(j, cf)) in cols.iter().enumerate() {
        c2[k] = f[j] * cf;
    }
    let status = match run_simplex(&mut t, &mut basis, &c2, art0, rhs_col, tol, max_iter, &mut iters) {
        Run::Optimal => 1,
        Run::Limit => 0,
        Run::Unbounded => -3,
    };
    if status == -3 {
        return Solution { iters, ..empty_solution(p, -3) };
    }
    let mut y = vec![0.0; ny];
    for r in 0..m {
        if basis[r] < ny {
            y[basis[r]] = t[r][rhs_col];
        }
    }
    let mut x = off;
    for (k, &(j, cf)) in cols.iter().enumerate() {
        x[j] += cf * y[k];
    }
    // duals: the artificial columns hold B⁻¹
    let dual: Vec<f64> = (0..m).map(|i| (0..m).map(|r| c2[basis[r]] * t[r][art0 + i]).sum::<f64>() * sign[i]).collect();
    let ineqlin: Vec<f64> = (0..mi).map(|i| -dual[i]).collect();
    let eqlin: Vec<f64> = (0..me).map(|i| -dual[mi + i]).collect();
    let (lower, upper) = bound_multipliers(f, p, &x, &ineqlin, &eqlin, None);
    Solution { x, status, iters, ineqlin, eqlin, lower, upper }
}

/// Bound multipliers from the stationarity condition g = f (+ Hx) + A'λ + Aeq'μ = λlo − λup.
fn bound_multipliers(f: &[f64], p: &Problem, x: &[f64], ineq: &[f64], eq: &[f64], h: Option<&Matrix>) -> (Vec<f64>, Vec<f64>) {
    let mut g = f.to_vec();
    if let Some(h) = h {
        for (gi, hx) in g.iter_mut().zip(mv(h, x)) {
            *gi += hx;
        }
    }
    for (gi, v) in g.iter_mut().zip(mtv(&p.a, ineq)) {
        *gi += v;
    }
    for (gi, v) in g.iter_mut().zip(mtv(&p.aeq, eq)) {
        *gi += v;
    }
    let n = p.n;
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * (1.0 + b.abs());
    let lower = (0..n).map(|j| if p.lb[j].is_finite() && near(x[j], p.lb[j]) { g[j].max(0.0) } else { 0.0 }).collect();
    let upper = (0..n).map(|j| if p.ub[j].is_finite() && near(x[j], p.ub[j]) { (-g[j]).max(0.0) } else { 0.0 }).collect();
    (lower, upper)
}

enum Run {
    Optimal,
    Unbounded,
    Limit,
}

fn pivot(t: &mut [Vec<f64>], r: usize, k: usize) {
    let pv = t[r][k];
    for v in t[r].iter_mut() {
        *v /= pv;
    }
    let row = t[r].clone();
    for (i, ti) in t.iter_mut().enumerate() {
        if i != r {
            let f = ti[k];
            if f != 0.0 {
                for (v, rv) in ti.iter_mut().zip(&row) {
                    *v -= f * rv;
                }
            }
        }
    }
}

/// Primal simplex iterations on a tableau in canonical form for `basis`. Only columns
/// below `limit` may enter, so artificials never come back.
#[allow(clippy::too_many_arguments)]
fn run_simplex(t: &mut [Vec<f64>], basis: &mut [usize], c: &[f64], limit: usize, rhs: usize, tol: f64, max_iter: usize, iters: &mut usize) -> Run {
    let m = t.len();
    let mut degenerate_run = 0usize;
    loop {
        // reduced costs
        let mut enter = None;
        let mut best = -tol;
        let bland = degenerate_run > 20;
        for k in 0..limit {
            if basis.contains(&k) {
                continue;
            }
            let r = c[k] - (0..m).map(|i| c[basis[i]] * t[i][k]).sum::<f64>();
            if r < -tol {
                if bland {
                    enter = Some(k);
                    break;
                }
                if r < best {
                    best = r;
                    enter = Some(k);
                }
            }
        }
        let Some(k) = enter else { return Run::Optimal };
        if *iters >= max_iter {
            return Run::Limit;
        }
        // ratio test (ties: smallest basis index, Bland)
        let mut leave: Option<usize> = None;
        let mut ratio = f64::INFINITY;
        for i in 0..m {
            if t[i][k] > tol {
                let q = t[i][rhs] / t[i][k];
                if q < ratio - 1e-12 || (q <= ratio + 1e-12 && leave.is_some_and(|l| basis[i] < basis[l])) {
                    ratio = q;
                    leave = Some(i);
                }
            }
        }
        let Some(r) = leave else { return Run::Unbounded };
        degenerate_run = if ratio.abs() <= 1e-12 { degenerate_run + 1 } else { 0 };
        pivot(t, r, k);
        basis[r] = k;
        *iters += 1;
    }
}

fn linprog(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let f = opt_mat(&a, 0)?.ok_or_else(|| Error::msg("missing the cost vector f"))?;
    let n = f.numel();
    let p = read_problem(&a, 1, n)?;
    let opts = read_opts(a.get(7), "linprog", n)?;
    let max_iter = if opts.max_iter == usize::MAX { (10 * (p.a.rows + p.aeq.rows + n)).max(100) * 10 } else { opts.max_iter };
    let s = simplex(&f.data, &p, max_iter);
    Ok(lp_outputs(it, &opts, "linprog", &p, s, |x| dot(&f.data, x), "simplex"))
}

fn lp_outputs(it: &mut Interpreter, opts: &Opts, solver: &str, p: &Problem, s: Solution, obj: impl Fn(&[f64]) -> f64, algo: &str) -> Vec<Value> {
    let msg = match s.status {
        1 => "Optimal solution found".to_string(),
        0 => "Solver stopped prematurely: the iteration limit was reached".to_string(),
        -2 => "No feasible point found".to_string(),
        _ => "Problem is unbounded".to_string(),
    };
    if matches!(opts.display, Display::Final | Display::Iter) || (s.status <= 0 && opts.display == Display::Notify) {
        it.print(&format!("{solver}: {msg}\n"));
    }
    let (x, fval, viol) = if s.x.is_empty() {
        (crate::containers::empty(), crate::containers::empty(), f64::NAN)
    } else {
        (col(s.x.clone()), scalar(obj(&s.x)), violation(p, &s.x).max(0.0))
    };
    let out = st(vec![
        ("iterations", scalar(s.iters as f64)),
        ("constrviolation", scalar(viol)),
        ("message", text(&msg)),
        ("algorithm", text(algo)),
    ]);
    let lambda = st(vec![("ineqlin", col(s.ineqlin)), ("eqlin", col(s.eqlin)), ("lower", col(s.lower)), ("upper", col(s.upper))]);
    vec![x, fval, scalar(s.status as f64), out, lambda]
}

// ---------------------------------------------------------------- active-set QP

/// Solve min ½x'Hx + f'x over a [`Problem`] (H symmetric positive semidefinite) by the
/// primal active-set method, starting from x0 when it is feasible.
pub(crate) fn active_set(h: &Matrix, f: &[f64], p: &Problem, x0: Option<&[f64]>, max_iter: usize) -> Solution {
    let n = p.n;
    let tol = 1e-10;
    // inequality rows G x <= g: A, then -x <= -lb, then x <= ub
    let mut grows: Vec<(Vec<f64>, f64, usize)> = Vec::new(); // (row, rhs, origin)
    for i in 0..p.a.rows {
        grows.push(((0..n).map(|j| p.a.get(i, j)).collect(), p.b[i], i));
    }
    for j in 0..n {
        if p.lb[j].is_finite() {
            let mut r = vec![0.0; n];
            r[j] = -1.0;
            grows.push((r, -p.lb[j], p.a.rows + j));
        }
    }
    for j in 0..n {
        if p.ub[j].is_finite() {
            let mut r = vec![0.0; n];
            r[j] = 1.0;
            grows.push((r, p.ub[j], p.a.rows + n + j));
        }
    }
    let me = p.aeq.rows;
    let feasible_x0 = x0.filter(|x| violation(p, x) <= 1e-9);
    let mut x = match feasible_x0 {
        Some(x) => x.to_vec(),
        None => {
            let s = simplex(&vec![0.0; n], p, 100 * (n + grows.len() + me).max(10));
            if s.status != 1 {
                return empty_solution(p, if s.status == 0 { 0 } else { -2 });
            }
            s.x
        }
    };
    let mut work: Vec<usize> = Vec::new();
    let hscale = h.data.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1.0);
    let mut iters = 0usize;
    let mut status = 0;
    let mut lam_eq = vec![0.0; me];
    let mut lam_w: Vec<f64> = Vec::new();
    while iters < max_iter {
        iters += 1;
        let g: Vec<f64> = mv(h, &x).iter().zip(f).map(|(a, b)| a + b).collect();
        let k = me + work.len();
        let mut kkt = Matrix::zeros(n + k, n + k);
        for j in 0..n {
            for i in 0..n {
                kkt.set(i, j, h.get(i, j));
            }
        }
        for r in 0..me {
            for j in 0..n {
                kkt.set(n + r, j, p.aeq.get(r, j));
                kkt.set(j, n + r, p.aeq.get(r, j));
            }
        }
        for (q, &w) in work.iter().enumerate() {
            for (j, &v) in grows[w].0.iter().enumerate().take(n) {
                kkt.set(n + me + q, j, v);
                kkt.set(j, n + me + q, v);
            }
        }
        let mut rhs: Vec<f64> = g.iter().map(|v| -v).collect();
        rhs.extend(std::iter::repeat_n(0.0, k));
        let sol = match kkt.solve(&Matrix::col_vec(rhs.clone())) {
            Ok(s) if s.data.iter().all(|v| v.is_finite()) => s.data.into_vec(),
            _ => {
                // singular: regularize the curvature a little
                for i in 0..n {
                    kkt.set(i, i, kkt.get(i, i) + 1e-10 * hscale);
                }
                match solve_or_pinv(&kkt, &rhs) {
                    Ok(s) => s,
                    Err(_) => break,
                }
            }
        };
        let step = &sol[..n];
        lam_eq = sol[n..n + me].to_vec();
        lam_w = sol[n + me..].to_vec();
        if norm_inf(step) <= tol * (1.0 + norm_inf(&x)) {
            // stationary on the working set: optimal unless a multiplier is negative
            match lam_w.iter().enumerate().filter(|(_, &l)| l < -1e-10 * (1.0 + norm_inf(&g))).min_by(|a, b| a.1.total_cmp(b.1)) {
                None => {
                    status = 1;
                    break;
                }
                Some((q, _)) => {
                    work.remove(q);
                }
            }
            continue;
        }
        let mut alpha = 1.0f64;
        let mut block = None;
        for (i, (row, rhs, _)) in grows.iter().enumerate() {
            if work.contains(&i) {
                continue;
            }
            let ap = dot(row, step);
            if ap > tol * (1.0 + norm_inf(row)) {
                let ai = ((rhs - dot(row, &x)) / ap).max(0.0);
                if ai < alpha {
                    alpha = ai;
                    block = Some(i);
                }
            }
        }
        for (xi, si) in x.iter_mut().zip(step) {
            *xi += alpha * si;
        }
        if norm_inf(&x) > 1e20 {
            status = -3;
            break;
        }
        if let Some(b) = block {
            work.push(b);
        }
    }
    if status == -3 {
        return Solution { iters, ..empty_solution(p, -3) };
    }
    let mut ineqlin = vec![0.0; p.a.rows];
    let mut lower = vec![0.0; n];
    let mut upper = vec![0.0; n];
    for (q, &w) in work.iter().enumerate() {
        let l = lam_w.get(q).copied().unwrap_or(0.0).max(0.0);
        let o = grows[w].2;
        if o < p.a.rows {
            ineqlin[o] = l;
        } else if o < p.a.rows + n {
            lower[o - p.a.rows] = l;
        } else {
            upper[o - p.a.rows - n] = l;
        }
    }
    Solution { x, status, iters, ineqlin, eqlin: lam_eq, lower, upper }
}

fn quadprog(it: &mut Interpreter, a: Vec<Value>, _nargout: usize) -> Result<Vec<Value>> {
    let h = opt_mat(&a, 0)?.ok_or_else(|| Error::msg("missing the matrix H"))?;
    if h.rows != h.cols {
        return Err(Error::msg(format!("H must be square, got {}×{}", h.rows, h.cols)));
    }
    let n = h.rows;
    let f = opt_mat(&a, 1)?.map(|m| m.data).unwrap_or_else(|| vec![0.0; n].into());
    if f.len() != n {
        return Err(Error::msg(format!("f has {} values but H is {n}×{n}", f.len())));
    }
    // symmetrize, as MATLAB does
    let mut hs = h.clone();
    for j in 0..n {
        for i in 0..n {
            hs.set(i, j, 0.5 * (h.get(i, j) + h.get(j, i)));
        }
    }
    let p = read_problem(&a, 2, n)?;
    let x0 = opt_mat(&a, 8)?;
    if let Some(x0) = &x0 {
        if x0.numel() != n {
            return Err(Error::msg(format!("x0 has {} values but there are {n} variables", x0.numel())));
        }
    }
    let opts = read_opts(a.get(9), "quadprog", n)?;
    if (0..n).any(|i| p.lb[i] > p.ub[i]) {
        let s = empty_solution(&p, -2);
        return Ok(lp_outputs(it, &opts, "quadprog", &p, s, |_| 0.0, "active-set"));
    }
    let max_iter = opts.max_iter.max(10 * (n + p.a.rows + p.aeq.rows));
    let s = active_set(&hs, &f, &p, x0.as_ref().map(|m| m.data.as_slice()), max_iter);
    let hh = hs.clone();
    let ff = f.clone();
    let mut v = lp_outputs(it, &opts, "quadprog", &p, s, move |x| 0.5 * dot(x, &mv(&hh, x)) + dot(&ff, x), "active-set");
    // MATLAB's quadprog output also has firstorderopt
    if let (Value::Struct(o), Value::Num(xm)) = (&v[3], &v[0]) {
        if !xm.is_empty() {
            let mut o = (**o).clone();
            let lam = &v[4];
            let get = |k: &str| match lam {
                Value::Struct(l) => l.get(0, k).and_then(|v| v.to_matrix().ok()).map(|m| m.data).unwrap_or_default(),
                _ => vec![].into(),
            };
            let mut g: Vec<f64> = mv(&hs, &xm.data).iter().zip(&f).map(|(a, b)| a + b).collect();
            for (gi, v) in g.iter_mut().zip(mtv(&p.a, &get("ineqlin"))) {
                *gi += v;
            }
            for (gi, v) in g.iter_mut().zip(mtv(&p.aeq, &get("eqlin"))) {
                *gi += v;
            }
            let (lo, up) = (get("lower"), get("upper"));
            for j in 0..n {
                g[j] += up[j] - lo[j];
            }
            o.set(0, "firstorderopt", scalar(norm_inf(&g)));
            v[3] = crate::containers::struct_val(o);
        }
    }
    Ok(v)
}
