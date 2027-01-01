//! Marks on cartesian axes that need more than x/y: histogram bars, error bars,
//! box plots and quiver arrows.

use super::layer::{BubbleColors, Bubbles, Boxes, Layer, Polygons, Quiver};
use super::style::{marker_svg, Marker, Style, MARKER_SIZE};
use super::Axes;
use std::fmt::Write;

/// `st`: the layer's style: `"MarkerSize"` of error bars' points (default 6 points),
/// `"LineWidth"` and `"LineStyle"` of its lines.
pub(crate) fn draw(l: &Layer, ax: &Axes, s: &mut String, col: &str, cmap: &super::Colormap, st: &Style, clim: Option<(f64, f64)>) {
    let msize = st.marker_size;
    // the width and dashes of a layer's lines, with its own default width
    // (round ends are the marks' own: dotted lines must not set them twice)
    let line = |default: f64| format!(r#"stroke-width="{}"{}"#, st.width.unwrap_or(default), st.dash.map_or("", super::style::dash_attr).replace(r#" stroke-linecap="round""#, ""));
    match l {
        Layer::Hist(h) => {
            let base = ax.base();
            for (k, &c) in h.counts.iter().enumerate() {
                let (Some(&a), Some(&b)) = (h.edges.get(k), h.edges.get(k + 1)) else { break };
                let (xa, xb, y) = (ax.sx(a), ax.sx(b), ax.sy(c));
                if !(xa.is_finite() && xb.is_finite() && y.is_finite()) {
                    continue;
                }
                let (top, hgt) = if y < base { (y, base - y) } else { (base, y - base) };
                // narrow bars (many bins) get no outline, which would hide them
                // "EdgeColor" and "LineWidth" give every bin an outline of that colour and width
                let outline = match (st.edge.as_deref(), st.width) {
                    (Some("none"), _) => String::new(),
                    (Some(e), w) => format!(r#" stroke="{e}" stroke-width="{}""#, w.unwrap_or(0.8)),
                    (None, Some(w)) => format!(r##" stroke="nm:ink" stroke-width="{w}""##),
                    (None, None) if (xb - xa).abs() >= 4.0 => r##" stroke="nm:bg" stroke-width="0.8""##.to_string(),
                    (None, None) => String::new(),
                };
                let _ = write!(
                    s,
                    r##"<rect class="bin" x="{:.2}" y="{top:.2}" width="{:.2}" height="{hgt:.2}" fill="{col}" fill-opacity="0.8"{outline}/>"##,
                    xa.min(xb),
                    (xb - xa).abs()
                );
            }
        }
        Layer::ErrorBar(e) => {
            let r = msize.map_or(2.5, |m| 2.5 * m / super::MARKER_SIZE);
            let mut d = String::new();
            for (k, (&x, &y)) in e.x.iter().zip(&e.y).enumerate() {
                let (px, py) = (ax.sx(x), ax.sy(y));
                if !(px.is_finite() && py.is_finite()) {
                    continue;
                }
                let _ = write!(d, "{}{px:.2},{py:.2}", if d.is_empty() { 'M' } else { 'L' });
                let err = e.err.get(k).copied().unwrap_or(0.0).abs();
                let (ya, yb) = (ax.sy(y - err), ax.sy(y + err));
                if ya.is_finite() && yb.is_finite() {
                    let _ = write!(
                        s,
                        r#"<path class="errorbar" d="M{px:.2},{ya:.2}V{yb:.2}M{:.2},{ya:.2}H{:.2}M{:.2},{yb:.2}H{:.2}" stroke="{col}" stroke-width="{}"/>"#,
                        px - 4.0,
                        px + 4.0,
                        px - 4.0,
                        px + 4.0,
                        // error bars stay solid; only their width follows LineWidth
                        st.width.unwrap_or(1.3)
                    );
                }
                match st.marker {
                    Some(m) => marker_svg(s, m, px, py, r * 1.2, col),
                    None => {
                        let _ = write!(s, r#"<circle cx="{px:.2}" cy="{py:.2}" r="{r:.2}" fill="{col}"/>"#);
                    }
                }
            }
            if !d.is_empty() {
                let _ = write!(s, r#"<path d="{d}" fill="none" stroke="{col}" {}/>"#, line(1.6));
            }
        }
        Layer::Boxes(b) => draw_boxes(b, ax, s, st),
        Layer::Quiver(q) => draw_quiver(q, ax, s, col, &line(1.3)),
        Layer::Bubbles(b) => draw_bubbles(b, ax, s, col, cmap, msize, clim),
        Layer::Polygons(p) => draw_polygons(p, ax, s, col, cmap, clim, st),
        Layer::Field(_) | Layer::Raster(_) | Layer::Surface(_) | Layer::Pie(_) => {}
    }
}

/// Filled shapes, rings closed, holes left open (even-odd).
fn draw_polygons(p: &Polygons, ax: &Axes, s: &mut String, col: &str, cmap: &super::Colormap, clim: Option<(f64, f64)>, st: &Style) {
    let (lo, hi) = clim.unwrap_or_else(|| p.crange());
    let edge = match p.edge.as_deref() {
        _ if st.dash == Some(super::Dash::None) => String::from(r#" stroke="none""#),
        Some("none") => String::from(r#" stroke="none""#),
        e => format!(r#" stroke="{}" stroke-width="{}" stroke-linejoin="round"{}"#, e.unwrap_or(col), st.width.unwrap_or(0.8), st.dash.map_or("", super::style::dash_attr)),
    };
    for (k, (xs, ys)) in p.shapes.iter().enumerate() {
        let mut d = String::new();
        let mut open = false;
        for (&x, &y) in xs.iter().zip(ys) {
            let (px, py) = (ax.sx(x), ax.sy(y));
            if px.is_finite() && py.is_finite() {
                let _ = write!(d, "{}{px:.2},{py:.2}", if open { 'L' } else { 'M' });
                open = true;
            } else if open {
                d.push('Z');
                open = false;
            }
        }
        if open {
            d.push('Z');
        }
        if d.is_empty() {
            continue;
        }
        let fill = match &p.values {
            Some(v) => match v.get(k) {
                Some(t) if t.is_finite() => {
                    let (r, g, b) = cmap.rgb((t - lo) / (hi - lo));
                    format!("#{r:02x}{g:02x}{b:02x}")
                }
                // a shape without a value is drawn as an outline only
                _ => String::from("none"),
            },
            None => col.to_string(),
        };
        let _ = write!(s, r#"<path class="polygon" d="{d}" fill="{fill}" fill-opacity="{:.3}" fill-rule="evenodd"{edge}/>"#, p.face_alpha.clamp(0.0, 1.0));
    }
}

/// Markers sized by area (points², as MATLAB's `S`) and coloured per point.
/// `"MarkerSize"` scales the sizes (6, the default, leaves them as given).
fn draw_bubbles(b: &Bubbles, ax: &Axes, s: &mut String, col: &str, cmap: &super::Colormap, msize: Option<f64>, clim: Option<(f64, f64)>) {
    let scale = msize.map_or(1.0, |m| m / MARKER_SIZE);
    let (lo, hi) = clim.unwrap_or_else(|| b.crange());
    for (k, (&x, &y)) in b.x.iter().zip(&b.y).enumerate() {
        let (px, py) = (ax.sx(x), ax.sy(y));
        let area = b.sizes.get(k).or(b.sizes.first()).copied().unwrap_or(36.0);
        if !(px.is_finite() && py.is_finite() && area.is_finite() && area > 0.0) {
            continue;
        }
        let c = match &b.colors {
            BubbleColors::One => col.to_string(),
            BubbleColors::Values(v) => {
                let Some(&t) = v.get(k).or(if v.len() == 1 { v.first() } else { None }) else { continue };
                if t.is_nan() {
                    continue;
                }
                let (r, g, bl) = cmap.rgb((t - lo) / (hi - lo));
                format!("#{r:02x}{g:02x}{bl:02x}")
            }
            BubbleColors::Rgb(v) => v.get(k).or(if v.len() == 1 { v.first() } else { None }).cloned().unwrap_or_else(|| col.to_string()),
        };
        let r = area.sqrt() / 2.0 * scale;
        match (b.marker, b.filled) {
            (Marker::Circle, true) => {
                let _ = write!(s, r#"<circle cx="{px:.2}" cy="{py:.2}" r="{r:.2}" fill="{c}" fill-opacity="0.75"/>"#);
            }
            (Marker::Circle, false) => {
                let _ = write!(s, r#"<circle cx="{px:.2}" cy="{py:.2}" r="{r:.2}" fill="none" stroke="{c}" stroke-width="1.2"/>"#);
            }
            (m, filled) => {
                let mut one = String::new();
                marker_svg(&mut one, m, px, py, r, &c);
                if !filled {
                    one = one.replace(&format!(r#"fill="{c}""#), &format!(r#"fill="none" stroke="{c}" stroke-width="1.2""#));
                }
                s.push_str(&one);
            }
        }
    }
}

/// Linear-interpolation quantile of sorted data (`p` in [0, 1]).
pub fn quantile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let h = p * (sorted.len() - 1) as f64;
    let (i, f) = (h.floor() as usize, h.fract());
    if i + 1 < sorted.len() { sorted[i] + f * (sorted[i + 1] - sorted[i]) } else { sorted[i] }
}

/// Box statistics of one group: (q1, median, q3, lower whisker, upper whisker, outliers).
/// Whiskers reach the most extreme points within 1.5 IQR of the box.
pub fn box_stats(data: &[f64]) -> Option<(f64, f64, f64, f64, f64, Vec<f64>)> {
    let mut v: Vec<f64> = data.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let (q1, med, q3) = (quantile(&v, 0.25), quantile(&v, 0.5), quantile(&v, 0.75));
    let iqr = q3 - q1;
    let (lo_f, hi_f) = (q1 - 1.5 * iqr, q3 + 1.5 * iqr);
    let lo = v.iter().copied().find(|&x| x >= lo_f).unwrap_or(q1);
    let hi = v.iter().rev().copied().find(|&x| x <= hi_f).unwrap_or(q3);
    let out = v.iter().copied().filter(|&x| x < lo_f || x > hi_f).collect();
    Some((q1, med, q3, lo, hi, out))
}

/// Gaussian kernel density of `data` at `n` points from its lowest to highest value:
/// (positions, densities). Bandwidth `h`, or Silverman's rule of thumb.
pub(crate) fn kde(data: &[f64], h: Option<f64>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let v: Vec<f64> = data.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return (vec![], vec![]);
    }
    let len = v.len() as f64;
    let mean = v.iter().sum::<f64>() / len;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (len - 1.0).max(1.0)).sqrt();
    let mut sorted = v.clone();
    sorted.sort_by(f64::total_cmp);
    let q = |p: f64| {
        let k = p * (len - 1.0);
        let (i, f) = (k.floor() as usize, k - k.floor());
        sorted[i] + (sorted[(i + 1).min(sorted.len() - 1)] - sorted[i]) * f
    };
    let iqr = q(0.75) - q(0.25);
    let spread = if iqr > 0.0 { sd.min(iqr / 1.34) } else { sd };
    let (lo, hi) = (sorted[0], sorted[sorted.len() - 1]);
    let h = h.unwrap_or_else(|| {
        let s = 0.9 * spread * len.powf(-0.2);
        if s > 0.0 { s } else { ((hi - lo).abs() * 0.1).max(lo.abs() * 0.01).max(1e-3) }
    });
    let xs: Vec<f64> = if hi > lo { (0..n).map(|k| lo + (hi - lo) * k as f64 / (n - 1) as f64).collect() } else { vec![lo] };
    let norm = 1.0 / (len * h * (2.0 * std::f64::consts::PI).sqrt());
    let ds = xs.iter().map(|&x| norm * v.iter().map(|&d| (-0.5 * ((x - d) / h).powi(2)).exp()).sum::<f64>()).collect();
    (xs, ds)
}

fn draw_violins(b: &Boxes, ax: &Axes, s: &mut String, st: &Style) {
    let unit = (ax.sx(1.0) - ax.sx(0.0)).abs();
    let hw = (unit * 0.4).min(60.0);
    let shapes: Vec<(Vec<f64>, Vec<f64>)> = b.groups.iter().map(|g| kde(g, b.bandwidth, 80)).collect();
    // one scale for all, so the widths compare densities
    let peak = shapes.iter().flat_map(|(_, d)| d.iter().copied()).fold(0.0, f64::max);
    for (g, ((xs, ds), data)) in shapes.iter().zip(&b.groups).enumerate() {
        let Some((q1, med, q3, lo, hi, _)) = box_stats(data) else { continue };
        let col = st.color.as_deref().unwrap_or(super::PALETTE[g % super::PALETTE.len()]);
        let lw = |w: f64| st.width.map_or(w, |v| v * w / 1.5);
        let x = ax.sx(g as f64 + 1.0);
        let w = |d: f64| if peak > 0.0 { d / peak * hw } else { hw * 0.1 };
        let mut d = String::new();
        if xs.len() == 1 {
            let y = ax.sy(xs[0]);
            let _ = write!(d, "M{:.2},{y:.2}H{:.2}", x - hw * 0.3, x + hw * 0.3);
        } else {
            for (k, (&v, &de)) in xs.iter().zip(ds).enumerate() {
                let _ = write!(d, "{}{:.2},{:.2}", if k == 0 { "M" } else { "L" }, x - w(de), ax.sy(v));
            }
            for (&v, &de) in xs.iter().zip(ds).rev() {
                let _ = write!(d, "L{:.2},{:.2}", x + w(de), ax.sy(v));
            }
            d.push('Z');
        }
        let _ = write!(s, r#"<path class="violin" d="{d}" fill="{col}" fill-opacity="0.3" stroke="{col}" stroke-width="{}"/>"#, lw(1.4));
        let _ = write!(s, r#"<path d="M{x:.2},{:.2}V{:.2}" stroke="{col}" stroke-width="1.2"/>"#, ax.sy(lo), ax.sy(hi));
        let bw = (hw * 0.12).max(2.5);
        let (y1, y3) = (ax.sy(q1), ax.sy(q3));
        let _ = write!(s, r#"<rect class="box" x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{col}" stroke="none"/>"#, x - bw / 2.0, y3.min(y1), bw, (y1 - y3).abs());
        let _ = write!(s, r##"<circle class="median" cx="{x:.2}" cy="{:.2}" r="3.2" fill="nm:bg" stroke="{col}" stroke-width="1.5"/>"##, ax.sy(med));
    }
}

/// `st`: `"Color"` (one colour for every group instead of the palette) and `"LineWidth"`.
fn draw_boxes(b: &Boxes, ax: &Axes, s: &mut String, st: &Style) {
    if b.violin {
        return draw_violins(b, ax, s, st);
    }
    let unit = (ax.sx(1.0) - ax.sx(0.0)).abs();
    let hw = (unit * 0.28).min(40.0);
    for (g, data) in b.groups.iter().enumerate() {
        let Some((q1, med, q3, lo, hi, out)) = box_stats(data) else { continue };
        let col = st.color.as_deref().unwrap_or(super::PALETTE[g % super::PALETTE.len()]);
        let lw = |w: f64| st.width.map_or(w, |v| v * w / 1.5);
        let x = ax.sx(g as f64 + 1.0);
        let (y1, ym, y3, yl, yh) = (ax.sy(q1), ax.sy(med), ax.sy(q3), ax.sy(lo), ax.sy(hi));
        let _ = write!(
            s,
            r#"<path d="M{x:.2},{y3:.2}V{yh:.2}M{x:.2},{y1:.2}V{yl:.2}M{:.2},{yh:.2}H{:.2}M{:.2},{yl:.2}H{:.2}" stroke="{col}" stroke-width="{}"/>"#,
            x - hw / 2.0,
            x + hw / 2.0,
            x - hw / 2.0,
            x + hw / 2.0,
            lw(1.3)
        );
        let _ = write!(
            s,
            r#"<rect class="box" x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{col}" fill-opacity="0.25" stroke="{col}" stroke-width="{}"/>"#,
            x - hw,
            y3.min(y1),
            2.0 * hw,
            (y1 - y3).abs(),
            lw(1.5)
        );
        let _ = write!(s, r#"<line class="median" x1="{:.2}" y1="{ym:.2}" x2="{:.2}" y2="{ym:.2}" stroke="{col}" stroke-width="{}"/>"#, x - hw, x + hw, lw(2.5));
        for o in out {
            let _ = write!(s, r##"<circle class="outlier" cx="{x:.2}" cy="{:.2}" r="3" fill="none" stroke="{col}" stroke-width="1.3"/>"##, ax.sy(o));
        }
    }
}

/// Data-units multiplier for arrow lengths. Automatic scaling makes the longest arrow
/// about 90 % of the typical spacing between arrow positions.
pub(crate) fn quiver_scale(q: &Quiver) -> f64 {
    if q.scale > 0.0 {
        return q.scale;
    }
    let n = q.x.len().min(q.y.len()).max(1);
    let span = |v: &[f64]| {
        let (a, b) = v.iter().filter(|x| x.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
        if a.is_finite() { b - a } else { 0.0 }
    };
    let (sx, sy) = (span(&q.x), span(&q.y));
    let side = (n as f64).sqrt().max(1.0);
    let spacing = match (sx > 0.0, sy > 0.0) {
        (true, true) => (sx / (side - 1.0).max(1.0)).min(sy / (side - 1.0).max(1.0)),
        (true, false) => sx / (n as f64 - 1.0).max(1.0),
        (false, true) => sy / (n as f64 - 1.0).max(1.0),
        _ => 1.0,
    };
    let maxlen = q.u.iter().zip(&q.v).map(|(u, v)| u.hypot(*v)).filter(|l| l.is_finite()).fold(0.0, f64::max);
    if maxlen > 0.0 { 0.9 * spacing / maxlen } else { 1.0 }
}

fn draw_quiver(q: &Quiver, ax: &Axes, s: &mut String, col: &str, line: &str) {
    let k = quiver_scale(q);
    let mut d = String::new();
    for i in 0..q.x.len().min(q.y.len()).min(q.u.len()).min(q.v.len()) {
        let (x0, y0) = (ax.sx(q.x[i]), ax.sy(q.y[i]));
        let (x1, y1) = (ax.sx(q.x[i] + k * q.u[i]), ax.sy(q.y[i] + k * q.v[i]));
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            continue;
        }
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            continue;
        }
        let head = (len * 0.3).min(7.0);
        let (ux, uy) = (dx / len, dy / len);
        let (hx, hy) = (x1 - ux * head, y1 - uy * head);
        let (px, py) = (-uy * head * 0.45, ux * head * 0.45);
        let _ = write!(d, "M{x0:.2},{y0:.2}L{x1:.2},{y1:.2}M{:.2},{:.2}L{x1:.2},{y1:.2}L{:.2},{:.2}", hx + px, hy + py, hx - px, hy - py);
    }
    if !d.is_empty() {
        let _ = write!(s, r#"<path class="quiver" d="{d}" fill="none" stroke="{col}" {line} stroke-linecap="round" stroke-linejoin="round"/>"#);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn box_statistics() {
        let (q1, med, q3, lo, hi, out) = box_stats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 100.0]).unwrap();
        assert_eq!((q1, med, q3), (3.0, 5.0, 7.0));
        assert_eq!((lo, hi), (1.0, 8.0));
        assert_eq!(out, vec![100.0]);
    }
}
