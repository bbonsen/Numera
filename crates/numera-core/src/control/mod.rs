//! Control systems toolbox: LTI model values (`tf`, `zpk`, `ss`), their
//! arithmetic, time and frequency responses, and controller design.
//!
//! Poles, zeros and other roots come back as a column, complex where needed.
//! Functions that take poles (`zpk`, `place`) accept a real or complex vector, and
//! also `[re im]` rows (n×2) as written before complex numbers existed.

pub mod analysis;
pub mod delay;
pub mod design;
pub mod iddata;
pub mod idpredict;
pub mod ident;
pub mod la;
pub mod lti;
pub mod frd;
pub mod disk;
pub mod mu;
pub mod musyn;
pub mod noise;
pub mod pid;
pub mod poly;
pub mod polyest;
pub mod reduce;
pub mod riccati;
pub mod robust;
pub mod uncertain;
pub mod ufrd;
pub mod recursive;
pub mod nlarx;

pub use lti::{Kind, Lti, Model};

use crate::arity::at_most;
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
    if m.is_empty() {
        return Err(Error::msg("an empty matrix is not a system"));
    }
    Ok(Lti::gain_matrix(m, ts))
}

/// An optional method name: text, or an error for anything else.
fn method_str(a: &[Value], i: usize) -> Result<Option<String>> {
    match a.get(i) {
        Some(Value::Str(_)) | None => Ok(opt_str(a, i)),
        Some(_) => Err(Error::msg(format!("argument {} must be a name in quotes", i + 1))),
    }
}
/// The method and prewarp frequency of c2d: a name, "prewarp" and a frequency, or c2dOptions.
fn c2d_method(a: &[Value]) -> Result<(String, f64)> {
    match a.get(2) {
        None => Ok(("zoh".into(), 0.0)),
        Some(Value::Struct(st)) => {
            let method = st.get(0, "Method").and_then(|v| v.text().map(|t| t.to_lowercase())).unwrap_or_else(|| "zoh".into());
            let prewarp = match st.get(0, "PrewarpFrequency") {
                Some(v) => v.as_scalar()?,
                None => 0.0,
            };
            Ok((method, prewarp))
        }
        Some(v) => {
            let name = v.text().ok_or_else(|| Error::msg("argument 3 must be a method name in quotes or c2dOptions(...)"))?.to_lowercase();
            if name == "prewarp" {
                let wc = arg(a, 3).map_err(|_| Error::msg("give the prewarp frequency: c2d(sys, Ts, \"prewarp\", wc)"))?.as_scalar()?;
                if wc <= 0.0 {
                    return Err(Error::msg("the prewarp frequency must be positive (rad/s)"));
                }
                return Ok(("tustin".into(), wc));
            }
            Ok((name, 0.0))
        }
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

/// Roots given as a real or complex vector, or as `[re im]` rows (n×2, n ≥ 2).
fn roots_arg(v: &Value) -> Result<Vec<(f64, f64)>> {
    if let Value::Complex(_) = v {
        return crate::complex::to_pairs(v);
    }
    let m = v.to_matrix()?;
    Ok(if m.cols == 2 && m.rows >= 2 {
        (0..m.rows).map(|r| (m.get(r, 0), m.get(r, 1))).collect()
    } else {
        m.data.iter().map(|&x| (x, 0.0)).collect()
    })
}

/// A column of roots, complex where needed. Sorted by descending real part (then
/// imaginary part) for a stable order; imaginary parts that are round-off become 0.
fn roots_out(v: &[(f64, f64)]) -> Value {
    let mut v = v.to_vec();
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
    if poly::all_real(&v) {
        return col(v.iter().map(|r| r.0).collect());
    }
    crate::complex::from_pairs(&v)
}

fn num(m: Matrix) -> Value {
    Value::Num(m)
}

fn col(v: Vec<f64>) -> Value {
    Value::Num(Matrix::col_vec(v))
}

/// Split trailing name/value options (InputDelay, OutputDelay, IODelay) off the arguments.
fn split_opts(a: &[Value]) -> (&[Value], &[Value]) {
    let known = ["inputdelay", "outputdelay", "iodelay"];
    let at = (1..a.len()).find(|&i| matches!(&a[i], Value::Str(s) if known.contains(&s.to_lowercase().as_str()))).unwrap_or(a.len());
    a.split_at(at)
}

fn apply_opts(g: Lti, opts: &[Value]) -> Result<Lti> {
    let mut g = g;
    let mut i = 0;
    while i < opts.len() {
        let key = opts[i].as_str()?.to_lowercase();
        let v = opts.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?.to_matrix()?.data;
        g = set_delay(g, &key, v.to_vec())?;
        i += 2;
    }
    Ok(g)
}

fn set_delay(g: Lti, key: &str, v: Vec<f64>) -> Result<Lti> {
    let (p, m) = g.io();
    match key {
        "inputdelay" => {
            let v = if v.len() == 1 && m > 1 { vec![v[0]; m] } else { v };
            let out = g.out_delays();
            g.with_delays(v, if p == 1 && m == 1 { vec![] } else { out })
        }
        "outputdelay" => {
            let v = if v.len() == 1 && p > 1 { vec![v[0]; p] } else { v };
            if p == 1 && m == 1 {
                return g.with_delays(v, vec![]);
            }
            let inp = g.in_delays();
            g.with_delays(inp, v)
        }
        "iodelay" => {
            if p == 1 && m == 1 {
                return g.with_delays(v, vec![]);
            }
            g.with_io_delay(v)
        }
        _ => Err(Error::msg(format!("unknown option \"{key}\"")).hint("options: InputDelay, OutputDelay, IODelay")),
    }
}

// ------------------------------------------------------------ interpreter hooks

/// `[G1 G2; G3 G4]` with systems (numbers become static gains).
pub fn concat_values(rows: &[Vec<Value>]) -> Result<Value> {
    let mut blocks = Vec::new();
    for row in rows {
        let mut r = Vec::new();
        for v in row {
            match v {
                Value::Sys(s) => r.push((**s).clone()),
                Value::Num(m) | Value::Bool(m) if m.is_empty() => {}
                Value::Num(m) | Value::Bool(m) => r.push(Lti::gain_matrix(m, 0.0)),
                other => return Err(Error::msg(format!("cannot put a {} in a matrix of systems", other.type_name()))),
            }
        }
        if !r.is_empty() {
            blocks.push(r);
        }
    }
    Ok(sys_val(lti::concat(&blocks)?))
}

/// `G(i, j)`: outputs i, inputs j (0-based lists).
pub fn index_value(g: &Lti, rows: &[usize], cols: &[usize]) -> Result<Value> {
    Ok(sys_val(lti::index(g, rows, cols)?))
}

/// `G.name` properties.
pub fn get_field(g: &Lti, name: &str) -> Result<Value> {
    let pid = match g.model {
        Model::Pid { kp, ki, kd, tf, .. } => Some((kp, ki, kd, tf)),
        _ => None,
    };
    let row = |v: Vec<f64>| Value::Num(Matrix::row_vec(v));
    Ok(match (name.to_lowercase().as_str(), pid) {
        ("inputdelay", _) => col(g.in_delays()),
        ("outputdelay", _) => col(g.out_delays()),
        ("iodelay", _) if g.is_siso() && !g.is_lft() => Value::scalar(g.siso_delay()),
        ("iodelay", _) if !g.is_lft() => {
            let (p, m) = g.io();
            num(Matrix::new(p, m, g.io_delays()))
        }
        ("internaldelay", _) => col(g.internal_delays()),
        ("ts", _) => Value::scalar(g.ts),
        ("a" | "b" | "c" | "d", _) => {
            let (a, b, c, d) = g.ss_data()?;
            num(match name.to_lowercase().as_str() { "a" => a, "b" => b, "c" => c, _ => d })
        }
        ("num" | "numerator", _) => row(g.tf_data()?.0),
        ("den" | "denominator", _) => row(g.tf_data()?.1),
        ("kp", Some(p)) => Value::scalar(p.0),
        ("ki", Some(p)) => Value::scalar(p.1),
        ("kd", Some(p)) => Value::scalar(p.2),
        ("tf", Some(p)) => Value::scalar(p.3),
        ("ti", Some(p)) => Value::scalar(if p.1 == 0.0 { f64::INFINITY } else { p.0 / p.1 }),
        ("td", Some(p)) => Value::scalar(if p.0 == 0.0 { 0.0 } else { p.2 / p.0 }),
        ("n", Some(p)) => Value::scalar(if p.3 == 0.0 { f64::INFINITY } else { p.2 / p.0 / p.3 }),
        ("nominalvalue", _) => sys_val(g.nominal()?),
        ("noisemodel", _) => match &g.noise {
            Some(h) => sys_val((**h).clone()),
            None => sys_val(Lti::gain_matrix(&la::eye(g.io().0), g.ts)),
        },
        ("frequency", _) if lti::is_frd(g) => col(frd::data(g).unwrap().w.clone()),
        ("responsedata", _) if lti::is_frd(g) => frd_response(g),
        ("uncertainty", _) => match &uncertain::as_lft(g)?.model {
            Model::Unc(u) => {
                let mut fields = Vec::new();
                for at in &u.atoms {
                    let v = match at.kind {
                        uncertain::AtomKind::Real { nominal, lo, hi } => uncertain::ureal(&at.name, nominal, lo, hi)?,
                        uncertain::AtomKind::Dyn { rows, cols, bound } => uncertain::ultidyn(&at.name, rows, cols, bound, g.ts)?,
                    };
                    fields.push((at.name.as_str(), sys_val(v)));
                }
                record(fields)
            }
            _ => record(vec![]),
        },
        _ => {
            return Err(Error::msg(format!("a {} model has no property \"{name}\"", g.type_name()))
                .hint("properties: InputDelay, OutputDelay, IODelay, InternalDelay, Ts, A, B, C, D, num, den; PID: Kp, Ki, Kd, Tf, Ti, Td, N;\n  uncertain: NominalValue, Uncertainty; identified models: NoiseModel"))
        }
    })
}

/// `G.InputDelay = 0.5` and friends.
pub fn set_field(g: &Lti, name: &str, v: &Value) -> Result<Value> {
    let key = name.to_lowercase();
    if !["inputdelay", "outputdelay", "iodelay"].contains(&key.as_str()) {
        return Err(Error::msg(format!("the property \"{name}\" cannot be set")).hint("settable: InputDelay, OutputDelay, IODelay"));
    }
    Ok(sys_val(set_delay(g.clone(), &key, v.to_matrix()?.data.to_vec())?))
}

/// Builtins that also accept systems: `exp(-T*s)` is a time delay.
pub fn overload(name: &str, args: &[Value]) -> Option<Result<Vec<Value>>> {
    match (name, args.first()) {
        ("exp", Some(Value::Sys(g))) => Some((|| {
            let not_delay = || Error::msg("exp of a system is only defined for a time delay exp(-T*s)").hint("e.g. s = tf(\"s\"); G = exp(-0.5*s) / (s + 1)");
            if g.is_discrete() || !g.is_siso() || g.has_delay() {
                return Err(not_delay());
            }
            let (n, d) = g.tf_data()?;
            let n = poly::trim(&n);
            if d != [1.0] || n.len() != 2 || n[1] != 0.0 || n[0] > 0.0 {
                return Err(not_delay());
            }
            Ok(vec![sys_val(Lti::gain(1.0, 0.0).with_delays(vec![-n[0]], vec![])?)])
        })()),
        ("norm", Some(Value::Sys(g))) => Some((|| {
            let kind = match args.get(1) {
                None => "2".to_string(),
                Some(Value::Str(t)) => t.to_lowercase(),
                Some(v) => {
                    let x = v.as_scalar()?;
                    if x.is_infinite() { "inf".into() } else if x == 2.0 { "2".into() } else { format!("{x}") }
                }
            };
            match kind.as_str() {
                "2" => Ok(vec![Value::scalar(robust::h2norm(g)?)]),
                "inf" => {
                    let (n, w) = robust::hinfnorm(g)?;
                    Ok(vec![Value::scalar(n), Value::scalar(w)])
                }
                other => Err(Error::msg(format!("norm of a system takes 2 or Inf, not {other}")).hint("norm(G) or norm(G, 2) is the H2 norm, norm(G, Inf) the peak gain")),
            }
        })()),
        _ => None,
    }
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
    let mut ga = operand(a, b, op, true)?;
    let mut gb = operand(b, a, op, false)?;
    // a SISO system times (or plus) a MIMO one acts on every channel
    if ga.is_siso() != gb.is_siso() {
        let (s, other, left) = if ga.is_siso() { (&ga, &gb, true) } else { (&gb, &ga, false) };
        let (p, m) = other.io();
        let k = match op {
            BinOp::Add | BinOp::Sub => 0,
            BinOp::MatMul | BinOp::ElMul | BinOp::MatDiv | BinOp::ElDiv | BinOp::MatLDiv | BinOp::ElLDiv => if left { p } else { m },
            _ => 0,
        };
        if k > 0 {
            let kind = if s.kind() == Kind::Ss || other.kind() == Kind::Ss { Kind::Ss } else { Kind::Tf };
            let rep = lti::append(&vec![s.clone(); k])?.to_kind(kind)?;
            if left { ga = rep } else { gb = rep }
        }
    }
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

/// Leading systems, then at most `extra` other arguments (a time or frequency range).
/// With outputs there can be only one system, since only one response is returned.
fn split_systems(a: &[Value], extra: usize, nargout: usize) -> Result<(Vec<Lti>, &[Value])> {
    let n = a.iter().take_while(|v| matches!(v, Value::Sys(_))).count();
    if n == 0 {
        return Err(not_a_system(0));
    }
    if a.len() > n + extra {
        return Err(Error::msg(if extra == 0 { "only systems can be given here" } else { "give the systems first, then at most one range" }));
    }
    if n > 1 && nargout > 0 {
        return Err(Error::msg("with outputs, give one system").hint("call it once per system, or without outputs to plot them together"));
    }
    Ok((a[..n].iter().map(|v| if let Value::Sys(s) = v { (**s).clone() } else { unreachable!() }).collect(), &a[n..]))
}

fn label(gs: &[Lti], i: usize) -> Option<String> {
    (gs.len() > 1).then(|| format!("system {}", i + 1))
}

fn axes(title: &str, xlabel: &str, ylabel: &str) -> Figure {
    Figure { title: Some(title.into()), xlabel: Some(xlabel.into()), ylabel: Some(ylabel.into()), grid: true, ..Default::default() }
}

/// The systems' common size (outputs, inputs), for plots of several systems in one grid.
fn common_io(gs: &[Lti]) -> Result<(usize, usize)> {
    let io = gs[0].io();
    if gs.iter().any(|g| g.io() != io) {
        return Err(Error::msg("the systems have different numbers of inputs or outputs").hint("plot them one at a time, or pick the same channels with G(i, j)"));
    }
    Ok(io)
}

/// A grid of panels for a system with p outputs and m inputs, as MATLAB draws it: row i is
/// output i, column j input j, each panel titled "From u_j to y_i". Axis labels sit on the
/// bottom row and the first column.
fn io_grid(title: &str, p: usize, m: usize, cells: Vec<Figure>) -> Figure {
    let mut panels = cells;
    for (k, f) in panels.iter_mut().enumerate() {
        let (i, j) = (k / m, k % m);
        let head = format!("From u{} to y{}", j + 1, i + 1);
        // a stacked cell (bode: magnitude over phase) takes the title on its top panel
        let top = if f.panels.is_empty() { &mut *f } else { &mut f.panels[0] };
        top.title = Some(head);
        let (xl, yl) = (i + 1 == p, j == 0);
        let sub: Vec<&mut Figure> = if f.panels.is_empty() { vec![f] } else { f.panels.iter_mut().collect() };
        let n = sub.len();
        for (q, g) in sub.into_iter().enumerate() {
            if !(xl && q + 1 == n) {
                g.xlabel = None;
            }
            if !yl {
                g.ylabel = None;
            }
            if k > 0 {
                g.legend_loc = crate::plot::LegendLoc::Hidden;
            }
        }
    }
    Figure { title: Some(title.into()), grid_layout: Some((p, m)), panels, ..Default::default() }
}

/// p×m×n samples (outputs × inputs × points) as an N-D array, or p×n... as MATLAB: time
/// responses are n×p×m.
fn nd_value(dims: &[usize], data: Vec<f64>) -> Value {
    Value::Num(Matrix::nd(dims, data))
}

#[derive(Clone, Copy)]
enum Resp {
    Step,
    Impulse,
}

fn time_response(it: &mut Interpreter, a: Vec<Value>, nargout: usize, which: Resp) -> Result<Vec<Value>> {
    // step(obj, y, u) runs an online estimator (MATLAB's System object form)
    if let (Resp::Step, Some(est)) = (which, a.first().and_then(recursive::of)) {
        return est.step(&a[1..]);
    }
    let (gs, rest) = split_systems(&a, 1, nargout)?;
    let mut spec = rest.first().map(|v| v.to_matrix()).transpose()?;
    let run = |g: &Lti, t: &[f64]| match which {
        Resp::Step => analysis::step(g, t),
        Resp::Impulse => analysis::impulse(g, t),
    };
    // several inputs: one response per input, y is time × outputs × inputs
    let per_input = |g: &Lti, t: &[f64]| -> Result<Vec<Matrix>> {
        let (p, m) = g.io();
        let all: Vec<usize> = (0..p).collect();
        (0..m).map(|j| if m == 1 { run(g, t) } else { run(&lti::index(g, &all, &[j])?, t) }).collect()
    };
    if nargout > 0 {
        let g = &gs[0];
        let t = analysis::time_vector(g, spec.as_ref())?;
        let ys = per_input(g, &t)?;
        if ys.len() == 1 {
            return Ok(vec![num(ys.into_iter().next().unwrap_or_else(|| Matrix::zeros(0, 0))), col(t)]);
        }
        let (n, p, m) = (t.len(), g.io().0, ys.len());
        let data: Vec<f64> = ys.iter().flat_map(|y| y.data.iter().copied()).collect();
        return Ok(vec![nd_value(&[n, p, m], data), col(t)]);
    }
    if spec.is_none() && gs.len() > 1 {
        let tf = gs.iter().map(analysis::default_tfinal).collect::<Result<Vec<_>>>()?.into_iter().fold(0.0, f64::max);
        spec = Some(Matrix::scalar(tf));
    }
    let title = match which {
        Resp::Step => "Step response",
        Resp::Impulse => "Impulse response",
    };
    if spec.is_none() && gs.iter().any(|g| g.is_unc()) {
        // the time range of the nominal models, not of the slowest sample
        let tf = gs.iter().map(|g| g.nominal().and_then(|n| analysis::default_tfinal(&n))).collect::<Result<Vec<_>>>()?.into_iter().fold(0.0, f64::max);
        spec = Some(Matrix::scalar(tf * 1.5));
    }
    let (gs, labels) = expand_for_plot(it, gs)?;
    let (p, m) = common_io(&gs)?;
    if (p, m) != (1, 1) {
        let mut cells: Vec<Figure> = (0..p * m).map(|_| axes("", "time [s]", "amplitude")).collect();
        for (k, g) in gs.iter().enumerate() {
            let t = analysis::time_vector(g, spec.as_ref())?;
            let kind = if g.is_discrete() { PlotKind::Stairs } else { PlotKind::Line };
            for (j, y) in per_input(g, &t)?.iter().enumerate() {
                for i in 0..p {
                    cells[i * m + j].series.push(Series { x: t.clone(), y: (0..y.rows).map(|r| y.get(r, i)).collect(), label: labels[k].clone(), kind });
                }
            }
        }
        it.push_figure(io_grid(title, p, m, cells));
        return Ok(vec![]);
    }
    let mut fig = axes(title, "time [s]", "amplitude");
    for (i, g) in gs.iter().enumerate() {
        let t = analysis::time_vector(g, spec.as_ref())?;
        let y = run(g, &t)?;
        let kind = if g.is_discrete() { PlotKind::Stairs } else { PlotKind::Line };
        for j in 0..y.cols {
            let lbl = match (labels[i].clone(), y.cols > 1) {
                (Some(l), true) => Some(format!("{l}, y{}", j + 1)),
                (Some(l), false) => Some(l),
                (None, true) => Some(format!("y{}", j + 1)),
                (None, false) => None,
            };
            fig.series.push(Series { x: t.clone(), y: (0..y.rows).map(|r| y.get(r, j)).collect(), label: lbl, kind });
        }
    }
    it.push_figure(fig);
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
    // trailing options: "ProcessNoise", Q (added to the inputs), "MeasurementNoise", R (added to the outputs)
    let nopt = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let x0 = match a.get(3).filter(|_| nopt > 3) {
        Some(v) => Some(v.to_matrix()?.data),
        None => None,
    };
    let (mut qn, mut rn) = (None, None);
    let mut i = nopt;
    while i < a.len() {
        let key = opt_str(&a, i).unwrap_or_default();
        let v = arg(&a, i + 1).map_err(|_| Error::msg(format!("missing the value of \"{key}\"")))?.to_matrix()?;
        match key.as_str() {
            "processnoise" => qn = Some(v),
            "measurementnoise" => rn = Some(v),
            _ => return Err(Error::msg(format!("unknown option \"{key}\"")).hint("lsim options: \"ProcessNoise\", Q and \"MeasurementNoise\", R (covariances per sample)")),
        }
        i += 2;
    }
    let p = g.io().0;
    let cov = |m: Option<Matrix>, k: usize, what: &str| -> Result<Option<Matrix>> {
        match m {
            None => Ok(None),
            Some(m) if m.is_scalar() => Ok(Some(Matrix::eye(k, k).map(|x| x * m.data[0]))),
            Some(m) if m.rows == k && m.cols == k => Ok(Some(m)),
            Some(m) => Err(Error::msg(format!("the {what} covariance must be a scalar or {k}×{k}, got {}×{}", m.rows, m.cols))),
        }
    };
    let (qn, rn) = (cov(qn, m, "process noise")?, cov(rn, p, "measurement noise")?);
    let mut rnd = uncertain::Rand(&mut it.rng_state);
    let u_sim = match &qn {
        Some(q) => la::add(&u, &noise::mvn(&vec![0.0; m], q, n, &mut rnd)?),
        None => u.clone(),
    };
    let mut y = analysis::simulate(&g, &u_sim, &t, x0.as_deref())?;
    if let Some(r) = &rn {
        y = la::add(&y, &noise::mvn(&vec![0.0; p], r, n, &mut rnd)?);
    }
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
    it.push_figure(fig);
    Ok(vec![])
}

fn freq_vector(gs: &[&Lti], spec: Option<&Value>) -> Result<Vec<f64>> {
    match spec {
        None => {
            let w = analysis::freq_grid(gs, 80)?;
            // a delay's phase grows without bound: stop where it reaches -540°
            let d = gs.iter().map(|g| g.max_io_delay()).fold(0.0, f64::max);
            if d > 0.0 {
                let cap = 3.0 * std::f64::consts::PI / d;
                let kept: Vec<f64> = w.iter().copied().filter(|x| *x <= cap).collect();
                if kept.len() >= 100 {
                    return Ok(kept);
                }
                let lo = w[0].log10().min(cap.log10() - 2.0);
                return Ok(analysis::logspace(lo, cap.log10(), ((cap.log10() - lo) * 80.0) as usize));
            }
            Ok(w)
        }
        Some(v) => {
            let m = v.to_matrix()?;
            if m.data.iter().any(|w| *w <= 0.0 || !w.is_finite()) {
                return Err(Error::msg("frequencies must be positive (rad/s)"));
            }
            if m.numel() == 2 {
                let (lo, hi) = (m.data[0].log10(), m.data[1].log10());
                return Ok(analysis::logspace(lo, hi, ((hi - lo).abs() * 80.0).max(200.0) as usize));
            }
            Ok(m.data.to_vec())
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
    let (gs, rest) = split_systems(&a, 1, nargout)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let g = &gs[0];
        let (p, m) = g.io();
        if (p, m) == (1, 1) {
            let (mag, ph) = FreqResp::new(g)?.bode(&w);
            return Ok(vec![col(mag), col(ph), col(w)]);
        }
        // outputs × inputs × frequencies, as MATLAB
        let n = w.len();
        let (mut mag, mut ph) = (vec![0.0; p * m * n], vec![0.0; p * m * n]);
        for i in 0..p {
            for j in 0..m {
                let (mg, pg) = FreqResp::new(&lti::index(g, &[i], &[j])?)?.bode(&w);
                for k in 0..n {
                    mag[k * p * m + j * p + i] = mg[k];
                    ph[k * p * m + j * p + i] = pg[k];
                }
            }
        }
        return Ok(vec![nd_value(&[p, m, n], mag), nd_value(&[p, m, n], ph), col(w)]);
    }
    let (gs, labels) = expand_for_plot(it, gs)?;
    let (p, m) = common_io(&gs)?;
    if (p, m) != (1, 1) {
        let mut cells = Vec::new();
        for i in 0..p {
            for j in 0..m {
                let (mut mp, mut pp) = bode_figure();
                for (k, g) in gs.iter().enumerate() {
                    let w = clip_nyquist(g, &w);
                    let (mag, ph) = FreqResp::new(&lti::index(g, &[i], &[j])?)?.bode(&w);
                    mp.series.push(Series { x: w.clone(), y: mag.iter().map(|m| 20.0 * m.log10()).collect(), label: labels[k].clone(), kind: PlotKind::Line });
                    pp.series.push(Series { x: w, y: ph, label: labels[k].clone(), kind: PlotKind::Line });
                }
                pp.legend_loc = crate::plot::LegendLoc::Hidden;
                cells.push(Figure { panels: vec![mp, pp], ..Default::default() });
            }
        }
        it.push_figure(io_grid("Bode diagram", p, m, cells));
        return Ok(vec![]);
    }
    let (mut mp, mut pp) = bode_figure();
    for (i, g) in gs.iter().enumerate() {
        let w = clip_nyquist(g, &w);
        let (mag, ph) = FreqResp::new(g)?.bode(&w);
        mp.series.push(Series { x: w.clone(), y: mag.iter().map(|m| 20.0 * m.log10()).collect(), label: labels[i].clone(), kind: PlotKind::Line });
        // labelled for the hover readout; the magnitude panel carries the legend
        pp.series.push(Series { x: w, y: ph, label: labels[i].clone(), kind: PlotKind::Line });
    }
    pp.legend_loc = crate::plot::LegendLoc::Hidden;
    it.push_figure(Figure { title: Some("Bode diagram".into()), panels: vec![mp, pp], ..Default::default() });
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
    // margins only describe a loop that is stable when closed: say so when it is not
    let stable = frd::data(&g).is_some() || analysis::closed_loop_stable(&g);
    if nargout > 0 {
        if !stable {
            it.print("Warning: margin: the closed loop is unstable\n");
        }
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
    let cl = if stable { "" } else { " (closed loop unstable)" };
    it.push_figure(Figure { title: Some(format!("{gm}, {pm}{cl}")), panels: vec![mp, pp], ..Default::default() });
    Ok(vec![])
}

fn nyquist(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a, 1, nargout)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let g0 = &gs[0];
        let w = clip_nyquist(g0, &w);
        let (p, m) = g0.io();
        if (p, m) == (1, 1) {
            let fr = FreqResp::new(g0)?;
            let g: Vec<poly::C> = w.iter().map(|&x| fr.complex(x)).collect();
            return Ok(vec![col(g.iter().map(|c| c.re).collect()), col(g.iter().map(|c| c.im).collect()), col(w)]);
        }
        let n = w.len();
        let (mut re, mut im) = (vec![0.0; p * m * n], vec![0.0; p * m * n]);
        for i in 0..p {
            for j in 0..m {
                let fr = FreqResp::new(&lti::index(g0, &[i], &[j])?)?;
                for (k, &x) in w.iter().enumerate() {
                    let c = fr.complex(x);
                    re[k * p * m + j * p + i] = c.re;
                    im[k * p * m + j * p + i] = c.im;
                }
            }
        }
        return Ok(vec![nd_value(&[p, m, n], re), nd_value(&[p, m, n], im), col(w)]);
    }
    let (p, m) = common_io(&gs)?;
    // one curve: negative frequencies (mirror image) first, then positive
    let curve = |g: &Lti, lbl: Option<String>| -> Result<Series> {
        let fr = FreqResp::new(g)?;
        let w = clip_nyquist(g, &w);
        let pts: Vec<poly::C> = w.iter().map(|&x| fr.complex(x)).filter(|c| c.re.is_finite() && c.im.is_finite()).collect();
        let mut x: Vec<f64> = pts.iter().rev().map(|c| c.re).collect();
        let mut y: Vec<f64> = pts.iter().rev().map(|c| -c.im).collect();
        x.push(f64::NAN);
        y.push(f64::NAN);
        x.extend(pts.iter().map(|c| c.re));
        y.extend(pts.iter().map(|c| c.im));
        Ok(Series { x, y, label: lbl, kind: PlotKind::Line })
    };
    let minus_one = || Series { x: vec![-1.0], y: vec![0.0], label: Some("-1".into()), kind: PlotKind::Cross };
    if (p, m) != (1, 1) {
        let mut cells = Vec::new();
        for i in 0..p {
            for j in 0..m {
                let mut f = axes("", "real axis", "imaginary axis");
                for (k, g) in gs.iter().enumerate() {
                    f.series.push(curve(&lti::index(g, &[i], &[j])?, label(&gs, k))?);
                }
                f.series.push(minus_one());
                cells.push(f);
            }
        }
        it.push_figure(io_grid("Nyquist diagram", p, m, cells));
        return Ok(vec![]);
    }
    let mut fig = axes("Nyquist diagram", "real axis", "imaginary axis");
    for (i, g) in gs.iter().enumerate() {
        fig.series.push(curve(g, label(&gs, i))?);
    }
    fig.series.push(minus_one());
    it.push_figure(fig);
    Ok(vec![])
}

fn rlocus(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let ks = match a.get(1) {
        Some(v) => v.to_matrix()?.data,
        None => analysis::rlocus_gains(&g)?.into(),
    };
    let (re, im) = analysis::rlocus(&g, &ks)?;
    if nargout > 0 {
        return Ok(vec![num(re), num(im), Value::Num(Matrix::row_vec(ks.to_vec()))]);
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
    it.push_figure(fig);
    Ok(vec![])
}

/// MATLAB's stepinfo struct for one response.
fn stepinfo_fields(i: &analysis::StepInfo) -> Vec<Value> {
    [i.rise_time, i.transient_time, i.settling_time, i.settling_min, i.settling_max, i.overshoot, i.undershoot, i.peak, i.peak_time]
        .into_iter()
        .map(Value::scalar)
        .collect()
}

const STEPINFO_FIELDS: [&str; 9] = ["RiseTime", "TransientTime", "SettlingTime", "SettlingMin", "SettlingMax", "Overshoot", "Undershoot", "Peak", "PeakTime"];

/// S = stepinfo(sys | y, t[, yfinal[, yinit]], options): a struct (array for MIMO systems
/// and several responses) of step-response characteristics.
fn stepinfo(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    if nargout > 1 {
        return Err(Error::msg("stepinfo returns one struct").hint("S = stepinfo(sys); S.Overshoot, S.RiseTime, S.SettlingTime, ..."));
    }
    // options: name-value pairs after the positional arguments
    let at = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let (pos, opts) = a.split_at(at);
    let (mut st, mut rise) = (0.02, (0.1, 0.9));
    let mut k = 0;
    while k < opts.len() {
        let key = opts[k].as_str()?.to_lowercase();
        let v = opts.get(k + 1).ok_or_else(|| Error::msg(format!("stepinfo: option \"{key}\" needs a value")))?.to_matrix()?.data;
        match key.as_str() {
            "settlingtimethreshold" => match v[..] {
                [x] if x > 0.0 && x < 1.0 => st = x,
                _ => return Err(Error::msg("stepinfo: SettlingTimeThreshold is a fraction between 0 and 1").hint("e.g. stepinfo(sys, \"SettlingTimeThreshold\", 0.05) for 5 %")),
            },
            "risetimelimits" => match v[..] {
                [lo, hi] if (0.0..1.0).contains(&lo) && lo < hi && hi <= 1.0 => rise = (lo, hi),
                _ => return Err(Error::msg("stepinfo: RiseTimeLimits are two fractions [lo hi] with 0 ≤ lo < hi ≤ 1").hint("e.g. stepinfo(sys, \"RiseTimeLimits\", [0.05 0.95])")),
            },
            _ => return Err(Error::msg(format!("stepinfo: unknown option \"{key}\"")).hint("the options are \"SettlingTimeThreshold\" and \"RiseTimeLimits\"")),
        }
        k += 2;
    }
    let (infos, rows, cols) = if let Some(Value::Sys(_)) = pos.first() {
        at_most("stepinfo", 1, pos.len())?;
        let g = sys_arg(pos, 0)?;
        let (ny, nu) = g.io();
        if !analysis::is_stable(&g)? {
            (vec![analysis::StepInfo::unstable(); ny * nu], ny, nu)
        } else {
            let tf = analysis::default_tfinal(&g)? * 2.0;
            let t: Vec<f64> = if g.is_discrete() {
                (0..=((tf / g.ts).round() as usize)).map(|k| k as f64 * g.ts).collect()
            } else {
                (0..=4000).map(|k| k as f64 * tf / 4000.0).collect()
            };
            let dc = g.dcgain()?;
            let mut v = Vec::new();
            for j in 0..nu {
                let y = analysis::step(&lti::index(&g, &(0..ny).collect::<Vec<_>>(), &[j])?, &t)?;
                for i in 0..ny {
                    let yi: Vec<f64> = (0..t.len()).map(|r| y.get(r, i)).collect();
                    v.push(analysis::step_info(&yi, &t, dc.get(i, j), 0.0, st, rise, g.is_discrete()));
                }
            }
            (v, ny, nu)
        }
    } else {
        at_most("stepinfo", 4, pos.len())?;
        if pos.len() < 2 {
            return Err(Error::msg("stepinfo needs a system, or a response y with its times t").hint("stepinfo(sys) or stepinfo(y, t)"));
        }
        let ym = pos[0].to_matrix()?;
        let t = pos[1].to_matrix()?.data;
        // a vector is one response; a matrix has one per column
        let (n, m) = if ym.rows == 1 || ym.cols == 1 { (ym.numel(), 1) } else { (ym.rows, ym.cols) };
        if n != t.len() || n == 0 {
            return Err(Error::msg(format!("stepinfo: y has {n} samples and t {} times", t.len())));
        }
        if t.windows(2).any(|w| w[1] <= w[0]) {
            return Err(Error::msg("stepinfo: the times t must increase"));
        }
        let per_col = |v: Option<&Value>, what: &str| -> Result<Option<Vec<f64>>> {
            let Some(v) = v else { return Ok(None) };
            let d = v.to_matrix()?.data;
            match d.len() {
                1 => Ok(Some(vec![d[0]; m])),
                l if l == m => Ok(Some(d.to_vec())),
                _ => Err(Error::msg(format!("stepinfo: {what} is one value, or one per response ({m})"))),
            }
        };
        let yfinal = per_col(pos.get(2), "yfinal")?;
        let yinit = per_col(pos.get(3), "yinit")?;
        let v = (0..m)
            .map(|c| {
                let y = &ym.data[c * n..(c + 1) * n];
                let yf = yfinal.as_ref().map_or(y[n - 1], |v| v[c]);
                let y0 = yinit.as_ref().map_or(0.0, |v| v[c]);
                analysis::step_info(y, &t, yf, y0, st, rise, false)
            })
            .collect();
        (v, m, 1)
    };
    let s = crate::containers::StructArray {
        rows,
        cols,
        fields: STEPINFO_FIELDS.iter().map(|f| f.to_string()).collect(),
        elems: infos.iter().map(stepinfo_fields).collect(),
        ..Default::default()
    };
    Ok(vec![crate::containers::struct_val(s)])
}

/// `(A, B)` from `f(A, B, ...)` or `f(sys, ...)`; returns the index of the next argument.
fn ab_args(a: &[Value], second: char) -> Result<(Matrix, Matrix, usize, f64)> {
    if let Some(Value::Sys(s)) = a.first() {
        let (sa, sb, sc, _) = s.ss_data()?;
        if matches!(a.get(1), Some(Value::Sys(_))) {
            return Err(Error::msg("give one system"));
        }
        return Ok((sa, if second == 'B' { sb } else { sc }, 1, s.ts));
    }
    Ok((arg(a, 0)?.to_matrix()?, arg(a, 1)?.to_matrix()?, 2, 0.0))
}

fn lqr_impl(a: &[Value], nargout: usize, discrete: bool) -> Result<Vec<Value>> {
    let (am, bm, next, ts) = ab_args(a, 'B')?;
    at_most(if discrete { "dlqr" } else { "lqr" }, next + 2, a.len())?;
    let q = arg(a, next)?.to_matrix()?;
    let r = arg(a, next + 1)?.to_matrix()?;
    let (k, x) = if discrete || ts > 0.0 { design::dlqr(&am, &bm, &q, &r)? } else { design::lqr(&am, &bm, &q, &r)? };
    let mut out = vec![num(k.clone()), num(x)];
    if nargout >= 3 {
        let cl = la::sub(&am, &la::mm(&bm, &k)?);
        out.push(roots_out(&la::eigs(&cl)?));
    }
    Ok(out)
}

// ------------------------------------------------------------ registration

pub fn register(it: &mut Interpreter) {
    it.register(
        "tf",
        "G = tf(num, den) — transfer function from coefficient vectors (highest power first); tf(num, den, Ts) — discrete.\n  s = tf(\"s\") lets you write G = (s + 2) / (s^2 + 3*s + 2); z = tf(\"z\", Ts) for discrete time.\n  tf(sys) converts (a MIMO ss model becomes a transfer-function matrix); tf(K) is a static gain (matrix).\n  Build MIMO models with [G11 G12; G21 G22]. Options: \"InputDelay\", \"OutputDelay\", \"IODelay\" (seconds;\n  for MIMO models an ny×nu matrix, one delay per input-output pair, also made by [exp(-s)/(s+1), exp(-2*s)/(s+2); …]).",
        |_, a, _| {
            let (a, opts) = split_opts(&a);
            let max = match a.first() {
                Some(Value::Str(_)) => 2,
                Some(Value::Sys(s)) if a.len() == 1 || !s.is_static() => 1,
                _ => 3,
            };
            at_most("tf", max, a.len())?;
            if let Some(v) = opt_str(a, 0) {
                let ts = ts_arg(a, 1)?;
                let g = match v.as_str() {
                    "s" if ts == 0.0 => Lti::tf(&[1.0, 0.0], &[1.0], 0.0)?,
                    "z" if ts > 0.0 => Lti::tf(&[1.0, 0.0], &[1.0], ts)?,
                    "z" => return Err(Error::msg("tf(\"z\") needs a sample time").hint("e.g. z = tf(\"z\", 0.1)")),
                    _ => return Err(Error::msg("use tf(\"s\") or tf(\"z\", Ts)")),
                };
                return Ok(vec![sys_val(apply_opts(g, opts)?)]);
            }
            if a.len() >= 2 && (matches!(a[0], Value::Sys(_)) || matches!(a[1], Value::Sys(_))) {
                // uncertain coefficients
                let g = uncertain::tf(&coef_sys(&a[0])?, &coef_sys(&a[1])?, ts_arg(a, 2)?)?;
                return Ok(vec![sys_val(g)]);
            }
            let g = match (arg(a, 0)?, a.len()) {
                (Value::Sys(s), _) if s.is_unc() => (**s).clone(),
                (Value::Sys(s), _) => s.to_kind(Kind::Tf)?,
                (v, 1) => gain_of(&v.to_matrix()?, 0.0)?,
                (v, _) => {
                    let n = v.to_matrix()?;
                    let d = arg(a, 1)?.to_matrix()?;
                    if !(n.is_vector() || n.is_empty()) || !d.is_vector() {
                        return Err(Error::msg("tf takes coefficient vectors").hint("e.g. tf([1 2], [1 3 2]); build MIMO models with [G11 G12; G21 G22]"));
                    }
                    Lti::tf(&n.data, &d.data, ts_arg(a, 2)?)?
                }
            };
            Ok(vec![sys_val(apply_opts(g, opts)?)])
        },
    );
    it.register(
        "zpk",
        "G = zpk(z, p, k) — zero-pole-gain model; zpk(z, p, k, Ts) — discrete.\n  Complex zeros/poles as complex numbers, e.g. zpk([], [-1+2i, -1-2i], 5). zpk(sys) converts; zpk(\"s\") gives s.\n  Options: \"InputDelay\", \"IODelay\" (seconds).",
        |_, a, _| {
            let (a, opts) = split_opts(&a);
            let max = match a.first() {
                Some(Value::Str(_)) => 2,
                Some(Value::Sys(_)) => 1,
                _ => 4,
            };
            at_most("zpk", max, a.len())?;
            if let Some(v) = opt_str(a, 0) {
                let ts = ts_arg(a, 1)?;
                if (v == "s" && ts == 0.0) || (v == "z" && ts > 0.0) {
                    return Ok(vec![sys_val(apply_opts(Lti::zpk(vec![(0.0, 0.0)], vec![], 1.0, ts)?, opts)?)]);
                }
                return Err(Error::msg("use zpk(\"s\") or zpk(\"z\", Ts)"));
            }
            if let Value::Sys(s) = arg(a, 0)? {
                return Ok(vec![sys_val(apply_opts(s.to_kind(Kind::Zpk)?, opts)?)]);
            }
            let z = roots_arg(arg(a, 0)?)?;
            let p = roots_arg(arg(a, 1)?)?;
            let k = match a.get(2) {
                Some(v) => v.as_scalar()?,
                None => 1.0,
            };
            Ok(vec![sys_val(apply_opts(Lti::zpk(z, p, k, ts_arg(a, 3)?)?, opts)?)])
        },
    );
    it.register(
        "ss",
        "sys = ss(A, B, C, D) — state-space model x' = Ax + Bu, y = Cx + Du; ss(A, B, C, D, Ts) — discrete.\n  ss(sys) converts a tf, zpk or pid model (minimal realization); ss(D) is a static gain.\n  Options: \"InputDelay\", \"OutputDelay\" (seconds, one per input/output).",
        |_, a, _| {
            let (a, opts) = split_opts(&a);
            at_most("ss", if matches!(a.first(), Some(Value::Sys(s)) if !s.is_static()) { 1 } else { 5 }, a.len())?;
            if a.len() == 1 {
                if let Value::Sys(s) = &a[0] {
                    return Ok(vec![sys_val(apply_opts(s.to_kind(Kind::Ss)?, opts)?)]);
                }
            }
            if a.len() >= 4 && a[..4].iter().any(|v| matches!(v, Value::Sys(_))) {
                let g = uncertain::ss(&coef_sys(&a[0])?, &coef_sys(&a[1])?, &coef_sys(&a[2])?, &coef_sys(&a[3])?, ts_arg(a, 4)?)?;
                return Ok(vec![sys_val(g)]);
            }
            if let Value::Sys(s) = arg(a, 0)? {
                return Ok(vec![sys_val(apply_opts(s.to_kind(Kind::Ss)?, opts)?)]);
            }
            if a.len() == 1 {
                return Ok(vec![sys_val(apply_opts(gain_of(&a[0].to_matrix()?, 0.0)?.to_kind(Kind::Ss)?, opts)?)]);
            }
            let m = |i: usize| -> Result<Matrix> {
                arg(a, i).map_err(|_| Error::msg("ss needs A, B, C and D").hint("e.g. ss(A, B, C, 0)"))?.to_matrix()
            };
            Ok(vec![sys_val(apply_opts(Lti::ss(m(0)?, m(1)?, m(2)?, m(3)?, ts_arg(a, 4)?)?, opts)?)])
        },
    );
    it.register("tfdata", "[num, den] = tfdata(sys) — transfer function coefficients (den is monic)", |_, a, _| {
        let (n, d) = sys_arg(&a, 0)?.tf_data()?;
        Ok(vec![Value::Num(Matrix::row_vec(n)), Value::Num(Matrix::row_vec(d))])
    });
    it.register("zpkdata", "[z, p, k] = zpkdata(sys) — zeros, poles and gain (complex columns where needed)", |_, a, _| {
        let (z, p, k) = sys_arg(&a, 0)?.zpk_data()?;
        Ok(vec![roots_out(&z), roots_out(&p), Value::scalar(k)])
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
        "minreal(sys) — minimal realization: cancels matching pole/zero pairs (tf, zpk) or removes uncontrollable\n  and unobservable states (ss, by a Kalman decomposition); minreal(sys, tol) sets the relative tolerance",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let tol = match a.get(1) {
                Some(v) => v.as_scalar()?,
                None if g.kind() == Kind::Ss => lti::MINREAL_TOL,
                None => 1e-6,
            };
            Ok(vec![sys_val(lti::minreal(&g, tol)?)])
        },
    );
    it.register("pole", "pole(sys) — poles, as a column (complex where needed)", |_, a, _| {
        Ok(vec![roots_out(&sys_arg(&a, 0)?.poles()?)])
    });
    it.register("zero", "zero(sys) — zeros of a SISO system, transmission zeros of a MIMO one, as a column (complex where needed)", |_, a, _| {
        Ok(vec![roots_out(&sys_arg(&a, 0)?.zeros()?)])
    });
    it.register("dcgain", "dcgain(sys) — steady-state gain G(0) (G(1) in discrete time)", |_, a, _| {
        Ok(vec![num(sys_arg(&a, 0)?.dcgain()?)])
    });
    it.register(
        "evalfr",
        "H = evalfr(sys, s) — the response of sys at one complex point s (z for a discrete system): G(s), a matrix for MIMO.\n  Example: evalfr(tf(1, [1 1]), 1i) gives 0.5 - 0.5i.",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let (re, im) = crate::complex::parts(arg(&a, 1)?)?;
            if re.numel() != 1 {
                return Err(Error::msg("evalfr: s must be one (complex) number"));
            }
            let h = response(&g, &[poly::C::new(re.data[0], im.data[0])])?;
            Ok(vec![h])
        },
    );
    it.register(
        "freqresp",
        "H = freqresp(sys, w) — the frequency response at the frequencies w (rad/s): G(jw), or G(exp(jw Ts)) for a discrete system.\n  H is ny × nu × numel(w), complex. [H, w] = freqresp(sys, w) also returns w as a column.\n  Example: freqresp(tf(1, [1 1]), [0 1]) gives a 1 × 1 × 2 array with 1 and 0.5 - 0.5i.",
        |_, a, nargout| {
            let g = sys_arg(&a, 0)?;
            let w = arg(&a, 1).map_err(|_| Error::msg("freqresp: give the frequencies, freqresp(sys, w)"))?.to_matrix()?;
            let pts: Vec<poly::C> = w
                .data
                .iter()
                .map(|&w| if g.is_discrete() { poly::C::new(0.0, w * g.ts).exp() } else { poly::C::new(0.0, w) })
                .collect();
            let mut out = vec![response(&g, &pts)?];
            if nargout > 1 {
                out.push(num(Matrix::col_vec(w.data.to_vec())));
            }
            Ok(out)
        },
    );
    it.register("isstable", "isstable(sys) — true if every pole is in the open left half plane (inside the unit circle if discrete)", |_, a, _| {
        Ok(vec![Value::boolean(analysis::is_stable(&sys_arg(&a, 0)?)?)])
    });
    it.register(
        "c2d",
        "c2d(sys, Ts) — discretize with a zero-order hold; c2d(sys, Ts, method) with method \"zoh\", \"foh\" (triangle hold),\n  \"tustin\" (bilinear) or \"matched\" (poles and zeros mapped by z = exp(s Ts), SISO).\n  c2d(sys, Ts, \"prewarp\", wc) or c2d(sys, Ts, c2dOptions(\"Method\", \"tustin\", \"PrewarpFrequency\", wc)) — Tustin that\n  matches the response exactly at wc rad/s. Input delays that are not whole samples are exact under \"zoh\".",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let ts = arg(&a, 1)?.as_scalar()?;
            let (method, prewarp) = c2d_method(&a)?;
            Ok(vec![sys_val(lti::c2d_with(&g, ts, &method, prewarp)?)])
        },
    );
    it.register(
        "c2dOptions",
        "opts = c2dOptions(\"Method\", m, \"PrewarpFrequency\", wc) — options for c2d (Method \"zoh\", \"foh\", \"tustin\" or \"matched\";\n  PrewarpFrequency in rad/s, 0 for none)",
        |_, a, _| {
            let (mut method, mut prewarp) = ("zoh".to_string(), 0.0);
            let mut i = 0;
            while i < a.len() {
                let name = a[i].text().ok_or_else(|| Error::msg("c2dOptions takes name, value pairs").hint("e.g. c2dOptions(\"Method\", \"tustin\", \"PrewarpFrequency\", 10)"))?;
                let v = arg(&a, i + 1).map_err(|_| Error::msg(format!("missing the value for \"{name}\"")))?;
                match name.to_lowercase().as_str() {
                    "method" => method = v.text().ok_or_else(|| Error::msg("Method must be a name in quotes"))?.to_lowercase(),
                    "prewarpfrequency" => prewarp = v.as_scalar()?,
                    "fractdelayapproxorder" => {}
                    _ => return Err(Error::msg(format!("unknown c2dOptions option \"{name}\"")).hint("the options are Method and PrewarpFrequency")),
                }
                i += 2;
            }
            Ok(vec![record(vec![("Method", Value::Str(method)), ("PrewarpFrequency", Value::scalar(prewarp)), ("FractDelayApproxOrder", Value::scalar(0.0))])])
        },
    );
    it.register("d2c", "d2c(sys) — continuous equivalent of a discrete system (zero-order hold); d2c(sys, \"tustin\")", |_, a, _| {
        let g = sys_arg(&a, 0)?;
        let method = method_str(&a, 1)?.unwrap_or_else(|| "zoh".into());
        Ok(vec![sys_val(lti::d2c(&g, &method)?)])
    });

    it.register(
        "step",
        "step(sys) — plot the step response; step(sys, Tfinal) or step(sys, t); step(G1, G2) overlays.\n  [y, t] = step(sys) returns the response instead (one column per output). A system with several inputs plots a grid,\n  one panel per output (row) and input (column), and [y, t] = step(sys) gives y as time × outputs × inputs.\n  step(obj, y, u) runs an online estimator (recursiveARX, recursiveLS).",
        |it, a, n| time_response(it, a, n, Resp::Step),
    );
    it.register(
        "impulse",
        "impulse(sys) — plot the impulse response; same forms as step (a grid, and y time × outputs × inputs, for several\n  inputs). [y, t] = impulse(sys) returns it. For a discrete system this is the response to a unit pulse at k = 0.",
        |it, a, n| time_response(it, a, n, Resp::Impulse),
    );
    it.register(
        "lsim",
        "lsim(sys, u, t) — simulate the response to input u at evenly spaced times t (zero-order hold);\n  lsim(sys, u, t, x0) from initial state x0. [y, t] = lsim(...) returns it instead of plotting.\n  Noise: lsim(..., \"ProcessNoise\", Q, \"MeasurementNoise\", R) adds zero-mean Gaussian noise with covariance Q to the\n  inputs and R to the outputs at every sample (repeatable after rng(seed)).",
        lsim,
    );
    it.register(
        "stepinfo",
        "S = stepinfo(sys) — step-response characteristics as a struct: RiseTime (10 % to 90 % of the step), TransientTime,\n  SettlingTime (the error stays within 2 % of the step), SettlingMin and SettlingMax (once risen), Overshoot and\n  Undershoot (percent of the step), Peak (largest |y|) and PeakTime. A MIMO system gives a struct array, one per\n  output and input; an unstable one NaN, with Peak and PeakTime Inf. S = stepinfo(y, t) for a sampled response\n  (a matrix: one per column), from yinit = 0 to yfinal = y(end); stepinfo(y, t, yfinal, yinit) sets them.\n  Options: \"SettlingTimeThreshold\", 0.05 (5 %); \"RiseTimeLimits\", [0.05 0.95]. TransientTime is the settling time\n  relative to the largest error instead of the step",
        stepinfo,
    );
    it.register(
        "bode",
        "bode(sys) — Bode diagram (magnitude in dB and phase); bode(sys, [wmin wmax]) or bode(sys, w); bode(G1, G2) overlays.\n  [mag, phase, w] = bode(sys) returns |G| (absolute), phase in degrees and w in rad/s. A MIMO system plots a grid\n  (magnitude over phase for each output and input) and returns mag and phase as outputs × inputs × frequencies.",
        bode,
    );
    it.register(
        "nyquist",
        "nyquist(sys) — Nyquist diagram; [re, im, w] = nyquist(sys) returns G(jw) for w > 0. A MIMO system plots a grid\n  (one panel per output and input) and returns re and im as outputs × inputs × frequencies.",
        nyquist,
    );
    it.register(
        "margin",
        "margin(sys) — Bode diagram with the stability margins; [Gm, Pm, Wcg, Wcp] = margin(sys) returns\n  the gain margin (absolute; 20*log10(Gm) in dB), phase margin (deg) and their crossover frequencies (rad/s).\n  A crossover at 0 rad/s (or at the Nyquist frequency) counts. When the closed loop is unstable, margin warns\n  and the plot title says so.",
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
        "K = place(A, B, p) — state feedback u = -K x giving eig(A - B K) = p.\n  Complex poles as complex numbers, e.g. place(A, B, [-1+1i, -1-1i]). Works for several inputs too.",
        |_, a, _| {
            let (am, bm, next, _) = ab_args(&a, 'B')?;
            at_most("place", next + 1, a.len())?;
            let p = roots_arg(arg(&a, next)?)?;
            Ok(vec![num(design::place(&am, &bm, &p)?)])
        },
    );
    it.register("acker", "K = acker(A, b, p) — Ackermann's formula for single-input pole placement", |_, a, _| {
        let (am, bm, next, _) = ab_args(&a, 'B')?;
        if bm.cols != 1 {
            return Err(Error::msg("acker is for single-input systems").hint("use place(A, B, p) for several inputs"));
        }
        at_most("acker", next + 1, a.len())?;
        let p = roots_arg(arg(&a, next)?)?;
        Ok(vec![num(design::place(&am, &bm, &p)?)])
    });
    it.register("ctrb", "ctrb(A, B) or ctrb(sys) — controllability matrix [B AB A²B …]", |_, a, _| {
        let (am, bm, next, _) = ab_args(&a, 'B')?;
        at_most("ctrb", next, a.len())?;
        Ok(vec![num(design::ctrb(&am, &bm)?)])
    });
    it.register("obsv", "obsv(A, C) or obsv(sys) — observability matrix [C; CA; CA²; …]", |_, a, _| {
        let (am, cm, next, _) = ab_args(&a, 'C')?;
        at_most("obsv", next, a.len())?;
        Ok(vec![num(design::obsv(&am, &cm)?)])
    });
    register_next(it);
}

// ------------------------------------------------------------ MIMO, delay, PID, Kalman and plot builtins

fn sigma_plot(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a, 1, nargout)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let w = clip_nyquist(&gs[0], &w);
        return Ok(vec![num(analysis::sigma(&gs[0], &w)?), Value::Num(Matrix::row_vec(w))]);
    }
    let mut fig = axes("Singular values", "frequency [rad/s]", "singular values [dB]");
    fig.xlog = true;
    for (i, g) in gs.iter().enumerate() {
        let w = clip_nyquist(g, &w);
        let sv = analysis::sigma(g, &w)?;
        for r in 0..sv.rows {
            let y = (0..sv.cols).map(|c| 20.0 * sv.get(r, c).log10()).collect();
            fig.series.push(Series { x: w.clone(), y, label: if r == 0 { label(&gs, i) } else { None }, kind: PlotKind::Line });
        }
    }
    it.push_figure(fig);
    Ok(vec![])
}

