//! Numerical integration: `integral`, `quadgk`, `integral2`, `integral3` (adaptive
//! Gauss–Kronrod 7-15, global subdivision as in MATLAB's quadgk), and the trapezoidal
//! rules `trapz` and `cumtrapz`.
//!
//! Finite intervals use the substitution x = (b-a)/4·t(3 - t²) + (a+b)/2, which weakens
//! end-point singularities; infinite limits map to a finite t-interval
//! (x = a + t/(1-t), x = t/(1-t²)). The integrand is evaluated at a whole batch of points
//! per call: a row vector x for a vectorized integrand, one scalar at a time with
//! "ArrayValued".

use super::{arg, call1, func_arg, mat, num};
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::options::name_values;
use crate::value::{Function, Value};
use crate::Interpreter;

const XGK: [f64; 8] = [
    0.991_455_371_120_812_6,
    0.949_107_912_342_758_5,
    0.864_864_423_359_769_1,
    0.741_531_185_599_394_4,
    0.586_087_235_467_691_1,
    0.405_845_151_377_397_2,
    0.207_784_955_007_898_5,
    0.0,
];
const WGK: [f64; 8] = [
    0.022_935_322_010_529_22,
    0.063_092_092_629_978_55,
    0.104_790_010_322_250_2,
    0.140_653_259_715_525_9,
    0.169_004_726_639_267_9,
    0.190_350_578_064_785_4,
    0.204_432_940_075_298_9,
    0.209_482_141_084_727_8,
];
/// Gauss weights of the nodes XGK[1], XGK[3], XGK[5], XGK[7].
const WG: [f64; 4] = [0.129_484_966_168_869_7, 0.279_705_391_489_276_7, 0.381_830_050_505_118_9, 0.417_959_183_673_469_4];

/// The 15 nodes on [-1, 1] with Kronrod and Gauss weights.
fn nodes() -> [(f64, f64, f64); 15] {
    let mut out = [(0.0, 0.0, 0.0); 15];
    for (k, slot) in out.iter_mut().enumerate() {
        let (i, sign) = if k < 7 { (k, -1.0) } else { (14 - k, 1.0) };
        let g = if i % 2 == 1 { WG[i / 2] } else { 0.0 };
        *slot = (sign * XGK[i], WGK[i], g);
    }
    out
}

#[derive(Clone, Copy)]
pub(super) struct QuadOpts {
    pub abstol: f64,
    pub reltol: f64,
    pub max_intervals: usize,
}

impl Default for QuadOpts {
    fn default() -> Self {
        QuadOpts { abstol: 1e-10, reltol: 1e-6, max_intervals: 650 }
    }
}

/// A finite or infinite piece of the range and its map from t to x.
#[derive(Clone, Copy)]
enum Map {
    /// x = (b-a)/4·t(3-t²) + (a+b)/2 on t ∈ [-1, 1].
    Finite(f64, f64),
    /// x = a + t/(1-t) on [0, 1).
    Upper(f64),
    /// x = b - t/(1-t) on [0, 1).
    Lower(f64),
    /// x = t/(1-t²) on (-1, 1).
    Whole,
}

impl Map {
    fn new(a: f64, b: f64) -> Map {
        match (a.is_finite(), b.is_finite()) {
            (true, true) => Map::Finite(a, b),
            (true, false) => Map::Upper(a),
            (false, true) => Map::Lower(b),
            (false, false) => Map::Whole,
        }
    }
    fn domain(self) -> (f64, f64) {
        match self {
            Map::Finite(..) | Map::Whole => (-1.0, 1.0),
            Map::Upper(_) | Map::Lower(_) => (0.0, 1.0),
        }
    }
    /// (x, dx/dt), with dx/dt made positive for the reversed Lower map.
    fn at(self, t: f64) -> (f64, f64) {
        match self {
            Map::Finite(a, b) => ((b - a) / 4.0 * t * (3.0 - t * t) + (a + b) / 2.0, 3.0 * (b - a) / 4.0 * (1.0 - t * t)),
            Map::Upper(a) => (a + t / (1.0 - t), 1.0 / ((1.0 - t) * (1.0 - t))),
            Map::Lower(b) => (b - t / (1.0 - t), 1.0 / ((1.0 - t) * (1.0 - t))),
            Map::Whole => (t / (1.0 - t * t), (1.0 + t * t) / ((1.0 - t * t) * (1.0 - t * t))),
        }
    }
}

