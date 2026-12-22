//! 3-D surfaces (`surf`, `mesh`) in an orthographic projection, drawn back to front.
//!
//! The view follows MATLAB's `view(az, el)`: azimuth is measured in degrees
//! counter-clockwise from the negative y axis, elevation upwards from the x-y plane.
//! The data are scaled into a box of fixed aspect before projecting.

use super::field::{colorbar, Colorbar};
use super::layer::Surface;
use super::{fmt_tick, ticks, Figure};
use crate::tex::{svg_label, Anchor};
use std::fmt::Write;

/// A face to draw: closeness to the viewer, mean height, screen corners.
type Quad = (f64, f64, [(f64, f64); 4]);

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

fn range(v: &[f64]) -> (f64, f64) {
    let (a, b) = v.iter().filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
    if !a.is_finite() {
        (0.0, 1.0)
    } else if b - a < 1e-300 {
        (a - 0.5, b + 0.5)
    } else {
        (a, b)
    }
}

pub(crate) fn draw(fig: &Figure, sf: &Surface, s: &mut String, top: f64, w: f64, h: f64, index: usize) {
    let (nx, ny) = (sf.x.len(), sf.y.len());
    if nx < 2 || ny < 2 || sf.z.len() < nx * ny {
        return;
    }
    // xlim, ylim and zlim fix the box; faces that reach outside it are left out
    let lim = |l: Option<(f64, f64)>, v: &[f64]| l.filter(|(a, b)| b > a).unwrap_or_else(|| range(v));
    let ((x0, x1), (y0, y1), (z0, z1)) = (lim(fig.xlim, &sf.x), lim(fig.ylim, &sf.y), lim(fig.zlim, &sf.z));
    let inside = |v: f64, a: f64, b: f64| v >= a - 1e-9 * (b - a) && v <= b + 1e-9 * (b - a);
    let zb = 0.75; // half-height of the box relative to its half-width
    let bx = |x: f64| 2.0 * (x - x0) / (x1 - x0) - 1.0;
    let by = |y: f64| 2.0 * (y - y0) / (y1 - y0) - 1.0;
    let bz = |z: f64| zb * (2.0 * (z - z0) / (z1 - z0) - 1.0);
    let view = View::new(sf.az, sf.el);

    // fit the projected box into the drawing area
    let head = if fig.title.is_some() { 36.0 } else { 10.0 };
    let right = if sf.mesh { 20.0 } else { 90.0 };
    let (aw, ah) = (w - 50.0 - right, h - head - 40.0);
    let corners: Vec<(f64, f64, f64)> = [-1.0, 1.0]
        .iter()
        .flat_map(|&x| [-1.0, 1.0].into_iter().flat_map(move |y| [-zb, zb].into_iter().map(move |z| (x, y, z))))
        .map(|(x, y, z)| view.project(x, y, z))
        .collect();
    let (mut ux0, mut ux1, mut uy0, mut uy1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for c in &corners {
        (ux0, ux1, uy0, uy1) = (ux0.min(c.0), ux1.max(c.0), uy0.min(c.1), uy1.max(c.1));
    }
    let k = (aw / (ux1 - ux0)).min(ah / (uy1 - uy0));
    let (ox, oy) = (50.0 + aw / 2.0 - k * (ux0 + ux1) / 2.0, top + head + 10.0 + ah / 2.0 + k * (uy0 + uy1) / 2.0);
    let scr = |p: (f64, f64, f64)| (ox + k * p.0, oy - k * p.1);
    let pt = |x: f64, y: f64, z: f64| scr(view.project(x, y, z));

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
    let xt: Vec<f64> = ticks(x0, x1, 5);
    let yt: Vec<f64> = ticks(y0, y1, 5);
    let zt: Vec<f64> = ticks(z0, z1, 5);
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

    // faces, far to near
    let p3 = |i: usize, j: usize| (bx(sf.x[i]), by(sf.y[j]), sf.z[j * nx + i]);
    let kept = |i: usize, j: usize| inside(sf.x[i], x0, x1) && inside(sf.y[j], y0, y1) && inside(sf.z[j * nx + i], z0, z1);
    let mut quads: Vec<Quad> = Vec::with_capacity((nx - 1) * (ny - 1));
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let c = [p3(i, j), p3(i + 1, j), p3(i + 1, j + 1), p3(i, j + 1)];
            if c.iter().any(|q| !q.2.is_finite()) || ![(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].iter().all(|&(a, b)| kept(a, b)) {
                continue;
            }
            let zmean = c.iter().map(|q| q.2).sum::<f64>() / 4.0;
            let pr: Vec<(f64, f64, f64)> = c.iter().map(|q| view.project(q.0, q.1, bz(q.2))).collect();
            let close = pr.iter().map(|p| p.2).sum::<f64>() / 4.0;
            quads.push((close, zmean, [scr(pr[0]), scr(pr[1]), scr(pr[2]), scr(pr[3])]));
        }
    }
    quads.sort_by(|a, b| a.0.total_cmp(&b.0));
    let dense = quads.len() > 3600;
    for (_, zm, q) in &quads {
        let col = fig.colormap.hex(((zm - z0) / (z1 - z0)).clamp(0.0, 1.0));
        if sf.mesh {
            let _ = write!(s, r##"<path class="face" d="{}" fill="nm:bg" stroke="{col}" stroke-width="0.9"/>"##, poly(q));
        } else if dense {
            let _ = write!(s, r#"<path class="face" d="{}" fill="{col}" stroke="{col}" stroke-width="0.4"/>"#, poly(q));
        } else {
            let _ = write!(s, r##"<path class="face" d="{}" fill="{col}" stroke="#000000" stroke-opacity="0.25" stroke-width="0.5"/>"##, poly(q));
        }
    }

    // tick labels on the near floor edges and a vertical edge on the left
    let xnear = -xfar;
    let ynear = -yfar;
    for &t in &xt {
        let (x, y) = pt(bx(t), ynear * 1.12, -zb);
        let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="nm:sub" font-size="11">{}</text>"##, y + 8.0, fmt_tick(t));
    }
    for &t in &yt {
        let (x, y) = pt(xnear * 1.12, by(t), -zb);
        let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="nm:sub" font-size="11">{}</text>"##, y + 8.0, fmt_tick(t));
    }
    let left = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .into_iter()
        .min_by(|a, b| pt(a.0, a.1, 0.0).0.total_cmp(&pt(b.0, b.1, 0.0).0))
        .unwrap_or((-1.0, -1.0));
    for &t in &zt {
        let (x, y) = pt(left.0, left.1, bz(t));
        let _ = write!(s, r##"<text x="{:.1}" y="{:.1}" text-anchor="end" fill="nm:sub" font-size="11">{}</text>"##, x - 6.0, y + 4.0, fmt_tick(t));
    }
    if let Some(l) = &fig.xlabel {
        let (x, y) = pt(0.0, ynear * 1.35, -zb);
        s.push_str(&svg_label(l, &format!("translate({x:.1} {:.1})", y + 12.0), 12.0, Anchor::Middle, "nm:ink", ""));
    }
    if let Some(l) = &fig.ylabel {
        let (x, y) = pt(xnear * 1.35, 0.0, -zb);
        s.push_str(&svg_label(l, &format!("translate({x:.1} {:.1})", y + 12.0), 12.0, Anchor::Middle, "nm:ink", ""));
    }
    if !sf.mesh {
        let id = super::fnv(sf.z.iter().map(|v| v.to_bits()).chain([index as u64, top.to_bits()]));
        colorbar(s, &Colorbar { lo: z0, hi: z1, bands: None }, w - 70.0, top + head + 10.0, ah, id, &fig.colormap);
    }
    if let Some(t) = &fig.title {
        s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", w / 2.0, top + 24.0), 15.0, Anchor::Middle, "nm:ink", r#" font-weight="600""#));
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
}
