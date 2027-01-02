//! Interpolation: `interp1`, `interp2`, `spline`, `pchip`, `makima`, piecewise polynomials
//! (`ppval`, `mkpp`, `unmkpp`) and `griddedInterpolant`.
//!
//! The cubic methods are all piecewise cubic Hermite interpolants that differ only in the
//! slopes at the sample points: `spline` makes the second derivative continuous (not-a-knot
//! or clamped ends), `pchip` keeps the data's shape (Fritsch–Carlson, as MATLAB), `makima`
//! uses modified Akima weights. Piecewise polynomials use MATLAB's `pp` struct: `breaks`,
//! and `coefs` in local powers of (x - breaks(i)), highest first.

use super::{arg, mat, num};
use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::{Function, Value};
use crate::Interpreter;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Method {
    Linear,
    Nearest,
    Previous,
    Next,
    Spline,
    Pchip,
    Makima,
    /// Cubic convolution (Keys, a = -1/2) on a uniform grid; spline otherwise.
    Cubic,
}

const METHODS: &str = "\"linear\", \"nearest\", \"previous\", \"next\", \"spline\", \"pchip\", \"cubic\" or \"makima\"";

impl Method {
    /// `cubic` means pchip in interp1 and cubic convolution in interp2, as in MATLAB.
    pub(crate) fn parse(s: &str, two_d: bool) -> Result<Method> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "linear" | "*linear" => Method::Linear,
            "nearest" | "*nearest" => Method::Nearest,
            "previous" if !two_d => Method::Previous,
            "next" if !two_d => Method::Next,
            "spline" | "*spline" => Method::Spline,
            "pchip" | "*pchip" if !two_d => Method::Pchip,
            "cubic" | "*cubic" if two_d => Method::Cubic,
            "cubic" | "*cubic" => Method::Pchip,
            "v5cubic" => Method::Cubic,
            "makima" => Method::Makima,
            _ => {
                let list = if two_d { "\"linear\", \"nearest\", \"cubic\", \"spline\" or \"makima\"" } else { METHODS };
                return Err(Error::msg(format!("unknown interpolation method \"{s}\"")).hint(format!("use {list}")));
            }
        })
    }
    fn extrapolates_by_default(self) -> bool {
        matches!(self, Method::Spline | Method::Pchip | Method::Makima)
    }
}

