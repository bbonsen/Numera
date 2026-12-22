//! 3-D Delaunay tetrahedralization for `delaunay(x, y, z)`, `delaunayn` and the 3-D
//! `delaunayTriangulation`; [`tetrahedralize`] is public so that the PDE mesher can use it.
//!
//! Bowyer–Watson insertion with "ghost" tetrahedra: every hull face carries a tetrahedron
//! with a vertex at infinity, so points outside the hull are inserted the same way as points
//! inside and the result always fills the convex hull (no far-away super-tetrahedron whose
//! removal can leave holes). A point conflicts with a ghost when it lies beyond its hull face,
//! or on the face's plane inside its circumcircle. Points are scaled into the unit cube for
//! the predicates; each cavity is checked to be star-shaped from the new point, so nearly
//! cospherical points (grids) still give a valid tetrahedralization, as with Qhull's
//! triangulated output.

use std::collections::{HashMap, HashSet};

/// The vertex at infinity of a ghost tetrahedron, and "no neighbour" on the hull.
pub const NONE: usize = usize::MAX;

/// A Delaunay tetrahedralization with the neighbour across each face.
#[derive(Debug)]
pub struct Tet3 {
    pub p: Vec<[f64; 3]>,
    /// positively oriented corners: det[b − a, c − a, d − a] > 0
    pub t: Vec<[usize; 4]>,
    /// the tetrahedron across the face opposite corner i (NONE on the hull)
    pub nb: Vec<[usize; 4]>,
    /// the hull faces, outward (counter-clockwise seen from outside)
    pub hull: Vec<[usize; 3]>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Six times the signed volume of the tetrahedron abcd.
pub fn orient(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> f64 {
    dot(sub(b, a), cross(sub(c, a), sub(d, a)))
}

/// Positive when e is inside the circumsphere of the positively oriented tetrahedron abcd.
fn insphere(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], e: [f64; 3]) -> f64 {
    let r = |p: [f64; 3]| {
        let q = sub(p, e);
        [q[0], q[1], q[2], dot(q, q)]
    };
    let m = [r(a), r(b), r(c), r(d)];
    // the 4×4 determinant by cofactors along the last column
    let det3 = |i: usize, j: usize, k: usize| {
        let (u, v, w) = (m[i], m[j], m[k]);
        u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])
    };
    let det = -m[0][3] * det3(1, 2, 3) + m[1][3] * det3(0, 2, 3) - m[2][3] * det3(0, 1, 3) + m[3][3] * det3(0, 1, 2);
    -det
}

/// Positive when e (in the plane of abc) is inside the circumcircle of abc.
fn incircle3(a: [f64; 3], b: [f64; 3], c: [f64; 3], e: [f64; 3]) -> f64 {
    let (u, v) = (sub(b, a), sub(c, a));
    let n = cross(u, v);
    let nn = dot(n, n);
    if nn == 0.0 {
        return -1.0;
    }
    // the circumcentre a + ((|u|² v − |v|² u) × n) / (2|n|²)
    let w = sub([dot(u, u) * v[0], dot(u, u) * v[1], dot(u, u) * v[2]], [dot(v, v) * u[0], dot(v, v) * u[1], dot(v, v) * u[2]]);
    let o = cross(w, n);
    let centre = [a[0] + o[0] / (2.0 * nn), a[1] + o[1] / (2.0 * nn), a[2] + o[2] / (2.0 * nn)];
    let r2 = dot(sub(a, centre), sub(a, centre));
    r2 - dot(sub(e, centre), sub(e, centre))
}

const EPS: f64 = 1e-13;

struct Builder {
    q: Vec<[f64; 3]>,
    t: Vec<[usize; 4]>,
    nb: Vec<[usize; 4]>,
    alive: Vec<bool>,
    free: Vec<usize>,
}

impl Builder {
    fn pt(&self, i: usize) -> [f64; 3] {
        self.q[i]
    }

    fn ghost_slot(&self, k: usize) -> Option<usize> {
        self.t[k].iter().position(|&v| v == NONE)
    }

    fn with(&self, k: usize, slot: usize, v: usize) -> [usize; 4] {
        let mut t = self.t[k];
        t[slot] = v;
        t
    }

    fn orient_of(&self, t: [usize; 4]) -> f64 {
        orient(self.pt(t[0]), self.pt(t[1]), self.pt(t[2]), self.pt(t[3]))
    }

