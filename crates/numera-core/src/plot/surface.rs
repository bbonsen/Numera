//! 3-D surfaces (`surf`, `mesh`) in an orthographic projection, drawn back to front.
//!
//! The view follows MATLAB's `view(az, el)`: azimuth is measured in degrees
//! counter-clockwise from the negative y axis, elevation upwards from the x-y plane.
//! The data are scaled into a box of fixed aspect before projecting.

use super::cross::{split_crossing, Face3};
use super::field::{colorbar, Colorbar};
use super::layer::{Curve3, Surface};
use super::style::{dash_attr, marker_svg};
use super::{fmt_tick, ticks, Dash, Figure, Marker, PALETTE};
use crate::tex::{svg_label, Anchor};
use std::collections::HashMap;
use std::fmt::Write;

/// `#rrggbb` scaled toward black by `f` (1: unchanged).
fn shade(hex: &str, f: f64) -> String {
    let h = hex.trim_start_matches('#');
    let ch = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("9c"), 16).unwrap_or(0x9c) as f64;
    format!("#{:02x}{:02x}{:02x}", (ch(0) * f).round() as u8, (ch(2) * f).round() as u8, (ch(4) * f).round() as u8)
}

/// Something to draw, kept with its closeness to the viewer so that everything is painted
/// far to near: faces, line pieces and markers of all the 3-D layers together.
enum Prim {
    /// A face (clipped to the box): screen corners and its place on the colour scale, 0–1.
    /// `cut[k]`: the edge from corner k on is where a crossing face cut it (not outlined).
    /// `alpha`: opacity of the fill (1 opaque).
    /// `group`: index of its layer among the grids (for its edge colour and width).
    Face { pts: Vec<(f64, f64)>, tc: f64, mesh: bool, smooth: bool, fill: Option<String>, dark: Vec<[(f64, f64); 2]>, cut: Vec<bool>, alpha: f64, group: usize },
    /// A piece of a `plot3` line: curve index, two screen points.
    Seg { curve: usize, k: usize, a: (f64, f64), b: (f64, f64) },
    /// A marker: curve index, point index, screen point.
    Mark { curve: usize, k: usize, p: (f64, f64) },
}

struct View {
    ca: f64,
    sa: f64,
    ce: f64,
    se: f64,
}

impl View {
    fn new(az: f64, el: f64) -> View {
        let (a, e) = (az.to_radians(), el.to_radians());
        View { ca: a.cos(), sa: a.sin(), ce: e.cos(), se: e.sin() }
    }
    /// Box coordinates to (screen x, screen y up, closeness to the viewer).
    fn project(&self, x: f64, y: f64, z: f64) -> (f64, f64, f64) {
        let fwd = -x * self.sa + y * self.ca;
        (x * self.ca + y * self.sa, z * self.ce + fwd * self.se, -fwd * self.ce + z * self.se)
    }
}

fn range<'a>(v: impl Iterator<Item = &'a f64>) -> (f64, f64) {
    let (a, b) = v.filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
    if !a.is_finite() {
        (0.0, 1.0)
    } else if b - a <= a.abs().max(b.abs()) * 1e-12 {
        // one value (a slice plane), give or take rounding
        (a - 0.5, b + 0.5)
    } else {
        (a, b)
    }
}

/// The box: lower and upper bounds of x, y and z.
type Bounds = [(f64, f64); 3];

/// Cut a polygon (corners in data units) to the box, plane by plane (Sutherland–Hodgman).
pub(crate) fn clip_polygon(mut poly: Vec<[f64; 3]>, b: &Bounds) -> Vec<[f64; 3]> {
    for (axis, &(lo, hi)) in b.iter().enumerate() {
        for (bound, keep_above) in [(lo, true), (hi, false)] {
            let inside = |p: &[f64; 3]| if keep_above { p[axis] >= bound } else { p[axis] <= bound };
            let n = poly.len();
            if n == 0 {
                return poly;
            }
            let mut out = Vec::with_capacity(n + 2);
            for i in 0..n {
                let (p, q) = (poly[i], poly[(i + 1) % n]);
                let (pi, qi) = (inside(&p), inside(&q));
                if pi {
                    out.push(p);
                }
                if pi != qi {
                    let t = (bound - p[axis]) / (q[axis] - p[axis]);
                    out.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1]), p[2] + t * (q[2] - p[2])]);
                }
            }
            poly = out;
        }
    }
    poly
}

/// The part of the segment p–q inside the box (Liang–Barsky), if any.
pub(crate) fn clip_segment(p: [f64; 3], q: [f64; 3], b: &Bounds) -> Option<([f64; 3], [f64; 3])> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (axis, &(lo, hi)) in b.iter().enumerate() {
        let d = q[axis] - p[axis];
        for (num, den) in [(p[axis] - lo, -d), (hi - p[axis], d)] {
            if den == 0.0 {
                if num < 0.0 {
                    return None;
                }
            } else {
                let t = num / den;
                if den < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1]), p[2] + t * (q[2] - p[2])];
    Some((at(t0), at(t1)))
}

