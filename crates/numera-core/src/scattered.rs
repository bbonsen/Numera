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

const NONE: usize = usize::MAX;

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
        "delaunay" => Some(Some(2)),
        "delaunayTriangulation" => Some(Some(2)),
        "pointLocation" | "nearestNeighbor" => Some(Some(3)),
        "convexHull" | "edges" | "circumcenter" => Some(Some(1)),
        "neighbors" | "vertexAttachments" => Some(Some(2)),
        "scatteredInterpolant" => Some(Some(5)),
        _ => None,
    }
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "delaunay",
        "T = delaunay(x, y) — the Delaunay triangulation of the points (x(k), y(k)): one triangle per row of T, three point indices, counter-clockwise.\n  delaunay(P) with an n×2 matrix of points. Repeated points are used once (their first index). Collinear points give no triangles.\n  The order of the triangles and where each row starts can differ from MATLAB; sortrows(sort(T, 2)) compares them.\n  Example: delaunay([0 1 0 1], [0 0 1 1]) gives two triangles.",
        delaunay,
    );
    it.register(
        "scatteredInterpolant",
        "F = scatteredInterpolant(x, y, v) — an interpolant of values v at scattered points (x, y); F(xq, yq) gives values.\n  scatteredInterpolant(P, v) with an n×2 matrix of points; scatteredInterpolant(..., method, extrapolation):\n  method \"linear\" (default), \"natural\" (natural neighbours) or \"nearest\"; extrapolation outside the convex hull \"linear\"\n  (default for linear and natural: the plane of the triangle on the nearest hull edge), \"nearest\" or \"none\" (NaN).\n  F(xq, yq) with arrays of the same size, F(Pq) with an m×2 matrix, F({xg, yg}) on the grid ndgrid(xg, yg).\n  F.Points, F.Values, F.Method and F.ExtrapolationMethod can be read and set (setting Values keeps the triangulation).\n  Repeated points are merged and their values averaged. Two dimensions only. Copies of F share one object.",
        scattered_interpolant,
    );
    it.register(
        "delaunayTriangulation",
        "DT = delaunayTriangulation(x, y) or delaunayTriangulation(P) — a Delaunay triangulation object of 2-D points (repeated points used once).\n  DT.Points (the distinct points), DT.ConnectivityList (one triangle per row, counter-clockwise), DT.Constraints (empty).\n  Functions: pointLocation(DT, x, y) (the triangle holding each point, NaN outside; [ti, bc] also gives barycentric coordinates),\n  nearestNeighbor(DT, x, y) (the nearest vertex; [vi, d] also gives the distance), convexHull(DT) (the hull as a closed loop of vertex\n  indices, counter-clockwise), edges(DT), neighbors(DT) / neighbors(DT, ti) (the triangle across the edge opposite each vertex, NaN on the hull),\n  vertexAttachments(DT, vi) (the triangles at each vertex, a cell array), [C, r] = circumcenter(DT). Two dimensions only;\n  no constrained edges. The order of the triangles can differ from MATLAB.",
        delaunay_triangulation,
    );
    it.register("pointLocation", "[ti, bc] = pointLocation(DT, x, y) or pointLocation(DT, Q) — see delaunayTriangulation", |_, a, nargout| {
        let dt = dt_arg(&a, "pointLocation")?;
        let (qx, qy) = query_points(&a[1..], "pointLocation")?;
        let mut hint = 0;
        let (mut ti, mut bc) = (Vec::new(), Vec::new());
        for (x, y) in qx.iter().zip(&qy) {
            match dt.tri.locate(*x, *y, &mut hint) {
                Some((k, b)) => {
                    ti.push((k + 1) as f64);
                    bc.push(b);
                }
                None => {
                    ti.push(f64::NAN);
                    bc.push([f64::NAN; 3]);
                }
            }
        }
        let m = ti.len();
        let mut out = vec![num(Matrix::col_vec(ti))];
        if nargout > 1 {
            out.push(num(Matrix::new(m, 3, (0..3).flat_map(|c| bc.iter().map(move |b| b[c])).collect())));
        }
        Ok(out)
    });
    it.register("nearestNeighbor", "[vi, d] = nearestNeighbor(DT, x, y) or nearestNeighbor(DT, Q) — see delaunayTriangulation", |_, a, nargout| {
        let dt = dt_arg(&a, "nearestNeighbor")?;
        let (qx, qy) = query_points(&a[1..], "nearestNeighbor")?;
        let t = &dt.tri;
        let (mut vi, mut d) = (Vec::new(), Vec::new());
        for (x, y) in qx.iter().zip(&qy) {
            match t.nearest(*x, *y) {
                Some(i) => {
                    vi.push((i + 1) as f64);
                    d.push(((t.x[i] - x).powi(2) + (t.y[i] - y).powi(2)).sqrt());
                }
                None => {
                    vi.push(f64::NAN);
                    d.push(f64::NAN);
                }
            }
        }
        let mut out = vec![num(Matrix::col_vec(vi))];
        if nargout > 1 {
            out.push(num(Matrix::col_vec(d)));
        }
        Ok(out)
    });
    it.register("convexHull", "C = convexHull(DT) — the convex hull as a closed loop of vertex indices (counter-clockwise; the first repeated at the end)", |_, a, _| {
        let dt = dt_arg(&a, "convexHull")?;
        let t = &dt.tri;
        let mut next: HashMap<usize, usize> = HashMap::new();
        for (k, nb) in t.nb.iter().enumerate() {
            for i in 0..3 {
                if nb[i] == NONE {
                    next.insert(t.t[k][(i + 1) % 3], t.t[k][(i + 2) % 3]);
                }
            }
        }
        let Some(&start) = next.keys().min() else { return Ok(vec![num(Matrix::zeros(0, 1))]) };
        let mut loop_ = vec![start];
        let mut at = start;
        for _ in 0..next.len() {
            at = next[&at];
            loop_.push(at);
            if at == start {
                break;
            }
        }
        Ok(vec![num(Matrix::col_vec(loop_.iter().map(|&v| (v + 1) as f64).collect()))])
    });
    it.register("edges", "E = edges(DT) — the edges of a triangulation, one per row [i j] with i < j, sorted", |_, a, _| {
        let dt = dt_arg(&a, "edges")?;
        let mut e: Vec<(usize, usize)> = dt.tri.t.iter().flat_map(|t| (0..3).map(move |i| (t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3])))).collect();
        e.sort_unstable();
        e.dedup();
        let m = e.len();
        Ok(vec![num(Matrix::new(m, 2, e.iter().map(|p| (p.0 + 1) as f64).chain(e.iter().map(|p| (p.1 + 1) as f64)).collect()))])
    });
    it.register("neighbors", "N = neighbors(DT) or neighbors(DT, ti) — the triangles across the edges opposite each vertex (NaN on the hull)", |_, a, _| {
        let dt = dt_arg(&a, "neighbors")?;
        let t = &dt.tri;
        let rows: Vec<usize> = match a.get(1) {
            None => (0..t.t.len()).collect(),
            Some(v) => v.to_matrix()?.data.iter().map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= t.t.len() { Ok(k as usize - 1) } else { Err(Error::msg(format!("neighbors: {k} is not a triangle index"))) }).collect::<Result<_>>()?,
        };
        let m = rows.len();
        let data = (0..3).flat_map(|c| rows.iter().map(move |&r| if t.nb[r][c] == NONE { f64::NAN } else { (t.nb[r][c] + 1) as f64 })).collect();
        Ok(vec![num(Matrix::new(m, 3, data))])
    });
    it.register("vertexAttachments", "A = vertexAttachments(DT) or vertexAttachments(DT, vi) — the triangles attached to each vertex, as a cell array of row vectors", |_, a, _| {
        let dt = dt_arg(&a, "vertexAttachments")?;
        let t = &dt.tri;
        let n = t.x.len();
        let verts: Vec<usize> = match a.get(1) {
            None => (0..n).collect(),
            Some(v) => v.to_matrix()?.data.iter().map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= n { Ok(k as usize - 1) } else { Err(Error::msg(format!("vertexAttachments: {k} is not a vertex index"))) }).collect::<Result<_>>()?,
        };
        let mut at: Vec<Vec<f64>> = vec![Vec::new(); n];
        for (k, tr) in t.t.iter().enumerate() {
            for &v in tr {
                at[v].push((k + 1) as f64);
            }
        }
        let cells: Vec<Value> = verts.iter().map(|&v| num(Matrix::row_vec(at[v].clone()))).collect();
        let m = cells.len();
        Ok(vec![crate::containers::cell_val(crate::containers::CellArray::new(m, 1, cells))])
    });
    it.register("circumcenter", "[C, r] = circumcenter(DT) — the centre of each triangle's circumscribed circle (one row per triangle) and its radius", |_, a, nargout| {
        let dt = dt_arg(&a, "circumcenter")?;
        let t = &dt.tri;
        let (mut cx, mut cy, mut r) = (Vec::new(), Vec::new(), Vec::new());
        for tr in &t.t {
            let (ax, ay) = (t.x[tr[0]], t.y[tr[0]]);
            let (bx, by, qx, qy) = (t.x[tr[1]] - ax, t.y[tr[1]] - ay, t.x[tr[2]] - ax, t.y[tr[2]] - ay);
            let d = 2.0 * (bx * qy - by * qx);
            let (b2, q2) = (bx * bx + by * by, qx * qx + qy * qy);
            let (ux, uy) = ((qy * b2 - by * q2) / d, (bx * q2 - qx * b2) / d);
            cx.push(ax + ux);
            cy.push(ay + uy);
            r.push((ux * ux + uy * uy).sqrt());
        }
        let m = r.len();
        let mut out = vec![num(Matrix::new(m, 2, [cx, cy].concat()))];
        if nargout > 1 {
            out.push(num(Matrix::col_vec(r)));
        }
        Ok(out)
    });
}

