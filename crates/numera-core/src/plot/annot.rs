//! Annotations on 2-D axes: reference lines (`xline`, `yline`), shaded bands (`xregion`,
//! `yregion`) and text at data points (`text`).

use super::style::{dash_attr, Dash};
use super::{Axes, Figure};
use crate::tex::{svg_label, Anchor};
use std::fmt::Write;

/// Where along a line, or beside a point, a label sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Left of a point; the bottom of a vertical line.
    Start,
    Middle,
    /// Right of a point; the top of a vertical line.
    #[default]
    End,
}

impl Align {
    /// MATLAB's names: left/center/right, bottom/middle/top.
    pub fn parse(s: &str) -> Option<Align> {
        Some(match s.to_lowercase().as_str() {
            "left" | "bottom" | "baseline" => Align::Start,
            "center" | "middle" => Align::Middle,
            "right" | "top" | "cap" => Align::End,
            _ => return None,
        })
    }
}

/// A line across the axes at one x (`vertical`) or one y.
#[derive(Clone, Debug, PartialEq)]
pub struct RefLine {
    pub vertical: bool,
    pub at: f64,
    /// `#rrggbb`; None is the text colour.
    pub color: Option<String>,
    pub dash: Dash,
    pub width: f64,
    pub alpha: f64,
    pub label: Option<String>,
    /// Along the line: bottom, middle or top of an `xline`; left, middle or right of a `yline`.
    pub along: Align,
    /// Across the line: which side the label is on (left/right of an `xline`, below/above a `yline`).
    pub side: Align,
    /// The label runs along the line (an `xline`'s label is turned upright).
    pub aligned: bool,
}

/// A band across the axes from `lo` to `hi` in x (`vertical`) or y.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub vertical: bool,
    pub lo: f64,
    pub hi: f64,
    pub color: Option<String>,
    pub alpha: f64,
    pub edge: Option<String>,
}

/// Text at a point in data units (`text(x, y, "…")`); `z` places it in a 3-D plot.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub x: f64,
    pub y: f64,
    pub z: Option<f64>,
    pub text: String,
    pub color: Option<String>,
    pub size: f64,
    pub halign: Align,
    pub valign: Align,
    /// Degrees, counter-clockwise.
    pub rotation: f64,
    pub bold: bool,
}

impl Default for Note {
    fn default() -> Note {
        Note { x: 0.0, y: 0.0, z: None, text: String::new(), color: None, size: 11.0, halign: Align::Start, valign: Align::Middle, rotation: 0.0, bold: false }
    }
}

/// The x and y spans that the lines and bands need to be seen: (xs, ys).
pub(crate) fn extents(fig: &Figure) -> (Vec<f64>, Vec<f64>) {
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for r in &fig.refs {
        if r.vertical { xs.push(r.at) } else { ys.push(r.at) }
    }
    for g in &fig.regions {
        let v = if g.vertical { &mut xs } else { &mut ys };
        v.extend([g.lo, g.hi]);
    }
    (xs, ys)
}

