//! Pie charts.

use super::layer::Pie;
use super::{Figure, PALETTE};
use crate::tex::{svg_label, Anchor};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

pub(crate) fn draw(fig: &Figure, p: &Pie, s: &mut String, top: f64, w: f64, h: f64) {
    let head = if fig.title.is_some() { 36.0 } else { 8.0 };
    let (cx, cy) = (w / 2.0, top + head + (h - head) / 2.0);
    let r = ((w.min(h - head)) / 2.0 - 40.0).max(20.0);
    let total: f64 = p.values.iter().filter(|v| v.is_finite() && **v > 0.0).sum();
    if total > 0.0 {
        // start at 12 o'clock and go clockwise
        let mut a0 = -FRAC_PI_2;
        for (k, &v) in p.values.iter().enumerate() {
            if !(v.is_finite() && v > 0.0) {
                continue;
            }
            let frac = v / total;
            let a1 = a0 + frac * TAU;
            let col = PALETTE[k % PALETTE.len()];
            if frac > 0.9999 {
                let _ = write!(s, r##"<circle class="wedge" cx="{cx:.2}" cy="{cy:.2}" r="{r:.2}" fill="{col}" stroke="#ffffff"/>"##);
            } else {
                let large = if frac > 0.5 { 1 } else { 0 };
                let _ = write!(
                    s,
                    r##"<path class="wedge" d="M{cx:.2},{cy:.2}L{:.2},{:.2}A{r:.2},{r:.2} 0 {large} 1 {:.2},{:.2}Z" fill="{col}" stroke="#ffffff" stroke-width="1.5"/>"##,
                    cx + r * a0.cos(),
                    cy + r * a0.sin(),
                    cx + r * a1.cos(),
                    cy + r * a1.sin()
                );
            }
            let am = (a0 + a1) / 2.0;
            let pct = format!("{:.0}%", frac * 100.0);
            let text = match p.labels.get(k) {
                Some(l) if !l.is_empty() => format!("{l} ({pct})"),
                _ => pct,
            };
            let (lx, ly) = (cx + (r + 12.0) * am.cos(), cy + (r + 12.0) * am.sin() + 4.0);
            let anchor = if am.cos() > 0.15 { Anchor::Start } else if am.cos() < -0.15 { Anchor::End } else { Anchor::Middle };
            s.push_str(&svg_label(&text, &format!("translate({lx:.1} {ly:.1})"), 12.0, anchor, "#111827", ""));
            a0 = a1;
        }
    }
    if let Some(t) = &fig.title {
        s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", w / 2.0, top + 24.0), 15.0, Anchor::Middle, "#111827", r#" font-weight="600""#));
    }
}
