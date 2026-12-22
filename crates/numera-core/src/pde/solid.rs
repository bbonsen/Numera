//! 3-D geometries and tetrahedral meshes.
//!
//! The solids are MATLAB's `multicuboid(W, D, H)`, `multicylinder(R, H)` and
//! `multisphere(R)` (one cell each): a block centred on the z axis with 0 ≤ z ≤ H, a
//! cylinder of radius R on 0 ≤ z ≤ H and a ball about the origin. Their meshes are built
//! from structured pieces, which keeps every tetrahedron well shaped without a general 3-D
//! mesher:
//!
//! - the block is a grid of boxes, each cut into six tetrahedra around its main diagonal
//!   (Kuhn's subdivision; neighbours agree on the shared diagonals);
//! - the cylinder extrudes a triangular mesh of the disk (the 2-D mesher) in layers, each
//!   prism cut into three tetrahedra by the global vertex order, so that neighbouring prisms
//!   cut their shared side the same way;
//! - the ball maps the Kuhn mesh of a cube onto it: the inner half stays a cube, the outer
//!   half blends along rays from that cube to the sphere, so the boundary nodes lie on the
//!   sphere and the cells near the cube's corners stay reasonably shaped.
//!
//! Boundary triangles carry the number of the face they lie on: block 1 bottom (z = 0),
//! 2 top, 3 front (y = −D/2), 4 right (x = W/2), 5 back (y = D/2), 6 left (x = −W/2);
//! cylinder 1 bottom, 2 top, 3 side; ball 1.

use super::geom::{decsg, Shape};
use super::mesh;
use crate::error::{Error, Result};
use std::collections::HashMap;

pub type P3 = [f64; 3];

#[derive(Clone, Debug, PartialEq)]
pub enum Solid {
    Block { w: f64, d: f64, h: f64 },
    Cylinder { r: f64, h: f64 },
    Sphere { r: f64 },
    /// a closed triangulated surface (`importGeometry` of an STL file), meshed by the
    /// general Delaunay mesher
    Surface(std::rc::Rc<super::surface::TriSurface>),
}

impl Solid {
    pub fn faces(&self) -> usize {
        match self {
            Solid::Block { .. } => 6,
            Solid::Cylinder { .. } => 3,
            Solid::Sphere { .. } => 1,
            Solid::Surface(s) => s.nfaces,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Solid::Block { .. } => "block",
            Solid::Cylinder { .. } => "cylinder",
            Solid::Sphere { .. } => "sphere",
            Solid::Surface(_) => "imported surface",
        }
    }
    /// Edges and vertices as MATLAB counts them for one cell.
    pub fn edges_vertices(&self) -> (usize, usize) {
        match self {
            Solid::Block { .. } => (12, 8),
            Solid::Cylinder { .. } => (2, 2),
            Solid::Sphere { .. } => (0, 0),
            Solid::Surface(s) => s.edges_vertices(),
        }
    }
    /// The bounding box (min, max).
    pub fn extent(&self) -> (P3, P3) {
        if let Solid::Surface(s) = self {
            return s.extent();
        }
        match *self {
            Solid::Block { w, d, h } => ([-w / 2.0, -d / 2.0, 0.0], [w / 2.0, d / 2.0, h]),
            Solid::Cylinder { r, h } => ([-r, -r, 0.0], [r, r, h]),
            Solid::Sphere { r } => ([-r, -r, -r], [r, r, r]),
            Solid::Surface(_) => unreachable!("handled above"),
        }
    }
    /// The face (1-based) a boundary triangle with this centroid lies on.
    fn face_of(&self, c: P3) -> usize {
        if let Solid::Surface(s) = self {
            return s.face_at(c);
        }
        match *self {
            Solid::Block { w, d, h } => {
                let dist = [c[2].abs(), (c[2] - h).abs(), (c[1] + d / 2.0).abs(), (c[0] - w / 2.0).abs(), (c[1] - d / 2.0).abs(), (c[0] + w / 2.0).abs()];
                1 + (0..6).min_by(|&i, &j| dist[i].total_cmp(&dist[j])).unwrap_or(0)
            }
            Solid::Cylinder { r, h } => {
                let tol = 1e-9 * h.max(r);
                if c[2].abs() < tol {
                    1
                } else if (c[2] - h).abs() < tol {
                    2
                } else {
                    3
                }
            }
            Solid::Sphere { .. } => 1,
            Solid::Surface(_) => unreachable!("handled above"),
        }
    }
}

