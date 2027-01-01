//! Closed triangulated surfaces (STL): reading, consistent orientation, faces split by a
//! feature angle, signed distance, and the surface sample the tetrahedral mesher starts
//! from.
//!
//! Several closed parts are cells: nested ones, or ones that touch across shared faces (edges
//! where three or more triangles meet; see `touching`). Shared faces triangulated differently by
//! the two parts are first cut along each other (`overlay`).
//!
//! Faces: triangles that meet across an edge at less than [`FEATURE_ANGLE`] between their
//! normals belong to the same face, numbered in order of first appearance, as MATLAB's
//! `importGeometry` makes faces of an STL file. The signed distance is negative inside;
//! its sign comes from angle-weighted pseudo-normals (Bærentzen–Aanæs), so it is right at
//! edges and corners too, and the nearest triangle is found through a bucket grid.

use super::solid::P3;
use crate::error::{Error, Result};
use std::collections::HashMap;

/// Triangles with edges shorter than this times Hmax get layers grading the mesh to Hmax (a
/// surface only a few times finer than Hmax meshes as well without them).
pub const GRADE_BELOW: f64 = 0.2;

/// Neighbouring triangles whose normals differ by more than this (degrees) start new faces.
pub const FEATURE_ANGLE: f64 = 30.0;

#[derive(Debug, PartialEq)]
pub struct TriSurface {
    pub p: Vec<P3>,
    /// triangles, outward by the right-hand rule
    pub t: Vec<[usize; 3]>,
    /// face of each triangle (1-based)
    pub face: Vec<usize>,
    pub nfaces: usize,
    /// unit normals of the triangles
    normal: Vec<P3>,
    /// pseudo-normals: of each edge (sorted vertex pair) and of each vertex
    edge_normal: HashMap<(usize, usize), P3>,
    vertex_normal: Vec<P3>,
    grid: Grid,
    /// Several closed shells (cells): each one on its own, the outermost first (its region is
    /// cell 1), then the others in file order. Empty for a surface of one shell.
    pub shells: Vec<TriSurface>,
    /// the shell (index into `shells`) each shell lies directly inside
    pub parent: Vec<Option<usize>>,
}

#[derive(Debug, PartialEq)]
struct Grid {
    lo: P3,
    cell: f64,
    n: [usize; 3],
    cells: Vec<Vec<usize>>,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: P3, s: f64) -> P3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: P3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P3) -> P3 {
    let l = norm(a);
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}

/// Where on a triangle the closest point lies.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feature {
    Face,
    /// the edge from vertex k to vertex (k + 1) % 3
    Edge(usize),
    Vertex(usize),
}

/// The point of triangle (a, b, c) nearest to p (Ericson, Real-Time Collision Detection 5.1.5).
fn closest(p: P3, a: P3, b: P3, c: P3) -> (P3, Feature) {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Feature::Vertex(0));
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Feature::Vertex(1));
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (add(a, scale(ab, v)), Feature::Edge(0));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Feature::Vertex(2));
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (add(a, scale(ac, w)), Feature::Edge(2));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (add(b, scale(sub(c, b), w)), Feature::Edge(1));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (add(a, add(scale(ab, v), scale(ac, w))), Feature::Face)
}

