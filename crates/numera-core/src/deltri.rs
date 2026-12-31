//! The `delaunayTriangulation` object, 2-D (with constrained edges) or 3-D, and its
//! functions: `pointLocation`, `nearestNeighbor`, `convexHull`, `edges`, `neighbors`,
//! `vertexAttachments`, `circumcenter`, `isInterior`; also `delaunayn` and the 3-D `delaunay`.
//!
//! Constrained edges are inserted into the Delaunay triangulation by flipping the edges
//! they cross (Sloan's algorithm), then the new edges are flipped back towards Delaunay
//! without crossing a constraint. A constraint through another point is split there; where
//! two constraints cross, the crossing point is added after the given points and both are
//! split there, as MATLAB does.

use crate::delaunay3::{orient, tetrahedralize, Tet3};
use crate::error::{Error, Result};
use crate::everyday_numeric::num;
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::scattered::{Tri2, NONE};
use crate::value::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

#[derive(Debug)]
enum Mesh {
    Two { tri: Tri2, cons: Vec<[usize; 2]> },
    Three(Tet3),
}

#[derive(Clone, Debug)]
struct DelTri(Rc<Mesh>);

impl DelTri {
    fn dim(&self) -> usize {
        match &*self.0 {
            Mesh::Two { .. } => 2,
            Mesh::Three(_) => 3,
        }
    }
    fn npoints(&self) -> usize {
        match &*self.0 {
            Mesh::Two { tri, .. } => tri.x.len(),
            Mesh::Three(m) => m.p.len(),
        }
    }
    /// The elements (triangles or tetrahedra), zero-based.
    fn elements(&self) -> Vec<Vec<usize>> {
        match &*self.0 {
            Mesh::Two { tri, .. } => tri.t.iter().map(|t| t.to_vec()).collect(),
            Mesh::Three(m) => m.t.iter().map(|t| t.to_vec()).collect(),
        }
    }
    fn neighbours(&self) -> Vec<Vec<usize>> {
        match &*self.0 {
            Mesh::Two { tri, .. } => tri.nb.iter().map(|t| t.to_vec()).collect(),
            Mesh::Three(m) => m.nb.iter().map(|t| t.to_vec()).collect(),
        }
    }
    fn point(&self, i: usize) -> Vec<f64> {
        match &*self.0 {
            Mesh::Two { tri, .. } => vec![tri.x[i], tri.y[i]],
            Mesh::Three(m) => m.p[i].to_vec(),
        }
    }
}

/// One-based indices as an m×k matrix.
fn index_matrix(rows: &[Vec<usize>], k: usize) -> Matrix {
    let m = rows.len();
    Matrix::new(m, k, (0..k).flat_map(|c| rows.iter().map(move |r| if r[c] == NONE { f64::NAN } else { (r[c] + 1) as f64 })).collect())
}

/// Distinct points in order of first appearance, and where each input point went.
fn dedupe(cols: &[Vec<f64>], name: &str) -> Result<(Vec<Vec<f64>>, Vec<usize>)> {
    let n = cols[0].len();
    let mut at: HashMap<Vec<u64>, usize> = HashMap::new();
    let mut out: Vec<Vec<f64>> = vec![Vec::new(); cols.len()];
    let mut map = Vec::with_capacity(n);
    for i in 0..n {
        let p: Vec<f64> = cols.iter().map(|c| c[i] + 0.0).collect();
        if !p.iter().all(|v| v.is_finite()) {
            return Err(Error::msg(format!("{name}: the points must be finite")));
        }
        let key: Vec<u64> = p.iter().map(|v| v.to_bits()).collect();
        let k = *at.entry(key).or_insert_with(|| {
            for (d, v) in p.iter().enumerate() {
                out[d].push(*v);
            }
            out[0].len() - 1
        });
        map.push(k);
    }
    Ok((out, map))
}

fn tet_points(cols: &[Vec<f64>]) -> Vec<[f64; 3]> {
    (0..cols[0].len()).map(|i| [cols[0][i], cols[1][i], cols[2][i]]).collect()
}