/// A mesh of linear tetrahedra, or quadratic ones when `mid` holds their midside nodes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TetMesh {
    pub p: Vec<P3>,
    /// Tetrahedra by node, positively oriented.
    pub t: Vec<[usize; 4]>,
    /// Boundary triangles (outward by the right-hand rule) and their face (1-based).
    pub tri: Vec<([usize; 3], usize)>,
    pub hmax: f64,
    /// Quadratic meshes: the midside nodes of each tetrahedron, on its edges
    /// (0,1), (1,2), (0,2), (0,3), (1,3), (2,3) — MATLAB's order for nodes 5–10 — and of
    /// each boundary triangle, on (0,1), (1,2), (2,0). Empty for linear meshes.
    pub mid: Vec<[usize; 6]>,
    pub tri_mid: Vec<[usize; 3]>,
}

/// The edges of a tetrahedron in the order of its midside nodes.
pub const TET_EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (0, 2), (0, 3), (1, 3), (2, 3)];

pub fn volume(a: P3, b: P3, c: P3, d: P3) -> f64 {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
    (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])) / 6.0
}

impl TetMesh {
    pub fn volume(&self, e: usize) -> f64 {
        let [a, b, c, d] = self.t[e];
        volume(self.p[a], self.p[b], self.p[c], self.p[d])
    }
    pub fn order(&self) -> usize {
        if self.mid.is_empty() { 1 } else { 2 }
    }
    /// The nodes of element e: 4 corners, then 6 midside nodes when quadratic.
    pub fn element(&self, e: usize) -> Vec<usize> {
        let mut v = self.t[e].to_vec();
        if let Some(m) = self.mid.get(e) {
            v.extend_from_slice(m);
        }
        v
    }
    /// The nodes of boundary triangle k: 3 corners, then 3 midside nodes when quadratic.
    pub fn tri_nodes(&self, k: usize) -> Vec<usize> {
        let mut v = self.tri[k].0.to_vec();
        if let Some(m) = self.tri_mid.get(k) {
            v.extend_from_slice(m);
        }
        v
    }
    /// The corner nodes (all nodes of a linear mesh; quadratic meshes number them first).
    pub fn corners(&self) -> usize {
        if self.mid.is_empty() {
            self.p.len()
        } else {
            self.t.iter().flatten().copied().max().map_or(0, |m| m + 1)
        }
    }
    /// The quadratic version: a node at the middle of every edge; `snap(point, face)` moves
    /// midside nodes of boundary edges onto a curved face.
    pub fn quadratic(&self, snap: impl Fn(P3, usize) -> P3) -> TetMesh {
        if !self.mid.is_empty() {
            return self.clone();
        }
        let mut p = self.p.clone();
        let mut at: HashMap<(usize, usize), usize> = HashMap::new();
        let mut node = |a: usize, b: usize, p: &mut Vec<P3>| -> usize {
            *at.entry((a.min(b), a.max(b))).or_insert_with(|| {
                p.push([0, 1, 2].map(|k| (self.p[a][k] + self.p[b][k]) / 2.0));
                p.len() - 1
            })
        };
        let mid: Vec<[usize; 6]> = self.t.iter().map(|t| TET_EDGES.map(|(i, j)| node(t[i], t[j], &mut p))).collect();
        let tri_mid: Vec<[usize; 3]> = self.tri.iter().map(|(t, _)| [(0, 1), (1, 2), (2, 0)].map(|(i, j)| node(t[i], t[j], &mut p))).collect();
        for (k, (_, f)) in self.tri.iter().enumerate() {
            for &m in &tri_mid[k] {
                p[m] = snap(p[m], *f);
            }
        }
        TetMesh { p, t: self.t.clone(), tri: self.tri.clone(), hmax: self.hmax, mid, tri_mid }
    }
}

impl Solid {
    /// Moves a point of a curved face onto it (planar faces: unchanged).
    pub fn snap(&self, q: P3, face: usize) -> P3 {
        match *self {
            Solid::Sphere { r } => {
                let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
                if l > 0.0 { q.map(|x| x * r / l) } else { q }
            }
            Solid::Cylinder { r, .. } if face == 3 => {
                let l = q[0].hypot(q[1]);
                if l > 0.0 { [q[0] * r / l, q[1] * r / l, q[2]] } else { q }
            }
            _ => q,
        }
    }
}

/// The six Kuhn tetrahedra of the unit box: paths from corner 0 to corner 7 along the axes.
/// The ball's mesh keeps a cube of half-width KAPPA·R/2 inside (see `generate`).
const KAPPA: f64 = 0.8;

const KUHN: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];