fn key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl TriSurface {
    /// A closed surface from triangles given by their corners (vertices are merged when
    /// they agree to 1e-9 of the size). Orients the triangles consistently and outward,
    /// and splits the surface into faces.
    pub fn new(corners: &[[P3; 3]]) -> Result<TriSurface> {
        if corners.len() < 4 {
            return Err(Error::msg("the surface needs at least four triangles"));
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for c in corners.iter().flatten() {
            if c.iter().any(|x| !x.is_finite()) {
                return Err(Error::msg("the surface has a vertex that is not finite"));
            }
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        if size <= 0.0 {
            return Err(Error::msg("the surface has no extent"));
        }
        let tol = 1e-9 * size;
        let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
        let mut p: Vec<P3> = Vec::new();
        let mut t: Vec<[usize; 3]> = Vec::with_capacity(corners.len());
        for tri in corners {
            let mut v = [0usize; 3];
            for (k, c) in tri.iter().enumerate() {
                let q = c.map(|x| ((x - lo[0].min(lo[1]).min(lo[2])) / tol).round() as i64);
                v[k] = *ids.entry(q).or_insert_with(|| {
                    p.push(*c);
                    p.len() - 1
                });
            }
            if v[0] == v[1] || v[1] == v[2] || v[0] == v[2] {
                continue; // a degenerate triangle
            }
            t.push(v);
        }
        // shared faces triangulated differently by each part: cut along each other
        super::overlay::conform(&mut p, &mut t, tol);
        // a triangle given twice (a face two touching parts share, in each of them) is one triangle
        let mut once: HashMap<[usize; 3], ()> = HashMap::new();
        t.retain(|tri| {
            let mut k = *tri;
            k.sort_unstable();
            once.insert(k, ()).is_none()
        });
        // every edge must join two triangles, or more where parts touch
        let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (i, tri) in t.iter().enumerate() {
            for k in 0..3 {
                edges.entry(key(tri[k], tri[(k + 1) % 3])).or_default().push(i);
            }
        }
        if let Some((e, _)) = edges.iter().find(|(_, ts)| ts.len() < 2) {
            return Err(Error::msg(format!(
                "the surface is not closed: the edge between ({:.4}, {:.4}, {:.4}) and ({:.4}, {:.4}, {:.4}) belongs to 1 triangle",
                p[e.0][0], p[e.0][1], p[e.0][2], p[e.1][0], p[e.1][1], p[e.1][2]
            ))
            .hint("the mesher needs a watertight surface in which every edge joins two triangles"));
        }
        let (shells, parent) = if edges.values().any(|ts| ts.len() > 2) {
            let (shells, parent, oriented) = touching(&p, &t, &edges)?;
            t = oriented;
            (shells, parent)
        } else {
            // consistent orientation by a walk across edges: a neighbour runs a shared edge the other way
            let mut done = vec![false; t.len()];
            let mut components = 0;
            let mut comp = vec![0usize; t.len()];
            for s in 0..t.len() {
                if done[s] {
                    continue;
                }
                components += 1;
                comp[s] = components - 1;
                done[s] = true;
                let mut stack = vec![s];
                let mut members = vec![s];
                while let Some(i) = stack.pop() {
                    for k in 0..3 {
                        let (a, b) = (t[i][k], t[i][(k + 1) % 3]);
                        for &j in &edges[&key(a, b)] {
                            if j == i || done[j] {
                                continue;
                            }
                            let same = (0..3).any(|m| t[j][m] == a && t[j][(m + 1) % 3] == b);
                            if same {
                                t[j].swap(0, 1);
                            }
                            done[j] = true;
                            comp[j] = components - 1;
                            stack.push(j);
                            members.push(j);
                        }
                    }
                }
                // outward: the enclosed volume (divergence theorem) is positive
                let vol: f64 = members.iter().map(|&i| dot(p[t[i][0]], cross(p[t[i][1]], p[t[i][2]])) / 6.0).sum();
                if vol < 0.0 {
                    for &i in &members {
                        t[i].swap(0, 1);
                    }
                }
            }
            if components > 1 { nest(&p, &t, &comp, components)? } else { (vec![], vec![]) }
        };
        let normal: Vec<P3> = t.iter().map(|tri| unit(cross(sub(p[tri[1]], p[tri[0]]), sub(p[tri[2]], p[tri[0]])))).collect();
        // faces by the feature angle
        let cos_max = FEATURE_ANGLE.to_radians().cos();
        let mut face = vec![0usize; t.len()];
        let mut nfaces = 0;
        for s in 0..t.len() {
            if face[s] != 0 {
                continue;
            }
            nfaces += 1;
            face[s] = nfaces;
            let mut stack = vec![s];
            while let Some(i) = stack.pop() {
                for k in 0..3 {
                    for &j in &edges[&key(t[i][k], t[i][(k + 1) % 3])] {
                        if face[j] == 0 && dot(normal[i], normal[j]) >= cos_max {
                            face[j] = nfaces;
                            stack.push(j);
                        }
                    }
                }
            }
        }
        // pseudo-normals
        let mut edge_normal: HashMap<(usize, usize), P3> = HashMap::new();
        let mut vertex_normal = vec![[0.0; 3]; p.len()];
        for (i, tri) in t.iter().enumerate() {
            for k in 0..3 {
                let e = edge_normal.entry(key(tri[k], tri[(k + 1) % 3])).or_insert([0.0; 3]);
                *e = add(*e, normal[i]);
                let (a, b, c) = (p[tri[k]], p[tri[(k + 1) % 3]], p[tri[(k + 2) % 3]]);
                let ang = dot(unit(sub(b, a)), unit(sub(c, a))).clamp(-1.0, 1.0).acos();
                vertex_normal[tri[k]] = add(vertex_normal[tri[k]], scale(normal[i], ang));
            }
        }
        let grid = Grid::new(&p, &t);
        Ok(TriSurface { p, t, face, nfaces, normal, edge_normal, vertex_normal, grid, shells, parent })
    }

    /// The number of cells: the shells, or 1.
    pub fn cells(&self) -> usize {
        self.shells.len().max(1)
    }

    /// The signed distance to the outer boundary (negative inside the solid).
    pub fn outer(&self, q: P3) -> f64 {
        match self.shells.first() {
            Some(o) => o.distance(q).0,
            None => self.distance(q).0,
        }
    }

    /// Whether q lies inside the solid, more than `d` from every surface (the outer boundary
    /// and those between cells).
    pub fn well_inside(&self, q: P3, d: f64) -> bool {
        if self.shells.is_empty() {
            self.distance(q).0 < -d
        } else {
            self.outer(q) < -d && self.distance(q).0.abs() > d
        }
    }

    /// The cell (0-based) of a point inside: the innermost shell around it.
    pub fn cell(&self, q: P3) -> usize {
        let mut best = 0;
        let mut depth = 0;
        for k in 1..self.shells.len() {
            if self.shells[k].distance(q).0 < 0.0 {
                let mut d = 0;
                let mut at = Some(k);
                while let Some(a) = at {
                    d += 1;
                    at = self.parent[a];
                }
                if d > depth {
                    depth = d;
                    best = k;
                }
            }
        }
        best
    }

    /// The volume of each cell: its shell less the shells directly inside it.
    pub fn cell_volumes(&self) -> Vec<f64> {
        if self.shells.is_empty() {
            return vec![self.volume()];
        }
        let mut v: Vec<f64> = self.shells.iter().map(|s| s.volume()).collect();
        for k in 0..self.shells.len() {
            if let Some(par) = self.parent[k] {
                v[par] -= self.shells[k].volume();
            }
        }
        v
    }

    pub fn extent(&self) -> (P3, P3) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for q in &self.p {
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        (lo, hi)
    }

    /// The enclosed volume (of the outer shell, when there are several).
    pub fn volume(&self) -> f64 {
        if let Some(o) = self.shells.first() {
            return o.volume();
        }
        self.t.iter().map(|t| dot(self.p[t[0]], cross(self.p[t[1]], self.p[t[2]])) / 6.0).sum()
    }

    /// Edges between different faces, and vertices where three or more faces meet, as
    /// MATLAB counts them.
    pub fn edges_vertices(&self) -> (usize, usize) {
        let mut feature: HashMap<(usize, usize), ()> = HashMap::new();
        let mut faces_at: Vec<Vec<usize>> = vec![vec![]; self.p.len()];
        let mut by_edge: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (i, tri) in self.t.iter().enumerate() {
            for k in 0..3 {
                by_edge.entry(key(tri[k], tri[(k + 1) % 3])).or_default().push(i);
                if !faces_at[tri[k]].contains(&self.face[i]) {
                    faces_at[tri[k]].push(self.face[i]);
                }
            }
        }
        for (e, ts) in &by_edge {
            if self.face[ts[0]] != self.face[ts[1]] {
                feature.insert(*e, ());
            }
        }
        // count chains of feature edges between corner vertices as one geometric edge
        let corners: Vec<bool> = faces_at.iter().map(|f| f.len() >= 3).collect();
        let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
        for e in feature.keys() {
            adj.entry(e.0).or_default().push(e.1);
            adj.entry(e.1).or_default().push(e.0);
        }
        let mut used: HashMap<(usize, usize), ()> = HashMap::new();
        let mut nedges = 0;
        let mut keys: Vec<(usize, usize)> = feature.keys().copied().collect();
        keys.sort_unstable();
        for e in keys {
            if used.contains_key(&e) {
                continue;
            }
            nedges += 1;
            // walk both ways until a corner (or around a closed loop)
            used.insert(e, ());
            for (from, mut at) in [(e.0, e.1), (e.1, e.0)] {
                let mut prev = from;
                while !corners[at] {
                    let Some(next) = adj[&at].iter().copied().find(|&n| n != prev && !used.contains_key(&key(at, n))) else { break };
                    used.insert(key(at, next), ());
                    prev = at;
                    at = next;
                }
            }
        }
        (nedges, corners.iter().filter(|&&c| c).count())
    }

    /// The signed distance to the surface (negative inside), the nearest triangle, and the
    /// nearest point.
    pub fn distance(&self, q: P3) -> (f64, usize, P3) {
        let (tri, c, feat, d2) = self.grid.nearest(self, q);
        let d = d2.sqrt();
        let t = self.t[tri];
        let n = match feat {
            Feature::Face => self.normal[tri],
            Feature::Edge(k) => self.edge_normal[&key(t[k], t[(k + 1) % 3])],
            Feature::Vertex(k) => self.vertex_normal[t[k]],
        };
        let s = if dot(sub(q, c), n) < 0.0 { -1.0 } else { 1.0 };
        (s * d, tri, c)
    }

    /// The face (1-based) nearest to a point.
    pub fn face_at(&self, q: P3) -> usize {
        self.face[self.distance(q).1]
    }

    /// Points inside the solid that grade the mesh from a surface much finer than `h` to `h`:
    /// below each triangle whose edges are shorter than [`GRADE_BELOW`]·h on average, layers of
    /// points at growing depth, each spaced 1.5 times wider than the one above it, down to
    /// spacing h. The levels (spacing and depth) are the same under every triangle, so the layers
    /// of neighbours line up; each level is thinned to its spacing and kept clear of every
    /// surface. Interface triangles (between cells) get layers on both sides. Empty when no
    /// triangle is that fine.
    pub fn graded(&self, h: f64) -> Vec<P3> {
        const GROWTH: f64 = 1.5;
        let size_of = |tri: &[usize; 3]| (norm(sub(self.p[tri[1]], self.p[tri[0]])) + norm(sub(self.p[tri[2]], self.p[tri[1]])) + norm(sub(self.p[tri[0]], self.p[tri[2]]))) / 3.0;
        let spacing: Vec<f64> = self.t.iter().map(size_of).collect();
        if spacing.iter().all(|&s| s >= GRADE_BELOW * h) {
            return vec![];
        }
        let mut seed = 0x6c07_8965_d1b2_e3a7u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        // the levels, the same everywhere: spacing 1.5ᵏ times the finest edges, at depths that
        // grow by 0.8 of the spacing, down to spacing h
        let finest = spacing.iter().copied().fold(f64::INFINITY, f64::min);
        let mut plan: Vec<(f64, f64)> = Vec::new();
        let (mut sp, mut depth) = (finest, 0.0);
        while sp < h {
            sp = (sp * GROWTH).min(h);
            depth += 0.8 * sp;
            plan.push((sp, depth));
        }
        let mut levels: Vec<HashMap<[i64; 3], Vec<P3>>> = vec![HashMap::new(); plan.len()];
        let mut out = Vec::new();
        // whether a level already has a point within 0.7 of its spacing
        let taken = |levels: &[HashMap<[i64; 3], Vec<P3>>], q: P3, lv: usize, cell: f64| -> bool {
            let k = q.map(|x| (x / cell).floor() as i64);
            let r2 = (0.7 * cell).powi(2);
            (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| levels[lv].get(&[k[0] + x, k[1] + y, k[2] + z]).is_some_and(|v| v.iter().any(|p| norm(sub(*p, q)).powi(2) < r2)))))
        };
        for (i, tri) in self.t.iter().enumerate() {
            let s0 = spacing[i];
            if s0 >= GRADE_BELOW * h {
                continue;
            }
            let (a, b, c) = (self.p[tri[0]], self.p[tri[1]], self.p[tri[2]]);
            let n = self.normal[i];
            let centre = scale(add(add(a, b), c), 1.0 / 3.0);
            // the outer boundary has the solid on its inner side only
            let outer = self.shells.is_empty() || self.shells[0].distance(centre).0.abs() <= 1e-9 * s0;
            let sides: &[f64] = if outer { &[-1.0] } else { &[-1.0, 1.0] };
            let longest = norm(sub(b, a)).max(norm(sub(c, b))).max(norm(sub(a, c)));
            // the levels below this triangle: from the first spaced wider than its edges
            for (lv, &(sp, depth)) in plan.iter().enumerate() {
                if sp < GROWTH * s0 * 0.999 {
                    continue;
                }
                let m = (longest / sp).ceil().max(1.0) as usize;
                let mut at = Vec::new();
                if m == 1 {
                    at.push(centre);
                } else {
                    for ii in 0..m {
                        for jj in 0..m - ii {
                            let (u, v) = ((ii as f64 + 1.0 / 3.0) / m as f64, (jj as f64 + 1.0 / 3.0) / m as f64);
                            at.push(add(a, add(scale(sub(b, a), u), scale(sub(c, a), v))));
                        }
                    }
                }
                for x in at {
                    for &side in sides {
                        let q = add(x, scale(n, side * depth)).map(|t| t + 1e-3 * sp * rnd());
                        if taken(&levels, q, lv, sp) {
                            continue;
                        }
                        // clear of every surface (not folded onto another part of it) and inside
                        let d = self.distance(q).0;
                        let inside = if self.shells.is_empty() { d < 0.0 } else { self.outer(q) < 0.0 };
                        if inside && d.abs() >= (0.6 * depth).max(0.45 * sp) {
                            levels[lv].entry(q.map(|x| (x / sp).floor() as i64)).or_default().push(q);
                            out.push(q);
                        }
                    }
                }
            }
        }
        out
    }

    /// Points on the surface about `h` apart: the vertices, points along every edge, and a
    /// planar lattice inside each triangle (kept 0.6·h from its edges). Positions along
    /// edges and inside triangles are jittered slightly within the surface, which keeps the
    /// Delaunay triangulation away from exactly cocircular sets.
    pub fn sample(&self, h: f64) -> Vec<P3> {
        let mut out = self.p.clone();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let mut seen: HashMap<(usize, usize), ()> = HashMap::new();
        for tri in &self.t {
            for k in 0..3 {
                let e = key(tri[k], tri[(k + 1) % 3]);
                if seen.insert(e, ()).is_some() {
                    continue;
                }
                let (a, b) = (self.p[e.0], self.p[e.1]);
                let len = norm(sub(b, a));
                let m = (len / h).round().max(1.0) as usize;
                for i in 1..m {
                    let s = (i as f64 + 0.1 * rnd()) / m as f64;
                    out.push(add(a, scale(sub(b, a), s)));
                }
            }
        }
        for tri in &self.t {
            let (a, b, c) = (self.p[tri[0]], self.p[tri[1]], self.p[tri[2]]);
            // a frame in the plane of the triangle, along its longest edge
            let edges = [(a, b), (b, c), (c, a)];
            let (o, e) = edges.iter().copied().max_by(|x, y| norm(sub(x.1, x.0)).total_cmp(&norm(sub(y.1, y.0)))).expect("three edges");
            let u = unit(sub(e, o));
            let n = unit(cross(sub(b, a), sub(c, a)));
            let v = cross(n, u);
            let pts = [a, b, c].map(|q| [dot(sub(q, o), u), dot(sub(q, o), v)]);
            let (umin, umax) = (pts.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min), pts.iter().map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max));
            let (vmin, vmax) = (pts.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min), pts.iter().map(|q| q[1]).fold(f64::NEG_INFINITY, f64::max));
            let dist_edge = |x: [f64; 2]| -> f64 {
                (0..3)
                    .map(|k| {
                        let (p0, p1) = (pts[k], pts[(k + 1) % 3]);
                        let d = [p1[0] - p0[0], p1[1] - p0[1]];
                        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                        // signed: positive inside for a counter-clockwise triangle
                        (d[0] * (x[1] - p0[1]) - d[1] * (x[0] - p0[0])) / l
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            let mut row = 0;
            let mut y = vmin + 0.5 * h * 3f64.sqrt() / 2.0;
            while y < vmax {
                // a triangular lattice: alternate rows shifted by h/2
                let mut x = umin + if row % 2 == 0 { 0.5 * h } else { h };
                while x < umax {
                    let q = [x + 0.1 * h * rnd(), y + 0.1 * h * rnd()];
                    if dist_edge(q) >= 0.6 * h {
                        out.push(add(o, add(scale(u, q[0]), scale(v, q[1]))));
                    }
                    x += h;
                }
                y += h * 3f64.sqrt() / 2.0;
                row += 1;
            }
        }
        out
    }
}

