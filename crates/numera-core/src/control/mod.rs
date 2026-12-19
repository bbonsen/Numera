//! Control systems toolbox: LTI model values (`tf`, `zpk`, `ss`), their
//! arithmetic, time and frequency responses, and controller design.
//!
//! Complex numbers are not a value type yet, so poles, zeros and other complex
//! results come back as a real column when they are all real, and as
//! `[re im]` columns otherwise. Functions that take poles (`zpk`, `place`)
//! accept the same two forms.

pub mod analysis;
pub mod design;
pub mod la;
pub mod lti;
pub mod poly;

pub use lti::{Kind, Lti, Model};

use crate::ast::BinOp;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Figure, PlotKind, Series};
use crate::value::Value;
use analysis::FreqResp;
use std::rc::Rc;

// ------------------------------------------------------------ value helpers

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn sys_val(g: Lti) -> Value {
    Value::Sys(Rc::new(g))
}

fn not_a_system(i: usize) -> Error {
    Error::msg(format!("argument {} must be a system", i + 1)).hint("make one with tf(num, den), zpk(z, p, k) or ss(A, B, C, D)")
}

/// A system argument; plain numbers become static gains.
fn sys_arg(a: &[Value], i: usize) -> Result<Lti> {
    match arg(a, i)? {
        Value::Sys(s) => Ok((**s).clone()),
        Value::Num(m) | Value::Bool(m) => gain_of(m, 0.0),
        _ => Err(not_a_system(i)),
    }
}

fn gain_of(m: &Matrix, ts: f64) -> Result<Lti> {
    if m.is_scalar() {
        Ok(Lti::gain(m.data[0], ts))
    } else {
        Lti::ss(Matrix::zeros(0, 0), Matrix::zeros(0, m.cols), Matrix::zeros(m.rows, 0), m.clone(), ts)
    }
}

fn opt_str(a: &[Value], i: usize) -> Option<String> {
    match a.get(i) {
        Some(Value::Str(s)) => Some(s.to_lowercase()),
        _ => None,
    }
}

fn ts_arg(a: &[Value], i: usize) -> Result<f64> {
    match a.get(i) {
        None => Ok(0.0),
        Some(v) => {
            let ts = v.as_scalar().map_err(|_| Error::msg("the sample time must be a number"))?;
            if ts < 0.0 || !ts.is_finite() {
                return Err(Error::msg("the sample time must be positive (or 0 for continuous time)"));
            }
            Ok(ts)
        }
    }
}

/// Roots given as a real vector, or as `[re im]` rows (n×2, n ≥ 2).
fn roots_arg(m: &Matrix) -> Vec<(f64, f64)> {
    if m.cols == 2 && m.rows >= 2 {
        (0..m.rows).map(|r| (m.get(r, 0), m.get(r, 1))).collect()
    } else {
        m.data.iter().map(|&x| (x, 0.0)).collect()
    }
}

/// A real column if every value is real, else `[re im]` columns.
/// Sorted by descending real part (then imaginary part) for a stable order.
fn roots_out(v: &[(f64, f64)]) -> Matrix {
    let mut v = v.to_vec();
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
    if poly::all_real(&v) {
        return Matrix::col_vec(v.iter().map(|r| r.0).collect());
    }
    let mut m = Matrix::zeros(v.len(), 2);
    for (i, r) in v.iter().enumerate() {
        m.set(i, 0, r.0);
        m.set(i, 1, r.1);
    }
    m
}

fn num(m: Matrix) -> Value {
    Value::Num(m)
}

fn col(v: Vec<f64>) -> Value {
    Value::Num(Matrix::col_vec(v))
}

// ------------------------------------------------------------ operators

/// Operators on systems: `*` (series), `+`/`-` (parallel), `/` and `\`
/// (with the inverse), `^` (repeated series) and unary minus. Returns `None`
/// when neither operand is a system.
pub fn binary(op: BinOp, a: &Value, b: &Value) -> Option<Result<Value>> {
    if !matches!(a, Value::Sys(_)) && !matches!(b, Value::Sys(_)) {
        return None;
    }
    Some(binary_sys(op, a, b))
}