/// The 3-D point columns of delaunay(x, y, z) / delaunay(P) / delaunayn(P).
fn xyz_args(a: &[Value], name: &str) -> Result<Vec<Vec<f64>>> {
    let first = a.first().ok_or_else(|| Error::msg(format!("{name} needs points")))?.to_matrix()?;
    if a.len() >= 3 && a[2].text().is_none() {
        let (y, z) = (a[1].to_matrix()?, a[2].to_matrix()?);
        if first.numel() != y.numel() || first.numel() != z.numel() {
            return Err(Error::msg(format!("{name}: x, y and z must have the same number of elements")));
        }
        return Ok(vec![first.data.to_vec(), y.data.to_vec(), z.data.into_vec()]);
    }
    if first.cols != 3 {
        return Err(Error::msg(format!("{name} needs x, y and z, or an n×3 matrix of points")));
    }
    let n = first.rows;
    Ok((0..3).map(|c| first.data[c * n..(c + 1) * n].to_vec()).collect())
}

/// delaunay(x, y, z) and delaunayn(P) for 3-D points: tetrahedra in the input's numbering.
pub(crate) fn delaunay3_call(a: &[Value], name: &str) -> Result<Vec<Value>> {
    let cols = xyz_args(a, name)?;
    let (u, map) = dedupe(&cols, name)?;
    // the first input index of each distinct point
    let mut first = vec![NONE; u[0].len()];
    for (i, &k) in map.iter().enumerate() {
        if first[k] == NONE {
            first[k] = i;
        }
    }
    let m = tetrahedralize(&tet_points(&u)).map_err(|e| Error::msg(format!("{name}: {e}")))?;
    let rows: Vec<Vec<usize>> = m.t.iter().map(|t| t.iter().map(|&v| first[v]).collect()).collect();
    Ok(vec![num(index_matrix(&rows, 4))])
}

// ---------------------------------------------------------------- constrained edges

fn orient2(t: &Tri2, a: usize, b: usize, c: usize) -> f64 {
    (t.x[b] - t.x[a]) * (t.y[c] - t.y[a]) - (t.y[b] - t.y[a]) * (t.x[c] - t.x[a])
}

/// Whether segments ab and cd cross at a point inside both.
fn crosses(t: &Tri2, a: usize, b: usize, c: usize, d: usize) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let (o1, o2) = (orient2(t, a, b, c), orient2(t, a, b, d));
    let (o3, o4) = (orient2(t, c, d, a), orient2(t, c, d, b));
    o1 * o2 < 0.0 && o3 * o4 < 0.0
}

fn incircle(t: &Tri2, a: usize, b: usize, c: usize, d: usize) -> f64 {
    let (ax, ay) = (t.x[a] - t.x[d], t.y[a] - t.y[d]);
    let (bx, by) = (t.x[b] - t.x[d], t.y[b] - t.y[d]);
    let (cx, cy) = (t.x[c] - t.x[d], t.y[c] - t.y[d]);
    (ax * ax + ay * ay) * (bx * cy - cx * by) - (bx * bx + by * by) * (ax * cy - cx * ay) + (cx * cx + cy * cy) * (ax * by - bx * ay)
}

/// The two triangles on edge uv: (k1 with u→v, its third corner p; k2 with v→u, its third corner q).
fn edge_tris(t: &[[usize; 3]], u: usize, v: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut one, mut two) = (None, None);
    for (k, tr) in t.iter().enumerate() {
        for i in 0..3 {
            let (a, b, c) = (tr[i], tr[(i + 1) % 3], tr[(i + 2) % 3]);
            if a == u && b == v {
                one = Some((k, c));
            } else if a == v && b == u {
                two = Some((k, c));
            }
        }
    }
    let ((k1, p), (k2, q)) = (one?, two?);
    Some((k1, p, k2, q))
}

fn has_edge(t: &[[usize; 3]], u: usize, v: usize) -> bool {
    t.iter().any(|tr| (0..3).any(|i| (tr[i] == u && tr[(i + 1) % 3] == v) || (tr[i] == v && tr[(i + 1) % 3] == u)))
}

fn key(u: usize, v: usize) -> (usize, usize) {
    (u.min(v), u.max(v))
}

