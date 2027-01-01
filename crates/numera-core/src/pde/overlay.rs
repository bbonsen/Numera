//! Shared faces triangulated differently (what CAD exports of touching bodies give): the
//! coplanar, overlapping triangles of different closed parts are cut along each other so that
//! both parts end up with the same triangles there, and the surface becomes conforming.
//!
//! For each plane holding overlapping triangles (which are of different parts: those of one
//! closed part never overlap), every triangle T is replaced by its
//! pieces: T ∩ U for every overlapping triangle U of another part (convex, by clipping), and
//! T less all of them (convex pieces, one half-plane at a time). A piece shared by two parts is
//! the same polygon from either side; it is triangulated as a fan from its lowest-numbered vertex
//! after the vertices are merged, so both parts get the same triangles (and the duplicates are
//! dropped afterwards). Then every triangle with a vertex inside one of its edges (a T-junction,
//! in the plane or at its border with the rest of the part) is split at it until none is left.

use super::solid::P3;
use std::collections::HashMap;

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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

type P2 = [f64; 2];

fn cross2(o: P2, a: P2, b: P2) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn area2(p: &[P2]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1]).sum::<f64>() / 2.0
}

/// The part of a convex polygon on the left of a → b (or on the right, `left` false).
fn clip(poly: &[P2], a: P2, b: P2, left: bool, eps: f64) -> Vec<P2> {
    let side = |q: P2| {
        let s = cross2(a, b, q);
        if left { s } else { -s }
    };
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let (sp, sq) = (side(p), side(q));
        if sp >= -eps {
            out.push(p);
        }
        if (sp > eps && sq < -eps) || (sp < -eps && sq > eps) {
            let t = sp / (sp - sq);
            out.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
        }
    }
    out
}

fn intersect(poly: &[P2], tri: &[P2; 3], eps: f64) -> Vec<P2> {
    let mut out = poly.to_vec();
    for k in 0..3 {
        if out.len() < 3 {
            return vec![];
        }
        out = clip(&out, tri[k], tri[(k + 1) % 3], true, eps);
    }
    out
}

/// A convex polygon less a triangle: up to three convex pieces.
fn subtract(poly: &[P2], tri: &[P2; 3], eps: f64) -> Vec<Vec<P2>> {
    let mut pieces = Vec::new();
    let mut inside = poly.to_vec();
    for k in 0..3 {
        if inside.len() < 3 {
            break;
        }
        let outside = clip(&inside, tri[k], tri[(k + 1) % 3], false, eps);
        if outside.len() >= 3 {
            pieces.push(outside);
        }
        inside = clip(&inside, tri[k], tri[(k + 1) % 3], true, eps);
    }
    pieces
}

/// Vertices merged within a tolerance (a grid of cells of 4·tol, the 27 around a point searched).
struct Verts<'a> {
    p: &'a mut Vec<P3>,
    tol: f64,
    grid: HashMap<[i64; 3], Vec<usize>>,
}

impl Verts<'_> {
    fn key(&self, q: P3) -> [i64; 3] {
        q.map(|x| (x / (4.0 * self.tol)).floor() as i64)
    }
    fn index(&mut self, q: P3) -> usize {
        let k = self.key(q);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    if let Some(v) = self.grid.get(&[k[0] + x, k[1] + y, k[2] + z]) {
                        if let Some(&i) = v.iter().find(|&&i| norm(sub(self.p[i], q)) <= self.tol) {
                            return i;
                        }
                    }
                }
            }
        }
        self.p.push(q);
        let i = self.p.len() - 1;
        self.grid.entry(k).or_default().push(i);
        i
    }
}

