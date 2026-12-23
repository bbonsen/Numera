//! Tetrahedral meshes in 3-D (`tetramesh`, and the PDE session's 3-D results): the outer
//! surface coloured by one value per node, and slice planes through the mesh with the values
//! interpolated on them. Both become a 3-D layer of triangles ([`Surface`] with `tri`).

use super::layer::Surface;
use std::collections::HashMap;

/// The faces that belong to one tetrahedron only: the outside of the mesh.
pub fn boundary(t: &[[usize; 4]]) -> Vec<[usize; 3]> {
    boundary_owned(t).into_iter().map(|(f, _)| f).collect()
}

/// The outside faces, each with the number of the tetrahedron it belongs to.
pub fn boundary_owned(t: &[[usize; 4]]) -> Vec<([usize; 3], usize)> {
    let mut count: HashMap<[usize; 3], (usize, [usize; 3], usize)> = HashMap::new();
    for (k, e) in t.iter().enumerate() {
        for skip in 0..4 {
            let f: Vec<usize> = (0..4).filter(|&i| i != skip).map(|i| e[i]).collect();
            let face = [f[0], f[1], f[2]];
            let mut key = face;
            key.sort_unstable();
            count.entry(key).or_insert((0, face, k)).0 += 1;
        }
    }
    let mut out: Vec<([usize; 3], usize)> = count.into_values().filter(|(n, _, _)| *n == 1).map(|(_, f, k)| (f, k)).collect();
    // the same order every time (a HashMap has none), for the same drawing
    out.sort_unstable();
    out
}

/// 10-node (quadratic) tetrahedra as eight linear ones each, so that values at the midside
/// nodes show. Node order as in MATLAB: corners 1–4, then the midsides of edges 12, 23, 13,
/// 14, 24, 34.
pub fn split_quadratic(t: &[[usize; 10]]) -> Vec<[usize; 4]> {
    let mut out = Vec::with_capacity(8 * t.len());
    for e in t {
        let [a, b, c, d, ab, bc, ac, ad, bd, cd] = *e;
        // the corners, then the octahedron left in the middle cut along ac–bd
        out.extend([[a, ab, ac, ad], [ab, b, bc, bd], [ac, bc, c, cd], [ad, bd, cd, d]]);
        out.extend([[ac, bd, ab, bc], [ac, bd, bc, cd], [ac, bd, cd, ad], [ac, bd, ad, ab]]);
    }
    out
}

fn layer(x: Vec<f64>, y: Vec<f64>, z: Vec<f64>, tri: Vec<[usize; 3]>, c: Vec<f64>) -> Surface {
    Surface { x, y, z, tri, cdata: c, az: -37.5, el: 30.0, ..Default::default() }
}

/// The outer surface of the mesh, coloured by `c` (one value per node; empty: by height).
pub fn surface(p: &[[f64; 3]], t: &[[usize; 4]], c: &[f64]) -> Surface {
    let col = |k: usize| p.iter().map(|q| q[k]).collect::<Vec<f64>>();
    layer(col(0), col(1), col(2), boundary(t), c.to_vec())
}

/// The outer surface coloured flat by `c`, one value per tetrahedron: each outside face takes
/// the value of the tetrahedron it belongs to (its corners are its own points).
pub fn surface_by_element(p: &[[f64; 3]], t: &[[usize; 4]], c: &[f64]) -> Surface {
    let faces = boundary_owned(t);
    let (mut x, mut y, mut z, mut v) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut tri = Vec::with_capacity(faces.len());
    for (f, k) in faces {
        let base = x.len();
        for q in f {
            x.push(p[q][0]);
            y.push(p[q][1]);
            z.push(p[q][2]);
            v.push(c.get(k).copied().unwrap_or(f64::NAN));
        }
        tri.push([base, base + 1, base + 2]);
    }
    layer(x, y, z, tri, v)
}

/// The cut of the mesh by the plane where coordinate `axis` (0, 1, 2 for x, y, z) is `at`,
/// as triangles with the values `c` interpolated along the edges of the tetrahedra.
pub fn slice(p: &[[f64; 3]], t: &[[usize; 4]], c: &[f64], axis: usize, at: f64) -> Surface {
    slice_with(p, t, axis, at, |_, k| c.get(k).copied().unwrap_or(f64::NAN))
}

/// A cut as [`slice`], each piece flat in the value of its tetrahedron (`c` per tetrahedron).
pub fn slice_by_element(p: &[[f64; 3]], t: &[[usize; 4]], c: &[f64], axis: usize, at: f64) -> Surface {
    slice_with(p, t, axis, at, |e, _| c.get(e).copied().unwrap_or(f64::NAN))
}