/// Values of the integrand at a batch of points: one vector (of the integrand's m values)
/// per point.
pub(super) type Batch<'a> = dyn FnMut(&[f64]) -> Result<Vec<Vec<f64>>> + 'a;

/// The outcome of an adaptive integration.
pub(super) struct Quad {
    pub q: Vec<f64>,
    pub err: f64,
    /// Why it stopped early, if it did.
    pub warning: Option<&'static str>,
}

/// The integral of a function of one variable from a to b (either may be infinite), to a
/// relative tolerance of 1e-10, for Rust callers; NaN when it fails.
pub(crate) fn integrate(f: impl Fn(f64) -> f64, a: f64, b: f64, waypoints: &[f64]) -> f64 {
    let mut batch = |t: &[f64]| -> Result<Vec<Vec<f64>>> { Ok(t.iter().map(|&x| vec![f(x)]).collect()) };
    let o = QuadOpts { abstol: 0.0, reltol: 1e-10, max_intervals: 2000 };
    adapt(&mut batch, a, b, waypoints, &o).map_or(f64::NAN, |r| r.q[0])
}

/// Integrate from a to b (either may be infinite), splitting at the waypoints.
pub(super) fn adapt(f: &mut Batch, a: f64, b: f64, waypoints: &[f64], o: &QuadOpts) -> Result<Quad> {
    if a.is_nan() || b.is_nan() {
        return Err(Error::msg("the limits of integration must not be NaN"));
    }
    if a == b {
        let m = f(&[a])?.first().map_or(1, Vec::len);
        return Ok(Quad { q: vec![0.0; m], err: 0.0, warning: None });
    }
    if a > b {
        let mut r = adapt(f, b, a, waypoints, o)?;
        r.q.iter_mut().for_each(|v| *v = -*v);
        return Ok(r);
    }
    let mut cuts: Vec<f64> = waypoints.iter().copied().filter(|w| *w > a && *w < b).collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut ends = vec![a];
    ends.extend(cuts);
    ends.push(b);
    let maps: Vec<Map> = ends.windows(2).map(|w| Map::new(w[0], w[1])).collect();
    let per = (10 / maps.len()).max(2);
    // intervals: (map index, t0, t1)
    let mut work: Vec<(usize, f64, f64)> = Vec::new();
    let mut total_len = 0.0;
    for (k, m) in maps.iter().enumerate() {
        let (t0, t1) = m.domain();
        total_len += t1 - t0;
        for i in 0..per {
            work.push((k, t0 + (t1 - t0) * i as f64 / per as f64, t0 + (t1 - t0) * (i + 1) as f64 / per as f64));
        }
    }
    let nd = nodes();
    let mut done: Option<Vec<f64>> = None;
    let mut done_err = 0.0;
    loop {
        let mut xs = Vec::with_capacity(work.len() * 15);
        let mut dx = Vec::with_capacity(work.len() * 15);
        for &(k, t0, t1) in &work {
            let (c, h) = ((t0 + t1) / 2.0, (t1 - t0) / 2.0);
            for &(t, _, _) in &nd {
                let (x, d) = maps[k].at(c + h * t);
                xs.push(x);
                dx.push(d * h);
            }
        }
        let vals = f(&xs)?;
        let m = vals.first().map_or(1, Vec::len);
        let acc = done.get_or_insert_with(|| vec![0.0; m]);
        let mut ks = Vec::with_capacity(work.len());
        let mut errs = Vec::with_capacity(work.len());
        for i in 0..work.len() {
            let (mut kq, mut gq) = (vec![0.0; m], vec![0.0; m]);
            for (j, &(_, wk, wg)) in nd.iter().enumerate() {
                let p = i * 15 + j;
                for c in 0..m {
                    let v = vals[p][c] * dx[p];
                    kq[c] += wk * v;
                    gq[c] += wg * v;
                }
            }
            errs.push(kq.iter().zip(&gq).map(|(k, g)| (k - g).abs()).fold(0.0, f64::max));
            ks.push(kq);
        }
        let q: Vec<f64> = (0..m).map(|c| acc[c] + ks.iter().map(|k| k[c]).sum::<f64>()).collect();
        let err = done_err + errs.iter().sum::<f64>();
        if q.iter().any(|v| !v.is_finite()) {
            return Ok(Quad { q, err, warning: Some("infinite or NaN value encountered") });
        }
        let tol = o.abstol.max(o.reltol * q.iter().map(|v| v.abs()).fold(0.0, f64::max));
        if err <= tol {
            return Ok(Quad { q, err, warning: None });
        }
        let mut next = Vec::new();
        let mut tiny = false;
        for (i, &(k, t0, t1)) in work.iter().enumerate() {
            if errs[i] <= tol * (t1 - t0) / total_len {
                for c in 0..m {
                    acc[c] += ks[i][c];
                }
                done_err += errs[i];
            } else {
                let mid = (t0 + t1) / 2.0;
                if (t1 - t0) <= 100.0 * f64::EPSILON * t0.abs().max(t1.abs()).max(1.0) || mid <= t0 || mid >= t1 {
                    tiny = true;
                    for c in 0..m {
                        acc[c] += ks[i][c];
                    }
                    done_err += errs[i];
                } else {
                    next.push((k, t0, mid));
                    next.push((k, mid, t1));
                }
            }
        }
        if next.is_empty() {
            let warning = tiny.then_some("minimum step size reached; a singularity is possible");
            return Ok(Quad { q: acc.clone(), err: done_err, warning });
        }
        if next.len() > o.max_intervals {
            return Ok(Quad { q, err, warning: Some("reached the limit on the number of intervals; the result may be inaccurate") });
        }
        work = next;
    }
}

