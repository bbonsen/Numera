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
    /// points in no tetrahedron: repeats of earlier points (callers that need every point
    /// can report these as duplicates)
    pub skipped: Vec<usize>,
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

/// Positive when e is inside the circumsphere of the positively oriented tetrahedron abcd
/// (plain floating point; [`insphere_sign`] gives the exact sign).
pub fn insphere(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], e: [f64; 3]) -> f64 {
    insphere_f(a, b, c, d, e).0
}

/// The float insphere determinant and its permanent (the same sum with absolute values).
fn insphere_f(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], e: [f64; 3]) -> (f64, f64) {
    let r = |p: [f64; 3]| {
        let q = sub(p, e);
        [q[0], q[1], q[2], dot(q, q)]
    };
    let m = [r(a), r(b), r(c), r(d)];
    let ma = m.map(|r| r.map(f64::abs));
    // the 4×4 determinant by cofactors along the last column
    let det3 = |m: &[[f64; 4]; 4], i: usize, j: usize, k: usize, abs: bool| {
        let (u, v, w) = (m[i], m[j], m[k]);
        let s = if abs { 1.0 } else { -1.0 };
        u[0] * (v[1] * w[2] + s * v[2] * w[1]) + s * u[1] * (v[0] * w[2] + s * v[2] * w[0]) + u[2] * (v[0] * w[1] + s * v[1] * w[0])
    };
    let det = -m[0][3] * det3(&m, 1, 2, 3, false) + m[1][3] * det3(&m, 0, 2, 3, false) - m[2][3] * det3(&m, 0, 1, 3, false) + m[3][3] * det3(&m, 0, 1, 2, false);
    let perm = ma[0][3] * det3(&ma, 1, 2, 3, true) + ma[1][3] * det3(&ma, 0, 2, 3, true) + ma[2][3] * det3(&ma, 0, 1, 3, true) + ma[3][3] * det3(&ma, 0, 1, 2, true);
    (-det, perm)
}

/// Exact arithmetic on floating-point expansions (Shewchuk): a number is a list of floats
/// that do not overlap, smallest first, whose exact sum is its value.
mod exact {
    fn two_sum(a: f64, b: f64) -> (f64, f64) {
        let x = a + b;
        let bv = x - a;
        let av = x - bv;
        (x, (a - av) + (b - bv))
    }

    fn two_prod(a: f64, b: f64) -> (f64, f64) {
        let x = a * b;
        (x, a.mul_add(b, -x))
    }

    /// e + b
    fn grow(e: &[f64], b: f64) -> Vec<f64> {
        let mut q = b;
        let mut h = Vec::with_capacity(e.len() + 1);
        for &x in e {
            let (s, t) = two_sum(q, x);
            if t != 0.0 {
                h.push(t);
            }
            q = s;
        }
        if q != 0.0 || h.is_empty() {
            h.push(q);
        }
        h
    }

    /// e + f: merge by magnitude, then sum smallest first (Shewchuk's fast expansion sum).
    pub fn add(e: &[f64], f: &[f64]) -> Vec<f64> {
        let mut g = Vec::with_capacity(e.len() + f.len());
        let (mut i, mut j) = (0, 0);
        while i < e.len() || j < f.len() {
            if j == f.len() || (i < e.len() && e[i].abs() < f[j].abs()) {
                g.push(e[i]);
                i += 1;
            } else {
                g.push(f[j]);
                j += 1;
            }
        }
        let mut h = Vec::with_capacity(g.len());
        let mut q = g[0];
        for &x in &g[1..] {
            let (s, t) = two_sum(q, x);
            if t != 0.0 {
                h.push(t);
            }
            q = s;
        }
        if q != 0.0 || h.is_empty() {
            h.push(q);
        }
        h
    }

    pub fn neg(e: &[f64]) -> Vec<f64> {
        e.iter().map(|x| -x).collect()
    }

    pub fn sub(e: &[f64], f: &[f64]) -> Vec<f64> {
        add(e, &neg(f))
    }