/// Cut coplanar overlapping triangles of different parts along each other and remove the
/// T-junctions that leaves. `tol` is the vertex tolerance (1e-9 of the size). Returns whether
/// anything changed.
pub(super) fn conform(p: &mut Vec<P3>, t: &mut Vec<[usize; 3]>, tol: f64) -> bool {
    let nt = t.len();
    // (triangles of one closed part never overlap: overlapping coplanar ones are of different parts)
    // planes: the unit normal up to sign, and the offset
    let size = tol / 1e-9;
    let mut planes: HashMap<[i64; 4], Vec<usize>> = HashMap::new();
    let mut normal = vec![[0.0; 3]; nt];
    for (i, tri) in t.iter().enumerate() {
        let n = cross(sub(p[tri[1]], p[tri[0]]), sub(p[tri[2]], p[tri[0]]));
        let l = norm(n);
        if l == 0.0 {
            continue;
        }
        let mut n = n.map(|x| x / l);
        let first = n.iter().copied().find(|x| x.abs() > 1e-9).unwrap_or(1.0);
        if first < 0.0 {
            n = n.map(|x| -x);
        }
        normal[i] = n;
        let d = dot(n, p[tri[0]]);
        let key = [(n[0] * 1e6).round() as i64, (n[1] * 1e6).round() as i64, (n[2] * 1e6).round() as i64, (d / (1e-7 * size)).round() as i64];
        planes.entry(key).or_default().push(i);
    }
    let eps = 1e-9 * size;
    let area_eps = 1e-12 * size * size;
    let mut verts = Verts { p, tol, grid: HashMap::new() };
    for i in 0..verts.p.len() {
        let k = verts.key(verts.p[i]);
        verts.grid.entry(k).or_default().push(i);
    }
    let mut replaced: HashMap<usize, Vec<[usize; 3]>> = HashMap::new();
    let mut keys: Vec<&[i64; 4]> = planes.keys().collect();
    keys.sort();
    for key in keys {
        let group = &planes[key];
        if group.len() < 2 {
            continue;
        }
        // a frame in the plane
        let n = normal[group[0]];
        let u = {
            let a = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            let c = cross(n, a);
            c.map(|x| x / norm(c))
        };
        let v = cross(n, u);
        let o = verts.p[t[group[0]][0]];
        let to2 = |q: P3| -> P2 { [dot(sub(q, o), u), dot(sub(q, o), v)] };
        // each triangle counter-clockwise in the frame (flipped: its own orientation is the other way)
        let tri2: Vec<([P2; 3], bool)> = group
            .iter()
            .map(|&i| {
                let c = t[i].map(|k| to2(verts.p[k]));
                if cross2(c[0], c[1], c[2]) < 0.0 { ([c[0], c[2], c[1]], true) } else { (c, false) }
            })
            .collect();
        let bbox = |c: &[P2; 3]| {
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for q in c {
                for k in 0..2 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
            (lo, hi)
        };
        let boxes: Vec<(P2, P2)> = tri2.iter().map(|(c, _)| bbox(c)).collect();
        // candidates by a sweep in x (a large flat face has many triangles)
        let mut by_x: Vec<usize> = (0..group.len()).collect();
        by_x.sort_by(|&a, &b| boxes[a].0[0].total_cmp(&boxes[b].0[0]));
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); group.len()];
        for (r, &a) in by_x.iter().enumerate() {
            for &b in &by_x[r + 1..] {
                if boxes[b].0[0] >= boxes[a].1[0] - eps {
                    break;
                }
                near[a].push(b);
                near[b].push(a);
            }
        }
        for (gi, &i) in group.iter().enumerate() {
            let (ti, flip) = &tri2[gi];
            let mut cand = near[gi].clone();
            cand.sort_unstable();
            let others: Vec<usize> = cand
                .into_iter()
                .filter(|&gj| {
                    let j = group[gj];
                    j != i
                        && (0..2).all(|k| boxes[gj].0[k] < boxes[gi].1[k] - eps && boxes[gi].0[k] < boxes[gj].1[k] - eps)
                        && area2(&intersect(ti, &tri2[gj].0, eps)).abs() > area_eps
                })
                .collect();
            if others.is_empty() {
                continue;
            }
            // the same triangle in the other part: nothing to cut
            if others.len() == 1 {
                let mut a = t[i];
                let mut b = t[group[others[0]]];
                a.sort_unstable();
                b.sort_unstable();
                if a == b {
                    continue;
                }
            }
            let mut pieces: Vec<Vec<P2>> = others.iter().map(|&gj| intersect(ti, &tri2[gj].0, eps)).collect();
            let mut rest = vec![ti.to_vec()];
            for &gj in &others {
                rest = rest.iter().flat_map(|q| subtract(q, &tri2[gj].0, eps)).collect();
            }
            pieces.extend(rest);
            let mut out = Vec::new();
            for piece in pieces.iter().filter(|q| q.len() >= 3 && area2(q).abs() > area_eps) {
                let mut idx: Vec<usize> = piece.iter().map(|q| verts.index([0, 1, 2].map(|k| o[k] + q[0] * u[k] + q[1] * v[k]))).collect();
                idx.dedup();
                while idx.len() > 1 && idx[0] == idx[idx.len() - 1] {
                    idx.pop();
                }
                if idx.len() < 3 {
                    continue;
                }
                // a fan from the lowest-numbered vertex, counter-clockwise
                let s = (0..idx.len()).min_by_key(|&k| idx[k]).expect("a piece has vertices");
                idx.rotate_left(s);
                for k in 1..idx.len() - 1 {
                    let tri = [idx[0], idx[k], idx[k + 1]];
                    let c = tri.map(|m| to2(verts.p[m]));
                    if cross2(c[0], c[1], c[2]).abs() / 2.0 <= area_eps {
                        continue;
                    }
                    out.push(if *flip { [tri[0], tri[2], tri[1]] } else { tri });
                }
            }
            replaced.insert(i, out);
        }
    }
    if replaced.is_empty() {
        return false;
    }
    let mut new_t: Vec<[usize; 3]> = Vec::with_capacity(t.len());
    for (i, tri) in t.iter().enumerate() {
        match replaced.get(&i) {
            Some(r) => new_t.extend_from_slice(r),
            None => new_t.push(*tri),
        }
    }
    *t = new_t;
    split_t_junctions(verts.p, t, tol);
    true
}

