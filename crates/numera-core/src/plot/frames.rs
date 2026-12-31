//! Animations: a figure whose `frames` are drawn in turn. Each frame is drawn as a figure of its
//! own and nested in one SVG, shown by SMIL (`<animate attributeName="display" calcMode="discrete">`),
//! which plays inline in the app (WKWebView, Chromium) and in a browser, with no script. Without SMIL
//! (resvg for PNG and PDF, and the documents) the last frame shows, as a loop leaves it on screen.
//!
//! Frames carry no interaction marks (`rect.nm-axes`, `rect.nm-3d`): an animation is not zoomed or
//! read by hovering. Element ids are prefixed per frame, so that gradients and clip paths of
//! different frames cannot collide.

use super::Figure;
use std::fmt::Write;

/// The most frames an animation may have (each can be a few hundred KB of SVG).
pub const MAX_FRAMES: usize = 300;

/// The animated SVG of `fig` (before the theme is applied).
pub(super) fn render(fig: &Figure) -> String {
    let n = fig.frames.len();
    let fps = if fig.fps > 0.0 { fig.fps } else { 12.0 };
    let dur = n as f64 / fps;
    let repeat = if fig.repeat == 0 { "indefinite".to_string() } else { fig.repeat.to_string() };
    let svgs: Vec<String> = fig.frames.iter().enumerate().map(|(k, f)| prefix_ids(&strip_marks(&f.render_svg()), k)).collect();
    let (mut w, mut h) = (0.0f64, 0.0f64);
    for s in &svgs {
        let (fw, fh) = size_of(s);
        w = w.max(fw);
        h = h.max(fh);
    }
    let mut out = String::with_capacity(svgs.iter().map(String::len).sum::<usize>() + 200 * n);
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="system-ui, sans-serif" font-size="12" data-frames="{n}">"#
    );
    for (k, s) in svgs.iter().enumerate() {
        // shown from k/n to (k+1)/n of each cycle; the last frame stays after a finite run
        let (times, values) = if n == 1 {
            ("0".to_string(), "inline")
        } else if k == 0 {
            (format!("0;{}", 1.0 / n as f64), "inline;none")
        } else if k + 1 == n {
            (format!("0;{}", k as f64 / n as f64), "none;inline")
        } else {
            (format!("0;{};{}", k as f64 / n as f64, (k + 1) as f64 / n as f64), "none;inline;none")
        };
        let shown = if k + 1 == n { "inline" } else { "none" };
        let _ = write!(
            out,
            r#"<g display="{shown}"><animate attributeName="display" dur="{dur}s" repeatCount="{repeat}" calcMode="discrete" keyTimes="{times}" values="{values}" fill="freeze"/>{s}</g>"#
        );
    }
    out.push_str("</svg>");
    out
}

/// The width and height of an SVG's root element.
fn size_of(svg: &str) -> (f64, f64) {
    let head = &svg[..svg.find('>').unwrap_or(svg.len())];
    let attr = |name: &str| -> f64 {
        head.find(&format!(" {name}=\""))
            .and_then(|i| {
                let rest = &head[i + name.len() + 3..];
                rest[..rest.find('"')?].parse().ok()
            })
            .unwrap_or(0.0)
    };
    (attr("width"), attr("height"))
}

/// The SVG without the invisible interaction marks.
fn strip_marks(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find("<rect class=\"nm-") {
        out.push_str(&rest[..i]);
        match rest[i..].find("/>") {
            Some(j) => rest = &rest[i + j + 2..],
            None => {
                rest = &rest[i..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Every `id="x"` of frame k renamed `fk-x`, with its references `url(#x)` and `href="#x"`.
fn prefix_ids(svg: &str, k: usize) -> String {
    let mut ids: Vec<&str> = Vec::new();
    let mut rest = svg;
    while let Some(i) = rest.find(" id=\"") {
        let after = &rest[i + 5..];
        match after.find('"') {
            Some(j) => {
                ids.push(&after[..j]);
                rest = &after[j..];
            }
            None => break,
        }
    }
    if ids.is_empty() {
        return svg.to_string();
    }
    ids.sort_unstable();
    ids.dedup();
    let mut out = svg.to_string();
    for id in ids {
        let new = format!("f{k}-{id}");
        out = out.replace(&format!(" id=\"{id}\""), &format!(" id=\"{new}\"")).replace(&format!("url(#{id})"), &format!("url(#{new})")).replace(&format!("href=\"#{id}\""), &format!("href=\"#{new}\""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{PlotKind, Series};

    fn frame(k: usize) -> Figure {
        let x: Vec<f64> = (0..20).map(|i| i as f64 / 19.0).collect();
        let y: Vec<f64> = x.iter().map(|x| (x + k as f64 * 0.1).sin()).collect();
        Figure { series: vec![Series { x, y, label: None, kind: PlotKind::Line }], xlim: Some((0.0, 1.0)), ylim: Some((-1.0, 1.0)), title: Some(format!("frame {k}")), ..Default::default() }
    }

    #[test]
    fn frames_play_in_turn_and_the_last_one_shows_without_smil() {
        let fig = Figure { frames: (0..4).map(frame).collect(), fps: 2.0, ..Default::default() };
        let svg = fig.to_svg_export();
        assert!(svg.contains(r#"data-frames="4""#));
        assert_eq!(svg.matches("<animate attributeName=\"display\" dur=\"2s\" repeatCount=\"indefinite\"").count(), 4);
        // the static display: only the last frame
        assert_eq!(svg.matches(r#"<g display="inline">"#).count(), 1);
        let last = svg.rfind(r#"<g display="inline">"#).unwrap();
        assert!(svg[last..].contains("frame 3") && !svg[last..].contains("frame 2"));
        assert!(svg.contains(r#"keyTimes="0;0.25;0.5" values="none;inline;none""#));
        // no interaction marks, and no id appears twice
        assert!(!svg.contains("nm-axes") && !svg.contains("nm-3d"));
        let mut ids: Vec<&str> = svg.match_indices(" id=\"").map(|(i, _)| &svg[i + 5..i + 5 + svg[i + 5..].find('"').unwrap()]).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn ids_and_their_references_are_renamed_per_frame() {
        let s = r##"<svg width="10" height="5"><defs><clipPath id="c1"><rect/></clipPath></defs><g clip-path="url(#c1)"><use href="#c1"/></g></svg>"##;
        let p = prefix_ids(s, 3);
        assert_eq!(p, r##"<svg width="10" height="5"><defs><clipPath id="f3-c1"><rect/></clipPath></defs><g clip-path="url(#f3-c1)"><use href="#f3-c1"/></g></svg>"##);
        assert_eq!(size_of(s), (10.0, 5.0));
        assert_eq!(strip_marks(r#"<g><rect class="nm-axes" data-path="" x="1"/><path/></g>"#), "<g><path/></g>");
    }
}