    /// e · b
    fn scale(e: &[f64], b: f64) -> Vec<f64> {
        let mut h = Vec::with_capacity(2 * e.len());
        let (mut q, lo) = two_prod(e[0], b);
        if lo != 0.0 {
            h.push(lo);
        }
        for &x in &e[1..] {
            let (p1, p0) = two_prod(x, b);
            let (s, t) = two_sum(q, p0);
            if t != 0.0 {
                h.push(t);
            }
            let (q2, t2) = two_sum(p1, s);
            if t2 != 0.0 {
                h.push(t2);
            }
            q = q2;
        }
        if q != 0.0 || h.is_empty() {
            h.push(q);
        }
        h
    }

    pub fn mul(e: &[f64], f: &[f64]) -> Vec<f64> {
        let mut r = vec![0.0];
        for &x in f {
            r = add(&r, &scale(e, x));
        }
        r
    }

    /// e + f into h (h.len() ≥ e.len() + f.len()); the length of the result.
    fn add_into(e: &[f64], f: &[f64], h: &mut [f64]) -> usize {
        let (mut i, mut j) = (0, 0);
        let mut next = || {
            if j == f.len() || (i < e.len() && e[i].abs() < f[j].abs()) {
                i += 1;
                e[i - 1]
            } else {
                j += 1;
                f[j - 1]
            }
        };
        let total = e.len() + f.len();
        let mut q = next();
        let mut n = 0;
        for _ in 1..total {
            let (s, t) = two_sum(q, next());
            if t != 0.0 {
                h[n] = t;
                n += 1;
            }
            q = s;
        }
        if q != 0.0 || n == 0 {
            h[n] = q;
            n += 1;
        }
        n
    }

    /// e · b into h (h.len() ≥ 2 e.len()).
    fn scale_into(e: &[f64], b: f64, h: &mut [f64]) -> usize {
        let mut n = 0;
        let (mut q, lo) = two_prod(e[0], b);
        if lo != 0.0 {
            h[n] = lo;
            n += 1;
        }
        for &x in &e[1..] {
            let (p1, p0) = two_prod(x, b);
            let (s, t) = two_sum(q, p0);
            if t != 0.0 {
                h[n] = t;
                n += 1;
            }
            let (q2, t2) = two_sum(p1, s);
            if t2 != 0.0 {
                h[n] = t2;
                n += 1;
            }
            q = q2;
        }
        if q != 0.0 || n == 0 {
            h[n] = q;
            n += 1;
        }
        n
    }

    /// a·b − c·d for single floats (at most 4 parts).
    fn cross2(a: f64, b: f64, c: f64, d: f64, h: &mut [f64; 4]) -> usize {
        let (x1, x0) = two_prod(a, b);
        let (y1, y0) = two_prod(c, d);
        add_into(&[x0, x1], &[-y0, -y1], h)
    }

    /// u · (v × w) for single floats (at most 24 parts).
    fn triple_f(u: [f64; 3], v: [f64; 3], w: [f64; 3], h: &mut [f64; 24]) -> usize {
        let mut c = [[0.0; 4]; 3];
        let n0 = cross2(v[1], w[2], v[2], w[1], &mut c[0]);
        let n1 = cross2(v[2], w[0], v[0], w[2], &mut c[1]);
        let n2 = cross2(v[0], w[1], v[1], w[0], &mut c[2]);
        let (mut a, mut b, mut cc) = ([0.0; 8], [0.0; 8], [0.0; 8]);
        let na = scale_into(&c[0][..n0], u[0], &mut a);
        let nb = scale_into(&c[1][..n1], u[1], &mut b);
        let nc = scale_into(&c[2][..n2], u[2], &mut cc);
        let mut ab = [0.0; 16];
        let nab = add_into(&a[..na], &b[..nb], &mut ab);
        add_into(&ab[..nab], &cc[..nc], h)
    }

    /// The exact sign of u · (v × w) for single floats.
    pub fn triple_sign_f(u: [f64; 3], v: [f64; 3], w: [f64; 3]) -> f64 {
        let mut h = [0.0; 24];
        let n = triple_f(u, v, w, &mut h);
        sign(&h[..n])
    }

