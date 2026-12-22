//! Gridded scalar fields: contour lines, filled contours, images/heatmaps, and the colorbar.
//!
//! Contours split every grid cell into two triangles and interpolate linearly inside
//! each: a level line crosses a triangle in one straight segment, and a band between
//! two levels is the triangle clipped to `lo <= z <= hi`. This is exact for the
//! piecewise-linear surface and needs no case tables.

use super::colormap::Colormap;
use super::layer::{cell_edges, Field, FieldKind};
use super::{fmt_tick, ticks, Axes};
use std::fmt::Write;

pub(crate) struct Colorbar {
    pub lo: f64,
    pub hi: f64,
    /// Inner band edges of a filled contour plot (discrete colours).
    pub bands: Option<Vec<f64>>,
}

type P = (f64, f64, f64);

/// The two triangles of every grid cell, as (x, y, z) corners.
fn triangles(f: &Field) -> Vec<[P; 3]> {
    let (nx, ny) = (f.x.len(), f.y.len());
    let mut out = Vec::new();
    if nx < 2 || ny < 2 || f.z.len() < nx * ny {
        return out;
    }
    let p = |i: usize, j: usize| (f.x[i], f.y[j], f.z[j * nx + i]);
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
            if [a, b, c, d].iter().any(|q| !q.2.is_finite()) {
                continue;
            }
            out.push([a, b, c]);
            out.push([a, c, d]);
        }
    }
    out
}

/// The level lines of a contour plot as pieces, per level (`contour3`).
pub(crate) fn level_lines(f: &Field) -> Vec<(f64, Vec<(P, P)>)> {
    let tris = triangles(f);
    f.levels().into_iter().map(|l| (l, tris.iter().filter_map(|t| level_segment(t, l)).collect())).collect()
}

fn lerp(a: P, b: P, level: f64) -> P {
    let t = (level - a.2) / (b.2 - a.2);
    (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1), level)
}

/// Keep the part of polygon `poly` where `keep(z)`; the boundary is at z = `level`.
fn clip(poly: &[P], level: f64, above: bool) -> Vec<P> {
    let inside = |p: &P| if above { p.2 >= level } else { p.2 <= level };
    let mut out = Vec::new();
    for k in 0..poly.len() {
        let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
        match (inside(&a), inside(&b)) {
            (true, true) => out.push(b),
            (true, false) => out.push(lerp(a, b, level)),
            (false, true) => {
                out.push(lerp(a, b, level));
                out.push(b);
            }
            (false, false) => {}
        }
    }
    out
}

/// Segments of the level line through one triangle.
fn level_segment(t: &[P; 3], level: f64) -> Option<(P, P)> {
    let mut pts = Vec::with_capacity(2);
    for k in 0..3 {
        let (a, b) = (t[k], t[(k + 1) % 3]);
        if (a.2 >= level) != (b.2 >= level) {
            pts.push(lerp(a, b, level));
        }
    }
    (pts.len() == 2).then(|| (pts[0], pts[1]))
}

