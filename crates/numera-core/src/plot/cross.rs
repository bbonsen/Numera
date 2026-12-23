//! Faces that cross each other (two slice planes through a mesh, two surfaces under `hold on`,
//! the faces of one `patch` or `trisurf` that pass through each other): the painter's sort
//! draws whole faces back to front, so a face that pierces another would be drawn wholly in
//! front of it or wholly behind. Each such face is cut along the plane of the face it crosses,
//! and the pieces are sorted on their own.

use std::collections::HashMap;

/// A face before it is projected: corners in data units, the layer it belongs to, and how it
/// is drawn.
#[derive(Clone, Debug)]
pub(crate) struct Face3 {
    pub pts: Vec<[f64; 3]>,
    pub group: usize,
    pub tc: f64,
    pub mesh: bool,
    pub smooth: bool,
    pub fill: Option<String>,
    /// Dark edges (between the faces of a solid), in data units.
    pub dark: Vec<[[f64; 3]; 2]>,
    /// `cut[k]`: the edge from corner k to k + 1 is a cut, not an edge of the face (no outline);
    /// empty: none are.
    pub cut: Vec<bool>,
    /// Opacity, 0–1 (1: opaque).
    pub alpha: f64,
}

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A plane through a polygon (Newell's normal, so a quad that is not quite flat gets a fair
/// one): unit normal and offset; None for a polygon of no area.
fn plane(p: &[V3]) -> Option<(V3, f64)> {
    let mut n = [0.0; 3];
    for k in 0..p.len() {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = dot(n, n).sqrt();
    if len < 1e-14 {
        return None;
    }
    let n = n.map(|v| v / len);
    let c = p.iter().fold([0.0; 3], |s, q| [s[0] + q[0], s[1] + q[1], s[2] + q[2]]).map(|v| v / p.len() as f64);
    Some((n, dot(n, c)))
}

/// Closer than this to a plane counts as on it (the box is 2 units across).
const EPS: f64 = 1e-9;

/// The span along `dir` of where polygon `p` meets the plane, or None when it does not reach
/// across it.
fn span_on_plane(p: &[V3], (n, d): (V3, f64), dir: V3) -> Option<(f64, f64)> {
    let s: Vec<f64> = p.iter().map(|&q| dot(n, q) - d).collect();
    if s.iter().all(|&v| v > -EPS) || s.iter().all(|&v| v < EPS) {
        return None;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for k in 0..p.len() {
        let (a, b) = (k, (k + 1) % p.len());
        let mut on = |q: V3| {
            let t = dot(q, dir);
            lo = lo.min(t);
            hi = hi.max(t);
        };
        if s[a].abs() <= EPS {
            on(p[a]);
        }
        if (s[a] > EPS && s[b] < -EPS) || (s[a] < -EPS && s[b] > EPS) {
            let t = s[a] / (s[a] - s[b]);
            on([0, 1, 2].map(|i| p[a][i] + t * (p[b][i] - p[a][i])));
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// Do the two polygons (box units) cross, each passing through the other?
fn crosses(a: &[V3], pa: (V3, f64), b: &[V3], pb: (V3, f64)) -> bool {
    let dir = cross(pa.0, pb.0);
    if dot(dir, dir) < 1e-18 {
        return false; // parallel planes
    }
    let (Some(sa), Some(sb)) = (span_on_plane(a, pb, dir), span_on_plane(b, pa, dir)) else { return false };
    sa.0.max(sb.0) < sa.1.min(sb.1) - EPS
}

/// Cut face `f` (its corners in box units are `b`) by the plane: the parts on the positive
/// and the negative side. The new edges along the plane are cuts.
fn split(f: &Face3, b: &[V3], (n, d): (V3, f64), unit: &dyn Fn(V3) -> V3) -> [Face3; 2] {
    let m = b.len();
    let s: Vec<f64> = b.iter().map(|&q| dot(n, q) - d).map(|v| if v.abs() <= EPS { 0.0 } else { v }).collect();
    let is_cut = |k: usize| f.cut.get(k).copied().unwrap_or(false);
    let mut out: [(Vec<V3>, Vec<bool>); 2] = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    for (side, (pts, cut)) in out.iter_mut().enumerate() {
        let sign = if side == 0 { 1.0 } else { -1.0 };
        let inside = |k: usize| sign * s[k] >= 0.0;
        for k in 0..m {
            let j = (k + 1) % m;
            let crossing = || {
                let t = s[k] / (s[k] - s[j]);
                [0, 1, 2].map(|i| f.pts[k][i] + t * (f.pts[j][i] - f.pts[k][i]))
            };
            match (inside(k), inside(j)) {
                (true, true) => {
                    pts.push(f.pts[k]);
                    cut.push(is_cut(k));
                }
                (true, false) => {
                    pts.push(f.pts[k]);
                    if s[k] == 0.0 {
                        // on the plane: from here the outline runs along it
                        cut.push(true);
                    } else {
                        cut.push(is_cut(k));
                        pts.push(crossing());
                        cut.push(true);
                    }
                }
                (false, true) if s[j] != 0.0 => {
                    pts.push(crossing());
                    cut.push(is_cut(k));
                }
                _ => {}
            }
        }
    }
    // dark edges go with the side they are on, cut where they cross
    let side_of = |sign: f64| -> Vec<[V3; 2]> {
        f.dark
            .iter()
            .filter_map(|&[a, c]| {
                let (da, dc) = (sign * (dot(n, unit(a)) - d), sign * (dot(n, unit(c)) - d));
                match (da >= -EPS, dc >= -EPS) {
                    (true, true) => Some([a, c]),
                    (false, false) => None,
                    _ => {
                        let t = da / (da - dc);
                        let mid = [0, 1, 2].map(|i| a[i] + t * (c[i] - a[i]));
                        Some(if da >= -EPS { [a, mid] } else { [mid, c] })
                    }
                }
            })
            .collect()
    };
    let [(p0, c0), (p1, c1)] = out;
    [Face3 { pts: p0, cut: c0, dark: side_of(1.0), ..f.clone() }, Face3 { pts: p1, cut: c1, dark: side_of(-1.0), ..f.clone() }]
}

/// At most this many pairs of faces are looked at; a scene with more is drawn as it is.
const MAX_PAIRS: usize = 400_000;

/// Do the faces share a corner (neighbours in one mesh, which meet but do not cross)?
fn neighbours(a: &[V3], b: &[V3]) -> bool {
    a.iter().any(|p| b.contains(p))
}

/// Cut every face that crosses another along that face's plane. `unit` maps data units to the
/// box (each axis −1…1), where the tests are made. Faces of one layer are tested against each
/// other too, unless `whole(group)` says that layer cannot cross itself (a height field over a
/// grid); faces that share a corner are taken to meet, not cross.
pub(crate) fn split_crossing(faces: Vec<Face3>, unit: impl Fn(V3) -> V3, whole: impl Fn(usize) -> bool) -> Vec<Face3> {
    let mut groups: Vec<usize> = faces.iter().map(|f| f.group).collect();
    groups.sort_unstable();
    groups.dedup();
    if groups.len() < 2 && groups.iter().all(|&g| whole(g)) {
        return faces;
    }
    let boxed: Vec<Vec<V3>> = faces.iter().map(|f| f.pts.iter().map(|&q| unit(q)).collect()).collect();
    let planes: Vec<Option<(V3, f64)>> = boxed.iter().map(|b| plane(b)).collect();
    // faces into the cells of a grid by their bounding boxes; pairs come from shared cells
    let cells = ((faces.len() as f64).cbrt().ceil() as usize).clamp(1, 32);
    let cell = |v: f64| (((v + 1.0) / 2.0 * cells as f64).floor().max(0.0) as usize).min(cells - 1);
    let mut grid: HashMap<(usize, usize, usize), Vec<usize>> = HashMap::new();
    let bbox: Vec<(V3, V3)> = boxed
        .iter()
        .map(|b| {
            let lo = b.iter().fold([f64::INFINITY; 3], |m, q| [m[0].min(q[0]), m[1].min(q[1]), m[2].min(q[2])]);
            let hi = b.iter().fold([f64::NEG_INFINITY; 3], |m, q| [m[0].max(q[0]), m[1].max(q[1]), m[2].max(q[2])]);
            (lo, hi)
        })
        .collect();
    for (i, (lo, hi)) in bbox.iter().enumerate() {
        for x in cell(lo[0])..=cell(hi[0]) {
            for y in cell(lo[1])..=cell(hi[1]) {
                for z in cell(lo[2])..=cell(hi[2]) {
                    grid.entry((x, y, z)).or_default().push(i);
                }
            }
        }
    }
    let overlap = |i: usize, j: usize| (0..3).all(|k| bbox[i].0[k] <= bbox[j].1[k] + EPS && bbox[j].0[k] <= bbox[i].1[k] + EPS);
    let mut against: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    let mut pairs = 0usize;
    let mut seen = std::collections::HashSet::new();
    for list in grid.values() {
        for (a, &i) in list.iter().enumerate() {
            for &j in &list[a + 1..] {
                let same = faces[i].group == faces[j].group;
                if (same && whole(faces[i].group)) || !overlap(i, j) || (same && neighbours(&faces[i].pts, &faces[j].pts)) || !seen.insert((i.min(j), i.max(j))) {
                    continue;
                }
                pairs += 1;
                if pairs > MAX_PAIRS {
                    return faces;
                }
                let (Some(pi), Some(pj)) = (planes[i], planes[j]) else { continue };
                if crosses(&boxed[i], pi, &boxed[j], pj) {
                    against[i].push(j);
                    against[j].push(i);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(faces.len());
    for (i, f) in faces.iter().enumerate() {
        if against[i].is_empty() {
            out.push(f.clone());
            continue;
        }
        let mut pieces = vec![(f.clone(), boxed[i].clone())];
        for &j in &against[i] {
            let pj = planes[j].expect("a plane");
            let mut next = Vec::with_capacity(pieces.len() + 1);
            for (piece, b) in pieces {
                let pp = plane(&b);
                if pp.is_some_and(|pp| crosses(&b, pp, &boxed[j], pj)) {
                    for half in split(&piece, &b, pj, &unit) {
                        if half.pts.len() >= 3 {
                            let hb: Vec<V3> = half.pts.iter().map(|&q| unit(q)).collect();
                            next.push((half, hb));
                        }
                    }
                } else {
                    next.push((piece, b));
                }
            }
            pieces = next;
        }
        out.extend(pieces.into_iter().map(|(p, _)| p));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(pts: Vec<V3>, group: usize) -> Face3 {
        Face3 { pts, group, tc: 0.5, mesh: false, smooth: false, fill: None, dark: vec![], cut: vec![], alpha: 1.0 }
    }

    #[test]
    fn two_crossing_squares_are_cut_in_halves() {
        // the plane z = 0 and the plane x = 0, both across the box
        let a = face(vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]], 0);
        let b = face(vec![[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0]], 1);
        let out = split_crossing(vec![a, b], |q| q, |_| false);
        assert_eq!(out.len(), 4);
        for f in &out {
            assert_eq!(f.pts.len(), 4);
            // one edge of each half lies on the other plane, and is not outlined
            assert_eq!(f.cut.iter().filter(|&&c| c).count(), 1, "{f:?}");
        }
        let area: f64 = out.iter().filter(|f| f.group == 0).map(|f| {
            let p = &f.pts;
            (p[2][0] - p[0][0]).abs() * (p[2][1] - p[0][1]).abs()
        }).sum();
        assert!((area - 4.0).abs() < 1e-12);
    }

    #[test]
    fn faces_that_only_touch_or_stay_apart_are_kept() {
        let a = face(vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]], 0);
        // above it, tilted, never reaching z = 0
        let b = face(vec![[-1.0, -1.0, 0.2], [1.0, 1.0, 0.9], [0.0, 1.0, 0.5]], 1);
        // standing on its edge: touches the plane z = 0 along y = -1 only
        let c = face(vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, -1.0, 1.0]], 2);
        // a neighbour of a in its own layer, folded down through the plane at their shared edge
        let d = face(vec![[1.0, -1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, -0.5]], 0);
        assert_eq!(split_crossing(vec![a, b, c, d], |q| q, |_| false).len(), 4);
    }

    #[test]
    fn faces_of_one_layer_are_cut_unless_it_cannot_cross_itself() {
        let a = face(vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]], 0);
        let b = face(vec![[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0]], 0);
        assert_eq!(split_crossing(vec![a.clone(), b.clone()], |q| q, |_| false).len(), 4);
        assert_eq!(split_crossing(vec![a, b], |q| q, |_| true).len(), 2);
    }

    #[test]
    fn a_triangle_piercing_a_square_is_cut_where_it_passes() {
        let sq = face(vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]], 0);
        let tri = face(vec![[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5], [0.0, 0.0, 0.5]], 1);
        let out = split_crossing(vec![sq, tri], |q| q, |_| false);
        let pieces: Vec<&Face3> = out.iter().filter(|f| f.group == 1).collect();
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().any(|f| f.pts.iter().all(|q| q[2] >= -1e-12)));
        assert!(pieces.iter().any(|f| f.pts.iter().all(|q| q[2] <= 1e-12)));
        // and the square is cut along the triangle's plane y = 0
        assert_eq!(out.iter().filter(|f| f.group == 0).count(), 2);
    }
}