/// What to return outside the sample points.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Extrap {
    Value(f64),
    /// Continue the end pieces.
    Extend,
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "interp1",
        "vq = interp1(x, v, xq) — values at xq of the function sampled as v at the points x (linear between points).\n  interp1(x, v, xq, method): \"linear\" (default), \"nearest\", \"previous\", \"next\", \"spline\", \"pchip\" (\"cubic\") or \"makima\".\n  Outside x the result is NaN, except for spline, pchip and makima, which extrapolate; interp1(x, v, xq, method, \"extrap\") extrapolates with any method, interp1(x, v, xq, method, val) uses val.\n  interp1(v, xq) takes x = 1:n. A matrix v is interpolated column by column; x need not be sorted.\n  pp = interp1(x, v, method, \"pp\") returns the piecewise polynomial (see ppval).",
        interp1,
    );
    for (name, help) in [
        ("spline", "pp = spline(x, y) — cubic spline through the points (x, y), not-a-knot ends, as a piecewise polynomial for ppval.\n  yq = spline(x, y, xq) — its values at xq (extrapolates outside x).\n  If y has two more values than x, the first and last are the slopes at the ends (clamped spline).\n  A matrix y (one row per component, columns matching x) gives a vector-valued spline."),
        ("pchip", "pp = pchip(x, y) — shape-preserving piecewise cubic Hermite interpolant (no overshoot; monotone data stays monotone).\n  yq = pchip(x, y, xq) — its values at xq. A matrix y has one row per component."),
        ("makima", "pp = makima(x, y) — modified Akima piecewise cubic interpolant: smooth, with less overshoot than spline.\n  yq = makima(x, y, xq) — its values at xq. A matrix y has one row per component."),
    ] {
        let m = match name {
            "spline" => Method::Spline,
            "pchip" => Method::Pchip,
            _ => Method::Makima,
        };
        it.register(name, help, move |_, a, _| {
            let x = mat(&a, 0)?;
            let y = mat(&a, 1)?;
            let pp = make_pp(&x.data, &y, m)?;
            match a.get(2) {
                None => Ok(vec![pp.to_value()]),
                Some(q) => num(pp.eval_shaped(&q.to_matrix()?)),
            }
        });
    }
    it.register(
        "ppval",
        "v = ppval(pp, xq) — values of the piecewise polynomial pp (from spline, pchip, makima or mkpp) at xq; the end pieces extend beyond the breaks.",
        |_, a, _| {
            let pp = Pp::from_value(arg(&a, 0)?)?;
            num(pp.eval_shaped(&mat(&a, 1)?))
        },
    );
    it.register(
        "mkpp",
        "pp = mkpp(breaks, coefs) — piecewise polynomial with pieces on [breaks(i), breaks(i+1)]; row i of coefs holds piece i in powers of (x - breaks(i)), highest first.\n  mkpp(breaks, coefs, d) — vector-valued with d components (coefs has d rows per piece).",
        |_, a, _| {
            let breaks = mat(&a, 0)?.data;
            let coefs = mat(&a, 1)?;
            let d = match a.get(2) {
                Some(v) => v.as_scalar()? as usize,
                None => 1,
            };
            let pieces = breaks.len().saturating_sub(1);
            if pieces == 0 || d == 0 {
                return Err(Error::msg("mkpp needs at least two breaks"));
            }
            // coefs may be given as a vector: split it into pieces*d rows
            let rows = pieces * d;
            if coefs.numel() % rows != 0 {
                return Err(Error::msg(format!("coefs has {} values, which is not a multiple of {} pieces × {d} components", coefs.numel(), pieces)));
            }
            let order = coefs.numel() / rows;
            let c = if coefs.rows == rows {
                coefs
            } else {
                // a row-major list of coefficients, as MATLAB reshapes it
                Matrix::new(order, rows, coefs.data.to_vec()).transpose()
            };
            num_pp(Pp { breaks: breaks.to_vec(), coefs: c, dim: d })
        },
    );
    it.register(
        "unmkpp",
        "[breaks, coefs, l, k, d] = unmkpp(pp) — the parts of a piecewise polynomial: breaks, coefficients, number of pieces, order and dimension.",
        |_, a, _| {
            let pp = Pp::from_value(arg(&a, 0)?)?;
            let (l, k) = (pp.pieces(), pp.coefs.cols);
            Ok(vec![
                Value::Num(Matrix::row_vec(pp.breaks.clone())),
                Value::Num(pp.coefs.clone()),
                Value::scalar(l as f64),
                Value::scalar(k as f64),
                Value::scalar(pp.dim as f64),
            ])
        },
    );
    it.register(
        "interp2",
        "Vq = interp2(X, Y, V, Xq, Yq) — interpolate the gridded data V (V(i, j) at x = X(j), y = Y(i)) at the points (Xq, Yq).\n  X and Y are grid vectors or meshgrid matrices. If Xq is a row and Yq a column, the result is on their grid.\n  interp2(..., method): \"linear\" (default), \"nearest\", \"cubic\", \"spline\" or \"makima\". interp2(..., method, extrapval) sets the value outside the grid (NaN by default).\n  interp2(V, Xq, Yq) takes X = 1:columns, Y = 1:rows; interp2(V, k) refines the grid k times (default 1).",
        interp2,
    );
    it.register(
        "griddedInterpolant",
        "F = griddedInterpolant(x, v) — an interpolating function for samples v at the points x; F(xq) gives values.\n  griddedInterpolant(x, v, method, extrapolation): methods as interp1; extrapolation \"linear\" etc. (default: by the method) or \"none\" (NaN).\n  Two dimensions: F = griddedInterpolant({x1, x2}, V) or griddedInterpolant(X1, X2, V) with ndgrid matrices, V(i, j) at (x1(i), x2(j)); F(xq1, xq2) gives values.\n  Three or more dimensions: griddedInterpolant({x1, ..., xn}, V) or (X1, ..., Xn, V) with ndgrid arrays; F(xq1, ..., xqn) gives values at points, F({g1, ..., gn}) on the grid of the vectors gk, F(Xq) at the rows of an m×n matrix.\n  F is a function handle (F.Values etc. are not available).",
        gridded,
    );
}

fn num_pp(pp: Pp) -> Result<Vec<Value>> {
    Ok(vec![pp.to_value()])
}

// ---------------------------------------------------------------- piecewise polynomials

#[derive(Clone, Debug)]
struct Pp {
    breaks: Vec<f64>,
    /// (pieces·dim) × order; row j·dim + l is component l of piece j.
    coefs: Matrix,
    dim: usize,
}

impl Pp {
    fn pieces(&self) -> usize {
        self.breaks.len() - 1
    }

    fn to_value(&self) -> Value {
        struct_val(StructArray::scalar(vec![
            ("form".into(), Value::Str("pp".into())),
            ("breaks".into(), Value::Num(Matrix::row_vec(self.breaks.clone()))),
            ("coefs".into(), Value::Num(self.coefs.clone())),
            ("pieces".into(), Value::scalar(self.pieces() as f64)),
            ("order".into(), Value::scalar(self.coefs.cols as f64)),
            ("dim".into(), Value::scalar(self.dim as f64)),
        ]))
    }

    fn from_value(v: &Value) -> Result<Pp> {
        let bad = || Error::msg("expected a piecewise polynomial (a struct from spline, pchip, makima or mkpp)");
        let Value::Struct(s) = v else { return Err(bad()) };
        let breaks = s.get(0, "breaks").ok_or_else(bad)?.to_matrix()?.data;
        let coefs = s.get(0, "coefs").ok_or_else(bad)?.to_matrix()?;
        let dim = match s.get(0, "dim") {
            Some(d) => d.as_scalar()? as usize,
            None => 1,
        };
        if breaks.len() < 2 || dim == 0 || coefs.rows != (breaks.len() - 1) * dim {
            return Err(Error::msg("the piecewise polynomial's breaks, coefs and dim do not match"));
        }
        Ok(Pp { breaks: breaks.to_vec(), coefs, dim })
    }