impl Grid {
    fn new(p: &[P3], t: &[[usize; 3]]) -> Grid {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for q in p {
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        let cell = (size / (t.len() as f64).cbrt().max(1.0)).max(size * 1e-3);
        let n: [usize; 3] = std::array::from_fn(|k| (((hi[k] - lo[k]) / cell).floor() as usize + 1).min(256));
        let mut cells = vec![vec![]; n[0] * n[1] * n[2]];
        let idx = |x: f64, k: usize| (((x - lo[k]) / cell).floor().max(0.0) as usize).min(n[k] - 1);
        for (i, tri) in t.iter().enumerate() {
            let mut a = [usize::MAX; 3];
            let mut b = [0; 3];
            for &v in tri {
                for k in 0..3 {
                    a[k] = a[k].min(idx(p[v][k], k));
                    b[k] = b[k].max(idx(p[v][k], k));
                }
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        cells[x + n[0] * (y + n[1] * z)].push(i);
                    }
                }
            }
        }
        Grid { lo, cell, n, cells }
    }

    /// The nearest triangle: shells of cells around q (projected onto the grid's box when
    /// it lies outside) until no closer triangle can remain.
    fn nearest(&self, s: &TriSurface, q: P3) -> (usize, P3, Feature, f64) {
        let hi: P3 = std::array::from_fn(|k| self.lo[k] + self.n[k] as f64 * self.cell);
        let qp: P3 = std::array::from_fn(|k| q[k].clamp(self.lo[k], hi[k]));
        // |q − x|² ≥ |q − qp|² + |qp − x|² for every x in the box
        let d0 = dot(sub(q, qp), sub(q, qp));
        let c: [i64; 3] = std::array::from_fn(|k| (((qp[k] - self.lo[k]) / self.cell).floor() as i64).clamp(0, self.n[k] as i64 - 1));
        let mut best: Option<(usize, P3, Feature, f64)> = None;
        let max_r = self.n.iter().copied().max().unwrap_or(1) as i64 + 1;
        let mut r = 0i64;
        loop {
            for x in (c[0] - r).max(0)..=(c[0] + r).min(self.n[0] as i64 - 1) {
                for y in (c[1] - r).max(0)..=(c[1] + r).min(self.n[1] as i64 - 1) {
                    for z in (c[2] - r).max(0)..=(c[2] + r).min(self.n[2] as i64 - 1) {
                        let on_shell = (x - c[0]).abs() == r || (y - c[1]).abs() == r || (z - c[2]).abs() == r;
                        if !on_shell {
                            continue;
                        }
                        for &i in &self.cells[x as usize + self.n[0] * (y as usize + self.n[1] * z as usize)] {
                            let t = s.t[i];
                            let (p, f) = closest(q, s.p[t[0]], s.p[t[1]], s.p[t[2]]);
                            let d = dot(sub(q, p), sub(q, p));
                            if best.as_ref().is_none_or(|b| d < b.3) {
                                best = Some((i, p, f, d));
                            }
                        }
                    }
                }
            }
            if let Some(b) = &best {
                // every unvisited cell is at least r cells from qp
                let reach = r as f64 * self.cell;
                if b.3 <= d0 + reach * reach || r > max_r {
                    return *b;
                }
            }
            if r > max_r {
                break;
            }
            r += 1;
        }
        best.expect("a surface has triangles")
    }
}

