//! 3-D Delaunay tetrahedralization (Bowyer–Watson), shared by the tetrahedral mesher and
//! anything else that needs it (`delaunayn` in 3-D).
//!
//! [`tetrahedralize`] takes points and returns positively oriented tetrahedra (indices
//! into the input) that fill the convex hull and whose circumspheres hold no other point.
//! Points are scaled into a unit box and inserted in z-order (Morton) so the walk that
//! locates each one is short. The
//! predicates are plain floating point. Hull faces carry tetrahedra with a vertex at
//! infinity, so the hull is exact (no enclosing tetrahedron). Each cavity is made star-shaped from the new
//! point before it is filled, so rounding on nearly cospherical input can only make the
//! result slightly non-Delaunay, never invalid; exact duplicates are reported as such.

use super::solid::P3;
use crate::error::{Error, Result};
use std::collections::HashMap;

const NONE: usize = usize::MAX;

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Six times the signed volume of (a, b, c, d): positive when d is on the side of the
/// plane (a, b, c) that the right-hand rule points to.
pub fn orient(a: P3, b: P3, c: P3, d: P3) -> f64 {
    let u = sub(b, a);
    let v = sub(c, a);
    let w = sub(d, a);
    u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])
}

/// Positive when e lies inside the circumsphere of the positively oriented (a, b, c, d).
pub fn insphere(a: P3, b: P3, c: P3, d: P3, e: P3) -> f64 {
    let r = |p: P3| {
        let q = sub(p, e);
        [q[0], q[1], q[2], q[0] * q[0] + q[1] * q[1] + q[2] * q[2]]
    };
    let m = [r(a), r(b), r(c), r(d)];
    // 4×4 determinant by cofactors along the last column
    let det3 = |r0: [f64; 4], r1: [f64; 4], r2: [f64; 4]| r0[0] * (r1[1] * r2[2] - r1[2] * r2[1]) - r0[1] * (r1[0] * r2[2] - r1[2] * r2[0]) + r0[2] * (r1[0] * r2[1] - r1[1] * r2[0]);
    let d = -m[0][3] * det3(m[1], m[2], m[3]) + m[1][3] * det3(m[0], m[2], m[3]) - m[2][3] * det3(m[0], m[1], m[3]) + m[3][3] * det3(m[0], m[1], m[2]);
    -d
}

/// The circumcentre of a tetrahedron (None when it is flat).
pub fn circumcenter(a: P3, b: P3, c: P3, d: P3) -> Option<P3> {
    let u = sub(b, a);
    let v = sub(c, a);
    let w = sub(d, a);
    let det = 2.0 * (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0]));
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (uu, vv, ww) = (dot(u, u), dot(v, v), dot(w, w));
    let cr = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let (vw, wu, uv) = (cr(v, w), cr(w, u), cr(u, v));
    Some([0, 1, 2].map(|k| a[k] + (uu * vw[k] + vv * wu[k] + ww * uv[k]) / det))
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Tri {
    p: Vec<P3>,
    /// the vertex at infinity (tetrahedra holding it lie outside the hull, one per hull face)
    inf: usize,
    t: Vec<[usize; 4]>,
    /// neighbour across the face opposite vertex i
    nb: Vec<[usize; 4]>,
    alive: Vec<bool>,
    free: Vec<usize>,
    last: usize,
}