fn operand(v: &Value, other: &Value, op: BinOp, left: bool) -> Result<Lti> {
    match v {
        Value::Sys(s) => Ok((**s).clone()),
        Value::Num(m) | Value::Bool(m) => {
            let Value::Sys(o) = other else { unreachable!() };
            let (p, mi) = o.io();
            if m.is_scalar() && !o.is_siso() {
                let k = m.data[0];
                // conform a scalar to the other system's shape
                let d = match op {
                    BinOp::Add | BinOp::Sub => Matrix::filled(p, mi, k),
                    _ => Matrix::eye(if left { p } else { mi }, if left { p } else { mi }).map(|x| x * k),
                };
                return gain_of(&d, o.ts);
            }
            gain_of(m, o.ts)
        }
        _ => Err(Error::msg(format!("cannot combine a system with a {}", v.type_name()))),
    }
}

fn binary_sys(op: BinOp, a: &Value, b: &Value) -> Result<Value> {
    use lti::{inverse, parallel, series};
    if let (BinOp::MatPow | BinOp::ElPow, Value::Sys(g)) = (op, a) {
        let k = b.as_scalar().ok().filter(|k| k.fract() == 0.0 && k.abs() <= 64.0).ok_or_else(|| {
            Error::msg("a system can only be raised to a whole-number power").hint("e.g. G^2 or G^-1")
        })?;
        let base = if k < 0.0 { inverse(g)? } else { (**g).clone() };
        let mut out = gain_of(&Matrix::eye(g.io().0, g.io().1), g.ts)?.to_kind(g.kind())?;
        if g.is_siso() {
            out = Lti::gain(1.0, g.ts).to_kind(g.kind())?;
        }
        for _ in 0..k.abs() as usize {
            out = series(&out, &base)?;
        }
        return Ok(sys_val(out));
    }
    if let (BinOp::Eq | BinOp::Ne, Value::Sys(x), Value::Sys(y)) = (op, a, b) {
        return Ok(Value::boolean((x == y) == (op == BinOp::Eq)));
    }
    let ga = operand(a, b, op, true)?;
    let gb = operand(b, a, op, false)?;
    let out = match op {
        BinOp::MatMul | BinOp::ElMul => series(&gb, &ga)?,
        BinOp::Add => parallel(&ga, &gb, 1.0)?,
        BinOp::Sub => parallel(&ga, &gb, -1.0)?,
        BinOp::MatDiv | BinOp::ElDiv => series(&inverse(&gb)?, &ga)?,
        BinOp::MatLDiv | BinOp::ElLDiv => series(&gb, &inverse(&ga)?)?,
        _ => {
            return Err(Error::msg("this operator does not work on systems")
                .hint("systems support *, /, +, -, ^ and the functions series, parallel and feedback"))
        }
    };
    Ok(sys_val(out))
}

// ------------------------------------------------------------ plotting helpers

fn split_systems(a: &[Value]) -> Result<(Vec<Lti>, &[Value])> {
    let n = a.iter().take_while(|v| matches!(v, Value::Sys(_))).count();
    if n == 0 {
        return Err(not_a_system(0));
    }
    Ok((a[..n].iter().map(|v| if let Value::Sys(s) = v { (**s).clone() } else { unreachable!() }).collect(), &a[n..]))
}

fn label(gs: &[Lti], i: usize) -> Option<String> {
    (gs.len() > 1).then(|| format!("system {}", i + 1))
}

fn axes(title: &str, xlabel: &str, ylabel: &str) -> Figure {
    Figure { title: Some(title.into()), xlabel: Some(xlabel.into()), ylabel: Some(ylabel.into()), grid: true, ..Default::default() }
}

#[derive(Clone, Copy)]
enum Resp {
    Step,
    Impulse,
}

fn time_response(it: &mut Interpreter, a: Vec<Value>, nargout: usize, which: Resp) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a)?;
    let mut spec = rest.first().map(|v| v.to_matrix()).transpose()?;
    let run = |g: &Lti, t: &[f64]| match which {
        Resp::Step => analysis::step(g, t),
        Resp::Impulse => analysis::impulse(g, t),
    };
    if nargout > 0 {
        let g = &gs[0];
        let t = analysis::time_vector(g, spec.as_ref())?;
        let y = run(g, &t)?;
        return Ok(vec![num(y), col(t)]);
    }
    if spec.is_none() && gs.len() > 1 {
        let tf = gs.iter().map(analysis::default_tfinal).collect::<Result<Vec<_>>>()?.into_iter().fold(0.0, f64::max);
        spec = Some(Matrix::scalar(tf));
    }
    let title = match which {
        Resp::Step => "Step response",
        Resp::Impulse => "Impulse response",
    };
    let mut fig = axes(title, "time [s]", "amplitude");
    for (i, g) in gs.iter().enumerate() {
        let t = analysis::time_vector(g, spec.as_ref())?;
        let y = run(g, &t)?;
        let kind = if g.is_discrete() { PlotKind::Stairs } else { PlotKind::Line };
        for j in 0..y.cols {
            let lbl = match (label(&gs, i), y.cols > 1) {
                (Some(l), true) => Some(format!("{l}, y{}", j + 1)),
                (Some(l), false) => Some(l),
                (None, true) => Some(format!("y{}", j + 1)),
                (None, false) => None,
            };
            fig.series.push(Series { x: t.clone(), y: (0..y.rows).map(|r| y.get(r, j)).collect(), label: lbl, kind });
        }
    }
    it.figures.push(fig);
    Ok(vec![])
}

