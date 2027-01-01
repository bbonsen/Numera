//! Gridded scalar fields: contour lines, filled contours, images/heatmaps, and the colorbar.
//!
//! Contours split every grid cell into two triangles and interpolate linearly inside
//! each: a level line crosses a triangle in one straight segment, and a band between
//! two levels is the triangle clipped to `lo <= z <= hi`. This is exact for the
//! piecewise-linear surface and needs no case tables.

use super::colormap::Colormap;
use super::layer::{cell_edges, Field, FieldKind};
use super::{fmt_tick, ticks, Axes, CbarLoc, CbarStyle};
use crate::tex::Anchor;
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

/// `st`: the layer's style: `"Color"` (one colour for the level lines), `"LineWidth"`, `"LineStyle"`.
pub(crate) fn draw(f: &Field, ax: &Axes, s: &mut String, cmap: &Colormap, clim: Option<(f64, f64)>, st: &super::Style) {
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
            let dark = st.color.clone().unwrap_or_else(|| "#1f2937".into());
            draw_lines(f, ax, s, &levels, |_| dark.clone(), st, 0.5);
        }
        FieldKind::Contour => {
            let levels = f.levels();
            draw_lines(f, ax, s, &levels, |l| st.color.clone().unwrap_or_else(|| cmap.hex(norm(l))), st, 1.4);
        }
    }
}