fn nichols(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, rest) = split_systems(&a, 1, nargout)?;
    let refs: Vec<&Lti> = gs.iter().collect();
    let w = freq_vector(&refs, rest.first())?;
    if nargout > 0 {
        let w = clip_nyquist(&gs[0], &w);
        let (mag, ph) = FreqResp::new(&gs[0])?.bode(&w);
        return Ok(vec![col(mag), col(ph), col(w)]);
    }
    let mut fig = axes("Nichols chart", "open-loop phase [deg]", "open-loop gain [dB]");
    for (i, g) in gs.iter().enumerate() {
        let w = clip_nyquist(g, &w);
        let (mag, ph) = FreqResp::new(g)?.bode(&w);
        let y = mag.iter().map(|m| 20.0 * m.log10()).collect();
        fig.series.push(Series { x: ph, y, label: label(&gs, i), kind: PlotKind::Line });
    }
    // the critical point -180°, 0 dB (and its 360° repeats in view)
    fig.series.push(Series { x: vec![-180.0], y: vec![0.0], label: Some("-180°, 0 dB".into()), kind: PlotKind::Cross });
    it.push_figure(fig);
    Ok(vec![])
}

fn pzmap(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (gs, _) = split_systems(&a, 0, nargout)?;
    if nargout > 0 {
        return Ok(vec![roots_out(&gs[0].poles()?), roots_out(&gs[0].zeros()?)]);
    }
    let mut fig = axes("Pole-zero map", "real axis", "imaginary axis");
    for (i, g) in gs.iter().enumerate() {
        let p = g.poles()?;
        let z = g.zeros()?;
        let suffix = label(&gs, i).map(|l| format!(" ({l})")).unwrap_or_default();
        if !p.is_empty() {
            fig.series.push(Series { x: p.iter().map(|r| r.0).collect(), y: p.iter().map(|r| r.1).collect(), label: Some(format!("poles{suffix}")), kind: PlotKind::Cross });
        }
        if !z.is_empty() {
            fig.series.push(Series { x: z.iter().map(|r| r.0).collect(), y: z.iter().map(|r| r.1).collect(), label: Some(format!("zeros{suffix}")), kind: PlotKind::Scatter });
        }
    }
    if gs.iter().any(|g| g.is_discrete()) {
        let n = 200;
        let th: Vec<f64> = (0..=n).map(|k| 2.0 * std::f64::consts::PI * k as f64 / n as f64).collect();
        fig.series.push(Series { x: th.iter().map(|t| t.cos()).collect(), y: th.iter().map(|t| t.sin()).collect(), label: Some("unit circle".into()), kind: PlotKind::Line });
        fig.axis_equal = true;
    }
    it.push_figure(fig);
    Ok(vec![])
}