    /// The exact sign of the insphere determinant of rows (x, y, z, x² + y² + z²), for
    /// single-float x, y, z, without allocating.
    pub fn insphere_sign_f(r: [[f64; 3]; 4]) -> f64 {
        let lift = |p: [f64; 3], h: &mut [f64; 6]| {
            let sq = p.map(|x| two_prod(x, x));
            let mut ab = [0.0; 4];
            let n = add_into(&[sq[0].1, sq[0].0], &[sq[1].1, sq[1].0], &mut ab);
            add_into(&ab[..n], &[sq[2].1, sq[2].0], h)
        };
        // l_i · T(others), with T the triple product of the other three rows
        let term = |i: usize, h: &mut [f64; 288]| {
            let o: Vec<usize> = (0..4).filter(|&k| k != i).collect();
            let mut t = [0.0; 24];
            let nt = triple_f(r[o[0]], r[o[1]], r[o[2]], &mut t);
            let mut l = [0.0; 6];
            let nl = lift(r[i], &mut l);
            let mut acc = [0.0; 288];
            let mut tmp = [0.0; 288];
            let mut na = 1;
            acc[0] = 0.0;
            for &x in &l[..nl] {
                let mut sc = [0.0; 48];
                let ns = scale_into(&t[..nt], x, &mut sc);
                let nn = add_into(&acc[..na], &sc[..ns], &mut tmp);
                acc[..nn].copy_from_slice(&tmp[..nn]);
                na = nn;
            }
            h[..na].copy_from_slice(&acc[..na]);
            na
        };
        let mut t = [[0.0; 288]; 4];
        let n: Vec<usize> = (0..4).map(|i| term(i, &mut t[i])).collect();
        // det = −l0 T123 + l1 T023 − l2 T013 + l3 T012
        for k in [0, 2] {
            for x in &mut t[k][..n[k]] {
                *x = -*x;
            }
        }
        let mut s1 = [0.0; 576];
        let n1 = add_into(&t[0][..n[0]], &t[1][..n[1]], &mut s1);
        let mut s2 = [0.0; 576];
        let n2 = add_into(&t[2][..n[2]], &t[3][..n[3]], &mut s2);
        let mut all = [0.0; 1152];
        let nn = add_into(&s1[..n1], &s2[..n2], &mut all);
        sign(&all[..nn])
    }

    /// b − a when it is exactly a float.
    pub fn exact_diff(b: [f64; 3], a: [f64; 3]) -> Option<[f64; 3]> {
        let mut d = [0.0; 3];
        for k in 0..3 {
            let (x, t) = two_sum(b[k], -a[k]);
            if t != 0.0 {
                return None;
            }
            d[k] = x;
        }
        Some(d)
    }

    /// The sign of the exact value: that of its largest part.
    pub fn sign(e: &[f64]) -> f64 {
        e.last().map_or(0.0, |x| x.signum() * (*x != 0.0) as u8 as f64)
    }

    /// Exact b − a, componentwise.
    pub fn diff(b: [f64; 3], a: [f64; 3]) -> [Vec<f64>; 3] {
        [0, 1, 2].map(|k| grow(&[b[k]], -a[k]))
    }

    /// The exact u · (v × w).
    pub fn triple(u: &[Vec<f64>; 3], v: &[Vec<f64>; 3], w: &[Vec<f64>; 3]) -> Vec<f64> {
        let c0 = sub(&mul(&v[1], &w[2]), &mul(&v[2], &w[1]));
        let c1 = sub(&mul(&v[2], &w[0]), &mul(&v[0], &w[2]));
        let c2 = sub(&mul(&v[0], &w[1]), &mul(&v[1], &w[0]));
        add(&add(&mul(&u[0], &c0), &mul(&u[1], &c1)), &mul(&u[2], &c2))
    }
}

const EPSILON: f64 = f64::EPSILON / 2.0;

