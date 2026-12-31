//! More everyday numerics MATLAB users reach for: coordinate conversions (`cart2pol`,
//! `pol2cart`, `cart2sph`, `sph2cart`), polygons and nearest points (`polyarea`,
//! `inpolygon`, `convhull`, `dsearchn`), signal basics (`unwrap`, `rms`, `peak2peak`,
//! `peak2rms`, `mag2db`/`db2mag`, `pow2db`/`db2pow`, `hilbert`, `interpft`), `ecdf`, and
//! the older calls `bsxfun`, `quad`, `quadl`, `dblquad`, `triplequad`.

use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::everyday_numeric::{arg, dim_at, map_lines, mat, num};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::f64::consts::PI;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    spec("cart2pol", Some(3), "[theta, rho] = cart2pol(x, y) — polar coordinates of Cartesian points: theta = atan2(y, x), rho = hypot(x, y); [theta, rho, z] = cart2pol(x, y, z) keeps z (cylindrical).", |_, a, n| convert(&a, n, "cart2pol")),
    spec("pol2cart", Some(3), "[x, y] = pol2cart(theta, rho) — Cartesian coordinates of polar points: x = rho·cos(theta), y = rho·sin(theta); [x, y, z] = pol2cart(theta, rho, z) keeps z.", |_, a, n| convert(&a, n, "pol2cart")),
    spec("cart2sph", Some(3), "[az, el, r] = cart2sph(x, y, z) — spherical coordinates: azimuth atan2(y, x), elevation atan2(z, hypot(x, y)) (from the x-y plane, as MATLAB), radius.", |_, a, n| convert(&a, n, "cart2sph")),
    spec("sph2cart", Some(3), "[x, y, z] = sph2cart(az, el, r) — Cartesian coordinates of spherical ones: x = r·cos(el)·cos(az), y = r·cos(el)·sin(az), z = r·sin(el).", |_, a, n| convert(&a, n, "sph2cart")),
    spec("polyarea", Some(3), "A = polyarea(x, y) — the area of the polygon with vertices (x, y) (the shoelace formula; the polygon closes itself);\n  matrices give one area per column; polyarea(x, y, dim) along dim. Example: polyarea([0 1 1 0], [0 0 1 1]) gives 1.", polyarea),
    spec("inpolygon", Some(4), "[in, on] = inpolygon(xq, yq, xv, yv) — true for the query points inside the polygon (xv, yv) or on its edge; on is true on the edge.\n  Several loops separated by NaN count by the even-odd rule (a hole inside a loop is outside). Example: inpolygon(0.5, 0.5, [0 1 1 0], [0 0 1 1]) gives 1.", inpolygon),
    spec("convhull", Some(3), "k = convhull(x, y) or convhull(P) — the 2-D convex hull as indices of a closed loop (counter-clockwise, the first repeated at the end, starting at the\n  lowest x); points on the hull's edges are left out. [k, a] = convhull(...) also gives the area. Example: convhull([0 1 0 1 0.5], [0 0 1 1 0.5]).", convhull),
    spec("dsearchn", Some(4), "k = dsearchn(P, PQ) — for each row of PQ the index of the nearest row of P (any number of dimensions); [k, d] = dsearchn(...) also gives the distance.", dsearchn),
    spec("unwrap", Some(3), "Q = unwrap(P) — phase angles without jumps: where consecutive angles differ by more than π, multiples of 2π are added (along the first\n  dimension that is not 1); unwrap(P, tol) with another jump size, unwrap(P, tol, dim) along dim. Example: unwrap([0 3 -3]) gives [0 3 3.2832].", unwrap),
    spec("rms", Some(2), "y = rms(x) — root mean square, sqrt(mean(x.^2)), along the first dimension that is not 1; rms(x, dim) along dim; rms(x, \"all\").", |_, a, _| reduce(&a, "rms", |v| (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt())),
    spec("peak2peak", Some(2), "y = peak2peak(x) — max(x) − min(x) along the first dimension that is not 1; peak2peak(x, dim).", |_, a, _| {
        reduce(&a, "peak2peak", |v| v.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - v.iter().cloned().fold(f64::INFINITY, f64::min))
    }),
    spec("peak2rms", Some(2), "y = peak2rms(x) — max(abs(x)) / rms(x) (the crest factor) along the first dimension that is not 1; peak2rms(x, dim).", |_, a, _| {
        reduce(&a, "peak2rms", |v| v.iter().fold(0.0_f64, |m, x| m.max(x.abs())) / (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt())
    }),
    spec("mag2db", Some(1), "y = mag2db(m) — magnitude to decibels, 20·log10(m) (NaN for negative m).", |_, a, _| elementwise(&a, |m| if m < 0.0 { f64::NAN } else { 20.0 * m.log10() })),
    spec("db2mag", Some(1), "m = db2mag(y) — decibels to magnitude, 10^(y/20).", |_, a, _| elementwise(&a, |y| 10f64.powf(y / 20.0))),
    spec("pow2db", Some(1), "y = pow2db(p) — power to decibels, 10·log10(p) (NaN for negative p).", |_, a, _| elementwise(&a, |p| if p < 0.0 { f64::NAN } else { 10.0 * p.log10() })),
    spec("db2pow", Some(1), "p = db2pow(y) — decibels to power, 10^(y/10).", |_, a, _| elementwise(&a, |y| 10f64.powf(y / 10.0))),
    spec("hilbert", Some(2), "z = hilbert(x) — the analytic signal x + i·H(x) of a real signal, by the FFT (each column of a matrix); real(z) is x, imag(z) the\n  Hilbert transform; abs(z) is the envelope. hilbert(x, n) pads or cuts x to n points first.", hilbert),
    spec("interpft", Some(3), "y = interpft(x, n) — x resampled to n points by zero-padding its FFT (each column of a matrix; a periodic signal is assumed);\n  interpft(x, n, dim) along dim. With fewer points it resamples finer and takes every k-th, as MATLAB.", interpft),
    spec("medfilt1", Some(6), "y = medfilt1(x) — a median filter of order 3 along the first dimension that is not 1; medfilt1(x, n) of order n\n  (the window x(k−(n−1)/2 … k+(n−1)/2), for even n x(k−n/2 … k+n/2−1)); medfilt1(x, n, [], dim) along dim.\n  Edges: \"zeropad\" (default, zeros outside) or \"truncate\" (the median of what is inside). NaN: \"includenan\" (default, a window\n  with NaN gives NaN) or \"omitnan\". Example: medfilt1([1 9 2 3 8 4]) gives [1 2 3 3 4 4].", medfilt1),
    spec("sgolay", Some(3), "[b, g] = sgolay(order, framelen) — Savitzky–Golay filters: b (framelen×framelen) the smoothing projection (the middle row the\n  steady-state filter, the others for the edges), g the differentiation filters: g(:, p+1) * factorial(p) / (-dt)^p estimates\n  the p-th derivative (convolve with conv). sgolay(order, framelen, weights) for weighted least squares. framelen must be odd.", sgolay),
    spec("sgolayfilt", Some(5), "y = sgolayfilt(x, order, framelen) — Savitzky–Golay smoothing: a least-squares polynomial of the given order fitted over each\n  window of framelen (odd) points, along the first dimension that is not 1; the edges use the fit of the first and last window,\n  as MATLAB. sgolayfilt(x, order, framelen, weights, dim) with weights ([] for none) and a dimension.", sgolayfilt),
    spec("ecdf", Some(1), "[f, x] = ecdf(y) — the empirical cumulative distribution of the data y (NaN left out): x the distinct values with the smallest\n  repeated first, f the fraction of values ≤ x, starting at 0. Example: [f, x] = ecdf([3 1 2 2]) gives f = [0; 0.25; 0.75; 1], x = [1; 1; 2; 3].", ecdf),
    spec("bsxfun", Some(3), "C = bsxfun(f, A, B) — f(A, B) with singleton dimensions expanded; Numera's operators broadcast already, so this calls f(A, B).", |it, a, n| {
        let Some(Value::Func(f)) = a.first() else { return Err(Error::msg("bsxfun(f, A, B) needs a function handle first, e.g. @plus")) };
        let f = f.clone();
        it.call_function(&f, vec![arg(&a, 1)?.clone(), arg(&a, 2)?.clone()], n.max(1))
    }),
    spec("quad", Some(4), "q = quad(f, a, b) — the integral of f from a to b (the older name; Numera uses integral, which is more accurate); quad(f, a, b, tol) sets the absolute tolerance.", |it, a, _| older(it, a, "integral", 3)),
    spec("quadl", Some(4), "q = quadl(f, a, b) — the integral of f from a to b (the older name; Numera uses integral); quadl(f, a, b, tol) sets the absolute tolerance.", |it, a, _| older(it, a, "integral", 3)),
    spec("dblquad", Some(6), "q = dblquad(f, xmin, xmax, ymin, ymax) — the double integral of f(x, y) (the older name; Numera uses integral2); a sixth argument sets the absolute tolerance.", |it, a, _| older(it, a, "integral2", 5)),
    spec("triplequad", Some(8), "q = triplequad(f, xmin, xmax, ymin, ymax, zmin, zmax) — the triple integral of f(x, y, z) (the older name; Numera uses integral3); an eighth argument sets the absolute tolerance.", |it, a, _| older(it, a, "integral3", 7)),
];

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
}