/// Kuhn tetrahedra on an (nx+1)×(ny+1)×(nz+1) grid of points given by `at(i, j, k)`.
/// With `mirror` (n even), each octant is reflected so that the path starts at the corner
/// of the box nearest the centre: every tetrahedron then has a vertex inside the outer
/// layer of boxes, and reflected neighbours still agree on their shared faces.
fn kuhn(n: [usize; 3], mirror: bool, at: impl Fn(usize, usize, usize) -> P3) -> (Vec<P3>, Vec<[usize; 4]>) {
    let id = |i: usize, j: usize, k: usize| i + (n[0] + 1) * (j + (n[1] + 1) * k);
    let mut p = Vec::with_capacity((n[0] + 1) * (n[1] + 1) * (n[2] + 1));
    for k in 0..=n[2] {
        for j in 0..=n[1] {
            for i in 0..=n[0] {
                p.push(at(i, j, k));
            }
        }
    }
    let mut t = Vec::with_capacity(6 * n[0] * n[1] * n[2]);
    for k in 0..n[2] {
        for j in 0..n[1] {
            for i in 0..n[0] {
                let cell = [i, j, k];
                // per axis: the start index and the step (−1 in a mirrored lower half)
                let down: [bool; 3] = std::array::from_fn(|a| mirror && 2 * cell[a] < n[a]);
                let first: [usize; 3] = std::array::from_fn(|a| if down[a] { cell[a] + 1 } else { cell[a] });
                for path in KUHN {
                    let mut c = first;
                    let mut tet = [id(c[0], c[1], c[2]); 4];
                    for (s, &ax) in path.iter().enumerate() {
                        if down[ax] {
                            c[ax] -= 1;
                        } else {
                            c[ax] += 1;
                        }
                        tet[s + 1] = id(c[0], c[1], c[2]);
                    }
                    t.push(tet);
                }
            }
        }
    }
    (p, t)
}

/// Orient every tetrahedron positively and find the boundary triangles with their faces.
fn finish(solid: &Solid, p: Vec<P3>, t: Vec<[usize; 4]>, hmax: f64) -> Result<TetMesh> {
    finish_with(p, t, hmax, |c| solid.face_of(c))
}

/// As `finish`, with the face of a boundary triangle given by its centroid.
pub fn finish_with(p: Vec<P3>, mut t: Vec<[usize; 4]>, hmax: f64, face_of: impl Fn(P3) -> usize) -> Result<TetMesh> {
    for tet in t.iter_mut() {
        let v = volume(p[tet[0]], p[tet[1]], p[tet[2]], p[tet[3]]);
        if v < 0.0 {
            tet.swap(2, 3);
        } else if v == 0.0 {
            return Err(Error::msg("generateMesh: a flat tetrahedron (internal error)"));
        }
    }
    // faces opposite each vertex, outward for a positive tetrahedron
    let mut count: HashMap<[usize; 3], (usize, [usize; 3])> = HashMap::new();
    for tet in &t {
        let [a, b, c, d] = *tet;
        for f in [[b, c, d], [a, d, c], [a, b, d], [a, c, b]] {
            let mut key = f;
            key.sort_unstable();
            count.entry(key).and_modify(|e| e.0 += 1).or_insert((1, f));
        }
    }
    let mut tri: Vec<([usize; 3], usize)> = count
        .into_values()
        .filter(|e| e.0 == 1)
        .map(|(_, f)| {
            let c = [0, 1, 2].map(|k| (p[f[0]][k] + p[f[1]][k] + p[f[2]][k]) / 3.0);
            (f, face_of(c))
        })
        .collect();
    tri.sort_unstable();
    Ok(TetMesh { p, t, tri, hmax, mid: vec![], tri_mid: vec![] })
}

