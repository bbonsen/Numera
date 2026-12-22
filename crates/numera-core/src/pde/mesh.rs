//! Triangular meshes of a 2-D geometry.
//!
//! [`generate`] discretizes the edges at the target size, builds their Delaunay
//! triangulation (Bowyer–Watson) and refines it in the manner of Ruppert: an edge piece
//! with a vertex inside its diametral circle is split at its midpoint (on the curve for
//! arcs), and a triangle that is too large or has an angle under 20° gets a vertex at its
//! circumcentre, unless that point encroaches an edge piece, which is then split instead.
//! The result conforms to the edges, so every triangle lies in one face.
//!
//! [`refine_uniform`] splits every triangle into four (new boundary vertices on the curve),
//! which halves the mesh size exactly, as convergence tests need; [`make_quadratic`] adds
//! the midside nodes of quadratic elements.

use super::geom::{Geometry, Pt};
use crate::error::{Error, Result};
use std::collections::HashMap;

const NONE: usize = usize::MAX;

/// A piece of a geometry edge between two mesh vertices (parameters sa, sb on the edge).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub a: usize,
    pub b: usize,
    pub edge: usize,
    pub sa: f64,
    pub sb: f64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mesh {
    /// Node coordinates: the vertices first, then (order 2) the midside nodes.
    pub p: Vec<Pt>,
    /// Number of vertices (corner nodes).
    pub nv: usize,
    /// Triangles by vertex, counter-clockwise.
    pub t: Vec<[usize; 3]>,
    /// The face of each triangle (1-based).
    pub tface: Vec<usize>,
    /// Pieces of the geometry edges.
    pub segs: Vec<Seg>,
    /// Order 2: midside nodes of the edges 1–2, 2–3, 3–1 of each triangle.
    pub mid: Vec<[usize; 3]>,
    /// Order 2: the midside node of each piece in `segs`.
    pub seg_mid: Vec<usize>,
    pub order: usize,
    pub hmax: f64,
}

impl Mesh {
    /// The nodes of element e: 3 corners, then for order 2 the midside nodes (4: 1–2,
    /// 5: 2–3, 6: 3–1), as MATLAB orders them.
    pub fn element(&self, e: usize) -> Vec<usize> {
        let mut v = self.t[e].to_vec();
        if self.order == 2 {
            v.extend(self.mid[e]);
        }
        v
    }
    /// The nodes of edge piece k: its ends, then for order 2 its midside node.
    pub fn seg_nodes(&self, k: usize) -> Vec<usize> {
        let s = &self.segs[k];
        let mut v = vec![s.a, s.b];
        if self.order == 2 {
            v.push(self.seg_mid[k]);
        }
        v
    }
    pub fn area(&self, e: usize) -> f64 {
        let [a, b, c] = self.t[e];
        orient(self.p[a], self.p[b], self.p[c]) / 2.0
    }
}

fn orient(a: Pt, b: Pt, c: Pt) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn incircle(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    let (adx, ady) = (a.0 - d.0, a.1 - d.1);
    let (bdx, bdy) = (b.0 - d.0, b.1 - d.1);
    let (cdx, cdy) = (c.0 - d.0, c.1 - d.1);
    let ad = adx * adx + ady * ady;
    let bd = bdx * bdx + bdy * bdy;
    let cd = cdx * cdx + cdy * cdy;
    adx * (bdy * cd - bd * cdy) - ady * (bdx * cd - bd * cdx) + ad * (bdx * cdy - bdy * cdx)
}