// ---------------------------------------------------------------- helpers

/// Arguments that are scalars or arrays of one size, element by element.
fn zip_args(a: &[Matrix], name: &str) -> Result<(Vec<usize>, usize)> {
    let big = a.iter().find(|m| m.numel() != 1);
    let n = big.map_or(1, |m| m.numel());
    if a.iter().any(|m| m.numel() != 1 && m.numel() != n) {
        return Err(Error::msg(format!("{name}: the arguments must be scalars or arrays of one size")));
    }
    Ok((big.map_or(vec![1, 1], |m| m.dims()), n))
}

fn at(m: &Matrix, i: usize) -> f64 {
    if m.numel() == 1 { m.data[0] } else { m.data[i] }
}

fn convert(a: &[Value], nargout: usize, name: &str) -> Result<Vec<Value>> {
    let need = if name == "cart2pol" || name == "pol2cart" { 2 } else { 3 };
    if a.len() < need {
        return Err(Error::msg(format!("{name} needs {need} arguments")));
    }
    let m: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
    let (dims, n) = zip_args(&m, name)?;
    let mut out: Vec<Vec<f64>> = (0..3).map(|_| Vec::with_capacity(n)).collect();
    for i in 0..n {
        let (p, q) = (at(&m[0], i), at(&m[1], i));
        let r = m.get(2).map(|z| at(z, i));
        let v = match name {
            "cart2pol" => [q.atan2(p), p.hypot(q), r.unwrap_or(f64::NAN)],
            "pol2cart" => [q * p.cos(), q * p.sin(), r.unwrap_or(f64::NAN)],
            "cart2sph" => {
                let z = r.unwrap_or(0.0);
                [q.atan2(p), z.atan2(p.hypot(q)), p.hypot(q).hypot(z)]
            }
            _ => {
                let rr = r.unwrap_or(1.0);
                [rr * q.cos() * p.cos(), rr * q.cos() * p.sin(), rr * q.sin()]
            }
        };
        for k in 0..3 {
            out[k].push(v[k]);
        }
    }
    let count = if need == 2 && a.len() < 3 { 2 } else { 3 };
    Ok(out.into_iter().take(count.min(nargout.max(1))).map(|v| num(Matrix::nd(&dims, v))).collect())
}