fn lsim(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = match arg(&a, 0)? {
        Value::Sys(s) => (**s).clone(),
        _ => return Err(not_a_system(0)),
    };
    let u = arg(&a, 1)?.to_matrix()?;
    let t = arg(&a, 2).map_err(|_| Error::msg("lsim needs a time vector: lsim(sys, u, t)"))?.to_matrix()?;
    if t.numel() < 2 {
        return Err(Error::msg("lsim needs a time vector with at least two points").hint("e.g. t = 0:0.01:5"));
    }
    let t = analysis::time_vector(&g, Some(&t))?;
    let m = g.io().1;
    let n = t.len();
    let u = if u.rows == n && u.cols == m {
        u
    } else if u.cols == n && u.rows == m {
        u.transpose()
    } else {
        return Err(Error::msg(format!("the input u must have one value per time point ({n}) for each of the {m} inputs, got {}×{}", u.rows, u.cols)));
    };
    let x0 = match a.get(3) {
        Some(v) => Some(v.to_matrix()?.data),
        None => None,
    };
    let y = analysis::simulate(&g, &u, &t, x0.as_deref())?;
    if nargout > 0 {
        return Ok(vec![num(y), col(t)]);
    }
    let mut fig = axes("Linear simulation", "time [s]", "amplitude");
    let kind = if g.is_discrete() { PlotKind::Stairs } else { PlotKind::Line };
    for j in 0..y.cols {
        let lbl = if y.cols > 1 { format!("y{}", j + 1) } else { "output".into() };
        fig.series.push(Series { x: t.clone(), y: (0..n).map(|r| y.get(r, j)).collect(), label: Some(lbl), kind });
    }
    for j in 0..m {
        let lbl = if m > 1 { format!("u{}", j + 1) } else { "input".into() };
        fig.series.push(Series { x: t.clone(), y: (0..n).map(|r| u.get(r, j)).collect(), label: Some(lbl), kind });
    }
    it.figures.push(fig);
    Ok(vec![])
}

fn freq_vector(gs: &[&Lti], spec: Option<&Value>) -> Result<Vec<f64>> {
    match spec {
        None => analysis::freq_grid(gs, 80),
        Some(v) => {
            let m = v.to_matrix()?;
            if m.data.iter().any(|w| *w <= 0.0 || !w.is_finite()) {
                return Err(Error::msg("frequencies must be positive (rad/s)"));
            }
            if m.numel() == 2 {
                let (lo, hi) = (m.data[0].log10(), m.data[1].log10());
                return Ok(analysis::logspace(lo, hi, ((hi - lo).abs() * 80.0).max(200.0) as usize));
            }
            Ok(m.data)
        }
    }
}

fn bode_figure() -> (Figure, Figure) {
    let mut mag = axes("", "", "magnitude [dB]");
    mag.title = None;
    mag.xlog = true;
    let mut ph = axes("", "frequency [rad/s]", "phase [deg]");
    ph.title = None;
    ph.xlog = true;
    (mag, ph)
}

fn bode(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let (mag, ph) = FreqResp::new(&gs[0])?.bode(&w);
        return Ok(vec![col(mag), col(ph), col(w)]);
    }
    let (mut mp, mut pp) = bode_figure();
    for (i, g) in gs.iter().enumerate() {
        let w = clip_nyquist(g, &w);
        let (mag, ph) = FreqResp::new(g)?.bode(&w);
        mp.series.push(Series { x: w.clone(), y: mag.iter().map(|m| 20.0 * m.log10()).collect(), label: label(&gs, i), kind: PlotKind::Line });
        pp.series.push(Series { x: w, y: ph, label: None, kind: PlotKind::Line });
    }
    it.figures.push(Figure { title: Some("Bode diagram".into()), panels: vec![mp, pp], ..Default::default() });
    Ok(vec![])
}