fn circumcenter(a: Pt, b: Pt, c: Pt) -> Pt {
    let d = 2.0 * orient(a, b, c);
    let (bx, by, cx, cy) = (b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    (a.0 + (cy * b2 - by * c2) / d, a.1 + (bx * c2 - cx * b2) / d)
}

#[derive(Clone, Copy, Debug)]
struct Tri {
    v: [usize; 3],
    /// neighbour across the edge opposite v[i]
    n: [usize; 3],
    alive: bool,
}

/// A Delaunay triangulation inside a large super-triangle (vertices 0, 1, 2).
struct Dt {
    p: Vec<Pt>,
    tris: Vec<Tri>,
    free: Vec<usize>,
    /// a live triangle at each vertex
    vt: Vec<usize>,
    last: usize,
    mark: Vec<u32>,
    epoch: u32,
}

impl Dt {
    fn new() -> Dt {
        // the real points are scaled into [-1, 1]²
        let p = vec![(-1e4, -1e4), (1e4, -1e4), (0.0, 1e4)];
        let t = Tri { v: [0, 1, 2], n: [NONE; 3], alive: true };
        Dt { p, tris: vec![t], free: vec![], vt: vec![0, 0, 0], last: 0, mark: vec![0], epoch: 0 }
    }

    fn locate(&self, q: Pt) -> usize {
        let mut t = if self.tris[self.last].alive { self.last } else { self.tris.iter().position(|t| t.alive).unwrap_or(0) };
        let mut steps = 0;
        'walk: loop {
            steps += 1;
            if steps > 4 * self.tris.len() + 100 {
                break;
            }
            let tri = &self.tris[t];
            for i in 0..3 {
                let (a, b) = (self.p[tri.v[(i + 1) % 3]], self.p[tri.v[(i + 2) % 3]]);
                if orient(a, b, q) < 0.0 && tri.n[i] != NONE {
                    t = tri.n[i];
                    continue 'walk;
                }
            }
            return t;
        }
        // fall back to a scan
        (0..self.tris.len())
            .filter(|&k| self.tris[k].alive)
            .find(|&k| {
                let v = self.tris[k].v;
                (0..3).all(|i| orient(self.p[v[(i + 1) % 3]], self.p[v[(i + 2) % 3]], q) >= 0.0)
            })
            .unwrap_or(t)
    }

    fn alloc(&mut self, t: Tri) -> usize {
        if let Some(k) = self.free.pop() {
            self.tris[k] = t;
            k
        } else {
            self.tris.push(t);
            self.mark.push(0);
            self.tris.len() - 1
        }
    }

    /// Insert a point; returns its index.
    fn insert(&mut self, q: Pt) -> usize {
        let start = self.locate(q);
        self.p.push(q);
        self.vt.push(NONE);
        let pi = self.p.len() - 1;
        self.epoch += 1;
        let ep = self.epoch;
        // grow the cavity of triangles whose circumcircle holds q
        let mut bad = vec![start];
        self.mark[start] = ep;
        let mut stack = vec![start];
        // boundary edges (a, b, outside neighbour) with the cavity on their left
        let mut boundary: Vec<(usize, usize, usize)> = Vec::new();
        while let Some(t) = stack.pop() {
            let tri = self.tris[t];
            for i in 0..3 {
                let (a, b) = (tri.v[(i + 1) % 3], tri.v[(i + 2) % 3]);
                let nb = tri.n[i];
                if nb != NONE && self.mark[nb] == ep {
                    continue;
                }
                let take = nb != NONE && {
                    let v = self.tris[nb].v;
                    incircle(self.p[v[0]], self.p[v[1]], self.p[v[2]], q) > 0.0 || orient(self.p[a], self.p[b], q) <= 0.0
                };
                if take {
                    self.mark[nb] = ep;
                    bad.push(nb);
                    stack.push(nb);
                } else {
                    boundary.push((a, b, nb));
                }
            }
        }
        // the boundary edges seen from a cavity triangle may include edges to other
        // cavity triangles that joined later: drop those
        boundary.retain(|&(_, _, nb)| nb == NONE || self.mark[nb] != ep);
        for &t in &bad {
            self.tris[t].alive = false;
            self.free.push(t);
        }
        let mut start_at: HashMap<usize, usize> = HashMap::with_capacity(boundary.len());
        let mut end_at: HashMap<usize, usize> = HashMap::with_capacity(boundary.len());
        let mut made = Vec::with_capacity(boundary.len());
        for &(a, b, nb) in &boundary {
            let k = self.alloc(Tri { v: [a, b, pi], n: [NONE, NONE, nb], alive: true });
            if nb != NONE {
                let nt = &mut self.tris[nb];
                for j in 0..3 {
                    let (x, y) = (nt.v[(j + 1) % 3], nt.v[(j + 2) % 3]);
                    if x == b && y == a {
                        nt.n[j] = k;
                    }
                }
            }
            start_at.insert(a, k);
            end_at.insert(b, k);
            made.push(k);
        }
        for &k in &made {
            let [a, b, _] = self.tris[k].v;
            // edge (b, p) opposite a: the new triangle starting at b
            self.tris[k].n[0] = *start_at.get(&b).unwrap_or(&NONE);
            // edge (p, a) opposite b: the new triangle ending at a
            self.tris[k].n[1] = *end_at.get(&a).unwrap_or(&NONE);
            for v in self.tris[k].v {
                self.vt[v] = k;
            }
        }
        self.last = made.first().copied().unwrap_or(0);
        pi
    }

    /// Triangles around vertex a.
    fn around(&self, a: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let t0 = self.vt[a];
        if t0 == NONE || !self.tris[t0].alive {
            return out;
        }
        let mut t = t0;
        for _ in 0..10_000 {
            out.push(t);
            let tri = &self.tris[t];
            let i = match tri.v.iter().position(|&v| v == a) {
                Some(i) => i,
                None => break,
            };
            let nx = tri.n[(i + 2) % 3];
            if nx == NONE || nx == t0 {
                break;
            }
            t = nx;
        }
        out
    }

    /// The vertices opposite edge (a, b), or None when it is not an edge.
    fn opposite(&self, a: usize, b: usize) -> Option<Vec<usize>> {
        let mut opp = Vec::new();
        for t in self.around(a) {
            let v = self.tris[t].v;
            if v.contains(&b) {
                opp.push(v.iter().copied().find(|&x| x != a && x != b).unwrap_or(a));
            }
        }
        if opp.is_empty() { None } else { Some(opp) }
    }
}