impl Tri {
    fn infinite(&self, t: usize) -> Option<usize> {
        self.t[t].iter().position(|&v| v == self.inf)
    }
    /// The tetrahedron with vertex i replaced by q (as points; None if it holds infinity).
    fn with(&self, t: usize, i: usize, q: P3) -> Option<[P3; 4]> {
        let mut f = [[0.0; 3]; 4];
        for (k, &v) in self.t[t].iter().enumerate() {
            if k == i {
                f[k] = q;
            } else if v == self.inf {
                return None;
            } else {
                f[k] = self.p[v];
            }
        }
        Some(f)
    }
    /// Whether q lies in the circumsphere of t; for a hull tetrahedron, whether q lies beyond
    /// its hull face (or on its plane inside the face's circumcircle).
    fn conflict(&self, t: usize, q: P3) -> bool {
        match self.infinite(t) {
            None => {
                let [a, b, c, d] = self.t[t].map(|v| self.p[v]);
                insphere(a, b, c, d, q) > 0.0
            }
            Some(i) => {
                let f = self.with(t, i, q).expect("one infinite vertex");
                let o = orient(f[0], f[1], f[2], f[3]);
                if o != 0.0 {
                    return o > 0.0;
                }
                // on the plane: inside the circumcircle of the face, through a lifted point
                let face: Vec<P3> = (0..4).filter(|&k| k != i).map(|k| f[k]).collect();
                let (a, b, c) = (face[0], face[1], face[2]);
                let u = sub(b, a);
                let v = sub(c, a);
                let nrm = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let len = dot(nrm, nrm).sqrt();
                if len == 0.0 {
                    return false;
                }
                let scale = dot(u, u).sqrt().max(dot(v, v).sqrt());
                let cen = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0 + nrm[k] / len * scale);
                let (a, b) = if orient(a, b, c, cen) > 0.0 { (a, b) } else { (b, a) };
                insphere(a, b, c, cen, q) > 0.0
            }
        }
    }
    fn add(&mut self, tet: [usize; 4], nb: [usize; 4]) -> usize {
        if let Some(i) = self.free.pop() {
            self.t[i] = tet;
            self.nb[i] = nb;
            self.alive[i] = true;
            i
        } else {
            self.t.push(tet);
            self.nb.push(nb);
            self.alive.push(true);
            self.t.len() - 1
        }
    }
    /// A tetrahedron in conflict with q, by a visibility walk (a scan if the walk stalls).
    fn locate(&self, q: P3) -> usize {
        let mut cur = self.last;
        if !self.alive[cur] {
            cur = self.alive.iter().position(|&a| a).unwrap_or(0);
        }
        if let Some(i) = self.infinite(cur) {
            if self.conflict(cur, q) {
                return cur;
            }
            cur = self.nb[cur][i];
        }
        let limit = 4 * self.t.len() + 100;
        let mut step = 0usize;
        'walk: while step < limit {
            step += 1;
            for k in 0..4 {
                let i = (k + step) % 4;
                let f = self.with(cur, i, q).expect("finite");
                if orient(f[0], f[1], f[2], f[3]) < 0.0 {
                    let n = self.nb[cur][i];
                    if self.infinite(n).is_some() {
                        return n;
                    }
                    cur = n;
                    continue 'walk;
                }
            }
            return cur;
        }
        (0..self.t.len()).find(|&t| self.alive[t] && self.conflict(t, q)).unwrap_or(cur)
    }

    /// Insert point index v; false when it coincides with a vertex.
    fn insert(&mut self, v: usize) -> bool {
        let q = self.p[v];
        let start = self.locate(q);
        if self.t[start].iter().any(|&w| w != self.inf && self.p[w] == q) {
            return false;
        }
        // the cavity: tetrahedra in conflict with q, connected to `start`
        let mut inside: HashMap<usize, bool> = HashMap::new();
        let mut cavity = vec![start];
        inside.insert(start, true);
        let mut k = 0;
        while k < cavity.len() {
            let t = cavity[k];
            k += 1;
            for i in 0..4 {
                let n = self.nb[t][i];
                if inside.contains_key(&n) {
                    continue;
                }
                let ins = self.conflict(n, q);
                inside.insert(n, ins);
                if ins {
                    cavity.push(n);
                }
            }
        }
        // make it star-shaped from q: a boundary face q lies (nearly) on the plane of pulls
        // its neighbour in; one q does not see drops the tetrahedron behind it
        let mut rounds = 0;
        loop {
            rounds += 1;
            let mut change: Option<(usize, bool)> = None;
            'scan: for &t in &cavity {
                for i in 0..4 {
                    let n = self.nb[t][i];
                    if inside.get(&n) == Some(&true) {
                        continue;
                    }
                    if let Some(f) = self.with(t, i, q) {
                        let o = orient(f[0], f[1], f[2], f[3]);
                        let mut l: f64 = 0.0;
                        for a in 0..4 {
                            for b in a + 1..4 {
                                l = l.max(dot(sub(f[a], f[b]), sub(f[a], f[b])));
                            }
                        }
                        let eps = 1e-10 * l.powf(1.5);
                        if o <= eps {
                            if o > -eps && rounds < 200 {
                                change = Some((n, true));
                            } else if t != start {
                                change = Some((t, false));
                            } else {
                                continue;
                            }
                            break 'scan;
                        }
                    }
                }
            }
            match change {
                None => break,
                Some((n, true)) => {
                    inside.insert(n, true);
                    cavity.push(n);
                }
                Some((t, false)) => {
                    inside.insert(t, false);
                    // keep only what stays connected to `start`
                    let mut keep = vec![start];
                    let mut seen: HashMap<usize, ()> = HashMap::new();
                    seen.insert(start, ());
                    let mut j = 0;
                    while j < keep.len() {
                        let s = keep[j];
                        j += 1;
                        for &n in &self.nb[s] {
                            if inside.get(&n) == Some(&true) && !seen.contains_key(&n) {
                                seen.insert(n, ());
                                keep.push(n);
                            }
                        }
                    }
                    for &c in &cavity {
                        if !seen.contains_key(&c) {
                            inside.insert(c, false);
                        }
                    }
                    cavity = keep;
                }
            }
            if rounds > 400 {
                break;
            }
        }
        // fill it: one new tetrahedron per boundary face, q in place of the inner vertex
        let mut edges: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
        let mut made = Vec::new();
        let old: Vec<(usize, [usize; 4], [usize; 4])> = cavity.iter().map(|&t| (t, self.t[t], self.nb[t])).collect();
        for &(t, _, _) in &old {
            self.alive[t] = false;
        }
        for &(t, tet, nb) in &old {
            for i in 0..4 {
                let n = nb[i];
                if inside.get(&n) == Some(&true) {
                    continue;
                }
                let mut nt = tet;
                nt[i] = v;
                let mut nn = [NONE; 4];
                nn[i] = n;
                let id = self.add(nt, nn);
                if let Some(j) = self.nb[n].iter().position(|&x| x == t) {
                    self.nb[n][j] = id;
                }
                // the other faces contain q and an edge of the boundary face
                for kk in 0..4 {
                    if kk == i {
                        continue;
                    }
                    let mut e = [0usize; 2];
                    let mut m = 0;
                    for (l, &w) in nt.iter().enumerate() {
                        if l != i && l != kk {
                            e[m] = w;
                            m += 1;
                        }
                    }
                    let key = (e[0].min(e[1]), e[0].max(e[1]));
                    if let Some((o, ok)) = edges.remove(&key) {
                        self.nb[id][kk] = o;
                        self.nb[o][ok] = id;
                    } else {
                        edges.insert(key, (id, kk));
                    }
                }
                made.push(id);
            }
        }
        // free the old slots only now: reusing one while its neighbours still point to it
        // would confuse the back-links above
        self.free.extend(old.iter().map(|o| o.0));
        self.last = made.iter().copied().find(|&t| self.infinite(t).is_none()).or(made.first().copied()).unwrap_or(self.last);
        true
    }
}