/// Where constraints cross, add the crossing point (after the others, as MATLAB does) and
/// split both constraints there.
fn split_crossings(x: &mut Vec<f64>, y: &mut Vec<f64>, given: &[[usize; 2]]) -> Vec<[usize; 2]> {
    let mut segs: Vec<[usize; 2]> = given.iter().copied().filter(|e| e[0] != e[1]).collect();
    let o = |x: &[f64], y: &[f64], a: usize, b: usize, c: usize| (x[b] - x[a]) * (y[c] - y[a]) - (y[b] - y[a]) * (x[c] - x[a]);
    let mut guard = 0;
    'scan: loop {
        guard += 1;
        if guard > 10 * (segs.len() + 1).pow(2) {
            break;
        }
        for i in 0..segs.len() {
            for j in 0..i {
                let ([a, b], [c, d]) = (segs[i], segs[j]);
                if a == c || a == d || b == c || b == d {
                    continue;
                }
                let (o1, o2, o3, o4) = (o(x, y, a, b, c), o(x, y, a, b, d), o(x, y, c, d, a), o(x, y, c, d, b));
                if !(o1 * o2 < 0.0 && o3 * o4 < 0.0) {
                    continue;
                }
                // ab meets cd at a + t (b − a), t = o3 / (o3 − o4)
                let t = o3 / (o3 - o4);
                x.push(x[a] + t * (x[b] - x[a]));
                y.push(y[a] + t * (y[b] - y[a]));
                let p = x.len() - 1;
                segs[i] = [a, p];
                segs[j] = [c, p];
                segs.push([p, b]);
                segs.push([p, d]);
                continue 'scan;
            }
        }
        break;
    }
    segs
}

/// Insert the constraints (zero-based point pairs) into a Delaunay triangulation.
fn constrain(tri: Tri2, given: &[[usize; 2]]) -> Result<(Tri2, Vec<[usize; 2]>)> {
    let n = tri.x.len();
    let mut t = tri.t.clone();
    // split constraints at the points they pass through
    let mut segs: Vec<[usize; 2]> = Vec::new();
    for &[a, b] in given {
        if a == b {
            continue;
        }
        let (dx, dy) = (tri.x[b] - tri.x[a], tri.y[b] - tri.y[a]);
        let len2 = dx * dx + dy * dy;
        let mut on: Vec<(f64, usize)> = (0..n)
            .filter(|&v| v != a && v != b)
            .filter_map(|v| {
                let s = ((tri.x[v] - tri.x[a]) * dx + (tri.y[v] - tri.y[a]) * dy) / len2;
                let off = orient2(&tri, a, b, v).abs() / len2.sqrt();
                (s > 0.0 && s < 1.0 && off <= 1e-12 * len2.sqrt()).then_some((s, v))
            })
            .collect();
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut prev = a;
        for (_, v) in on {
            segs.push([prev, v]);
            prev = v;
        }
        segs.push([prev, b]);
    }
    let mut fixed: HashSet<(usize, usize)> = HashSet::new();
    for (i, &[a, b]) in segs.iter().enumerate() {
        for &[c, d] in &segs[..i] {
            if crosses(&tri, a, b, c, d) {
                return Err(Error::msg(format!("delaunayTriangulation: constrained edges {}–{} and {}–{} cross; crossing constraints are not supported", a + 1, b + 1, c + 1, d + 1)));
            }
        }
    }
    for &[a, b] in &segs {
        if !has_edge(&t, a, b) {
            // the edges that cross ab
            let mut cross: VecDeque<(usize, usize)> = VecDeque::new();
            let mut seen = HashSet::new();
            for tr in &t {
                for i in 0..3 {
                    let (u, v) = (tr[i], tr[(i + 1) % 3]);
                    if seen.insert(key(u, v)) && crosses(&tri, a, b, u, v) {
                        cross.push_back((u, v));
                    }
                }
            }
            let mut made: Vec<(usize, usize)> = Vec::new();
            let mut guard = 0;
            while let Some((u, v)) = cross.pop_front() {
                guard += 1;
                if guard > 100 * (t.len() + 10) {
                    return Err(Error::msg("delaunayTriangulation: could not insert a constrained edge"));
                }
                let Some((k1, p, k2, q)) = edge_tris(&t, u, v) else { continue };
                // the quadrilateral u q v p must be convex to flip uv into pq
                let convex = orient2(&tri, p, q, u) * orient2(&tri, p, q, v) < 0.0;
                if !convex {
                    cross.push_back((u, v));
                    continue;
                }
                t[k1] = [u, q, p];
                t[k2] = [q, v, p];
                if crosses(&tri, a, b, p, q) {
                    cross.push_back((p, q));
                } else {
                    made.push((p, q));
                }
            }
            fixed.insert(key(a, b));
            // flip the new edges back towards Delaunay, never a constraint
            let mut changed = true;
            let mut rounds = 0;
            while changed && rounds < 100 {
                changed = false;
                rounds += 1;
                for e in made.iter_mut() {
                    let (u, v) = *e;
                    if fixed.contains(&key(u, v)) {
                        continue;
                    }
                    let Some((k1, p, k2, q)) = edge_tris(&t, u, v) else { continue };
                    if incircle(&tri, u, v, p, q) > 1e-14 && orient2(&tri, p, q, u) * orient2(&tri, p, q, v) < 0.0 {
                        t[k1] = [u, q, p];
                        t[k2] = [q, v, p];
                        *e = (p, q);
                        changed = true;
                    }
                }
            }
        } else {
            fixed.insert(key(a, b));
        }
    }
    Ok((Tri2::from_triangles(tri.x, tri.y, t), segs))
}