fn scalar_opt(a: &[Value], i: usize, default: f64) -> Result<f64> {
    match a.get(i) {
        None => Ok(default),
        Some(Value::Num(m)) if m.is_empty() => Ok(default),
        Some(v) => v.as_scalar(),
    }
}

fn pid_builtin(a: &[Value], standard: bool) -> Result<Vec<Value>> {
    if let Some(Value::Sys(s)) = a.first() {
        at_most("converting a PID controller", 1, a.len())?;
        let Model::Pid { kp, ki, kd, tf, .. } = s.model else {
            return Err(Error::msg("this system is not a PID controller").hint("pidtune(G, \"PID\") designs one for a plant G"));
        };
        let form = if standard { lti::PidForm::Standard } else { lti::PidForm::Parallel };
        return Ok(vec![sys_val(Lti::pid(kp, ki, kd, tf, form, s.ts)?)]);
    }
    let ts = ts_arg(a, 4)?;
    let g = if standard {
        let kp = scalar_opt(a, 0, 1.0)?;
        let ti = scalar_opt(a, 1, f64::INFINITY)?;
        let td = scalar_opt(a, 2, 0.0)?;
        let n = scalar_opt(a, 3, f64::INFINITY)?;
        if ti <= 0.0 || td < 0.0 || n <= 0.0 {
            return Err(Error::msg("pidstd needs Ti > 0, Td ≥ 0 and N > 0").hint("Ti = Inf means no integral action, N = Inf no derivative filter"));
        }
        let ki = if ti.is_infinite() { 0.0 } else { kp / ti };
        let tf = if n.is_infinite() || td == 0.0 { 0.0 } else { td / n };
        Lti::pid(kp, ki, kp * td, tf, lti::PidForm::Standard, ts)?
    } else {
        Lti::pid(scalar_opt(a, 0, 1.0)?, scalar_opt(a, 1, 0.0)?, scalar_opt(a, 2, 0.0)?, scalar_opt(a, 3, 0.0)?, lti::PidForm::Parallel, ts)?
    };
    Ok(vec![sys_val(g)])
}