// ---------------------------------------------------------------- delaunayTriangulation

#[derive(Clone, Debug)]
struct DelTri {
    tri: Rc<Tri2>,
}

fn delaunay_triangulation(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.is_empty() {
        return Ok(vec![object_val(DelTri { tri: Rc::new(Tri2::new(vec![], vec![])) })]);
    }
    if a.len() > 2 {
        return Err(Error::msg("delaunayTriangulation: only two dimensions are supported (x, y or P); constrained edges are not supported"));
    }
    let (x, y, _) = xy_args(&a, "delaunayTriangulation")?;
    let (ux, uy, _) = unique_points(&x, &y, &vec![0.0; x.len()]);
    Ok(vec![object_val(DelTri { tri: Rc::new(Tri2::new(ux, uy)) })])
}

fn dt_arg(a: &[Value], name: &str) -> Result<DelTri> {
    a.first().and_then(crate::handles::object_ref::<DelTri>).ok_or_else(|| Error::msg(format!("{name} needs a delaunayTriangulation first")).hint("DT = delaunayTriangulation(x, y)"))
}

/// Query points as (x, y) or an m×2 matrix.
fn query_points(a: &[Value], name: &str) -> Result<(Vec<f64>, Vec<f64>)> {
    match a {
        [p] => {
            let p = p.to_matrix()?;
            if p.cols != 2 {
                return Err(Error::msg(format!("{name}(DT, Q) needs an m×2 matrix of points, or use {name}(DT, x, y)")));
            }
            let n = p.rows;
            Ok((p.data[..n].to_vec(), p.data[n..].to_vec()))
        }
        [x, y] => {
            let (x, y) = (x.to_matrix()?, y.to_matrix()?);
            if x.numel() != y.numel() {
                return Err(Error::msg(format!("{name}: x and y must have the same number of elements")));
            }
            Ok((x.data, y.data))
        }
        _ => Err(Error::msg(format!("{name} needs query points: {name}(DT, x, y) or {name}(DT, Q)"))),
    }
}