/// The Delaunay triangulation of scattered points (for `delaunay`, `griddata` and
/// `scatteredInterpolant`): counter-clockwise index triples into `pts`. The points must not
/// repeat; collinear points give no triangles.
pub fn triangulate(pts: &[Pt]) -> Vec<[usize; 3]> {
    if pts.len() < 3 {
        return Vec::new();
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in pts {
        x0 = x0.min(p.0);
        x1 = x1.max(p.0);
        y0 = y0.min(p.1);
        y1 = y1.max(p.1);
    }
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let scale = ((x1 - x0).max(y1 - y0) / 2.0).max(1e-300);
    let mut dt = Dt::new();
    for p in pts {
        dt.insert(((p.0 - cx) / scale, (p.1 - cy) / scale));
    }
    dt.tris
        .iter()
        .filter(|t| t.alive && t.v.iter().all(|&v| v >= 3))
        .filter(|t| orient(dt.p[t.v[0]], dt.p[t.v[1]], dt.p[t.v[2]]) > 1e-13)
        .map(|t| [t.v[0] - 3, t.v[1] - 3, t.v[2] - 3])
        .collect()
}

/// Generate a mesh with edges no longer than `hmax` (order 1).
pub fn generate(g: &Geometry, hmax: f64) -> Result<Mesh> {
    if !(hmax > 0.0 && hmax.is_finite()) {
        return Err(Error::msg("generateMesh: Hmax must be a positive number"));
    }
    let (x0, x1, y0, y1) = g.extent();
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let scale = ((x1 - x0).max(y1 - y0) / 2.0).max(1e-300);
    let est = ((x1 - x0) * (y1 - y0) / (hmax * hmax * 0.43)).max(1.0);
    if est > 2.0e6 {
        return Err(Error::msg(format!("generateMesh: Hmax = {hmax} would give about {:.0} triangles", est)).hint("use a larger Hmax"));
    }
    let to = |p: Pt| ((p.0 - cx) / scale, (p.1 - cy) / scale);
    let from = |p: Pt| (p.0 * scale + cx, p.1 * scale + cy);
    let h = hmax / scale;
    let lines = g.polylines();
    let inside = |p: Pt| g.face_of(from(p), &lines);

    let mut dt = Dt::new();
    // boundary points, shared at the ends of edges
    let tol = 1e-9;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut add = |dt: &mut Dt, q: Pt| -> usize {
        let key = ((q.0 / tol).round() as i64, (q.1 / tol).round() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(v) = grid.get(&(key.0 + dx, key.1 + dy)) {
                    for &i in v {
                        if (dt.p[i].0 - q.0).abs() <= tol && (dt.p[i].1 - q.1).abs() <= tol {
                            return i;
                        }
                    }
                }
            }
        }
        let i = dt.insert(q);
        grid.entry(key).or_default().push(i);
        i
    };
    let mut segs: Vec<Seg> = Vec::new();
    for (ei, e) in g.edges.iter().enumerate() {
        let len = e.length() / scale;
        let arc = matches!(e.kind, super::geom::EdgeKind::Arc { .. });
        let n = ((len / h).ceil() as usize).max(if arc { 2 } else { 1 });
        let ids: Vec<usize> = (0..=n).map(|k| add(&mut dt, to(e.at(k as f64 / n as f64)))).collect();
        for k in 0..n {
            if ids[k] != ids[k + 1] {
                segs.push(Seg { a: ids[k], b: ids[k + 1], edge: ei, sa: k as f64 / n as f64, sb: (k + 1) as f64 / n as f64 });
            }
        }
    }
    let max_pts = (est * 6.0) as usize + 4 * dt.p.len() + 1000;
    let split = |dt: &mut Dt, segs: &mut Vec<Seg>, k: usize| {
        let s = segs[k];
        let sm = (s.sa + s.sb) / 2.0;
        let m = dt.insert(to(g.edges[s.edge].at(sm)));
        segs[k] = Seg { b: m, sb: sm, ..s };
        segs.push(Seg { a: m, sa: sm, ..s });
    };
    let encroached = |dt: &Dt, s: &Seg| -> bool {
        let (a, b) = (dt.p[s.a], dt.p[s.b]);
        match dt.opposite(s.a, s.b) {
            None => true,
            Some(opp) => opp.iter().any(|&v| {
                if v < 3 {
                    return false;
                }
                let q = dt.p[v];
                let d = (a.0 - q.0) * (b.0 - q.0) + (a.1 - q.1) * (b.1 - q.1);
                d < -1e-12 * ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2))
            }),
        }
    };
    let min_sin = 20f64.to_radians().sin();
    let tiny = h * 1e-3;
    let mut rounds = 0;
    loop {
        rounds += 1;
        // split encroached edge pieces until none is left
        let mut changed = true;
        let mut guard = 0;
        while changed && dt.p.len() < max_pts {
            changed = false;
            guard += 1;
            let mut k = 0;
            while k < segs.len() && dt.p.len() < max_pts {
                let s = segs[k];
                let len2 = (dt.p[s.a].0 - dt.p[s.b].0).powi(2) + (dt.p[s.a].1 - dt.p[s.b].1).powi(2);
                if len2 > tiny * tiny && encroached(&dt, &s) {
                    split(&mut dt, &mut segs, k);
                    changed = true;
                } else {
                    k += 1;
                }
            }
            if guard > 200 {
                break;
            }
        }
        if dt.p.len() >= max_pts || rounds > 10_000 {
            break;
        }
        // bad triangles inside the domain
        let is_bad = |dt: &Dt, k: usize| -> Option<f64> {
            let t = &dt.tris[k];
            if !t.alive || t.v.iter().any(|&v| v < 3) {
                return None;
            }
            let [a, b, c] = t.v.map(|v| dt.p[v]);
            let l = [(b.0 - c.0).hypot(b.1 - c.1), (c.0 - a.0).hypot(c.1 - a.1), (a.0 - b.0).hypot(a.1 - b.1)];
            let lmax = l[0].max(l[1]).max(l[2]);
            let lmin = l[0].min(l[1]).min(l[2]);
            let area2 = orient(a, b, c).abs();
            // smallest angle: sin θ = 2·area / (product of the two longer sides)
            let sin_min = area2 / (l[0] * l[1] * l[2] / lmin);
            let too_big = lmax > h * 1.0001;
            let skinny = sin_min < min_sin && lmin > tiny;
            if !(too_big || skinny) {
                return None;
            }
            let cen = ((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0);
            if inside(cen) == 0 {
                return None;
            }
            Some(lmax)
        };
        let mut bad: Vec<(f64, usize)> = (0..dt.tris.len()).filter_map(|k| is_bad(&dt, k).map(|l| (l, k))).collect();
        if bad.is_empty() {
            break;
        }
        bad.sort_by(|x, y| y.0.total_cmp(&x.0));
        let mut inserted = 0;
        for (_, k) in bad {
            if dt.p.len() >= max_pts {
                break;
            }
            // the slot may hold another triangle by now
            if is_bad(&dt, k).is_none() {
                continue;
            }
            let t = dt.tris[k];
            let [a, b, c] = t.v.map(|v| dt.p[v]);
            let cc = circumcenter(a, b, c);
            if !cc.0.is_finite() || !cc.1.is_finite() {
                continue;
            }
            // does the circumcentre encroach an edge piece?
            let hits: Vec<usize> = (0..segs.len())
                .filter(|&j| {
                    let (pa, pb) = (dt.p[segs[j].a], dt.p[segs[j].b]);
                    let d = (pa.0 - cc.0) * (pb.0 - cc.0) + (pa.1 - cc.1) * (pb.1 - cc.1);
                    d < 0.0
                })
                .collect();
            if !hits.is_empty() {
                for j in hits {
                    let s = segs[j];
                    let len2 = (dt.p[s.a].0 - dt.p[s.b].0).powi(2) + (dt.p[s.a].1 - dt.p[s.b].1).powi(2);
                    if len2 > tiny * tiny {
                        split(&mut dt, &mut segs, j);
                        inserted += 1;
                    }
                }
                continue;
            }
            if inside(cc) == 0 {
                continue;
            }
            dt.insert(cc);
            inserted += 1;
        }
        if inserted == 0 {
            break;
        }
    }
    // keep the triangles inside the domain
    let mut idx = vec![NONE; dt.p.len()];
    let mut p = Vec::new();
    let mut t = Vec::new();
    let mut tface = Vec::new();
    for tri in dt.tris.iter().filter(|t| t.alive && t.v.iter().all(|&v| v >= 3)) {
        let [a, b, c] = tri.v.map(|v| dt.p[v]);
        let f = inside(((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0));
        if f == 0 {
            continue;
        }
        let v = tri.v.map(|v| {
            if idx[v] == NONE {
                idx[v] = p.len();
                p.push(from(dt.p[v]));
            }
            idx[v]
        });
        t.push(v);
        tface.push(f);
    }
    if t.is_empty() {
        return Err(Error::msg("generateMesh: the geometry has no area to mesh"));
    }
    let segs: Vec<Seg> = segs.into_iter().filter(|s| idx[s.a] != NONE && idx[s.b] != NONE).map(|s| Seg { a: idx[s.a], b: idx[s.b], ..s }).collect();
    // exact positions of the boundary vertices
    for s in &segs {
        p[s.a] = g.edges[s.edge].at(s.sa);
        p[s.b] = g.edges[s.edge].at(s.sb);
    }
    let nv = p.len();
    Ok(Mesh { p, nv, t, tface, segs, mid: vec![], seg_mid: vec![], order: 1, hmax })
}

/// Split every triangle into four (vertices at edge midpoints, on the curve for boundary
/// pieces). Works on the corner mesh; the result has order 1.
pub fn refine_uniform(m: &Mesh, g: &Geometry) -> Mesh {
    let mut p: Vec<Pt> = m.p[..m.nv].to_vec();
    let mut seg_of: HashMap<(usize, usize), usize> = HashMap::new();
    for (k, s) in m.segs.iter().enumerate() {
        seg_of.insert((s.a.min(s.b), s.a.max(s.b)), k);
    }
    let mut midpt: HashMap<(usize, usize), usize> = HashMap::new();
    let mut segs = Vec::with_capacity(2 * m.segs.len());
    for s in &m.segs {
        let sm = (s.sa + s.sb) / 2.0;
        let k = p.len();
        p.push(g.edges[s.edge].at(sm));
        midpt.insert((s.a.min(s.b), s.a.max(s.b)), k);
        segs.push(Seg { b: k, sb: sm, ..*s });
        segs.push(Seg { a: k, sa: sm, ..*s });
    }
    let mut t = Vec::with_capacity(4 * m.t.len());
    let mut tface = Vec::with_capacity(4 * m.t.len());
    for (e, tri) in m.t.iter().enumerate() {
        let mut mids = [0usize; 3];
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            let key = (a.min(b), a.max(b));
            mids[i] = *midpt.entry(key).or_insert_with(|| {
                p.push(((m.p[a].0 + m.p[b].0) / 2.0, (m.p[a].1 + m.p[b].1) / 2.0));
                p.len() - 1
            });
        }
        let [a, b, c] = *tri;
        let [ab, bc, ca] = mids;
        for nt in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            t.push(nt);
            tface.push(m.tface[e]);
        }
    }
    let nv = p.len();
    Mesh { p, nv, t, tface, segs, mid: vec![], seg_mid: vec![], order: 1, hmax: m.hmax / 2.0 }
}