/// Drop frequencies above the Nyquist frequency of a discrete system.
fn clip_nyquist(g: &Lti, w: &[f64]) -> Vec<f64> {
    if g.is_discrete() {
        let wn = std::f64::consts::PI / g.ts * (1.0 + 1e-12);
        w.iter().copied().filter(|x| *x <= wn).collect()
    } else {
        w.to_vec()
    }
}

fn margin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let m = analysis::margins(&g)?;
    if nargout > 0 {
        return Ok(vec![Value::scalar(m.gm), Value::scalar(m.pm), Value::scalar(m.wcg), Value::scalar(m.wcp)]);
    }
    let w = analysis::freq_grid(&[&g], 80)?;
    let w = clip_nyquist(&g, &w);
    let fr = FreqResp::new(&g)?;
    let (mag, ph) = fr.bode(&w);
    let (mut mp, mut pp) = bode_figure();
    mp.series.push(Series { x: w.clone(), y: mag.iter().map(|m| 20.0 * m.log10()).collect(), label: None, kind: PlotKind::Line });
    pp.series.push(Series { x: w.clone(), y: ph.clone(), label: None, kind: PlotKind::Line });
    if m.wcp.is_finite() {
        // the phase marker sits on the plotted (unwrapped) curve
        let i = w.iter().position(|x| *x >= m.wcp).unwrap_or(w.len() - 1);
        mp.series.push(Series { x: vec![m.wcp], y: vec![0.0], label: None, kind: PlotKind::Cross });
        pp.series.push(Series { x: vec![m.wcp], y: vec![ph[i]], label: None, kind: PlotKind::Cross });
    }
    if m.wcg.is_finite() {
        let i = w.iter().position(|x| *x >= m.wcg).unwrap_or(w.len() - 1);
        mp.series.push(Series { x: vec![m.wcg], y: vec![-20.0 * m.gm.log10()], label: None, kind: PlotKind::Cross });
        pp.series.push(Series { x: vec![m.wcg], y: vec![ph[i]], label: None, kind: PlotKind::Cross });
    }
    let f = lti::fmt_c;
    let r = |x: f64| f((x * 1000.0).round() / 1000.0);
    let gm = if m.gm.is_finite() { format!("Gm = {} dB (at {} rad/s)", r(20.0 * m.gm.log10()), r(m.wcg)) } else { "Gm = Inf".into() };
    let pm = if m.pm.is_finite() { format!("Pm = {} deg (at {} rad/s)", r(m.pm), r(m.wcp)) } else { "Pm = Inf".into() };
    it.figures.push(Figure { title: Some(format!("{gm}, {pm}")), panels: vec![mp, pp], ..Default::default() });
    Ok(vec![])
}

fn nyquist(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let fr = FreqResp::new(&gs[0])?;
        let w = clip_nyquist(&gs[0], &w);
        let g: Vec<poly::C> = w.iter().map(|&x| fr.complex(x)).collect();
        return Ok(vec![col(g.iter().map(|c| c.re).collect()), col(g.iter().map(|c| c.im).collect()), col(w)]);
    }
    let mut fig = axes("Nyquist diagram", "real axis", "imaginary axis");
    for (i, g) in gs.iter().enumerate() {
        let fr = FreqResp::new(g)?;
        let w = clip_nyquist(g, &w);
        let pts: Vec<poly::C> = w.iter().map(|&x| fr.complex(x)).filter(|c| c.re.is_finite() && c.im.is_finite()).collect();
        let lbl = label(&gs, i);
        // negative frequencies (mirror image) first, then positive
        let mut x: Vec<f64> = pts.iter().rev().map(|c| c.re).collect();
        let mut y: Vec<f64> = pts.iter().rev().map(|c| -c.im).collect();
        x.push(f64::NAN);
        y.push(f64::NAN);
        x.extend(pts.iter().map(|c| c.re));
        y.extend(pts.iter().map(|c| c.im));
        fig.series.push(Series { x, y, label: lbl, kind: PlotKind::Line });
    }
    fig.series.push(Series { x: vec![-1.0], y: vec![0.0], label: Some("-1".into()), kind: PlotKind::Cross });
    it.figures.push(fig);
    Ok(vec![])
}