fn elementwise(a: &[Value], f: impl Fn(f64) -> f64) -> Result<Vec<Value>> {
    let mut m = mat(a, 0)?;
    m.data.iter_mut().for_each(|x| *x = f(*x));
    Ok(vec![num(m)])
}

/// A reduction along the first dimension that is not 1, a given one, or "all".
fn reduce(a: &[Value], name: &str, f: impl Fn(&[f64]) -> f64) -> Result<Vec<Value>> {
    let m = mat(a, 0)?;
    if a.get(1).and_then(|v| v.text()).is_some_and(|t| t.eq_ignore_ascii_case("all")) {
        return Ok(vec![Value::scalar(if m.is_empty() { f64::NAN } else { f(&m.data) })]);
    }
    if a.get(1).is_some_and(|v| v.text().is_some()) {
        return Err(Error::msg(format!("{name}: the option must be a dimension or \"all\"")));
    }
    let dim = dim_at(a, 1, &m)?;
    Ok(vec![num(map_lines(&m, dim, 1, |v| vec![if v.is_empty() { f64::NAN } else { f(v) }]))])
}

fn older(it: &mut Interpreter, a: Vec<Value>, to: &str, n: usize) -> Result<Vec<Value>> {
    if a.len() < n {
        return Err(Error::msg(format!("this call needs {n} arguments: a function and the limits")));
    }
    let mut args = a[..n].to_vec();
    if let Some(tol) = a.get(n) {
        if !tol.to_matrix().is_ok_and(|m| m.is_empty()) {
            args.push(Value::Str("AbsTol".into()));
            args.push(tol.clone());
        }
    }
    it.call_named(to, args, 1)
}