/// Inside the regions the constraints bound: crossing a constraint from outside the hull
/// toggles in and out (nested loops alternate), as MATLAB's isInterior.
fn interior(tri: &Tri2, cons: &[[usize; 2]]) -> Vec<bool> {
    let fixed: HashSet<(usize, usize)> = cons.iter().map(|c| key(c[0], c[1])).collect();
    let m = tri.t.len();
    let mut level = vec![usize::MAX; m];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let edge = |k: usize, i: usize| key(tri.t[k][(i + 1) % 3], tri.t[k][(i + 2) % 3]);
    for k in 0..m {
        for (i, &n) in tri.nb[k].iter().enumerate() {
            if n == NONE {
                let l = usize::from(fixed.contains(&edge(k, i)));
                if l < level[k] {
                    level[k] = l;
                }
            }
        }
    }
    // 0-1 breadth-first search: crossing a constraint costs one
    let mut order: Vec<usize> = (0..m).filter(|&k| level[k] != usize::MAX).collect();
    order.sort_by_key(|&k| level[k]);
    queue.extend(order);
    while let Some(k) = queue.pop_front() {
        for (i, &n) in tri.nb[k].iter().enumerate() {
            if n == NONE {
                continue;
            }
            let w = usize::from(fixed.contains(&edge(k, i)));
            if level[k] + w < level[n] {
                level[n] = level[k] + w;
                if w == 0 { queue.push_front(n) } else { queue.push_back(n) }
            }
        }
    }
    level.iter().map(|&l| l != usize::MAX && l % 2 == 1).collect()
}

// ---------------------------------------------------------------- construction