/// The exact sign of orient(a, b, c, d): a float filter, exact arithmetic when it is unsure.
pub fn orient_sign(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> f64 {
    let (u, v, w) = (sub(b, a), sub(c, a), sub(d, a));
    let det = dot(u, cross(v, w));
    let ab = |x: [f64; 3]| x.map(f64::abs);
    let (ua, va, wa) = (ab(u), ab(v), ab(w));
    let perm = ua[0] * (va[1] * wa[2] + va[2] * wa[1]) + ua[1] * (va[2] * wa[0] + va[0] * wa[2]) + ua[2] * (va[0] * wa[1] + va[1] * wa[0]);
    if det.abs() > 16.0 * EPSILON * perm {
        return det.signum();
    }
    if let (Some(u), Some(v), Some(w)) = (exact::exact_diff(b, a), exact::exact_diff(c, a), exact::exact_diff(d, a)) {
        return exact::triple_sign_f(u, v, w);
    }
    exact::sign(&exact::triple(&exact::diff(b, a), &exact::diff(c, a), &exact::diff(d, a)))
}

/// The exact sign of [`insphere`]: positive when e is strictly inside the circumsphere of
/// the positively oriented tetrahedron abcd.
pub fn insphere_sign(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], e: [f64; 3]) -> f64 {
    let (det, perm) = insphere_f(a, b, c, d, e);
    if det.abs() > 48.0 * EPSILON * perm {
        return det.signum();
    }
    if let (Some(ra), Some(rb), Some(rc), Some(rd)) = (exact::exact_diff(a, e), exact::exact_diff(b, e), exact::exact_diff(c, e), exact::exact_diff(d, e)) {
        return -exact::insphere_sign_f([ra, rb, rc, rd]);
    }
    let rows = [a, b, c, d].map(|p| {
        let q = exact::diff(p, e);
        let l = exact::add(&exact::add(&exact::mul(&q[0], &q[0]), &exact::mul(&q[1], &q[1])), &exact::mul(&q[2], &q[2]));
        (q, l)
    });
    let t = |i: usize, j: usize, k: usize| exact::triple(&rows[i].0, &rows[j].0, &rows[k].0);
    let s1 = exact::sub(&exact::mul(&rows[1].1, &t(0, 2, 3)), &exact::mul(&rows[0].1, &t(1, 2, 3)));
    let s2 = exact::sub(&exact::mul(&rows[3].1, &t(0, 1, 2)), &exact::mul(&rows[2].1, &t(0, 1, 3)));
    -exact::sign(&exact::add(&s1, &s2))
}

/// The circumcentre of a tetrahedron (None when it is flat).
pub fn circumcenter(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Option<[f64; 3]> {
    let (u, v, w) = (sub(b, a), sub(c, a), sub(d, a));
    let det = 2.0 * dot(u, cross(v, w));
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (uu, vv, ww) = (dot(u, u), dot(v, v), dot(w, w));
    let (vw, wu, uv) = (cross(v, w), cross(w, u), cross(u, v));
    Some([0, 1, 2].map(|k| a[k] + (uu * vw[k] + vv * wu[k] + ww * uv[k]) / det))
}

/// Positive when e, exactly in the plane of abc, is strictly inside the circumcircle of abc:
/// the sphere through abc and any point off the plane cuts the plane in that circle.
fn incircle3(a: [f64; 3], b: [f64; 3], c: [f64; 3], e: [f64; 3]) -> f64 {
    let n = cross(sub(b, a), sub(c, a));
    let scale = dot(sub(b, a), sub(b, a)).sqrt().max(dot(sub(c, a), sub(c, a)).sqrt());
    let len = dot(n, n).sqrt();
    if len == 0.0 || !len.is_finite() {
        return -1.0;
    }
    let off = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0 + n[k] / len * scale);
    match orient_sign(a, b, c, off) {
        o if o > 0.0 => insphere_sign(a, b, c, off, e),
        o if o < 0.0 => insphere_sign(b, a, c, off, e),
        _ => -1.0,
    }
}

struct Builder {
    q: Vec<[f64; 3]>,
    t: Vec<[usize; 4]>,
    nb: Vec<[usize; 4]>,
    alive: Vec<bool>,
    free: Vec<usize>,
    /// 1 for a tetrahedron in the current cavity (2 while the cavity is being trimmed)
    mark: Vec<u8>,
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

    /// The exact sign of the orientation.
    fn orient_of(&self, t: [usize; 4]) -> f64 {
        orient_sign(self.pt(t[0]), self.pt(t[1]), self.pt(t[2]), self.pt(t[3]))
    }