fn pidtune_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let kind = match a.get(1) {
        Some(Value::Str(s)) => pid::PidType::parse(s)?,
        None => pid::PidType::PI,
        Some(_) => return Err(Error::msg("the controller type must be a string such as \"PID\"")),
    };
    let wc = match a.get(2) {
        None => None,
        Some(Value::Num(m)) if m.is_empty() => None,
        Some(v) => Some(v.as_scalar()?),
    };
    let pm = scalar_opt(&a, 3, 60.0)?;
    if !(0.0..90.0).contains(&pm) || pm == 0.0 {
        return Err(Error::msg("the target phase margin must be between 0 and 90 degrees"));
    }
    let (c, w, achieved) = pid::pidtune(&g, kind, wc, pm)?;
    if nargout == 0 {
        it.print(&format!("{}\n  Crossover {} rad/s, phase margin {} deg\n", c.display("C"), lti::fmt_c(w), lti::fmt_c((achieved * 100.0).round() / 100.0)));
        return Ok(vec![]);
    }
    Ok(vec![sys_val(c), Value::scalar(w), Value::scalar(achieved)])
}

fn kalman_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let g = sys_arg(a, 0)?;
    if g.has_delay() {
        return Err(Error::msg("kalman needs a system without time delays").hint("use pade(sys) first"));
    }
    let (am, b, c, d) = g.ss_data()?;
    let q = arg(a, 1)?.to_matrix()?;
    let r = arg(a, 2)?.to_matrix()?;
    let nq = q.rows;
    if q.cols != nq || nq == 0 || nq > b.cols {
        return Err(Error::msg(format!("Qn must be square with one row per noise input (the last inputs of sys); sys has {} inputs", b.cols))
            .hint("model the process noise w as extra inputs: sys = ss(A, [B G], C, [D H])"));
    }
    let nu = b.cols - nq;
    let (bu, gm) = (la::part(&b, 0, am.rows, 0, nu), la::part(&b, 0, am.rows, nu, b.cols));
    let (du, h) = (la::part(&d, 0, c.rows, 0, nu), la::part(&d, 0, c.rows, nu, b.cols));
    let nn = match a.get(3) {
        Some(v) => v.to_matrix()?,
        None => Matrix::zeros(nq, c.rows),
    };
    if r.rows != c.rows || r.cols != c.rows || nn.rows != nq || nn.cols != c.rows {
        return Err(Error::msg(format!("Rn must be {0}×{0} and Nn {1}×{0} (sys has {0} outputs and {1} noise inputs)", c.rows, nq)));
    }
    // noise on the measurements through H: v̄ = v + H w
    let ht = h.transpose();
    let rb = la::symmetrize(&la::add(&la::add(&r, &mm(&h, &nn)?), &la::add(&mm(&nn.transpose(), &ht)?, &mm(&h, &mm(&q, &ht)?)?)));
    let nb = la::add(&mm(&q, &ht)?, &nn);
    let (l, p) = design::kalman_gain(&am, &gm, &c, &q, &rb, Some(&nb), g.is_discrete())?;
    let n = am.rows;
    let ae = la::sub(&am, &mm(&l, &c)?);
    let be = la::blocks(&[&[&la::sub(&bu, &mm(&l, &du)?), &l]]);
    let ce = la::blocks(&[&[&c], &[&la::eye(n)]]);
    let de = la::blocks(&[&[&du, &Matrix::zeros(c.rows, c.rows)], &[&Matrix::zeros(n, nu), &Matrix::zeros(n, c.rows)]]);
    let est = Lti::ss(ae, be, ce, de, g.ts)?;
    Ok(vec![sys_val(est), num(l), num(p)])
}

fn mm(a: &Matrix, b: &Matrix) -> Result<Matrix> {
    la::mm(a, b)
}

fn register_next(it: &mut Interpreter) {
    it.register(
        "tzero",
        "tzero(sys) or tzero(A, B, C, D) — transmission zeros (invariant zeros of the Rosenbrock pencil); for SISO the same as zero",
        |_, a, _| {
            let z = match a.first() {
                Some(Value::Sys(s)) => {
                    at_most("tzero of a system", 1, a.len())?;
                    s.zeros()?
                }
                _ => {
                    let m = |i: usize| arg(&a, i).and_then(|v| v.to_matrix());
                    let g = Lti::ss(m(0)?, m(1)?, m(2)?, m(3)?, 0.0)?;
                    g.zeros()?
                }
            };
            Ok(vec![roots_out(&z)])
        },
    );
    it.register(
        "pade",
        "sysx = pade(sys, N) — replace time delays with order-N Padé approximations (default N = 3; discrete delays become z^-k).\n  [num, den] = pade(T, N) — coefficients of the approximation of exp(-T s).",
        |_, a, n| {
            let order = scalar_opt(&a, 1, 3.0)?;
            if order < 0.0 || order.fract() != 0.0 || order > 20.0 {
                return Err(Error::msg("the Padé order must be a whole number from 0 to 20"));
            }
            match arg(&a, 0)? {
                Value::Sys(s) => Ok(vec![sys_val(lti::pade(s, order as usize)?)]),
                v => {
                    let t = v.as_scalar()?;
                    if t < 0.0 {
                        return Err(Error::msg("the delay must be zero or positive"));
                    }
                    let (nm, d) = lti::pade_tf(t, order as usize);
                    if n <= 1 {
                        return Ok(vec![sys_val(Lti::tf(&nm, &d, 0.0)?)]);
                    }
                    Ok(vec![Value::Num(Matrix::row_vec(nm)), Value::Num(Matrix::row_vec(d))])
                }
            }
        },
    );
    it.register(
        "pid",
        "C = pid(Kp, Ki, Kd, Tf) — parallel PID controller Kp + Ki/s + Kd s/(Tf s + 1); omitted terms are 0.\n  pid(Kp, Ki, Kd, Tf, Ts) — discrete (forward Euler). pid(C) converts a pidstd controller to parallel form.",
        |_, a, _| pid_builtin(&a, false),
    );
    it.register(
        "pidstd",
        "C = pidstd(Kp, Ti, Td, N) — standard-form PID Kp (1 + 1/(Ti s) + Td s/((Td/N) s + 1)); Ti = Inf: no I, N = Inf: no filter.\n  pidstd(C) converts a parallel pid controller.",
        |_, a, _| pid_builtin(&a, true),
    );
    it.register("piddata", "[Kp, Ki, Kd, Tf] = piddata(C) — parallel PID gains", |_, a, _| {
        match sys_arg(&a, 0)?.model {
            Model::Pid { kp, ki, kd, tf, .. } => Ok(vec![Value::scalar(kp), Value::scalar(ki), Value::scalar(kd), Value::scalar(tf)]),
            _ => Err(Error::msg("piddata needs a PID controller made with pid, pidstd or pidtune")),
        }
    });
    it.register("pidstddata", "[Kp, Ti, Td, N] = pidstddata(C) — standard-form PID parameters", |_, a, _| {
        let g = sys_arg(&a, 0)?;
        ["kp", "ti", "td", "n"].iter().map(|f| get_field(&g, f)).collect()
    });
    it.register(
        "pidtune",
        "C = pidtune(G, type) — tune a PID controller (type \"P\", \"I\", \"PI\" (default), \"PD\", \"PDF\", \"PID\", \"PIDF\")\n  for the plant G by loop shaping: the loop C·G crosses 0 dB at wc with a 60° phase margin.\n  pidtune(G, type, wc) sets the crossover (rad/s); pidtune(G, type, wc, PM) the phase margin (deg; wc = [] picks it).\n  [C, wc, PM] = pidtune(...) also returns the crossover and the phase margin reached.",
        pidtune_builtin,
    );
    it.register(
        "lqe",
        "[L, P, E] = lqe(A, G, C, Q, R) — Kalman estimator gain for x' = Ax + Bu + Gw, y = Cx + Du + v\n  with noise covariances E[ww'] = Q, E[vv'] = R: x̂' = Ax̂ + Bu + L(y - Cx̂ - Du). P is the error covariance, E = eig(A - LC).",
        |_, a, _| {
            let m = |i: usize| arg(&a, i).and_then(|v| v.to_matrix());
            let (am, c) = (m(0)?, m(2)?);
            let nn = match a.get(5) {
                Some(v) => Some(v.to_matrix()?),
                None => None,
            };
            let (l, p) = design::kalman_gain(&am, &m(1)?, &c, &m(3)?, &m(4)?, nn.as_ref(), false)?;
            let e = la::eigs(&la::sub(&am, &mm(&l, &c)?))?;
            Ok(vec![num(l), num(p), roots_out(&e)])
        },
    );
    it.register(
        "kalman",
        "[kest, L, P] = kalman(sys, Qn, Rn) — Kalman filter for sys = ss(A, [B G], C, [D H]), whose last inputs are the\n  process noise w (E[ww'] = Qn); Rn = E[vv'] for the measurement noise; kalman(sys, Qn, Rn, Nn) with E[wv'] = Nn.\n  kest has inputs [u; y] and outputs [ŷ; x̂]. For a discrete sys this is the one-step predictor.",
        |_, a, _| kalman_builtin(&a),
    );
    it.register(
        "sigma",
        "sigma(sys) — singular-value plot of G(jw) (the MIMO generalization of the Bode magnitude); sigma(sys, w); sigma(G1, G2).\n  [sv, w] = sigma(sys) returns the singular values (one row each, absolute) and the frequencies.",
        sigma_plot,
    );
    it.register(
        "nichols",
        "nichols(sys) — Nichols chart: open-loop gain (dB) against phase (deg); nichols(sys, w); nichols(G1, G2).\n  [mag, phase, w] = nichols(sys) returns the data.",
        nichols,
    );
    it.register(
        "pzmap",
        "pzmap(sys) — pole-zero map (x poles, o zeros; MIMO: transmission zeros); pzmap(G1, G2) overlays.\n  [p, z] = pzmap(sys) returns the poles and zeros.",
        pzmap,
    );
    register_more(it);
}