fn rlocus(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let ks = match a.get(1) {
        Some(v) => v.to_matrix()?.data,
        None => analysis::rlocus_gains(&g)?,
    };
    let (re, im) = analysis::rlocus(&g, &ks)?;
    if nargout > 0 {
        return Ok(vec![num(re), num(im), Value::Num(Matrix::row_vec(ks))]);
    }
    let mut fig = axes("Root locus", "real axis", "imaginary axis");
    for i in 0..re.rows {
        let x: Vec<f64> = (0..re.cols).map(|j| re.get(i, j)).collect();
        let y: Vec<f64> = (0..re.cols).map(|j| im.get(i, j)).collect();
        fig.series.push(Series { x, y, label: None, kind: PlotKind::Line });
    }
    let p = g.poles()?;
    let z = g.zeros()?;
    fig.series.push(Series { x: p.iter().map(|r| r.0).collect(), y: p.iter().map(|r| r.1).collect(), label: Some("poles".into()), kind: PlotKind::Cross });
    if !z.is_empty() {
        fig.series.push(Series { x: z.iter().map(|r| r.0).collect(), y: z.iter().map(|r| r.1).collect(), label: Some("zeros".into()), kind: PlotKind::Scatter });
    }
    it.figures.push(fig);
    Ok(vec![])
}

fn stepinfo(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    g.require_siso("stepinfo")?;
    if !analysis::is_stable(&g)? {
        return Err(Error::msg("stepinfo needs a stable system: this one's step response does not settle"));
    }
    let tf = analysis::default_tfinal(&g)? * 2.0;
    let t = analysis::time_vector(&g, Some(&Matrix::scalar(tf)))?;
    let y = analysis::step(&g, &t)?;
    let yf = g.dcgain()?.data[0];
    let info = analysis::step_info(&y.data, &t, yf);
    if nargout > 0 {
        return Ok(info.iter().map(|v| Value::scalar(*v)).collect());
    }
    let f = |x: f64| lti::fmt_c(x);
    it.print(&format!(
        "  Overshoot:     {} %\n  Rise time:     {} s\n  Settling time: {} s\n  Peak:          {}\n  Peak time:     {} s\n  Final value:   {}\n",
        f(info[0]), f(info[1]), f(info[2]), f(info[3]), f(info[4]), f(info[5])
    ));
    Ok(vec![])
}

/// `(A, B)` from `f(A, B, ...)` or `f(sys, ...)`; returns the index of the next argument.
fn ab_args(a: &[Value], second: char) -> Result<(Matrix, Matrix, usize, f64)> {
    if let Some(Value::Sys(s)) = a.first() {
        let (sa, sb, sc, _) = s.ss_data()?;
        return Ok((sa, if second == 'B' { sb } else { sc }, 1, s.ts));
    }
    Ok((arg(a, 0)?.to_matrix()?, arg(a, 1)?.to_matrix()?, 2, 0.0))
}

fn lqr_impl(a: &[Value], nargout: usize, discrete: bool) -> Result<Vec<Value>> {
    let (am, bm, next, ts) = ab_args(a, 'B')?;
    let q = arg(a, next)?.to_matrix()?;
    let r = arg(a, next + 1)?.to_matrix()?;
    let (k, x) = if discrete || ts > 0.0 { design::dlqr(&am, &bm, &q, &r)? } else { design::lqr(&am, &bm, &q, &r)? };
    let mut out = vec![num(k.clone()), num(x)];
    if nargout >= 3 {
        let cl = la::sub(&am, &la::mm(&bm, &k)?);
        out.push(num(roots_out(&la::eigs(&cl)?)));
    }
    Ok(out)
}

// ------------------------------------------------------------ registration