fn delaunay_triangulation(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = "delaunayTriangulation";
    if a.is_empty() {
        return Ok(vec![object_val(DelTri(Rc::new(Mesh::Two { tri: Tri2::new(vec![], vec![]), cons: vec![] })))]);
    }
    let mats: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
    let vector = |m: &Matrix| m.rows == 1 || m.cols == 1;
    // (P), (P, C), (x, y), (x, y, C), (x, y, z)
    let p = &mats[0];
    let (cols, cons): (Vec<Vec<f64>>, Option<&Matrix>) = if mats.len() <= 2 && !vector(p) && (p.cols == 2 || p.cols == 3) {
        if p.cols == 3 && mats.len() == 2 {
            return Err(Error::msg(format!("{name}: constrained edges are for 2-D points only")));
        }
        let n = p.rows;
        ((0..p.cols).map(|c| p.data[c * n..(c + 1) * n].to_vec()).collect(), mats.get(1))
    } else if mats.len() >= 2 && mats.len() <= 3 {
        let (x, y) = (&mats[0], &mats[1]);
        if x.numel() != y.numel() {
            return Err(Error::msg(format!("{name}: x and y must have the same number of elements")));
        }
        match mats.get(2) {
            Some(z) if vector(z) && z.numel() == x.numel() && z.cols != 2 => (vec![x.data.to_vec(), y.data.to_vec(), z.data.to_vec()], None),
            c => (vec![x.data.to_vec(), y.data.to_vec()], c),
        }
    } else {
        return Err(Error::msg(format!("{name}(P), (P, C), (x, y), (x, y, C) or (x, y, z)")));
    };
    let (u, map) = dedupe(&cols, name)?;
    if cols.len() == 3 {
        let m = tetrahedralize(&tet_points(&u)).map_err(|e| Error::msg(format!("{name}: {e}")))?;
        return Ok(vec![object_val(DelTri(Rc::new(Mesh::Three(m))))]);
    }
    let Some(c) = cons.filter(|c| !c.is_empty()) else {
        let tri = Tri2::new(u[0].clone(), u[1].clone());
        return Ok(vec![object_val(DelTri(Rc::new(Mesh::Two { tri, cons: vec![] })))]);
    };
    if c.cols != 2 {
        return Err(Error::msg(format!("{name}: the constraints C are an m×2 matrix of point indices")));
    }
    let n = map.len();
    let mut given = Vec::with_capacity(c.rows);
    for r in 0..c.rows {
        let mut e = [0; 2];
        for (j, slot) in e.iter_mut().enumerate() {
            let v = c.get(r, j);
            if !(v >= 1.0 && v.fract() == 0.0 && v as usize <= n) {
                return Err(Error::msg(format!("{name}: constraint {} names point {v}, but there are {n} points", r + 1)));
            }
            *slot = map[v as usize - 1];
        }
        given.push(e);
    }
    let (mut x, mut y) = (u[0].clone(), u[1].clone());
    let given = split_crossings(&mut x, &mut y, &given);
    let tri = Tri2::new(x, y);
    let (tri, segs) = constrain(tri, &given)?;
    Ok(vec![object_val(DelTri(Rc::new(Mesh::Two { tri, cons: segs })))])
}

fn dt_arg(a: &[Value], name: &str) -> Result<DelTri> {
    a.first().and_then(object_ref::<DelTri>).ok_or_else(|| Error::msg(format!("{name} needs a delaunayTriangulation first")).hint("DT = delaunayTriangulation(x, y)"))
}

/// Query points as separate coordinates or an m×d matrix.
fn query_points(a: &[Value], d: usize, name: &str) -> Result<Vec<Vec<f64>>> {
    if a.len() == 1 {
        let p = a[0].to_matrix()?;
        if p.cols != d {
            return Err(Error::msg(format!("{name}(DT, Q) needs an m×{d} matrix of points")));
        }
        let n = p.rows;
        return Ok((0..n).map(|i| (0..d).map(|c| p.data[c * n + i]).collect()).collect());
    }
    if a.len() != d {
        return Err(Error::msg(format!("{name} needs query points: {name}(DT, Q) or {d} coordinate arrays")));
    }
    let m: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
    let n = m[0].numel();
    if m.iter().any(|c| c.numel() != n) {
        return Err(Error::msg(format!("{name}: the coordinate arrays must have the same number of elements")));
    }
    Ok((0..n).map(|i| m.iter().map(|c| c.data[i]).collect()).collect())
}

fn indices_at(v: Option<&Value>, count: usize, what: &str, name: &str) -> Result<Vec<usize>> {
    match v {
        None => Ok((0..count).collect()),
        Some(v) => v
            .to_matrix()?
            .data
            .iter()
            .map(|&k| if k >= 1.0 && k.fract() == 0.0 && (k as usize) <= count { Ok(k as usize - 1) } else { Err(Error::msg(format!("{name}: {k} is not a {what} index"))) })
            .collect(),
    }
}

fn point_location(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "pointLocation")?;
    let d = dt.dim();
    let q = query_points(&a[1..], d, "pointLocation")?;
    let mut hint = 0;
    let (mut ti, mut bc) = (Vec::new(), Vec::new());
    for p in &q {
        let found = match &*dt.0 {
            Mesh::Two { tri, .. } => tri.locate(p[0], p[1], &mut hint).map(|(k, b)| (k, b.to_vec())),
            Mesh::Three(m) => m.locate([p[0], p[1], p[2]], &mut hint).map(|(k, b)| (k, b.to_vec())),
        };
        match found {
            Some((k, b)) => {
                ti.push((k + 1) as f64);
                bc.push(b);
            }
            None => {
                ti.push(f64::NAN);
                bc.push(vec![f64::NAN; d + 1]);
            }
        }
    }
    let m = ti.len();
    let mut out = vec![num(Matrix::col_vec(ti))];
    if nargout > 1 {
        out.push(num(Matrix::new(m, d + 1, (0..=d).flat_map(|c| bc.iter().map(move |b| b[c])).collect())));
    }
    Ok(out)
}

