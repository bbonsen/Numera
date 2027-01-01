//! A general tetrahedral mesher for a solid bounded by a closed triangulated surface.
//!
//! 1. Sample the surface about h apart ([`TriSurface::sample`]: vertices, edges, a lattice
//!    inside each triangle) and fill the inside with a body-centred cubic lattice of
//!    spacing h, keeping only lattice points at least 0.5·h inside. (The BCC lattice has a
//!    unique Delaunay triangulation of well-shaped tetrahedra.) Under triangles much finer
//!    than h, layers of points grade from their size to h ([`TriSurface::graded`]), and the
//!    lattice starts beyond them.
//! 2. Delaunay-tetrahedralize all points ([`crate::delaunay3::tetrahedralize`], exact predicates)
//!    and keep the
//!    tetrahedra whose centroids are inside.
//! 3. Check the boundary: every boundary triangle of the kept set must join surface
//!    points and lie on the surface (within 2% of h), and the volume must be the
//!    surface's; if not, sample the surface twice as densely and start again (at most three
//!    times).
//! 4. Quality refinement: tetrahedra whose radius–edge ratio exceeds 2 get their
//!    circumcentre inserted, when it is inside and at least 0.5·h from the surface and
//!    0.35·h from every other point; then step 2 and 3 again (at most three rounds).
//! 5. Slivers (quality under 0.05) with a vertex inside: that vertex moves by up to
//!    0.125·h at random and the points are triangulated again, for as long as the worst
//!    tetrahedron improves (at most twelve rounds). A sliver whose four vertices are all
//!    on the surface (cocircular points across the inside, such as STL vertices on one
//!    plane) gets a new point near its centroid instead.
//!
//! Boundary triangles get the face of the nearest surface triangle.

use crate::delaunay3::circumcenter;
use super::solid::{finish_with, TetMesh, P3};
use super::surface::TriSurface;
use crate::error::{Error, Result};
use std::collections::HashMap;

fn dist2(a: P3, b: P3) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// A spatial hash for "is there a point within r".
struct Hash {
    cell: f64,
    map: HashMap<[i64; 3], Vec<P3>>,
}