// ------------------------------------------------------------ identification, reduction, loop analysis

fn order(a: &[Value], i: usize, what: &str) -> Result<usize> {
    let v = arg(a, i).map_err(|_| Error::msg(format!("missing {what}")))?.as_scalar()?;
    if v < 0.0 || v.fract() != 0.0 || v > 50.0 {
        return Err(Error::msg(format!("{what} must be a whole number from 0 to 50")));
    }
    Ok(v as usize)
}

fn hsvd_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let h = reduce::hsvd(&g)?;
    if nargout > 0 {
        return Ok(vec![col(h)]);
    }
    let nu = h.iter().filter(|v| v.is_infinite()).count();
    let title = if nu > 0 { format!("Hankel singular values ({nu} unstable mode{} not shown)", if nu == 1 { "" } else { "s" }) } else { "Hankel singular values".into() };
    let mut fig = axes(&title, "state", "singular value");
    let fin: Vec<f64> = h.iter().copied().filter(|v| v.is_finite()).collect();
    fig.ylog = fin.iter().all(|v| *v > 0.0) && !fin.is_empty();
    fig.series.push(Series { x: (nu + 1..=h.len()).map(|k| k as f64).collect(), y: fin, label: None, kind: PlotKind::Bar });
    it.push_figure(fig);
    Ok(vec![])
}

/// A 1×1 struct with the given fields.
fn record(fields: Vec<(&str, Value)>) -> Value {
    crate::containers::struct_val(crate::containers::StructArray::scalar(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

/// All loop transfer functions as a struct, as MATLAB's loopsens returns them.
fn loopsens_struct(p: &Lti, c: &Lti) -> Result<Value> {
    let side = |l: &Lti| -> Result<(Lti, Lti)> {
        let n = l.io().0;
        let eye = Lti::gain_matrix(&Matrix::eye(n, n), l.ts);
        Ok((lti::feedback(&eye, l, -1.0)?, lti::feedback(l, &eye, -1.0)?))
    };
    let lo = lti::series(c, p)?;
    let li = lti::series(p, c)?;
    let (so, to) = side(&lo)?;
    let (si, ti) = side(&li)?;
    let psi = lti::feedback(p, c, -1.0)?;
    let cso = lti::feedback(c, p, -1.0)?;
    // closed-loop poles: of a Padé model when the loop has delays
    let rational = lti::pade(&to, 6)?;
    let poles = rational.poles()?;
    let stable = analysis::is_stable(&rational)?;
    Ok(record(vec![
        ("Si", sys_val(si)),
        ("Ti", sys_val(ti)),
        ("Li", sys_val(li)),
        ("So", sys_val(so)),
        ("To", sys_val(to)),
        ("Lo", sys_val(lo)),
        ("PSi", sys_val(psi)),
        ("CSo", sys_val(cso)),
        ("Poles", roots_out(&poles)),
        ("Stable", Value::boolean(stable)),
    ]))
}

fn loopsens_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let p = sys_arg(a, 0)?;
    let c = sys_arg(a, 1)?;
    let input = match method_str(a, 2)?.as_deref() {
        None | Some("output") => false,
        Some("input") => true,
        Some(other) => return Err(Error::msg(format!("unknown side \"{other}\"")).hint("use \"output\" (default) or \"input\"")),
    };
    // loop broken at the plant output (Lo = P C) or input (Li = C P)
    let l = if input { lti::series(&p, &c)? } else { lti::series(&c, &p)? };
    let n = l.io().0;
    let eye = Lti::gain_matrix(&Matrix::eye(n, n), l.ts);
    let sens = lti::feedback(&eye, &l, -1.0)?;
    let comp = lti::feedback(&l, &eye, -1.0)?;
    let ps = lti::feedback(&p, &c, -1.0)?;
    let cs = lti::feedback(&c, &p, -1.0)?;
    Ok(vec![sys_val(sens), sys_val(comp), sys_val(l), sys_val(ps), sys_val(cs)])
}

fn allmargin_builtin(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let g = sys_arg(&a, 0)?;
    let (gms, pms) = analysis::all_margins(&g)?;
    let dms: Vec<(f64, f64)> = pms.iter().map(|&(pm, w)| (analysis::delay_margin(pm, w, g.ts), w)).collect();
    let stable = analysis::closed_loop_stable(&g);
    let row = |v: &[(f64, f64)], k: usize| Value::Num(Matrix::row_vec(v.iter().map(|x| if k == 0 { x.0 } else { x.1 }).collect()));
    if nargout == 1 {
        return Ok(vec![record(vec![
            ("GainMargin", row(&gms, 0)),
            ("GMFrequency", row(&gms, 1)),
            ("PhaseMargin", row(&pms, 0)),
            ("PMFrequency", row(&pms, 1)),
            ("DelayMargin", row(&dms, 0)),
            ("DMFrequency", row(&dms, 1)),
            ("Stable", Value::boolean(stable)),
        ])]);
    }
    if nargout > 1 {
        return Ok(vec![row(&gms, 0), row(&gms, 1), row(&pms, 0), row(&pms, 1), row(&dms, 0), row(&dms, 1), Value::boolean(stable)]);
    }
    let f = |x: f64| lti::fmt_c((x * 10000.0).round() / 10000.0);
    let list = |v: &[(f64, f64)], unit: &str, conv: &dyn Fn(f64) -> f64| {
        if v.is_empty() {
            "    none\n".to_string()
        } else {
            v.iter().map(|&(m, w)| format!("    {} {unit} at {} rad/s\n", f(conv(m)), f(w))).collect()
        }
    };
    let dunit = if g.is_discrete() { "samples" } else { "s" };
    it.print(&format!(
        "  Gain margins (phase crossovers):\n{}  Phase margins (gain crossovers):\n{}  Delay margins:\n{}  Closed loop stable: {}\n",
        list(&gms, "dB", &|m| 20.0 * m.log10()),
        list(&pms, "deg", &|m| m),
        list(&dms, dunit, &|m| m),
        if stable { "yes" } else { "no" }
    ));
    Ok(vec![])
}

fn register_more(it: &mut Interpreter) {
    register_robust(it);
    register_uncertain(it);
    register_noise(it);
    register_frd(it);
    it.register(
        "arx",
        "[G, fit] = arx(y, u, Ts, [na nb nk]) — ARX model y[k] + a1 y[k-1] + … = b1 u[k-nk] + … fitted by least squares\n  to sampled output y and input u; G is a discrete transfer function, fit the simulation fit in percent.\n  arx(data, orders) takes an iddata object. MIMO data (y N×ny, u N×nu, columns are channels): [na nb nk] gives every\n  output na own past values (A diagonal) and every input nb terms after nk steps; or a ny×(ny+2nu) matrix [na nb nk]\n  with na ny×ny (cross terms allowed), nb and nk ny×nu, or \"na\", na, \"nb\", nb, \"nk\", nk. Each output is fitted by\n  least squares on its own; G = A⁻¹B is a transfer-function matrix and fit has one value per output. G keeps the noise\n  model H = A⁻¹ (G.NoiseModel), used by predict, resid and compare with a horizon.",
        iddata::arx_builtin,
    );
    it.register(
        "recursiveARX",
        "obj = recursiveARX([na nb nk]) — online ARX estimator: [A, B, yhat] = obj(y, u) (or step(obj, y, u)) takes the\n  newest output and input samples, updates the parameters and returns A = [1 a1 … a_na], B = [0 … 0 b1 … b_nb] (nk zeros;\n  one row per input) and yhat, the output predicted before the update. Several rows of y and u are processed in turn\n  (yhat then has one value per row). Options: \"EstimationMethod\" \"ForgettingFactor\" (default, with \"ForgettingFactor\",\n  λ = 1), \"KalmanFilter\" (\"ProcessNoiseCovariance\", 0.1, \"NoiseCovariance\", 1), \"NormalizedGradient\" or \"Gradient\"\n  (\"AdaptationGain\", 1; \"NormalizationBias\", eps); \"InitialA\", \"InitialB\", \"InitialParameterCovariance\" (10000).\n  Properties: A, B, ParameterCovariance, EstimationEnabled (settable, false freezes the parameters), ForgettingFactor.\n  reset(obj) goes back to the initial values. The object is a handle: copies share it.",
        |_, a, _| Ok(vec![recursive::recursive_arx(&a)?]),
    );
    it.register(
        "recursiveLS",
        "obj = recursiveLS(np) — online least squares for y = H θ: [theta, yhat] = obj(y, H) (or step(obj, y, H)) takes a\n  sample y and its 1×np regressor row H, updates θ and returns it with the prediction yhat = H θ made before the update.\n  recursiveLS(np, theta0) starts from theta0. Options as recursiveARX (\"EstimationMethod\", \"ForgettingFactor\", …,\n  \"InitialParameters\", \"InitialParameterCovariance\"). Properties: Parameters, ParameterCovariance, EstimationEnabled.",
        |_, a, _| Ok(vec![recursive::recursive_ls(&a)?]),
    );
    it.register(
        "nlarx",
        "sys = nlarx(data, [na nb nk]) — nonlinear ARX model y(t) = f(y(t-1) … y(t-na), u(t-nk) … u(t-nk-nb+1)) fitted to iddata\n  (one output; nb and nk one per input), f a sigmoid network with 10 units. nlarx(data, orders, idSigmoidNetwork(n)) sets\n  the units; nlarx(data, orders, idLinear) (or \"linear\") makes f linear, the same model as arx. nlarx(y, u, Ts, orders)\n  also works. The fit minimises the one-step prediction error (the default \"prediction\" focus) from a least-squares\n  start with units spread over the data, and is repeatable (no random seed involved).\n  Use with compare(data, sys) (simulation), compare(data, sys, k) and predict(sys, data, k); the first samples (the\n  largest lag) start the model from the measured outputs. Properties: Regressors, OutputFcn, NumberOfUnits, FitPercent,\n  na, nb, nk, Ts. MATLAB's default output function is a wavelet network, which is not available here.",
        |_, a, _| Ok(vec![nlarx::nlarx_builtin(&a)?]),
    );
    it.register(
        "idSigmoidNetwork",
        "f = idSigmoidNetwork(n) — a sigmoid-network output function with n units (default 10), for nlarx(data, orders, f)",
        |_, a, _| {
            let n = match a.first() {
                Some(v) => v.as_scalar()?,
                None => 10.0,
            };
            if !((1.0..=100.0).contains(&n) && n.fract() == 0.0) {
                return Err(Error::msg("the number of units must be a whole number from 1 to 100"));
            }
            Ok(vec![nlarx::fcn_value("idSigmoidNetwork", Some(n as usize))])
        },
    );
    it.register(
        "idLinear",
        "f = idLinear — a linear output function, for nlarx(data, orders, f)",
        |_, _, _| Ok(vec![nlarx::fcn_value("idLinear", None)]),
    );
    it.register(
        "reset",
        "reset(obj) — put an online estimator (recursiveARX, recursiveLS) back to its initial parameters and covariance",
        |_, a, _| match a.first().and_then(recursive::of) {
            Some(est) => {
                est.reset();
                Ok(vec![])
            }
            None => Err(Error::msg("reset needs a recursiveARX or recursiveLS object")),
        },
    );
    it.register(
        "rarx",
        "[thm, yhat, P, phi] = rarx(z, [na nb nk], adm, adg) — ARX parameters estimated recursively over data z = [y u] (or an\n  iddata): row t of thm is θ = [a1 … a_na b1 … b_nb] after sample t, yhat the predictions made before each update, P the\n  final covariance and phi the last regressor. adm: \"ff\" forgetting factor (adg = λ, default 1), \"kf\" Kalman filter\n  (adg = R1), \"ng\" normalized gradient or \"ug\" gradient (adg = gain). rarx(z, orders, adm, adg, th0, P0) sets the start.",
        |_, a, _| recursive::rarx(&a),
    );
    it.register(
        "iddata",
        "data = iddata(y, u, Ts) — sampled data for identification: y N×ny outputs, u N×nu inputs (columns are channels; a\n  vector is one channel), sample time Ts (default 1). iddata(y, [], Ts) is a time series. Options \"OutputName\" and\n  \"InputName\" (cell arrays of text). data.OutputData (data.y), InputData (u), Ts, OutputName, InputName, SamplingInstants;\n  data(k) selects samples, data(k, outputs, inputs) also channels. Properties are read-only: build a new object to change\n  them. Use with arx, oe, armax, tfest, compare, predict and resid.\n  Example: data = iddata((1:5)', ones(5, 1), 0.1); data.Ts gives 0.1.",
        iddata::iddata_builtin,
    );
    it.register(
        "oe",
        "[sys, fit] = oe(data, [nb nf nk]) — output-error model y = B(q)/F(q) u[k-nk] + e: nb numerator terms, nf poles (F\n  monic), nk samples of input delay, fitted by minimising the simulation error (Levenberg–Marquardt from an ARX\n  start). oe(y, u, Ts, orders) also works. MIMO data: [nb nf nk] for every pair, or a ny×3nu matrix [nb nf nk], or\n  \"nb\", nb, \"nf\", nf, \"nk\", nk; each output is fitted on its own. sys is a discrete transfer function (no noise\n  model: predict equals simulation); fit is the simulation fit in percent, one per output.",
        |_, a, _| iddata::polyest_builtin(&a, "oe"),
    );
    it.register(
        "armax",
        "[sys, fit] = armax(data, [na nb nc nk]) — ARMAX model A(q) y = B(q) u[k-nk] + C(q) e (A and C monic, C stable),\n  fitted by minimising the one-step prediction error (Levenberg–Marquardt from a Hannan–Rissanen start).\n  armax(y, u, Ts, orders) also works; armax(data, [na nc]) for a time series (ARMA, no inputs). Several inputs: [na nb1 … nbm nc nk1 … nkm]; MIMO data: a ny×(ny+2nu+1)\n  matrix [na nb nc nk] with na diagonal, or \"na\", \"nb\", \"nc\", \"nk\" pairs; each output is fitted on its own.\n  sys is G = B/A with the noise model H = C/A (shown, and used by predict, resid and compare with a horizon);\n  fit is the simulation fit in percent, one per output.",
        |_, a, _| iddata::polyest_builtin(&a, "armax"),
    );
    it.register(
        "bj",
        "[sys, fit] = bj(data, [nb nc nd nf nk]) — Box–Jenkins model y = B(q)/F(q) u[k-nk] + C(q)/D(q) e: separate\n  dynamics for the input (B/F) and the noise (C/D, both monic and stable), fitted by minimising the one-step\n  prediction error (from an output-error fit and an ARMA fit of its residuals). bj(y, u, Ts, orders) also works.\n  Several inputs: [nb1 … nbm nc nd nf1 … nfm nk1 … nkm]; MIMO data: a ny×(3nu+2) matrix, or \"nb\", \"nc\", \"nd\",\n  \"nf\", \"nk\" pairs; each output is fitted on its own. sys is G = B/F with the noise model H = C/D.",
        |_, a, _| iddata::polyest_builtin(&a, "bj"),
    );
    it.register(
        "ar",
        "[sys, fit] = ar(y, n) — AR model A(q) y = e of order n for a time series (a vector, sample time 1, or an iddata\n  object without inputs). ar(y, n, method): \"fb\" forward-backward least squares (default), \"ls\" forward least\n  squares, \"yw\" Yule–Walker, \"burg\". sys is a time-series model (no inputs; its noise model is H = 1/A); fit is\n  the one-step prediction fit in percent. ARMA models: armax(data, [na nc]).",
        |_, a, _| iddata::ar_builtin(&a),
    );
    it.register(
        "compare",
        "compare(data, sys) — plot the measured outputs of an iddata object with the model's simulated outputs and the fit\n  100 (1 - |y - ŷ| / |y - mean(y)|) in percent (NRMSE, as MATLAB); compare(data, sys1, sys2, …) overlays models;\n  compare(data, sys, k) compares k-step ahead predictions instead (Inf: simulation, the default).\n  [y, fit, x0] = compare(...) returns the model output as iddata, the fit per output and the initial state;\n  several models give cell arrays. \"InitialCondition\": \"e\" (estimated by least squares, the default), \"z\" (zero)\n  or a vector of states.",
        idpredict::compare_builtin,
    );
    it.register(
        "predict",
        "yp = predict(sys, data, k) — k-step ahead prediction of the outputs (default k = 1) as an iddata object, using\n  the outputs up to k samples back. Models with a noise model (arx, armax) predict through their Kalman form; others\n  (tf, ss, tfest, oe) predict by simulation. k = Inf simulates. [yp, x0] = predict(...) also returns the initial\n  state; \"InitialCondition\" as in compare. Without outputs it plots the data and the prediction.",
        idpredict::predict_builtin,
    );
    it.register(
        "resid",
        "resid(data, sys) — residual analysis: the one-step prediction errors e of the model, plotted as the\n  autocorrelation of e (lags 0 to 25) and the cross-correlation of each input with e (lags -25 to 25), with 99 %\n  confidence bands: bars outside them hint at a model that misses dynamics. resid(data, sys, \"corr\", M) or\n  \"MaxLag\", M sets the lags. [E, R] = resid(...) returns the residuals as iddata (with the inputs) and R, the\n  (M+1)×(ny+nu)×(ny+nu) covariances R(k+1, i, j) = Σ z_i(t) z_j(t-k) / N of z = [e u].",
        idpredict::resid_builtin,
    );
    it.register(
        "tfest",
        "[G, fit] = tfest(y, u, Ts, np) — continuous transfer function with np poles fitted to output y and input u\n  sampled every Ts (zero-order hold), by output-error least squares; tfest(y, u, Ts, np, nz) sets the zeros\n  (default np - 1). fit is the simulation fit in percent.\n  tfest(data, np, nz) takes an iddata object. MIMO data: np and nz are one number or ny×nu matrices (the poles and\n  zeros of each G(i, j)); each output is fitted on its own, with all inputs together, and fit has one value per output.\n  Delays: tfest(data, np, nz, iodelay), one per input or an ny×nu matrix (one per input-output pair, kept as\n  IODelay), or \"InputDelay\", d (one per input, the same for every output); seconds; NaN estimates a delay (whole samples from ARX models, then the fraction by the fit's error).\n  tfest(H, np[, nz]) fits frequency-response data H (an frd model; continuous or discrete as H is), stable poles.",
        |_, a, _| {
            if let Some(Value::Sys(h)) = a.first() {
                if !lti::is_frd(h) {
                    return Err(Error::msg("tfest estimates a model from data: give y, u, Ts or an frd model").hint("tfest(y, u, Ts, np) or tfest(frd(resp, w), np)"));
                }
                crate::arity::at_most("tfest", 3, a.len())?;
                let np = order(&a, 1, "the number of poles")?;
                let nz = if a.len() > 2 { order(&a, 2, "the number of zeros")? } else { np.saturating_sub(1) };
                let (g, fit) = frd::tfest(h, np, nz)?;
                return Ok(vec![sys_val(g), Value::scalar(fit)]);
            }
            iddata::tfest_data(&a)
        },
    );
    it.register(
        "hsvd",
        "hsvd(sys) — bar chart of the Hankel singular values (the energy of each balanced state);\n  h = hsvd(sys) returns them, largest first. Small values mark states balred can remove.",
        hsvd_builtin,
    );
    it.register(
        "balred",
        "rsys = balred(sys, r) — reduce a system to r states by balanced truncation, keeping the DC gain\n  (singular perturbation); balred(sys, r, \"truncate\") keeps the high-frequency behaviour instead.\n  Unstable modes are kept exactly and only the stable part is reduced (r counts both).",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let r = order(&a, 1, "the reduced order")?;
            let match_dc = match method_str(&a, 2)?.as_deref() {
                None | Some("matchdc") => true,
                Some("truncate") => false,
                Some(other) => return Err(Error::msg(format!("unknown method \"{other}\"")).hint("use \"matchdc\" (default) or \"truncate\"")),
            };
            Ok(vec![sys_val(reduce::balred(&g, r, match_dc)?)])
        },
    );
    it.register(
        "loopsens",
        "loops = loopsens(P, C) — struct of the loop transfer functions: Si, Ti, Li (loop broken at the plant input),\n  So, To, Lo (at the output), PSi, CSo, the closed-loop Poles and whether it is Stable.\n  [S, T, L, PS, CS] = loopsens(P, C) — loop transfer functions of the unity-feedback loop with plant P and\n  controller C, broken at the plant output: L = P C, S = 1/(1 + L), T = L/(1 + L), PS = P/(1 + C P) (load\n  disturbance to output) and CS = C/(1 + P C) (reference to control signal). loopsens(P, C, \"input\") breaks the loop at the\n  plant input (L = C P); the two sides only differ for MIMO loops.",
        |_, a, n| {
            if n <= 1 && a.len() == 2 {
                return Ok(vec![loopsens_struct(&sys_arg(&a, 0)?, &sys_arg(&a, 1)?)?]);
            }
            loopsens_builtin(&a)
        },
    );
    it.register(
        "allmargin",
        "allmargin(L) — every gain, phase and delay margin of the loop L, and whether the closed loop is stable.\n  S = allmargin(L) returns a struct (GainMargin, GMFrequency, PhaseMargin, PMFrequency, DelayMargin,\n  DMFrequency, Stable); [Gm, Wcg, Pm, Wcp, Dm, Wdm, stable] = allmargin(L) returns them (rows; Dm in seconds, in samples if discrete).",
        allmargin_builtin,
    );
}

// ------------------------------------------------------------ robust control

/// An optional matrix argument: absent or [] gives None.
fn opt_matrix(a: &[Value], i: usize) -> Result<Option<Matrix>> {
    match a.get(i) {
        None => Ok(None),
        Some(v) => {
            let m = v.to_matrix()?;
            Ok(if m.is_empty() { None } else { Some(m) })
        }
    }
}

/// An optional system argument: absent or [] gives None.
fn opt_sys(a: &[Value], i: usize) -> Result<Option<Lti>> {
    match a.get(i) {
        None => Ok(None),
        Some(Value::Num(m)) if m.is_empty() => Ok(None),
        Some(_) => sys_arg(a, i).map(Some),
    }
}

fn riccati_builtin(a: &[Value], discrete: bool) -> Result<Vec<Value>> {
    let m = |i: usize, what: &str| -> Result<Matrix> { arg(a, i).map_err(|_| Error::msg(format!("missing {what}")))?.to_matrix() };
    let (am, bm, q) = (m(0, "A")?, m(1, "B")?, m(2, "Q")?);
    let r = match opt_matrix(a, 3)? {
        Some(r) => r,
        None => Matrix::eye(bm.cols, bm.cols),
    };
    let s = opt_matrix(a, 4)?;
    let e = opt_matrix(a, 5)?;
    let (x, k, l) = if discrete {
        riccati::idare(&am, &bm, &q, &r, s.as_ref(), e.as_ref())?
    } else {
        let g = opt_matrix(a, 6)?;
        riccati::icare(&am, &bm, &q, &r, s.as_ref(), e.as_ref(), g.as_ref())?
    };
    Ok(vec![num(x), num(k), roots_out(&l)])
}

fn synth_dims(a: &[Value], p: &Lti) -> Result<(usize, usize)> {
    let (pp, pm) = p.io();
    let ny = match a.get(1) { Some(v) => v.as_scalar()? as usize, None => 1 };
    let nu = match a.get(2) { Some(v) => v.as_scalar()? as usize, None => 1 };
    if ny >= pp || nu >= pm {
        return Err(Error::msg(format!("P has {pp} outputs and {pm} inputs: nmeas must be below {pp} and ncont below {pm}"))
            .hint("the measurements are the last nmeas outputs of P and the controls its last ncont inputs"));
    }
    Ok((ny, nu))
}

fn register_robust(it: &mut Interpreter) {
    it.register(
        "hinfnorm",
        "[n, w] = hinfnorm(sys) — H∞ norm: the peak gain over frequency (largest singular value for MIMO\n  systems) and the frequency w where it occurs. Inf for unstable systems. Same as norm(sys, Inf).",
        |_, a, _| {
            let (n, w) = robust::hinfnorm(&sys_arg(&a, 0)?)?;
            Ok(vec![Value::scalar(n), Value::scalar(w)])
        },
    );
    it.register(
        "hankelsv",
        "hankelsv(sys) — bar chart of the Hankel singular values; h = hankelsv(sys) returns them, largest first.\n  The largest is the Hankel norm. Same as hsvd.",
        hsvd_builtin,
    );
    it.register(
        "icare",
        "[X, K, L] = icare(A, B, Q, R, S, E, G) — stabilizing solution of the general continuous Riccati equation\n  E'XA + A'XE - (E'XB + S) R⁻¹ (B'XE + S') + Q + E'XGXE = 0. R may be indefinite (as in H∞ problems);\n  S, E, G are optional ([] skips one). K = R⁻¹(B'XE + S') and L the closed-loop eigenvalues eig(A - BK, E).",
        |_, a, _| riccati_builtin(&a, false),
    );
    it.register(
        "idare",
        "[X, K, L] = idare(A, B, Q, R, S, E) — stabilizing solution of the general discrete Riccati equation\n  E'XE = A'XA - (A'XB + S)(B'XB + R)⁻¹(B'XA + S') + Q. S and E are optional ([] skips one).\n  K = (B'XB + R)⁻¹(B'XA + S') and L the closed-loop eigenvalues.",
        |_, a, _| riccati_builtin(&a, true),
    );
    it.register(
        "lft",
        "T = lft(P, K) — lower linear fractional transformation: close the last outputs of P through K back to the\n  last inputs of P (as many as K has inputs and outputs). T maps the remaining inputs to the remaining outputs.",
        |_, a, _| Ok(vec![sys_val(robust::lft(&sys_arg(&a, 0)?, &sys_arg(&a, 1)?)?)]),
    );
    it.register(
        "hinfsyn",
        "[K, CL, gamma] = hinfsyn(P, nmeas, ncont) — H∞-optimal controller for the generalized plant P, whose last\n  nmeas outputs are measurements and last ncont inputs controls. CL = lft(P, K) and gamma its H∞ norm, within\n  1% of the best possible. hinfsyn(P, nmeas, ncont, gamma) asks for a controller achieving that level.",
        |_, a, _| {
            let p = sys_arg(&a, 0)?;
            let (ny, nu) = synth_dims(&a, &p)?;
            let gmax = match a.get(3) { Some(v) => Some(v.as_scalar()?), None => None };
            let (k, cl, g) = robust::hinfsyn(&p, ny, nu, gmax)?;
            Ok(vec![sys_val(k), sys_val(cl), Value::scalar(g)])
        },
    );
    it.register(
        "h2syn",
        "[K, CL, normCL] = h2syn(P, nmeas, ncont) — H2-optimal (LQG) controller for the generalized plant P (last nmeas\n  outputs measured, last ncont inputs controls). CL = lft(P, K) and normCL its H2 norm. P needs D11 = 0.",
        |_, a, _| {
            let p = sys_arg(&a, 0)?;
            let (ny, nu) = synth_dims(&a, &p)?;
            let (k, cl, n) = robust::h2syn(&p, ny, nu)?;
            Ok(vec![sys_val(k), sys_val(cl), Value::scalar(n)])
        },
    );
    it.register(
        "mixsyn",
        "[K, CL, gamma] = mixsyn(G, W1, W2, W3) — mixed-sensitivity H∞ design: K minimizes ‖[W1·S; W2·K·S; W3·T]‖∞\n  for the loop with plant G (S = 1/(1 + GK), T = GK/(1 + GK)). Give [] for an unused weight. gamma ≤ 1\n  means every weighted function stays below 1: |S| < 1/|W1|, |KS| < 1/|W2|, |T| < 1/|W3|.",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let (k, cl, gam) = robust::mixsyn(&g, opt_sys(&a, 1)?.as_ref(), opt_sys(&a, 2)?.as_ref(), opt_sys(&a, 3)?.as_ref())?;
            Ok(vec![sys_val(k), sys_val(cl), Value::scalar(gam)])
        },
    );
    it.register(
        "ncfsyn",
        "[K, CL, gamma] = ncfsyn(G, W1, W2) — Glover–McFarlane loop shaping: shape the loop with weights W1 (plant\n  input) and W2 (output), then robustly stabilize the shaped plant. K is for negative feedback; CL = feedback(G*K, I);\n  1/gamma is the stability margin (above 0.25 is good). W1 and W2 are optional.",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let (k, gam) = robust::ncfsyn(&g, opt_sys(&a, 1)?.as_ref(), opt_sys(&a, 2)?.as_ref())?;
            let n = g.io().0;
            let cl = lti::feedback(&lti::series(&k, &g)?, &Lti::gain_matrix(&Matrix::eye(n, n), g.ts), -1.0)?;
            Ok(vec![sys_val(k), sys_val(cl), Value::scalar(gam)])
        },
    );
}