fn nearest_neighbor(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "nearestNeighbor")?;
    let q = query_points(&a[1..], dt.dim(), "nearestNeighbor")?;
    let pts: Vec<Vec<f64>> = (0..dt.npoints()).map(|i| dt.point(i)).collect();
    let (mut vi, mut dist) = (Vec::new(), Vec::new());
    for p in &q {
        let best = pts.iter().enumerate().filter(|_| p.iter().all(|v| v.is_finite())).map(|(i, x)| (i, x.iter().zip(p).map(|(a, b)| (a - b).powi(2)).sum::<f64>())).min_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((i, d2)) => {
                vi.push((i + 1) as f64);
                dist.push(d2.sqrt());
            }
            None => {
                vi.push(f64::NAN);
                dist.push(f64::NAN);
            }
        }
    }
    let mut out = vec![num(Matrix::col_vec(vi))];
    if nargout > 1 {
        out.push(num(Matrix::col_vec(dist)));
    }
    Ok(out)
}

fn convex_hull(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "convexHull")?;
    match &*dt.0 {
        Mesh::Two { tri: t, .. } => {
            let mut next: HashMap<usize, usize> = HashMap::new();
            for (k, nb) in t.nb.iter().enumerate() {
                for i in 0..3 {
                    if nb[i] == NONE {
                        next.insert(t.t[k][(i + 1) % 3], t.t[k][(i + 2) % 3]);
                    }
                }
            }
            let Some(&start) = next.keys().min() else { return Ok(vec![num(Matrix::zeros(0, 1)), Value::scalar(0.0)]) };
            let mut ring = vec![start];
            let mut at = start;
            for _ in 0..next.len() {
                at = next[&at];
                ring.push(at);
                if at == start {
                    break;
                }
            }
            let area: f64 = ring.windows(2).map(|w| t.x[w[0]] * t.y[w[1]] - t.x[w[1]] * t.y[w[0]]).sum::<f64>() / 2.0;
            let mut out = vec![num(Matrix::col_vec(ring.iter().map(|&v| (v + 1) as f64).collect()))];
            if nargout > 1 {
                out.push(Value::scalar(area.abs()));
            }
            Ok(out)
        }
        Mesh::Three(m) => {
            let rows: Vec<Vec<usize>> = m.hull.iter().map(|f| f.to_vec()).collect();
            let mut out = vec![num(index_matrix(&rows, 3))];
            if nargout > 1 {
                let v: f64 = m.t.iter().map(|t| orient(m.p[t[0]], m.p[t[1]], m.p[t[2]], m.p[t[3]]) / 6.0).sum();
                out.push(Value::scalar(v));
            }
            Ok(out)
        }
    }
}

fn edges(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "edges")?;
    let mut e: Vec<(usize, usize)> = Vec::new();
    for el in dt.elements() {
        for i in 0..el.len() {
            for j in i + 1..el.len() {
                e.push(key(el[i], el[j]));
            }
        }
    }
    e.sort_unstable();
    e.dedup();
    let rows: Vec<Vec<usize>> = e.iter().map(|p| vec![p.0, p.1]).collect();
    Ok(vec![num(index_matrix(&rows, 2))])
}

fn neighbors(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "neighbors")?;
    let nb = dt.neighbours();
    let rows = indices_at(a.get(1), nb.len(), "triangle", "neighbors")?;
    let sel: Vec<Vec<usize>> = rows.iter().map(|&r| nb[r].clone()).collect();
    Ok(vec![num(index_matrix(&sel, dt.dim() + 1))])
}

