//! Scattered 2-D data: `delaunay`, `scatteredInterpolant`, and the triangulation behind
//! `griddata`.
//!
//! The triangulation comes from the PDE mesher ([`crate::pde::mesh::triangulate`]). On it:
//! - **linear**: the plane through the corners of the triangle that holds the point;
//! - **natural**: Sibson's natural neighbour interpolation. The point is inserted (in
//!   thought) into the triangulation; the area each neighbour's Voronoi cell loses to the
//!   new cell is its weight. The cavity of triangles whose circumcircles hold the point
//!   gives those areas (Watson's method);
//! - **cubic**: Clough–Tocher, as SciPy's `CloughTocher2DInterpolator`: each triangle is split
//!   at its centroid into three cubic pieces, C¹ across every edge, with gradients at the
//!   points estimated by a global minimum-curvature fit (Nielson).
//!
//! Outside the convex hull of the points these give NaN; `scatteredInterpolant` can
//! extrapolate linearly from the nearest edge of the hull, or take the nearest point.

use crate::error::{Error, Result};
use crate::everyday_numeric::{mat, num};
use crate::handles::{object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(crate) const NONE: usize = usize::MAX;

/// A Delaunay triangulation with the neighbour across each edge.
#[derive(Debug)]
pub(crate) struct Tri2 {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// counter-clockwise corners
    pub t: Vec<[usize; 3]>,
    /// the triangle across the edge opposite corner i (NONE on the hull)
    pub nb: Vec<[usize; 3]>,
}

impl Tri2 {
    /// Triangulate points that do not repeat.
    pub fn new(x: Vec<f64>, y: Vec<f64>) -> Tri2 {
        let pts: Vec<(f64, f64)> = x.iter().zip(&y).map(|(&a, &b)| (a, b)).collect();
        let t = crate::pde::mesh::triangulate(&pts);
        Tri2::from_triangles(x, y, t)
    }

    /// A triangulation from counter-clockwise triangles, with their neighbours.
    pub fn from_triangles(x: Vec<f64>, y: Vec<f64>, t: Vec<[usize; 3]>) -> Tri2 {
        let mut edges: HashMap<(usize, usize), (usize, usize)> = HashMap::with_capacity(3 * t.len());
        let mut nb = vec![[NONE; 3]; t.len()];
        for (k, tri) in t.iter().enumerate() {
            for i in 0..3 {
                let (a, b) = (tri[(i + 1) % 3], tri[(i + 2) % 3]);
                if let Some(&(k2, i2)) = edges.get(&(b, a)) {
                    nb[k][i] = k2;
                    nb[k2][i2] = k;
                } else {
                    edges.insert((a, b), (k, i));
                }
            }
        }
        Tri2 { x, y, t, nb }
    }

    /// Barycentric coordinates of (qx, qy) in triangle k (negative outside it).
    fn bary(&self, k: usize, qx: f64, qy: f64) -> [f64; 3] {
        let [a, b, c] = self.t[k];
        let (x1, y1, x2, y2, x3, y3) = (self.x[a], self.y[a], self.x[b], self.y[b], self.x[c], self.y[c]);
        let det = (y2 - y3) * (x1 - x3) + (x3 - x2) * (y1 - y3);
        let l1 = ((y2 - y3) * (qx - x3) + (x3 - x2) * (qy - y3)) / det;
        let l2 = ((y3 - y1) * (qx - x3) + (x1 - x3) * (qy - y3)) / det;
        [l1, l2, 1.0 - l1 - l2]
    }

    /// The triangle that holds the point and its barycentric coordinates, walking from
    /// `hint`; None outside the hull.
    pub fn locate(&self, qx: f64, qy: f64, hint: &mut usize) -> Option<(usize, [f64; 3])> {
        if self.t.is_empty() || !(qx.is_finite() && qy.is_finite()) {
            return None;
        }
        let mut k = (*hint).min(self.t.len() - 1);
        for _ in 0..self.t.len() + 10 {
            let b = self.bary(k, qx, qy);
            let (i, m) = b.iter().enumerate().fold((0, f64::INFINITY), |acc, (i, &v)| if v < acc.1 { (i, v) } else { acc });
            if m >= -1e-12 {
                *hint = k;
                return Some((k, b));
            }
            if self.nb[k][i] == NONE {
                break;
            }
            k = self.nb[k][i];
        }
        // the walk can stop at a hull edge of a hull that is not quite convex: look everywhere
        for k in 0..self.t.len() {
            let b = self.bary(k, qx, qy);
            if b.iter().all(|&v| v >= -1e-10) {
                *hint = k;
                return Some((k, b));
            }
        }
        None
    }

    pub fn linear(&self, v: &[f64], qx: f64, qy: f64, hint: &mut usize) -> f64 {
        match self.locate(qx, qy, hint) {
            Some((k, b)) => (0..3).map(|i| b[i] * v[self.t[k][i]]).sum(),
            None => f64::NAN,
        }
    }

    /// Sibson's natural neighbour interpolation.
    pub fn natural(&self, v: &[f64], qx: f64, qy: f64, hint: &mut usize) -> f64 {
        let Some((k, b)) = self.locate(qx, qy, hint) else { return f64::NAN };
        let tri = self.t[k];
        for i in 0..3 {
            if b[i] > 1.0 - 1e-12 {
                return v[tri[i]];
            }
        }
        // on the hull the Voronoi cells are unbounded: along a hull edge it is linear
        for i in 0..3 {
            if b[i].abs() < 1e-12 && self.nb[k][i] == NONE {
                return (0..3).map(|j| b[j] * v[tri[j]]).sum();
            }
        }
        // coordinates relative to the point keep the circle tests accurate
        let p = |i: usize| (self.x[i] - qx, self.y[i] - qy);
        let in_circle = |k: usize| {
            let [a, b, c] = self.t[k];
            let ((ax, ay), (bx, by), (cx, cy)) = (p(a), p(b), p(c));
            let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
            ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx) > 0.0
        };
        let mut cavity = vec![k];
        let mut seen: HashSet<usize> = HashSet::from([k]);
        let mut i = 0;
        while i < cavity.len() {
            let c = cavity[i];
            i += 1;
            for &n in &self.nb[c] {
                if n != NONE && !seen.contains(&n) && in_circle(n) {
                    seen.insert(n);
                    cavity.push(n);
                }
            }
        }
        // the boundary of the cavity, counter-clockwise around the point
        let mut next: HashMap<usize, usize> = HashMap::new();
        let mut prev: HashMap<usize, usize> = HashMap::new();
        for &c in &cavity {
            for j in 0..3 {
                let n = self.nb[c][j];
                if n == NONE || !seen.contains(&n) {
                    let (a, b) = (self.t[c][(j + 1) % 3], self.t[c][(j + 2) % 3]);
                    next.insert(a, b);
                    prev.insert(b, a);
                }
            }
        }
        let cc = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> (f64, f64) {
            let d = 2.0 * ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0));
            let (bx, by, cx, cy) = (b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1);
            let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
            (a.0 + (cy * b2 - by * c2) / d, a.1 + (bx * c2 - cx * b2) / d)
        };
        let q = (0.0, 0.0);
        let (mut wsum, mut vsum) = (0.0, 0.0);
        for (&vtx, &vn) in &next {
            let Some(&vp) = prev.get(&vtx) else { continue };
            // the fan of cavity triangles around vtx, from the vp side to the vn side
            let mut fan: HashMap<usize, (usize, (f64, f64))> = HashMap::new();
            for &c in &cavity {
                let t = self.t[c];
                if let Some(j) = t.iter().position(|&w| w == vtx) {
                    let (a, b) = (t[(j + 1) % 3], t[(j + 2) % 3]);
                    fan.insert(b, (a, cc(p(t[0]), p(t[1]), p(t[2]))));
                }
            }
            let mut poly = vec![cc(p(vp), p(vtx), q)];
            let mut at = vp;
            for _ in 0..fan.len() {
                let Some(&(a, c)) = fan.get(&at) else { break };
                poly.push(c);
                at = a;
                if a == vn {
                    break;
                }
            }
            poly.push(cc(p(vtx), p(vn), q));
            let mut area = 0.0;
            for j in 0..poly.len() {
                let (a, b) = (poly[j], poly[(j + 1) % poly.len()]);
                area += a.0 * b.1 - a.1 * b.0;
            }
            let w = area.abs() / 2.0;
            wsum += w;
            vsum += w * v[vtx];
        }
        if wsum > 0.0 { vsum / wsum } else { (0..3).map(|j| b[j] * v[tri[j]]).sum() }
    }

    /// Gradients at the points for the cubic interpolant: SciPy's global estimate
    /// (Nielson's minimum-curvature condition, Gauss–Seidel iterations).
    pub fn gradients(&self, v: &[f64]) -> Vec<(f64, f64)> {
        let n = self.x.len();
        let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); n];
        for t in &self.t {
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if !nbrs[a].contains(&b) {
                    nbrs[a].push(b);
                }
                if !nbrs[b].contains(&a) {
                    nbrs[b].push(a);
                }
            }
        }
        let mut g = vec![(0.0, 0.0); n];
        for _ in 0..400 {
            let mut err: f64 = 0.0;
            for i in 0..n {
                if nbrs[i].is_empty() {
                    continue;
                }
                let (mut q0, mut q1, mut q3, mut s0, mut s1) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for &j in &nbrs[i] {
                    let (ex, ey) = (self.x[j] - self.x[i], self.y[j] - self.y[i]);
                    let l3 = (ex * ex + ey * ey).sqrt().powi(3);
                    let df2 = -ex * g[j].0 - ey * g[j].1;
                    q0 += 4.0 * ex * ex / l3;
                    q1 += 4.0 * ex * ey / l3;
                    q3 += 4.0 * ey * ey / l3;
                    let r = 6.0 * (v[i] - v[j]) - 2.0 * df2;
                    s0 += r * ex / l3;
                    s1 += r * ey / l3;
                }
                let det = q0 * q3 - q1 * q1;
                let r0 = (q3 * s0 - q1 * s1) / det;
                let r1 = (-q1 * s0 + q0 * s1) / det;
                let change = (g[i].0 + r0).abs().max((g[i].1 + r1).abs()) / r0.abs().max(r1.abs()).max(1.0);
                g[i] = (-r0, -r1);
                err = err.max(change);
            }
            if err < 1e-6 {
                break;
            }
        }
        g
    }

    /// The Clough–Tocher cubic.
    pub fn cubic(&self, v: &[f64], g: &[(f64, f64)], qx: f64, qy: f64, hint: &mut usize) -> f64 {
        let Some((k, b)) = self.locate(qx, qy, hint) else { return f64::NAN };
        let [i1, i2, i3] = self.t[k];
        let (f1, f2, f3) = (v[i1], v[i2], v[i3]);
        let (e12x, e12y) = (self.x[i2] - self.x[i1], self.y[i2] - self.y[i1]);
        let (e23x, e23y) = (self.x[i3] - self.x[i2], self.y[i3] - self.y[i2]);
        let (e31x, e31y) = (self.x[i1] - self.x[i3], self.y[i1] - self.y[i3]);
        let df12 = g[i1].0 * e12x + g[i1].1 * e12y;
        let df21 = -(g[i2].0 * e12x + g[i2].1 * e12y);
        let df23 = g[i2].0 * e23x + g[i2].1 * e23y;
        let df32 = -(g[i3].0 * e23x + g[i3].1 * e23y);
        let df31 = g[i3].0 * e31x + g[i3].1 * e31y;
        let df13 = -(g[i1].0 * e31x + g[i1].1 * e31y);
        let c3000 = f1;
        let c2100 = (df12 + 3.0 * c3000) / 3.0;
        let c2010 = (df13 + 3.0 * c3000) / 3.0;
        let c0300 = f2;
        let c1200 = (df21 + 3.0 * c0300) / 3.0;
        let c0210 = (df23 + 3.0 * c0300) / 3.0;
        let c0030 = f3;
        let c1020 = (df31 + 3.0 * c0030) / 3.0;
        let c0120 = (df32 + 3.0 * c0030) / 3.0;
        let c2001 = (c2100 + c2010 + c3000) / 3.0;
        let c0201 = (c1200 + c0300 + c0210) / 3.0;
        let c0021 = (c1020 + c0120 + c0030) / 3.0;
        // the cross-edge derivative: towards the centroid of the neighbour, or linear
        // along a hull edge
        let mut gg = [-0.5; 3];
        for (e, gk) in gg.iter_mut().enumerate() {
            let n = self.nb[k][e];
            if n == NONE {
                continue;
            }
            let t = self.t[n];
            let cx = (self.x[t[0]] + self.x[t[1]] + self.x[t[2]]) / 3.0;
            let cy = (self.y[t[0]] + self.y[t[1]] + self.y[t[2]]) / 3.0;
            let c = self.bary(k, cx, cy);
            *gk = match e {
                0 => (2.0 * c[2] + c[1] - 1.0) / (2.0 - 3.0 * c[2] - 3.0 * c[1]),
                1 => (2.0 * c[0] + c[2] - 1.0) / (2.0 - 3.0 * c[0] - 3.0 * c[2]),
                _ => (2.0 * c[1] + c[0] - 1.0) / (2.0 - 3.0 * c[1] - 3.0 * c[0]),
            };
        }
        let c0111 = (gg[0] * (-c0300 + 3.0 * c0210 - 3.0 * c0120 + c0030) + (-c0300 + 2.0 * c0210 - c0120 + c0021 + c0201)) / 2.0;
        let c1011 = (gg[1] * (-c0030 + 3.0 * c1020 - 3.0 * c2010 + c3000) + (-c0030 + 2.0 * c1020 - c2010 + c2001 + c0021)) / 2.0;
        let c1101 = (gg[2] * (-c3000 + 3.0 * c2100 - 3.0 * c1200 + c0300) + (-c3000 + 2.0 * c2100 - c1200 + c2001 + c0201)) / 2.0;
        let c1002 = (c1101 + c1011 + c2001) / 3.0;
        let c0102 = (c1101 + c0111 + c0201) / 3.0;
        let c0012 = (c1011 + c0111 + c0021) / 3.0;
        let c0003 = (c1002 + c0102 + c0012) / 3.0;
        let m = b[0].min(b[1]).min(b[2]);
        let (b1, b2, b3, b4) = (b[0] - m, b[1] - m, b[2] - m, 3.0 * m);
        b1.powi(3) * c3000
            + 3.0 * b1 * b1 * b2 * c2100
            + 3.0 * b1 * b1 * b3 * c2010
            + 3.0 * b1 * b1 * b4 * c2001
            + 3.0 * b1 * b2 * b2 * c1200
            + 6.0 * b1 * b2 * b4 * c1101
            + 3.0 * b1 * b3 * b3 * c1020
            + 6.0 * b1 * b3 * b4 * c1011
            + 3.0 * b1 * b4 * b4 * c1002
            + b2.powi(3) * c0300
            + 3.0 * b2 * b2 * b3 * c0210
            + 3.0 * b2 * b2 * b4 * c0201
            + 3.0 * b2 * b3 * b3 * c0120
            + 6.0 * b2 * b3 * b4 * c0111
            + 3.0 * b2 * b4 * b4 * c0102
            + b3.powi(3) * c0030
            + 3.0 * b3 * b3 * b4 * c0021
            + 3.0 * b3 * b4 * b4 * c0012
            + b4.powi(3) * c0003
    }

    /// The index of the point nearest (qx, qy).
    pub fn nearest(&self, qx: f64, qy: f64) -> Option<usize> {
        (0..self.x.len()).filter(|_| qx.is_finite() && qy.is_finite()).min_by(|&i, &j| {
            let di = (self.x[i] - qx).powi(2) + (self.y[i] - qy).powi(2);
            let dj = (self.x[j] - qx).powi(2) + (self.y[j] - qy).powi(2);
            di.total_cmp(&dj)
        })
    }

    /// Linear extrapolation outside the hull: the plane of the triangle on the nearest hull
    /// edge.
    pub fn extrapolate(&self, v: &[f64], qx: f64, qy: f64) -> f64 {
        let mut best = (f64::INFINITY, NONE);
        for (k, nb) in self.nb.iter().enumerate() {
            for i in 0..3 {
                if nb[i] != NONE {
                    continue;
                }
                let (a, b) = (self.t[k][(i + 1) % 3], self.t[k][(i + 2) % 3]);
                let (ax, ay, bx, by) = (self.x[a], self.y[a], self.x[b], self.y[b]);
                let (dx, dy) = (bx - ax, by - ay);
                let s = (((qx - ax) * dx + (qy - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let d = (ax + s * dx - qx).powi(2) + (ay + s * dy - qy).powi(2);
                if d < best.0 {
                    best = (d, k);
                }
            }
        }
        if best.1 == NONE {
            return f64::NAN;
        }
        let b = self.bary(best.1, qx, qy);
        (0..3).map(|i| b[i] * v[self.t[best.1][i]]).sum()
    }
}

/// Merge repeated points, averaging their values; NaN coordinates are dropped.
pub(crate) fn unique_points(x: &[f64], y: &[f64], v: &[f64]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut at: HashMap<(u64, u64), usize> = HashMap::new();
    let mut pts: Vec<(f64, f64, f64, f64)> = Vec::new();
    for i in 0..x.len() {
        if !(x[i].is_finite() && y[i].is_finite()) {
            continue;
        }
        let key = ((x[i] + 0.0).to_bits(), (y[i] + 0.0).to_bits());
        match at.get(&key) {
            Some(&k) => {
                pts[k].2 += v[i];
                pts[k].3 += 1.0;
            }
            None => {
                at.insert(key, pts.len());
                pts.push((x[i], y[i], v[i], 1.0));
            }
        }
    }
    (pts.iter().map(|p| p.0).collect(), pts.iter().map(|p| p.1).collect(), pts.iter().map(|p| p.2 / p.3).collect())
}

/// Interpolate at the query points by `method` ("linear", "natural", "cubic", "nearest");
/// `extrap` is "none", "linear" or "nearest" for points outside the hull.
pub(crate) fn interpolate(tri: &Tri2, v: &[f64], grads: Option<&[(f64, f64)]>, method: &str, extrap: &str, qx: &[f64], qy: &[f64]) -> Vec<f64> {
    let mut hint = 0;
    let own;
    let g = match (method, grads) {
        ("cubic", Some(g)) => g,
        ("cubic", None) => {
            own = tri.gradients(v);
            &own[..]
        }
        _ => &[][..],
    };
    qx.iter()
        .zip(qy)
        .map(|(&x, &y)| {
            let inside = |h: usize| tri.locate(x, y, &mut h.clone()).is_some();
            let r = match method {
                "nearest" => {
                    if extrap == "none" && !inside(hint) {
                        f64::NAN
                    } else {
                        tri.nearest(x, y).map_or(f64::NAN, |i| v[i])
                    }
                }
                "natural" => tri.natural(v, x, y, &mut hint),
                "cubic" => tri.cubic(v, g, x, y, &mut hint),
                _ => tri.linear(v, x, y, &mut hint),
            };
            if r.is_nan() && method != "nearest" && x.is_finite() && y.is_finite() && !inside(hint) {
                match extrap {
                    "linear" => tri.extrapolate(v, x, y),
                    "nearest" => tri.nearest(x, y).map_or(f64::NAN, |i| v[i]),
                    _ => f64::NAN,
                }
            } else {
                r
            }
        })
        .collect()
}

// ---------------------------------------------------------------- builtins

/// The most arguments each builtin takes (see `arity.rs`).
pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    match name {
        "delaunay" => Some(Some(3)),

        "scatteredInterpolant" => Some(Some(6)),
        _ => None,
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "delaunay",
        "T = delaunay(x, y) — the Delaunay triangulation of the points (x(k), y(k)): one triangle per row of T, three point indices, counter-clockwise.\n  delaunay(P) with an n×2 matrix of points. Repeated points are used once (their first index). Collinear points give no triangles.\n  delaunay(x, y, z) or delaunay(P) with an n×3 matrix gives tetrahedra, one per row of four point indices (positive volume).\n  The order of the triangles and where each row starts can differ from MATLAB; sortrows(sort(T, 2)) compares them.\n  Example: delaunay([0 1 0 1], [0 0 1 1]) gives two triangles.",
        delaunay,
    );
    it.register(
        "scatteredInterpolant",
        "F = scatteredInterpolant(x, y, v) — an interpolant of values v at scattered points (x, y); F(xq, yq) gives values.\n  scatteredInterpolant(P, v) with an n×2 matrix of points; scatteredInterpolant(..., method, extrapolation):\n  method \"linear\" (default), \"natural\" (natural neighbours) or \"nearest\"; extrapolation outside the convex hull \"linear\"\n  (default for linear and natural: the plane of the triangle on the nearest hull edge), \"nearest\" or \"none\" (NaN).\n  F(xq, yq) with arrays of the same size, F(Pq) with an m×2 matrix, F({xg, yg}) on the grid ndgrid(xg, yg).\n  F.Points, F.Values, F.Method and F.ExtrapolationMethod can be read and set (setting Values keeps the triangulation).\n  Repeated points are merged and their values averaged. Copies of F share one object.\n  3-D: scatteredInterpolant(x, y, z, v) or (P, v) with an n×3 P, method \"linear\" or \"nearest\"; F(xq, yq, zq), F(Pq), F({xg, yg, zg}).",
        scattered_interpolant,
    );
}

fn xy_args(a: &[Value], name: &str) -> Result<(Vec<f64>, Vec<f64>, usize)> {
    let first = mat(a, 0)?;
    if first.cols == 2 && a.get(1).is_none_or(|v| v.text().is_some()) {
        let n = first.rows;
        return Ok((first.data[..n].to_vec(), first.data[n..].to_vec(), 1));
    }
    if first.cols == 2 && first.rows > 1 && a.get(1).is_some_and(|v| v.to_matrix().is_ok_and(|m| m.numel() == first.rows)) && a.get(2).is_none_or(|v| v.text().is_some()) {
        let n = first.rows;
        return Ok((first.data[..n].to_vec(), first.data[n..].to_vec(), 1));
    }
    let y = mat(a, 1).map_err(|_| Error::msg(format!("{name} needs x and y, or an n×2 matrix of points")))?;
    if first.numel() != y.numel() {
        return Err(Error::msg(format!("{name}: x and y must have the same number of elements")));
    }
    Ok((first.data, y.data, 2))
}

fn delaunay(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let three = (a.len() > 2 && a[2].text().is_none()) || (a.len() == 1 && a[0].to_matrix().is_ok_and(|m| m.cols == 3 && m.rows > 1));
    if three {
        return crate::deltri::delaunay3_call(&a, "delaunay");
    }
    let (x, y, _) = xy_args(&a, "delaunay")?;
    // the first index of each distinct point
    let mut first: HashMap<(u64, u64), usize> = HashMap::new();
    let (mut ux, mut uy, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..x.len() {
        if !(x[i].is_finite() && y[i].is_finite()) {
            continue;
        }
        let key = ((x[i] + 0.0).to_bits(), (y[i] + 0.0).to_bits());
        if let std::collections::hash_map::Entry::Vacant(e) = first.entry(key) {
            e.insert(i);
            ux.push(x[i]);
            uy.push(y[i]);
            idx.push(i);
        }
    }
    let tri = Tri2::new(ux, uy);
    let m = tri.t.len();
    let mut t = Matrix::zeros(m, 3);
    for (r, tr) in tri.t.iter().enumerate() {
        for c in 0..3 {
            t.set(r, c, (idx[tr[c]] + 1) as f64);
        }
    }
    Ok(vec![num(t)])
}

// ---------------------------------------------------------------- scatteredInterpolant

#[derive(Debug)]
struct SiData {
    x: Vec<f64>,
    y: Vec<f64>,
    /// the third coordinate of 3-D points
    z: Option<Vec<f64>>,
    v: Vec<f64>,
    method: String,
    extrap: String,
    tri: Option<Rc<Tri2>>,
    grads: Option<Rc<Vec<(f64, f64)>>>,
    tri3: Option<Rc<crate::scattered3::Interp3>>,
}

#[derive(Clone, Debug)]
struct Scattered(Rc<RefCell<SiData>>);

fn method_of(v: &Value, what: &str, allowed: &[&str]) -> Result<String> {
    let s = v.text().ok_or_else(|| Error::msg(format!("scatteredInterpolant: the {what} is text")))?.to_lowercase();
    if allowed.contains(&s.as_str()) {
        Ok(s)
    } else {
        Err(Error::msg(format!("scatteredInterpolant: unknown {what} \"{s}\"")).hint(format!("use {}", allowed.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", "))))
    }
}

const METHODS: [&str; 3] = ["linear", "natural", "nearest"];
const EXTRAPS: [&str; 3] = ["linear", "nearest", "none"];

/// x, y, z, v and the number of arguments they took.
type Xyzv = (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, usize);

/// The points and values of a 3-D call: (x, y, z, v) or (P, v) with an n×3 P; None for 2-D.
fn xyz_v_args(a: &[Value]) -> Result<Option<Xyzv>> {
    let numeric = |i: usize| a.get(i).is_some_and(|v| v.text().is_none());
    if numeric(3) {
        let m: Vec<Vec<f64>> = (0..4).map(|i| mat(a, i).map(|m| m.data)).collect::<Result<_>>()?;
        let n = m[0].len();
        if m[1].len() != n || m[2].len() != n {
            return Err(Error::msg("scatteredInterpolant: x, y and z must have the same number of elements"));
        }
        if m[3].len() != n {
            return Err(Error::msg(format!("scatteredInterpolant: there are {n} points but {} values", m[3].len())));
        }
        let mut it = m.into_iter();
        let (x, y, z, v) = (it.next().unwrap_or_default(), it.next().unwrap_or_default(), it.next().unwrap_or_default(), it.next().unwrap_or_default());
        return Ok(Some((x, y, z, v, 4)));
    }
    let first = mat(a, 0)?;
    if first.cols == 3 && numeric(1) && !numeric(2) {
        let n = first.rows;
        let v = mat(a, 1)?.data;
        if v.len() != n {
            return Err(Error::msg(format!("scatteredInterpolant: there are {n} points but {} values", v.len())));
        }
        let c = |k: usize| first.data[k * n..(k + 1) * n].to_vec();
        return Ok(Some((c(0), c(1), c(2), v, 2)));
    }
    Ok(None)
}

fn scattered_interpolant(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let three = if a.is_empty() { None } else { xyz_v_args(&a)? };
    let (x, y, z, v, rest) = if let Some((x, y, z, v, used)) = three {
        (x, y, Some(z), v, used)
    } else if a.is_empty() {
        (vec![], vec![], None, vec![], 0)
    } else {
        let (x, y, used) = xy_args(&a, "scatteredInterpolant")?;
        let v = mat(&a, used).map_err(|_| Error::msg("scatteredInterpolant needs the values v"))?.data;
        if v.len() != x.len() {
            return Err(Error::msg(format!("scatteredInterpolant: there are {} points but {} values", x.len(), v.len())));
        }
        (x, y, None, v, used + 1)
    };
    let method = a.get(rest).map_or(Ok("linear".to_string()), |m| method_of(m, "method", &METHODS))?;
    if z.is_some() && method == "natural" {
        return Err(Error::msg("scatteredInterpolant: \"natural\" works in two dimensions only so far").hint("use \"linear\" or \"nearest\" for 3-D points"));
    }
    let extrap = match a.get(rest + 1) {
        Some(e) => method_of(e, "extrapolation method", &EXTRAPS)?,
        None if method == "nearest" => "nearest".into(),
        None => "linear".into(),
    };
    if a.len() > rest + 2 {
        return Err(Error::msg("scatteredInterpolant takes (x, y, v, method, extrapolation) or (x, y, z, v, method, extrapolation)"));
    }
    let (x, y, z, v) = match z {
        Some(z) => {
            let (p, v) = crate::scattered3::unique_points3(&x, &y, &z, &v);
            (p.iter().map(|q| q[0]).collect(), p.iter().map(|q| q[1]).collect(), Some(p.iter().map(|q| q[2]).collect()), v)
        }
        None => {
            let (x, y, v) = unique_points(&x, &y, &v);
            (x, y, None, v)
        }
    };
    Ok(vec![object_val(Scattered(Rc::new(RefCell::new(SiData { x, y, z, v, method, extrap, tri: None, grads: None, tri3: None }))))])
}

impl Scattered {
    fn eval3(&self, q: &[[f64; 3]]) -> Vec<f64> {
        let mut d = self.0.borrow_mut();
        if d.tri3.is_none() {
            let z = d.z.clone().unwrap_or_default();
            let p = (0..d.x.len()).map(|i| [d.x[i], d.y[i], z[i]]).collect();
            d.tri3 = Some(Rc::new(crate::scattered3::Interp3::new(p)));
        }
        let Some(t) = d.tri3.clone() else { return vec![f64::NAN; q.len()] };
        if d.v.is_empty() {
            return vec![f64::NAN; q.len()];
        }
        t.eval(&d.v, &d.method, &d.extrap, q)
    }

    fn eval(&self, qx: &[f64], qy: &[f64]) -> Vec<f64> {
        let mut d = self.0.borrow_mut();
        if d.tri.is_none() {
            d.tri = Some(Rc::new(Tri2::new(d.x.clone(), d.y.clone())));
        }
        let tri = d.tri.clone().unwrap_or_else(|| Rc::new(Tri2::new(vec![], vec![])));
        if d.v.is_empty() {
            return vec![f64::NAN; qx.len()];
        }
        if tri.t.is_empty() && d.method != "nearest" {
            // too few points (or all on a line) for triangles
            return qx
                .iter()
                .zip(qy)
                .map(|(&x, &y)| if d.extrap == "nearest" { tri.nearest(x, y).map_or(f64::NAN, |i| d.v[i]) } else { f64::NAN })
                .collect();
        }
        interpolate(&tri, &d.v, d.grads.as_deref().map(|g| &g[..]), &d.method, &d.extrap, qx, qy)
    }
}

impl Scattered {
    fn index3(&self, args: Vec<Value>) -> Result<Value> {
        match args.as_slice() {
            [Value::Cell(c)] if c.data.len() == 3 => {
                let g: Vec<Matrix> = c.data.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
                let (n1, n2, n3) = (g[0].numel(), g[1].numel(), g[2].numel());
                let q: Vec<[f64; 3]> = (0..n1 * n2 * n3).map(|e| [g[0].data[e % n1], g[1].data[(e / n1) % n2], g[2].data[e / (n1 * n2)]]).collect();
                Ok(num(Matrix::nd(&[n1, n2, n3], self.eval3(&q))))
            }
            [p] => {
                let p = p.to_matrix()?;
                if p.cols != 3 {
                    return Err(Error::msg("F(Pq) needs an m×3 matrix of points, or use F(xq, yq, zq)"));
                }
                let n = p.rows;
                let q: Vec<[f64; 3]> = (0..n).map(|i| [p.data[i], p.data[n + i], p.data[2 * n + i]]).collect();
                Ok(num(Matrix::col_vec(self.eval3(&q))))
            }
            [x, y, z] => {
                let (x, y, z) = (x.to_matrix()?, y.to_matrix()?, z.to_matrix()?);
                if x.numel() != y.numel() || x.numel() != z.numel() {
                    return Err(Error::msg("F(xq, yq, zq) needs xq, yq and zq of the same size"));
                }
                let q: Vec<[f64; 3]> = (0..x.numel()).map(|i| [x.data[i], y.data[i], z.data[i]]).collect();
                let mut out = x.clone();
                out.data = self.eval3(&q);
                Ok(num(out))
            }
            _ => Err(Error::msg("use F(xq, yq, zq), F(Pq) or F({xg, yg, zg})")),
        }
    }
}

impl Object for Scattered {
    fn class(&self) -> &'static str {
        "scatteredInterpolant"
    }
    fn display(&self, name: &str) -> String {
        let d = self.0.borrow();
        format!(
            "{name} =\n  scatteredInterpolant with properties:\n\n                 Points: [{}×{} double]\n                 Values: [{}×1 double]\n                 Method: '{}'\n    ExtrapolationMethod: '{}'\n",
            d.x.len(),
            if d.z.is_some() { 3 } else { 2 },
            d.v.len(),
            d.method,
            d.extrap
        )
    }
    fn describe(&self) -> String {
        format!("scatteredInterpolant, {} points", self.0.borrow().x.len())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let d = self.0.borrow();
        Some(match name {
            "Points" => {
                let n = d.x.len();
                match &d.z {
                    Some(z) => Value::Num(Matrix::new(n, 3, [d.x.clone(), d.y.clone(), z.clone()].concat())),
                    None => Value::Num(Matrix::new(n, 2, [d.x.clone(), d.y.clone()].concat())),
                }
            }
            "Values" => Value::Num(Matrix::col_vec(d.v.clone())),
            "Method" => Value::Char(d.method.clone()),
            "ExtrapolationMethod" => Value::Char(d.extrap.clone()),
            _ => return None,
        })
    }
    fn set_property(&self, name: &str, v: &Value) -> Option<Result<()>> {
        let r = (|| -> Result<()> {
            let mut d = self.0.borrow_mut();
            match name {
                "Points" => {
                    let p = v.to_matrix()?;
                    if p.cols != 2 && p.cols != 3 {
                        return Err(Error::msg("Points must be an n×2 or n×3 matrix"));
                    }
                    if p.cols == 3 && d.method == "natural" {
                        return Err(Error::msg("scatteredInterpolant: \"natural\" works in two dimensions only so far"));
                    }
                    let n = p.rows;
                    if n != d.v.len() && !d.v.is_empty() {
                        // MATLAB lets Points and Values change one after the other
                        d.v = vec![f64::NAN; n];
                    }
                    d.x = p.data[..n].to_vec();
                    d.y = p.data[n..2 * n].to_vec();
                    d.z = (p.cols == 3).then(|| p.data[2 * n..].to_vec());
                    d.tri = None;
                    d.grads = None;
                    d.tri3 = None;
                }
                "Values" => {
                    let m = v.to_matrix()?;
                    if m.numel() != d.x.len() {
                        return Err(Error::msg(format!("Values must have one value per point ({})", d.x.len())));
                    }
                    d.v = m.data;
                    d.grads = None;
                }
                "Method" => {
                    let m = method_of(v, "method", &METHODS)?;
                    if d.z.is_some() && m == "natural" {
                        return Err(Error::msg("scatteredInterpolant: \"natural\" works in two dimensions only so far"));
                    }
                    d.method = m;
                }
                "ExtrapolationMethod" => d.extrap = method_of(v, "extrapolation method", &EXTRAPS)?,
                _ => return Err(Error::msg(format!("A scatteredInterpolant has no property `{name}`"))),
            }
            Ok(())
        })();
        Some(r)
    }
    fn index(&self, _: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
        if self.0.borrow().z.is_some() {
            return Some(self.index3(args));
        }
        Some((|| -> Result<Value> {
            match args.as_slice() {
                [Value::Cell(c)] if c.data.len() == 2 => {
                    let (g1, g2) = (c.data[0].to_matrix()?, c.data[1].to_matrix()?);
                    let (n1, n2) = (g1.numel(), g2.numel());
                    let qx: Vec<f64> = (0..n1 * n2).map(|e| g1.data[e % n1]).collect();
                    let qy: Vec<f64> = (0..n1 * n2).map(|e| g2.data[e / n1]).collect();
                    Ok(num(Matrix::new(n1, n2, self.eval(&qx, &qy))))
                }
                [p] => {
                    let p = p.to_matrix()?;
                    if p.cols != 2 {
                        return Err(Error::msg("F(Pq) needs an m×2 matrix of points, or use F(xq, yq)"));
                    }
                    let n = p.rows;
                    Ok(num(Matrix::col_vec(self.eval(&p.data[..n], &p.data[n..]))))
                }
                [x, y] => {
                    let (x, y) = (x.to_matrix()?, y.to_matrix()?);
                    if x.numel() != y.numel() {
                        return Err(Error::msg("F(xq, yq) needs xq and yq of the same size"));
                    }
                    let mut out = x.clone();
                    out.data = self.eval(&x.data, &y.data);
                    Ok(num(out))
                }
                _ => Err(Error::msg("use F(xq, yq), F(Pq) or F({xg, yg})")),
            }
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Vec<f64>, Vec<f64>) {
        let x = vec![0.0, 1.0, 0.0, 1.0, 0.3, 0.7, 0.45, 0.2, 0.85];
        let y = vec![0.0, 0.0, 1.0, 1.0, 0.4, 0.2, 0.75, 0.9, 0.6];
        (x, y)
    }

    #[test]
    fn natural_and_cubic_reproduce_planes() {
        let (x, y) = sample();
        let v: Vec<f64> = x.iter().zip(&y).map(|(a, b)| 2.0 + 3.0 * a - b).collect();
        let tri = Tri2::new(x, y);
        let g = tri.gradients(&v);
        for &(qx, qy) in &[(0.5, 0.5), (0.1, 0.8), (0.9, 0.1), (0.33, 0.41)] {
            let want = 2.0 + 3.0 * qx - qy;
            let mut h = 0;
            assert!((tri.natural(&v, qx, qy, &mut h) - want).abs() < 1e-12);
            assert!((tri.cubic(&v, &g, qx, qy, &mut h) - want).abs() < 1e-6);
            assert!((tri.linear(&v, qx, qy, &mut h) - want).abs() < 1e-12);
        }
    }

    #[test]
    fn natural_weights_of_a_centre_point() {
        // the centre of a square of four points takes a quarter from each
        let tri = Tri2::new(vec![0.0, 1.0, 0.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]);
        let mut h = 0;
        assert!((tri.natural(&[1.0, 2.0, 3.0, 4.0], 0.5, 0.5, &mut h) - 2.5).abs() < 1e-12);
    }
}