// ---------------------------------------------------------------- polygons

fn polyarea(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let y = mat(&a, 1)?;
    if x.dims() != y.dims() {
        return Err(Error::msg("polyarea: x and y must have the same size"));
    }
    let dim = dim_at(&a, 2, &x)?;
    let mut lines_x = Vec::new();
    map_lines(&x, dim, 1, |v| {
        lines_x.push(v.to_vec());
        vec![0.0]
    });
    let mut k = 0;
    let out = map_lines(&y, dim, 1, |v| {
        let u = &lines_x[k];
        k += 1;
        let n = v.len();
        let s: f64 = (0..n).map(|i| u[i] * v[(i + 1) % n] - u[(i + 1) % n] * v[i]).sum();
        vec![s.abs() / 2.0]
    });
    Ok(vec![num(out)])
}

fn inpolygon(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (xq, yq, xv, yv) = (mat(&a, 0)?, mat(&a, 1)?, mat(&a, 2)?, mat(&a, 3)?);
    if xq.numel() != yq.numel() || xv.numel() != yv.numel() {
        return Err(Error::msg("inpolygon(xq, yq, xv, yv): xq and yq, and xv and yv, must have the same number of elements"));
    }
    // the edges of each loop (loops separated by NaN), closed
    let mut edges: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut start = 0;
    let n = xv.numel();
    for i in 0..=n {
        let end = i == n || xv.data[i].is_nan() || yv.data[i].is_nan();
        if end {
            if i > start {
                for j in start..i {
                    let k = if j + 1 < i { j + 1 } else { start };
                    edges.push((xv.data[j], yv.data[j], xv.data[k], yv.data[k]));
                }
            }
            start = i + 1;
        }
    }
    let mut inside = xq.clone();
    let mut on = xq.clone();
    for e in 0..xq.numel() {
        let (px, py) = (xq.data[e], yq.data[e]);
        let mut c = false;
        let mut edge = false;
        for &(x1, y1, x2, y2) in &edges {
            // on the edge: collinear and between the ends
            let cross = (x2 - x1) * (py - y1) - (y2 - y1) * (px - x1);
            let scale = (x2 - x1).abs().max((y2 - y1).abs()).max(1e-300);
            if cross.abs() <= 1e-12 * scale * scale.max(1.0) && px >= x1.min(x2) && px <= x1.max(x2) && py >= y1.min(y2) && py <= y1.max(y2) {
                edge = true;
            }
            if (y1 > py) != (y2 > py) && px < (x2 - x1) * (py - y1) / (y2 - y1) + x1 {
                c = !c;
            }
        }
        inside.data[e] = (c || edge) as i32 as f64;
        on.data[e] = edge as i32 as f64;
    }
    let mut out = vec![Value::Bool(inside)];
    if nargout > 1 {
        out.push(Value::Bool(on));
    }
    Ok(out)
}