/// Parts that touch: edges where three or more triangles meet, each face two parts share there
/// once (a conforming surface). The closed shells are found by walking around those edges: from
/// a triangle, seen from one side, across an edge to the triangle met first when turning about
/// the edge into the space behind it. Each shell of positive volume bounds a cell; the most
/// negative one is the outside (the boundary of the whole solid, reversed). Returns the shells as
/// `nest` does (the outer boundary first, then the cells but cell 1 — the cell of the first
/// outside triangle in file order —, in the order of their first triangle) and the triangles
/// oriented outward from the lowest-numbered cell on their side.
#[allow(clippy::type_complexity)]
fn touching(p: &[P3], t: &[[usize; 3]], edges: &HashMap<(usize, usize), Vec<usize>>) -> Result<(Vec<TriSurface>, Vec<Option<usize>>, Vec<[usize; 3]>)> {
    let nt = t.len();
    // oriented triangle o: triangle o/2, as given (o even) or reversed
    let verts = |o: usize| -> [usize; 3] {
        let v = t[o / 2];
        if o.is_multiple_of(2) { v } else { [v[1], v[0], v[2]] }
    };
    let mut shell_of = vec![usize::MAX; 2 * nt];
    let mut members: Vec<Vec<usize>> = Vec::new();
    for s0 in 0..2 * nt {
        if shell_of[s0] != usize::MAX {
            continue;
        }
        let id = members.len();
        shell_of[s0] = id;
        let mut list = vec![s0];
        let mut stack = vec![s0];
        while let Some(o) = stack.pop() {
            let v = verts(o);
            let behind = scale(unit(cross(sub(p[v[1]], p[v[0]]), sub(p[v[2]], p[v[0]]))), -1.0);
            for k in 0..3 {
                let (a, b, c) = (v[k], v[(k + 1) % 3], v[(k + 2) % 3]);
                let e = unit(sub(p[b], p[a]));
                let perp = |q: usize| {
                    let d = sub(p[q], p[a]);
                    unit(sub(d, scale(e, dot(d, e))))
                };
                let w0 = perp(c);
                let mut best: Option<(f64, usize)> = None;
                for &j in &edges[&key(a, b)] {
                    if j == o / 2 {
                        continue;
                    }
                    let tj = t[j];
                    let third = tj.iter().copied().find(|&x| x != a && x != b).expect("a triangle on the edge has a third vertex");
                    let wj = perp(third);
                    let mut turn = dot(wj, behind).atan2(dot(wj, w0));
                    if turn <= 0.0 {
                        turn += std::f64::consts::TAU;
                    }
                    // the neighbour runs the edge the other way, b → a
                    let forward = (0..3).any(|m| tj[m] == a && tj[(m + 1) % 3] == b);
                    let oj = 2 * j + usize::from(forward);
                    if best.is_none_or(|(bt, _)| turn < bt) {
                        best = Some((turn, oj));
                    }
                }
                let (_, oj) = best.expect("an edge of a closed surface has another triangle");
                if shell_of[oj] == usize::MAX {
                    shell_of[oj] = id;
                    list.push(oj);
                    stack.push(oj);
                }
            }
        }
        members.push(list);
    }
    let corners = |list: &[usize], flip: bool| -> Vec<[P3; 3]> { list.iter().map(|&o| verts(if flip { o ^ 1 } else { o }).map(|i| p[i])).collect() };
    let vol: Vec<f64> = members.iter().map(|l| l.iter().map(|&o| { let v = verts(o); dot(p[v[0]], cross(p[v[1]], p[v[2]])) / 6.0 }).sum()).collect();
    let outside = (0..vol.len()).min_by(|&a, &b| vol[a].total_cmp(&vol[b])).expect("a surface has shells");
    // a shell that is not a closed manifold on its own: parts meeting along an edge or at a point
    let manifold = |list: &[usize]| {
        let mut count: HashMap<(usize, usize), usize> = HashMap::new();
        for &o in list {
            let v = verts(o);
            for k in 0..3 {
                *count.entry(key(v[k], v[(k + 1) % 3])).or_default() += 1;
            }
        }
        count.values().all(|&c| c == 2)
    };
    if !members.iter().all(|l| manifold(l)) {
        return Err(Error::msg("the parts of the surface touch, but not across faces").hint("touching parts must share faces (coplanar, overlapping); parts that meet only along an edge or at a point are not supported"));
    }
    let union = TriSurface::new(&corners(&members[outside], true))?;
    // cell 1: behind the first outside triangle in the file
    let first_out = members[outside].iter().copied().min().expect("the outside has triangles");
    let cell1 = shell_of[first_out ^ 1];
    let mut cells: Vec<usize> = (0..vol.len()).filter(|&k| vol[k] > 0.0 && k != cell1).collect();
    cells.sort_by_key(|&k| members[k].iter().min().copied());
    let mut parts: Vec<TriSurface> = cells
        .iter()
        .map(|&k| TriSurface::new(&corners(&members[k], false)))
        .collect::<Result<_>>()?;
    // a point just inside each cell: off its largest triangle
    let probe = |list: &[usize]| -> P3 {
        let (o, n) = list
            .iter()
            .map(|&o| {
                let v = verts(o);
                (o, cross(sub(p[v[1]], p[v[0]]), sub(p[v[2]], p[v[0]])))
            })
            .max_by(|x, y| norm(x.1).total_cmp(&norm(y.1)))
            .expect("a shell has triangles");
        let v = verts(o);
        let c = scale(add(add(p[v[0]], p[v[1]]), p[v[2]]), 1.0 / 3.0);
        sub(c, scale(unit(n), 1e-3 * norm(n).sqrt()))
    };
    let probes: Vec<P3> = cells.iter().map(|&k| probe(&members[k])).collect();
    for (i, &q) in probes.iter().enumerate() {
        if union.distance(q).0 >= 0.0 {
            return Err(Error::msg(format!("the surface has separate parts (cell {} is outside the others)", i + 2)).hint("several closed parts are cells of one solid; separate solids are not supported"));
        }
    }
    // the cell each one lies directly inside (in a cavity of): the smallest around its probe
    let pvol: Vec<f64> = parts.iter().map(|s| s.volume()).collect();
    let mut parent: Vec<Option<usize>> = vec![None];
    for (i, &q) in probes.iter().enumerate() {
        let around = (0..parts.len()).filter(|&j| j != i && parts[j].distance(q).0 < 0.0).min_by(|&a, &b| pvol[a].total_cmp(&pvol[b]));
        parent.push(Some(around.map_or(0, |j| j + 1)));
    }
    // triangles outward from the lowest-numbered cell on their side
    let mut oriented: Vec<Option<[usize; 3]>> = vec![None; nt];
    for &k in std::iter::once(&cell1).chain(&cells) {
        for &o in &members[k] {
            oriented[o / 2].get_or_insert(verts(o));
        }
    }
    let oriented: Vec<[usize; 3]> = oriented.into_iter().enumerate().map(|(i, v)| v.unwrap_or(t[i])).collect();
    let mut shells = vec![union];
    shells.append(&mut parts);
    Ok((shells, parent, oriented))
}