impl Object for DelTri {
    fn class(&self) -> &'static str {
        "delaunayTriangulation"
    }
    fn display(&self, name: &str) -> String {
        format!(
            "{name} =\n  delaunayTriangulation with properties:\n\n              Points: [{}×2 double]\n    ConnectivityList: [{}×3 double]\n         Constraints: []\n",
            self.tri.x.len(),
            self.tri.t.len()
        )
    }
    fn describe(&self) -> String {
        format!("delaunayTriangulation, {} points, {} triangles", self.tri.x.len(), self.tri.t.len())
    }
    fn property(&self, name: &str) -> Option<Value> {
        let t = &self.tri;
        Some(match name {
            "Points" => num(Matrix::new(t.x.len(), 2, [t.x.clone(), t.y.clone()].concat())),
            "ConnectivityList" => {
                let m = t.t.len();
                num(Matrix::new(m, 3, (0..3).flat_map(|c| t.t.iter().map(move |r| (r[c] + 1) as f64)).collect()))
            }
            "Constraints" => num(Matrix::zeros(0, 2)),
            _ => return None,
        })
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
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
    if a.len() > 2 && a[2].text().is_none() {
        return Err(Error::msg("delaunay: only two dimensions are supported (x, y)"));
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
    v: Vec<f64>,
    method: String,
    extrap: String,
    tri: Option<Rc<Tri2>>,
    grads: Option<Rc<Vec<(f64, f64)>>>,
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

fn scattered_interpolant(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (x, y, v, rest) = if a.is_empty() {
        (vec![], vec![], vec![], 0)
    } else {
        let (x, y, used) = xy_args(&a, "scatteredInterpolant")?;
        if a.get(used + 1).is_some_and(|v| v.text().is_none()) {
            return Err(Error::msg("scatteredInterpolant: only two dimensions are supported (x, y, v)"));
        }
        let v = mat(&a, used).map_err(|_| Error::msg("scatteredInterpolant needs the values v"))?.data;
        if v.len() != x.len() {
            return Err(Error::msg(format!("scatteredInterpolant: there are {} points but {} values", x.len(), v.len())));
        }
        (x, y, v, used + 1)
    };
    let method = a.get(rest).map_or(Ok("linear".to_string()), |m| method_of(m, "method", &METHODS))?;
    let extrap = match a.get(rest + 1) {
        Some(e) => method_of(e, "extrapolation method", &EXTRAPS)?,
        None if method == "nearest" => "nearest".into(),
        None => "linear".into(),
    };
    if a.len() > rest + 2 {
        return Err(Error::msg("scatteredInterpolant takes (x, y, v, method, extrapolation)"));
    }
    let (x, y, v) = unique_points(&x, &y, &v);
    Ok(vec![object_val(Scattered(Rc::new(RefCell::new(SiData { x, y, v, method, extrap, tri: None, grads: None }))))])
}

impl Scattered {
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

impl Object for Scattered {
    fn class(&self) -> &'static str {
        "scatteredInterpolant"
    }
    fn display(&self, name: &str) -> String {
        let d = self.0.borrow();
        format!(
            "{name} =\n  scatteredInterpolant with properties:\n\n                 Points: [{}×2 double]\n                 Values: [{}×1 double]\n                 Method: '{}'\n    ExtrapolationMethod: '{}'\n",
            d.x.len(),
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
                Value::Num(Matrix::new(n, 2, [d.x.clone(), d.y.clone()].concat()))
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
                    if p.cols != 2 {
                        return Err(Error::msg("Points must be an n×2 matrix"));
                    }
                    let n = p.rows;
                    if n != d.v.len() && !d.v.is_empty() {
                        // MATLAB lets Points and Values change one after the other
                        d.v = vec![f64::NAN; n];
                    }
                    d.x = p.data[..n].to_vec();
                    d.y = p.data[n..].to_vec();
                    d.tri = None;
                    d.grads = None;
                }
                "Values" => {
                    let m = v.to_matrix()?;
                    if m.numel() != d.x.len() {
                        return Err(Error::msg(format!("Values must have one value per point ({})", d.x.len())));
                    }
                    d.v = m.data;
                    d.grads = None;
                }
                "Method" => d.method = method_of(v, "method", &METHODS)?,
                "ExtrapolationMethod" => d.extrap = method_of(v, "extrapolation method", &EXTRAPS)?,
                _ => return Err(Error::msg(format!("A scatteredInterpolant has no property `{name}`"))),
            }
            Ok(())
        })();
        Some(r)
    }
    fn index(&self, _: &mut Interpreter, args: Vec<Value>) -> Option<Result<Value>> {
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