/// Bands, under the data.
pub(crate) fn draw_regions(fig: &Figure, ax: &Axes, s: &mut String) {
    for g in &fig.regions {
        let (a, b) = if g.vertical { (ax.sx(g.lo), ax.sx(g.hi)) } else { (ax.sy(g.lo), ax.sy(g.hi)) };
        if !a.is_finite() || !b.is_finite() {
            continue;
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let (x, y, w, h) = if g.vertical { (lo, ax.top, hi - lo, ax.ph) } else { (ax.left, lo, ax.pw, hi - lo) };
        let fill = g.color.as_deref().unwrap_or("#6b7280");
        let edge = match g.edge.as_deref() {
            Some(e) if e != "none" => format!(r#" stroke="{e}""#),
            _ => String::new(),
        };
        let _ = write!(s, r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" fill="{fill}" fill-opacity="{:.3}"{edge}/>"#, g.alpha.clamp(0.0, 1.0));
    }
}

/// Reference lines and their labels, over the data.
pub(crate) fn draw_lines(fig: &Figure, ax: &Axes, s: &mut String) {
    for r in &fig.refs {
        let p = if r.vertical { ax.sx(r.at) } else { ax.sy(r.at) };
        if !p.is_finite() || r.dash == Dash::None && r.label.is_none() {
            continue;
        }
        let col = r.color.as_deref().unwrap_or("nm:ink");
        let (x1, y1, x2, y2) = if r.vertical { (p, ax.top, p, ax.top + ax.ph) } else { (ax.left, p, ax.left + ax.pw, p) };
        if r.dash != Dash::None {
            let op = if r.alpha < 1.0 { format!(r#" stroke-opacity="{:.3}""#, r.alpha.max(0.0)) } else { String::new() };
            let _ = write!(s, r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{col}" stroke-width="{:.2}"{}{op}/>"#, r.width, dash_attr(r.dash));
        }
        let Some(l) = r.label.as_deref().filter(|l| !l.is_empty()) else { continue };
        let pad = 4.0;
        // a position along the line, from its start (bottom or left) to its end
        let along = |lo: f64, hi: f64| match r.along {
            Align::Start => lo,
            Align::Middle => (lo + hi) / 2.0,
            Align::End => hi,
        };
        let label = if r.vertical {
            let y = along(ax.top + ax.ph - pad, ax.top + pad);
            if r.aligned {
                // turned upright: reads bottom to top, beside the line
                let anchor = match r.along {
                    Align::Start => Anchor::Start,
                    Align::Middle => Anchor::Middle,
                    Align::End => Anchor::End,
                };
                let dx = if r.side == Align::Start { -pad } else { pad + 9.0 };
                svg_label(l, &format!("translate({:.1} {y:.1}) rotate(-90)", p + dx), 11.0, anchor, col, "")
            } else {
                let (anchor, dx) = if r.side == Align::Start { (Anchor::End, -pad) } else { (Anchor::Start, pad) };
                let dy = match r.along {
                    Align::Start => -2.0,
                    Align::Middle => 4.0,
                    Align::End => 10.0,
                };
                svg_label(l, &format!("translate({:.1} {:.1})", p + dx, y + dy), 11.0, anchor, col, "")
            }
        } else {
            let x = along(ax.left + pad, ax.left + ax.pw - pad);
            let anchor = match r.along {
                Align::Start => Anchor::Start,
                Align::Middle => Anchor::Middle,
                Align::End => Anchor::End,
            };
            let dy = if r.side == Align::Start { pad + 9.0 } else { -pad };
            svg_label(l, &format!("translate({x:.1} {:.1})", p + dy), 11.0, anchor, col, "")
        };
        s.push_str(&label);
    }
}

/// One note at screen point (px, py); `halo` outlines it in the background colour (over a surface).
pub(crate) fn draw_note(n: &Note, px: f64, py: f64, halo: bool, s: &mut String) {
    let anchor = match n.halign {
        Align::Start => Anchor::Start,
        Align::Middle => Anchor::Middle,
        Align::End => Anchor::End,
    };
    // svg_label puts the baseline at the point; move it so the point is at the text's middle, top or bottom
    let dy = match n.valign {
        Align::Start => -2.0,
        Align::Middle => n.size * 0.35,
        Align::End => n.size * 0.8,
    };
    let col = n.color.as_deref().unwrap_or("nm:ink");
    let extra = format!("{}{}", if n.bold { r#" font-weight="600""# } else { "" }, if halo { r#" stroke="nm:bg" stroke-width="3" paint-order="stroke""# } else { "" });
    let rot = if n.rotation != 0.0 { format!(" rotate({:.1})", -n.rotation) } else { String::new() };
    let lines: Vec<&str> = n.text.split('\n').collect();
    for (k, line) in lines.iter().enumerate() {
        let shift = dy + (k as f64 - (lines.len() - 1) as f64 * if n.valign == Align::Middle { 0.5 } else if n.valign == Align::Start { 1.0 } else { 0.0 }) * n.size * 1.25;
        s.push_str(&svg_label(line, &format!("translate({px:.1} {py:.1}){rot} translate(0 {shift:.1})"), n.size, anchor, col, &extra));
    }
}

/// The notes of a 2-D plot (not clipped to the axes, as in MATLAB).
pub(crate) fn draw_notes(fig: &Figure, ax: &Axes, s: &mut String) {
    for n in fig.notes.iter().filter(|n| n.z.is_none()) {
        let (px, py) = (ax.sx(n.x), ax.sy(n.y));
        if px.is_finite() && py.is_finite() {
            draw_note(n, px, py, false, s);
        }
    }
}