    /// Component `l` at x: the piece containing x, the end pieces outside.
    fn eval(&self, x: f64, l: usize) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        let j = find_interval(&self.breaks, x);
        let t = x - self.breaks[j];
        let row = j * self.dim + l;
        (0..self.coefs.cols).fold(0.0, |acc, c| acc * t + self.coefs.get(row, c))
    }

    /// Values at the points of `q`: shaped like q for a scalar pp, dim × numel(q) otherwise.
    fn eval_shaped(&self, q: &Matrix) -> Matrix {
        if self.dim == 1 {
            return q.map(|x| self.eval(x, 0));
        }
        let mut out = Matrix::zeros(self.dim, q.numel());
        for (k, &x) in q.data.iter().enumerate() {
            for l in 0..self.dim {
                out.set(l, k, self.eval(x, l));
            }
        }
        out
    }
}

/// Index i of the interval [x(i), x(i+1)] holding q, clamped to the end intervals.
fn find_interval(x: &[f64], q: f64) -> usize {
    let n = x.len();
    if n < 2 {
        return 0;
    }
    x.partition_point(|&v| v <= q).saturating_sub(1).min(n - 2)
}

pub(super) fn check_points(x: &[f64]) -> Result<()> {
    if x.len() < 2 {
        return Err(Error::msg("interpolation needs at least two sample points"));
    }
    if x.iter().any(|v| !v.is_finite()) {
        return Err(Error::msg("the sample points must be finite"));
    }
    if x.windows(2).any(|w| w[1] <= w[0]) {
        return Err(Error::msg("the sample points must be distinct").hint("remove repeated x values, e.g. with unique"));
    }
    Ok(())
}

/// Slopes for each cubic method at the (sorted, distinct) points x.
fn slopes(x: &[f64], y: &[f64], m: Method, ends: Option<(f64, f64)>) -> Vec<f64> {
    let n = x.len();
    let h: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
    let del: Vec<f64> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / h[i]).collect();
    if n == 2 && ends.is_none() {
        return vec![del[0], del[0]];
    }
    match m {
        Method::Pchip => pchip_slopes(&h, &del),
        Method::Makima => makima_slopes(&del),
        _ => spline_slopes(&h, &del, ends),
    }
}

fn spline_slopes(h: &[f64], del: &[f64], ends: Option<(f64, f64)>) -> Vec<f64> {
    let n = h.len() + 1;
    if let (None, 3) = (ends, n) {
        // not-a-knot through three points is the parabola through them
        let c = (del[1] - del[0]) / (h[0] + h[1]);
        return vec![del[0] - c * h[0], del[0] + c * h[0], del[1] + c * h[1]];
    }
    // tridiagonal system: sub[i] s[i-1] + dia[i] s[i] + sup[i] s[i+1] = rhs[i]
    let (mut sub, mut dia, mut sup, mut rhs) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    for i in 1..n - 1 {
        sub[i] = h[i];
        dia[i] = 2.0 * (h[i - 1] + h[i]);
        sup[i] = h[i - 1];
        rhs[i] = 3.0 * (h[i] * del[i - 1] + h[i - 1] * del[i]);
    }
    match ends {
        Some((a, b)) => {
            dia[0] = 1.0;
            rhs[0] = a;
            dia[n - 1] = 1.0;
            rhs[n - 1] = b;
        }
        None => {
            let x31 = h[0] + h[1];
            dia[0] = h[1];
            sup[0] = x31;
            rhs[0] = ((h[0] + 2.0 * x31) * h[1] * del[0] + h[0] * h[0] * del[1]) / x31;
            let xn = h[n - 2] + h[n - 3];
            sub[n - 1] = xn;
            dia[n - 1] = h[n - 3];
            rhs[n - 1] = (h[n - 2] * h[n - 2] * del[n - 3] + (2.0 * xn + h[n - 2]) * h[n - 3] * del[n - 2]) / xn;
        }
    }
    solve_tridiagonal(sub, dia, sup, rhs)
}