fn vertex_attachments(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "vertexAttachments")?;
    let n = dt.npoints();
    let verts = indices_at(a.get(1), n, "vertex", "vertexAttachments")?;
    let mut at: Vec<Vec<f64>> = vec![Vec::new(); n];
    for (k, el) in dt.elements().iter().enumerate() {
        for &v in el {
            at[v].push((k + 1) as f64);
        }
    }
    let cells: Vec<Value> = verts.iter().map(|&v| num(Matrix::row_vec(at[v].clone()))).collect();
    let m = cells.len();
    Ok(vec![crate::containers::cell_val(crate::containers::CellArray::new(m, 1, cells))])
}

fn circumcenter(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "circumcenter")?;
    let els = dt.elements();
    let rows = indices_at(a.get(1), els.len(), "triangle", "circumcenter")?;
    let d = dt.dim();
    let (mut c, mut r) = (Vec::new(), Vec::new());
    for &k in &rows {
        let p: Vec<Vec<f64>> = els[k].iter().map(|&v| dt.point(v)).collect();
        // solve 2 (p_i − p_0)·c' = |p_i − p_0|² for c' = centre − p_0
        let mut m = Matrix::zeros(d, d);
        let mut rhs = Matrix::zeros(d, 1);
        for i in 0..d {
            let mut s = 0.0;
            for j in 0..d {
                let v = p[i + 1][j] - p[0][j];
                m.set(i, j, 2.0 * v);
                s += v * v;
            }
            rhs.set(i, 0, s);
        }
        let u = m.solve(&rhs).map(|u| u.data).unwrap_or_else(|_| vec![f64::NAN; d].into());
        c.push((0..d).map(|j| p[0][j] + u[j]).collect::<Vec<f64>>());
        r.push(u.iter().map(|v| v * v).sum::<f64>().sqrt());
    }
    let m = r.len();
    let mut out = vec![num(Matrix::new(m, d, (0..d).flat_map(|j| c.iter().map(move |row| row[j])).collect()))];
    if nargout > 1 {
        out.push(num(Matrix::col_vec(r)));
    }
    Ok(out)
}

fn is_interior(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let dt = dt_arg(&a, "isInterior")?;
    match &*dt.0 {
        Mesh::Two { tri, cons } if !cons.is_empty() => {
            let inside = interior(tri, cons);
            Ok(vec![Value::Bool(Matrix::col_vec(inside.iter().map(|&b| b as i32 as f64).collect()))])
        }
        _ => Err(Error::msg("isInterior needs a 2-D delaunayTriangulation with constrained edges that bound a region").hint("DT = delaunayTriangulation(P, C) with C the edges of a closed loop")),
    }
}