/// Shells of a surface with several closed parts: each one alone, ordered outermost first, and
/// the shell each lies directly inside. They must nest (one outermost, no two crossing).
fn nest(p: &[P3], t: &[[usize; 3]], comp: &[usize], n: usize) -> Result<(Vec<TriSurface>, Vec<Option<usize>>)> {
    let mut parts: Vec<TriSurface> = (0..n)
        .map(|c| {
            let corners: Vec<[P3; 3]> = t.iter().zip(comp).filter(|&(_, &k)| k == c).map(|(tri, _)| tri.map(|v| p[v])).collect();
            TriSurface::new(&corners)
        })
        .collect::<Result<_>>()?;
    // inside[j][i]: shell j lies inside shell i (all of its vertices, or none)
    let mut inside = vec![vec![false; n]; n];
    for j in 0..n {
        for i in 0..n {
            if i == j {
                continue;
            }
            let signs: Vec<bool> = parts[j].p.iter().map(|&q| parts[i].distance(q).0 < 0.0).collect();
            if signs.iter().any(|&a| a) && !signs.iter().all(|&a| a) {
                return Err(Error::msg(format!("the surface has parts that cross each other (parts {} and {})", j + 1, i + 1)).hint("the closed parts of an STL must be nested, or touch across shared faces"));
            }
            inside[j][i] = signs[0];
        }
    }
    let tops: Vec<usize> = (0..n).filter(|&j| !inside[j].iter().any(|&b| b)).collect();
    if tops.len() != 1 {
        return Err(Error::msg(format!("the surface has {} separate parts", tops.len())).hint("several closed parts are cells nested in one outer part; separate solids are not supported"));
    }
    let mut order = vec![tops[0]];
    order.extend((0..n).filter(|&j| j != tops[0]));
    let vol: Vec<f64> = parts.iter().map(|s| s.volume()).collect();
    let parent: Vec<Option<usize>> = order
        .iter()
        .map(|&j| (0..n).filter(|&i| inside[j][i]).min_by(|&a, &b| vol[a].total_cmp(&vol[b])).map(|i| order.iter().position(|&o| o == i).expect("a part")))
        .collect();
    let mut sorted = Vec::with_capacity(n);
    for &j in &order {
        sorted.push(std::mem::replace(&mut parts[j], TriSurface::empty()));
    }
    Ok((sorted, parent))
}