// ------------------------------------------------------------ uncertain systems

/// A coefficient argument as a system: uncertain values as they are, numbers as static gains.
fn coef_sys(v: &Value) -> Result<Lti> {
    match v {
        Value::Sys(s) => Ok((**s).clone()),
        Value::Num(m) | Value::Bool(m) => Ok(Lti::gain_matrix(m, 0.0)),
        other => Err(Error::msg(format!("expected numbers or uncertain values, got a {}", other.type_name()))),
    }
}

fn name_arg(a: &[Value], what: &str) -> Result<String> {
    match a.first() {
        Some(Value::Str(s)) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(Error::msg(format!("{what} needs a name first")).hint("e.g. ureal(\"k\", 2, \"Percentage\", 20)")),
    }
}

fn ureal_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let name = name_arg(a, "ureal")?;
    let nominal = arg(a, 1).map_err(|_| Error::msg("ureal needs a nominal value"))?.as_scalar()?;
    let (lo, hi) = match (opt_str(a, 2).as_deref(), a.get(3)) {
        (None, _) if a.len() == 2 => (nominal - 1.0, nominal + 1.0),
        (Some("percentage" | "percent"), Some(v)) => {
            let p = v.to_matrix()?;
            let (pl, ph) = if p.numel() == 2 { (p.data[0], p.data[1]) } else { (v.as_scalar()?, v.as_scalar()?) };
            let span = |q: f64| nominal.abs() * q / 100.0;
            (nominal - span(pl.abs()), nominal + span(ph.abs()))
        }
        (Some("plusminus"), Some(v)) => {
            let p = v.to_matrix()?;
            if p.numel() == 2 { (nominal + p.data[0].min(0.0), nominal + p.data[1].max(0.0)) } else { (nominal - v.as_scalar()?.abs(), nominal + v.as_scalar()?.abs()) }
        }
        (Some("range"), Some(v)) => {
            let p = v.to_matrix()?;
            if p.numel() != 2 {
                return Err(Error::msg("give the range as [low high]"));
            }
            (p.data[0], p.data[1])
        }
        _ => return Err(Error::msg("ureal takes the uncertainty as \"Percentage\", \"PlusMinus\" or \"Range\"").hint("e.g. ureal(\"k\", 2, \"Percentage\", 20) or ureal(\"k\", 2, \"Range\", [1 3])")),
    };
    Ok(vec![sys_val(uncertain::ureal(&name, nominal, lo, hi)?)])
}

fn ultidyn_builtin(a: &[Value]) -> Result<Vec<Value>> {
    let name = name_arg(a, "ultidyn")?;
    let size = match a.get(1) {
        Some(Value::Num(m)) => m.clone(),
        _ => Matrix::row_vec(vec![1.0, 1.0]),
    };
    let (rows, cols) = match size.numel() {
        1 => (size.data[0], size.data[0]),
        2 => (size.data[0], size.data[1]),
        _ => return Err(Error::msg("give the size as [outputs inputs]").hint("e.g. ultidyn(\"D\", [1 1])")),
    };
    if rows.fract() != 0.0 || cols.fract() != 0.0 || rows < 1.0 || cols < 1.0 {
        return Err(Error::msg("the size must be whole numbers of at least 1"));
    }
    let mut bound = 1.0;
    let mut ts = 0.0;
    let mut i = if matches!(a.get(1), Some(Value::Num(_))) { 2 } else { 1 };
    while i < a.len() {
        match (opt_str(a, i).as_deref(), a.get(i + 1)) {
            (Some("bound"), Some(v)) => bound = v.as_scalar()?,
            (Some("ts"), Some(v)) => ts = v.as_scalar()?,
            _ => return Err(Error::msg("ultidyn options are \"Bound\" (the gain limit) and \"Ts\"")),
        }
        i += 2;
    }
    Ok(vec![sys_val(uncertain::ultidyn(&name, rows as usize, cols as usize, bound, ts)?)])
}

fn unc_arg(a: &[Value], i: usize) -> Result<Lti> {
    let g = sys_arg(a, i)?;
    if !g.is_unc() {
        return Err(Error::msg(format!("argument {} must be an uncertain system", i + 1)).hint("build one with ureal or ultidyn, e.g. k = ureal(\"k\", 2, \"Percentage\", 20); G = tf(k, [1 k])"));
    }
    uncertain::as_lft(&g)
}

fn unc_data(g: &Lti) -> &uncertain::Unc {
    match &g.model {
        Model::Unc(u) => u,
        _ => unreachable!(),
    }
}

/// Atom values as a struct (real atoms in their own units, dynamics as systems).
fn values_struct(g: &Lti, vals: &[uncertain::Val], t: f64) -> Value {
    let u = unc_data(g);
    let fields = uncertain::named_values(u, vals, t);
    crate::containers::struct_val(crate::containers::StructArray::scalar(fields))
}

fn margin_struct(m: &mu::Margin, keys: [&str; 3]) -> Value {
    record(vec![(keys[0], Value::scalar(m.lower)), (keys[1], Value::scalar(m.upper)), (keys[2], Value::scalar(m.freq))])
}

fn pct(x: f64) -> String {
    if x.is_infinite() { "∞".into() } else { format!("{}%", lti::fmt_c((x * 1000.0).round() / 10.0)) }
}

fn rand_of(it: &mut Interpreter) -> uncertain::Rand<'_> {
    uncertain::Rand(&mut it.rng_state)
}