fn convhull(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let first = mat(&a, 0)?;
    let (x, y) = if first.cols == 2 && a.get(1).is_none_or(|v| v.text().is_some()) {
        let n = first.rows;
        (first.data[..n].to_vec(), first.data[n..].to_vec())
    } else {
        let y = mat(&a, 1)?;
        if y.numel() != first.numel() {
            return Err(Error::msg("convhull: x and y must have the same number of elements"));
        }
        if a.get(2).is_some_and(|v| v.text().is_none()) {
            return Err(Error::msg("convhull: only two dimensions are supported"));
        }
        (first.data.into_vec(), y.data.into_vec())
    };
    let mut idx: Vec<usize> = (0..x.len()).filter(|&i| x[i].is_finite() && y[i].is_finite()).collect();
    idx.sort_by(|&i, &j| x[i].total_cmp(&x[j]).then(y[i].total_cmp(&y[j])).then(i.cmp(&j)));
    idx.dedup_by(|i, j| x[*i] == x[*j] && y[*i] == y[*j]);
    if idx.len() < 3 {
        return Err(Error::msg("convhull needs at least three points that are not all on a line"));
    }
    let cross = |o: usize, p: usize, q: usize| (x[p] - x[o]) * (y[q] - y[o]) - (y[p] - y[o]) * (x[q] - x[o]);
    // Andrew's monotone chain, counter-clockwise; collinear points left out
    let mut hull: Vec<usize> = Vec::new();
    for &i in &idx {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], i) <= 0.0 {
            hull.pop();
        }
        hull.push(i);
    }
    let lower = hull.len() + 1;
    for &i in idx.iter().rev().skip(1) {
        while hull.len() >= lower && cross(hull[hull.len() - 2], hull[hull.len() - 1], i) <= 0.0 {
            hull.pop();
        }
        hull.push(i);
    }
    if hull.len() < 4 {
        return Err(Error::msg("convhull: the points are all on a line"));
    }
    let area: f64 = hull.windows(2).map(|w| x[w[0]] * y[w[1]] - x[w[1]] * y[w[0]]).sum::<f64>() / 2.0;
    let mut out = vec![num(Matrix::col_vec(hull.iter().map(|&i| (i + 1) as f64).collect()))];
    if nargout > 1 {
        out.push(Value::scalar(area.abs()));
    }
    Ok(out)
}

fn dsearchn(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let p = mat(&a, 0)?;
    // dsearchn(P, T, PQ) also allowed: the triangulation is not needed
    let q = if a.len() >= 3 { mat(&a, 2)? } else { mat(&a, 1)? };
    if p.cols != q.cols {
        return Err(Error::msg(format!("dsearchn: P has {} columns but the query points have {}", p.cols, q.cols)));
    }
    let d = p.cols;
    let (mut k, mut dist) = (Vec::new(), Vec::new());
    for r in 0..q.rows {
        let mut best = (f64::INFINITY, 0usize);
        for s in 0..p.rows {
            let dd: f64 = (0..d).map(|c| (p.get(s, c) - q.get(r, c)).powi(2)).sum();
            if dd < best.0 {
                best = (dd, s);
            }
        }
        k.push((best.1 + 1) as f64);
        dist.push(best.0.sqrt());
    }
    let mut out = vec![num(Matrix::col_vec(k))];
    if nargout > 1 {
        out.push(num(Matrix::col_vec(dist)));
    }
    Ok(out)
}

// ---------------------------------------------------------------- signals