/// Gaussian elimination of a tridiagonal system, with row swaps when a pivot is smaller
/// than the entry below it (the not-a-knot rows are not diagonally dominant).
fn solve_tridiagonal(sub: Vec<f64>, dia: Vec<f64>, sup: Vec<f64>, rhs: Vec<f64>) -> Vec<f64> {
    let n = dia.len();
    // each row as up to three bands: a[i][0..3] = columns i, i+1, i+2 after elimination
    let mut rows: Vec<[f64; 3]> = (0..n).map(|i| [dia[i], sup[i], 0.0]).collect();
    let mut lower: Vec<f64> = sub.clone();
    let mut b = rhs;
    for i in 0..n - 1 {
        // candidate rows i and i+1; row i+1 has entry lower[i+1] in column i
        if lower[i + 1].abs() > rows[i][0].abs() {
            // swap: row i+1 has columns i, i+1, i+2 = lower, dia, sup
            let r1 = [lower[i + 1], rows[i + 1][0], rows[i + 1][1]];
            let r0 = rows[i];
            rows[i] = r1;
            // old row i, shifted: its column i entry r0[0] is eliminated below
            rows[i + 1] = [r0[1], r0[2], 0.0];
            lower[i + 1] = r0[0];
            b.swap(i, i + 1);
        }
        let f = lower[i + 1] / rows[i][0];
        rows[i + 1][0] -= f * rows[i][1];
        rows[i + 1][1] -= f * rows[i][2];
        b[i + 1] -= f * b[i];
        lower[i + 1] = 0.0;
    }
    let mut s = vec![0.0; n];
    for i in (0..n).rev() {
        let mut v = b[i];
        if i + 1 < n {
            v -= rows[i][1] * s[i + 1];
        }
        if i + 2 < n {
            v -= rows[i][2] * s[i + 2];
        }
        s[i] = v / rows[i][0];
    }
    s
}

fn pchip_slopes(h: &[f64], del: &[f64]) -> Vec<f64> {
    let n = h.len() + 1;
    let mut d = vec![0.0; n];
    for k in 1..n - 1 {
        if del[k - 1].signum() * del[k].signum() > 0.0 && del[k - 1] != 0.0 && del[k] != 0.0 {
            let w1 = 2.0 * h[k] + h[k - 1];
            let w2 = h[k] + 2.0 * h[k - 1];
            d[k] = (w1 + w2) / (w1 / del[k - 1] + w2 / del[k]);
        }
    }
    let end = |h0: f64, h1: f64, d0: f64, d1: f64| {
        let d = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
        if d.signum() != d0.signum() || d0 == 0.0 {
            0.0
        } else if d0.signum() != d1.signum() && d.abs() > (3.0 * d0).abs() {
            3.0 * d0
        } else {
            d
        }
    };
    d[0] = end(h[0], h[1], del[0], del[1]);
    d[n - 1] = end(h[n - 2], h[n - 3], del[n - 2], del[n - 3]);
    d
}

fn makima_slopes(del: &[f64]) -> Vec<f64> {
    let n = del.len() + 1;
    // two extra slopes at each end, extrapolated linearly
    let d0 = 2.0 * del[0] - del[1];
    let dm1 = 2.0 * d0 - del[0];
    let dn = 2.0 * del[n - 2] - del[n - 3];
    let dn1 = 2.0 * dn - del[n - 2];
    let mut e = vec![dm1, d0];
    e.extend_from_slice(del);
    e.push(dn);
    e.push(dn1);
    let w: Vec<f64> = e.windows(2).map(|p| (p[1] - p[0]).abs() + ((p[1] + p[0]) / 2.0).abs()).collect();
    (0..n)
        .map(|i| {
            let (w1, w2) = (w[i], w[i + 2]);
            let (d1, d2) = (e[i + 1], e[i + 2]);
            if w1 + w2 == 0.0 { (d1 + d2) / 2.0 } else { (w2 * d1 + w1 * d2) / (w1 + w2) }
        })
        .collect()
}

/// Hermite cubic coefficients (highest power first) of each piece.
fn hermite(x: &[f64], y: &[f64], d: &[f64]) -> Vec<[f64; 4]> {
    (0..x.len() - 1)
        .map(|i| {
            let h = x[i + 1] - x[i];
            let del = (y[i + 1] - y[i]) / h;
            [(d[i] - 2.0 * del + d[i + 1]) / (h * h), (3.0 * del - 2.0 * d[i] - d[i + 1]) / h, d[i], y[i]]
        })
        .collect()
}

/// The piecewise polynomial of a cubic method through (x, y); y is a vector, or a matrix
/// with one row per component (and two extra columns of end slopes for a clamped spline).
fn make_pp(x: &[f64], y: &Matrix, m: Method) -> Result<Pp> {
    let n = x.len();
    let (dim, cols) = if y.rows == 1 || y.cols == 1 { (1, y.numel()) } else { (y.rows, y.cols) };
    let clamped = m == Method::Spline && cols == n + 2;
    if cols != n && !clamped {
        return Err(Error::msg(format!("x has {n} points but y has {cols} values")).hint(if m == Method::Spline { "y must have as many values as x, or two more (the end slopes)" } else { "y must have as many values as x" }));
    }
    // sort the points
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let xs: Vec<f64> = order.iter().map(|&i| x[i]).collect();
    check_points(&xs)?;
    let comp = |l: usize, k: usize| if dim == 1 { y.data[k] } else { y.get(l, k) };
    let mut coefs = Matrix::zeros((n - 1) * dim, 4);
    for l in 0..dim {
        let off = usize::from(clamped);
        let ys: Vec<f64> = order.iter().map(|&i| comp(l, i + off)).collect();
        let ends = clamped.then(|| (comp(l, 0), comp(l, cols - 1)));
        let d = slopes(&xs, &ys, m, ends);
        for (j, c) in hermite(&xs, &ys, &d).iter().enumerate() {
            for (k, v) in c.iter().enumerate() {
                coefs.set(j * dim + l, k, *v);
            }
        }
    }
    Ok(Pp { breaks: xs, coefs, dim })
}

