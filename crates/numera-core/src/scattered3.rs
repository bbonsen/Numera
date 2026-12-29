//! Scattered 3-D data: the tetrahedralization behind 3-D `scatteredInterpolant` and
//! `griddata(x, y, z, v, xq, yq, zq)`, built on [`crate::delaunay3`].
//!
//! - **linear**: the affine function through the corners of the tetrahedron that holds the
//!   point (barycentric weights);
//! - **natural**: Sibson's natural neighbour interpolation. Inserting the point q into the
//!   Delaunay tetrahedralization removes the tetrahedra whose circumspheres hold it (the
//!   cavity); the new Voronoi cell of q takes a convex piece of the cell of each vertex i of
//!   the cavity. That piece has as corners the circumcentres of the cavity tetrahedra at i
//!   and of the new tetrahedra on the edge q–i (Ledoux and Gold), so its volume is the
//!   volume of their convex hull. The weights are these volumes over their sum. Near a face
//!   of the convex hull the cells grow without bound and the volumes lose accuracy (on the
//!   face itself they are infinite, and their limit is not the 2-D natural neighbour
//!   weights of the face). Closer than 1e-5 of the size of the data, the weights are taken
//!   that far inside, along the face's normal, and the change of the linear interpolant is
//!   added back: the values are continuous up to the face and affine data stay exact;
//! - **nearest**: the value of the nearest point, found by a greedy walk on the Delaunay
//!   graph (on a Delaunay triangulation, a vertex no neighbour of which is closer is the
//!   nearest one).
//!
//! Outside the convex hull these give NaN, or, for extrapolation, the affine function of the
//! tetrahedron on the nearest hull face ("linear") or the nearest value ("nearest").

use crate::delaunay3::{circumcenter, insphere_sign, orient, orient_sign, tetrahedralize, Tet3, NONE};
use std::collections::HashMap;

/// The outcome of natural neighbour interpolation at a point.
enum Natural {
    Value(f64),
    /// q lies in the plane of this hull face
    OnHull([usize; 3]),
    /// a degenerate cavity
    Failed,
}

/// The 2-D triangulation of the points in the plane of a hull face, in orthonormal
/// coordinates (origin, u, w) of that plane.
struct Plane {
    tri: Option<crate::scattered::Tri2>,
    idx: Vec<usize>,
    origin: [f64; 3],
    u: [f64; 3],
    w: [f64; 3],
}

#[derive(Debug)]
pub(crate) struct Interp3 {
    p: Vec<[f64; 3]>,
    m: Option<Tet3>,
    /// the Delaunay neighbours of each point
    adj: Vec<Vec<usize>>,
    /// (tetrahedron, corner opposite a hull face)
    hull: Vec<(usize, usize)>,
    /// 1e-5 of the diagonal of the points' box: natural neighbours are taken this far inside
    /// a hull face at the most
    delta: f64,
}