impl TriSurface {
    /// A placeholder (no triangles).
    fn empty() -> TriSurface {
        TriSurface {
            p: vec![],
            t: vec![],
            face: vec![],
            nfaces: 0,
            normal: vec![],
            edge_normal: HashMap::new(),
            vertex_normal: vec![],
            grid: Grid { lo: [0.0; 3], cell: 1.0, n: [0; 3], cells: vec![] },
            shells: vec![],
            parent: vec![],
        }
    }
}

/// The triangles of an STL file, ASCII or binary.
pub fn read_stl(bytes: &[u8]) -> Result<Vec<[P3; 3]>> {
    let text_start = bytes.iter().take(512).position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    let looks_ascii = bytes[text_start..].starts_with(b"solid") && std::str::from_utf8(&bytes[..bytes.len().min(4096)]).map(|s| s.contains("facet") || s.contains("endsolid")).unwrap_or(false);
    // a binary file can start with "solid" too: trust its own count when it matches the size
    let binary_ok = bytes.len() >= 84 && {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        84 + 50 * n == bytes.len()
    };
    if looks_ascii && !binary_ok {
        let text = std::str::from_utf8(bytes).map_err(|_| Error::msg("the STL file is neither valid ASCII STL nor binary STL"))?;
        let mut tris = Vec::new();
        let mut cur: Vec<P3> = Vec::new();
        for (ln, line) in text.lines().enumerate() {
            let mut w = line.split_whitespace();
            match w.next() {
                Some("vertex") => {
                    let mut v = [0.0; 3];
                    for x in v.iter_mut() {
                        *x = w.next().and_then(|s| s.parse().ok()).ok_or_else(|| Error::msg(format!("STL line {}: a vertex needs three numbers", ln + 1)))?;
                    }
                    cur.push(v);
                }
                Some("endloop") => {
                    if cur.len() != 3 {
                        return Err(Error::msg(format!("STL line {}: a facet has {} vertices; only triangles are supported", ln + 1, cur.len())));
                    }
                    tris.push([cur[0], cur[1], cur[2]]);
                    cur.clear();
                }
                _ => {}
            }
        }
        if tris.is_empty() {
            return Err(Error::msg("the STL file has no facets"));
        }
        return Ok(tris);
    }
    if !binary_ok {
        return Err(Error::msg("the file is not an STL file (neither ASCII \"solid … facet\" text nor binary with a matching size)"));
    }
    let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    let f = |o: usize| f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as f64;
    Ok((0..n)
        .map(|i| {
            let o = 84 + 50 * i + 12;
            std::array::from_fn(|v| std::array::from_fn(|k| f(o + 12 * v + 4 * k)))
        })
        .collect())
}