// ---------------------------------------------------------------- interp1

/// Interpolate one column (x sorted and distinct) at the points q.
pub(crate) fn interp_column(x: &[f64], y: &[f64], q: &[f64], m: Method, ex: Extrap) -> Vec<f64> {
    let n = x.len();
    let (lo, hi) = (x[0], x[n - 1]);
    let m = if m == Method::Cubic && !uniform(x) { Method::Spline } else { m };
    let pp = matches!(m, Method::Spline | Method::Pchip | Method::Makima).then(|| {
        let d = slopes(x, y, m, None);
        hermite(x, y, &d)
    });
    q.iter()
        .map(|&t| {
            if t.is_nan() {
                return f64::NAN;
            }
            let outside = t < lo || t > hi;
            if let (true, Extrap::Value(v)) = (outside, ex) {
                return v;
            }
            let i = find_interval(x, t);
            match m {
                Method::Linear => y[i] + (t - x[i]) / (x[i + 1] - x[i]) * (y[i + 1] - y[i]),
                Method::Nearest => {
                    if t - x[i] >= x[i + 1] - t { y[i + 1] } else { y[i] }
                }
                Method::Previous => {
                    if t >= hi {
                        y[n - 1]
                    } else if t < lo {
                        f64::NAN
                    } else {
                        y[i]
                    }
                }
                Method::Next => {
                    if t <= lo {
                        y[0]
                    } else if t > hi {
                        f64::NAN
                    } else if t == x[i] {
                        y[i]
                    } else {
                        y[i + 1]
                    }
                }
                Method::Cubic => weights(x, t, Method::Cubic).iter().map(|&(k, w)| w * y[k]).sum(),
                _ => {
                    let c = &pp.as_ref().expect("cubic pieces")[i];
                    let s = t - x[i];
                    ((c[0] * s + c[1]) * s + c[2]) * s + c[3]
                }
            }
        })
        .collect()
}

pub(super) fn uniform(x: &[f64]) -> bool {
    let n = x.len();
    let h = (x[n - 1] - x[0]) / (n - 1) as f64;
    x.windows(2).all(|w| ((w[1] - w[0]) - h).abs() <= 1e-10 * h.abs().max(f64::MIN_POSITIVE))
}

/// Weights on the samples for the local methods at one point (the index is clamped, so
/// points outside continue the end pieces).
pub(super) fn weights(x: &[f64], t: f64, m: Method) -> Vec<(usize, f64)> {
    let n = x.len();
    let i = find_interval(x, t);
    let s = (t - x[i]) / (x[i + 1] - x[i]);
    match m {
        Method::Nearest => {
            let k = if t <= x[0] {
                0
            } else if t >= x[n - 1] {
                n - 1
            } else if s >= 0.5 {
                i + 1
            } else {
                i
            };
            vec![(k, 1.0)]
        }
        Method::Cubic if n >= 3 => {
            // Keys kernel on samples i-1 .. i+2; missing end samples are 3 f0 - 3 f1 + f2
            let w = [(-s * s * s + 2.0 * s * s - s) / 2.0, (3.0 * s * s * s - 5.0 * s * s + 2.0) / 2.0, (-3.0 * s * s * s + 4.0 * s * s + s) / 2.0, (s * s * s - s * s) / 2.0];
            let mut out: Vec<(usize, f64)> = Vec::with_capacity(6);
            for (o, &wk) in w.iter().enumerate() {
                let k = i as isize + o as isize - 1;
                if k < 0 {
                    out.extend([(0, 3.0 * wk), (1, -3.0 * wk), (2, wk)]);
                } else if k as usize >= n {
                    out.extend([(n - 1, 3.0 * wk), (n - 2, -3.0 * wk), (n - 3, wk)]);
                } else {
                    out.push((k as usize, wk));
                }
            }
            out
        }
        _ => vec![(i, 1.0 - s), (i + 1, s)],
    }
}