    fn conflict(&self, k: usize, v: usize) -> bool {
        let e = self.pt(v);
        match self.ghost_slot(k) {
            None => {
                let [a, b, c, d] = self.t[k];
                insphere(self.pt(a), self.pt(b), self.pt(c), self.pt(d), e) > EPS
            }
            Some(j) => {
                let o = self.orient_of(self.with(k, j, v));
                if o > EPS {
                    return true;
                }
                if o < -EPS {
                    return false;
                }
                let f: Vec<[f64; 3]> = self.t[k].iter().filter(|&&x| x != NONE).map(|&x| self.pt(x)).collect();
                incircle3(f[0], f[1], f[2], e) > EPS
            }
        }
    }

    fn new_tet(&mut self, t: [usize; 4]) -> usize {
        if let Some(k) = self.free.pop() {
            self.t[k] = t;
            self.nb[k] = [NONE; 4];
            self.alive[k] = true;
            k
        } else {
            self.t.push(t);
            self.nb.push([NONE; 4]);
            self.alive.push(true);
            self.t.len() - 1
        }
    }

    /// Pair up the faces of the given tetrahedra that are not linked yet.
    fn link(&mut self, ids: &[usize]) {
        let mut faces: HashMap<[usize; 3], (usize, usize)> = HashMap::new();
        for &k in ids {
            for i in 0..4 {
                if self.nb[k][i] != NONE {
                    continue;
                }
                let mut f = [0; 3];
                let mut m = 0;
                for (j, &v) in self.t[k].iter().enumerate() {
                    if j != i {
                        f[m] = v;
                        m += 1;
                    }
                }
                f.sort_unstable();
                if let Some((k2, i2)) = faces.remove(&f) {
                    self.nb[k][i] = k2;
                    self.nb[k2][i2] = k;
                } else {
                    faces.insert(f, (k, i));
                }
            }
        }
    }

    /// A tetrahedron in conflict with v: walk towards it, then look everywhere.
    fn find(&self, v: usize, start: usize) -> Option<usize> {
        let mut k = start;
        let mut seed = v as u64 * 2654435761 + 1;
        'walk: for _ in 0..4 * self.t.len() + 16 {
            if !self.alive[k] {
                break;
            }
            if self.ghost_slot(k).is_some() {
                if self.conflict(k, v) {
                    return Some(k);
                }
                break;
            }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let off = (seed >> 33) as usize;
            for s in 0..4 {
                let i = (s + off) % 4;
                let mut t = self.t[k];
                t[i] = v;
                if self.orient_of(t) < -EPS {
                    k = self.nb[k][i];
                    continue 'walk;
                }
            }
            if self.conflict(k, v) {
                return Some(k);
            }
            break;
        }
        (0..self.t.len()).find(|&k| self.alive[k] && self.conflict(k, v))
    }

    fn insert(&mut self, v: usize, start: usize) -> Option<usize> {
        let c = self.find(v, start)?;
        let mut cav: HashSet<usize> = HashSet::from([c]);
        let mut stack = vec![c];
        while let Some(k) = stack.pop() {
            for f in 0..4 {
                let n = self.nb[k][f];
                if n != NONE && !cav.contains(&n) && self.conflict(n, v) {
                    cav.insert(n);
                    stack.push(n);
                }
            }
        }
        // keep the cavity star-shaped from v: drop tetrahedra with an outer face v cannot see,
        // then keep what is still connected to c
        loop {
            let bad = cav.iter().copied().find(|&k| {
                k != c
                    && (0..4).any(|f| {
                        let n = self.nb[k][f];
                        let outer = n == NONE || !cav.contains(&n);
                        let t = self.with(k, f, v);
                        outer && !t.contains(&NONE) && self.orient_of(t) <= EPS
                    })
            });
            let Some(k) = bad else { break };
            cav.remove(&k);
            let mut keep: HashSet<usize> = HashSet::from([c]);
            let mut stack = vec![c];
            while let Some(k) = stack.pop() {
                for n in self.nb[k] {
                    if n != NONE && cav.contains(&n) && keep.insert(n) {
                        stack.push(n);
                    }
                }
            }
            cav = keep;
        }
        // the new tetrahedra on the cavity's boundary faces, with their outside neighbours
        let mut boundary = Vec::new();
        for &k in &cav {
            for f in 0..4 {
                let n = self.nb[k][f];
                if n == NONE || !cav.contains(&n) {
                    let back = if n == NONE { NONE } else { (0..4).find(|&g| self.nb[n][g] == k).unwrap_or(NONE) };
                    boundary.push((self.with(k, f, v), f, n, back));
                }
            }
        }
        for &k in &cav {
            self.alive[k] = false;
            self.free.push(k);
        }
        let mut made = Vec::with_capacity(boundary.len());
        let mut last = None;
        for (t, f, n, back) in boundary {
            let k = self.new_tet(t);
            self.nb[k][f] = n;
            if n != NONE && back != NONE {
                self.nb[n][back] = k;
            }
            if !t.contains(&NONE) {
                last = Some(k);
            }
            made.push(k);
        }
        self.link(&made);
        last.or(made.first().copied())
    }
}