/// Neighbours by shared faces.
fn link(t: &[[usize; 4]]) -> Vec<[usize; 4]> {
    let mut nb = vec![[NONE; 4]; t.len()];
    let mut faces: HashMap<[usize; 3], (usize, usize)> = HashMap::new();
    for (e, tet) in t.iter().enumerate() {
        for i in 0..4 {
            let mut f = [0usize; 3];
            let mut m = 0;
            for (k, &v) in tet.iter().enumerate() {
                if k != i {
                    f[m] = v;
                    m += 1;
                }
            }
            f.sort_unstable();
            if let Some((o, oi)) = faces.remove(&f) {
                nb[e][i] = o;
                nb[o][oi] = e;
            } else {
                faces.insert(f, (e, i));
            }
        }
    }
    nb
}

fn morton(p: P3) -> u64 {
    let spread = |x: f64| -> u64 {
        let mut v = ((x.clamp(0.0, 1.0)) * 1023.0) as u64;
        v = (v | (v << 16)) & 0x0300_00ff;
        v = (v | (v << 8)) & 0x0300_f00f;
        v = (v | (v << 4)) & 0x030c_30c3;
        (v | (v << 2)) & 0x0924_9249
    };
    spread(p[0]) | (spread(p[1]) << 1) | (spread(p[2]) << 2)
}