    fn conflict(&self, k: usize, v: usize) -> bool {
        let e = self.pt(v);
        match self.ghost_slot(k) {
            None => {
                let [a, b, c, d] = self.t[k];
                insphere_sign(self.pt(a), self.pt(b), self.pt(c), self.pt(d), e) > 0.0
            }
            Some(j) => {
                let o = self.orient_of(self.with(k, j, v));
                if o != 0.0 {
                    return o > 0.0;
                }
                let f: Vec<[f64; 3]> = self.t[k].iter().filter(|&&x| x != NONE).map(|&x| self.pt(x)).collect();
                incircle3(f[0], f[1], f[2], e) > 0.0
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
            self.mark.push(0);
            self.t.len() - 1
        }
    }

    /// Pair up the faces of the given tetrahedra that are not linked yet.
    fn link(&mut self, ids: &[usize]) {
        let mut faces: Vec<([usize; 3], usize, usize)> = Vec::with_capacity(4 * ids.len());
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
                faces.push((f, k, i));
            }
        }
        faces.sort_unstable();
        let mut j = 0;
        while j + 1 < faces.len() {
            if faces[j].0 == faces[j + 1].0 {
                let ((_, k, i), (_, k2, i2)) = (faces[j], faces[j + 1]);
                self.nb[k][i] = k2;
                self.nb[k2][i2] = k;
                j += 2;
            } else {
                j += 1;
            }
        }
    }

    /// Whether ghost k's hull face has v strictly on its outer side.
    fn sees(&self, k: usize, v: usize) -> bool {
        self.ghost_slot(k).is_some_and(|j| self.orient_of(self.with(k, j, v)) > 0.0)
    }

    /// Whether the finite tetrahedron k holds v (on its boundary counts).
    fn holds(&self, k: usize, v: usize) -> bool {
        (0..4).all(|i| self.orient_of(self.with(k, i, v)) >= 0.0)
    }

    /// Where the cavity of v starts: the tetrahedron that holds v, or, for v outside the
    /// hull, a ghost whose face v sees strictly. Either way the new tetrahedra round it are
    /// not flat, which a start that merely conflicts with v does not promise.
    fn find(&self, v: usize, start: usize) -> Option<usize> {
        let mut k = start;
        let mut seed = v as u64 * 2654435761 + 1;
        'walk: for _ in 0..4 * self.t.len() + 16 {
            if !self.alive[k] {
                break;
            }
            if let Some(j) = self.ghost_slot(k) {
                if self.sees(k, v) {
                    return Some(k);
                }
                // into the hull through this ghost's face
                k = self.nb[k][j];
                if k == NONE || self.ghost_slot(k).is_some() {
                    break;
                }
                continue;
            }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let off = (seed >> 33) as usize;
            for s in 0..4 {
                let i = (s + off) % 4;
                let mut t = self.t[k];
                t[i] = v;
                if self.orient_of(t) < 0.0 {
                    k = self.nb[k][i];
                    continue 'walk;
                }
            }
            // v is in k; it conflicts unless it repeats a corner
            return self.conflict(k, v).then_some(k);
        }
        (0..self.t.len()).find(|&k| self.alive[k] && if self.ghost_slot(k).is_some() { self.sees(k, v) } else { self.holds(k, v) && self.conflict(k, v) })
    }

    fn insert(&mut self, v: usize, start: usize) -> Option<usize> {
        let c = self.find(v, start)?;
        let mut cav = vec![c];
        self.mark[c] = 1;
        let mut i = 0;
        while i < cav.len() {
            let k = cav[i];
            i += 1;
            for f in 0..4 {
                let n = self.nb[k][f];
                if n != NONE && self.mark[n] == 0 && self.conflict(n, v) {
                    self.mark[n] = 1;
                    cav.push(n);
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
                        let outer = n == NONE || self.mark[n] == 0;
                        let t = self.with(k, f, v);
                        outer && !t.contains(&NONE) && self.orient_of(t) <= 0.0
                    })
            });
            let Some(k) = bad else { break };
            for &x in &cav {
                self.mark[x] = 2;
            }
            self.mark[k] = 0;
            let old = std::mem::replace(&mut cav, vec![c]);
            self.mark[c] = 1;
            let mut i = 0;
            while i < cav.len() {
                let k = cav[i];
                i += 1;
                for n in self.nb[k] {
                    if n != NONE && self.mark[n] == 2 {
                        self.mark[n] = 1;
                        cav.push(n);
                    }
                }
            }
            for x in old {
                if self.mark[x] == 2 {
                    self.mark[x] = 0;
                }
            }
        }
        // the new tetrahedra on the cavity's boundary faces, with their outside neighbours
        let mut boundary = Vec::new();
        for &k in &cav {
            for f in 0..4 {
                let n = self.nb[k][f];
                if n == NONE || self.mark[n] == 0 {
                    let back = if n == NONE { NONE } else { (0..4).find(|&g| self.nb[n][g] == k).unwrap_or(NONE) };
                    boundary.push((self.with(k, f, v), f, n, back));
                }
            }
        }
        for &k in &cav {
            self.alive[k] = false;
            self.mark[k] = 0;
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

/// The Delaunay tetrahedralization of the points, or an error when they are all in one plane.
/// A repeated point is left out and listed in [`Tet3::skipped`].
pub fn tetrahedralize(pts: &[[f64; 3]]) -> Result<Tet3, String> {
    let n = pts.len();
    if n < 4 {
        return Err("a 3-D triangulation needs at least four points".into());
    }
    // scale by a power of two (exact, so the predicates decide for the points as given)
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for d in 0..3 {
            lo[d] = lo[d].min(p[d]);
            hi[d] = hi[d].max(p[d]);
        }
    }
    let s = (0..3).map(|d| hi[d] - lo[d]).fold(0.0, f64::max);
    let big = (0..3).map(|d| lo[d].abs().max(hi[d].abs())).fold(0.0, f64::max);
    if !(s > 0.0 && s.is_finite() && big.is_finite()) {
        return Err("the points must be finite and not all equal".into());
    }
    let f = 2f64.powi(-(big.log2().ceil() as i32));
    let q: Vec<[f64; 3]> = pts.iter().map(|p| p.map(|x| x * f)).collect();
    // the spread of the points in the scaled coordinates, for the flatness tests
    let sr = s * f;
    // a first tetrahedron that is not flat
    let d2 = |a: [f64; 3], b: [f64; 3]| dot(sub(a, b), sub(a, b));
    let i0 = 0;
    let i1 = (0..n).max_by(|&a, &b| d2(q[a], q[i0]).total_cmp(&d2(q[b], q[i0]))).unwrap_or(0);
    let line = |p: [f64; 3]| {
        let c = cross(sub(q[i1], q[i0]), sub(p, q[i0]));
        dot(c, c)
    };
    let i2 = (0..n).max_by(|&a, &b| line(q[a]).total_cmp(&line(q[b]))).unwrap_or(0);
    if line(q[i2]) <= 1e-20 * sr.powi(4) {
        return Err("the points are all on a line".into());
    }
    let vol = |p: [f64; 3]| orient(q[i0], q[i1], q[i2], p).abs();
    let i3 = (0..n).max_by(|&a, &b| vol(q[a]).total_cmp(&vol(q[b]))).unwrap_or(0);
    if vol(q[i3]) <= 1e-12 * sr.powi(3) {
        return Err("the points are all in one plane: use a 2-D triangulation".into());
    }
    let first = if orient(q[i0], q[i1], q[i2], q[i3]) > 0.0 { [i0, i1, i2, i3] } else { [i0, i2, i1, i3] };
    let mut b = Builder { q, t: Vec::new(), nb: Vec::new(), alive: Vec::new(), free: Vec::new(), mark: Vec::new() };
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
    // repeated points: only the first of each is inserted
    let mut sorted: Vec<usize> = (0..n).collect();
    sorted.sort_by(|&a, &b| pts[a].partial_cmp(&pts[b]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
    let mut repeat = vec![false; n];
    let mut g = 0;
    while g < n {
        let mut h = g + 1;
        while h < n && pts[sorted[h]] == pts[sorted[g]] {
            h += 1;
        }
        // keep a corner of the first tetrahedron if the group holds one, else the first index
        let keep = sorted[g..h].iter().copied().find(|i| first.contains(i)).unwrap_or(sorted[g]);
        for &i in &sorted[g..h] {
            repeat[i] = i != keep;
        }
        g = h;
    }
    let mut order: Vec<usize> = (0..n).filter(|&i| !first.contains(&i) && !repeat[i]).collect();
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
    order.sort_by_key(|&i| cell([0, 1, 2].map(|d| (pts[i][d] - lo[d]) / s)));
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
    let mut used = vec![false; n];
    for t in &t {
        for &v in t {
            used[v] = true;
        }
    }
    let skipped = (0..n).filter(|&i| !used[i]).collect();
    Ok(Tet3 { p: pts.to_vec(), t, nb, hull, skipped })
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
                // beyond a hull face: the hull is convex, so q is outside unless rounding
                if m < -1e-9 {
                    return None;
                }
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

    /// Exactly valid and locally Delaunay: positive corners, matched neighbours, and no
    /// neighbour's far corner strictly inside a circumsphere.
    fn exact_check(m: &Tet3) {
        for (k, t) in m.t.iter().enumerate() {
            let [a, b, c, d] = t.map(|i| m.p[i]);
            assert!(orient_sign(a, b, c, d) > 0.0, "tetrahedron {k} is flat or inverted");
            for (i, &n) in m.nb[k].iter().enumerate() {
                if n == NONE {
                    continue;
                }
                let j = m.nb[n].iter().position(|&x| x == k).expect("neighbours agree");
                let mut shared: Vec<usize> = t.iter().enumerate().filter(|&(x, _)| x != i).map(|(_, &v)| v).collect();
                let mut other: Vec<usize> = m.t[n].iter().enumerate().filter(|&(x, _)| x != j).map(|(_, &v)| v).collect();
                shared.sort_unstable();
                other.sort_unstable();
                assert_eq!(shared, other, "tetrahedra {k} and {n} share a face");
                assert!(insphere_sign(a, b, c, d, m.p[m.t[n][j]]) <= 0.0, "not Delaunay across {k}–{n}");
            }
        }
        let faces: usize = m.nb.iter().map(|nb| nb.iter().filter(|&&n| n == NONE).count()).sum();
        assert_eq!(faces, m.hull.len());
    }

    #[test]
    fn exact_predicates_decide_degenerate_cases() {
        // five cospherical points (cube corners) and four coplanar ones
        let (a, b, c, d) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(insphere_sign(a, b, c, d, [1.0, 1.0, 1.0]), 0.0);
        assert_eq!(orient_sign(a, b, c, [0.3, 0.7, 0.0]), 0.0);
        // a point 1e-17 above the plane
        let tiny = [0.1, 0.1, 1e-17];
        assert!(orient_sign(a, b, c, tiny) > 0.0);
        // nearly cospherical with differences that are not exact floats
        let e = [1.0 + 1e-16 * 3.0, 1.0 / 3.0 + 1.0, 0.1];
        let s = insphere_sign([0.1, 0.2, 0.3], [1.1, 0.2, 0.3], [0.1, 1.2, 0.3], [0.1, 0.2, 1.3], e);
        assert!(s == 1.0 || s == -1.0 || s == 0.0);
        let c = circumcenter([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]).unwrap();
        assert!(c.iter().all(|&x| (x - 1.0).abs() < 1e-15));
    }

    #[test]
    fn hard_inputs_stay_valid() {
        let mut seed: u64 = 11;
        let mut r = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        // a grid of non-dyadic coordinates, whose cospherical tests need exact arithmetic
        let mut grid = Vec::new();
        for i in 0..7 {
            for j in 0..7 {
                for k in 0..7 {
                    grid.push([i as f64 / 6.0, j as f64 / 6.0 * 3.7, k as f64 / 6.0 + 0.1]);
                }
            }
        }
        let m = tetrahedralize(&grid).unwrap();
        exact_check(&m);
        let vol: f64 = m.t.iter().map(|t| orient(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]]) / 6.0).sum();
        assert!((vol - 3.7).abs() < 1e-12);
        // a thin slab, a cloud far from the origin, and points on a few planes
        let slab: Vec<[f64; 3]> = (0..400).map(|_| [r() * 1e3, r() * 1e3, r() * 1e-3]).collect();
        exact_check(&tetrahedralize(&slab).unwrap());
        let far: Vec<[f64; 3]> = (0..300).map(|_| [1e6 + r(), 2e6 + r(), -3e6 + r()]).collect();
        exact_check(&tetrahedralize(&far).unwrap());
        let layers: Vec<[f64; 3]> = (0..300).map(|_| [r(), r(), (r() * 4.0).floor() / 4.0]).collect();
        exact_check(&tetrahedralize(&layers).unwrap());
        // repeated points are left out and listed
        let mut dup: Vec<[f64; 3]> = (0..50).map(|_| [r(), r(), r()]).collect();
        dup.extend([dup[3], dup[7], dup[3]]);
        let m = tetrahedralize(&dup).unwrap();
        exact_check(&m);
        assert_eq!(m.skipped, vec![50, 51, 52]);
    }

}