/// The cut, with `value(tetrahedron, point)` interpolated along the edges.
fn slice_with(p: &[[f64; 3]], t: &[[usize; 4]], axis: usize, at: f64, value: impl Fn(usize, usize) -> f64) -> Surface {
    let (mut x, mut y, mut z, mut v) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut tri = Vec::new();
    for (ei, e) in t.iter().enumerate() {
        let value = |k: usize| value(ei, k);
        // a node on the plane counts as above it, so a face lying in the plane is drawn once,
        // from the tetrahedron below it
        let above: Vec<bool> = e.iter().map(|&k| p[k][axis] >= at).collect();
        let mut cut: Vec<([f64; 3], f64)> = Vec::with_capacity(4);
        for i in 0..4 {
            for j in i + 1..4 {
                let (a, b) = (e[i], e[j]);
                if above[i] == above[j] {
                    continue;
                }
                let (da, db) = (p[a][axis] - at, p[b][axis] - at);
                let s = if da == db { 0.0 } else { da / (da - db) };
                // on the plane exactly, not off it by rounding
                let q = [0, 1, 2].map(|k| if k == axis { at } else { p[a][k] + s * (p[b][k] - p[a][k]) });
                cut.push((q, value(a) + s * (value(b) - value(a))));
            }
        }
        if cut.len() < 3 {
            continue;
        }
        // four points (a quadrilateral): in order around their middle, in the plane
        let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
        let mid = [u, w].map(|k| cut.iter().map(|(q, _)| q[k]).sum::<f64>() / cut.len() as f64);
        cut.sort_by(|a, b| {
            let ang = |q: &[f64; 3]| (q[w] - mid[1]).atan2(q[u] - mid[0]);
            ang(&a.0).total_cmp(&ang(&b.0))
        });
        let base = x.len();
        for (q, val) in &cut {
            x.push(q[0]);
            y.push(q[1]);
            z.push(q[2]);
            v.push(*val);
        }
        for k in 1..cut.len() - 1 {
            tri.push([base, base + k, base + k + 1]);
        }
    }
    Surface { smooth: true, ..layer(x, y, z, tri, v) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quadratic_tetrahedron_is_eight_that_fill_it() {
        let p: [[f64; 3]; 4] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mid = |i: usize, j: usize| [(p[i][0] + p[j][0]) / 2.0, (p[i][1] + p[j][1]) / 2.0, (p[i][2] + p[j][2]) / 2.0];
        let mut all = p.to_vec();
        all.extend([mid(0, 1), mid(1, 2), mid(0, 2), mid(0, 3), mid(1, 3), mid(2, 3)]);
        let parts = split_quadratic(&[[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]]);
        let vol = |t: &[usize; 4]| {
            let (a, b, c, d) = (all[t[0]], all[t[1]], all[t[2]], all[t[3]]);
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
            (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])).abs() / 6.0
        };
        assert_eq!(parts.len(), 8);
        assert!(parts.iter().all(|t| vol(t) > 1e-12));
        assert!((parts.iter().map(vol).sum::<f64>() - 1.0 / 6.0).abs() < 1e-12);
        // the outside is the four faces, four triangles each
        assert_eq!(boundary(&parts).len(), 16);
    }

    /// The unit cube split into six tetrahedra around the diagonal (0,0,0)–(1,1,1).
    fn cube() -> (Vec<[f64; 3]>, Vec<[usize; 4]>) {
        let p: Vec<[f64; 3]> = (0..8).map(|k| [(k & 1) as f64, (k >> 1 & 1) as f64, (k >> 2 & 1) as f64]).collect();
        let t = vec![[0, 1, 3, 7], [0, 1, 5, 7], [0, 2, 3, 7], [0, 2, 6, 7], [0, 4, 5, 7], [0, 4, 6, 7]];
        (p, t)
    }

    #[test]
    fn the_outside_of_a_cube_is_twelve_triangles() {
        let (_, t) = cube();
        assert_eq!(boundary(&t).len(), 12);
    }

    #[test]
    fn a_slice_carries_the_values_across() {
        let (p, t) = cube();
        // c = x: on the plane x = 0.25 every point has the value 0.25
        let c: Vec<f64> = p.iter().map(|q| q[0]).collect();
        let s = slice(&p, &t, &c, 0, 0.25);
        assert!(!s.tri.is_empty());
        assert!(s.x.iter().all(|x| (x - 0.25).abs() < 1e-12));
        assert!(s.cdata.iter().all(|v| (v - 0.25).abs() < 1e-12));
        // the cut covers the whole 1×1 square
        let area: f64 = s
            .tri
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|k| (s.y[k], s.z[k]));
                ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0
            })
            .sum();
        assert!((area - 1.0).abs() < 1e-9, "{area}");
        // a plane through nodes is drawn once
        let s = slice(&p, &t, &c, 2, 0.0);
        let area: f64 = s
            .tri
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|k| (s.x[k], s.y[k]));
                ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0
            })
            .sum();
        assert!(area <= 1.0 + 1e-9, "{area}");
    }
}