fn interp1(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let nnum = a.iter().take_while(|v| v.text().is_none()).count();
    let rest = &a[nnum..];
    let (x, v, q): (Option<Matrix>, Matrix, Option<Matrix>) = match nnum {
        // interp1(x, v, method, "pp")
        2 if rest.len() == 2 && rest[1].text().is_some_and(|s| s.eq_ignore_ascii_case("pp")) => (Some(mat(&a, 0)?), mat(&a, 1)?, None),
        2 => (None, mat(&a, 0)?, Some(mat(&a, 1)?)),
        3 => (Some(mat(&a, 0)?), mat(&a, 1)?, Some(mat(&a, 2)?)),
        _ => return Err(Error::msg("interp1 needs (x, v, xq) or (v, xq), then optionally a method and an extrapolation").hint("for example interp1([1 2 3], [10 20 30], 2.5)")),
    };
    let method = match rest.first() {
        Some(s) => Method::parse(s.as_str()?, false)?,
        None => Method::Linear,
    };
    let Some(q) = q else {
        if !matches!(method, Method::Spline | Method::Pchip | Method::Makima | Method::Linear) {
            return Err(Error::msg("interp1(..., \"pp\") supports the linear, spline, pchip and makima methods"));
        }
        let x = x.expect("x");
        let vv = if v.rows == 1 || v.cols == 1 { Matrix::row_vec(v.data.to_vec()) } else { v.transpose() };
        if method == Method::Linear {
            check_points(&x.data)?;
            let n = x.numel();
            let mut coefs = Matrix::zeros(n - 1, 2);
            for j in 0..n - 1 {
                coefs.set(j, 0, (vv.data[j + 1] - vv.data[j]) / (x.data[j + 1] - x.data[j]));
                coefs.set(j, 1, vv.data[j]);
            }
            return num_pp(Pp { breaks: x.data.to_vec(), coefs, dim: 1 });
        }
        return num_pp(make_pp(&x.data, &vv, method)?);
    };
    let ex = match rest.get(1) {
        None if method.extrapolates_by_default() => Extrap::Extend,
        None => Extrap::Value(f64::NAN),
        Some(Value::Str(s) | Value::Char(s)) if s.eq_ignore_ascii_case("extrap") => Extrap::Extend,
        Some(e) => Extrap::Value(e.as_scalar().map_err(|_| Error::msg("the extrapolation must be \"extrap\" or a number"))?),
    };
    crate::arity::at_most("interp1", nnum + 2, a.len())?;
    let vector = v.rows == 1 || v.cols == 1;
    let (n, k) = if vector { (v.numel(), 1) } else { (v.rows, v.cols) };
    let x = x.map(|m| m.data).unwrap_or_else(|| (1..=n).map(|i| i as f64).collect());
    if x.len() != n {
        return Err(Error::msg(format!("x has {} points but v has {n} values{}", x.len(), if vector { "" } else { " per column" })));
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| x[i].total_cmp(&x[j]));
    let xs: Vec<f64> = order.iter().map(|&i| x[i]).collect();
    check_points(&xs)?;
    if vector {
        let ys: Vec<f64> = order.iter().map(|&i| v.data[i]).collect();
        return num(Matrix::new(q.rows, q.cols, interp_column(&xs, &ys, &q.data, method, ex)));
    }
    if !(q.rows == 1 || q.cols == 1) {
        return Err(Error::msg("with a matrix v, xq must be a vector (N-d results are not supported)"));
    }
    let mut out = Matrix::zeros(q.numel(), k);
    for c in 0..k {
        let ys: Vec<f64> = order.iter().map(|&i| v.get(i, c)).collect();
        for (r, val) in interp_column(&xs, &ys, &q.data, method, ex).into_iter().enumerate() {
            out.set(r, c, val);
        }
    }
    num(out)
}

// ---------------------------------------------------------------- interp2

/// Grid vectors from vectors or meshgrid matrices.
fn grid_vec(m: &Matrix, along_cols: bool) -> Vec<f64> {
    if m.rows == 1 || m.cols == 1 {
        m.data.to_vec()
    } else if along_cols {
        (0..m.cols).map(|c| m.get(0, c)).collect()
    } else {
        (0..m.rows).map(|r| m.get(r, 0)).collect()
    }
}