/// Refine the marked triangles of a linear mesh by bisection: each marked triangle has its
/// longest edge split, and every triangle with a split edge also has its longest edge split
/// (repeated until consistent), so the mesh stays conforming and the angles do not degrade
/// (longest-edge bisection, as in Rivara's method). A triangle is then cut into 2, 3 or 4.
/// New boundary vertices lie on the curves.
pub fn refine_marked(m: &Mesh, g: &Geometry, marked: &[bool]) -> Mesh {
    let lin = linear(m);
    let key = |a: usize, b: usize| (a.min(b), a.max(b));
    let len2 = |a: usize, b: usize| {
        let (p, q) = (lin.p[a], lin.p[b]);
        (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)
    };
    // the longest edge of each triangle, as its local index i (edge i → i+1); ties by node numbers
    let longest: Vec<usize> = lin
        .t
        .iter()
        .map(|t| {
            (0..3)
                .max_by(|&i, &j| {
                    let (a, b) = (t[i], t[(i + 1) % 3]);
                    let (c, d) = (t[j], t[(j + 1) % 3]);
                    len2(a, b).total_cmp(&len2(c, d)).then(key(c, d).cmp(&key(a, b)))
                })
                .expect("three edges")
        })
        .collect();
    let mut split: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for (e, t) in lin.t.iter().enumerate() {
        if marked.get(e).copied().unwrap_or(false) {
            let i = longest[e];
            split.insert(key(t[i], t[(i + 1) % 3]));
        }
    }
    loop {
        let mut more = false;
        for (e, t) in lin.t.iter().enumerate() {
            let i = longest[e];
            let lk = key(t[i], t[(i + 1) % 3]);
            if !split.contains(&lk) && (0..3).any(|j| split.contains(&key(t[j], t[(j + 1) % 3]))) {
                split.insert(lk);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    // new vertices
    let mut p = lin.p.clone();
    let mut mid: HashMap<(usize, usize), usize> = HashMap::new();
    let mut segs = Vec::with_capacity(lin.segs.len() + 16);
    for s in &lin.segs {
        let k = key(s.a, s.b);
        if split.contains(&k) {
            let sm = (s.sa + s.sb) / 2.0;
            let v = p.len();
            p.push(g.edges[s.edge].at(sm));
            mid.insert(k, v);
            segs.push(Seg { b: v, sb: sm, ..*s });
            segs.push(Seg { a: v, sa: sm, ..*s });
        } else {
            segs.push(*s);
        }
    }
    let mut keys: Vec<(usize, usize)> = split.iter().copied().filter(|k| !mid.contains_key(k)).collect();
    keys.sort_unstable();
    for k in keys {
        let v = p.len();
        p.push(((lin.p[k.0].0 + lin.p[k.1].0) / 2.0, (lin.p[k.0].1 + lin.p[k.1].1) / 2.0));
        mid.insert(k, v);
    }
    let mut t = Vec::with_capacity(lin.t.len() + 2 * split.len());
    let mut tface = Vec::with_capacity(t.capacity());
    for (e, tri) in lin.t.iter().enumerate() {
        let i = longest[e];
        // rotate so that the longest edge is a–b
        let (a, b, c) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
        let face = lin.tface[e];
        let Some(&mab) = mid.get(&key(a, b)) else {
            t.push(*tri);
            tface.push(face);
            continue;
        };
        // the two halves a–mab–c and mab–b–c; each may have its other edge split too
        for (x, y) in [(c, a), (b, c)] {
            // half (mab, …): triangle [a, mab, c] has edges a–mab, mab–c, c–a; [mab, b, c] has b–c
            let half = if (x, y) == (c, a) { [a, mab, c] } else { [mab, b, c] };
            match mid.get(&key(x, y)) {
                Some(&mxy) => {
                    if (x, y) == (c, a) {
                        t.push([a, mab, mxy]);
                        t.push([mxy, mab, c]);
                    } else {
                        t.push([mab, b, mxy]);
                        t.push([mab, mxy, c]);
                    }
                    tface.push(face);
                    tface.push(face);
                }
                None => {
                    t.push(half);
                    tface.push(face);
                }
            }
        }
    }
    let nv = p.len();
    Mesh { p, nv, t, tface, segs, mid: vec![], seg_mid: vec![], order: 1, hmax: lin.hmax }
}

/// Add midside nodes (on the curve for boundary pieces): quadratic elements.
pub fn make_quadratic(m: &mut Mesh, g: &Geometry) {
    if m.order == 2 {
        return;
    }
    m.p.truncate(m.nv);
    let mut midpt: HashMap<(usize, usize), usize> = HashMap::new();
    m.seg_mid = Vec::with_capacity(m.segs.len());
    for s in &m.segs {
        let k = m.p.len();
        m.p.push(g.edges[s.edge].at((s.sa + s.sb) / 2.0));
        midpt.insert((s.a.min(s.b), s.a.max(s.b)), k);
        m.seg_mid.push(k);
    }
    m.mid = Vec::with_capacity(m.t.len());
    for tri in &m.t {
        let mut mids = [0usize; 3];
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            mids[i] = *midpt.entry((a.min(b), a.max(b))).or_insert_with(|| {
                m.p.push(((m.p[a].0 + m.p[b].0) / 2.0, (m.p[a].1 + m.p[b].1) / 2.0));
                m.p.len() - 1
            });
        }
        m.mid.push(mids);
    }
    m.order = 2;
}

/// The linear (corner) mesh of a mesh.
pub fn linear(m: &Mesh) -> Mesh {
    let mut l = m.clone();
    l.p.truncate(l.nv);
    l.mid.clear();
    l.seg_mid.clear();
    l.order = 1;
    l
}

/// Minimum angle of the mesh in degrees (for tests and quality reports).
pub fn min_angle(m: &Mesh) -> f64 {
    let mut best = 180.0f64;
    for tri in &m.t {
        let q = tri.map(|v| m.p[v]);
        for i in 0..3 {
            let (a, b, c) = (q[i], q[(i + 1) % 3], q[(i + 2) % 3]);
            let (ux, uy, vx, vy) = (b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1);
            let ang = (ux * vy - uy * vx).abs().atan2(ux * vx + uy * vy).to_degrees();
            best = best.min(ang);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::super::geom::{decsg, Shape};
    use super::*;

    fn square() -> Geometry {
        decsg(&[Shape::Polygon(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])], None, &[]).unwrap()
    }

    #[test]
    fn square_mesh_covers_the_area() {
        let g = square();
        let m = generate(&g, 0.1).unwrap();
        let area: f64 = (0..m.t.len()).map(|e| m.area(e)).sum();
        assert!((area - 1.0).abs() < 1e-12, "area {area}");
        assert!((0..m.t.len()).all(|e| m.area(e) > 0.0));
        assert!(min_angle(&m) > 19.0, "min angle {}", min_angle(&m));
        let lmax = m.t.iter().flat_map(|t| (0..3).map(move |i| (t[i], t[(i + 1) % 3]))).map(|(a, b)| (m.p[a].0 - m.p[b].0).hypot(m.p[a].1 - m.p[b].1)).fold(0.0, f64::max);
        assert!(lmax <= 0.1 * 1.001, "longest edge {lmax}");
    }

    #[test]
    fn marked_refinement_stays_conforming() {
        let g = square();
        let mut m = generate(&g, 0.3).unwrap();
        let area0: f64 = (0..m.t.len()).map(|e| m.area(e)).sum();
        for _ in 0..6 {
            // refine near the corner (0, 0)
            let marked: Vec<bool> = (0..m.t.len()).map(|e| m.t[e].iter().any(|&v| m.p[v].0.hypot(m.p[v].1) < 0.2)).collect();
            m = refine_marked(&m, &g, &marked);
        }
        let area: f64 = (0..m.t.len()).map(|e| m.area(e)).sum();
        assert!((area - area0).abs() < 1e-12 && (0..m.t.len()).all(|e| m.area(e) > 0.0));
        // conforming: every interior edge is shared by exactly two triangles
        let mut count: HashMap<(usize, usize), usize> = HashMap::new();
        for t in &m.t {
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                *count.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let boundary = count.values().filter(|&&c| c == 1).count();
        assert_eq!(boundary, m.segs.len());
        assert!(count.values().all(|&c| c <= 2));
        assert!(min_angle(&m) > 10.0, "{}", min_angle(&m));
    }

    #[test]
    fn annulus_has_a_hole() {
        let g = decsg(
            &[Shape::Ellipse { c: (0.0, 0.0), a: 1.0, b: 1.0, rot: 0.0 }, Shape::Ellipse { c: (0.0, 0.0), a: 0.5, b: 0.5, rot: 0.0 }],
            Some("C1-C2"),
            &["C1".into(), "C2".into()],
        )
        .unwrap();
        assert_eq!(g.edges.len(), 8);
        let m = generate(&g, 0.1).unwrap();
        let area: f64 = (0..m.t.len()).map(|e| m.area(e)).sum();
        let exact = std::f64::consts::PI * 0.75;
        assert!((area - exact).abs() < 0.02, "area {area}");
        // no vertex inside the hole
        assert!(m.p.iter().all(|p| p.0.hypot(p.1) > 0.5 - 1e-9));
        let r = refine_uniform(&m, &g);
        let area2: f64 = (0..r.t.len()).map(|e| r.area(e)).sum();
        assert!((area2 - exact).abs() < (area - exact).abs() / 3.0);
    }
}