/// Nominal model, random instances and a worst-case one, for plots of uncertain systems.
fn expand_for_plot(it: &mut Interpreter, gs: Vec<Lti>) -> Result<(Vec<Lti>, Vec<Option<String>>)> {
    if !gs.iter().any(|g| g.is_unc()) {
        let labels = (0..gs.len()).map(|i| label(&gs, i)).collect();
        return Ok((gs, labels));
    }
    let mut out = Vec::new();
    let mut labels = Vec::new();
    for (i, g) in gs.iter().enumerate() {
        let tag = |what: &str| if gs.len() > 1 { format!("system {}, {what}", i + 1) } else { what.to_string() };
        if !g.is_unc() {
            out.push(g.clone());
            labels.push(label(&gs, i));
            continue;
        }
        let g = &uncertain::as_lft(g)?;
        let u = unc_data(g);
        let mut rnd = rand_of(it);
        for k in 0..20 {
            let v = uncertain::random_vals(u, g.ts, &mut rnd)?;
            out.push(uncertain::instance(u, g.ts, &v, 1.0)?);
            labels.push((k == 0).then(|| tag("samples")));
        }
        if let Ok((v, _)) = mu::worst_instance(g, &mut rnd) {
            out.push(uncertain::instance(u, g.ts, &v, 1.0)?);
            labels.push(Some(tag("worst case")));
        }
        out.push(g.nominal()?);
        labels.push(Some(tag("nominal")));
    }
    Ok((out, labels))
}

fn register_uncertain(it: &mut Interpreter) {
    it.register(
        "ureal",
        "k = ureal(name, nominal, \"Percentage\", p) — uncertain real parameter within ±p % of the nominal value;\n  \"PlusMinus\", d (or [dlow dhigh]) or \"Range\", [low high] give the range otherwise (default ±1). Use it like a number:\n  G = tf(k, [1 k]), A = [-k 1; 0 -2], k*G … build uncertain systems. See usample, robstab, wcgain.",
        |_, a, _| ureal_builtin(&a),
    );
    it.register(
        "ultidyn",
        "D = ultidyn(name, [outputs inputs]) — uncertain linear dynamics: any stable system with peak gain ≤ 1;\n  ultidyn(name, size, \"Bound\", b) for gain ≤ b. Models unmodeled dynamics, e.g. G*(1 + W*D) for a\n  multiplicative uncertainty with weight W. Option \"Ts\" makes it discrete.",
        |_, a, _| ultidyn_builtin(&a),
    );
    it.register(
        "uss",
        "usys = uss(A, B, C, D) — uncertain state-space model from matrices that contain ureal values; uss(A, B, C, D, Ts)\n  is discrete. uss(sys) returns sys as a state-space model.",
        |_, a, _| {
            if a.len() == 1 {
                let g = sys_arg(&a, 0)?;
                return Ok(vec![sys_val(if g.is_unc() { g } else { g.to_kind(Kind::Ss)? })]);
            }
            if a.len() < 4 {
                return Err(Error::msg("uss needs A, B, C and D").hint("or uss(sys)"));
            }
            Ok(vec![sys_val(uncertain::ss(&coef_sys(&a[0])?, &coef_sys(&a[1])?, &coef_sys(&a[2])?, &coef_sys(&a[3])?, ts_arg(&a, 4)?)?)])
        },
    );
    it.register(
        "usample",
        "[G, values] = usample(usys) — a random instance of an uncertain system (and the values drawn, as a struct);\n  usample(usys, N) returns N instances in a cell array. Repeatable after rng(seed).",
        |it, a, _| {
            let g = unc_arg(&a, 0)?;
            let n = match a.get(1) {
                Some(v) => v.as_scalar()?,
                None => 1.0,
            };
            if n < 1.0 || n.fract() != 0.0 || n > 10000.0 {
                return Err(Error::msg("N must be a whole number from 1 to 10000"));
            }
            let u = unc_data(&g);
            let mut rnd = rand_of(it);
            let mut sys = Vec::new();
            let mut vals = Vec::new();
            for _ in 0..n as usize {
                let v = uncertain::random_vals(u, g.ts, &mut rnd)?;
                sys.push(sys_val(uncertain::instance(u, g.ts, &v, 1.0)?));
                vals.push(values_struct(&g, &v, 1.0));
            }
            if n == 1.0 {
                return Ok(vec![sys.remove(0), vals.remove(0)]);
            }
            use crate::containers::{cell_val, CellArray};
            Ok(vec![cell_val(CellArray::column(sys)), cell_val(CellArray::column(vals))])
        },
    );
    it.register(
        "usubs",
        "G = usubs(usys, name, value, …) — replace uncertain elements by values (a number for ureal, a system for\n  ultidyn); usubs(usys, S) takes the values from a struct, such as the wcu output of robstab or wcgain.\n  Elements not named stay uncertain.",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let mut subs = Vec::new();
            let mut add = |name: &str, v: &Value| -> Result<()> {
                subs.push((
                    name.to_string(),
                    match v {
                        Value::Sys(s) if s.is_static() && !s.is_unc() && s.io() == (1, 1) => uncertain::SubVal::Real(s.ss_data()?.3.data[0]),
                        Value::Sys(s) => uncertain::SubVal::Sys((**s).clone()),
                        other => uncertain::SubVal::Real(other.as_scalar()?),
                    },
                ));
                Ok(())
            };
            match a.get(1) {
                Some(Value::Struct(st)) => {
                    for (name, _) in st.fields.iter().zip(0..) {
                        if let Some(v) = st.get(0, name) {
                            add(name, v)?;
                        }
                    }
                }
                _ => {
                    let mut i = 1;
                    while i < a.len() {
                        let Some(Value::Str(name)) = a.get(i) else {
                            return Err(Error::msg("give name, value pairs or a struct").hint("e.g. usubs(G, \"k\", 2.2)"));
                        };
                        let v = arg(&a, i + 1).map_err(|_| Error::msg(format!("missing the value for \"{name}\"")))?;
                        add(name, v)?;
                        i += 2;
                    }
                }
            }
            Ok(vec![sys_val(uncertain::substitute(&g, &subs)?)])
        },
    );
    it.register(
        "robstab",
        "[marg, wcu] = robstab(usys) — robust stability margin of an uncertain system: marg.LowerBound is the factor by which\n  the modeled uncertainty can grow with the system guaranteed stable (from μ upper bounds), marg.UpperBound the size of\n  a destabilizing perturbation found (wcu holds its values; usubs(usys, wcu) gives that system), and\n  marg.CriticalFrequency where it goes unstable. A margin above 1 means robustly stable. Without outputs it prints a report.\n  On an uncertain frd model the bounds hold at its frequencies; with real parameters only, μ's lower bound finds no\n  perturbation there (they make the loop singular between frequencies), so UpperBound is Inf.",
        |it, a, n| {
            let g = unc_arg(&a, 0)?;
            let m = mu::robstab(&g, &mut rand_of(it))?;
            let wcu = match &m.worst {
                Some((v, t)) => values_struct(&g, v, *t),
                None => record(vec![]),
            };
            if n == 0 {
                let mut s = String::new();
                if m.lower >= 1.0 {
                    s.push_str("The system is robustly stable for the modeled uncertainty.\n");
                } else if m.upper < 1.0 {
                    s.push_str("The system is not robustly stable for the modeled uncertainty.\n");
                } else {
                    s.push_str("Robust stability for the modeled uncertainty could not be decided.\n");
                }
                s.push_str(&format!(" -- It can tolerate up to {} of the modeled uncertainty.\n", pct(m.lower)));
                if m.upper.is_finite() {
                    s.push_str(&format!(" -- There is a destabilizing perturbation amounting to {} of the modeled uncertainty.\n", pct(m.upper)));
                    s.push_str(&format!(" -- This perturbation causes an instability at the frequency {} rad/s.\n", lti::fmt_c((m.freq * 1e4).round() / 1e4)));
                } else {
                    s.push_str(" -- No destabilizing perturbation was found.\n");
                }
                it.print(&s);
                return Ok(vec![]);
            }
            Ok(vec![margin_struct(&m, ["LowerBound", "UpperBound", "CriticalFrequency"]), wcu])
        },
    );
    it.register(
        "robgain",
        "[marg, wcu] = robgain(usys, gamma) — robust gain margin: how far the modeled uncertainty can grow (as a factor) with\n  the peak gain staying below gamma. marg.LowerBound is guaranteed, marg.UpperBound comes from a perturbation that\n  reaches gamma (wcu), marg.CriticalFrequency where. Without outputs it prints a report.",
        |it, a, n| {
            let g = unc_arg(&a, 0)?;
            let gamma = arg(&a, 1).map_err(|_| Error::msg("robgain needs the gain bound gamma"))?.as_scalar()?;
            let m = mu::robgain(&g, gamma, &mut rand_of(it))?;
            let wcu = match &m.worst {
                Some((v, t)) => values_struct(&g, v, *t),
                None => record(vec![]),
            };
            if n == 0 {
                let mut s = format!("The peak gain stays below {} for up to {} of the modeled uncertainty.\n", lti::fmt_c(gamma), pct(m.lower));
                if m.upper.is_finite() {
                    s.push_str(&format!(" -- A perturbation of {} of the modeled uncertainty reaches it (near {} rad/s).\n", pct(m.upper), lti::fmt_c((m.freq * 1e4).round() / 1e4)));
                }
                it.print(&s);
                return Ok(vec![]);
            }
            Ok(vec![margin_struct(&m, ["LowerBound", "UpperBound", "CriticalFrequency"]), wcu])
        },
    );
    it.register(
        "wcgain",
        "[wcg, wcu] = wcgain(usys) — worst-case peak gain over the modeled uncertainty: wcg.LowerBound is the gain of the\n  worst perturbation found (its values in wcu; usubs(usys, wcu) is that system), wcg.UpperBound a guaranteed bound\n  (μ on a frequency grid), wcg.CriticalFrequency where it peaks. bode(usys) and step(usys) show it with random samples.",
        |it, a, n| {
            let g = unc_arg(&a, 0)?;
            let m = mu::wcgain(&g, &mut rand_of(it))?;
            let wcu = match &m.worst {
                Some((v, t)) => values_struct(&g, v, *t),
                None => record(vec![]),
            };
            if n == 0 {
                let s = format!(
                    "Worst-case peak gain: between {} and {} (near {} rad/s); nominal {}.\n",
                    lti::fmt_c((m.lower * 1e4).round() / 1e4),
                    lti::fmt_c((m.upper * 1e4).round() / 1e4),
                    lti::fmt_c((m.freq * 1e4).round() / 1e4),
                    lti::fmt_c((robust::hinfnorm(&g.nominal()?)?.0 * 1e4).round() / 1e4)
                );
                it.print(&s);
                return Ok(vec![]);
            }
            Ok(vec![margin_struct(&m, ["LowerBound", "UpperBound", "CriticalFrequency"]), wcu])
        },
    );
    it.register(
        "mussv",
        "bounds = mussv(M, blk) — upper and lower bound [ub lb] of the structured singular value μ of the (complex) matrix M\n  for the block structure blk: one row per block, [-r 0] a repeated real scalar, [r 0] a repeated complex scalar,\n  [p q] a full complex p×q block. M has as many rows as the blocks have columns. 1/μ is the smallest perturbation\n  (of that structure) that makes I - M·Δ singular.",
        |it, a, _| {
            let mv = arg(&a, 0)?;
            let (re, im) = match mv {
                Value::Complex(_) => crate::complex::parts(mv)?,
                v => {
                    let m = v.to_matrix()?;
                    let z = Matrix::zeros(m.rows, m.cols);
                    (m, z)
                }
            };
            let blk = arg(&a, 1).map_err(|_| Error::msg("mussv needs the block structure").hint("e.g. mussv(M, [-1 0; 1 1])"))?.to_matrix()?;
            let blocks = mu::blocks_from_spec(&blk)?;
            let (ub, lb) = mu::mussv(&mu::CMat { re, im }, &blocks, &mut rand_of(it))?;
            Ok(vec![Value::Num(Matrix::row_vec(vec![ub, lb]))])
        },
    );
}

// ------------------------------------------------------------ noise and finite-horizon LQR

fn cells(v: Vec<Value>) -> Value {
    crate::containers::cell_val(crate::containers::CellArray::column(v))
}

fn count_arg(a: &[Value], i: usize, what: &str) -> Result<usize> {
    let v = arg(a, i).map_err(|_| Error::msg(format!("missing {what}")))?.as_scalar()?;
    if v < 1.0 || v.fract() != 0.0 || v > 1e8 {
        return Err(Error::msg(format!("{what} must be a positive whole number")));
    }
    Ok(v as usize)
}

fn register_noise(it: &mut Interpreter) {
    it.register(
        "wgn",
        "y = wgn(m, n, p) — m×n white Gaussian noise of power p dBW (variance 10^(p/10));\n  wgn(m, n, p, \"linear\") takes the power in watts. Repeatable after rng(seed).",
        |it, a, _| {
            let (m, n) = (count_arg(&a, 0, "the number of rows")?, count_arg(&a, 1, "the number of columns")?);
            let p = arg(&a, 2).map_err(|_| Error::msg("wgn needs the power p"))?.as_scalar()?;
            let var = match opt_str(&a, 3).as_deref() {
                None | Some("dbw") => 10f64.powf(p / 10.0),
                Some("dbm") => 10f64.powf((p - 30.0) / 10.0),
                Some("linear") => p,
                Some(o) => return Err(Error::msg(format!("unknown power unit \"{o}\"")).hint("use \"dBW\" (default), \"dBm\" or \"linear\"")),
            };
            if var.is_nan() || var < 0.0 {
                return Err(Error::msg("the power must not be negative"));
            }
            let w = noise::white(m, n, &mut uncertain::Rand(&mut it.rng_state));
            Ok(vec![num(w.map(|x| x * var.sqrt()))])
        },
    );
    it.register(
        "awgn",
        "y = awgn(x, snr) — add white Gaussian noise to the signal x at a signal-to-noise ratio of snr dB, taking the signal power\n  as 0 dBW; awgn(x, snr, \"measured\") measures the power of x first; awgn(x, snr, p) gives it in dBW.",
        |it, a, _| {
            let x = arg(&a, 0)?.to_matrix()?;
            let snr = arg(&a, 1).map_err(|_| Error::msg("awgn needs the signal-to-noise ratio in dB"))?.as_scalar()?;
            let sig_db = match a.get(2) {
                None => 0.0,
                Some(Value::Str(s)) if s.eq_ignore_ascii_case("measured") => {
                    let pw = x.data.iter().map(|v| v * v).sum::<f64>() / x.data.len().max(1) as f64;
                    10.0 * pw.max(1e-300).log10()
                }
                Some(v) => v.as_scalar()?,
            };
            let var = 10f64.powf((sig_db - snr) / 10.0);
            let w = noise::white(x.rows, x.cols, &mut uncertain::Rand(&mut it.rng_state));
            Ok(vec![num(la::add(&x, &w.map(|v| v * var.sqrt())))])
        },
    );
    it.register(
        "colorednoise",
        "y = colorednoise(n, color) — n samples of unit-variance coloured noise: \"white\", \"pink\" (1/f), \"brown\" (1/f²), \"blue\" (f)\n  or \"violet\" (f²); colorednoise(n, color, k) gives k independent columns. Repeatable after rng(seed).",
        |it, a, _| {
            let n = count_arg(&a, 0, "the number of samples")?;
            let alpha = match a.get(1) {
                None => 1.0,
                Some(Value::Str(s)) => match s.to_lowercase().as_str() {
                    "white" => 0.0,
                    "pink" => 1.0,
                    "brown" | "brownian" | "red" => 2.0,
                    "blue" => -1.0,
                    "violet" | "purple" => -2.0,
                    o => return Err(Error::msg(format!("unknown colour \"{o}\"")).hint("white, pink, brown, blue or violet")),
                },
                Some(v) => v.as_scalar()?,
            };
            let k = if a.len() > 2 { count_arg(&a, 2, "the number of columns")? } else { 1 };
            Ok(vec![num(noise::colored(n, k, alpha, &mut uncertain::Rand(&mut it.rng_state))?)])
        },
    );
    it.register(
        "mvnrnd",
        "X = mvnrnd(mu, Sigma, n) — n samples (rows) of a Gaussian with mean row mu and covariance Sigma (positive\n  semidefinite); mvnrnd(mu, Sigma) draws one. Repeatable after rng(seed).",
        |it, a, _| {
            let mu = arg(&a, 0)?.to_matrix()?;
            let sigma = arg(&a, 1).map_err(|_| Error::msg("mvnrnd needs the covariance"))?.to_matrix()?;
            let n = if a.len() > 2 { count_arg(&a, 2, "the number of samples")? } else { 1 };
            Ok(vec![num(noise::mvn(&mu.data, &sigma, n, &mut uncertain::Rand(&mut it.rng_state))?)])
        },
    );
    it.register(
        "lqrfinite",
        "[K, P, t] = lqrfinite(A, B, Q, R, F, T) — finite-horizon LQR: minimize ∫₀ᵀ (x'Qx + u'Ru) dt + x(T)'F x(T). Solves the\n  Riccati differential equation backward from P(T) = F; K{i} is the time-varying gain (u = -K x) and P{i} the solution at\n  t(i) (200 steps; lqrfinite(..., N) for N). As T grows, K{1} tends to the lqr gain.",
        |_, a, _| {
            let m = |i: usize, w: &str| -> Result<Matrix> { arg(&a, i).map_err(|_| Error::msg(format!("missing {w}")))?.to_matrix() };
            let (am, bm, q, r, f) = (m(0, "A")?, m(1, "B")?, m(2, "Q")?, m(3, "R")?, m(4, "F")?);
            let tf = arg(&a, 5).map_err(|_| Error::msg("missing the horizon T"))?.as_scalar()?;
            let n = if a.len() > 6 { count_arg(&a, 6, "the number of steps")? } else { 200 };
            let (t, ps) = riccati::rde(&am, &bm, &q, &r, &f, tf, n)?;
            let mut ks = Vec::new();
            for p in &ps {
                ks.push(num(la::solve(&r, &la::mm(&bm.transpose(), p)?)?));
            }
            Ok(vec![cells(ks), cells(ps.into_iter().map(num).collect()), col(t)])
        },
    );
    it.register(
        "dlqrfinite",
        "[K, P] = dlqrfinite(A, B, Q, R, F, N) — discrete finite-horizon LQR over N steps: minimize Σ (x'Qx + u'Ru) + x_N'F x_N.\n  K{k} is the gain for step k-1 (u = -K x), P{k} the Riccati solution (P{N+1} = F).",
        |_, a, _| {
            let m = |i: usize, w: &str| -> Result<Matrix> { arg(&a, i).map_err(|_| Error::msg(format!("missing {w}")))?.to_matrix() };
            let (am, bm, q, r, f) = (m(0, "A")?, m(1, "B")?, m(2, "Q")?, m(3, "R")?, m(4, "F")?);
            let n = count_arg(&a, 5, "the number of steps N")?;
            let (ps, ks) = riccati::dre(&am, &bm, &q, &r, &f, n)?;
            Ok(vec![cells(ks.into_iter().map(num).collect()), cells(ps.into_iter().map(num).collect())])
        },
    );
}

