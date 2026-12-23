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
    let (mode, text) = crate::tex::interpreter_of(&n.text);
    let lines: Vec<String> = text.split('\n').map(|l| crate::tex::with_interpreter(l, mode)).collect();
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

/// What an `annotation` draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotKind {
    Line,
    Arrow,
    DoubleArrow,
    /// An arrow with text at its tail.
    TextArrow,
    TextBox,
    Rectangle,
    Ellipse,
}

impl AnnotKind {
    pub fn parse(s: &str) -> Option<AnnotKind> {
        Some(match s.to_lowercase().as_str() {
            "line" => AnnotKind::Line,
            "arrow" => AnnotKind::Arrow,
            "doublearrow" => AnnotKind::DoubleArrow,
            "textarrow" => AnnotKind::TextArrow,
            "textbox" => AnnotKind::TextBox,
            "rectangle" => AnnotKind::Rectangle,
            "ellipse" => AnnotKind::Ellipse,
            _ => return None,
        })
    }

    /// Placed by two end points (else by a box [x y w h]).
    pub fn is_line(self) -> bool {
        matches!(self, AnnotKind::Line | AnnotKind::Arrow | AnnotKind::DoubleArrow | AnnotKind::TextArrow)
    }
}

/// An annotation in figure units: 0–1 across the whole figure, from its bottom left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub kind: AnnotKind,
    /// Lines: [x1, y1, x2, y2] (the head of an arrow at the second point); shapes and text
    /// boxes: [x, y, w, h], the lower left corner and the size.
    pub at: [f64; 4],
    /// Line (and edge) colour; None is the text colour.
    pub color: Option<String>,
    pub width: f64,
    pub dash: Dash,
    pub text: Vec<String>,
    pub font_size: f64,
    pub bold: bool,
    pub text_color: Option<String>,
    /// The inside of a rectangle, ellipse or text box ("none" or None: empty).
    pub face: Option<String>,
    pub face_alpha: f64,
    /// A text box's frame ("none": no frame).
    pub edge: Option<String>,
    pub halign: Align,
    pub valign: Align,
    /// Arrow heads: length and width in pixels.
    pub head: (f64, f64),
}

impl Annotation {
    pub fn new(kind: AnnotKind, at: [f64; 4]) -> Annotation {
        Annotation {
            kind,
            at,
            color: None,
            width: 1.0,
            dash: Dash::Solid,
            text: vec![],
            font_size: 11.0,
            bold: false,
            text_color: None,
            face: None,
            face_alpha: 1.0,
            edge: None,
            halign: Align::Start,
            valign: Align::End,
            head: (10.0, 10.0),
        }
    }
}