impl Hash {
    fn new(cell: f64) -> Hash {
        Hash { cell, map: HashMap::new() }
    }
    fn key(&self, p: P3) -> [i64; 3] {
        p.map(|x| (x / self.cell).floor() as i64)
    }
    fn insert(&mut self, p: P3) {
        let k = self.key(p);
        self.map.entry(k).or_default().push(p);
    }
    fn near(&self, p: P3, r: f64) -> bool {
        let k = self.key(p);
        let reach = (r / self.cell).ceil() as i64;
        for x in -reach..=reach {
            for y in -reach..=reach {
                for z in -reach..=reach {
                    if let Some(v) = self.map.get(&[k[0] + x, k[1] + y, k[2] + z]) {
                        if v.iter().any(|&q| dist2(p, q) < r * r) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Tetrahedra of all points with centroids inside the surface, by more than 1e-6 of their
/// longest edge: a flat cap of four (nearly) coplanar surface points lying on the surface,
/// such as the corners of a planar quad of the STL, stays out.
fn inside_tets(s: &TriSurface, pts: &[P3], h: f64) -> Result<Vec<[usize; 4]>> {
    let d = crate::delaunay3::tetrahedralize(pts).map_err(|e| Error::msg(format!("generateMesh: {e}")))?;
    if let Some(&i) = d.skipped.first() {
        return Err(Error::msg(format!("generateMesh: internal error: point {i} repeated ({:?})", pts[i])));
    }
    let all = d.t;
    Ok(all
        .into_iter()
        .filter(|t| {
            let c = [0, 1, 2].map(|k| t.iter().map(|&v| pts[v][k]).sum::<f64>() / 4.0);
            let mut l: f64 = 0.0;
            for i in 0..4 {
                for j in i + 1..4 {
                    l = l.max(dist2(pts[t[i]], pts[t[j]]));
                }
            }
            s.outer(c) < -(1e-9 * h).max(1e-6 * l.sqrt())
        })
        .collect())
}

/// The boundary triangles of a set of tetrahedra.
fn boundary(t: &[[usize; 4]]) -> Vec<[usize; 3]> {
    let mut count: HashMap<[usize; 3], ([usize; 3], usize)> = HashMap::new();
    for tet in t {
        let [a, b, c, d] = *tet;
        for f in [[b, c, d], [a, d, c], [a, b, d], [a, c, b]] {
            let mut k = f;
            k.sort_unstable();
            count.entry(k).and_modify(|e| e.1 += 1).or_insert((f, 1));
        }
    }
    count.into_values().filter(|e| e.1 == 1).map(|e| e.0).collect()
}

/// Whether the boundary of the tetrahedra is the surface: every boundary triangle joins
/// surface points (indices below `nsurf`) and its centroid lies within 0.02·h of the surface.
/// … and their volume is the surface's (to 1e-6), which also catches tetrahedra that
/// overlap (a Delaunay triangulation folded by rounding in its predicates) and boundary
/// triangles that cut across a fold of the surface.
fn conforms(s: &TriSurface, pts: &[P3], t: &[[usize; 4]], nsurf: usize, h: f64) -> bool {
    let vol: f64 = t.iter().map(|q| super::solid::volume(pts[q[0]], pts[q[1]], pts[q[2]], pts[q[3]]).abs()).sum();
    let want = s.volume();
    if (vol - want).abs() > 1e-6 * want {
        return false;
    }
    let on_surface = |f: &[usize; 3]| {
        if f.iter().any(|&v| v >= nsurf) {
            return false;
        }
        let c = [0, 1, 2].map(|k| f.iter().map(|&v| pts[v][k]).sum::<f64>() / 3.0);
        s.distance(c).0.abs() <= 0.02 * h
    };
    if !boundary(t).iter().all(on_surface) {
        return false;
    }
    if s.shells.is_empty() {
        return true;
    }
    // several cells: each cell's tetrahedra fill it and end on surfaces
    let want = s.cell_volumes();
    let mut by_cell: Vec<Vec<[usize; 4]>> = vec![Vec::new(); want.len()];
    for q in t {
        let c = [0, 1, 2].map(|k| q.iter().map(|&v| pts[v][k]).sum::<f64>() / 4.0);
        by_cell[s.cell(c)].push(*q);
    }
    by_cell.iter().zip(&want).all(|(ts, &w)| {
        let vol: f64 = ts.iter().map(|q| super::solid::volume(pts[q[0]], pts[q[1]], pts[q[2]], pts[q[3]]).abs()).sum();
        (vol - w).abs() <= 1e-6 * want[0].max(w) && boundary(ts).iter().all(on_surface)
    })
}

/// Radius–edge ratio: circumradius over the shortest edge (√6/4 ≈ 0.61 at best).
fn radius_edge(p: [P3; 4]) -> (f64, Option<P3>) {
    let Some(c) = circumcenter(p[0], p[1], p[2], p[3]) else { return (f64::INFINITY, None) };
    let mut lmin = f64::INFINITY;
    for i in 0..4 {
        for j in i + 1..4 {
            lmin = lmin.min(dist2(p[i], p[j]));
        }
    }
    (dist2(c, p[0]).sqrt() / lmin.sqrt(), Some(c))
}

/// Surface samplings tried (each twice as dense as the last) before giving up.
const ATTEMPTS: usize = 4;

/// Tetrahedra below this quality (12V/(√2·Lmax³), 1 for the regular one) count as slivers.
const SLIVER: f64 = 0.05;

fn quality(p: [P3; 4]) -> f64 {
    let mut l: f64 = 0.0;
    for i in 0..4 {
        for j in i + 1..4 {
            l = l.max(dist2(p[i], p[j]));
        }
    }
    12.0 * super::solid::volume(p[0], p[1], p[2], p[3]) / (std::f64::consts::SQRT_2 * l.powf(1.5))
}

/// A tetrahedral mesh of the inside of a closed surface with edges of about h.
pub fn mesh_surface(s: &TriSurface, h: f64) -> Result<TetMesh> {
    mesh_surface_graded(s, h, true)
}

/// [`mesh_surface`], with or without the layers under a surface finer than h.
fn mesh_surface_graded(s: &TriSurface, h: f64, grade: bool) -> Result<TetMesh> {
    if h.is_nan() || h <= 0.0 || h.is_infinite() {
        return Err(Error::msg("generateMesh: Hmax must be a positive number"));
    }
    let (lo, hi) = s.extent();
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
    let est = s.volume() / (h * h * h) * 6.0;
    if est > 3.0e6 {
        return Err(Error::msg(format!("generateMesh: Hmax {h} would make about {est:.0} tetrahedra")).hint("a 3-D mesh grows with (size/Hmax)³: give a larger Hmax"));
    }
    // the interior lattice, shared by every attempt
    let mut lattice = Vec::new();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    };
    // a surface finer than h: layers that grade from it to h, and the lattice only beyond them
    let graded = if grade { s.graded(h) } else { vec![] };
    let mut grade_hash = Hash::new(h);
    for &q in &graded {
        grade_hash.insert(q);
    }
    lattice.extend_from_slice(&graded);
    let n: [usize; 3] = std::array::from_fn(|k| ((hi[k] - lo[k]) / h).ceil() as usize + 1);
    for k in 0..=n[2] {
        for j in 0..=n[1] {
            for i in 0..=n[0] {
                for off in [0.0, 0.5] {
                    let q = [lo[0] + (i as f64 + off) * h, lo[1] + (j as f64 + off) * h, lo[2] + (k as f64 + off) * h];
                    let q = q.map(|x| x + 1e-3 * h * rnd());
                    if s.well_inside(q, 0.5 * h) && (graded.is_empty() || !grade_hash.near(q, 0.6 * h)) {
                        lattice.push(q);
                    }
                }
            }
        }
    }
    let mut hs = h;
    for attempt in 0..ATTEMPTS {
        let surf = s.sample(hs);
        let mut nsurf = surf.len();
        let mut pts = surf;
        pts.extend_from_slice(&lattice);
        let mut t = inside_tets(s, &pts, h)?;
        if !conforms(s, &pts, &t, nsurf, h) {
            if attempt == ATTEMPTS - 1 {
                break;
            }
            hs /= 2.0;
            continue;
        }
        // quality refinement by circumcentres
        for _ in 0..3 {
            let mut near = Hash::new(0.35 * h);
            for &q in &pts {
                near.insert(q);
            }
            let mut added = 0;
            let mut bad: Vec<(f64, P3)> = t
                .iter()
                .filter_map(|tet| {
                    let (r, c) = radius_edge(tet.map(|v| pts[v]));
                    if r > 2.0 { c.map(|c| (r, c)) } else { None }
                })
                .collect();
            bad.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, c) in bad {
                if s.well_inside(c, 0.5 * h) && !near.near(c, 0.35 * h) {
                    near.insert(c);
                    pts.push(c);
                    added += 1;
                }
            }
            if added == 0 {
                break;
            }
            let t2 = inside_tets(s, &pts, h)?;
            if !conforms(s, &pts, &t2, nsurf, h) {
                // keep the last conforming mesh
                pts.truncate(pts.len() - added);
                break;
            }
            t = t2;
        }
        // slivers: move their inside vertices a little at random and triangulate again,
        // keeping a round only when the worst slivers get better
        let score = |pts: &[P3], t: &[[usize; 4]]| -> (usize, f64) {
            let qs: Vec<f64> = t.iter().map(|tet| quality(tet.map(|v| pts[v]))).collect();
            (qs.iter().filter(|&&q| q < SLIVER).count(), qs.iter().copied().fold(f64::INFINITY, f64::min))
        };
        let mut best = score(&pts, &t);
        for _ in 0..12 {
            if best.0 == 0 {
                break;
            }
            let slivers: Vec<[usize; 4]> = t.iter().copied().filter(|tet| quality(tet.map(|v| pts[v])) < SLIVER).collect();
            let mut movable: Vec<usize> = slivers.iter().flat_map(|tet| tet.iter().copied().filter(|&v| v >= nsurf)).collect();
            movable.sort_unstable();
            movable.dedup();
            let mut trial = pts.clone();
            // slivers of surface points only (four cocircular points across the inside):
            // a point near the centroid breaks the tie
            for tet in slivers.iter().filter(|tet| tet.iter().all(|&v| v < nsurf)) {
                let c = [0, 1, 2].map(|k| tet.iter().map(|&v| pts[v][k]).sum::<f64>() / 4.0 + 0.02 * h * rnd());
                if s.well_inside(c, 0.05 * h) {
                    trial.push(c);
                }
            }
            if movable.is_empty() && trial.len() == pts.len() {
                break;
            }
            for &v in &movable {
                for _ in 0..4 {
                    let q = [0, 1, 2].map(|k| pts[v][k] + 0.25 * h * rnd());
                    if s.well_inside(q, 0.3 * h) {
                        trial[v] = q;
                        break;
                    }
                }
            }
            // three collinear surface samples (along a straight edge) make a flat
            // tetrahedron whatever the fourth point: the middle one goes, unless it is a
            // vertex of the surface
            let mut gone = vec![false; nsurf];
            for tet in &slivers {
                let on: Vec<usize> = tet.iter().copied().filter(|&v| v < nsurf).collect();
                for a in 0..on.len() {
                    for b in a + 1..on.len() {
                        for c in b + 1..on.len() {
                            let tri = [on[a], on[b], on[c]];
                            let (p0, p1, p2) = (pts[tri[0]], pts[tri[1]], pts[tri[2]]);
                            let (u, w) = ([0, 1, 2].map(|k| p1[k] - p0[k]), [0, 1, 2].map(|k| p2[k] - p0[k]));
                            let cr = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
                            let l2 = dist2(p0, p1).max(dist2(p0, p2)).max(dist2(p1, p2));
                            if cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2] > 1e-12 * l2 * l2 {
                                continue;
                            }
                            // the middle one: opposite the longest side
                            let mid = if l2 == dist2(p1, p2) { tri[0] } else if l2 == dist2(p0, p2) { tri[1] } else { tri[2] };
                            if mid >= s.p.len() {
                                gone[mid] = true;
                            }
                        }
                    }
                }
            }
            let ndrop = gone.iter().filter(|&&g| g).count();
            let mut nsurf2 = nsurf;
            if ndrop > 0 {
                trial = trial.iter().enumerate().filter(|&(i, _)| i >= nsurf || !gone[i]).map(|(_, &q)| q).collect();
                nsurf2 -= ndrop;
            }
            let t2 = inside_tets(s, &trial, h)?;
            if !conforms(s, &trial, &t2, nsurf2, h) {
                continue;
            }
            let sc = score(&trial, &t2);
            if sc.1 > best.1 || (sc.0 < best.0 && sc.1 >= best.1) {
                best = sc;
                pts = trial;
                t = t2;
                nsurf = nsurf2;
            }
        }
        // drop unused points and renumber
        let mut map = vec![usize::MAX; pts.len()];
        let mut p = Vec::new();
        for tet in &t {
            for &v in tet {
                if map[v] == usize::MAX {
                    map[v] = p.len();
                    p.push(pts[v]);
                }
            }
        }
        let t: Vec<[usize; 4]> = t.iter().map(|tet| tet.map(|v| map[v])).collect();
        let _ = size;
        let mut m = finish_with(p, t, h, |c| s.face_at(c))?;
        if !s.shells.is_empty() {
            m.cell = m.t.iter().map(|tet| s.cell([0, 1, 2].map(|k| tet.iter().map(|&v| m.p[v][k]).sum::<f64>() / 4.0))).collect();
        }
        return Ok(m);
    }
    Err(Error::msg("generateMesh: could not recover the surface in the tetrahedral mesh").hint("try a smaller Hmax, or check the STL for thin features and self-intersections"))
}

#[cfg(test)]
mod tests {
    use super::super::solid::min_quality;
    use super::super::surface::tests::{box_tris, icosphere, l_prism, torus};
    use super::*;

    fn total(m: &TetMesh) -> f64 {
        (0..m.t.len()).map(|e| m.volume(e)).sum()
    }

    #[test]
    fn a_box_is_meshed_exactly() {
        let s = TriSurface::new(&box_tris(2.0, 1.0, 0.5)).unwrap();
        let m = mesh_surface(&s, 0.2).unwrap();
        assert!((total(&m) - 1.0).abs() < 1e-9, "{}", total(&m));
        let mut faces: Vec<usize> = m.tri.iter().map(|t| t.1).collect();
        faces.sort_unstable();
        faces.dedup();
        assert_eq!(faces.len(), 6);
        assert!(min_quality(&m) > 0.01, "{}", min_quality(&m));
    }

    /// A torus read back from single-precision STL: genus 1, curved, with coplanar and
    /// cocircular quad corners (which need exact predicates and drop flat caps).
    #[test]
    fn a_torus_from_stl() {
        let t = torus(1.0, 0.35, 64, 24);
        let s = TriSurface::new(&super::super::surface::read_stl(&super::super::surface::write_stl(&t)).unwrap()).unwrap();
        let m = mesh_surface(&s, 0.15).unwrap();
        // the flat caps left out hold a volume of about 1e-8
        assert!((total(&m) - s.volume()).abs() < 1e-6 * s.volume(), "{} {}", total(&m), s.volume());
        assert!(min_quality(&m) > 0.04, "{}", min_quality(&m));
    }

    #[test]
    fn a_nonconvex_prism_and_a_ball() {
        let s = TriSurface::new(&l_prism()).unwrap();
        let m = mesh_surface(&s, 0.25).unwrap();
        assert!((total(&m) - 3.0).abs() < 1e-9, "{}", total(&m));
        let mut faces: Vec<usize> = m.tri.iter().map(|t| t.1).collect();
        faces.sort_unstable();
        faces.dedup();
        assert_eq!(faces, (1..=8).collect::<Vec<_>>());
        assert!(min_quality(&m) > 0.01, "{}", min_quality(&m));
        let b = TriSurface::new(&icosphere(2)).unwrap();
        let m = mesh_surface(&b, 0.3).unwrap();
        assert!((total(&m) - b.volume()).abs() < 0.02 * b.volume(), "{} {}", total(&m), b.volume());
        assert!(min_quality(&m) > 0.01, "{}", min_quality(&m));
    }

    /// Nested closed parts are cells: each cell's tetrahedra fill exactly its volume, the
    /// interface is made of tetrahedron faces, and its triangles get faces of their own.
    #[test]
    fn nested_parts_are_cells() {
        let shift = |t: Vec<[P3; 3]>, d: f64, s: f64| -> Vec<[P3; 3]> { t.into_iter().map(|tri| tri.map(|p| p.map(|x| x * s + d))).collect() };
        // a 1×1×1 cube inside a 2×2×2 box, then a ball inside the box
        let mut tris = box_tris(2.0, 2.0, 2.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), 0.5, 1.0));
        let s = TriSurface::new(&tris).unwrap();
        assert_eq!((s.cells(), s.nfaces), (2, 12));
        let m = mesh_surface(&s, 0.25).unwrap();
        let vol = |c: usize| (0..m.t.len()).filter(|&e| m.cell_of(e) == c).map(|e| m.volume(e)).sum::<f64>();
        assert!((vol(0) - 7.0).abs() < 1e-9 && (vol(1) - 1.0).abs() < 1e-9, "{} {}", vol(0), vol(1));
        // only the outer box's faces are on the boundary
        assert!(m.tri.iter().all(|t| t.1 <= 6));
        assert!(min_quality(&m) > 0.01, "{}", min_quality(&m));
        let mut tris = box_tris(2.0, 2.0, 2.0);
        tris.extend(shift(icosphere(2), 1.0, 0.5));
        let s = TriSurface::new(&tris).unwrap();
        let m = mesh_surface(&s, 0.25).unwrap();
        let vol = |c: usize| (0..m.t.len()).filter(|&e| m.cell_of(e) == c).map(|e| m.volume(e)).sum::<f64>();
        let ball = s.shells[1].volume();
        assert!((vol(1) - ball).abs() < 1e-6 && (vol(0) + vol(1) - 8.0).abs() < 1e-9, "{} {} {ball}", vol(0), vol(1));
        // crossing and separate parts are refused
        let mut tris = box_tris(2.0, 2.0, 2.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), 1.5, 1.0));
        assert!(TriSurface::new(&tris).is_err());
        let mut tris = box_tris(1.0, 1.0, 1.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), 3.0, 1.0));
        assert!(TriSurface::new(&tris).is_err());
    }

    /// Parts that touch across a face are cells: two boxes stacked (the shared face in each, or
    /// once) and three boxes in an L (edges where four triangles meet); each cell fills its
    /// volume and the interface is made of tetrahedron faces. Touching along an edge only is refused.
    #[test]
    fn touching_parts_are_cells() {
        let shift = |t: Vec<[P3; 3]>, d: P3| -> Vec<[P3; 3]> { t.into_iter().map(|tri| tri.map(|p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])).collect() };
        let vols = |s: &TriSurface, h: f64| -> Vec<f64> {
            let m = mesh_surface(s, h).unwrap();
            assert!(min_quality(&m) > 0.01, "{}", min_quality(&m));
            (0..s.cells()).map(|c| (0..m.t.len()).filter(|&e| m.cell_of(e) == c).map(|e| m.volume(e)).sum::<f64>()).collect()
        };
        // a 1×1×1 box on top of a 1×1×2 one, the shared face in both
        let mut tris = box_tris(1.0, 1.0, 2.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [0.0, 0.0, 2.0]));
        let s = TriSurface::new(&tris).unwrap();
        assert_eq!(s.cells(), 2);
        assert!((s.volume() - 3.0).abs() < 1e-12 && (s.cell_volumes()[1] - 1.0).abs() < 1e-12, "{:?}", s.cell_volumes());
        let v = vols(&s, 0.3);
        assert!((v[0] - 2.0).abs() < 1e-9 && (v[1] - 1.0).abs() < 1e-9, "{v:?}");
        // the shared face once: the same cells (box_tris's top of the lower box is the bottom of the upper)
        let lower = box_tris(1.0, 1.0, 2.0);
        let mut tris: Vec<[P3; 3]> = lower.clone();
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [0.0, 0.0, 2.0]).into_iter().filter(|tri| tri.iter().any(|q| q[2] > 2.5)));
        let s2 = TriSurface::new(&tris).unwrap();
        assert_eq!((s2.cells(), s2.t.len()), (2, 22));
        let v = vols(&s2, 0.3);
        assert!((v[0] - 2.0).abs() < 1e-9 && (v[1] - 1.0).abs() < 1e-9, "{v:?}");
        // three unit boxes side by side in an L: edges where four triangles meet on the inner corner
        let mut tris = box_tris(1.0, 1.0, 1.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [1.0, 0.0, 0.0]));
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [0.0, 1.0, 0.0]));
        let s3 = TriSurface::new(&tris).unwrap();
        assert_eq!(s3.cells(), 3);
        let v = vols(&s3, 0.3);
        assert!(v.iter().all(|x| (x - 1.0).abs() < 1e-9), "{v:?}");
        // touching only along an edge, and separate parts, are refused with a reason
        let mut tris = box_tris(1.0, 1.0, 1.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [1.0, 1.0, 0.0]));
        let e = TriSurface::new(&tris).unwrap_err().message;
        assert!(e.contains("not across faces"), "{e}");
    }

    /// Touching parts whose shared faces are triangulated differently (as CAD exports give):
    /// a box on a box with the diagonals of the shared square the other way, and a small box on a
    /// corner of the top of a bigger one; the faces are cut along each other and become cells.
    #[test]
    fn differently_triangulated_shared_faces_are_overlaid() {
        let shift = |t: Vec<[P3; 3]>, d: P3| -> Vec<[P3; 3]> { t.into_iter().map(|tri| tri.map(|p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])).collect() };
        // mirrored in x: every quad's diagonal runs the other way
        let mirror = |t: Vec<[P3; 3]>, a: f64| -> Vec<[P3; 3]> { t.into_iter().map(|tri| tri.map(|p| [a - p[0], p[1], p[2]])).collect() };
        let vols = |s: &TriSurface, h: f64| -> Vec<f64> {
            let m = mesh_surface(s, h).unwrap();
            (0..s.cells()).map(|c| (0..m.t.len()).filter(|&e| m.cell_of(e) == c).map(|e| m.volume(e)).sum::<f64>()).collect()
        };
        let mut tris = box_tris(1.0, 1.0, 1.0);
        tris.extend(shift(mirror(box_tris(1.0, 1.0, 1.0), 1.0), [0.0, 0.0, 1.0]));
        let s = TriSurface::new(&tris).unwrap();
        assert_eq!(s.cells(), 2);
        let v = vols(&s, 0.3);
        assert!(v.iter().all(|x| (x - 1.0).abs() < 1e-9), "{v:?}");
        // a 1×1×1 box on the corner [1, 2]² of the top of a 2×2×1 one
        let mut tris = box_tris(2.0, 2.0, 1.0);
        tris.extend(shift(box_tris(1.0, 1.0, 1.0), [1.0, 1.0, 1.0]));
        let s = TriSurface::new(&tris).unwrap();
        assert_eq!(s.cells(), 2);
        assert!((s.volume() - 5.0).abs() < 1e-9, "{}", s.volume());
        let v = vols(&s, 0.3);
        assert!((v[0] - 4.0).abs() < 1e-9 && (v[1] - 1.0).abs() < 1e-9, "{v:?}");
        // and in the middle of the top, no vertex of either on the other's edges
        let mut tris = box_tris(2.0, 2.0, 1.0);
        tris.extend(shift(box_tris(0.8, 0.6, 0.5), [0.3, 0.7, 1.0]));
        let s = TriSurface::new(&tris).unwrap();
        assert_eq!(s.cells(), 2);
        let v = vols(&s, 0.25);
        assert!((v[0] - 4.0).abs() < 1e-9 && (v[1] - 0.24).abs() < 1e-9, "{v:?}");
    }

    /// A surface much finer than Hmax (an icosphere of 5120 triangles, edges about 0.08, Hmax
    /// 0.8): layers grade the mesh from the surface to Hmax. Without them the tetrahedra next to
    /// the surface are needles (most have a radius–edge ratio over 2); with them almost none,
    /// and the volume is still the surface's. A surface only a few times finer gets no layers.
    #[test]
    fn a_fine_surface_is_graded_to_hmax() {
        let s = TriSurface::new(&icosphere(4)).unwrap();
        let h = 0.8;
        assert!(!s.graded(h).is_empty() && s.graded(0.3).is_empty());
        let stats = |m: &TetMesh| {
            let needles = (0..m.t.len()).filter(|&e| radius_edge(m.t[e].map(|v| m.p[v])).0 > 2.0).count();
            let mean = (0..m.t.len()).map(|e| quality(m.t[e].map(|v| m.p[v]))).sum::<f64>() / m.t.len() as f64;
            (needles as f64 / m.t.len() as f64, mean)
        };
        let graded = mesh_surface(&s, h).unwrap();
        let plain = mesh_surface_graded(&s, h, false).unwrap();
        let (gn, gq) = stats(&graded);
        let (pn, pq) = stats(&plain);
        eprintln!("graded: {:.1}% needles, mean quality {gq:.3}, {} tets; plain: {:.1}% needles, mean quality {pq:.3}, {} tets", 100.0 * gn, graded.t.len(), 100.0 * pn, plain.t.len());
        assert!((total(&graded) - s.volume()).abs() < 1e-6 * s.volume());
        assert!(gn < 0.01 && pn > 0.5, "needles: graded {gn}, plain {pn}");
        assert!(gq > 2.0 * pq, "mean quality: graded {gq}, plain {pq}");
    }

    /// Smallest dihedral angle of a tetrahedron, in degrees.
    pub(super) fn min_dihedral(p: [P3; 4]) -> f64 {
        let sub = |a: P3, b: P3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cr = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut best = 180.0f64;
        for (i, j) in super::super::solid::TET_EDGES {
            let (k, l) = { let o: Vec<usize> = (0..4).filter(|&x| x != i && x != j).collect(); (o[0], o[1]) };
            let e = sub(p[j], p[i]);
            let n1 = cr(e, sub(p[k], p[i]));
            let n2 = cr(e, sub(p[l], p[i]));
            let c = dot(n1, n2) / (dot(n1, n1) * dot(n2, n2)).sqrt();
            best = best.min(c.clamp(-1.0, 1.0).acos().to_degrees());
        }
        best
    }

    #[test]
    #[ignore]
    fn quality_survey() {
        let shapes: Vec<(&str, TriSurface, Vec<f64>)> = vec![
            
            
            
            
            ("box", TriSurface::new(&box_tris(2.0, 1.0, 0.5)).unwrap(), vec![0.25, 0.1, 0.05]),
            ("L", TriSurface::new(&l_prism()).unwrap(), vec![0.4, 0.2, 0.1]),
            ("ball", TriSurface::new(&icosphere(4)).unwrap(), vec![0.4, 0.2, 0.1]),
            ("torus", TriSurface::new(&torus(1.0, 0.35, 64, 24)).unwrap(), vec![0.3, 0.15, 0.08]),
        ];
        for (name, s, hs) in shapes {
            for h in hs {
                let t0 = std::time::Instant::now();
                let m = mesh_surface(&s, h).unwrap();
                let q: Vec<f64> = m.t.iter().map(|t| quality(t.map(|v| m.p[v]))).collect();
                let d: Vec<f64> = m.t.iter().map(|t| min_dihedral(t.map(|v| m.p[v]))).collect();
                let low = q.iter().filter(|&&x| x < 0.1).count();
                eprintln!(
                    "{name:5} h {h:5}: {:6} tets {:5} nodes  qmin {:.3}  q<0.1 {:4}  dihedral min {:5.1}°  mean q {:.3}  vol err {:.1e}  {:?}",
                    m.t.len(), m.p.len(), q.iter().cloned().fold(1.0, f64::min), low, d.iter().cloned().fold(180.0, f64::min),
                    q.iter().sum::<f64>() / q.len() as f64, (total(&m) - s.volume()) / s.volume(), t0.elapsed()
                );
            }
        }
    }
}