fn draw_lines(f: &Field, ax: &Axes, s: &mut String, levels: &[f64], color: impl Fn(f64) -> String, st: &super::Style, width: f64) {
    if st.dash == Some(super::Dash::None) {
        return;
    }
    let width = st.width.unwrap_or(width);
    let dash = st.dash.map_or("", super::style::dash_attr).replace(r#" stroke-linecap="round""#, "");
    let tris = triangles(f);
    for &l in levels {
        let mut d = String::new();
        for t in &tris {
            if let Some((a, b)) = level_segment(t, l) {
                let _ = write!(d, "M{:.1},{:.1}L{:.1},{:.1}", ax.sx(a.0), ax.sy(a.1), ax.sx(b.0), ax.sy(b.1));
            }
        }
        if !d.is_empty() {
            let _ = write!(s, r#"<path class="contour" d="{d}" fill="none" stroke="{}" stroke-width="{width}" stroke-linecap="round"{dash}/>"#, color(l));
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

/// The ticks of a colorbar and their labels: `Ticks` within the range, or round numbers;
/// `TickLabels` in order (ticks past the last label get none).
pub(crate) fn colorbar_ticks(cb: &Colorbar, style: &CbarStyle) -> Vec<(f64, String)> {
    let (lo, hi) = (cb.lo.min(cb.hi), cb.lo.max(cb.hi));
    let given = style.ticks.is_some();
    let at: Vec<f64> = style.ticks.clone().unwrap_or_else(|| ticks(cb.lo, cb.hi, 6));
    // each label goes with its tick, before ticks outside the range are left out
    at.into_iter()
        .enumerate()
        .map(|(i, t)| {
            let l = match &style.labels {
                Some(ls) => ls.get(i).cloned().unwrap_or_default(),
                None => fmt_tick(t),
            };
            (t, l)
        })
        .filter(|(t, _)| !given || (*t >= lo - 1e-9 * (hi - lo) && *t <= hi + 1e-9 * (hi - lo)))
        .collect()
}

/// Draw a colorbar: upright at x from `top` down `len` pixels (east, west: the ticks on the
/// side away from the plot), or lying at y = `top` from x across `len` (north, south).
#[allow(clippy::too_many_arguments)]
pub(crate) fn colorbar(s: &mut String, cb: &Colorbar, x: f64, top: f64, len: f64, id: u64, cmap: &Colormap, style: &CbarStyle) {
    let w = 14.0;
    let (lo, hi) = (cb.lo, cb.hi);
    let flat = matches!(style.loc, CbarLoc::North | CbarLoc::South);
    // the position along the bar of a value
    let at = |v: f64| if flat { x + (v - lo) / (hi - lo) * len } else { top + len - (v - lo) / (hi - lo) * len };
    let norm = |v: f64| (v - lo) / (hi - lo);
    // the frame's width and height as written before lying bars came (the help's pictures stay alike)
    let (bw, bh) = if flat { (format!("{len:.1}"), format!("{w}")) } else { (format!("{w}"), format!("{len:.1}")) };
    match &cb.bands {
        Some(levels) => {
            let mut edges = vec![lo];
            edges.extend(levels.iter().copied().filter(|l| *l > lo && *l < hi));
            edges.push(hi);
            for b in 0..edges.len() - 1 {
                let fill = cmap.hex(norm((edges[b] + edges[b + 1]) / 2.0));
                if flat {
                    let (xa, xb) = (at(edges[b]), at(edges[b + 1]));
                    let _ = write!(s, r#"<rect x="{xa:.2}" y="{top:.1}" width="{:.2}" height="{w}" fill="{fill}"/>"#, xb - xa);
                } else {
                    let (ya, yb) = (at(edges[b + 1]), at(edges[b]));
                    let _ = write!(s, r#"<rect x="{x:.1}" y="{ya:.2}" width="{w}" height="{:.2}" fill="{fill}"/>"#, yb - ya);
                }
            }
        }
        None => {
            let dir = if flat { r#"x1="0" y1="0" x2="1" y2="0""# } else { r#"x1="0" y1="1" x2="0" y2="0""# };
            let _ = write!(s, r#"<linearGradient id="g{id:x}" {dir}>"#);
            for k in 0..=20 {
                let t = k as f64 / 20.0;
                let _ = write!(s, r#"<stop offset="{t:.2}" stop-color="{}"/>"#, cmap.hex(t));
            }
            let _ = write!(s, r#"</linearGradient><rect x="{x:.1}" y="{top:.1}" width="{bw}" height="{bh}" fill="url(#g{id:x})"/>"#);
        }
    }
    let _ = write!(s, r##"<rect class="colorbar" x="{x:.1}" y="{top:.1}" width="{bw}" height="{bh}" fill="none" stroke="nm:frame"/>"##);
    for (t, label) in colorbar_ticks(cb, style) {
        let p = at(t);
        let (x1, y1, x2, y2, tx, ty, anchor) = match style.loc {
            CbarLoc::East => (x + w, p, x + w + 3.0, p, x + w + 6.0, p + 4.0, Anchor::Start),
            CbarLoc::West => (x - 3.0, p, x, p, x - 6.0, p + 4.0, Anchor::End),
            CbarLoc::South => (p, top + w, p, top + w + 3.0, p, top + w + 15.0, Anchor::Middle),
            CbarLoc::North => (p, top - 3.0, p, top, p, top - 6.0, Anchor::Middle),
        };
        let _ = write!(s, r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="nm:sub"/>"##);
        if style.loc == CbarLoc::East && style.labels.is_none() {
            // numbers on the right, as they always were
            let _ = write!(s, r##"<text x="{tx:.1}" y="{ty:.1}" fill="nm:sub">{label}</text>"##);
        } else if !label.is_empty() {
            super::tick_label(s, tx, ty, anchor, &label, "nm:sub");
        }
    }
}

/// The colorbar's label: turned to run upwards beside an upright bar, under or over a lying one.
pub(crate) fn colorbar_label(s: &mut String, label: &str, x: f64, top: f64, len: f64, loc: CbarLoc) {
    let t = match loc {
        CbarLoc::East => format!("translate({:.1} {:.1}) rotate(-90)", x + 62.0, top + len / 2.0),
        CbarLoc::West => format!("translate({:.1} {:.1}) rotate(-90)", x - 48.0, top + len / 2.0),
        CbarLoc::South => format!("translate({:.1} {:.1})", x + len / 2.0, top + 14.0 + 34.0),
        CbarLoc::North => format!("translate({:.1} {:.1})", x + len / 2.0, top - 24.0),
    };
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