fn unwrap(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let p = mat(&a, 0)?;
    let tol = match a.get(1) {
        Some(v) if !v.to_matrix().is_ok_and(|m| m.is_empty()) => v.as_scalar()?.max(PI),
        _ => PI,
    };
    let dim = dim_at(&a, 2, &p)?;
    let len = p.dims().get(dim).copied().unwrap_or(1);
    Ok(vec![num(map_lines(&p, dim, len, |v| {
        let mut out = v.to_vec();
        let mut corr = 0.0;
        for i in 1..v.len() {
            let dp = v[i] - v[i - 1];
            // the jump brought into [−π, π), as MATLAB's mod
            let mut dps = (dp + PI).rem_euclid(2.0 * PI) - PI;
            if dps == -PI && dp > 0.0 {
                dps = PI;
            }
            if dp.abs() >= tol {
                corr += dps - dp;
            }
            out[i] = v[i] + corr;
        }
        out
    }))])
}

fn ffts(x: &[C], inverse: bool) -> Vec<C> {
    if inverse { crate::signal::fft::inverse(x) } else { crate::signal::fft::transform(x, false) }
}

/// Columns of a real or complex array (a row vector is one line).
fn lines_of(v: &Value) -> Result<(Vec<Vec<C>>, bool, bool)> {
    let (re, im) = crate::complex::parts(v)?;
    let row = re.rows == 1 && re.cols > 1;
    let (n, m) = if row { (re.cols, 1) } else { (re.rows, re.cols) };
    let real = im.data.iter().all(|&x| x == 0.0);
    let lines = (0..m).map(|c| (0..n).map(|r| C::new(re.data[c * n + r], im.data[c * n + r])).collect()).collect();
    Ok((lines, row, real))
}

fn from_lines(lines: Vec<Vec<C>>, row: bool, real: bool) -> Value {
    let m = lines.len();
    let n = lines.first().map_or(0, Vec::len);
    let re: Vec<f64> = lines.iter().flatten().map(|z| z.re).collect();
    let im: Vec<f64> = lines.iter().flatten().map(|z| z.im).collect();
    let (r, c) = if row { (1, n) } else { (n, m) };
    if real {
        num(Matrix::new(r, c, re))
    } else {
        crate::complex::complex_val(Matrix::new(r, c, re), Matrix::new(r, c, im))
    }
}

fn hilbert(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (lines, row, real) = lines_of(arg(&a, 0)?)?;
    if !real {
        return Err(Error::msg("hilbert: x must be real (its imaginary part is ignored in MATLAB)"));
    }
    let n = match a.get(1) {
        Some(v) => {
            let n = v.as_scalar()?;
            if !(n >= 1.0 && n.fract() == 0.0) {
                return Err(Error::msg("hilbert: n must be a positive whole number"));
            }
            n as usize
        }
        None => lines.first().map_or(0, Vec::len),
    };
    let out = lines
        .into_iter()
        .map(|mut l| {
            l.resize(n, C::new(0.0, 0.0));
            let mut f = ffts(&l, false);
            for (k, z) in f.iter_mut().enumerate() {
                let h = if k == 0 || (n % 2 == 0 && k == n / 2) { 1.0 } else if k < n.div_ceil(2) { 2.0 } else { 0.0 };
                *z = C::new(z.re * h, z.im * h);
            }
            ffts(&f, true)
        })
        .collect();
    Ok(vec![from_lines(out, row, false)])
}