/// The Delaunay tetrahedra of the points (indices into `pts`, positively oriented).
/// Errors on repeated points, on fewer than four, and when all are coplanar.
pub fn tetrahedralize(pts: &[P3]) -> Result<Vec<[usize; 4]>> {
    let n = pts.len();
    if n < 4 {
        return Err(Error::msg("a 3-D Delaunay triangulation needs at least four points"));
    }
    if pts.iter().any(|p| p.iter().any(|x| !x.is_finite())) {
        return Err(Error::msg("the points must be finite"));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    if size == 0.0 {
        return Err(Error::msg("the points are all the same"));
    }
    // into [0, 1]³ (by one scale, so shapes are kept), then centred for the big tetrahedron
    let unit: Vec<P3> = pts.iter().map(|p| [0, 1, 2].map(|k| (p[k] - lo[k]) / size)).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| morton(unit[i]));
    let p: Vec<P3> = unit;
    // a first tetrahedron: the first points in order that are not collinear or coplanar
    let i0 = order[0];
    let far = |cands: &mut dyn Iterator<Item = usize>, score: &dyn Fn(usize) -> f64| cands.map(|i| (i, score(i))).max_by(|a, b| a.1.total_cmp(&b.1));
    let (i1, _) = far(&mut order.iter().copied(), &|i| dot(sub(p[i], p[i0]), sub(p[i], p[i0]))).ok_or_else(|| Error::msg("internal: no points"))?;
    let cross = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let (i2, s2) = far(&mut order.iter().copied(), &|i| {
        let c = cross(sub(p[i1], p[i0]), sub(p[i], p[i0]));
        dot(c, c)
    })
    .ok_or_else(|| Error::msg("internal: no points"))?;
    if s2 <= 1e-24 {
        return Err(Error::msg("the points are collinear: there are no tetrahedra"));
    }
    let (i3, s3) = far(&mut order.iter().copied(), &|i| orient(p[i0], p[i1], p[i2], p[i]).abs()).ok_or_else(|| Error::msg("internal: no points"))?;
    if s3 <= 1e-14 {
        return Err(Error::msg("the points are coplanar: there are no tetrahedra"));
    }
    let first = if orient(p[i0], p[i1], p[i2], p[i3]) > 0.0 { [i0, i1, i2, i3] } else { [i1, i0, i2, i3] };
    let inf = n;
    // the hull tetrahedra: vertex i replaced by infinity, two others swapped so that an
    // outside point in its place gives a positive orientation
    let mut t0 = vec![first];
    for i in 0..4 {
        let mut h = first;
        h[i] = inf;
        let (a, b) = ((i + 1) % 4, (i + 2) % 4);
        h.swap(a, b);
        t0.push(h);
    }
    let nb0 = link(&t0);
    let alive = vec![true; t0.len()];
    let mut tri = Tri { p, inf, t: t0, nb: nb0, alive, free: vec![], last: 0 };
    let mut dup = 0usize;
    for &i in &order {
        if first.contains(&i) {
            continue;
        }
        if !tri.insert(i) {
            dup += 1;
        }
    }
    if dup > 0 {
        return Err(Error::msg(format!("{dup} point{} repeated", if dup == 1 { " is" } else { "s are" })).hint("remove duplicate points first (unique(P, \"rows\"))"));
    }
    let out: Vec<[usize; 4]> = (0..tri.t.len()).filter(|&t| tri.alive[t] && tri.infinite(t).is_none()).map(|t| tri.t[t]).collect();
    if out.is_empty() {
        return Err(Error::msg("the points are coplanar: there are no tetrahedra"));
    }
    // drop flat tetrahedra of exactly coplanar points on the hull
    Ok(out.into_iter().filter(|t| orient(pts[t[0]], pts[t[1]], pts[t[2]], pts[t[3]]) > 0.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    #[test]
    fn random_points_give_an_empty_sphere_triangulation_of_the_hull() {
        let mut seed = 7;
        let mut pts: Vec<P3> = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0]];
        for _ in 0..400 {
            pts.push([lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)]);
        }
        let t = tetrahedralize(&pts).unwrap();
        let vol: f64 = t.iter().map(|t| orient(pts[t[0]], pts[t[1]], pts[t[2]], pts[t[3]]) / 6.0).sum();
        assert!((vol - 1.0).abs() < 1e-12, "{vol}");
        for tet in &t {
            let [a, b, c, d] = tet.map(|v| pts[v]);
            let s = orient(a, b, c, d);
            assert!(s > 0.0);
            for (k, &e) in pts.iter().enumerate() {
                if !tet.contains(&k) {
                    assert!(insphere(a, b, c, d, e) <= 1e-12, "point {k} in the sphere of {tet:?}: {} (orient {s})", insphere(a, b, c, d, e));
                }
            }
        }
        // every interior face is shared by exactly two tetrahedra
        let mut faces: HashMap<[usize; 3], usize> = HashMap::new();
        for tet in &t {
            for i in 0..4 {
                let mut f: Vec<usize> = (0..4).filter(|&j| j != i).map(|j| tet[j]).collect();
                f.sort_unstable();
                *faces.entry([f[0], f[1], f[2]]).or_default() += 1;
            }
        }
        assert!(faces.values().all(|&c| c <= 2));
    }

    #[test]
    fn a_grid_of_cospherical_points_and_errors() {
        // a 5×5×5 grid: every cube's corners are cospherical
        let mut pts = vec![];
        for k in 0..5 {
            for j in 0..5 {
                for i in 0..5 {
                    pts.push([i as f64, j as f64, k as f64 * 0.5]);
                }
            }
        }
        let t = tetrahedralize(&pts).unwrap();
        let vol: f64 = t.iter().map(|t| orient(pts[t[0]], pts[t[1]], pts[t[2]], pts[t[3]]) / 6.0).sum();
        assert!((vol - 32.0).abs() < 1e-9, "{vol}");
        assert!(tetrahedralize(&pts[..3]).is_err());
        let flat: Vec<P3> = (0..10).map(|i| [i as f64, (i * i) as f64, 0.0]).collect();
        assert!(tetrahedralize(&flat).is_err());
        let mut d = pts.clone();
        d.push(pts[7]);
        assert!(tetrahedralize(&d).unwrap_err().to_string().contains("repeated"));
    }

    #[test]
    fn circumcentre() {
        let c = circumcenter([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]).unwrap();
        assert!(c.iter().all(|&x| (x - 1.0).abs() < 1e-15));
        assert!(insphere([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.25, 0.25, 0.25]) > 0.0);
        assert!(insphere([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [2.0, 2.0, 2.0]) < 0.0);
    }
}