/// Split every triangle at a vertex lying inside one of its edges, until none does.
fn split_t_junctions(p: &[P3], t: &mut Vec<[usize; 3]>, tol: f64) {
    let mean: f64 = t.iter().map(|tri| norm(sub(p[tri[1]], p[tri[0]]))).sum::<f64>() / t.len().max(1) as f64;
    let cell = mean.max(tol * 10.0);
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let key = |q: P3| q.map(|x| (x / cell).floor() as i64);
    let used: std::collections::HashSet<usize> = t.iter().flatten().copied().collect();
    for &i in &used {
        grid.entry(key(p[i])).or_default().push(i);
    }
    // the lowest-numbered vertex strictly inside edge a–b
    let inside = |a: usize, b: usize| -> Option<usize> {
        let (pa, pb) = (p[a], p[b]);
        let d = sub(pb, pa);
        let l2 = dot(d, d);
        let (ka, kb) = (key(pa), key(pb));
        let lo = [0, 1, 2].map(|k| ka[k].min(kb[k]) - 1);
        let hi = [0, 1, 2].map(|k| ka[k].max(kb[k]) + 1);
        let mut best: Option<usize> = None;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    for &m in grid.get(&[x, y, z]).into_iter().flatten() {
                        if m == a || m == b || best.is_some_and(|bm| bm <= m) {
                            continue;
                        }
                        let w = sub(p[m], pa);
                        let s = dot(w, d) / l2;
                        if s <= 1e-9 || s >= 1.0 - 1e-9 {
                            continue;
                        }
                        if norm(cross(d, w)) / l2.sqrt() <= 10.0 * tol {
                            best = Some(m);
                        }
                    }
                }
            }
        }
        best
    };
    // each triangle's pieces in its place (cell numbers follow the order of the triangles)
    let given = std::mem::take(t);
    let mut guard = 0usize;
    for tri in given {
        let mut todo = vec![tri];
        while let Some(tri) = todo.pop() {
            guard += 1;
            let hit = if guard > 50_000_000 { None } else { (0..3).filter_map(|k| inside(tri[k], tri[(k + 1) % 3]).map(|m| (m, k))).min() };
            match hit {
                Some((m, k)) => {
                    let (a, b, c) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
                    todo.push([m, b, c]);
                    todo.push([a, m, c]);
                }
                None => t.push(tri),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_pieces_cover_the_polygon() {
        let sq: Vec<P2> = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let tri: [P2; 3] = [[1.0, 1.0], [3.0, 1.0], [1.0, 3.0]];
        let inter = intersect(&sq, &tri, 1e-12);
        let rest = subtract(&sq, &tri, 1e-12);
        let total = area2(&inter) + rest.iter().map(|q| area2(q)).sum::<f64>();
        assert!((area2(&inter) - 1.0).abs() < 1e-12 && (total - 4.0).abs() < 1e-12, "{} {total}", area2(&inter));
    }
}
