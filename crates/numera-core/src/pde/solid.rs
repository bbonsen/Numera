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
    /// several blocks (stacked or nested cells)
    Blocks(std::rc::Rc<Blocks>),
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
            Solid::Blocks(b) => b.faces.len(),
            Solid::Surface(s) => s.nfaces,
        }
    }
    /// The number of cells.
    pub fn cells(&self) -> usize {
        match self {
            Solid::Blocks(b) => b.cells.len(),
            Solid::Surface(s) => s.cells(),
            _ => 1,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Solid::Block { .. } => "block",
            Solid::Cylinder { .. } => "cylinder",
            Solid::Sphere { .. } => "sphere",
            Solid::Blocks(_) => "blocks",
            Solid::Surface(_) => "imported surface",
        }
    }
    /// Edges and vertices as MATLAB counts them for one cell.
    pub fn edges_vertices(&self) -> (usize, usize) {
        match self {
            Solid::Block { .. } => (12, 8),
            Solid::Cylinder { .. } => (2, 2),
            Solid::Sphere { .. } => (0, 0),
            Solid::Blocks(b) => b.edges_vertices(),
            Solid::Surface(s) => s.edges_vertices(),
        }
    }
    /// The bounding box (min, max).
    pub fn extent(&self) -> (P3, P3) {
        if let Solid::Surface(s) = self {
            return s.extent();
        }
        if let Solid::Blocks(b) = self {
            return b.extent();
        }
        match *self {
            Solid::Block { w, d, h } => ([-w / 2.0, -d / 2.0, 0.0], [w / 2.0, d / 2.0, h]),
            Solid::Cylinder { r, h } => ([-r, -r, 0.0], [r, r, h]),
            Solid::Sphere { r } => ([-r, -r, -r], [r, r, r]),
            Solid::Surface(_) | Solid::Blocks(_) => unreachable!("handled above"),
        }
    }
    /// The face (1-based) a boundary triangle with this centroid lies on.
    fn face_of(&self, c: P3) -> usize {
        if let Solid::Surface(s) = self {
            return s.face_at(c);
        }
        if let Solid::Blocks(b) = self {
            return b.face_of(c);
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
            Solid::Surface(_) | Solid::Blocks(_) => unreachable!("handled above"),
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
    /// The cell (0-based) of each tetrahedron; empty when the geometry has one cell.
    pub cell: Vec<usize>,
}

impl TetMesh {
    /// The linear mesh under a quadratic one (its corner nodes come first).
    pub fn linear(&self) -> TetMesh {
        if self.mid.is_empty() {
            return self.clone();
        }
        let nc = self.corners();
        TetMesh { p: self.p[..nc].to_vec(), t: self.t.clone(), tri: self.tri.clone(), hmax: self.hmax, mid: vec![], tri_mid: vec![], cell: self.cell.clone() }
    }

    /// Refines a linear mesh where `marked`: longest-edge bisection (Rivara). The longest edge
    /// of every marked tetrahedron is split; a tetrahedron with a split edge is bisected at its
    /// own longest edge, which is then split too, until no edge has a node in its middle that a
    /// tetrahedron does not use (the mesh is conforming again). Children keep their parent's
    /// cell. New boundary nodes are moved onto curved faces of `solid` where that leaves every
    /// tetrahedron positive. Also returns the two ends of each new node's edge, in order.
    pub fn refine_marked(&self, solid: &Solid, marked: &[bool]) -> Result<(TetMesh, Vec<(usize, usize)>)> {
        use std::collections::HashSet;
        let key = |a: usize, b: usize| (a.min(b), a.max(b));
        let mut p = self.p.clone();
        let np0 = p.len();
        let mut t = self.t.clone();
        let mut cell = if self.cell.is_empty() { vec![0; t.len()] } else { self.cell.clone() };
        let len2 = |p: &[P3], a: usize, b: usize| (0..3).map(|k| (p[a][k] - p[b][k]).powi(2)).sum::<f64>();
        // the longest edge, ties broken by the vertex numbers (so neighbours agree)
        let longest = |p: &[P3], tet: &[usize; 4]| -> (usize, usize) {
            let mut best = (f64::NEG_INFINITY, (0, 0));
            for (i, j) in TET_EDGES {
                let e = key(tet[i], tet[j]);
                let l = len2(p, e.0, e.1);
                if l > best.0 || (l == best.0 && e < best.1) {
                    best = (l, e);
                }
            }
            best.1
        };
        let edges = |tet: &[usize; 4]| TET_EDGES.map(|(i, j)| key(tet[i], tet[j]));
        let mut pending: HashSet<(usize, usize)> = t.iter().zip(marked).filter(|(_, &m)| m).map(|(tet, _)| longest(&p, tet)).collect();
        let mut mid: HashMap<(usize, usize), usize> = HashMap::new();
        let mut parents = Vec::new();
        for _round in 0..200 {
            // closure: a tetrahedron with a pending edge splits its longest edge
            loop {
                let mut grew = false;
                for tet in &t {
                    if edges(tet).iter().any(|e| pending.contains(e)) {
                        let le = longest(&p, tet);
                        grew |= pending.insert(le);
                    }
                }
                if !grew {
                    break;
                }
            }
            if !t.iter().any(|tet| edges(tet).iter().any(|e| pending.contains(e))) {
                break;
            }
            let mut t2 = Vec::with_capacity(t.len() * 2);
            let mut c2 = Vec::with_capacity(t.len() * 2);
            for (tet, &c) in t.iter().zip(&cell) {
                if !edges(tet).iter().any(|e| pending.contains(e)) {
                    t2.push(*tet);
                    c2.push(c);
                    continue;
                }
                let (a, b) = longest(&p, tet);
                let m = *mid.entry((a, b)).or_insert_with(|| {
                    p.push([0, 1, 2].map(|k| (p[a][k] + p[b][k]) / 2.0));
                    parents.push((a, b));
                    p.len() - 1
                });
                // a corner moved to the middle of its own edge keeps the orientation
                t2.push(tet.map(|v| if v == a { m } else { v }));
                t2.push(tet.map(|v| if v == b { m } else { v }));
                c2.extend([c, c]);
            }
            t = t2;
            cell = c2;
            // still to split: edges with a node in the middle, and pending ones not split yet
            let mut next = HashSet::new();
            for tet in &t {
                for e in edges(tet) {
                    if mid.contains_key(&e) || pending.contains(&e) {
                        next.insert(e);
                    }
                }
            }
            pending = next;
            crate::interrupt::check()?;
        }
        if !pending.is_empty() && t.iter().any(|tet| edges(tet).iter().any(|e| pending.contains(e))) {
            return Err(Error::msg("adaptmesh: the 3-D refinement did not close (internal error)"));
        }
        let mut m = finish_with(p, t, self.hmax, |c| solid.face_of(c))?;
        // new nodes on curved faces move onto them, unless that inverts a tetrahedron
        let mut moved: HashMap<usize, P3> = HashMap::new();
        for (tri, f) in &m.tri {
            for &v in tri {
                if v >= np0 && !moved.contains_key(&v) {
                    let q = solid.snap(m.p[v], *f);
                    if q != m.p[v] {
                        moved.insert(v, m.p[v]);
                        m.p[v] = q;
                    }
                }
            }
        }
        if !moved.is_empty() {
            loop {
                let bad: Vec<usize> = m.t.iter().filter(|tet| volume(m.p[tet[0]], m.p[tet[1]], m.p[tet[2]], m.p[tet[3]]) <= 0.0).flat_map(|tet| tet.iter().copied().filter(|v| moved.contains_key(v)).collect::<Vec<_>>()).collect();
                if bad.is_empty() {
                    break;
                }
                for v in bad {
                    if let Some(q) = moved.remove(&v) {
                        m.p[v] = q;
                    }
                }
            }
        }
        // finish_with keeps the order of the tetrahedra, so the cells still match
        m.cell = if self.cell.is_empty() && cell.iter().all(|&c| c == 0) { vec![] } else { cell };
        Ok((m, parents))
    }

    /// The cell (0-based) of tetrahedron e.
    pub fn cell_of(&self, e: usize) -> usize {
        self.cell.get(e).copied().unwrap_or(0)
    }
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
        TetMesh { p, t: self.t.clone(), tri: self.tri.clone(), hmax: self.hmax, mid, tri_mid, cell: self.cell.clone() }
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
    Ok(TetMesh { p, t, tri, hmax, mid: vec![], tri_mid: vec![], cell: vec![] })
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
    if let Solid::Blocks(b) = solid {
        return b.mesh(hmax);
    }
    match *solid {
        Solid::Surface(_) | Solid::Blocks(_) => unreachable!("handled above"),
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

/// Several axis-aligned blocks (`multicuboid` with vectors, or "ZOffset"): stacked or nested
/// cells centred on the z axis. A cell owns the parts of its box that no smaller box covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Blocks {
    /// each cell's box (min, max), in the order given
    pub cells: Vec<(P3, P3)>,
    /// the faces: rectangles on the planes of the boxes, numbered cell by cell (bottom, top,
    /// front, right, back, left), a rectangle that repeats an earlier one only once
    pub faces: Vec<Rect>,
}

/// A rectangle in the plane coordinate `axis` = `at`, spanning `lo..hi` in the other two
/// coordinates (in increasing axis order).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub axis: usize,
    pub at: f64,
    pub lo: [f64; 2],
    pub hi: [f64; 2],
}

impl Rect {
    fn others(axis: usize) -> [usize; 2] {
        match axis {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        }
    }
    fn area(&self) -> f64 {
        (self.hi[0] - self.lo[0]) * (self.hi[1] - self.lo[1])
    }
    /// Whether the point lies on the rectangle (within tol).
    fn holds(&self, c: P3, tol: f64) -> bool {
        let o = Rect::others(self.axis);
        (c[self.axis] - self.at).abs() <= tol && (0..2).all(|k| c[o[k]] >= self.lo[k] - tol && c[o[k]] <= self.hi[k] + tol)
    }
}

impl Blocks {
    /// Boxes W×D×H centred on the z axis from z0: checks that every cell keeps some volume
    /// of its own and that the union is connected.
    pub fn new(boxes: &[(f64, f64, f64, f64)]) -> Result<Blocks> {
        let cells: Vec<(P3, P3)> = boxes.iter().map(|&(w, d, h, z0)| ([-w / 2.0, -d / 2.0, z0], [w / 2.0, d / 2.0, z0 + h])).collect();
        let mut faces: Vec<Rect> = Vec::new();
        for &(lo, hi) in &cells {
            let rects = [
                Rect { axis: 2, at: lo[2], lo: [lo[0], lo[1]], hi: [hi[0], hi[1]] },
                Rect { axis: 2, at: hi[2], lo: [lo[0], lo[1]], hi: [hi[0], hi[1]] },
                Rect { axis: 1, at: lo[1], lo: [lo[0], lo[2]], hi: [hi[0], hi[2]] },
                Rect { axis: 0, at: hi[0], lo: [lo[1], lo[2]], hi: [hi[1], hi[2]] },
                Rect { axis: 1, at: hi[1], lo: [lo[0], lo[2]], hi: [hi[0], hi[2]] },
                Rect { axis: 0, at: lo[0], lo: [lo[1], lo[2]], hi: [hi[1], hi[2]] },
            ];
            for r in rects {
                if !faces.contains(&r) {
                    faces.push(r);
                }
            }
        }
        let b = Blocks { cells, faces };
        let g = b.grid(f64::INFINITY);
        let owners = b.owners(&g);
        for k in 0..b.cells.len() {
            if !owners.contains(&Some(k)) {
                return Err(Error::msg(format!("multicuboid: cell {} lies inside the others and has no volume of its own", k + 1)));
            }
        }
        // connected: flood over grid boxes sharing a face
        let n = [g[0].len() - 1, g[1].len() - 1, g[2].len() - 1];
        let id = |i: usize, j: usize, k: usize| i + n[0] * (j + n[1] * k);
        let start = owners.iter().position(|o| o.is_some()).unwrap_or(0);
        let mut seen = vec![false; owners.len()];
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(c) = stack.pop() {
            let (i, j, k) = (c % n[0], (c / n[0]) % n[1], c / (n[0] * n[1]));
            let mut nb = Vec::new();
            if i > 0 { nb.push(id(i - 1, j, k)); }
            if i + 1 < n[0] { nb.push(id(i + 1, j, k)); }
            if j > 0 { nb.push(id(i, j - 1, k)); }
            if j + 1 < n[1] { nb.push(id(i, j + 1, k)); }
            if k > 0 { nb.push(id(i, j, k - 1)); }
            if k + 1 < n[2] { nb.push(id(i, j, k + 1)); }
            for q in nb {
                if !seen[q] && owners[q].is_some() {
                    seen[q] = true;
                    stack.push(q);
                }
            }
        }
        if owners.iter().zip(&seen).any(|(o, s)| o.is_some() && !s) {
            return Err(Error::msg("multicuboid: the cells do not touch: the geometry must be in one piece").hint("stack them with \"ZOffset\" so that each starts where another ends"));
        }
        Ok(b)
    }

    /// The grid lines per axis: every box side, each interval split into pieces of at most h.
    fn grid(&self, h: f64) -> [Vec<f64>; 3] {
        std::array::from_fn(|a| {
            let mut v: Vec<f64> = self.cells.iter().flat_map(|(lo, hi)| [lo[a], hi[a]]).collect();
            v.sort_by(f64::total_cmp);
            v.dedup_by(|x, y| (*x - *y).abs() <= 1e-12 * (1.0 + y.abs()));
            let mut out = vec![v[0]];
            for w in v.windows(2) {
                let m = if h.is_finite() { ((w[1] - w[0]) / h).ceil().max(1.0) as usize } else { 1 };
                for s in 1..=m {
                    out.push(w[0] + (w[1] - w[0]) * s as f64 / m as f64);
                }
            }
            out
        })
    }

    /// The cell owning each box of the grid (x fastest): the smallest cell containing it.
    fn owners(&self, g: &[Vec<f64>; 3]) -> Vec<Option<usize>> {
        let n = [g[0].len() - 1, g[1].len() - 1, g[2].len() - 1];
        let vol = |(lo, hi): &(P3, P3)| (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]);
        let mut out = Vec::with_capacity(n[0] * n[1] * n[2]);
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    let c = [(g[0][i] + g[0][i + 1]) / 2.0, (g[1][j] + g[1][j + 1]) / 2.0, (g[2][k] + g[2][k + 1]) / 2.0];
                    let mut best: Option<usize> = None;
                    for (q, cell) in self.cells.iter().enumerate() {
                        if (0..3).all(|a| c[a] > cell.0[a] && c[a] < cell.1[a]) && best.is_none_or(|b| vol(cell) < vol(&self.cells[b])) {
                            best = Some(q);
                        }
                    }
                    out.push(best);
                }
            }
        }
        out
    }

    pub fn extent(&self) -> (P3, P3) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for (a, b) in &self.cells {
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
        }
        (lo, hi)
    }

    /// The face of a point on a box side: the smallest rectangle holding it.
    fn face_of(&self, c: P3) -> usize {
        let (lo, hi) = self.extent();
        let tol = 1e-9 * (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        let mut best: Option<usize> = None;
        for (f, r) in self.faces.iter().enumerate() {
            if r.holds(c, tol) && best.is_none_or(|b| r.area() < self.faces[b].area()) {
                best = Some(f);
            }
        }
        best.map_or(0, |b| b + 1)
    }

    /// Edges and vertices, counted as the distinct sides and corners of the face rectangles.
    fn edges_vertices(&self) -> (usize, usize) {
        let key = |p: P3| p.map(|x| (x * 1e9).round() as i64);
        let mut verts = std::collections::HashSet::new();
        let mut edges = std::collections::HashSet::new();
        for r in &self.faces {
            let o = Rect::others(r.axis);
            let corner = |u: f64, v: f64| {
                let mut p = [0.0; 3];
                p[r.axis] = r.at;
                p[o[0]] = u;
                p[o[1]] = v;
                key(p)
            };
            let c = [corner(r.lo[0], r.lo[1]), corner(r.hi[0], r.lo[1]), corner(r.hi[0], r.hi[1]), corner(r.lo[0], r.hi[1])];
            for i in 0..4 {
                verts.insert(c[i]);
                let (a, b) = (c[i], c[(i + 1) % 4]);
                edges.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
        (edges.len(), verts.len())
    }

    /// The mesh: Kuhn tetrahedra on the common grid, each grid box in the cell that owns it.
    fn mesh(&self, hmax: f64) -> Result<TetMesh> {
        let g = self.grid(hmax);
        let n = [g[0].len() - 1, g[1].len() - 1, g[2].len() - 1];
        if n.iter().product::<usize>() > 400 * 400 * 400 {
            return Err(Error::msg(format!("generateMesh: Hmax {hmax} is too small for this solid")).hint("a 3-D mesh grows with (size/Hmax)³"));
        }
        let owners = self.owners(&g);
        let (p, t) = kuhn(n, false, |i, j, k| [g[0][i], g[1][j], g[2][k]]);
        // six tetrahedra per grid box, boxes x fastest
        let mut keep = Vec::new();
        let mut cell = Vec::new();
        for (b, o) in owners.iter().enumerate() {
            if let Some(c) = o {
                for s in 0..6 {
                    keep.push(t[6 * b + s]);
                    cell.push(*c);
                }
            }
        }
        // drop unused points
        let mut map = vec![usize::MAX; p.len()];
        let mut q = Vec::new();
        for tet in keep.iter_mut() {
            for v in tet.iter_mut() {
                if map[*v] == usize::MAX {
                    map[*v] = q.len();
                    q.push(p[*v]);
                }
                *v = map[*v];
            }
        }
        let mut m = finish_with(q, keep, hmax, |c| self.face_of(c))?;
        m.cell = cell;
        Ok(m)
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

    /// Bisection near a point, five times over: the mesh stays conforming (every boundary
    /// triangle on the sphere, so no hanging node leaves a hole inside), keeps its volume up to
    /// the boundary nodes moved onto the sphere, and its quality stays bounded; cells follow.
    #[test]
    fn refinement_stays_conforming() {
        let ball = Solid::Sphere { r: 1.0 };
        let mut m = generate(&ball, 0.5).unwrap();
        let q0 = min_quality(&m);
        let n0 = m.t.len();
        for _ in 0..5 {
            let near: Vec<bool> = (0..m.t.len())
                .map(|e| {
                    let c = [0, 1, 2].map(|k| m.t[e].iter().map(|&v| m.p[v][k]).sum::<f64>() / 4.0);
                    (c[0] - 0.7).powi(2) + c[1].powi(2) + c[2].powi(2) < 0.15
                })
                .collect();
            let before = m.p.len();
            let (finer, parents) = m.refine_marked(&ball, &near).unwrap();
            assert_eq!(finer.p.len(), before + parents.len());
            m = finer;
        }
        assert!(m.t.len() > 3 * n0, "{} {n0}", m.t.len());
        for (t, _) in &m.tri {
            for &v in t {
                let r = (m.p[v][0].powi(2) + m.p[v][1].powi(2) + m.p[v][2].powi(2)).sqrt();
                assert!((r - 1.0).abs() < 1e-12, "boundary node {v} at radius {r}");
            }
        }
        assert!((0..m.t.len()).all(|e| m.volume(e) > 0.0));
        assert!(min_quality(&m) > 0.25 * q0, "{} {q0}", min_quality(&m));
        // a two-cell stack keeps each cell's volume
        let b = Blocks::new(&[(1.0, 1.0, 0.5, 0.0), (1.0, 1.0, 0.5, 0.5)]).unwrap();
        let st = Solid::Blocks(std::rc::Rc::new(b));
        let m = generate(&st, 0.25).unwrap();
        let marked: Vec<bool> = (0..m.t.len()).map(|e| e % 3 == 0).collect();
        let (f, _) = m.refine_marked(&st, &marked).unwrap();
        assert!(f.t.len() > m.t.len());
        for c in 0..2 {
            let v: f64 = (0..f.t.len()).filter(|&e| f.cell_of(e) == c).map(|e| f.volume(e)).sum();
            assert!((v - 0.5).abs() < 1e-12, "cell {c}: {v}");
            assert!((0..f.t.len()).filter(|&e| f.cell_of(e) == c).all(|e| {
                let z = f.t[e].iter().map(|&v| f.p[v][2]).sum::<f64>() / 4.0;
                (z < 0.5) == (c == 0)
            }));
        }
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
