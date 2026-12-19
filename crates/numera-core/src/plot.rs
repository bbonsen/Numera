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
    /// `×` markers (e.g. poles in a root-locus plot).
    Cross,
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
    /// Base-10 logarithmic x axis; points with x <= 0 are skipped.
    pub xlog: bool,
    /// Base-10 logarithmic y axis; points with y <= 0 are skipped.
    pub ylog: bool,
    /// Stacked sub-plots, drawn top to bottom. When non-empty they replace
    /// `series`, and `title` heads the whole figure.
    pub panels: Vec<Figure>,
}

/// Major ticks, minor ticks and the label formatter of one axis.
type Ticks = (Vec<f64>, Vec<f64>, fn(f64) -> String);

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

/// Ticks for a log axis whose range [lo, hi] is in log10 units.
/// Returns (major positions in log units, minor positions in log units).
fn log_ticks(lo: f64, hi: f64) -> (Vec<f64>, Vec<f64>) {
    if hi - lo < 1.0 {
        // less than a decade: nice linear ticks of the real values
        let major = ticks(10f64.powf(lo), 10f64.powf(hi), 5).into_iter().filter(|v| *v > 0.0).map(f64::log10).collect();
        return (major, Vec::new());
    }
    let (e0, e1) = (lo.ceil() as i32, hi.floor() as i32);
    let every = ((e1 - e0) / 8 + 1).max(1);
    let major: Vec<f64> = (e0..=e1).filter(|e| (e - e0) % every == 0).map(|e| e as f64).collect();
    let mut minor = Vec::new();
    if hi - lo <= 7.0 {
        for e in (lo.floor() as i32)..=(hi.ceil() as i32) {
            for k in 2..10 {
                let v = e as f64 + (k as f64).log10();
                if v > lo && v < hi {
                    minor.push(v);
                }
            }
        }
    }
    (major, minor)
}

