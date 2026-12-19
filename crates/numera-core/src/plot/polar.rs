//! Polar axes: series x is the angle in radians, y the radius.

use super::{fmt_tick, style, ticks, Dash, Figure, Marker, PlotKind};
use crate::tex::{svg_label, Anchor};
use std::fmt::Write;

pub(crate) fn draw(fig: &Figure, s: &mut String, top: f64, w: f64, h: f64) {
    let head = if fig.title.is_some() { 40.0 } else { 16.0 };
    let entries = !fig.legend_entries().is_empty() && fig.legend_loc != super::LegendLoc::Hidden;
    let r = ((w - if entries { 200.0 } else { 60.0 }).min(h - head - 30.0) / 2.0).max(20.0);
    let (cx, cy) = (if entries { r + 40.0 } else { w / 2.0 }, top + head + (h - head - 14.0) / 2.0);
    let rmax_data = fig.series.iter().flat_map(|s| s.y.iter()).filter(|v| v.is_finite()).fold(0.0f64, |a, &v| a.max(v.abs()));
    let rmax_data = fig.ylim.map(|l| l.1).unwrap_or(if rmax_data > 0.0 { rmax_data } else { 1.0 });
    let rt: Vec<f64> = ticks(0.0, rmax_data, 4).into_iter().filter(|t| *t > 0.0).collect();
    let step = if rt.len() >= 2 { rt[1] - rt[0] } else { rmax_data };
    let rmax = if fig.ylim.is_some() { rmax_data } else { (rmax_data / step).ceil() * step };
    let px = |th: f64, rr: f64| (cx + rr / rmax * r * th.cos(), cy - rr / rmax * r * th.sin());

    // grid: rings and spokes
    let _ = write!(s, r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="none" stroke="#9ca3af"/>"##);
    let mut t = step;
    while t < rmax - step * 1e-9 {
        let rr = t / rmax * r;
        let _ = write!(s, r##"<circle class="ring" cx="{cx:.1}" cy="{cy:.1}" r="{rr:.1}" fill="none" stroke="#e5e7eb"/>"##);
        let (lx, ly) = px(75f64.to_radians(), t);
        let _ = write!(s, r##"<text x="{:.1}" y="{ly:.1}" fill="#6b7280" font-size="11">{}</text>"##, lx + 3.0, fmt_tick(t));
        t += step;
    }
    for k in 0..12 {
        let th = (k as f64 * 30.0).to_radians();
        let (x, y) = px(th, rmax);
        let _ = write!(s, r##"<line x1="{cx:.1}" y1="{cy:.1}" x2="{x:.1}" y2="{y:.1}" stroke="#e5e7eb"/>"##);
        let (lx, ly) = (cx + (r + 14.0) * th.cos(), cy - (r + 14.0) * th.sin() + 4.0);
        let _ = write!(s, r##"<text x="{lx:.1}" y="{ly:.1}" text-anchor="middle" fill="#374151">{}°</text>"##, k * 30);
    }
    let id = super::fnv(fig.series.iter().flat_map(|s| s.x.iter().chain(&s.y)).map(|v| v.to_bits()).chain([top.to_bits()]));
    let _ = write!(s, r#"<clipPath id="p{id:x}"><circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}"/></clipPath><g clip-path="url(#p{id:x})">"#, r + 1.0);
    for (i, ser) in fig.series.iter().enumerate() {
        let col = fig.series_color(i);
        let st = fig.style(i);
        let pts: Vec<(f64, f64)> =
            ser.x.iter().zip(&ser.y).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(&a, &b)| px(a, b)).collect();
        let markers_only = ser.kind == PlotKind::Scatter || st.dash == Some(Dash::None);
        if !markers_only {
            let mut d = String::new();
            for (k, (x, y)) in pts.iter().enumerate() {
                let _ = write!(d, "{}{x:.2},{y:.2}", if k == 0 { 'M' } else { 'L' });
            }
            let _ = write!(
                s,
                r#"<path d="{d}" fill="none" stroke="{col}" stroke-width="{}" stroke-linejoin="round"{}/>"#,
                st.width.unwrap_or(1.8),
                style::dash_attr(st.dash.unwrap_or_default())
            );
        }
        if let Some(m) = st.marker.or(markers_only.then_some(Marker::Circle)) {
            for &(x, y) in &pts {
                style::marker_svg(s, m, x, y, 3.0, &col);
            }
        }
    }
    s.push_str("</g>");
    let lw = super::legend_width(&fig.legend_entries());
    fig.draw_legend(s, cx + r + 30.0, top + head, lw + 8.0, h - head);
    if let Some(t) = &fig.title {
        s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", w / 2.0, top + 24.0), 15.0, Anchor::Middle, "#111827", r#" font-weight="600""#));
    }
}