// ------------------------------------------------------------ frequency-response data

/// SISO: a complex column; MIMO: a cell column of p×m complex matrices, one per frequency.
fn frd_response(g: &Lti) -> Value {
    let f = frd::data(g).expect("frd");
    let cplx = |re: Matrix, im: Matrix| if im.data.iter().all(|v| *v == 0.0) { num(re) } else { crate::complex::complex_val(re, im) };
    if f.io() == (1, 1) {
        let re = Matrix::new(f.w.len(), 1, f.re.iter().map(|m| m.data[0]).collect());
        let im = Matrix::new(f.w.len(), 1, f.im.iter().map(|m| m.data[0]).collect());
        return cplx(re, im);
    }
    cells(f.re.iter().zip(&f.im).map(|(r, i)| cplx(r.clone(), i.clone())).collect())
}

fn disk_struct(ds: &[&disk::Disk], extra: Option<Vec<Value>>) -> Value {
    let mut fields: Vec<String> = ["GainMargin", "PhaseMargin", "DiskMargin", "LowerBound", "UpperBound", "Frequency"].iter().map(|s| s.to_string()).collect();
    if extra.is_some() {
        fields.push("WorstPerturbation".into());
    }
    let elems = ds
        .iter()
        .enumerate()
        .map(|(k, d)| {
            let mut v = vec![
                Value::Num(Matrix::row_vec(vec![d.gm.0, d.gm.1])),
                Value::Num(Matrix::row_vec(vec![-d.pm, d.pm])),
                Value::scalar(d.alpha),
                Value::scalar(d.alpha),
                Value::scalar(d.upper),
                Value::scalar(d.freq),
            ];
            if let Some(e) = &extra {
                v.push(e[k].clone());
            }
            v
        })
        .collect();
    crate::containers::struct_val(crate::containers::StructArray { nd: Vec::new(), class: None, rows: ds.len(), cols: 1, fields, elems })
}

fn disk_report(title: &str, ds: &[&disk::Disk]) -> String {
    let f = |x: f64| if x.is_infinite() { "Inf".to_string() } else { lti::fmt_c((x * 10000.0).round() / 10000.0) };
    let db = |x: f64| if x <= 0.0 { "-Inf".to_string() } else { f(20.0 * x.log10()) };
    let mut s = format!("  {title}\n");
    for (i, d) in ds.iter().enumerate() {
        let lead = if ds.len() > 1 { format!("    loop {}: ", i + 1) } else { "    ".to_string() };
        s.push_str(&format!(
            "{lead}disk margin α = {}{}: gain {}…{} ({} to {} dB), phase ±{}° (at {} rad/s)\n",
            f(d.alpha),
            if (d.upper - d.alpha).abs() > 1e-6 * d.alpha.max(1e-300) { format!(" (≤ {})", f(d.upper)) } else { String::new() },
            f(d.gm.0),
            f(d.gm.1),
            db(d.gm.0),
            db(d.gm.1),
            f(d.pm),
            f(d.freq)
        ));
    }
    s
}

fn skew_arg(a: &[Value], i: usize) -> Result<f64> {
    match a.get(i) {
        Some(v) => v.as_scalar(),
        None => Ok(0.0),
    }
}

fn register_frd(it: &mut Interpreter) {
    it.register(
        "diskmargin",
        "[DM, MM] = diskmargin(L) — disk margins of the negative-feedback loop L: DM per loop (loop at a time), MM for\n  simultaneous variations in all loops (μ). Fields GainMargin [low high], PhaseMargin [-pm pm], DiskMargin α,\n  LowerBound/UpperBound, Frequency. diskmargin(L, σ) skews the disk (σ > 0: more gain increase).\n  [DMI, DMO, MMI, MMO] = diskmargin(P, C) for plant and controller: at the plant inputs and outputs (a static\n  controller can be a matrix; write a scalar one as ss(k), since diskmargin(L, k) reads k as the skew).",
        |it, a, nargout| {
            let l = sys_arg(&a, 0)?;
            let gain_c = match a.get(1) {
                Some(Value::Num(m)) if m.numel() > 1 => Some(Rc::new(Lti::gain_matrix(m, l.ts))),
                _ => None,
            };
            if let Some(c) = gain_c.as_ref().or(match a.get(1) {
                Some(Value::Sys(c)) => Some(c),
                _ => None,
            }) {
                let sigma = skew_arg(&a, 2)?;
                let li = lti::series(&l, c)?; // C·P: loop broken at the plant inputs
                let lo = lti::series(c, &l)?; // P·C: at the plant outputs
                let (dmi, mmi) = disk::diskmargin(&li, sigma, &mut rand_of(it))?;
                let (dmo, mmo) = disk::diskmargin(&lo, sigma, &mut rand_of(it))?;
                if nargout == 0 {
                    let mut s = disk_report("At the plant inputs:", &dmi.iter().collect::<Vec<_>>());
                    s.push_str(&disk_report("At the plant outputs:", &dmo.iter().collect::<Vec<_>>()));
                    if dmi.len() > 1 {
                        s.push_str(&disk_report("All inputs at once:", &[&mmi]));
                    }
                    if dmo.len() > 1 {
                        s.push_str(&disk_report("All outputs at once:", &[&mmo]));
                    }
                    it.print(&s);
                    return Ok(vec![]);
                }
                return Ok(vec![
                    disk_struct(&dmi.iter().collect::<Vec<_>>(), None),
                    disk_struct(&dmo.iter().collect::<Vec<_>>(), None),
                    disk_struct(&[&mmi], None),
                    disk_struct(&[&mmo], None),
                ]);
            }
            crate::arity::at_most("diskmargin", 2, a.len())?;
            let sigma = skew_arg(&a, 1)?;
            let (dm, mm) = disk::diskmargin(&l, sigma, &mut rand_of(it))?;
            if nargout == 0 {
                let mut s = disk_report("Disk margins:", &dm.iter().collect::<Vec<_>>());
                if dm.len() > 1 {
                    s.push_str(&disk_report("All loops at once:", &[&mm]));
                }
                it.print(&s);
                return Ok(vec![]);
            }
            Ok(vec![disk_struct(&dm.iter().collect::<Vec<_>>(), None), disk_struct(&[&mm], None)])
        },
    );
    it.register(
        "wcdiskmargin",
        "wcdm = wcdiskmargin(L) — worst-case disk margins of an uncertain loop L, loop at a time: the smallest disk margin\n  over the modeled uncertainty (LowerBound guaranteed, UpperBound reached by WorstPerturbation, whose gain and phase\n  margins are reported). wcdiskmargin(L, σ) skews the disks. wcdiskmargin(L, \"mimo\") gives the multiloop margin\n  instead: simultaneous, independent disk variations in all loops together with the uncertainty (a skewed μ problem,\n  by bisection on robstab); wcdiskmargin(L, \"siso\") is the loop-at-a-time default, and wcdiskmargin(L, type, σ).",
        |it, a, nargout| {
            let l = unc_arg(&a, 0)?;
            crate::arity::at_most("wcdiskmargin", 3, a.len())?;
            let (mimo, si) = match a.get(1).and_then(Value::text) {
                Some(t) if t.eq_ignore_ascii_case("mimo") => (true, 2),
                Some(t) if t.eq_ignore_ascii_case("siso") => (false, 2),
                Some(t) => return Err(Error::msg(format!("wcdiskmargin: unknown type \"{t}\"")).hint("\"siso\" (loop at a time, the default) or \"mimo\" (all loops at once)")),
                None => (false, 1),
            };
            let sigma = skew_arg(&a, si)?;
            let worst_of = |m: &mu::Margin, x: &Lti| match &m.worst {
                Some((v, t)) => {
                    let g = uncertain::as_lft(x).unwrap_or_else(|_| x.clone());
                    let fields: Vec<(String, Value)> = uncertain::named_values(unc_data(&g), v, *t).into_iter().filter(|(n, _)| !n.starts_with(disk::DISK_ATOM)).collect();
                    crate::containers::struct_val(crate::containers::StructArray::scalar(fields))
                }
                None => record(vec![]),
            };
            let res = if mimo { vec![disk::wcdiskmargin_mimo(&l, sigma, &mut rand_of(it))?] } else { disk::wcdiskmargin(&l, sigma, &mut rand_of(it))? };
            let extra: Vec<Value> = res.iter().map(|(_, m, x)| worst_of(m, x)).collect();
            let ds: Vec<&disk::Disk> = res.iter().map(|r| &r.0).collect();
            if nargout == 0 {
                it.print(&disk_report(if mimo { "Worst-case multiloop disk margin:" } else { "Worst-case disk margins:" }, &ds));
                return Ok(vec![]);
            }
            Ok(vec![disk_struct(&ds, Some(extra))])
        },
    );
    it.register(
        "musyn",
        "[K, CLperf, info] = musyn(P, nmeas, ncont) — μ-synthesis by D–K iteration for an uncertain plant P (inputs [d; u],\n  outputs [e; y]; the last nmeas outputs are measured, the last ncont inputs are controls). CLperf is the robust\n  performance: the closed loop's gain d → e stays below CLperf for all uncertainty up to 1/CLperf of its range\n  (≤ 1: robust performance achieved). info has MuPeak, Gamma and Order per iteration and the uncertain closed loop CL.\n  Options: \"MaxIter\", n (default 10), \"Display\", \"off\".",
        |it, a, nargout| {
            let p = sys_arg(&a, 0)?;
            let ny = order(&a, 1, "the number of measurements")?;
            let nu = order(&a, 2, "the number of controls")?;
            let (mut max_iter, mut display) = (10usize, true);
            let mut i = 3;
            while i < a.len() {
                let key = opt_str(&a, i).unwrap_or_default();
                let v = arg(&a, i + 1).map_err(|_| Error::msg(format!("missing the value of \"{key}\"")))?;
                match key.as_str() {
                    "maxiter" => max_iter = order(&a, i + 1, "MaxIter")?,
                    "display" => display = !matches!(v, Value::Str(s) if s.eq_ignore_ascii_case("off")),
                    _ => return Err(Error::msg(format!("unknown option \"{key}\"")).hint("musyn options: \"MaxIter\", n and \"Display\", \"off\"")),
                }
                i += 2;
            }
            let r = musyn::musyn(&p, ny, nu, max_iter, &mut rand_of(it))?;
            if display {
                let f = |x: f64| lti::fmt_c((x * 10000.0).round() / 10000.0);
                let mut t = String::from("  D-K iteration     γ (scaled H∞)   μ peak    K order\n");
                for (k, h) in r.history.iter().enumerate() {
                    t.push_str(&format!("  {:<17} {:<15} {:<9} {}\n", k + 1, f(h.gamma), f(h.mu_peak), h.order));
                }
                t.push_str(&format!("  Best achieved robust performance: {}{}\n", f(r.perf), if r.perf <= 1.0 { " (robust performance met)" } else { "" }));
                it.print(&t);
            }
            let row = |v: Vec<f64>| Value::Num(Matrix::row_vec(v));
            let info = record(vec![
                ("MuPeak", row(r.history.iter().map(|h| h.mu_peak).collect())),
                ("Gamma", row(r.history.iter().map(|h| h.gamma).collect())),
                ("Order", row(r.history.iter().map(|h| h.order as f64).collect())),
                ("Iterations", Value::scalar(r.history.len() as f64)),
                ("CL", sys_val(r.cl)),
            ]);
            let _ = nargout;
            Ok(vec![sys_val(r.k), Value::scalar(r.perf), info])
        },
    );
    it.register(
        "logspace",
        "logspace(a, b) — 50 points from 10^a to 10^b, evenly spaced on a log scale (a row); logspace(a, b, n) gives n.\n  logspace(a, pi) ends at π (for discrete frequency grids up to the Nyquist frequency).",
        |_, a, _| {
            let lo = arg(&a, 0)?.as_scalar()?;
            let mut hi = arg(&a, 1).map_err(|_| Error::msg("logspace needs a start and an end exponent"))?.as_scalar()?;
            if hi == std::f64::consts::PI {
                hi = hi.log10();
            }
            let n = match a.get(2) {
                Some(v) => {
                    let n = v.as_scalar()?;
                    if n < 0.0 || n.fract() != 0.0 || n > 1e8 {
                        return Err(Error::msg("the number of points must be a whole number"));
                    }
                    n as usize
                }
                None => 50,
            };
            let v = if n == 1 { vec![10f64.powf(hi)] } else { analysis::logspace(lo, hi, n) };
            Ok(vec![Value::Num(Matrix::row_vec(v))])
        },
    );
    it.register(
        "frd",
        "H = frd(resp, w) — frequency-response data: the complex response resp at frequencies w (rad/s); for a MIMO\n  model resp is a cell array with one p×m matrix per frequency. frd(resp, w, Ts) is discrete; frd(..., \"Hz\")\n  takes w in Hz. H = frd(sys, w) evaluates a system. frd models plot with bode/nyquist/sigma/nichols, give\n  margin/allmargin/diskmargin, combine with systems (* + feedback [ ]), and tfest(H, np) fits a model.\n  frd(usys, w) of an uncertain system keeps its uncertain blocks: NominalValue, usample, usubs (all elements at once),\n  bode and robstab, wcgain, robgain work on it, with μ computed at the data's frequencies only (nothing in between\n  is checked, and the nominal system is taken to be stable). Combine the uncertain system before taking frd.",
        |_, a, _| {
            let mut a = a;
            let mut hz = false;
            if let Some(Value::Str(u)) = a.last() {
                match u.to_lowercase().as_str() {
                    "hz" => hz = true,
                    "rad/s" | "rad/sec" => {}
                    o => return Err(Error::msg(format!("unknown frequency unit \"{o}\"")).hint("use \"rad/s\" (default) or \"Hz\"")),
                }
                a.pop();
            }
            crate::arity::at_most("frd", 3, a.len())?;
            let mut w = arg(&a, 1).map_err(|_| Error::msg("frd needs the frequencies w"))?.to_matrix()?.data;
            if hz {
                w.iter_mut().for_each(|x| *x *= 2.0 * std::f64::consts::PI);
            }
            if let Some(Value::Sys(g)) = a.first() {
                if a.len() > 2 {
                    return Err(Error::msg("frd(sys, w) takes its sample time from sys"));
                }
                return Ok(vec![sys_val(frd::from_sys(g, &w)?)]);
            }
            let ts = match a.get(2) {
                Some(v) => v.as_scalar()?.max(0.0),
                None => 0.0,
            };
            let (re, im) = match arg(&a, 0)? {
                Value::Cell(c) => {
                    let mut re = Vec::new();
                    let mut im = Vec::new();
                    for v in c.data.iter() {
                        let (r, i) = crate::complex::parts(v)?;
                        re.push(r);
                        im.push(i);
                    }
                    (re, im)
                }
                v => {
                    let (r, i) = crate::complex::parts(v)?;
                    if r.rows != 1 && r.cols != 1 && !r.data.is_empty() {
                        return Err(Error::msg("for a MIMO frd model give the responses as a cell array, one p×m matrix per frequency"));
                    }
                    (r.data.iter().map(|x| Matrix::scalar(*x)).collect(), i.data.iter().map(|x| Matrix::scalar(*x)).collect())
                }
            };
            Ok(vec![sys_val(frd::new(w.to_vec(), re, im, ts)?)])
        },
    );
    it.register(
        "frdata",
        "[resp, w, Ts] = frdata(H) — the response (a complex column for SISO, a cell of matrices otherwise),\n  the frequencies and the sample time of an frd model.",
        |_, a, _| {
            let g = sys_arg(&a, 0)?;
            let f = frd::data(&g).ok_or_else(|| Error::msg("frdata needs an frd model").hint("make one with frd(sys, w)"))?;
            Ok(vec![frd_response(&g), col(f.w.clone()), Value::scalar(g.ts)])
        },
    );
}

/// G at each point (ny × nu × points, complex), one SISO channel at a time.
fn response(g: &Lti, pts: &[poly::C]) -> Result<Value> {
    let (ny, nu) = g.io();
    let n = pts.len();
    let (mut re, mut im) = (vec![0.0; ny * nu * n], vec![0.0; ny * nu * n]);
    for i in 0..ny {
        for j in 0..nu {
            let gij = if g.is_siso() { g.clone() } else { lti::index(g, &[i], &[j])? };
            for (k, &s) in pts.iter().enumerate() {
                let h = gij.eval(s)?;
                re[i + ny * (j + nu * k)] = h.re;
                im[i + ny * (j + nu * k)] = h.im;
            }
        }
    }
    let dims = [ny, nu, n];
    Ok(crate::complex::complex_val(Matrix::nd(&dims, re), Matrix::nd(&dims, im)))
}