fn interpft(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = arg(&a, 0)?;
    let ny0 = a.get(1).ok_or_else(|| Error::msg("interpft(x, n) needs the number of points n"))?.as_scalar()?;
    if !(ny0 >= 0.0 && ny0.fract() == 0.0) {
        return Err(Error::msg("interpft: n must be a whole number ≥ 0"));
    }
    if a.len() > 2 {
        let d = a[2].as_scalar()?;
        let (re, _) = crate::complex::parts(x)?;
        let along_rows = re.rows == 1 && re.cols > 1;
        if (d == 1.0 && along_rows) || (d == 2.0 && !along_rows && re.rows > 1) {
            return Err(Error::msg("interpft: use interpft(x.', n).' for the other dimension"));
        }
    }
    let (lines, row, real) = lines_of(x)?;
    let ny0 = ny0 as usize;
    let out = lines
        .into_iter()
        .map(|l| {
            let m = l.len();
            if ny0 == 0 || m == 0 {
                return Vec::new();
            }
            let (incr, ny) = if ny0 > m { (1, ny0) } else { (m / ny0 + 1, (m / ny0 + 1) * ny0) };
            let f = ffts(&l, false);
            let nyq = (m + 1).div_ceil(2);
            let mut b: Vec<C> = f[..nyq].to_vec();
            b.extend(std::iter::repeat_n(C::new(0.0, 0.0), ny - m));
            b.extend_from_slice(&f[nyq..]);
            if m % 2 == 0 {
                let h = C::new(b[nyq - 1].re / 2.0, b[nyq - 1].im / 2.0);
                b[nyq - 1] = h;
                b[nyq - 1 + ny - m] = h;
            }
            let y = ffts(&b, true);
            let s = ny as f64 / m as f64;
            y.iter().step_by(incr).map(|z| C::new(z.re * s, if real { 0.0 } else { z.im * s })).collect()
        })
        .collect();
    Ok(vec![from_lines(out, row, real)])
}

fn ecdf(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let y = mat(&a, 0)?;
    let mut v: Vec<f64> = y.data.iter().copied().filter(|x| !x.is_nan()).collect();
    if v.is_empty() {
        return Err(Error::msg("ecdf needs data that are not all NaN"));
    }
    v.sort_by(f64::total_cmp);
    let n = v.len() as f64;
    let (mut f, mut x) = (vec![0.0], vec![v[0]]);
    let mut i = 0;
    while i < v.len() {
        let mut j = i + 1;
        while j < v.len() && v[j] == v[i] {
            j += 1;
        }
        x.push(v[i]);
        f.push(j as f64 / n);
        i = j;
    }
    Ok(vec![num(Matrix::col_vec(f)), num(Matrix::col_vec(x))])
}

// ---------------------------------------------------------------- medfilt1, sgolay, sgolayfilt

fn medfilt1(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let (mut nums, mut truncate, mut omit) = (Vec::new(), false, false);
    for v in &a[1..] {
        match v.text().map(str::to_lowercase).as_deref() {
            Some("zeropad") => truncate = false,
            Some("truncate") => truncate = true,
            Some("omitnan") => omit = true,
            Some("includenan") => omit = false,
            Some(o) => return Err(Error::msg(format!("medfilt1: unknown option \"{o}\"")).hint("use \"zeropad\", \"truncate\", \"omitnan\" or \"includenan\"")),
            None => nums.push(v.clone()),
        }
    }
    let n = match nums.first() {
        Some(v) if !v.to_matrix().is_ok_and(|m| m.is_empty()) => {
            let n = v.as_scalar()?;
            if !(n >= 1.0 && n.fract() == 0.0) {
                return Err(Error::msg("medfilt1: the order n must be a positive whole number"));
            }
            n as usize
        }
        _ => 3,
    };
    let dim = match nums.get(2) {
        Some(_) => dim_at(&nums, 2, &x)?,
        None => crate::nd::default_dim(&x),
    };
    let len = x.dims().get(dim).copied().unwrap_or(1);
    let (before, after) = if n % 2 == 1 { ((n - 1) / 2, (n - 1) / 2) } else { (n / 2, n / 2 - 1) };
    Ok(vec![num(map_lines(&x, dim, len, |v| {
        let m = v.len() as isize;
        (0..m)
            .map(|k| {
                let mut w: Vec<f64> = Vec::with_capacity(n);
                for j in k - before as isize..=k + after as isize {
                    if j >= 0 && j < m {
                        w.push(v[j as usize]);
                    } else if !truncate {
                        w.push(0.0);
                    }
                }
                if w.iter().any(|v| v.is_nan()) {
                    if !omit {
                        return f64::NAN;
                    }
                    w.retain(|v| !v.is_nan());
                }
                if w.is_empty() {
                    return f64::NAN;
                }
                w.sort_by(f64::total_cmp);
                let h = w.len() / 2;
                if w.len() % 2 == 1 { w[h] } else { (w[h - 1] + w[h]) / 2.0 }
            })
            .collect()
    }))])
}