/// Integrand calls for a function of one variable: vectorized, or one point at a time.
fn integrand<'a>(it: &'a mut Interpreter, f: &'a Function, array_valued: bool, shape: &'a mut (usize, usize)) -> Box<Batch<'a>> {
    Box::new(move |xs: &[f64]| {
        if array_valued {
            let mut out = Vec::with_capacity(xs.len());
            for &x in xs {
                let v = call1(it, f, vec![Value::scalar(x)])?.to_matrix()?;
                if out.is_empty() {
                    *shape = (v.rows, v.cols);
                } else if (v.rows, v.cols) != *shape {
                    return Err(Error::msg("the integrand returned arrays of different sizes"));
                }
                out.push(v.data.to_vec());
            }
            return Ok(out);
        }
        let v = call1(it, f, vec![Value::Num(Matrix::row_vec(xs.to_vec()))])?.to_matrix()?;
        if v.numel() != xs.len() {
            return Err(Error::msg(format!("the integrand returned {} values for {} points", v.numel(), xs.len()))
                .hint("it is called with a vector x and must return one value per element: use .* ./ .^, or set \"ArrayValued\", true"));
        }
        Ok(v.data.into_iter().map(|y| vec![y]).collect())
    })
}

fn limit(a: &[Value], i: usize, what: &str) -> Result<f64> {
    arg(a, i)?.as_scalar().map_err(|_| Error::msg(format!("the {what} limit must be a real number (or Inf)")))
}

fn opts_from(nv: &crate::options::NameValues) -> Result<QuadOpts> {
    let mut o = QuadOpts::default();
    if let Some(v) = nv.get("AbsTol") {
        o.abstol = v.as_scalar()?;
    }
    if let Some(v) = nv.get("RelTol") {
        o.reltol = v.as_scalar()?;
    }
    if let Some(v) = nv.get("MaxIntervalCount") {
        o.max_intervals = v.as_scalar()?.max(1.0) as usize;
    }
    if o.abstol < 0.0 || o.reltol < 0.0 {
        return Err(Error::msg("AbsTol and RelTol must be non-negative"));
    }
    Ok(o)
}