/// A tetrahedral mesh of the solid with edges of about `hmax` or less.
pub fn generate(solid: &Solid, hmax: f64) -> Result<TetMesh> {
    if hmax.is_nan() || hmax <= 0.0 || hmax.is_infinite() {
        return Err(Error::msg("generateMesh: Hmax must be a positive number"));
    }
    let cells = |len: f64| -> Result<usize> {
        let n = (len / hmax).ceil().max(1.0);
        if n > 400.0 {
            return Err(Error::msg(format!("generateMesh: Hmax {hmax} is too small for this solid ({n} cells along one side)")).hint("a 3-D mesh grows with (size/Hmax)³"));
        }
        Ok(n as usize)
    };
    if let Solid::Surface(s) = solid {
        return super::mesh3::mesh_surface(s, hmax);
    }
    match *solid {
        Solid::Surface(_) => unreachable!("handled above"),
        Solid::Block { w, d, h } => {
            let n = [cells(w)?, cells(d)?, cells(h)?];
            let (p, t) = kuhn(n, false, |i, j, k| [-w / 2.0 + w * i as f64 / n[0] as f64, -d / 2.0 + d * j as f64 / n[1] as f64, h * k as f64 / n[2] as f64]);
            finish(solid, p, t, hmax)
        }
        Solid::Cylinder { r, h } => {
            let disk = decsg(&[Shape::Ellipse { c: (0.0, 0.0), a: r, b: r, rot: 0.0 }], None, &[])?;
            let m2 = mesh::generate(&disk, hmax)?;
            let nz = cells(h)?;
            let np2 = m2.nv;
            let mut p = Vec::with_capacity(np2 * (nz + 1));
            for k in 0..=nz {
                let z = h * k as f64 / nz as f64;
                p.extend(m2.p[..np2].iter().map(|q| [q.0, q.1, z]));
            }
            let mut t = Vec::with_capacity(3 * m2.t.len() * nz);
            for k in 0..nz {
                for tri in &m2.t {
                    let mut s = *tri;
                    s.sort_unstable();
                    let [a, b, c] = s;
                    let lo = |v: usize| v + k * np2;
                    let hi = |v: usize| v + (k + 1) * np2;
                    // each side quad is cut from the bottom of its lower-numbered vertex
                    t.push([lo(a), lo(b), lo(c), hi(c)]);
                    t.push([lo(a), lo(b), hi(b), hi(c)]);
                    t.push([lo(a), hi(a), hi(b), hi(c)]);
                }
            }
            finish(solid, p, t, hmax)
        }
        Solid::Sphere { r } => {
            // an even number of cells across, so the centre is a node
            let n = (cells(2.0 * r)? + 1) & !1;
            let (p, t) = kuhn([n, n, n], true, |i, j, k| {
                let q = [i, j, k].map(|v| -1.0 + 2.0 * v as f64 / n as f64);
                // q = s·e with ‖e‖∞ = 1: the inner half of the cube stays a (smaller) cube, the
                // outer half blends along each ray from that cube to the sphere
                let s = q.iter().fold(0.0f64, |a, &b| a.max(b.abs()));
                if s <= 0.5 {
                    return q.map(|v| KAPPA * r * v);
                }
                let e = q.map(|v| v / s);
                let ne = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
                let tau = 2.0 * s - 1.0;
                e.map(|v| r * ((1.0 - tau) * KAPPA * v / 2.0 + tau * v / ne))
            });
            finish(solid, p, t, hmax)
        }
    }
}

/// The smallest dihedral-angle measure of quality used in tests: the ratio of 3√3·inradius
/// to circumradius-free size, here 12·V / (√2·(longest edge)³) — 1 for the regular tetrahedron.
pub fn min_quality(m: &TetMesh) -> f64 {
    let mut best = f64::INFINITY;
    for (e, tet) in m.t.iter().enumerate() {
        let mut l: f64 = 0.0;
        for i in 0..4 {
            for j in i + 1..4 {
                let (a, b) = (m.p[tet[i]], m.p[tet[j]]);
                l = l.max(((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt());
            }
        }
        best = best.min(12.0 * m.volume(e) / (std::f64::consts::SQRT_2 * l.powi(3)));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(m: &TetMesh) -> f64 {
        (0..m.t.len()).map(|e| m.volume(e)).sum()
    }
    fn face_area(m: &TetMesh, f: usize) -> f64 {
        m.tri
            .iter()
            .filter(|t| t.1 == f)
            .map(|(t, _)| {
                let (a, b, c) = (m.p[t[0]], m.p[t[1]], m.p[t[2]]);
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
            })
            .sum()
    }

    #[test]
    fn block_volume_faces_and_quality() {
        let m = generate(&Solid::Block { w: 2.0, d: 1.0, h: 0.5 }, 0.2).unwrap();
        assert!((total(&m) - 1.0).abs() < 1e-12);
        let want = [2.0, 2.0, 1.0, 0.5, 1.0, 0.5];
        for (f, w) in want.iter().enumerate() {
            assert!((face_area(&m, f + 1) - w).abs() < 1e-12, "face {} {}", f + 1, face_area(&m, f + 1));
        }
        assert!(min_quality(&m) > 0.1);
    }

    #[test]
    fn cylinder_and_ball_converge_to_their_volumes() {
        let mut errs = vec![];
        for h in [0.4, 0.2] {
            let m = generate(&Solid::Cylinder { r: 1.0, h: 2.0 }, h).unwrap();
            errs.push((total(&m) - 2.0 * std::f64::consts::PI).abs());
            assert!((face_area(&m, 1) - face_area(&m, 2)).abs() < 1e-12);
            assert!(min_quality(&m) > 0.05);
        }
        assert!(errs[1] < errs[0] / 3.0, "{errs:?}");
        let mut errs = vec![];
        for h in [0.5, 0.25] {
            let m = generate(&Solid::Sphere { r: 1.0 }, h).unwrap();
            errs.push((total(&m) - 4.0 / 3.0 * std::f64::consts::PI).abs());
            assert!(m.tri.iter().all(|(t, _)| t.iter().all(|&v| ((m.p[v][0].powi(2) + m.p[v][1].powi(2) + m.p[v][2].powi(2)).sqrt() - 1.0).abs() < 1e-12)));
            assert!(min_quality(&m) > 0.02, "{}", min_quality(&m));
        }
        assert!(errs[1] < errs[0] / 3.0, "{errs:?}");
    }
}