pub fn register(it: &mut Interpreter) {
    it.register(
        "tf",
        "G = tf(num, den) — transfer function from coefficient vectors (highest power first); tf(num, den, Ts) — discrete.\n  s = tf(\"s\") lets you write G = (s + 2) / (s^2 + 3*s + 2); z = tf(\"z\", Ts) for discrete time.\n  tf(sys) converts a zpk or ss model.",
        |_, a, _| {
            if let Some(v) = opt_str(&a, 0) {
                let ts = ts_arg(&a, 1)?;
                return match v.as_str() {
                    "s" if ts == 0.0 => Ok(vec![sys_val(Lti::tf(&[1.0, 0.0], &[1.0], 0.0)?)]),
                    "z" if ts > 0.0 => Ok(vec![sys_val(Lti::tf(&[1.0, 0.0], &[1.0], ts)?)]),
                    "z" => Err(Error::msg("tf(\"z\") needs a sample time").hint("e.g. z = tf(\"z\", 0.1)")),
                    _ => Err(Error::msg("use tf(\"s\") or tf(\"z\", Ts)")),
                };
            }
            match (arg(&a, 0)?, a.len()) {
                (Value::Sys(s), _) => Ok(vec![sys_val(s.to_kind(Kind::Tf)?)]),
                (v, 1) => Ok(vec![sys_val(Lti::gain(v.as_scalar()?, 0.0))]),
                (v, _) => {
                    let n = v.to_matrix()?;
                    let d = arg(&a, 1)?.to_matrix()?;
                    if !(n.is_vector() || n.is_empty()) || !d.is_vector() {
                        return Err(Error::msg("tf takes coefficient vectors").hint("e.g. tf([1 2], [1 3 2]); for matrices use ss"));
                    }
                    Ok(vec![sys_val(Lti::tf(&n.data, &d.data, ts_arg(&a, 2)?)?)])
                }
            }
        },
    );
    it.register(
        "zpk",
        "G = zpk(z, p, k) — zero-pole-gain model; zpk(z, p, k, Ts) — discrete.\n  Complex zeros/poles as [re im] rows, e.g. zpk([], [-1 2; -1 -2], 5). zpk(sys) converts; zpk(\"s\") gives s.",
        |_, a, _| {
            if let Some(v) = opt_str(&a, 0) {
                let ts = ts_arg(&a, 1)?;
                if (v == "s" && ts == 0.0) || (v == "z" && ts > 0.0) {
                    return Ok(vec![sys_val(Lti::zpk(vec![(0.0, 0.0)], vec![], 1.0, ts)?)]);
                }
                return Err(Error::msg("use zpk(\"s\") or zpk(\"z\", Ts)"));
            }
            if let Value::Sys(s) = arg(&a, 0)? {
                return Ok(vec![sys_val(s.to_kind(Kind::Zpk)?)]);
            }
            let z = roots_arg(&arg(&a, 0)?.to_matrix()?);
            let p = roots_arg(&arg(&a, 1)?.to_matrix()?);
            let k = match a.get(2) {
                Some(v) => v.as_scalar()?,
                None => 1.0,
            };
            Ok(vec![sys_val(Lti::zpk(z, p, k, ts_arg(&a, 3)?)?)])
        },
    );
    it.register(
        "ss",
        "sys = ss(A, B, C, D) — state-space model x' = Ax + Bu, y = Cx + Du; ss(A, B, C, D, Ts) — discrete.\n  ss(sys) converts a tf or zpk model (controllable canonical form); ss(D) is a static gain.",
        |_, a, _| {
            if let Value::Sys(s) = arg(&a, 0)? {
                return Ok(vec![sys_val(s.to_kind(Kind::Ss)?)]);
            }
            if a.len() == 1 {
                return Ok(vec![sys_val(gain_of(&a[0].to_matrix()?, 0.0)?.to_kind(Kind::Ss)?)]);
            }
            let m = |i: usize| -> Result<Matrix> {
                arg(&a, i).map_err(|_| Error::msg("ss needs A, B, C and D").hint("e.g. ss(A, B, C, 0)"))?.to_matrix()
            };
            Ok(vec![sys_val(Lti::ss(m(0)?, m(1)?, m(2)?, m(3)?, ts_arg(&a, 4)?)?)])
        },
    );
    it.register("tfdata", "[num, den] = tfdata(sys) — transfer function coefficients (den is monic)", |_, a, _| {
        let (n, d) = sys_arg(&a, 0)?.tf_data()?;
        Ok(vec![Value::Num(Matrix::row_vec(n)), Value::Num(Matrix::row_vec(d))])
    });
    it.register("zpkdata", "[z, p, k] = zpkdata(sys) — zeros, poles and gain (complex values as [re im] columns)", |_, a, _| {
        let (z, p, k) = sys_arg(&a, 0)?.zpk_data()?;
        Ok(vec![num(roots_out(&z)), num(roots_out(&p)), Value::scalar(k)])
    });
    it.register("ssdata", "[A, B, C, D] = ssdata(sys) — state-space matrices", |_, a, _| {
        let (am, b, c, d) = sys_arg(&a, 0)?.ss_data()?;
        Ok(vec![num(am), num(b), num(c), num(d)])
    });

    it.register("series", "series(G1, G2) — G2 after G1 (the same as G2 * G1)", |_, a, _| {
        Ok(vec![sys_val(lti::series(&sys_arg(&a, 0)?, &sys_arg(&a, 1)?)?)])
    });
    it.register("parallel", "parallel(G1, G2) — G1 + G2", |_, a, _| {
        Ok(vec![sys_val(lti::parallel(&sys_arg(&a, 0)?, &sys_arg(&a, 1)?, 1.0)?)])
    });
    it.register(
        "feedback",
        "feedback(G, H) — closed loop G / (1 + G H) (negative feedback); feedback(G, H, +1) for positive feedback",
        |_, a, _| {
            let sign = match a.get(2) {
                Some(v) => {
                    let s = v.as_scalar()?;
                    if s != 1.0 && s != -1.0 {
                        return Err(Error::msg("the feedback sign must be -1 (negative) or +1 (positive)"));
                    }
                    s
                }
                None => -1.0,
            };
            Ok(vec![sys_val(lti::feedback(&sys_arg(&a, 0)?, &sys_arg(&a, 1)?, sign)?)])
        },
    );
    it.register(
        "minreal",
        "minreal(sys) — cancel matching pole/zero pairs; minreal(sys, tol) sets the relative tolerance (default 1e-6)",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let tol = match a.get(1) {
                Some(v) => v.as_scalar()?,
                None => 1e-6,
            };
            let (mut z, mut p, k) = g.zpk_data()?;
            let mut i = 0;
            while i < z.len() {
                let zi = z[i];
                let near = |q: &(f64, f64)| (q.0 - zi.0).hypot(q.1 - zi.1) <= tol * zi.0.hypot(zi.1).max(1.0);
                if let Some(j) = p.iter().position(near) {
                    p.remove(j);
                    z.remove(i);
                } else {
                    i += 1;
                }
            }
            Ok(vec![sys_val(Lti::zpk(z, p, k, g.ts)?.to_kind(g.kind())?)])
        },
    );

    it.register("pole", "pole(sys) — poles (a column if all real, else [re im] columns)", |_, a, _| {
        Ok(vec![num(roots_out(&sys_arg(&a, 0)?.poles()?))])
    });
    it.register("zero", "zero(sys) — zeros of a SISO system (a column if all real, else [re im] columns)", |_, a, _| {
        Ok(vec![num(roots_out(&sys_arg(&a, 0)?.zeros()?))])
    });
    it.register("dcgain", "dcgain(sys) — steady-state gain G(0) (G(1) in discrete time)", |_, a, _| {
        Ok(vec![num(sys_arg(&a, 0)?.dcgain()?)])
    });
    it.register("isstable", "isstable(sys) — true if every pole is in the open left half plane (inside the unit circle if discrete)", |_, a, _| {
        Ok(vec![Value::boolean(analysis::is_stable(&sys_arg(&a, 0)?)?)])
    });
    it.register(
        "c2d",
        "c2d(sys, Ts) — discretize with a zero-order hold; c2d(sys, Ts, \"tustin\") — bilinear (Tustin) transform",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let ts = arg(&a, 1)?.as_scalar()?;
            let method = opt_str(&a, 2).unwrap_or_else(|| "zoh".into());
            Ok(vec![sys_val(lti::c2d(&g, ts, &method)?)])
        },
    );
    it.register("d2c", "d2c(sys) — continuous equivalent of a discrete system (zero-order hold); d2c(sys, \"tustin\")", |_, a, _| {
        let g = sys_arg(&a, 0)?;
        let method = opt_str(&a, 1).unwrap_or_else(|| "zoh".into());
        Ok(vec![sys_val(lti::d2c(&g, &method)?)])
    });

    it.register(
        "step",
        "step(sys) — plot the step response; step(sys, Tfinal) or step(sys, t); step(G1, G2) overlays.\n  [y, t] = step(sys) returns the response instead (one column per output).",
        |it, a, n| time_response(it, a, n, Resp::Step),
    );
    it.register(
        "impulse",
        "impulse(sys) — plot the impulse response; same forms as step. [y, t] = impulse(sys) returns it.\n  For a discrete system this is the response to a unit pulse at k = 0.",
        |it, a, n| time_response(it, a, n, Resp::Impulse),
    );
    it.register(
        "lsim",
        "lsim(sys, u, t) — simulate the response to input u at evenly spaced times t (zero-order hold);\n  lsim(sys, u, t, x0) from initial state x0. [y, t] = lsim(...) returns it instead of plotting.",
        lsim,
    );
    it.register(
        "stepinfo",
        "stepinfo(sys) — print overshoot, rise time (10–90 %), settling time (2 %), peak and final value;\n  [os, tr, ts, peak, tpeak, yfinal] = stepinfo(sys) returns them",
        stepinfo,
    );
    it.register(
        "bode",
        "bode(sys) — Bode diagram (magnitude in dB and phase); bode(sys, [wmin wmax]) or bode(sys, w); bode(G1, G2) overlays.\n  [mag, phase, w] = bode(sys) returns |G| (absolute), phase in degrees and w in rad/s.",
        bode,
    );
    it.register(
        "nyquist",
        "nyquist(sys) — Nyquist diagram; [re, im, w] = nyquist(sys) returns G(jw) for w > 0",
        nyquist,
    );
    it.register(
        "margin",
        "margin(sys) — Bode diagram with the stability margins; [Gm, Pm, Wcg, Wcp] = margin(sys) returns\n  the gain margin (absolute; 20*log10(Gm) in dB), phase margin (deg) and their crossover frequencies (rad/s)",
        margin,
    );
    it.register(
        "rlocus",
        "rlocus(sys) — root locus of the loop sys under gain k (closed-loop poles of 1 + k·sys);\n  rlocus(sys, k) for chosen gains; [re, im, k] = rlocus(sys) returns the pole paths (one row per branch)",
        rlocus,
    );

    it.register(
        "lqr",
        "[K, S, e] = lqr(A, B, Q, R) — linear-quadratic regulator: u = -K x minimizes ∫ x'Qx + u'Ru dt.\n  S solves the Riccati equation, e are the closed-loop poles. lqr(sys, Q, R) also works (discrete sys → dlqr).",
        |_, a, n| lqr_impl(&a, n, false),
    );
    it.register("dlqr", "[K, S, e] = dlqr(A, B, Q, R) — discrete-time LQR: u[k] = -K x[k] minimizes Σ x'Qx + u'Ru", |_, a, n| {
        lqr_impl(&a, n, true)
    });
    it.register("care", "X = care(A, B, Q, R) — stabilizing solution of A'X + XA - XBR⁻¹B'X + Q = 0", |_, a, _| {
        let m = |i| arg(&a, i).and_then(|v| v.to_matrix());
        Ok(vec![num(design::care(&m(0)?, &m(1)?, &m(2)?, &m(3)?)?)])
    });
    it.register("dare", "X = dare(A, B, Q, R) — stabilizing solution of X = A'XA - A'XB(R + B'XB)⁻¹B'XA + Q", |_, a, _| {
        let m = |i| arg(&a, i).and_then(|v| v.to_matrix());
        Ok(vec![num(design::dare(&m(0)?, &m(1)?, &m(2)?, &m(3)?)?)])
    });
    it.register("lyap", "X = lyap(A, Q) — solves A X + X A' + Q = 0", |_, a, _| {
        let am = arg(&a, 0)?.to_matrix()?;
        let q = arg(&a, 1)?.to_matrix()?;
        if am.rows != am.cols || q.rows != am.rows || q.cols != am.cols {
            return Err(Error::msg("lyap needs square A and Q of the same size"));
        }
        Ok(vec![num(la::lyap(&am, &q)?)])
    });
    it.register(
        "place",
        "K = place(A, B, p) — state feedback u = -K x giving eig(A - B K) = p.\n  Complex poles as [re im] rows, e.g. place(A, B, [-1 1; -1 -1]). Works for several inputs too.",
        |_, a, _| {
            let (am, bm, next, _) = ab_args(&a, 'B')?;
            let p = roots_arg(&arg(&a, next)?.to_matrix()?);
            Ok(vec![num(design::place(&am, &bm, &p)?)])
        },
    );
    it.register("acker", "K = acker(A, b, p) — Ackermann's formula for single-input pole placement", |_, a, _| {
        let (am, bm, next, _) = ab_args(&a, 'B')?;
        if bm.cols != 1 {
            return Err(Error::msg("acker is for single-input systems").hint("use place(A, B, p) for several inputs"));
        }
        let p = roots_arg(&arg(&a, next)?.to_matrix()?);
        Ok(vec![num(design::place(&am, &bm, &p)?)])
    });
    it.register("ctrb", "ctrb(A, B) or ctrb(sys) — controllability matrix [B AB A²B …]", |_, a, _| {
        let (am, bm, _, _) = ab_args(&a, 'B')?;
        Ok(vec![num(design::ctrb(&am, &bm)?)])
    });
    it.register("obsv", "obsv(A, C) or obsv(sys) — observability matrix [C; CA; CA²; …]", |_, a, _| {
        let (am, cm, _, _) = ab_args(&a, 'C')?;
        Ok(vec![num(design::obsv(&am, &cm)?)])
    });
}