fn warn(it: &mut Interpreter, name: &str, w: Option<&str>) {
    if let Some(w) = w {
        it.print(&format!("warning: {name}: {w}\n"));
    }
}

/// A limit of an inner integral: a number or a function of the outer variables.
enum Bound {
    Num(f64),
    Func(std::rc::Rc<Function>),
}

impl Bound {
    fn from(v: &Value) -> Result<Bound> {
        match v {
            Value::Func(f) => Ok(Bound::Func(f.clone())),
            v => Ok(Bound::Num(v.as_scalar().map_err(|_| Error::msg("a limit must be a number or a function handle"))?)),
        }
    }
    fn at(&self, it: &mut Interpreter, outer: &[f64]) -> Result<f64> {
        match self {
            Bound::Num(v) => Ok(*v),
            Bound::Func(f) => call1(it, f, outer.iter().map(|&x| Value::scalar(x)).collect())?.as_scalar(),
        }
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "integral",
        "q = integral(f, a, b) — numerical integral of f from a to b (adaptive Gauss–Kronrod); a and b may be -Inf or Inf.\n  f is called with a vector x and must return f at each element (use .* ./ .^).\n  Options: \"AbsTol\" (default 1e-10), \"RelTol\" (1e-6), \"Waypoints\" (points to split at, e.g. discontinuities), \"ArrayValued\", true (f returns an array for a scalar x; the result has its size).",
        |it, a, _| {
            let f = func_arg(&a, 0, "the integrand")?;
            let (lo, hi) = (limit(&a, 1, "lower")?, limit(&a, 2, "upper")?);
            let nv = name_values(&a[3.min(a.len())..], &["AbsTol", "RelTol", "ArrayValued", "Waypoints"])?;
            let o = opts_from(&nv)?;
            let av = nv.flag("ArrayValued", false);
            let wp = match nv.get("Waypoints") {
                Some(v) => v.to_matrix()?.data,
                None => vec![].into(),
            };
            let mut shape = (1, 1);
            let r = {
                let mut g = integrand(it, &f, av, &mut shape);
                adapt(&mut *g, lo, hi, &wp, &o)?
            };
            warn(it, "integral", r.warning);
            num(Matrix::new(shape.0, shape.1, r.q))
        },
    );
    it.register(
        "quadgk",
        "[q, errbnd] = quadgk(f, a, b) — adaptive Gauss–Kronrod integral of f from a to b (limits may be infinite) and an error bound.\n  f is called with a vector x. Options: \"AbsTol\" (1e-10), \"RelTol\" (1e-6), \"Waypoints\", \"MaxIntervalCount\" (650).",
        |it, a, _| {
            let f = func_arg(&a, 0, "the integrand")?;
            let (lo, hi) = (limit(&a, 1, "lower")?, limit(&a, 2, "upper")?);
            let nv = name_values(&a[3.min(a.len())..], &["AbsTol", "RelTol", "Waypoints", "MaxIntervalCount"])?;
            let o = opts_from(&nv)?;
            let wp = match nv.get("Waypoints") {
                Some(v) => v.to_matrix()?.data,
                None => vec![].into(),
            };
            let mut shape = (1, 1);
            let r = {
                let mut g = integrand(it, &f, false, &mut shape);
                adapt(&mut *g, lo, hi, &wp, &o)?
            };
            warn(it, "quadgk", r.warning);
            Ok(vec![Value::scalar(r.q[0]), Value::scalar(r.err)])
        },
    );
    it.register(
        "integral2",
        "q = integral2(f, xmin, xmax, ymin, ymax) — double integral of f(x, y); ymin and ymax may be functions of x, limits may be infinite.\n  f is called with arrays x and y and must work element-wise. Options: \"AbsTol\" (1e-10), \"RelTol\" (1e-6), \"Method\" (\"auto\", \"iterated\" or \"tiled\"; all integrate iteratively here).",
        |it, a, _| {
            let f = func_arg(&a, 0, "the integrand")?;
            let (xa, xb) = (limit(&a, 1, "x lower")?, limit(&a, 2, "x upper")?);
            let (ya, yb) = (Bound::from(arg(&a, 3)?)?, Bound::from(arg(&a, 4)?)?);
            let nv = name_values(&a[5.min(a.len())..], &["AbsTol", "RelTol", "Method"])?;
            let o = opts_from(&nv)?;
            let mut warned = None;
            let q = {
                let mut outer = |xs: &[f64]| -> Result<Vec<Vec<f64>>> {
                    let mut out = Vec::with_capacity(xs.len());
                    for &x in xs {
                        let (lo, hi) = (ya.at(it, &[x])?, yb.at(it, &[x])?);
                        let mut inner = |ys: &[f64]| -> Result<Vec<Vec<f64>>> { call_xy(it, &f, &[vec![x; ys.len()], ys.to_vec()]) };
                        let r = adapt(&mut inner, lo, hi, &[], &o)?;
                        warned = warned.or(r.warning);
                        out.push(r.q);
                    }
                    Ok(out)
                };
                adapt(&mut outer, xa, xb, &[], &o)?
            };
            warn(it, "integral2", q.warning.or(warned));
            Ok(vec![Value::scalar(q.q[0])])
        },
    );
    it.register(
        "integral3",
        "q = integral3(f, xmin, xmax, ymin, ymax, zmin, zmax) — triple integral of f(x, y, z); ymin, ymax may be functions of x and zmin, zmax functions of (x, y).\n  f must work element-wise on arrays. Options: \"AbsTol\" (1e-10), \"RelTol\" (1e-6), \"Method\".",
        |it, a, _| {
            let f = func_arg(&a, 0, "the integrand")?;
            let (xa, xb) = (limit(&a, 1, "x lower")?, limit(&a, 2, "x upper")?);
            let (ya, yb) = (Bound::from(arg(&a, 3)?)?, Bound::from(arg(&a, 4)?)?);
            let (za, zb) = (Bound::from(arg(&a, 5)?)?, Bound::from(arg(&a, 6)?)?);
            let nv = name_values(&a[7.min(a.len())..], &["AbsTol", "RelTol", "Method"])?;
            let o = opts_from(&nv)?;
            let mut warned = None;
            let q = {
                let mut outer = |xs: &[f64]| -> Result<Vec<Vec<f64>>> {
                    let mut out = Vec::with_capacity(xs.len());
                    for &x in xs {
                        let (ylo, yhi) = (ya.at(it, &[x])?, yb.at(it, &[x])?);
                        let mut middle = |ys: &[f64]| -> Result<Vec<Vec<f64>>> {
                            let mut out = Vec::with_capacity(ys.len());
                            for &y in ys {
                                let (zlo, zhi) = (za.at(it, &[x, y])?, zb.at(it, &[x, y])?);
                                let mut inner = |zs: &[f64]| -> Result<Vec<Vec<f64>>> { call_xy(it, &f, &[vec![x; zs.len()], vec![y; zs.len()], zs.to_vec()]) };
                                let r = adapt(&mut inner, zlo, zhi, &[], &o)?;
                                warned = warned.or(r.warning);
                                out.push(r.q);
                            }
                            Ok(out)
                        };
                        let r = adapt(&mut middle, ylo, yhi, &[], &o)?;
                        warned = warned.or(r.warning);
                        out.push(r.q);
                    }
                    Ok(out)
                };
                adapt(&mut outer, xa, xb, &[], &o)?
            };
            warn(it, "integral3", q.warning.or(warned));
            Ok(vec![Value::scalar(q.q[0])])
        },
    );
    it.register(
        "trapz",
        "trapz(y) — trapezoidal integral of y with unit spacing; trapz(x, y) — over the points x (or a scalar spacing x).\n  A matrix y is integrated down each column (a row of results); trapz(..., dim) chooses the dimension.",
        |_, a, _| {
            let (x, y, dim) = trapz_args(&a)?;
            num(cumulative(&x, &y, dim, false)?)
        },
    );
    it.register(
        "cumtrapz",
        "cumtrapz(y) — running trapezoidal integral of y with unit spacing (same size as y, starting at 0); cumtrapz(x, y) — over the points x (or a scalar spacing x).\n  A matrix y is integrated down each column; cumtrapz(..., dim) chooses the dimension.",
        |_, a, _| {
            let (x, y, dim) = trapz_args(&a)?;
            num(cumulative(&x, &y, dim, true)?)
        },
    );
}