/// Savitzky–Golay matrices (MATLAB's sgolay): B = G·S'·W and G = S·(S'WS)⁻¹ with S the
/// Vandermonde matrix of the frame positions −(F−1)/2 … (F−1)/2.
fn sg_matrices(order: &Value, frame: &Value, weights: Option<&Value>, fname: &str) -> Result<(Matrix, Matrix)> {
    let k = order.as_scalar()?;
    let f = frame.as_scalar()?;
    if !(f >= 1.0 && f.fract() == 0.0 && f as usize % 2 == 1) {
        return Err(Error::msg(format!("{fname}: the frame length must be an odd positive whole number")));
    }
    if !(k >= 0.0 && k.fract() == 0.0 && k < f) {
        return Err(Error::msg(format!("{fname}: the order must be a whole number smaller than the frame length")));
    }
    let (k, f) = (k as usize, f as usize);
    let w: Vec<f64> = match weights {
        Some(v) if !v.to_matrix().is_ok_and(|m| m.is_empty()) => {
            let w = v.to_matrix()?;
            if w.numel() != f || w.data.iter().any(|&x| x.is_nan() || x <= 0.0) {
                return Err(Error::msg(format!("{fname}: the weights must be {f} positive numbers")));
            }
            w.data.to_vec()
        }
        _ => vec![1.0; f],
    };
    let h = (f as f64 - 1.0) / 2.0;
    let s = Matrix::new(f, k + 1, (0..=k).flat_map(|p| (0..f).map(move |i| (i as f64 - h).powi(p as i32))).collect());
    let mut sw = s.transpose();
    for (c, wc) in w.iter().enumerate() {
        for r in 0..=k {
            sw.set(r, c, sw.get(r, c) * wc);
        }
    }
    let g = s.matmul(&sw.matmul(&s)?.inv()?)?;
    Ok((g.matmul(&sw)?, g))
}

fn sgolay(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let (b, g) = sg_matrices(arg(&a, 0)?, arg(&a, 1)?, a.get(2), "sgolay")?;
    let mut out = vec![num(b)];
    if nargout > 1 {
        out.push(num(g));
    }
    Ok(out)
}

fn sgolayfilt(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let x = mat(&a, 0)?;
    let (b, _) = sg_matrices(arg(&a, 1)?, arg(&a, 2)?, a.get(3), "sgolayfilt")?;
    let dim = if a.len() > 4 { dim_at(&a, 4, &x)? } else { crate::nd::default_dim(&x) };
    let f = b.rows;
    let h = (f - 1) / 2;
    let len = x.dims().get(dim).copied().unwrap_or(1);
    if len < f {
        return Err(Error::msg(format!("sgolayfilt: the data must have at least framelen ({f}) points along the dimension")));
    }
    Ok(vec![num(map_lines(&x, dim, len, |v| {
        let n = v.len();
        let mut y = vec![0.0; n];
        // the start: rows F … h+2 of B on x(F:-1:1)
        for (r, yr) in y.iter_mut().enumerate().take(h) {
            let row = f - 1 - r;
            *yr = (0..f).map(|j| b.get(row, j) * v[f - 1 - j]).sum();
        }
        // the steady state: filter(B(h+1, :), 1, x)
        for k in f - 1..n {
            y[k - h] = (0..f).map(|j| b.get(h, j) * v[k - j]).sum();
        }
        // the end: rows h … 1 of B on x(end:-1:end-F+1)
        for i in 0..h {
            let row = h - 1 - i;
            y[n - h + i] = (0..f).map(|j| b.get(row, j) * v[n - 1 - j]).sum();
        }
        y
    }))])
}