/// An arrow head with its point at `tip`, coming from `from`.
fn head(s: &mut String, from: (f64, f64), tip: (f64, f64), (len, wide): (f64, f64), col: &str) {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let d = (dx * dx + dy * dy).sqrt();
    if d < 1e-9 {
        return;
    }
    let (ux, uy) = (dx / d, dy / d);
    let (bx, by) = (tip.0 - ux * len, tip.1 - uy * len);
    let (px, py) = (-uy * wide / 2.0, ux * wide / 2.0);
    let _ = write!(s, r#"<path d="M{:.1},{:.1}L{:.1},{:.1}L{:.1},{:.1}Z" fill="{col}"/>"#, tip.0, tip.1, bx + px, by + py, bx - px, by - py);
}

/// The annotations of a figure of `w` × `h` pixels.
pub(crate) fn draw_annotations(fig: &Figure, s: &mut String, w: f64, h: f64) {
    for a in &fig.annotations {
        let pt = |x: f64, y: f64| (x * w, (1.0 - y) * h);
        let col = a.color.as_deref().unwrap_or("nm:ink");
        let tcol = a.text_color.as_deref().or(a.color.as_deref()).unwrap_or("nm:ink");
        let stroke = format!(r#"stroke="{col}" stroke-width="{:.2}"{}"#, a.width, dash_attr(a.dash));
        let fill = match a.face.as_deref() {
            None | Some("none") => r#"fill="none""#.to_string(),
            Some(f) => format!(r#"fill="{f}" fill-opacity="{:.3}""#, a.face_alpha.clamp(0.0, 1.0)),
        };
        let extra = if a.bold { r#" font-weight="600""# } else { "" };
        let lines = |s: &mut String, x: f64, y: f64, anchor: Anchor, first_dy: f64| {
            for (k, l) in a.text.iter().enumerate() {
                s.push_str(&svg_label(l, &format!("translate({x:.1} {:.1})", y + first_dy + k as f64 * a.font_size * 1.25), a.font_size, anchor, tcol, extra));
            }
        };
        let anchor = |al: Align| match al {
            Align::Start => Anchor::Start,
            Align::Middle => Anchor::Middle,
            Align::End => Anchor::End,
        };
        if a.kind.is_line() {
            let (p, q) = (pt(a.at[0], a.at[1]), pt(a.at[2], a.at[3]));
            if a.dash != Dash::None {
                // stop the line at the base of a head, so a wide line does not poke through its point
                let shorten = |from: (f64, f64), to: (f64, f64)| {
                    let d = ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt().max(1e-9);
                    let k = (a.head.0 * 0.8 / d).min(1.0);
                    (to.0 - (to.0 - from.0) * k, to.1 - (to.1 - from.1) * k)
                };
                let end = if a.kind == AnnotKind::Line { q } else { shorten(p, q) };
                let start = if a.kind == AnnotKind::DoubleArrow { shorten(q, p) } else { p };
                let _ = write!(s, r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" {stroke} stroke-linecap="round"/>"#, start.0, start.1, end.0, end.1);
            }
            if a.kind != AnnotKind::Line {
                head(s, p, q, a.head, col);
            }
            if a.kind == AnnotKind::DoubleArrow {
                head(s, q, p, a.head, col);
            }
            if a.kind == AnnotKind::TextArrow && !a.text.is_empty() {
                // the text at the tail, on the side away from the head
                let n = a.text.len() as f64;
                let anchor = if q.0 >= p.0 { Anchor::End } else { Anchor::Start };
                let dx = if q.0 >= p.0 { -3.0 } else { 3.0 };
                let top = if q.1 >= p.1 { -(n - 1.0) * a.font_size * 1.25 - 3.0 } else { a.font_size + 3.0 };
                let top = if (q.1 - p.1).abs() < 1.0 { a.font_size * 0.35 - (n - 1.0) * a.font_size * 0.6 } else { top };
                lines(s, p.0 + dx, p.1, anchor, top);
            }
            continue;
        }
        let (x0, y1) = pt(a.at[0], a.at[1]);
        let (x1, y0) = pt(a.at[0] + a.at[2], a.at[1] + a.at[3]);
        let (bw, bh) = ((x1 - x0).abs(), (y1 - y0).abs());
        let (left, top) = (x0.min(x1), y0.min(y1));
        match a.kind {
            AnnotKind::Rectangle => {
                let _ = write!(s, r#"<rect x="{left:.1}" y="{top:.1}" width="{bw:.1}" height="{bh:.1}" {fill} {stroke}/>"#);
            }
            AnnotKind::Ellipse => {
                let _ = write!(s, r#"<ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" {fill} {stroke}/>"#, left + bw / 2.0, top + bh / 2.0, bw / 2.0, bh / 2.0);
            }
            _ => {
                // a text box: its frame (EdgeColor, "none" for none) and the text inside it
                let edge = a.edge.as_deref().unwrap_or(col);
                if edge != "none" || !fill.contains("none") {
                    let st = if edge == "none" { r#"stroke="none""#.to_string() } else { format!(r#"stroke="{edge}" stroke-width="{:.2}"{}"#, a.width, dash_attr(a.dash)) };
                    let _ = write!(s, r#"<rect x="{left:.1}" y="{top:.1}" width="{bw:.1}" height="{bh:.1}" {fill} {st}/>"#);
                }
                let pad = 4.0;
                let n = a.text.len() as f64;
                let block = (n - 1.0) * a.font_size * 1.25;
                let x = match a.halign {
                    Align::Start => left + pad,
                    Align::Middle => left + bw / 2.0,
                    Align::End => left + bw - pad,
                };
                let y = match a.valign {
                    Align::End => top + pad + a.font_size * 0.8,
                    Align::Middle => top + bh / 2.0 - block / 2.0 + a.font_size * 0.35,
                    Align::Start => top + bh - pad - block - 2.0,
                };
                lines(s, x, y, anchor(a.halign), 0.0);
            }
        }
    }
}