/// The range the colour scale of a 3-D scene spans: `clim`; else the heights (the z limits)
/// when there are filled faces; else the values of points and contour lines.
pub(crate) fn colour_range(fig: &Figure, layers: &[&Surface]) -> (f64, f64) {
    if let Some(c) = fig.clim.filter(|(a, b)| b > a) {
        return c;
    }
    let grids = layers.iter().filter(|l| l.has_grid() || !l.tri.is_empty());
    let curves = || layers.iter().flat_map(|l| l.curves.iter());
    if layers.iter().any(|l| !l.cdata.is_empty()) {
        return range(layers.iter().flat_map(|l| l.cdata.iter()));
    }
    if grids.clone().any(|g| !g.mesh) {
        let zs = grids.flat_map(|g| g.z.iter()).chain(curves().flat_map(|c| c.z.iter()));
        fig.zlim.filter(|(a, b)| b > a).unwrap_or_else(|| range(zs))
    } else {
        range(curves().flat_map(|c| c.values.iter()))
    }
}

/// Ticks of a 3-D axis and their labels: calendar dates and durations on a time axis, else
/// round numbers.
fn ticks3(time: Option<crate::time::TimeKind>, lo: f64, hi: f64) -> (Vec<f64>, Vec<String>) {
    match time {
        Some(crate::time::TimeKind::Datetime) => crate::time::date_ticks(lo, hi, 6),
        Some(crate::time::TimeKind::Duration) => crate::time::duration_ticks(lo, hi, 4),
        None => {
            let t = ticks(lo, hi, 5);
            let l = t.iter().map(|&v| fmt_tick(v)).collect();
            (t, l)
        }
    }
}