impl Object for DelTri {
    fn class(&self) -> &'static str {
        "delaunayTriangulation"
    }
    fn display(&self, name: &str) -> String {
        let cons = match &*self.0 {
            Mesh::Two { cons, .. } if !cons.is_empty() => format!("[{}×2 double]", cons.len()),
            _ => "[]".into(),
        };
        format!(
            "{name} =\n  delaunayTriangulation with properties:\n\n              Points: [{}×{} double]\n    ConnectivityList: [{}×{} double]\n         Constraints: {cons}\n",
            self.npoints(),
            self.dim(),
            self.elements().len(),
            self.dim() + 1
        )
    }
    fn describe(&self) -> String {
        format!("delaunayTriangulation, {} points, {} {}", self.npoints(), self.elements().len(), if self.dim() == 2 { "triangles" } else { "tetrahedra" })
    }
    fn property(&self, name: &str) -> Option<Value> {
        let d = self.dim();
        Some(match name {
            "Points" => {
                let n = self.npoints();
                num(Matrix::new(n, d, (0..d).flat_map(|j| (0..n).map(move |i| self.point(i)[j])).collect()))
            }
            "ConnectivityList" => num(index_matrix(&self.elements(), d + 1)),
            "Constraints" => match &*self.0 {
                Mesh::Two { cons, .. } if !cons.is_empty() => num(index_matrix(&cons.iter().map(|c| c.to_vec()).collect::<Vec<_>>(), 2)),
                _ => num(Matrix::zeros(0, 2)),
            },
            _ => return None,
        })
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    match name {
        "delaunayTriangulation" => Some(Some(3)),
        "pointLocation" | "nearestNeighbor" => Some(Some(4)),
        "convexHull" | "edges" | "isInterior" => Some(Some(1)),
        "neighbors" | "vertexAttachments" | "circumcenter" => Some(Some(2)),
        "delaunayn" => Some(Some(2)),
        _ => None,
    }
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "delaunayTriangulation",
        "DT = delaunayTriangulation(x, y) or delaunayTriangulation(P) — a Delaunay triangulation object (repeated points used once).\n  delaunayTriangulation(P, C) or (x, y, C) with constrained edges: C is m×2, one edge per row as point indices; the edges are\n  kept in the triangulation (a constraint through another point is split there; where constraints cross, the crossing point\n  is added to DT.Points after the given points and both constraints are split there).\n  delaunayTriangulation(x, y, z) or an n×3 P gives tetrahedra.\n  DT.Points (the distinct points), DT.ConnectivityList (one triangle per row, counter-clockwise; tetrahedra of positive volume),\n  DT.Constraints. Functions: pointLocation(DT, x, y[, z]) (the element holding each point, NaN outside; [ti, bc] also gives\n  barycentric coordinates), nearestNeighbor(DT, ...) ([vi, d] with the distance), [K, a] = convexHull(DT) (2-D: a closed loop of\n  vertex indices, counter-clockwise, and the area; 3-D: outward hull triangles and the volume), edges(DT), neighbors(DT[, ti])\n  (the element across the face opposite each vertex, NaN on the hull), vertexAttachments(DT[, vi]) (a cell array),\n  [C, r] = circumcenter(DT[, ti]), isInterior(DT) (2-D constrained: the triangles inside the loops the constraints bound).\n  The order of the elements can differ from MATLAB.",
        delaunay_triangulation,
    );
    it.register("pointLocation", "[ti, bc] = pointLocation(DT, x, y) (2-D), pointLocation(DT, x, y, z) (3-D) or pointLocation(DT, Q) — see delaunayTriangulation", point_location);
    it.register("nearestNeighbor", "[vi, d] = nearestNeighbor(DT, x, y[, z]) or nearestNeighbor(DT, Q) — the nearest vertex of a triangulation; see delaunayTriangulation", nearest_neighbor);
    it.register("convexHull", "[K, a] = convexHull(DT) — 2-D: the hull as a closed loop of vertex indices (counter-clockwise) and its area; 3-D: the outward hull triangles and the volume", convex_hull);
    it.register("edges", "E = edges(DT) — the edges of a triangulation, one per row [i j] with i < j, sorted", edges);
    it.register("neighbors", "N = neighbors(DT) or neighbors(DT, ti) — the elements across the faces opposite each vertex (NaN on the hull)", neighbors);
    it.register("vertexAttachments", "A = vertexAttachments(DT) or vertexAttachments(DT, vi) — the elements attached to each vertex, as a cell array of row vectors", vertex_attachments);
    it.register("circumcenter", "[C, r] = circumcenter(DT) or circumcenter(DT, ti) — the centre of each element's circumscribed circle or sphere (one row each) and its radius", circumcenter);
    it.register("isInterior", "tf = isInterior(DT) — for a 2-D delaunayTriangulation with constrained edges: true for the triangles inside the regions the\n  constraints bound (crossing a constraint from outside toggles in and out, so a loop inside a loop is a hole)", is_interior);
    it.register(
        "delaunayn",
        "T = delaunayn(P) — the Delaunay triangulation of the points in the rows of P: triangles for n×2, tetrahedra for n×3\n  (repeated points used once). delaunayn(P, options) accepts and ignores Qhull options. More than three dimensions are not supported.",
        |it, a, n| {
            let p = a.first().ok_or_else(|| Error::msg("delaunayn(P) needs an n×d matrix of points"))?.to_matrix()?;
            if a.len() > 1 && a[1].text().is_none() && !matches!(&a[1], Value::Cell(_)) {
                return Err(Error::msg("delaunayn(P, options): the options are text or a cell array of text"));
            }
            match p.cols {
                2 => it.call_named("delaunay", vec![a[0].clone()], n.max(1)),
                3 => delaunay3_call(&a[..1], "delaunayn"),
                d => Err(Error::msg(format!("delaunayn: {d}-D points are not supported (2-D and 3-D only)"))),
            }
        },
    );
}