fn d2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The squared distance from p to the triangle abc (Ericson, Real-Time Collision Detection 5.1.5).
fn tri_dist2(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2_) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2_ <= 0.0 {
        return d2(p, a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return d2(p, b);
    }
    let vc = d1 * d4 - d3 * d2_;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return d2(p, [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]]);
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return d2(p, c);
    }
    let vb = d5 * d2_ - d1 * d6;
    if vb <= 0.0 && d2_ >= 0.0 && d6 <= 0.0 {
        let w = d2_ / (d2_ - d6);
        return d2(p, [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return d2(p, [b[0] + w * (c[0] - b[0]), b[1] + w * (c[1] - b[1]), b[2] + w * (c[2] - b[2])]);
    }
    let den = 1.0 / (va + vb + vc);
    let (v, w) = (vb * den, vc * den);
    d2(p, [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w])
}

impl Interp3 {
    /// Distinct points (see [`unique_points3`]); fewer than four, or all in one plane, give
    /// no tetrahedra, and then only "nearest" gives values.
    pub(crate) fn new(p: Vec<[f64; 3]>) -> Interp3 {
        let m = tetrahedralize(&p).ok();
        let mut adj = vec![Vec::new(); p.len()];
        let mut hull = Vec::new();
        if let Some(m) = &m {
            for (k, t) in m.t.iter().enumerate() {
                for i in 0..4 {
                    for j in 0..4 {
                        if i != j && !adj[t[i]].contains(&t[j]) {
                            adj[t[i]].push(t[j]);
                        }
                    }
                    if m.nb[k][i] == NONE {
                        hull.push((k, i));
                    }
                }
            }
        }
        let (lo, hi) = p.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), q| ([lo[0].min(q[0]), lo[1].min(q[1]), lo[2].min(q[2])], [hi[0].max(q[0]), hi[1].max(q[1]), hi[2].max(q[2])]));
        let delta = if p.is_empty() { 0.0 } else { 1e-5 * d2(lo, hi).sqrt() };
        Interp3 { p, m, adj, hull, delta }
    }

    pub(crate) fn has_tets(&self) -> bool {
        self.m.as_ref().is_some_and(|m| !m.t.is_empty())
    }

    /// The nearest point to q, walking from `hint`.
    fn nearest(&self, q: [f64; 3], hint: &mut usize) -> Option<usize> {
        if self.p.is_empty() || !q.iter().all(|x| x.is_finite()) {
            return None;
        }
        if !self.has_tets() {
            return (0..self.p.len()).min_by(|&a, &b| d2(self.p[a], q).total_cmp(&d2(self.p[b], q)));
        }
        let mut v = (*hint).min(self.p.len() - 1);
        let mut best = d2(self.p[v], q);
        loop {
            let next = self.adj[v].iter().copied().map(|u| (u, d2(self.p[u], q))).filter(|&(_, d)| d < best).min_by(|a, b| a.1.total_cmp(&b.1));
            match next {
                Some((u, d)) => {
                    v = u;
                    best = d;
                }
                None => break,
            }
        }
        *hint = v;
        Some(v)
    }

    /// The affine function of tetrahedron k at q.
    fn affine(&self, m: &Tet3, k: usize, v: &[f64], q: [f64; 3]) -> f64 {
        let b = m.bary(k, q);
        (0..4).map(|i| b[i] * v[m.t[k][i]]).sum()
    }

    /// Sibson's natural neighbour interpolation at q inside tetrahedron k0; None on the
    /// boundary of the hull or in a degenerate cavity (the caller then uses "linear").
    fn natural(&self, m: &Tet3, k0: usize, v: &[f64], q: [f64; 3]) -> Natural {
        match self.sibson(m, k0, v, q) {
            Ok(Some(y)) => Natural::Value(y),
            Ok(None) => Natural::Failed,
            Err(face) => Natural::OnHull(face),
        }
    }

    /// Sibson's value; Err(face) when q lies in the plane of a hull face.
    fn sibson(&self, m: &Tet3, k0: usize, v: &[f64], q: [f64; 3]) -> std::result::Result<Option<f64>, [usize; 3]> {
        if let Some(&i) = m.t[k0].iter().find(|&&i| m.p[i] == q) {
            return Ok(Some(v[i]));
        }
        let conflicts = |k: usize| {
            let t = m.t[k];
            insphere_sign(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]], q) > 0.0
        };
        // the cavity, grown from the tetrahedron that holds q
        let mut cav = vec![k0];
        let mut stack = vec![k0];
        // the faces of the cavity's boundary: those whose other tetrahedron does not conflict
        let mut faces: Vec<[usize; 3]> = Vec::new();
        while let Some(k) = stack.pop() {
            let t = m.t[k];
            for f in 0..4 {
                let n = m.nb[k][f];
                let face = [t[(f + 1) % 4], t[(f + 2) % 4], t[(f + 3) % 4]];
                if n == NONE {
                    // on the plane of a hull face the cell of q is unbounded
                    let o = orient_sign(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]]);
                    let mut c = t;
                    c[f] = usize::MAX;
                    let pts: Vec<[f64; 3]> = c.iter().map(|&i| if i == usize::MAX { q } else { m.p[i] }).collect();
                    if orient_sign(pts[0], pts[1], pts[2], pts[3]) * o <= 0.0 || self.inward(m, face, t[f], q).1 < self.delta {
                        return Err(face);
                    }
                    faces.push(face);
                } else if cav.contains(&n) {
                    // a face inside the cavity
                    continue;
                } else if conflicts(n) {
                    cav.push(n);
                    stack.push(n);
                } else {
                    faces.push(face);
                }
            }
        }
        let old: Option<Vec<[f64; 3]>> = cav.iter().map(|&k| {
            let t = m.t[k];
            circumcenter(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]])
        }).collect();
        let new: Option<Vec<[f64; 3]>> = faces.iter().map(|f| circumcenter(q, m.p[f[0]], m.p[f[1]], m.p[f[2]])).collect();
        let (Some(old), Some(new)) = (old, new) else { return Ok(None) };
        let mut nbrs: Vec<usize> = cav.iter().flat_map(|&k| m.t[k]).collect();
        nbrs.sort_unstable();
        nbrs.dedup();
        let (mut num, mut den) = (0.0, 0.0);
        for &i in &nbrs {
            let mut pts: Vec<[f64; 3]> = cav.iter().zip(&old).filter(|(k, _)| m.t[**k].contains(&i)).map(|(_, c)| *c).collect();
            pts.extend(faces.iter().zip(&new).filter(|(f, _)| f.contains(&i)).map(|(_, c)| *c));
            let vol = match tetrahedralize(&pts) {
                Ok(h) => h.t.iter().map(|t| orient(pts[t[0]], pts[t[1]], pts[t[2]], pts[t[3]]).abs()).sum::<f64>() / 6.0,
                Err(_) => 0.0,
            };
            num += vol * v[i];
            den += vol;
        }
        Ok((den > 0.0 && num.is_finite()).then_some(num / den))
    }

    /// The unit normal of a hull face pointing inside (towards the opposite corner), and the
    /// distance of q inside the face's plane along it.
    fn inward(&self, m: &Tet3, face: [usize; 3], opposite: usize, q: [f64; 3]) -> ([f64; 3], f64) {
        let a = m.p[face[0]];
        let (u, w) = (sub(m.p[face[1]], a), sub(m.p[face[2]], a));
        let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        let l = dot(n, n).sqrt() * dot(n, sub(m.p[opposite], a)).signum();
        let n = [n[0] / l, n[1] / l, n[2] / l];
        (n, dot(sub(q, a), n))
    }

    /// Natural neighbours at q inside the hull. Within `delta` of a hull face, where the
    /// cells become unbounded and the volumes inaccurate, they are taken at q moved to
    /// `delta` inside along the face's inward normal, plus the change of the linear
    /// interpolant from there to q (so values stay continuous and affine data exact); the 2-D
    /// natural neighbours of the face's plane, then linear interpolation, are the fallbacks.
    #[allow(clippy::too_many_arguments)]
    fn natural_at(&self, m: &Tet3, k: usize, b: [f64; 4], v: &[f64], q: [f64; 3], th: &mut usize, ph: &mut usize, planes: &mut HashMap<[usize; 3], Plane>) -> f64 {
        let lin = (0..4).map(|i| b[i] * v[m.t[k][i]]).sum::<f64>();
        // the linear interpolant where natural neighbours are taken
        let (mut x, mut kk, mut lin_x) = (q, k, lin);
        let mut first: Option<[usize; 3]> = None;
        for _ in 0..4 {
            match self.natural(m, kk, v, x) {
                // plus the linear change from there to q, which keeps affine data exact
                Natural::Value(y) => return y + (lin - lin_x),
                Natural::Failed => return lin,
                Natural::OnHull(f) => {
                    first.get_or_insert(f);
                    // the tetrahedron on that face gives the inward side
                    let Some(opp) = self.hull.iter().find_map(|&(t, i)| {
                        let tt = m.t[t];
                        let mut g: Vec<usize> = (0..4).filter(|&j| j != i).map(|j| tt[j]).collect();
                        g.sort_unstable();
                        let mut ff = f.to_vec();
                        ff.sort_unstable();
                        (g == ff).then_some(tt[i])
                    }) else { break };
                    let (n, h) = self.inward(m, f, opp, x);
                    let s = self.delta * 1.0001 - h;
                    let y = [x[0] + s * n[0], x[1] + s * n[1], x[2] + s * n[2]];
                    match m.locate(y, th) {
                        Some((k2, b2)) => {
                            x = y;
                            kk = k2;
                            lin_x = (0..4).map(|i| b2[i] * v[m.t[k2][i]]).sum::<f64>();
                        }
                        None => break,
                    }
                }
            }
        }
        // a hull thinner than delta: the 2-D natural neighbours of the face's plane
        let Some(f) = first else { return lin };
        let mut key = f;
        key.sort_unstable();
        let pl = planes.entry(key).or_insert_with(|| self.plane(f));
        match &pl.tri {
            Some(t) => {
                let d = sub(q, pl.origin);
                let pv: Vec<f64> = pl.idx.iter().map(|&i| v[i]).collect();
                let y = t.natural(&pv, dot(d, pl.u), dot(d, pl.w), ph);
                if y.is_nan() { lin } else { y }
            }
            None => lin,
        }
    }

    /// The points in the plane of hull face f, triangulated in coordinates of the plane.
    fn plane(&self, f: [usize; 3]) -> Plane {
        let (a, b, c) = (self.p[f[0]], self.p[f[1]], self.p[f[2]]);
        let idx: Vec<usize> = (0..self.p.len()).filter(|&i| orient_sign(a, b, c, self.p[i]) == 0.0).collect();
        let unit = |x: [f64; 3]| {
            let l = dot(x, x).sqrt();
            [x[0] / l, x[1] / l, x[2] / l]
        };
        let cross = |x: [f64; 3], y: [f64; 3]| [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        let u = unit(sub(b, a));
        let w = unit(cross(cross(sub(b, a), sub(c, a)), u));
        let (xs, ys): (Vec<f64>, Vec<f64>) = idx.iter().map(|&i| (dot(sub(self.p[i], a), u), dot(sub(self.p[i], a), w))).unzip();
        let tri = (idx.len() >= 3).then(|| crate::scattered::Tri2::new(xs, ys)).filter(|t| !t.t.is_empty());
        Plane { tri, idx, origin: a, u, w }
    }

    /// Values at the query points: `method` "linear", "natural" or "nearest"; `extrap` "none",
    /// "linear" or "nearest" outside the convex hull.
    pub(crate) fn eval(&self, v: &[f64], method: &str, extrap: &str, q: &[[f64; 3]]) -> Vec<f64> {
        let (mut th, mut vh, mut ph) = (0usize, 0usize, 0usize);
        // the planes of hull faces met so far
        let mut planes: HashMap<[usize; 3], Plane> = HashMap::new();
        q.iter()
            .map(|&x| {
                if !x.iter().all(|c| c.is_finite()) {
                    return f64::NAN;
                }
                let inside = self.m.as_ref().filter(|m| !m.t.is_empty()).and_then(|m| m.locate(x, &mut th).map(|(k, b)| (m, k, b)));
                match (inside, method) {
                    (Some(_), "nearest") => self.nearest(x, &mut vh).map_or(f64::NAN, |i| v[i]),
                    (Some((m, k, b)), "natural") => {
                        let mut t2 = th;
                        self.natural_at(m, k, b, v, x, &mut t2, &mut ph, &mut planes)
                    }
                    (Some((m, k, b)), _) => (0..4).map(|i| b[i] * v[m.t[k][i]]).sum(),
                    (None, _) => match extrap {
                        "nearest" => self.nearest(x, &mut vh).map_or(f64::NAN, |i| v[i]),
                        "linear" if method != "nearest" => match &self.m {
                            Some(m) if !self.hull.is_empty() => {
                                let (k, _) = self
                                    .hull
                                    .iter()
                                    .copied()
                                    .map(|(k, i)| {
                                        let f: Vec<[f64; 3]> = (0..4).filter(|&j| j != i).map(|j| m.p[m.t[k][j]]).collect();
                                        ((k, i), tri_dist2(x, f[0], f[1], f[2]))
                                    })
                                    .min_by(|a, b| a.1.total_cmp(&b.1))
                                    .map(|e| e.0)
                                    .unwrap_or((0, 0));
                                self.affine(m, k, v, x)
                            }
                            _ => f64::NAN,
                        },
                        _ => f64::NAN,
                    },
                }
            })
            .collect()
    }
}