pub(crate) fn draw(fig: &Figure, layers: &[&Surface], s: &mut String, top: f64, w: f64, h: f64, index: usize) {
    let Some(first) = layers.first() else { return };
    let grids: Vec<&Surface> = layers.iter().copied().filter(|l| l.has_grid() || !l.tri.is_empty()).collect();
    let curves: Vec<&Curve3> = layers.iter().flat_map(|l| l.curves.iter()).collect();
    if grids.is_empty() && curves.iter().all(|c| c.x.is_empty()) {
        return;
    }
    // xlim, ylim and zlim fix the box; faces and lines are cut where they leave it
    let xs = grids.iter().flat_map(|g| g.x.iter()).chain(curves.iter().flat_map(|c| c.x.iter()));
    let ys = grids.iter().flat_map(|g| g.y.iter()).chain(curves.iter().flat_map(|c| c.y.iter()));
    let zs = grids.iter().flat_map(|g| g.z.iter()).chain(curves.iter().flat_map(|c| c.z.iter()));
    let lim = |l: Option<(f64, f64)>, r: (f64, f64)| l.filter(|(a, b)| b > a).unwrap_or(r);
    let ((x0, x1), (y0, y1), (z0, z1)) = (lim(fig.xlim, range(xs)), lim(fig.ylim, range(ys)), lim(fig.zlim, range(zs)));
    let bounds: Bounds = [(x0, x1), (y0, y1), (z0, z1)];
    let zb = 0.75; // half-height of the box relative to its half-width
    let bx = |x: f64| 2.0 * (x - x0) / (x1 - x0) - 1.0;
    let by = |y: f64| 2.0 * (y - y0) / (y1 - y0) - 1.0;
    let bz = |z: f64| zb * (2.0 * (z - z0) / (z1 - z0) - 1.0);
    let view = View::new(first.az, first.el);
    // `axis equal`: the box as long along each axis as the data are, else a fixed shape
    let stretch = if fig.axis_equal {
        let m = (x1 - x0).max(y1 - y0).max(z1 - z0);
        [(x1 - x0) / m, (y1 - y0) / m, (z1 - z0) / m / zb]
    } else {
        [1.0; 3]
    };
    let project = |x: f64, y: f64, z: f64| view.project(x * stretch[0], y * stretch[1], z * stretch[2]);
    // a colour scale for filled surfaces, or for scatter3 points coloured by value
    // (faces take their colour from their height, `clim` fixes the ends of the scale)
    let (vlo, vhi) = colour_range(fig, layers);
    let fscale = fig.clim.filter(|(a, b)| b > a).unwrap_or((z0, z1));
    let shows_scale = grids.iter().any(|g| !g.mesh && g.fill.is_none()) || curves.iter().any(|c| !c.values.is_empty());
    let scale = (shows_scale && !fig.colorbar_off).then_some((vlo, vhi));

    // fit the projected box into the drawing area
    let head = if fig.has_heading() { 36.0 + fig.subtitle_room() } else { 10.0 };
    let right = if scale.is_some() { 90.0 + if fig.clabel.is_some() { 18.0 } else { 0.0 } } else { 20.0 };
    let (aw, ah) = (w - 50.0 - right, h - head - 40.0);
    let corners: Vec<(f64, f64, f64)> = [-1.0, 1.0]
        .iter()
        .flat_map(|&x| [-1.0, 1.0].into_iter().flat_map(move |y| [-zb, zb].into_iter().map(move |z| (x, y, z))))
        .map(|(x, y, z)| project(x, y, z))
        .collect();
    let (mut ux0, mut ux1, mut uy0, mut uy1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for c in &corners {
        (ux0, ux1, uy0, uy1) = (ux0.min(c.0), ux1.max(c.0), uy0.min(c.1), uy1.max(c.1));
    }
    let k = (aw / (ux1 - ux0)).min(ah / (uy1 - uy0));
    let (ox, oy) = (50.0 + aw / 2.0 - k * (ux0 + ux1) / 2.0, top + head + 10.0 + ah / 2.0 + k * (uy0 + uy1) / 2.0);
    let scr = |p: (f64, f64, f64)| (ox + k * p.0, oy - k * p.1);
    let pt = |x: f64, y: f64, z: f64| scr(project(x, y, z));
    // a point in data units: (screen point, closeness)
    let place = |p: [f64; 3]| {
        let q = project(bx(p[0]), by(p[1]), bz(p[2]));
        (scr(q), q.2)
    };

    // back planes: floor, and the far x and y walls
    let xfar = if view.sa > 0.0 { -1.0 } else { 1.0 };
    let yfar = if view.ca > 0.0 { 1.0 } else { -1.0 };
    let poly = |pts: &[(f64, f64)]| pts.iter().enumerate().map(|(i, p)| format!("{}{:.1},{:.1}", if i == 0 { 'M' } else { 'L' }, p.0, p.1)).collect::<String>() + "Z";
    let floor = [pt(-1.0, -1.0, -zb), pt(1.0, -1.0, -zb), pt(1.0, 1.0, -zb), pt(-1.0, 1.0, -zb)];
    let xwall = [pt(xfar, -1.0, -zb), pt(xfar, 1.0, -zb), pt(xfar, 1.0, zb), pt(xfar, -1.0, zb)];
    let ywall = [pt(-1.0, yfar, -zb), pt(1.0, yfar, -zb), pt(1.0, yfar, zb), pt(-1.0, yfar, zb)];
    for p in [&floor, &xwall, &ywall] {
        let _ = write!(s, r##"<path d="{}" fill="nm:pane" stroke="nm:paneline"/>"##, poly(p));
    }
    // grid lines on the back planes
    let mut g = String::new();
    let (xt, xl) = ticks3(fig.xtime, x0, x1);
    let (yt, yl) = ticks3(fig.ytime, y0, y1);
    let (zt, zl) = ticks3(fig.ztime, z0, z1);
    for &t in &xt {
        let (a, b, c) = (pt(bx(t), -1.0, -zb), pt(bx(t), 1.0, -zb), pt(bx(t), yfar, zb));
        let _ = write!(g, "M{:.1},{:.1}L{:.1},{:.1}", a.0, a.1, b.0, b.1);
        let d = pt(bx(t), yfar, -zb);
        let _ = write!(g, "M{:.1},{:.1}L{:.1},{:.1}", d.0, d.1, c.0, c.1);
    }
    for &t in &yt {
        let (a, b) = (pt(-1.0, by(t), -zb), pt(1.0, by(t), -zb));
        let _ = write!(g, "M{:.1},{:.1}L{:.1},{:.1}", a.0, a.1, b.0, b.1);
        let (c, d) = (pt(xfar, by(t), -zb), pt(xfar, by(t), zb));
        let _ = write!(g, "M{:.1},{:.1}L{:.1},{:.1}", c.0, c.1, d.0, d.1);
    }
    for &t in &zt {
        let (a, b, c) = (pt(xfar, -1.0, bz(t)), pt(xfar, 1.0, bz(t)), pt(-1.0, yfar, bz(t)));
        let d = pt(1.0, yfar, bz(t));
        let _ = write!(g, "M{:.1},{:.1}L{:.1},{:.1}M{:.1},{:.1}L{:.1},{:.1}", a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1);
    }
    let _ = write!(s, r##"<path d="{g}" stroke="nm:grid" fill="none"/>"##);

    // faces of every surface, cut to the box
    let mut prims: Vec<(f64, Prim)> = Vec::new();
    let mut faces: Vec<Face3> = Vec::new();
    for (group, sf) in grids.iter().enumerate().filter(|(_, g)| !g.tri.is_empty()) {
        // edges between regions (a solid's faces) and on the rim of the surface
        let mut region_of: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        if !sf.regions.is_empty() {
            for (i, t) in sf.tri.iter().enumerate() {
                for e in 0..3 {
                    let (a, b) = (t[e], t[(e + 1) % 3]);
                    region_of.entry((a.min(b), a.max(b))).or_default().push(sf.regions.get(i).copied().unwrap_or(0));
                }
            }
        }
        let is_dark = |a: usize, b: usize| region_of.get(&(a.min(b), a.max(b))).is_some_and(|r| r.len() != 2 || r[0] != r[1]);
        for t in &sf.tri {
            let Some(c) = t.iter().map(|&k| Some([*sf.x.get(k)?, *sf.y.get(k)?, *sf.z.get(k)?])).collect::<Option<Vec<[f64; 3]>>>() else { continue };
            if c.iter().any(|q| !q.iter().all(|v| v.is_finite())) {
                continue;
            }
            let c = clip_polygon(c, &bounds);
            if c.len() < 3 || area(&c, &bounds) < 1e-9 {
                continue;
            }
            // coloured by the values at the corners (a mesh's solution), else by height
            let tc = if sf.cdata.is_empty() {
                (c.iter().map(|q| q[2]).sum::<f64>() / c.len() as f64 - fscale.0) / (fscale.1 - fscale.0)
            } else {
                (t.iter().map(|&k| sf.cdata.get(k).copied().unwrap_or(f64::NAN)).sum::<f64>() / 3.0 - vlo) / (vhi - vlo)
            };
            // one colour, lighter where the face turns to the viewer
            let fill = sf.fill.as_deref().map(|base| {
                let b3: Vec<[f64; 3]> = c.iter().map(|q| [bx(q[0]) * stretch[0], by(q[1]) * stretch[1], bz(q[2]) * stretch[2]]).collect();
                let pr: Vec<(f64, f64, f64)> = b3.iter().map(|q| view.project(q[0], q[1], q[2])).collect();
                let (u, v) = ([b3[1][0] - b3[0][0], b3[1][1] - b3[0][1], b3[1][2] - b3[0][2]], [b3[2][0] - b3[0][0], b3[2][1] - b3[0][1], b3[2][2] - b3[0][2]]);
                let n3 = ((u[1] * v[2] - u[2] * v[1]).powi(2) + (u[2] * v[0] - u[0] * v[2]).powi(2) + (u[0] * v[1] - u[1] * v[0]).powi(2)).sqrt();
                let n2 = ((pr[1].0 - pr[0].0) * (pr[2].1 - pr[0].1) - (pr[1].1 - pr[0].1) * (pr[2].0 - pr[0].0)).abs();
                let facing = if n3 > 0.0 { (n2 / n3).min(1.0) } else { 1.0 };
                shade(base, 0.55 + 0.45 * facing)
            });
            // dark edges, when the triangle was not cut by the box
            let dark = if sf.regions.is_empty() || c.len() != 3 {
                vec![]
            } else {
                (0..3).filter(|&e| is_dark(t[e], t[(e + 1) % 3])).map(|e| [c[e], c[(e + 1) % 3]]).collect()
            };
            faces.push(Face3 { pts: c, group, tc, mesh: sf.mesh, smooth: sf.smooth, fill, dark, cut: vec![], alpha: sf.alpha.unwrap_or(1.0) });
        }
    }
    for (group, sf) in grids.iter().enumerate().filter(|(_, g)| g.tri.is_empty()) {
        // a height field over a grid, or a parametric surface of points (a sphere)
        let (rows, nx) = sf.pgrid.unwrap_or((sf.y.len(), sf.x.len()));
        let p3 = |i: usize, j: usize| match sf.pgrid {
            Some(_) => [sf.x[j * nx + i], sf.y[j * nx + i], sf.z[j * nx + i]],
            None => [sf.x[i], sf.y[j], sf.z[j * nx + i]],
        };
        for j in 0..rows - 1 {
            for i in 0..nx - 1 {
                let c = vec![p3(i, j), p3(i + 1, j), p3(i + 1, j + 1), p3(i, j + 1)];
                if c.iter().any(|q| !q.iter().all(|v| v.is_finite())) {
                    continue;
                }
                let c = clip_polygon(c, &bounds);
                // a face only touching the box (an edge on a limit) leaves a sliver of no area
                if c.len() < 3 || area(&c, &bounds) < 1e-9 {
                    continue;
                }
                // coloured by its own colour data (surf(X, Y, Z, C)), else by height
                let tc = if sf.cdata.len() == sf.z.len() {
                    let v: Vec<f64> = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].iter().map(|&(a, b)| sf.cdata[b * nx + a]).filter(|v| v.is_finite()).collect();
                    if v.is_empty() { f64::NAN } else { (v.iter().sum::<f64>() / v.len() as f64 - vlo) / (vhi - vlo) }
                } else {
                    (c.iter().map(|q| q[2]).sum::<f64>() / c.len() as f64 - fscale.0) / (fscale.1 - fscale.0)
                };
                faces.push(Face3 { pts: c, group, tc, mesh: sf.mesh, smooth: sf.smooth, fill: sf.fill.clone(), dark: vec![], cut: vec![], alpha: sf.alpha.unwrap_or(1.0) });
            }
        }
    }
    // faces of different layers that cross are cut where they cross, so each piece sorts on its own
    // a grid surface is a height field, which never crosses itself (a parametric one may)
    for f in split_crossing(faces, |q| [bx(q[0]), by(q[1]), bz(q[2])], |g| grids[g].tri.is_empty() && grids[g].pgrid.is_none()) {
        let placed: Vec<((f64, f64), f64)> = f.pts.iter().map(|&q| place(q)).collect();
        let close = placed.iter().map(|p| p.1).sum::<f64>() / placed.len() as f64;
        let dark = f.dark.iter().map(|[a, b]| [place(*a).0, place(*b).0]).collect();
        prims.push((close, Prim::Face { pts: placed.into_iter().map(|p| p.0).collect(), tc: f.tc, mesh: f.mesh, smooth: f.smooth, fill: f.fill, dark, cut: f.cut, alpha: f.alpha, group: f.group }));
    }
    // lines and markers of the curves, cut to the box
    let finite = |p: &[f64; 3]| p.iter().all(|v| v.is_finite());
    for (ci, c) in curves.iter().enumerate() {
        let n = c.x.len().min(c.y.len()).min(c.z.len());
        let at = |k: usize| [c.x[k], c.y[k], c.z[k]];
        let draws_line = c.line && c.style.dash != Some(Dash::None);
        if draws_line {
            for k in 1..n {
                let (p, q) = (at(k - 1), at(k));
                if !finite(&p) || !finite(&q) {
                    continue;
                }
                if let Some((p, q)) = clip_segment(p, q, &bounds) {
                    let ((a, ca), (b, cb)) = (place(p), place(q));
                    prims.push(((ca + cb) / 2.0, Prim::Seg { curve: ci, k, a, b }));
                }
            }
        }
        if c.style.marker.is_some() || !c.line {
            for k in 0..n {
                let p = at(k);
                if finite(&p) && bounds.iter().enumerate().all(|(a, &(lo, hi))| p[a] >= lo - 1e-9 * (hi - lo) && p[a] <= hi + 1e-9 * (hi - lo)) {
                    let (sp, cl) = place(p);
                    prims.push((cl, Prim::Mark { curve: ci, k, p: sp }));
                }
            }
        }
    }
    prims.sort_by(|a, b| a.0.total_cmp(&b.0));
    let faces = prims.iter().filter(|p| matches!(p.1, Prim::Face { .. })).count();
    let dense = faces > 3600;
    // a line with one value (a contour3 level) takes that value's colour
    let color = |ci: usize| {
        let c = curves[ci];
        match (c.line, c.values.as_slice()) {
            (true, [v]) if c.style.color.is_none() => fig.colormap.hex(((v - vlo) / (vhi - vlo)).clamp(0.0, 1.0)),
            _ => c.style.color.clone().unwrap_or_else(|| PALETTE[ci % PALETTE.len()].to_string()),
        }
    };
    let mut path = String::new();
    // a line of a plot with no faces is one path; between faces it goes piece by piece
    let whole_lines = faces == 0;
    if whole_lines {
        for (ci, c) in curves.iter().enumerate() {
            path.clear();
            let mut last: Option<(f64, f64)> = None;
            // the pieces of one line in order along it (they were sorted by depth)
            let mut segs: Vec<&Prim> = prims.iter().map(|p| &p.1).filter(|p| matches!(p, Prim::Seg { curve, .. } if *curve == ci)).collect();
            segs.sort_by_key(|p| if let Prim::Seg { k, .. } = p { *k } else { 0 });
            for p in segs {
                if let Prim::Seg { a, b, .. } = p {
                    if last.is_none_or(|l| (l.0 - a.0).abs() > 0.05 || (l.1 - a.1).abs() > 0.05) {
                        let _ = write!(path, "M{:.1},{:.1}", a.0, a.1);
                    }
                    let _ = write!(path, "L{:.1},{:.1}", b.0, b.1);
                    last = Some(*b);
                }
            }
            if !path.is_empty() {
                let _ = write!(
                    s,
                    r#"<path class="line3" d="{path}" stroke="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round" fill="none"{}/>"#,
                    color(ci), c.style.width.unwrap_or(1.8), dash_attr(c.style.dash.unwrap_or_default())
                );
            }
        }
    }
    for (_, p) in &prims {
        match p {
            Prim::Face { pts, tc, mesh, smooth, fill, dark, cut, alpha, group } => {
                let col = match fill {
                    Some(f) => f.clone(),
                    None if tc.is_finite() => fig.colormap.hex(tc.clamp(0.0, 1.0)),
                    None => "#9ca3af".to_string(),
                };
                let g = grids.get(*group);
                let ew = g.and_then(|g| g.edge_width);
                // "EdgeColor" and "LineWidth" of the layer: no outlines, or outlines of one colour
                match g.and_then(|g| g.edge.as_deref()) {
                    Some("none") if !*mesh => {
                        let _ = write!(s, r#"<path class="face" d="{}" fill="{col}"{op} stroke="{}" stroke-width="0.4"/>"#, poly(pts), if *alpha < 1.0 { "none" } else { col.as_str() }, op = if *alpha < 1.0 { format!(r#" fill-opacity="{:.3}""#, alpha.max(0.0)) } else { String::new() });
                        continue;
                    }
                    Some(e) if e != "none" && cut.iter().all(|c| !c) => {
                        let (bg, w) = if *mesh { ("nm:bg", 0.9) } else { (col.as_str(), 0.5) };
                        let op = if *alpha < 1.0 { format!(r#" fill-opacity="{:.3}""#, alpha.max(0.0)) } else { String::new() };
                        let _ = write!(s, r#"<path class="face" d="{}" fill="{bg}"{op} stroke="{e}" stroke-width="{}"/>"#, poly(pts), ew.unwrap_or(w));
                        continue;
                    }
                    _ => {}
                }
                let mesh_w = ew.unwrap_or(0.9);
                // see-through faces: the fill only, without a seam stroke that would darken where they meet
                let see = *alpha < 1.0;
                let op = if see { format!(r#" fill-opacity="{:.3}""#, alpha.max(0.0)) } else { String::new() };
                if cut.iter().any(|&c| c) {
                    // a piece of a cut face: filled, outlined only along the face's own edges
                    let bg = if *mesh { "nm:bg" } else { col.as_str() };
                    let _ = write!(s, r#"<path class="face" d="{}" fill="{bg}"{op} stroke="{}" stroke-width="0.4"/>"#, poly(pts), if see { "none" } else { bg });
                    if *mesh || !(dense || *smooth) {
                        let d: String = (0..pts.len())
                            .filter(|&k| !cut.get(k).copied().unwrap_or(false))
                            .map(|k| {
                                let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
                                format!("M{:.1},{:.1}L{:.1},{:.1}", a.0, a.1, b.0, b.1)
                            })
                            .collect();
                        let stroke = if *mesh { format!(r#"stroke="{col}" stroke-width="{mesh_w}""#) } else { format!(r##"stroke="#000000" stroke-opacity="0.25" stroke-width="{}""##, ew.unwrap_or(0.5)) };
                        let _ = write!(s, r#"<path class="face-edge" d="{d}" fill="none" {stroke}/>"#);
                    }
                } else if *mesh {
                    let _ = write!(s, r##"<path class="face" d="{}" fill="nm:bg"{op} stroke="{col}" stroke-width="{mesh_w}"/>"##, poly(pts));
                } else if dense || *smooth {
                    let _ = write!(s, r#"<path class="face" d="{}" fill="{col}"{op} stroke="{}" stroke-width="0.4"/>"#, poly(pts), if see { "none" } else { col.as_str() });
                } else {
                    let _ = write!(s, r##"<path class="face" d="{}" fill="{col}"{op} stroke="#000000" stroke-opacity="0.25" stroke-width="{}"/>"##, poly(pts), ew.unwrap_or(0.5));
                }
                if !dark.is_empty() {
                    let d: String = dark.iter().map(|[a, b]| format!("M{:.1},{:.1}L{:.1},{:.1}", a.0, a.1, b.0, b.1)).collect();
                    let _ = write!(s, r##"<path class="edge3" d="{d}" stroke="#1f2937" stroke-width="1.1" stroke-linecap="round" fill="none"/>"##);
                }
            }
            Prim::Seg { curve, a, b, .. } if !whole_lines => {
                let st = &curves[*curve].style;
                let _ = write!(
                    s,
                    r#"<path class="line3" d="M{:.1},{:.1}L{:.1},{:.1}" stroke="{}" stroke-width="{}" stroke-linecap="round" fill="none"{}/>"#,
                    a.0, a.1, b.0, b.1, color(*curve), st.width.unwrap_or(1.8), dash_attr(st.dash.unwrap_or_default())
                );
            }
            Prim::Seg { .. } => {}
            Prim::Mark { curve, k, p } => {
                let c = curves[*curve];
                let v = if c.values.len() == 1 { c.values.first() } else { c.values.get(*k) };
                let col = match (v, c.rgb.get(*k)) {
                    (_, Some(rgb)) => rgb.clone(),
                    (Some(v), _) => fig.colormap.hex(((v - vlo) / (vhi - vlo)).clamp(0.0, 1.0)),
                    _ => color(*curve),
                };
                let r = point_radius(c, *k);
                let m = c.style.marker.unwrap_or(Marker::Circle);
                if m == Marker::Circle && !c.filled && !c.line {
                    let _ = write!(s, r#"<circle class="mark3" cx="{:.2}" cy="{:.2}" r="{r:.2}" fill="none" stroke="{col}" stroke-width="1.2"/>"#, p.0, p.1);
                } else {
                    marker_svg(s, m, p.0, p.1, r, &col);
                }
            }
        }
    }
    // text at points (face labels), on top of everything
    for sf in layers {
        for (p, n, text) in &sf.labels {
            // the normal in the box's units (its axes are scaled to the box), toward the viewer?
            let nb = [n[0] * (x1 - x0) / stretch[0], n[1] * (y1 - y0) / stretch[1], n[2] * (z1 - z0) / zb / stretch[2]];
            // (faces you see through show the labels of those behind)
            let see_through = sf.alpha.is_some_and(|a| a < 1.0);
            let turned_away = !see_through && view.project(nb[0], nb[1], nb[2]).2 < -1e-9 * (nb[0].abs() + nb[1].abs() + nb[2].abs());
            if p.iter().all(|v| v.is_finite()) && !turned_away {
                let ((x, y), _) = place(*p);
                let _ = write!(
                    s,
                    r##"<text class="label3" x="{x:.1}" y="{:.1}" text-anchor="middle" fill="nm:ink" stroke="nm:bg" stroke-width="3" paint-order="stroke" font-size="12" font-weight="600">{}</text>"##,
                    y + 4.0,
                    super::esc(text)
                );
            }
        }
    }
    // text(x, y, z, "…")
    for n in fig.notes.iter() {
        let p = [n.x, n.y, n.z.unwrap_or(z0)];
        if p.iter().all(|v| v.is_finite()) {
            let ((x, y), _) = place(p);
            super::annot::draw_note(n, x, y, true, s);
        }
    }
    // tick labels on the near floor edges and a vertical edge on the left
    let xnear = -xfar;
    let ynear = -yfar;
    for (&t, l) in xt.iter().zip(&xl) {
        let (x, y) = pt(bx(t), ynear * 1.12, -zb);
        let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="nm:sub" font-size="11">{l}</text>"##, y + 8.0);
    }
    for (&t, l) in yt.iter().zip(&yl) {
        let (x, y) = pt(xnear * 1.12, by(t), -zb);
        let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="nm:sub" font-size="11">{l}</text>"##, y + 8.0);
    }
    let left = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .into_iter()
        .min_by(|a, b| pt(a.0, a.1, 0.0).0.total_cmp(&pt(b.0, b.1, 0.0).0))
        .unwrap_or((-1.0, -1.0));
    for (&t, l) in zt.iter().zip(&zl) {
        let (x, y) = pt(left.0, left.1, bz(t));
        let _ = write!(s, r##"<text x="{:.1}" y="{:.1}" text-anchor="end" fill="nm:sub" font-size="11">{l}</text>"##, x - 6.0, y + 4.0);
    }
    if let Some(l) = &fig.xlabel {
        let (x, y) = pt(0.0, ynear * 1.35, -zb);
        s.push_str(&svg_label(l, &format!("translate({x:.1} {:.1})", y + 12.0), 12.0, Anchor::Middle, "nm:ink", ""));
    }
    if let Some(l) = &fig.ylabel {
        let (x, y) = pt(xnear * 1.35, 0.0, -zb);
        s.push_str(&svg_label(l, &format!("translate({x:.1} {:.1})", y + 12.0), 12.0, Anchor::Middle, "nm:ink", ""));
    }
    if let Some(l) = &fig.zlabel {
        let (x, y) = pt(left.0, left.1, 0.0);
        s.push_str(&svg_label(l, &format!("translate({:.1} {y:.1}) rotate(-90)", x - 34.0), 12.0, Anchor::Middle, "nm:ink", ""));
    }
    if let Some((lo, hi)) = scale {
        let data = grids.iter().flat_map(|g| g.z.iter()).chain(curves.iter().flat_map(|c| c.values.iter()));
        let id = super::fnv(data.map(|v| v.to_bits()).chain([index as u64, top.to_bits()]));
        let x = w - 70.0 - if fig.clabel.is_some() { 18.0 } else { 0.0 };
        // a 3-D plot keeps its colorbar on the right; its ticks and labels are as set
        let style = super::CbarStyle { loc: super::CbarLoc::East, inside: false, ..fig.cbar.clone() };
        colorbar(s, &Colorbar { lo, hi, bands: None }, x, top + head + 10.0, ah, id, &fig.colormap, &style);
        if let Some(l) = &fig.clabel {
            super::field::colorbar_label(s, l, x, top + head + 10.0, ah, super::CbarLoc::East);
        }
    }
    // a legend for named lines and points, in the top left corner
    let named: Vec<(usize, &Curve3)> = curves.iter().copied().enumerate().filter(|(_, c)| c.label.is_some()).collect();
    if !named.is_empty() && fig.legend_loc != super::LegendLoc::Hidden {
        let (lx, ly) = (12.0, top + head + 6.0);
        let lw = 40.0 + named.iter().map(|(_, c)| c.label.as_deref().unwrap_or("").chars().count() as f64 * 6.6).fold(0.0, f64::max);
        let _ = write!(s, r##"<rect x="{lx}" y="{ly:.1}" width="{lw:.1}" height="{:.1}" rx="3" fill="nm:bg" fill-opacity="0.85" stroke="nm:paneline"/>"##, 8.0 + 18.0 * named.len() as f64);
        for (row, (ci, c)) in named.iter().enumerate() {
            let y = ly + 13.0 + 18.0 * row as f64;
            let col = color(*ci);
            if c.line && c.style.dash != Some(Dash::None) {
                let _ = write!(s, r#"<path d="M{:.1},{y:.1}h22" stroke="{col}" stroke-width="{}" fill="none"{}/>"#, lx + 6.0, c.style.width.unwrap_or(1.8), dash_attr(c.style.dash.unwrap_or_default()));
            }
            if c.style.marker.is_some() || !c.line {
                // the marker at the size the points are drawn (a typical one for sizes per point)
                let r = point_radius(c, 0).min(9.0);
                let m = c.style.marker.unwrap_or(Marker::Circle);
                if m == Marker::Circle && !c.filled && !c.line {
                    let _ = write!(s, r#"<circle cx="{:.1}" cy="{y:.1}" r="{r:.2}" fill="none" stroke="{col}" stroke-width="1.2"/>"#, lx + 17.0);
                } else {
                    marker_svg(s, m, lx + 17.0, y, r, &col);
                }
            }
            s.push_str(&svg_label(c.label.as_deref().unwrap_or(""), &format!("translate({:.1} {:.1})", lx + 34.0, y + 4.0), 11.0, Anchor::Start, "nm:ink", ""));
        }
    }
    fig.draw_heading(s, w / 2.0, top + 24.0);
}

/// The area of a flat-ish polygon, in box units (each axis scaled to 0–1).
fn area(p: &[[f64; 3]], b: &Bounds) -> f64 {
    let q: Vec<[f64; 3]> = p.iter().map(|v| [0, 1, 2].map(|a| (v[a] - b[a].0) / (b[a].1 - b[a].0))).collect();
    let mut n = [0.0; 3];
    for k in 1..q.len().saturating_sub(1) {
        let (u, v) = ([0, 1, 2].map(|a| q[k][a] - q[0][a]), [0, 1, 2].map(|a| q[k + 1][a] - q[0][a]));
        n[0] += u[1] * v[2] - u[2] * v[1];
        n[1] += u[2] * v[0] - u[0] * v[2];
        n[2] += u[0] * v[1] - u[1] * v[0];
    }
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
}

/// The radius in pixels of point `k` of a curve: `scatter3` sizes (areas in points², 36 by
/// default) scaled by `"MarkerSize"` (6 by default), else the marker size alone.
fn point_radius(c: &Curve3, k: usize) -> f64 {
    let area = if c.sizes.len() == 1 { c.sizes.first() } else { c.sizes.get(k) };
    match area {
        Some(&a) if a > 0.0 => a.sqrt() / 2.0 * c.style.marker_size.map_or(1.0, |m| m / super::MARKER_SIZE),
        _ => c.style.marker_r(if c.line { 3.5 } else { 3.0 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_view_looks_from_minus_x_minus_y() {
        let v = View::new(-37.5, 30.0);
        // the corner (-1, -1, 0) is nearer the viewer than (1, 1, 0)
        assert!(v.project(-1.0, -1.0, 0.0).2 > v.project(1.0, 1.0, 0.0).2);
        // top view: screen y follows y
        let top = View::new(0.0, 90.0);
        assert!((top.project(0.0, 1.0, 0.0).1 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn faces_and_lines_are_cut_at_the_box() {
        let b = [(0.0, 1.0), (0.0, 1.0), (0.0, 1.0)];
        // a square sticking out to x = 2 keeps its part up to x = 1
        let sq = clip_polygon(vec![[0.0, 0.0, 0.5], [2.0, 0.0, 0.5], [2.0, 1.0, 0.5], [0.0, 1.0, 0.5]], &b);
        assert_eq!(sq.len(), 4);
        assert!(sq.iter().all(|p| p[0] <= 1.0 + 1e-12) && sq.iter().any(|p| (p[0] - 1.0).abs() < 1e-12));
        // a sloping face is cut along the height limit
        let tri = clip_polygon(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 2.0], [0.0, 1.0, 0.0]], &b);
        assert!(tri.len() == 4 && tri.iter().all(|p| p[2] <= 1.0 + 1e-12), "{tri:?}");
        assert!(clip_polygon(vec![[2.0, 2.0, 2.0], [3.0, 2.0, 2.0], [3.0, 3.0, 2.0]], &b).is_empty());
        let (p, q) = clip_segment([-1.0, 0.5, 0.5], [3.0, 0.5, 0.5], &b).unwrap();
        assert_eq!((p[0], q[0]), (0.0, 1.0));
        assert!(clip_segment([2.0, 2.0, 2.0], [3.0, 3.0, 3.0], &b).is_none());
    }
}