fn fmt_tick(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn fmt_log_tick(lv: f64) -> String {
    let v = 10f64.powf(lv);
    let e = lv.round();
    if (lv - e).abs() < 1e-9 && !(-3.0..=4.0).contains(&e) {
        format!("1e{}", e as i32)
    } else {
        let digits = (-(lv.floor()) as i32).clamp(0, 6) as usize + 1;
        let s = format!("{v:.digits$}");
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
        if s.is_empty() { "0".into() } else { s }
    }
}

/// FNV-1a hash, used to give each plot area a deterministic, unique clip-path id
/// (several SVGs can sit in one HTML page).
fn fnv(data: impl Iterator<Item = u64>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in data {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl Figure {
    pub fn to_svg(&self) -> String {
        if let Some(m) = &self.math {
            return crate::tex::display_svg(m);
        }
        let w = 640.0;
        let mut s = String::new();
        if self.panels.is_empty() {
            let h = 400.0;
            header(&mut s, w, h);
            self.draw_axes(&mut s, 0.0, w, h, 0);
        } else {
            let head = if self.title.is_some() { 30.0 } else { 0.0 };
            let ph = 280.0;
            let h = head + ph * self.panels.len() as f64;
            header(&mut s, w, h);
            for (i, p) in self.panels.iter().enumerate() {
                p.draw_axes(&mut s, head + ph * i as f64, w, ph, i);
            }
            if let Some(t) = &self.title {
                s.push_str(&svg_label(t, &format!("translate({:.1} 22)", w / 2.0), 15.0, Anchor::Middle, "#111827", r#" font-weight="600""#));
            }
        }
        s.push_str("</svg>\n");
        s
    }

    /// Draw this figure's axes, series and labels into the box [0, w] × [top, top + h].
    fn draw_axes(&self, s: &mut String, top: f64, w: f64, h: f64, index: usize) {
        let (ml, mr, mt, mb) = (64.0, 20.0, if self.title.is_some() { 40.0 } else { 20.0 }, 52.0);
        let mt = top + mt;
        let pw = w - ml - mr;
        let ph = h - (mt - top) - mb;
        let tx = |v: f64| if self.xlog { v.log10() } else { v };
        let ty = |v: f64| if self.ylog { v.log10() } else { v };

        let xs = self.series.iter().flat_map(|s| s.x.iter()).map(|&v| tx(v)).filter(|v| v.is_finite());
        let ys = self.series.iter().flat_map(|s| s.y.iter()).map(|&v| ty(v)).filter(|v| v.is_finite());
        let (mut x0, mut x1) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        let (mut y0, mut y1) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        if !x0.is_finite() {
            (x0, x1) = (0.0, 1.0);
        }
        if !y0.is_finite() {
            (y0, y1) = (0.0, 1.0);
        }
        if self.series.iter().any(|s| s.kind == PlotKind::Bar) {
            y0 = y0.min(0.0);
            x0 -= 0.5;
            x1 += 0.5;
        }
        if x1 - x0 < 1e-12 {
            x0 -= 1.0;
            x1 += 1.0;
        } else if !self.xlog && self.series.iter().any(|s| matches!(s.kind, PlotKind::Scatter | PlotKind::Cross)) {
            // keep point markers off the frame
            let pad = (x1 - x0) * 0.05;
            x0 -= pad;
            x1 += pad;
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

        // grid & ticks
        let (xt, xminor, xfmt): Ticks =
            if self.xlog { let (a, b) = log_ticks(x0, x1); (a, b, fmt_log_tick) } else { (ticks(x0, x1, 8), Vec::new(), fmt_tick) };
        let (yt, yminor, yfmt): Ticks =
            if self.ylog { let (a, b) = log_ticks(y0, y1); (a, b, fmt_log_tick) } else { (ticks(y0, y1, 6), Vec::new(), fmt_tick) };
        if self.grid {
            for t in xminor {
                let x = sx(t);
                let _ = write!(s, r##"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="#f3f4f6"/>"##, mt + ph);
            }
            for t in yminor {
                let y = sy(t);
                let _ = write!(s, r##"<line x1="{ml}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#f3f4f6"/>"##, ml + pw);
            }
        }
        for t in xt {
            let x = sx(t);
            if self.grid {
                let _ = write!(s, r##"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="#e5e7eb"/>"##, mt + ph);
            }
            let _ = write!(s, r##"<text x="{x:.1}" y="{:.1}" text-anchor="middle" fill="#374151">{}</text>"##, mt + ph + 16.0, xfmt(t));
        }
        for t in yt {
            let y = sy(t);
            if self.grid {
                let _ = write!(s, r##"<line x1="{ml}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#e5e7eb"/>"##, ml + pw);
            }
            let _ = write!(s, r##"<text x="{:.1}" y="{:.1}" text-anchor="end" fill="#374151">{}</text>"##, ml - 6.0, y + 4.0, yfmt(t));
        }
        let _ = write!(s, r##"<rect x="{ml}" y="{mt}" width="{pw}" height="{ph}" fill="none" stroke="#9ca3af"/>"##);
        let id = fnv(
            self.series.iter().flat_map(|s| s.x.iter().chain(&s.y)).map(|v| v.to_bits()).chain([index as u64, top.to_bits()]),
        );
        let _ = write!(s, r#"<clipPath id="c{id:x}"><rect x="{ml}" y="{mt}" width="{pw}" height="{ph}"/></clipPath><g clip-path="url(#c{id:x})">"#);
        for (i, ser) in self.series.iter().enumerate() {
            let col = PALETTE[i % PALETTE.len()];
            let pts: Vec<(f64, f64)> = ser
                .x
                .iter()
                .zip(&ser.y)
                .map(|(&a, &b)| (tx(a), ty(b)))
                .filter(|(a, b)| a.is_finite() && b.is_finite())
                .map(|(a, b)| (sx(a), sy(b)))
                .collect();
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
                PlotKind::Cross => {
                    for (x, y) in pts {
                        let _ = write!(
                            s,
                            r#"<path d="M{:.2},{:.2}L{:.2},{:.2}M{:.2},{:.2}L{:.2},{:.2}" stroke="{col}" stroke-width="2"/>"#,
                            x - 4.5, y - 4.5, x + 4.5, y + 4.5, x - 4.5, y + 4.5, x + 4.5, y - 4.5
                        );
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
            let col = PALETTE[i % PALETTE.len()];
            let (cx, cy) = (x + 8.0, y - 4.0);
            let _ = match self.series[*i].kind {
                PlotKind::Cross => write!(
                    s,
                    r#"<path d="M{:.1},{:.1}L{:.1},{:.1}M{:.1},{:.1}L{:.1},{:.1}" stroke="{col}" stroke-width="2"/>"#,
                    cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, cx - 4.5, cy + 4.5, cx + 4.5, cy - 4.5
                ),
                PlotKind::Scatter => write!(s, r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="3.5" fill="{col}"/>"#),
                _ => write!(s, r#"<line x1="{x}" y1="{cy:.1}" x2="{:.1}" y2="{cy:.1}" stroke="{col}" stroke-width="2.5"/>"#, x + 16.0),
            };
            s.push_str(&svg_label(l, &format!("translate({:.1} {y:.1})", x + 22.0), 12.0, Anchor::Start, "#111827", ""));
        }
        if let Some(t) = &self.title {
            s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", ml + pw / 2.0, top + 24.0), 15.0, Anchor::Middle, "#111827", r#" font-weight="600""#));
        }
        if let Some(t) = &self.xlabel {
            s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", ml + pw / 2.0, top + h - 12.0), 12.0, Anchor::Middle, "#111827", ""));
        }
        if let Some(t) = &self.ylabel {
            s.push_str(&svg_label(t, &format!("translate(16 {:.1}) rotate(-90)", mt + ph / 2.0), 12.0, Anchor::Middle, "#111827", ""));
        }
    }
}

fn header(s: &mut String, w: f64, h: f64) {
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="system-ui, sans-serif" font-size="12">"#
    );
    let _ = write!(s, r##"<rect width="100%" height="100%" fill="#ffffff"/>"##);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_axis_and_panels_render() {
        let x: Vec<f64> = (0..50).map(|i| 10f64.powf(-1.0 + i as f64 * 0.06)).collect();
        let y: Vec<f64> = x.iter().map(|w| -20.0 * w.log10()).collect();
        let panel = |title: &str| Figure {
            title: Some(title.into()),
            grid: true,
            xlog: true,
            series: vec![Series { x: x.clone(), y: y.clone(), label: None, kind: PlotKind::Line }],
            ..Default::default()
        };
        let fig = Figure { title: Some("Bode".into()), panels: vec![panel("a"), panel("b")], ..Default::default() };
        let svg = fig.to_svg();
        assert!(svg.contains(r#"height="590""#));
        assert!(svg.contains(">0.1<") && svg.contains(">10<"), "decade labels");
        assert_eq!(svg.matches("<clipPath").count(), 2);
        let ids: Vec<&str> = svg.match_indices("clipPath id=\"").map(|(i, _)| &svg[i + 14..i + 24]).collect();
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn log_tick_labels() {
        assert_eq!(fmt_log_tick(-2.0), "0.01");
        assert_eq!(fmt_log_tick(3.0), "1000");
        assert_eq!(fmt_log_tick(6.0), "1e6");
        assert_eq!(fmt_log_tick(2f64.log10()), "2");
    }
}