/// Merge repeated points, averaging their values; points with a NaN or Inf coordinate are dropped.
pub(crate) fn unique_points3(x: &[f64], y: &[f64], z: &[f64], v: &[f64]) -> (Vec<[f64; 3]>, Vec<f64>) {
    let mut at: HashMap<[u64; 3], usize> = HashMap::new();
    let mut pts: Vec<[f64; 3]> = Vec::new();
    let mut sum: Vec<(f64, f64)> = Vec::new();
    for i in 0..x.len() {
        let p = [x[i] + 0.0, y[i] + 0.0, z[i] + 0.0];
        if !p.iter().all(|c| c.is_finite()) {
            continue;
        }
        let key = p.map(f64::to_bits);
        match at.get(&key) {
            Some(&k) => {
                sum[k].0 += v[i];
                sum[k].1 += 1.0;
            }
            None => {
                at.insert(key, pts.len());
                pts.push(p);
                sum.push((v[i], 1.0));
            }
        }
    }
    (pts, sum.iter().map(|s| s.0 / s.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_reproduces_affine_functions_and_extrapolates() {
        let mut seed: u64 = 5;
        let mut r = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let p: Vec<[f64; 3]> = (0..60).map(|_| [r(), r(), r()]).collect();
        let f = |q: [f64; 3]| 1.0 + 2.0 * q[0] - q[1] + 0.5 * q[2];
        let v: Vec<f64> = p.iter().map(|&q| f(q)).collect();
        let it = Interp3::new(p.clone());
        let qs = [[0.5, 0.5, 0.5], [0.3, 0.6, 0.4], [2.0, 0.5, 0.5], [-1.0, -1.0, 3.0]];
        let lin = it.eval(&v, "linear", "linear", &qs);
        for (q, y) in qs.iter().zip(&lin) {
            assert!((y - f(*q)).abs() < 1e-9, "{q:?}: {y}");
        }
        let none = it.eval(&v, "linear", "none", &qs);
        assert!(none[2].is_nan() && none[3].is_nan());
        // nearest by the walk agrees with a scan
        let mut hint = 0;
        for _ in 0..200 {
            let q = [r() * 1.4 - 0.2, r() * 1.4 - 0.2, r() * 1.4 - 0.2];
            let w = it.nearest(q, &mut hint).unwrap();
            let s = (0..p.len()).min_by(|&a, &b| d2(p[a], q).total_cmp(&d2(p[b], q))).unwrap();
            assert_eq!(d2(p[w], q), d2(p[s], q));
        }
    }

    /// Sibson's coordinates reproduce affine functions (which wrong volumes would not), on
    /// random points and on a grid full of cospherical points; data points get their values,
    /// and a query near a data point is close to its value (continuity).
    #[test]
    fn natural_neighbours_reproduce_affine_functions() {
        let mut seed: u64 = 11;
        let mut r = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let f = |q: [f64; 3]| 1.0 + 2.0 * q[0] - q[1] + 0.5 * q[2];
        let random: Vec<[f64; 3]> = (0..80).map(|_| [r(), r(), r()]).collect();
        let grid: Vec<[f64; 3]> = (0..64).map(|i| [(i % 4) as f64, (i / 4 % 4) as f64, (i / 16) as f64]).collect();
        for (p, scale) in [(random, 1.0), (grid, 3.0)] {
            let v: Vec<f64> = p.iter().map(|&q| f(q)).collect();
            let it = Interp3::new(p.clone());
            let qs: Vec<[f64; 3]> = (0..100).map(|_| [scale * (0.15 + 0.7 * r()), scale * (0.15 + 0.7 * r()), scale * (0.15 + 0.7 * r())]).collect();
            let lin = it.eval(&v, "linear", "none", &qs);
            let mut inside = 0;
            for ((q, y), l) in qs.iter().zip(it.eval(&v, "natural", "none", &qs)).zip(lin) {
                // outside the hull both give NaN
                if l.is_nan() {
                    assert!(y.is_nan());
                    continue;
                }
                inside += 1;
                assert!((y - f(*q)).abs() < 1e-9, "{q:?}: {y} {}", f(*q));
            }
            assert!(inside > 80);
            let w: Vec<f64> = (0..p.len()).map(|i| (i % 7) as f64).collect();
            assert_eq!(it.eval(&w, "natural", "none", &p[20..21])[0], w[20]);
            let near = [p[20][0] + 1e-7, p[20][1] - 1e-7, p[20][2] + 1e-7];
            assert!((it.eval(&w, "natural", "none", &[near])[0] - w[20]).abs() < 1e-3);
        }
    }

    /// On and near the faces of the hull: affine data stay exact, values are continuous
    /// (a point 1e-9 inside a face is within 1e-6 of the value on it), and a point on an
    /// edge or a corner works too.
    #[test]
    fn natural_neighbours_on_the_hull() {
        let mut seed: u64 = 3;
        let mut r = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut p: Vec<[f64; 3]> = (0..50).map(|_| [r(), r(), r()]).collect();
        // the unit cube's corners and some points on its faces
        p.extend((0..8).map(|i| [(i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2) as f64]));
        p.extend((0..12).map(|i| { let (a, b) = (0.1 + 0.8 * r(), 0.1 + 0.8 * r()); match i % 3 { 0 => [a, b, 0.0], 1 => [0.0, a, b], _ => [a, 1.0, b] } }));
        let f = |q: [f64; 3]| 1.0 + 2.0 * q[0] - q[1] + 0.5 * q[2];
        let it = Interp3::new(p.clone());
        let lin: Vec<f64> = p.iter().map(|&q| f(q)).collect();
        let wavy: Vec<f64> = p.iter().map(|q| (3.0 * q[0]).sin() + q[1] * q[1] + q[2]).collect();
        for _ in 0..30 {
            let (a, b) = (0.05 + 0.9 * r(), 0.05 + 0.9 * r());
            for qs in [[[a, b, 0.0], [a, b, 1e-9], [a, b, 1e-3]], [[0.0, a, b], [1e-9, a, b], [1e-3, a, b]]] {
                let y = it.eval(&lin, "natural", "none", &qs);
                for (q, y) in qs.iter().zip(&y) {
                    assert!((y - f(*q)).abs() < 1e-9, "{q:?}: {y}");
                }
                let w = it.eval(&wavy, "natural", "none", &qs);
                assert!(w.iter().all(|v| v.is_finite()));
                assert!((w[0] - w[1]).abs() < 1e-6, "{qs:?}: {w:?}");
            }
        }
        let corners = [[0.0, 0.0, 0.5], [1.0, 1.0, 1.0], [0.5, 0.0, 0.0]];
        for (q, y) in corners.iter().zip(it.eval(&lin, "natural", "none", &corners)) {
            assert!((y - f(*q)).abs() < 1e-9, "{q:?}: {y}");
        }
    }
}