/// The Delaunay tetrahedralization of distinct points, or an error when they are all in one plane.
pub fn tetrahedralize(pts: &[[f64; 3]]) -> Result<Tet3, String> {
    let n = pts.len();
    if n < 4 {
        return Err("a 3-D triangulation needs at least four points".into());
    }
    // scale into the unit cube for the predicates
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for d in 0..3 {
            lo[d] = lo[d].min(p[d]);
            hi[d] = hi[d].max(p[d]);
        }
    }
    let s = (0..3).map(|d| hi[d] - lo[d]).fold(0.0, f64::max);
    if !(s > 0.0 && s.is_finite()) {
        return Err("the points must be finite and not all equal".into());
    }
    let q: Vec<[f64; 3]> = pts.iter().map(|p| [(p[0] - lo[0]) / s, (p[1] - lo[1]) / s, (p[2] - lo[2]) / s]).collect();
    // a first tetrahedron that is not flat
    let d2 = |a: [f64; 3], b: [f64; 3]| dot(sub(a, b), sub(a, b));
    let i0 = 0;
    let i1 = (0..n).max_by(|&a, &b| d2(q[a], q[i0]).total_cmp(&d2(q[b], q[i0]))).unwrap_or(0);
    let line = |p: [f64; 3]| {
        let c = cross(sub(q[i1], q[i0]), sub(p, q[i0]));
        dot(c, c)
    };
    let i2 = (0..n).max_by(|&a, &b| line(q[a]).total_cmp(&line(q[b]))).unwrap_or(0);
    if line(q[i2]) <= 1e-20 {
        return Err("the points are all on a line".into());
    }
    let vol = |p: [f64; 3]| orient(q[i0], q[i1], q[i2], p).abs();
    let i3 = (0..n).max_by(|&a, &b| vol(q[a]).total_cmp(&vol(q[b]))).unwrap_or(0);
    if vol(q[i3]) <= 1e-12 {
        return Err("the points are all in one plane: use a 2-D triangulation".into());
    }
    let first = if orient(q[i0], q[i1], q[i2], q[i3]) > 0.0 { [i0, i1, i2, i3] } else { [i0, i2, i1, i3] };
    let mut b = Builder { q, t: Vec::new(), nb: Vec::new(), alive: Vec::new(), free: Vec::new() };
    let k0 = b.new_tet(first);
    let mut ids = vec![k0];
    for j in 0..4 {
        let mut g = first;
        g[j] = NONE;
        // an odd permutation: the infinite vertex is outside, opposite the replaced corner
        let (s1, s2) = ((j + 1) % 4, (j + 2) % 4);
        g.swap(s1, s2);
        ids.push(b.new_tet(g));
    }
    b.link(&ids);
    // insert the rest in a scrambled order (Hilbert-free but avoiding sorted inputs' worst case)
    let mut order: Vec<usize> = (0..n).filter(|i| !first.contains(i)).collect();
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    for i in (1..order.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        order.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    // nearby points one after another: sort by a coarse grid cell
    let cells = ((order.len() as f64).cbrt().ceil() as usize).max(1);
    let cell = |p: [f64; 3]| {
        let c = |x: f64| ((x * cells as f64) as usize).min(cells - 1);
        let (x, y, z) = (c(p[0]), c(p[1]), c(p[2]));
        // a snake order through the cells
        let y = if z % 2 == 1 { cells - 1 - y } else { y };
        let x = if (z * cells + y) % 2 == 1 { cells - 1 - x } else { x };
        (z * cells + y) * cells + x
    };
    order.sort_by_key(|&i| cell(b.q[i]));
    let mut start = k0;
    for v in order {
        if let Some(k) = b.insert(v, start) {
            start = k;
        }
    }
    // the finite tetrahedra, renumbered, and the hull from the ghosts
    let mut index = vec![NONE; b.t.len()];
    let mut t = Vec::new();
    for k in 0..b.t.len() {
        if b.alive[k] && !b.t[k].contains(&NONE) {
            index[k] = t.len();
            t.push(b.t[k]);
        }
    }
    let mut nb = vec![[NONE; 4]; t.len()];
    let mut hull = Vec::new();
    let centre = {
        let mut c = [0.0; 3];
        for p in &b.q {
            for d in 0..3 {
                c[d] += p[d] / n as f64;
            }
        }
        c
    };
    for k in 0..b.t.len() {
        if !b.alive[k] {
            continue;
        }
        if index[k] != NONE {
            for i in 0..4 {
                let m = b.nb[k][i];
                nb[index[k]][i] = if m == NONE { NONE } else { index[m] };
            }
        } else {
            let f: Vec<usize> = b.t[k].iter().copied().filter(|&v| v != NONE).collect();
            let mut f = [f[0], f[1], f[2]];
            let nrm = cross(sub(b.q[f[1]], b.q[f[0]]), sub(b.q[f[2]], b.q[f[0]]));
            if dot(nrm, sub(b.q[f[0]], centre)) < 0.0 {
                f.swap(1, 2);
            }
            hull.push(f);
        }
    }
    Ok(Tet3 { p: pts.to_vec(), t, nb, hull })
}