pub(crate) fn draw(f: &Field, ax: &Axes, s: &mut String, cmap: &Colormap, clim: Option<(f64, f64)>) {
    let (lo, hi) = clim.unwrap_or_else(|| f.zrange());
    let norm = |v: f64| (v - lo) / (hi - lo);
    match f.kind {
        FieldKind::Image => {
            let (xe, ye) = (cell_edges(&f.x), cell_edges(&f.y));
            let nx = f.x.len();
            let many = f.x.len() * f.y.len() > 400;
            for j in 0..f.y.len() {
                for i in 0..nx {
                    let Some(&v) = f.z.get(j * nx + i) else { continue };
                    let (xa, xb) = (ax.sx(xe[i]), ax.sx(xe[i + 1]));
                    let (ya, yb) = (ax.sy(ye[j]), ax.sy(ye[j + 1]));
                    let (x, y, w, h) = (xa.min(xb), ya.min(yb), (xb - xa).abs(), (yb - ya).abs());
                    let col = if v.is_finite() { cmap.hex(norm(v)) } else { "#e5e7eb".into() };
                    // a hair of overlap hides anti-aliasing seams between cells
                    let pad = if many { 0.3 } else { 0.0 };
                    let _ = write!(s, r#"<rect x="{x:.2}" y="{y:.2}" width="{:.2}" height="{:.2}" fill="{col}"/>"#, w + pad, h + pad);
                    if f.annotate && v.is_finite() {
                        let fg = if cmap.is_dark(norm(v)) { "#ffffff" } else { "#111111" };
                        let size = (w.min(h) * 0.32).clamp(7.0, 12.0);
                        let _ = write!(
                            s,
                            r#"<text x="{:.2}" y="{:.2}" text-anchor="middle" font-size="{size:.1}" fill="{fg}">{}</text>"#,
                            x + w / 2.0,
                            y + h / 2.0 + size * 0.35,
                            fmt_value(v)
                        );
                    }
                }
            }
        }
        FieldKind::Filled => {
            let levels = f.levels();
            let mut edges = vec![lo];
            edges.extend(levels.iter().copied().filter(|l| *l > lo && *l < hi));
            edges.push(hi);
            let tris = triangles(f);
            for b in 0..edges.len() - 1 {
                let (a, c) = (edges[b], edges[b + 1]);
                let col = cmap.hex(norm((a + c) / 2.0));
                let mut d = String::new();
                for t in &tris {
                    let (tmin, tmax) = t.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(m, n), p| (m.min(p.2), n.max(p.2)));
                    if tmax < a || tmin > c {
                        continue;
                    }
                    let mut poly = t.to_vec();
                    if b > 0 {
                        poly = clip(&poly, a, true);
                    }
                    if b + 2 < edges.len() {
                        poly = clip(&poly, c, false);
                    }
                    if poly.len() < 3 {
                        continue;
                    }
                    for (k, p) in poly.iter().enumerate() {
                        let _ = write!(d, "{}{:.1},{:.1}", if k == 0 { 'M' } else { 'L' }, ax.sx(p.0), ax.sy(p.1));
                    }
                    d.push('Z');
                }
                if !d.is_empty() {
                    let _ = write!(s, r#"<path d="{d}" fill="{col}" stroke="{col}" stroke-width="0.6" stroke-linejoin="round"/>"#);
                }
            }
            // thin dark lines on the band edges
            draw_lines(f, ax, s, &levels, |_| "#1f2937".into(), 0.5);
        }
        FieldKind::Contour => {
            let levels = f.levels();
            draw_lines(f, ax, s, &levels, |l| cmap.hex(norm(l)), 1.4);
        }
    }
}

fn draw_lines(f: &Field, ax: &Axes, s: &mut String, levels: &[f64], color: impl Fn(f64) -> String, width: f64) {
    let tris = triangles(f);
    for &l in levels {
        let mut d = String::new();
        for t in &tris {
            if let Some((a, b)) = level_segment(t, l) {
                let _ = write!(d, "M{:.1},{:.1}L{:.1},{:.1}", ax.sx(a.0), ax.sy(a.1), ax.sx(b.0), ax.sy(b.1));
            }
        }
        if !d.is_empty() {
            let _ = write!(s, r#"<path class="contour" d="{d}" fill="none" stroke="{}" stroke-width="{width}" stroke-linecap="round"/>"#, color(l));
        }
    }
}

fn fmt_value(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e4 || v.abs() < 1e-2) {
        format!("{v:.1e}")
    } else if v == v.trunc() {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Draw a vertical colorbar at x, from `top` down `h` pixels.
pub(crate) fn colorbar(s: &mut String, cb: &Colorbar, x: f64, top: f64, h: f64, id: u64, cmap: &Colormap) {
    let w = 14.0;
    let (lo, hi) = (cb.lo, cb.hi);
    let y_of = |v: f64| top + h - (v - lo) / (hi - lo) * h;
    let norm = |v: f64| (v - lo) / (hi - lo);
    match &cb.bands {
        Some(levels) => {
            let mut edges = vec![lo];
            edges.extend(levels.iter().copied().filter(|l| *l > lo && *l < hi));
            edges.push(hi);
            for b in 0..edges.len() - 1 {
                let (ya, yb) = (y_of(edges[b + 1]), y_of(edges[b]));
                let _ = write!(s, r#"<rect x="{x:.1}" y="{ya:.2}" width="{w}" height="{:.2}" fill="{}"/>"#, yb - ya, cmap.hex(norm((edges[b] + edges[b + 1]) / 2.0)));
            }
        }
        None => {
            let _ = write!(s, r#"<linearGradient id="g{id:x}" x1="0" y1="1" x2="0" y2="0">"#);
            for k in 0..=20 {
                let t = k as f64 / 20.0;
                let _ = write!(s, r#"<stop offset="{t:.2}" stop-color="{}"/>"#, cmap.hex(t));
            }
            let _ = write!(s, r#"</linearGradient><rect x="{x:.1}" y="{top:.1}" width="{w}" height="{h:.1}" fill="url(#g{id:x})"/>"#);
        }
    }
    let _ = write!(s, r##"<rect class="colorbar" x="{x:.1}" y="{top:.1}" width="{w}" height="{h:.1}" fill="none" stroke="nm:frame"/>"##);
    for t in ticks(lo, hi, 6) {
        let y = y_of(t);
        let _ = write!(
            s,
            r##"<line x1="{:.1}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="nm:sub"/><text x="{:.1}" y="{:.1}" fill="nm:sub">{}</text>"##,
            x + w,
            x + w + 3.0,
            x + w + 6.0,
            y + 4.0,
            fmt_tick(t)
        );
    }
}

/// The colorbar's label, turned to run upwards along its right side.
pub(crate) fn colorbar_label(s: &mut String, label: &str, x: f64, top: f64, h: f64) {
    let t = format!("translate({:.1} {:.1}) rotate(-90)", x + 62.0, top + h / 2.0);
    s.push_str(&crate::tex::svg_label(label, &t, 12.0, crate::tex::Anchor::Middle, "nm:ink", ""));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipping_a_triangle_to_a_band() {
        let t = [(0.0, 0.0, 0.0), (1.0, 0.0, 1.0), (0.0, 1.0, 1.0)];
        let p = clip(&clip(&t, 0.25, true), 0.75, false);
        assert_eq!(p.len(), 4);
        assert!(p.iter().all(|q| q.2 >= 0.25 - 1e-12 && q.2 <= 0.75 + 1e-12));
        let seg = level_segment(&t, 0.5).unwrap();
        assert!((seg.0 .2 - 0.5).abs() < 1e-12 && (seg.0 .0 + seg.0 .1 - 0.5).abs() < 1e-12);
    }
}