fn interp2(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let nnum = a.iter().take_while(|v| v.text().is_none()).count();
    let rest = &a[nnum..];
    let method = match rest.first() {
        Some(s) => Method::parse(s.as_str()?, true)?,
        None => Method::Linear,
    };
    let ex = match rest.get(1) {
        None => Extrap::Value(f64::NAN),
        // used by griddedInterpolant
        Some(Value::Str(s) | Value::Char(s)) if s.eq_ignore_ascii_case("extrap") => Extrap::Extend,
        Some(e) => Extrap::Value(e.as_scalar()?),
    };
    crate::arity::at_most("interp2", nnum + 2, a.len())?;
    let (x, y, v, xq, yq) = match nnum {
        1 | 2 => {
            let v = mat(&a, 0)?;
            let k = if nnum == 2 { a[1].as_scalar()? } else { 1.0 };
            if !(0.0..=60.0).contains(&k) || k.fract() != 0.0 {
                return Err(Error::msg(format!("the refinement k must be a whole number from 0 to 60, got {}", crate::value::fmt_num(k))));
            }
            let step = 0.5f64.powi(k as i32);
            let size = |n: usize| ((n.max(1) - 1) as f64 / step).round() as usize + 1;
            crate::alloc::numel(&[size(v.rows), size(v.cols)])?;
            let pts = |n: usize| -> Vec<f64> {
                let m = ((n - 1) as f64 / step).round() as usize;
                (0..=m).map(|i| 1.0 + i as f64 * step).collect()
            };
            let (gx, gy) = (pts(v.cols.max(1)), pts(v.rows.max(1)));
            let x: Vec<f64> = (1..=v.cols).map(|i| i as f64).collect();
            let y: Vec<f64> = (1..=v.rows).map(|i| i as f64).collect();
            (x, y, v, Matrix::row_vec(gx), Matrix::col_vec(gy))
        }
        3 => {
            let v = mat(&a, 0)?;
            ((1..=v.cols).map(|i| i as f64).collect(), (1..=v.rows).map(|i| i as f64).collect(), v, mat(&a, 1)?, mat(&a, 2)?)
        }
        5 => (grid_vec(&mat(&a, 0)?, true), grid_vec(&mat(&a, 1)?, false), mat(&a, 2)?, mat(&a, 3)?, mat(&a, 4)?),
        _ => return Err(Error::msg("interp2 needs (X, Y, V, Xq, Yq) or (V, Xq, Yq), then optionally a method and an extrapolation value")),
    };
    if x.len() != v.cols || y.len() != v.rows {
        return Err(Error::msg(format!("V is {}×{} but the grid has {} y and {} x values", v.rows, v.cols, y.len(), x.len())).hint("V(i, j) is the value at x(j), y(i): rows follow y"));
    }
    // sort both grid vectors (and V with them)
    let sort = |g: &[f64]| -> Vec<usize> {
        let mut o: Vec<usize> = (0..g.len()).collect();
        o.sort_by(|&i, &j| g[i].total_cmp(&g[j]));
        o
    };
    let (ox, oy) = (sort(&x), sort(&y));
    let xs: Vec<f64> = ox.iter().map(|&i| x[i]).collect();
    let ys: Vec<f64> = oy.iter().map(|&i| y[i]).collect();
    check_points(&xs)?;
    check_points(&ys)?;
    let vs = Matrix::new(v.rows, v.cols, ox.iter().flat_map(|&c| oy.iter().map(move |&r| (r, c))).map(|(r, c)| v.get(r, c)).collect());
    // vectors of different orientation span a grid
    let grid = xq.rows == 1 && yq.cols == 1 && !(xq.numel() == 1 && yq.numel() == 1) && (xq.cols > 1 || yq.rows > 1);
    let (qx, qy, rows, cols) = if grid {
        let (nx, ny) = (xq.numel(), yq.numel());
        let qx: Vec<f64> = xq.data.iter().flat_map(|&v| std::iter::repeat_n(v, ny)).collect();
        let qy: Vec<f64> = (0..nx).flat_map(|_| yq.data.iter().copied()).collect();
        (qx, qy, ny, nx)
    } else {
        if xq.rows != yq.rows || xq.cols != yq.cols {
            return Err(Error::msg(format!("Xq is {}×{} but Yq is {}×{}", xq.rows, xq.cols, yq.rows, yq.cols)).hint("give query points of the same size, or a row of x values and a column of y values for a grid"));
        }
        (xq.data.to_vec(), yq.data.to_vec(), xq.rows, xq.cols)
    };
    num(Matrix::new(rows, cols, interp2_points(&xs, &ys, &vs, &qx, &qy, method, ex)))
}

fn interp2_points(x: &[f64], y: &[f64], v: &Matrix, qx: &[f64], qy: &[f64], m: Method, ex: Extrap) -> Vec<f64> {
    let m = if m == Method::Cubic && !(uniform(x) && uniform(y)) { Method::Spline } else { m };
    let inside = |px: f64, py: f64| px >= x[0] && px <= x[x.len() - 1] && py >= y[0] && py <= y[y.len() - 1];
    let local = matches!(m, Method::Linear | Method::Nearest | Method::Cubic);
    // per-row piecewise polynomials for the tensor-product methods
    let row_pp: Vec<Vec<[f64; 4]>> = if local {
        vec![]
    } else {
        (0..v.rows)
            .map(|r| {
                let yr: Vec<f64> = (0..v.cols).map(|c| v.get(r, c)).collect();
                hermite(x, &yr, &slopes(x, &yr, m, None))
            })
            .collect()
    };
    qx.iter()
        .zip(qy)
        .map(|(&px, &py)| {
            if px.is_nan() || py.is_nan() {
                return f64::NAN;
            }
            if let (false, Extrap::Value(val)) = (inside(px, py), ex) {
                return val;
            }
            if local {
                let wx = weights(x, px, m);
                let wy = weights(y, py, m);
                wy.iter().map(|&(r, a)| wx.iter().map(|&(c, b)| a * b * v.get(r, c)).sum::<f64>()).sum()
            } else {
                let i = find_interval(x, px);
                let s = px - x[i];
                let col: Vec<f64> = row_pp
                    .iter()
                    .map(|p| {
                        let c = p[i];
                        ((c[0] * s + c[1]) * s + c[2]) * s + c[3]
                    })
                    .collect();
                interp_column(y, &col, &[py], m, Extrap::Extend)[0]
            }
        })
        .collect()
}

// ---------------------------------------------------------------- griddedInterpolant

