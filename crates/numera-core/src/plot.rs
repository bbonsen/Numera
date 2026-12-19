//! Minimal plot model and SVG renderer.
//!
//! The [`Figure`] struct is the seed of the plot specification described in
//! ARCHITECTURE.md §6; the GUI will render the same struct interactively.

use crate::tex::{svg_label, Anchor};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotKind {
    Line,
    Scatter,
    Bar,
    Stairs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub label: Option<String>,
    pub kind: PlotKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Figure {
    pub title: Option<String>,
    pub xlabel: Option<String>,
    pub ylabel: Option<String>,
    pub grid: bool,
    pub series: Vec<Series>,
    /// A typeset formula instead of a plot (made by `show()`): LaTeX math, or text with `$…$`.
    pub math: Option<String>,
}

const PALETTE: &[&str] = &["#2563eb", "#dc2626", "#16a34a", "#9333ea", "#ea580c", "#0891b2", "#4b5563"];

/// "Nice" tick positions covering [lo, hi].
fn ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    let span = (hi - lo).max(1e-300);
    let raw = span / target as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| span / s <= target as f64).unwrap_or(10.0 * mag);
    let start = (lo / step).ceil() * step;
    let mut v = Vec::new();
    let mut t = start;
    while t <= hi + step * 1e-9 {
        v.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
        t += step;
    }
    v
}

fn fmt_tick(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

impl Figure {
    pub fn to_svg(&self) -> String {
        if let Some(m) = &self.math {
            return crate::tex::display_svg(m);
        }
        let (w, h) = (640.0, 400.0);
        let (ml, mr, mt, mb) = (64.0, 20.0, if self.title.is_some() { 40.0 } else { 20.0 }, 52.0);
        let pw = w - ml - mr;
        let ph = h - mt - mb;

        let finite = |v: &&f64| v.is_finite();
        let xs = self.series.iter().flat_map(|s| s.x.iter()).filter(finite);
        let ys = self.series.iter().flat_map(|s| s.y.iter()).filter(finite);
        let (mut x0, mut x1) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        let (mut y0, mut y1) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        if !x0.is_finite() {
            (x0, x1, y0, y1) = (0.0, 1.0, 0.0, 1.0);
        }
        if self.series.iter().any(|s| s.kind == PlotKind::Bar) {
            y0 = y0.min(0.0);
            x0 -= 0.5;
            x1 += 0.5;
        }
        if x1 - x0 < 1e-12 {
            x0 -= 1.0;
            x1 += 1.0;
        }
        if y1 - y0 < 1e-12 {
            y0 -= 1.0;
            y1 += 1.0;
        } else {
            let pad = (y1 - y0) * 0.05;
            y0 -= pad;
            y1 += pad;
        }
        let sx = |x: f64| ml + (x - x0) / (x1 - x0) * pw;
        let sy = |y: f64| mt + ph - (y - y0) / (y1 - y0) * ph;

        let mut s = String::new();
        let _ = write!(
            s,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="system-ui, sans-serif" font-size="12">"#
        );
        let _ = write!(s, r##"<rect width="100%" height="100%" fill="#ffffff"/>"##);
        // grid & ticks
        for t in ticks(x0, x1, 8) {
            let x = sx(t);
            if self.grid {
                let _ = write!(s, r##"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="#e5e7eb"/>"##, mt + ph);
            }
            let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="#374151">{}</text>"##, mt + ph + 16.0, fmt_tick(t));
        }
        for t in ticks(y0, y1, 6) {
            let y = sy(t);
            if self.grid {
                let _ = write!(s, r##"<line x1="{ml}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#e5e7eb"/>"##, ml + pw);
            }
            let _ = write!(s, r##"<text x="{:.1}" y="{:.1}" text-anchor="end" fill="#374151">{}</text>"##, ml - 6.0, y + 4.0, fmt_tick(t));
        }
        let _ = write!(s, r##"<rect x="{ml}" y="{mt}" width="{pw}" height="{ph}" fill="none" stroke="#9ca3af"/>"##);
        let _ = write!(s, r#"<clipPath id="c"><rect x="{ml}" y="{mt}" width="{pw}" height="{ph}"/></clipPath><g clip-path="url(#c)">"#);
        for (i, ser) in self.series.iter().enumerate() {
            let col = PALETTE[i % PALETTE.len()];
            let pts: Vec<(f64, f64)> = ser.x.iter().zip(&ser.y).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(&a, &b)| (sx(a), sy(b))).collect();
            match ser.kind {
                PlotKind::Line | PlotKind::Stairs => {
                    let mut d = String::new();
                    for (k, (x, y)) in pts.iter().enumerate() {
                        if k == 0 {
                            let _ = write!(d, "M{x:.2},{y:.2}");
                        } else if ser.kind == PlotKind::Stairs {
                            let _ = write!(d, "H{x:.2}V{y:.2}");
                        } else {
                            let _ = write!(d, "L{x:.2},{y:.2}");
                        }
                    }
                    let _ = write!(s, r#"<path d="{d}" fill="none" stroke="{col}" stroke-width="1.8" stroke-linejoin="round"/>"#);
                }
                PlotKind::Scatter => {
                    for (x, y) in pts {
                        let _ = write!(s, r#"<circle cx="{x:.2}" cy="{y:.2}" r="3" fill="{col}" fill-opacity="0.75"/>"#);
                    }
                }
                PlotKind::Bar => {
                    let bw = (pw / (x1 - x0)) * 0.7;
                    let base = sy(0.0f64.max(y0));
                    for (x, y) in pts {
                        let (top, hgt) = if y < base { (y, base - y) } else { (base, y - base) };
                        let _ = write!(s, r#"<rect x="{:.2}" y="{top:.2}" width="{bw:.2}" height="{hgt:.2}" fill="{col}"/>"#, x - bw / 2.0);
                    }
                }
            }
        }
        s.push_str("</g>");
        // legend
        let labelled: Vec<(usize, &str)> = self.series.iter().enumerate().filter_map(|(i, s)| s.label.as_deref().map(|l| (i, l))).collect();
        for (k, (i, l)) in labelled.iter().enumerate() {
            let y = mt + 14.0 + k as f64 * 16.0;
            let x = ml + pw - 120.0;
            let _ = write!(s, r#"<line x1="{x}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="2.5"/>"#, y - 4.0, x + 16.0, y - 4.0, PALETTE[i % PALETTE.len()]);
            s.push_str(&svg_label(l, &format!("translate({:.1} {y:.1})", x + 22.0), 12.0, Anchor::Start, "#111827", ""));
        }
        if let Some(t) = &self.title {
            s.push_str(&svg_label(t, &format!("translate({:.1} 24)", ml + pw / 2.0), 15.0, Anchor::Middle, "#111827", r#" font-weight="600""#));
        }
        if let Some(t) = &self.xlabel {
            s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", ml + pw / 2.0, h - 12.0), 12.0, Anchor::Middle, "#111827", ""));
        }
        if let Some(t) = &self.ylabel {
            s.push_str(&svg_label(t, &format!("translate(16 {:.1}) rotate(-90)", mt + ph / 2.0), 12.0, Anchor::Middle, "#111827", ""));
        }
        s.push_str("</svg>\n");
        s
    }
}