impl Tet3 {
    /// Barycentric coordinates of q in tetrahedron k.
    pub fn bary(&self, k: usize, q: [f64; 3]) -> [f64; 4] {
        let [a, b, c, d] = self.t[k].map(|i| self.p[i]);
        let v = orient(a, b, c, d);
        [orient(q, b, c, d) / v, orient(a, q, c, d) / v, orient(a, b, q, d) / v, orient(a, b, c, q) / v]
    }

    /// The tetrahedron that holds q and its barycentric coordinates, walking from `hint`; None outside the hull.
    pub fn locate(&self, q: [f64; 3], hint: &mut usize) -> Option<(usize, [f64; 4])> {
        if self.t.is_empty() || !q.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut k = (*hint).min(self.t.len() - 1);
        for _ in 0..self.t.len() + 10 {
            let b = self.bary(k, q);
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
        for k in 0..self.t.len() {
            let b = self.bary(k, q);
            if b.iter().all(|&v| v >= -1e-10) {
                *hint = k;
                return Some((k, b));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(pts: &[[f64; 3]], hull_volume: f64) -> Tet3 {
        let m = tetrahedralize(pts).unwrap();
        let mut vol = 0.0;
        for t in &m.t {
            let o = orient(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]]);
            assert!(o > 0.0, "a flat or inverted tetrahedron");
            vol += o / 6.0;
        }
        assert!((vol - hull_volume).abs() < 1e-9, "the tetrahedra fill {vol}, not {hull_volume}");
        // the neighbours agree with each other
        for (k, nb) in m.nb.iter().enumerate() {
            for &n in nb {
                if n != NONE {
                    assert!(m.nb[n].contains(&k));
                }
            }
        }
        m
    }

    #[test]
    fn a_cube_grid_fills_the_cube() {
        let mut pts = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    pts.push([i as f64 / 3.0, j as f64 / 3.0, k as f64 / 3.0]);
                }
            }
        }
        let m = check(&pts, 1.0);
        // 6 faces of 9 squares, 2 triangles each
        assert_eq!(m.hull.len(), 108);
    }

    #[test]
    fn random_points_are_delaunay() {
        let mut seed: u64 = 7;
        let mut r = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut pts: Vec<[f64; 3]> = (0..200).map(|_| [r(), r(), r()]).collect();
        pts.extend([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0]]);
        let m = check(&pts, 1.0);
        // the empty-sphere property
        for t in &m.t {
            let [a, b, c, d] = t.map(|i| m.p[i]);
            for (i, &p) in m.p.iter().enumerate() {
                if !t.contains(&i) {
                    assert!(insphere(a, b, c, d, p) <= 1e-9);
                }
            }
        }
    }
}