fn gridded(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let nnum = a.iter().take_while(|v| v.text().is_none()).count();
    let rest = &a[nnum..];
    crate::arity::at_most("griddedInterpolant", nnum + 2, a.len())?;
    let method = match rest.first() {
        Some(s) => s.as_str()?.to_string(),
        None => "linear".to_string(),
    };
    let extrap = match rest.get(1) {
        Some(s) => !s.as_str()?.eq_ignore_ascii_case("none"),
        None => true,
    };
    let ex = if extrap { Value::Str("extrap".into()) } else { Value::scalar(f64::NAN) };
    let mut cap = HashMap::new();
    cap.insert("gi_method".to_string(), Value::Str(method.clone()));
    cap.insert("gi_extrap".to_string(), ex);
    // the grid: {x1, x2}, (x, v), (X1, X2, V) or (v)
    let (grids, v): (Vec<Matrix>, Matrix) = match (nnum, a.first()) {
        (2, Some(Value::Cell(c))) => (c.data.iter().map(|g| g.to_matrix()).collect::<Result<_>>()?, mat(&a, 1)?),
        (1, _) => {
            let v = mat(&a, 0)?;
            if v.rows == 1 || v.cols == 1 {
                (vec![Matrix::row_vec((1..=v.numel()).map(|i| i as f64).collect())], v)
            } else {
                // the grid 1:size(V, k) in each dimension
                (v.dims().iter().map(|&n| Matrix::row_vec((1..=n).map(|i| i as f64).collect())).collect(), v)
            }
        }
        (2, _) => (vec![mat(&a, 0)?], mat(&a, 1)?),
        // N-D: griddedInterpolant(X1, ..., Xn, V) with ndgrid arrays
        (k, _) if k >= 4 => {
            let v = mat(&a, k - 1)?;
            let d = v.dims();
            if d.len() != k - 1 {
                return Err(Error::msg(format!("{} grid arrays were given for a {}-D array of values", k - 1, d.len())));
            }
            let grids = (0..k - 1)
                .map(|j| {
                    let g = mat(&a, j)?;
                    if g.numel() == d[j] {
                        return Ok(g);
                    }
                    let stride: usize = d[..j].iter().product();
                    Ok(Matrix::row_vec((0..d[j]).map(|i| g.data.get(i * stride).copied().unwrap_or(f64::NAN)).collect()))
                })
                .collect::<Result<_>>()?;
            (grids, v)
        }
        (3, _) => {
            let (g1, g2) = (mat(&a, 0)?, mat(&a, 1)?);
            (vec![Matrix::col_vec(grid_vec(&g1, false)), Matrix::row_vec(grid_vec(&g2, true))], mat(&a, 2)?)
        }
        _ => return Err(Error::msg("griddedInterpolant needs (x, v), ({x1, x2}, V) or (X1, X2, V), then optionally a method and an extrapolation method")),
    };
    let src = match grids.len() {
        1 => {
            let m = Method::parse(&method, false)?;
            if grids[0].numel() != v.numel() {
                return Err(Error::msg(format!("the grid has {} points but there are {} values", grids[0].numel(), v.numel())));
            }
            check_points(&{
                let mut s = grids[0].data.clone();
                s.sort_by(f64::total_cmp);
                s
            })?;
            let _ = m;
            cap.insert("gi_x".to_string(), Value::Num(grids[0].clone()));
            cap.insert("gi_v".to_string(), Value::Num(Matrix::col_vec(v.data.to_vec())));
            "@(xq) interp1(gi_x, gi_v, xq, gi_method, gi_extrap)"
        }
        2 => {
            Method::parse(&method, true)?;
            let (g1, g2) = (&grids[0], &grids[1]);
            if v.rows != g1.numel() || v.cols != g2.numel() {
                return Err(Error::msg(format!("V is {}×{} but the grid is {}×{}", v.rows, v.cols, g1.numel(), g2.numel())).hint("V(i, j) is the value at (x1(i), x2(j))"));
            }
            cap.insert("gi_x1".to_string(), Value::Num(g1.clone()));
            cap.insert("gi_x2".to_string(), Value::Num(g2.clone()));
            cap.insert("gi_v".to_string(), Value::Num(v));
            "@(xq1, xq2) interp2(gi_x2, gi_x1, gi_v, xq2, xq1, gi_method, gi_extrap)"
        }
        n => {
            super::interpn::parse_method(&method, "interpn")?;
            cap.insert("gi_grid".to_string(), Value::Cell(Rc::new(crate::containers::CellArray::row(grids.into_iter().map(Value::Num).collect()))));
            cap.insert("gi_v".to_string(), Value::Num(v));
            let _ = n;
            "@(varargin) interpn(gi_grid, gi_v, varargin{:}, gi_method, gi_extrap)"
        }
    };
    let stmts = crate::parser::parse(src)?;
    let Some(crate::ast::StmtKind::Expr(crate::ast::Expr::AnonFn(params, body))) = stmts.into_iter().next().map(|s| s.kind) else {
        return Err(Error::msg("internal error building the interpolant"));
    };
    Ok(vec![Value::Func(Rc::new(Function::Anon { params, body, captured: Rc::new(cap), tape: None }))])
}