/// Binary STL bytes of triangles (for tests and `exportSTL`-style use).
pub fn write_stl(tris: &[[P3; 3]]) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out[..13].copy_from_slice(b"numera binary");
    out.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        let n = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        for x in n.iter().chain(t.iter().flatten()) {
            out.extend((*x as f32).to_le_bytes());
        }
        out.extend([0u8, 0u8]);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The 12 triangles of the box [0, a]×[0, b]×[0, c] (some reversed on purpose).
    pub fn box_tris(a: f64, b: f64, c: f64) -> Vec<[P3; 3]> {
        let v = |i: usize| [if i & 1 != 0 { a } else { 0.0 }, if i & 2 != 0 { b } else { 0.0 }, if i & 4 != 0 { c } else { 0.0 }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut t = vec![];
        for (k, q) in quads.iter().enumerate() {
            t.push([v(q[0]), v(q[1]), v(q[2])]);
            if k % 2 == 0 {
                t.push([v(q[0]), v(q[2]), v(q[3])]);
            } else {
                t.push([v(q[0]), v(q[3]), v(q[2])]); // reversed
            }
        }
        t
    }

    /// An L-shaped prism: the unit squares [0,1]², [1,2]×[0,1], [0,1]×[1,2] extruded to
    /// 0 ≤ z ≤ 1; bottom triangles first, then the top, then the walls (8 faces).
    pub fn l_prism() -> Vec<[P3; 3]> {
        let ring: [(f64, f64); 8] = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0), (0.0, 1.0)];
        let squares = [[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0)], [(0.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0)]];
        let mut t = vec![];
        for z in [0.0, 1.0] {
            for q in &squares {
                let v = q.map(|(x, y)| [x, y, z]);
                t.push([v[0], v[1], v[2]]);
                t.push([v[0], v[2], v[3]]);
            }
        }
        for k in 0..8 {
            let (a, b) = (ring[k], ring[(k + 1) % 8]);
            let (p0, p1, p2, p3) = ([a.0, a.1, 0.0], [b.0, b.1, 0.0], [b.0, b.1, 1.0], [a.0, a.1, 1.0]);
            t.push([p0, p1, p2]);
            t.push([p0, p2, p3]);
        }
        t
    }

    /// An icosahedron subdivided `levels` times, on the unit sphere.
    pub fn icosphere(levels: usize) -> Vec<[P3; 3]> {
        let g = (1.0 + 5f64.sqrt()) / 2.0;
        let mut v: Vec<P3> = vec![[-1.0, g, 0.0], [1.0, g, 0.0], [-1.0, -g, 0.0], [1.0, -g, 0.0], [0.0, -1.0, g], [0.0, 1.0, g], [0.0, -1.0, -g], [0.0, 1.0, -g], [g, 0.0, -1.0], [g, 0.0, 1.0], [-g, 0.0, -1.0], [-g, 0.0, 1.0]];
        let mut f: Vec<[usize; 3]> = vec![[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
        for _ in 0..levels {
            let mut mid: HashMap<(usize, usize), usize> = HashMap::new();
            let mut nf = vec![];
            for tri in &f {
                let mut m = [0usize; 3];
                for k in 0..3 {
                    let e = key(tri[k], tri[(k + 1) % 3]);
                    m[k] = *mid.entry(e).or_insert_with(|| {
                        v.push(scale(add(v[e.0], v[e.1]), 0.5));
                        v.len() - 1
                    });
                }
                nf.extend([[tri[0], m[0], m[2]], [tri[1], m[1], m[0]], [tri[2], m[2], m[1]], [m[0], m[1], m[2]]]);
            }
            f = nf;
        }
        let v: Vec<P3> = v.iter().map(|&q| unit(q)).collect();
        f.iter().map(|t| t.map(|i| v[i])).collect()
    }

    /// A torus about the z axis (tube radius r around the circle of radius big), nu×nv quads
    /// split into triangles; outward.
    pub fn torus(big: f64, r: f64, nu: usize, nv: usize) -> Vec<[P3; 3]> {
        let at = |i: usize, j: usize| {
            let (u, v) = (std::f64::consts::TAU * (i % nu) as f64 / nu as f64, std::f64::consts::TAU * (j % nv) as f64 / nv as f64);
            [(big + r * v.cos()) * u.cos(), (big + r * v.cos()) * u.sin(), r * v.sin()]
        };
        let mut t = vec![];
        for i in 0..nu {
            for j in 0..nv {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                t.push([a, b, c]);
                t.push([a, c, d]);
            }
        }
        t
    }

    #[test]
    fn an_l_prism_and_a_sphere() {
        let s = TriSurface::new(&l_prism()).unwrap();
        assert_eq!(s.nfaces, 8);
        assert!((s.volume() - 3.0).abs() < 1e-12);
        assert_eq!(s.edges_vertices(), (18, 12));
        assert!(s.distance([1.5, 1.5, 0.5]).0 > 0.0);
        assert!(s.distance([0.5, 1.5, 0.5]).0 < 0.0);
        assert_eq!(s.face_at([1.0, 0.5, 0.0]), 1);
        assert_eq!(s.face_at([1.0, 0.5, 1.0]), 2);
        let b = TriSurface::new(&icosphere(3)).unwrap();
        assert_eq!((b.t.len(), b.nfaces), (1280, 1));
        assert!((b.volume() - 4.0 / 3.0 * std::f64::consts::PI).abs() < 0.05);
        assert!((b.distance([0.0, 0.0, 0.0]).0 + 1.0).abs() < 0.01);
    }

    #[test]
    fn a_box_from_stl() {
        let tris = box_tris(2.0, 1.0, 0.5);
        let bytes = write_stl(&tris);
        let back = read_stl(&bytes).unwrap();
        assert_eq!(back.len(), 12);
        let s = TriSurface::new(&back).unwrap();
        assert_eq!((s.p.len(), s.t.len(), s.nfaces), (8, 12, 6));
        assert!((s.volume() - 1.0).abs() < 1e-6);
        assert_eq!(s.edges_vertices(), (12, 8));
        let (d, _, _) = s.distance([1.0, 0.5, 0.25]);
        assert!((d + 0.25).abs() < 1e-6, "{d}");
        let (d, _, _) = s.distance([3.0, 2.0, 1.5]);
        assert!((d - (1.0f64 + 1.0 + 1.0).sqrt()).abs() < 1e-6, "{d}");
        // near an edge and a corner, from outside and inside
        assert!(s.distance([2.1, 1.1, 0.25]).0 > 0.0);
        assert!(s.distance([1.99, 0.99, 0.49]).0 < 0.0);
        // ASCII
        let mut txt = String::from("solid t\n");
        for t in &tris {
            txt.push_str("facet normal 0 0 0\nouter loop\n");
            for v in t {
                txt.push_str(&format!("vertex {} {} {}\n", v[0], v[1], v[2]));
            }
            txt.push_str("endloop\nendfacet\n");
        }
        txt.push_str("endsolid t\n");
        assert_eq!(read_stl(txt.as_bytes()).unwrap(), back);
        // not closed
        assert!(TriSurface::new(&back[..11]).unwrap_err().to_string().contains("not closed"));
        let pts = s.sample(0.25);
        assert!(pts.iter().all(|&q| s.distance(q).0.abs() < 1e-9));
    }
}