/// Call f(x, y[, z]) on equally long rows; one value per point.
fn call_xy(it: &mut Interpreter, f: &Function, cols: &[Vec<f64>]) -> Result<Vec<Vec<f64>>> {
    let n = cols[0].len();
    let v = call1(it, f, cols.iter().map(|c| Value::Num(Matrix::row_vec(c.clone()))).collect())?.to_matrix()?;
    if v.numel() != n {
        return Err(Error::msg(format!("the integrand returned {} values for {n} points", v.numel())).hint("it is called with arrays and must work element-wise: use .* ./ .^"));
    }
    Ok(v.data.into_iter().map(|y| vec![y]).collect())
}

/// Spacing for trapz/cumtrapz: the points, or one scalar step.
enum Spacing {
    Step(f64),
    Points(Vec<f64>),
}

fn trapz_args(a: &[Value]) -> Result<(Spacing, Matrix, Option<usize>)> {
    let dim_of = |v: &Value| -> Result<usize> {
        let d = v.as_scalar()?;
        if d != 1.0 && d != 2.0 {
            return Err(Error::msg("dim must be 1 or 2"));
        }
        Ok(d as usize)
    };
    match a.len() {
        1 => Ok((Spacing::Step(1.0), mat(a, 0)?, None)),
        2 => {
            let (p, q) = (mat(a, 0)?, mat(a, 1)?);
            if q.is_scalar() && !p.is_scalar() {
                Ok((Spacing::Step(1.0), p, Some(dim_of(&a[1])?)))
            } else if p.is_scalar() {
                Ok((Spacing::Step(p.data[0]), q, None))
            } else {
                Ok((Spacing::Points(p.data.to_vec()), q, None))
            }
        }
        3 => {
            let p = mat(a, 0)?;
            let s = if p.is_scalar() { Spacing::Step(p.data[0]) } else { Spacing::Points(p.data.to_vec()) };
            Ok((s, mat(a, 1)?, Some(dim_of(&a[2])?)))
        }
        _ => Err(Error::msg("expected (y), (x, y), (y, dim) or (x, y, dim)")),
    }
}

/// Trapezoidal integral along `dim` (default: the first non-singleton), cumulative or not.
fn cumulative(x: &Spacing, y: &Matrix, dim: Option<usize>, cum: bool) -> Result<Matrix> {
    let dim = dim.unwrap_or(if y.rows == 1 { 2 } else { 1 });
    let (len, count) = if dim == 1 { (y.rows, y.cols) } else { (y.cols, y.rows) };
    let at = |k: usize, i: usize| if dim == 1 { y.get(i, k) } else { y.get(k, i) };
    if let Spacing::Points(p) = x {
        if p.len() != len {
            return Err(Error::msg(format!("x has {} points but y has {len} along dimension {dim}", p.len())));
        }
    }
    let step = |i: usize| match x {
        Spacing::Step(h) => *h,
        Spacing::Points(p) => p[i + 1] - p[i],
    };
    let mut out = if cum { Matrix::zeros(y.rows, y.cols) } else if dim == 1 { Matrix::zeros(1, y.cols) } else { Matrix::zeros(y.rows, 1) };
    for k in 0..count {
        let mut s = 0.0;
        for i in 0..len.saturating_sub(1) {
            s += step(i) * (at(k, i) + at(k, i + 1)) / 2.0;
            if cum {
                if dim == 1 { out.set(i + 1, k, s) } else { out.set(k, i + 1, s) }
            }
        }
        if !cum {
            out.data[k] = s;
        }
    }
    Ok(out)
}
