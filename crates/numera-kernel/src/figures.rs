//! The plot tools of the app: read and change a figure's title, labels, grid and line
//! styles, save it as a file, give it as image bytes (for the clipboard) or its data as CSV.

use numera_core::plot::export::{export, ImageFormat};
use numera_core::plot::{display_theme, parse_color, Dash, Figure, Layer, Marker, Style, Theme, MARKER_SIZE};
use numera_core::tex;
use serde_json::{json, Value as Json};

/// The panel a path names ("" is the figure itself, "1.0" the first panel of the second).
fn panel_mut<'a>(f: &'a mut Figure, path: &str) -> Option<&'a mut Figure> {
    let mut f = f;
    if path.is_empty() {
        return Some(f);
    }
    for k in path.split('.') {
        f = f.panels.get_mut(k.parse::<usize>().ok()?)?;
    }
    Some(f)
}

/// The panels with axes of their own, depth first, with their paths.
fn leaves<'a>(f: &'a Figure, path: String, out: &mut Vec<(String, &'a Figure)>) {
    if f.panels.is_empty() {
        if f.math.is_none() && !f.is_blank() {
            out.push((path, f));
        }
        return;
    }
    for (i, p) in f.panels.iter().enumerate() {
        leaves(p, if path.is_empty() { i.to_string() } else { format!("{path}.{i}") }, out);
    }
}

fn dash_name(d: Dash) -> &'static str {
    match d {
        Dash::Solid => "solid",
        Dash::Dashed => "dashed",
        Dash::Dotted => "dotted",
        Dash::DashDot => "dashdot",
        Dash::None => "none",
    }
}

fn parse_dash(s: &str) -> Option<Dash> {
    Some(match s {
        "solid" | "-" => Dash::Solid,
        "dashed" | "--" => Dash::Dashed,
        "dotted" | ":" => Dash::Dotted,
        "dashdot" | "-." => Dash::DashDot,
        "none" => Dash::None,
        _ => return None,
    })
}

fn marker_name(m: Marker) -> &'static str {
    match m {
        Marker::Circle => "o",
        Marker::Square => "s",
        Marker::Diamond => "d",
        Marker::Plus => "+",
        Marker::Cross => "x",
        Marker::Star => "*",
        Marker::TriUp => "^",
        Marker::TriDown => "v",
        Marker::Point => ".",
    }
}

/// Plot text as the user typed it.
fn shown(t: &str) -> String {
    tex::typed(t).to_string()
}

/// New text from the dialog; it keeps the interpreter (TeX, LaTeX or none) of the text before.
fn retype(slot: &mut Option<String>, new: Option<String>) {
    let mode = slot.as_deref().map(|old| tex::interpreter_of(old).0);
    *slot = match (new, mode) {
        (Some(n), Some(m)) => Some(tex::with_interpreter(&n, m)),
        (n, _) => n,
    };
}

/// What the edit dialog shows: the figure title, and per panel its labels, grid and series.
pub fn props(f: &Figure) -> Json {
    let mut list = Vec::new();
    leaves(f, String::new(), &mut list);
    let panels: Vec<Json> = list
        .iter()
        .map(|(path, p)| {
            let series: Vec<Json> = p
                .series
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let st = p.style(i);
                    json!({
                        "label": s.label.as_deref().map(shown).unwrap_or_else(|| format!("Line {}", i + 1)),
                        "color": p.series_color(i),
                        "dash": st.dash.map(dash_name).unwrap_or("solid"),
                        "marker": st.marker.map(marker_name).unwrap_or(""),
                        "width": st.width.unwrap_or(1.8),
                        "msize": st.marker_size.unwrap_or(MARKER_SIZE),
                    })
                })
                .collect();
            // then the lines and points of a 3-D plot
            let series: Vec<Json> = series
                .into_iter()
                .chain(p.curves().iter().enumerate().map(|(k, c)| {
                    let st = &c.style;
                    json!({
                        "label": c.label.as_deref().map(shown).unwrap_or_else(|| format!("{} {}", if c.line { "Line" } else { "Points" }, p.series.len() + k + 1)),
                        "color": p.curve_color(k),
                        "dash": st.dash.map(dash_name).unwrap_or(if c.line { "solid" } else { "none" }),
                        "marker": st.marker.map(marker_name).unwrap_or(if c.line { "" } else { "o" }),
                        "width": st.width.unwrap_or(1.8),
                        "msize": st.marker_size.unwrap_or(MARKER_SIZE),
                    })
                }))
                .collect();
            json!({
                "path": path,
                "title": p.title.as_deref().map(shown).unwrap_or_default(),
                "xlabel": p.xlabel.as_deref().map(shown).unwrap_or_default(),
                "ylabel": p.ylabel.as_deref().map(shown).unwrap_or_default(),
                "grid": p.grid,
                "series": series,
                // fixed limits (null: automatic); z only on 3-D plots
                "xlim": lim_json(p.xlim),
                "ylim": lim_json(p.ylim),
                "zlim": lim_json(p.zlim),
                // colour limits, for a plot with a colour scale
                "clim": lim_json(p.clim),
                "colour": p.has_colour_scale(),
                "is3d": p.layers.iter().any(|l| matches!(l, Layer::Surface(_))),
                "limits": !p.polar && p.geo.is_none(),
            })
        })
        .collect();
    json!({ "title": f.title.as_deref().map(shown).unwrap_or_default(), "stacked": !f.panels.is_empty(), "panels": panels })
}

fn lim_json(l: Option<(f64, f64)>) -> Json {
    l.map_or(Json::Null, |(a, b)| json!([a, b]))
}

/// A limit from the dialog: `null` is automatic, `[lo, hi]` fixed; None when not given.
fn lim_arg(pa: &Json, key: &str) -> Result<Option<Option<(f64, f64)>>, String> {
    match pa.get(key) {
        None => Ok(None),
        Some(Json::Null) => Ok(Some(None)),
        Some(v) => {
            let ab = v.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)));
            match ab {
                Some((a, b)) if a.is_finite() && b.is_finite() && a < b => Ok(Some(Some((a, b)))),
                _ => Err(format!("the {} limits need a minimum below the maximum", if key == "clim" { "colour" } else { &key[..1] })),
            }
        }
    }
}

fn text(v: &Json) -> Option<Option<String>> {
    v.as_str().map(|s| if s.trim().is_empty() { None } else { Some(s.to_string()) })
}

/// Apply the edit dialog: `{ title?, panels: [{ path, title?, xlabel?, ylabel?, grid?,
/// xlim?, ylim?, zlim? (null for automatic), series: [{ color?, dash?, marker?, width?, msize? }] }] }`.
/// Returns true when limits were given.
pub fn edit(f: &mut Figure, args: &Json) -> Result<bool, String> {
    let mut limits = false;
    if let Some(t) = args.get("title").and_then(text) {
        retype(&mut f.title, t);
    }
    for pa in args.get("panels").and_then(Json::as_array).into_iter().flatten() {
        let path = pa.get("path").and_then(Json::as_str).unwrap_or("");
        let p = panel_mut(f, path).ok_or_else(|| format!("the figure has no panel \"{path}\""))?;
        if let Some(t) = pa.get("title").and_then(text) {
            retype(&mut p.title, t);
        }
        if let Some(t) = pa.get("xlabel").and_then(text) {
            retype(&mut p.xlabel, t);
        }
        if let Some(t) = pa.get("ylabel").and_then(text) {
            retype(&mut p.ylabel, t);
        }
        if let Some(g) = pa.get("grid").and_then(Json::as_bool) {
            p.grid = g;
        }
        if let Some(l) = lim_arg(pa, "clim")? {
            p.clim = l;
        }
        for (key, slot) in [("xlim", &mut p.xlim), ("ylim", &mut p.ylim), ("zlim", &mut p.zlim)] {
            if let Some(l) = lim_arg(pa, key)? {
                *slot = l;
                limits = true;
            }
        }
        let n = p.series.len();
        // the colours the dialog showed: one left as it was keeps following the palette,
        // the colormap or the values
        let shown: Vec<String> = (0..n).map(|i| p.series_color(i)).chain((0..p.curves().len()).map(|k| p.curve_color(k))).collect();
        p.styles.resize(p.styles.len().max(n), Style::default());
        let mut styles: Vec<&mut Style> = p.styles.iter_mut().take(n).chain(p.layers.iter_mut().flat_map(|l| match l {
            Layer::Surface(sf) => sf.curves.iter_mut().map(|c| &mut c.style).collect(),
            _ => vec![],
        })).collect();
        for (i, s) in pa.get("series").and_then(Json::as_array).into_iter().flatten().enumerate() {
            let Some(st) = styles.get_mut(i) else { break };
            let st: &mut Style = st;
            if let Some(c) = s.get("color").and_then(Json::as_str) {
                let c = parse_color(c).ok_or_else(|| format!("not a colour: {c}"))?;
                if shown.get(i).and_then(|s| parse_color(s)).as_ref() != Some(&c) {
                    st.color = Some(c);
                }
            }
            if let Some(d) = s.get("dash").and_then(Json::as_str) {
                st.dash = Some(parse_dash(d).ok_or_else(|| format!("not a line style: {d}"))?);
            }
            if let Some(m) = s.get("marker").and_then(Json::as_str) {
                st.marker = if m.is_empty() { None } else { Some(Marker::parse(m).ok_or_else(|| format!("not a marker: {m}"))?) };
            }
            if let Some(w) = s.get("width").and_then(Json::as_f64) {
                if !(w > 0.0 && w <= 20.0) {
                    return Err("the line width must be between 0 and 20".into());
                }
                st.width = Some(w);
            }
            if let Some(m) = s.get("msize").and_then(Json::as_f64) {
                if !(m > 0.0 && m <= 100.0) {
                    return Err("the marker size must be between 0 and 100 points".into());
                }
                st.marker_size = Some(m);
            }
        }
    }
    Ok(limits)
}

/// The figure as PNG, SVG or PDF bytes.
pub fn image(f: &Figure, format: &str, scale: f64) -> Result<(Vec<u8>, &'static str), String> {
    let fmt = ImageFormat::parse(format).ok_or_else(|| format!("cannot make a {format} image; use png, svg or pdf"))?;
    let mime = match fmt {
        ImageFormat::Png => "image/png",
        ImageFormat::Svg => "image/svg+xml",
        ImageFormat::Pdf => "application/pdf",
    };
    Ok((export(&f.to_svg_export(), fmt, scale)?, mime))
}

/// Save the figure; the extension picks the format.
pub fn save(f: &Figure, path: &str, scale: f64) -> Result<String, String> {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    let (bytes, _) = image(f, ext, scale)?;
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))?;
    Ok(path.to_string())
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn num(v: f64) -> String {
    if v.is_nan() {
        String::new()
    } else {
        format!("{v}")
    }
}

/// The x/y data of every line of the figure as CSV. Lines that share their x values become
/// columns next to one x column; otherwise one row per point with the line's name.
pub fn data_csv(f: &Figure) -> Result<String, String> {
    let mut list = Vec::new();
    leaves(f, String::new(), &mut list);
    let mut lines: Vec<(String, &[f64], &[f64])> = Vec::new();
    let several = list.len() > 1;
    for (path, p) in &list {
        // with yyaxis the left side's lines, then the right side's
        let other = p.yy.as_ref().and_then(|y| y.other.as_deref()).map_or(&[][..], |o| &o.series[..]);
        let (first, second) = if p.right_active() { (other, &p.series[..]) } else { (&p.series[..], other) };
        for (i, s) in first.iter().chain(second).enumerate() {
            let mut name = s.label.as_deref().map(shown).unwrap_or_else(|| format!("y{}", i + 1));
            if several {
                let head = p.title.as_deref().map(shown).unwrap_or_else(|| format!("panel {path}"));
                name = format!("{head}: {name}");
            }
            lines.push((name, &s.x, &s.y));
        }
    }
    if lines.is_empty() {
        return Err("this figure has no lines to export (only x/y plots have data to export)".into());
    }
    let mut out = String::new();
    if lines.iter().all(|l| l.1 == lines[0].1) {
        out.push('x');
        for l in &lines {
            out.push(',');
            out.push_str(&csv_field(&l.0));
        }
        out.push('\n');
        for (k, x) in lines[0].1.iter().enumerate() {
            out.push_str(&num(*x));
            for l in &lines {
                out.push(',');
                out.push_str(&l.2.get(k).map_or(String::new(), |v| num(*v)));
            }
            out.push('\n');
        }
    } else {
        out.push_str("line,x,y\n");
        for l in &lines {
            let name = csv_field(&l.0);
            for (x, y) in l.1.iter().zip(l.2) {
                out.push_str(&format!("{name},{},{}\n", num(*x), num(*y)));
            }
        }
    }
    Ok(out)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding, to hand image bytes to the web page.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---------------------------------------------------------------- display theme

/// The figure as SVG for the screen, in `theme` or else the app's display theme
/// (`plot::set_display_theme`). A figure that follows the display theme gets a
/// `data-plot-theme` attribute naming the theme it was drawn in, so the app can tell a plot
/// drawn before the theme changed (and show it inverted until it is drawn again).
/// A figure that chose its own theme (`theme("dark")`) and typeset formulas get none.
pub fn screen_svg_in(f: &Figure, theme: Option<Theme>) -> String {
    if f.theme.is_some() || f.math.is_some() {
        return f.to_svg();
    }
    let t = theme.unwrap_or_else(display_theme);
    mark(f.to_svg_in(t), t)
}

/// [`screen_svg_in`] in the display theme.
pub fn screen_svg(f: &Figure) -> String {
    screen_svg_in(f, None)
}

fn mark(svg: String, t: Theme) -> String {
    match svg.find("<svg") {
        Some(i) => format!("{}<svg data-plot-theme=\"{}\"{}", &svg[..i], t.name(), &svg[i + 4..]),
        None => svg,
    }
}

/// An SVG from the screen made fit for a file: a plot drawn in the dark display theme gets
/// the light colours back. Used for figures the kernel no longer keeps; others are drawn
/// again with `Figure::to_svg_export`.
pub fn light_svg(svg: &str) -> String {
    if !svg.contains("data-plot-theme=\"dark\"") {
        return svg.to_string();
    }
    // the dark chrome colours (and the data colours the dark theme lightens) back to light
    const BACK: &[(&str, &str)] = &[
        ("#e5e7eb", "#111827"),
        ("#d1d5db", "#374151"),
        ("#9ca3af", "#6b7280"),
        ("#6b7280", "#9ca3af"),
        ("#374151", "#e5e7eb"),
        ("#1f2937", "#f3f4f6"),
        ("#111827", "#ffffff"),
        ("#4b5563", "#d1d5db"),
    ];
    let svg = svg.replacen("data-plot-theme=\"dark\"", "data-plot-theme=\"light\"", 1);
    // one pass, so a colour changed once is not changed again
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg.as_str();
    while let Some(i) = rest.find("\"#") {
        out.push_str(&rest[..i + 1]);
        rest = &rest[i + 1..];
        let colour = rest.get(..7).filter(|c| rest.as_bytes().get(7) == Some(&b'"') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        match colour.and_then(|c| BACK.iter().find(|(d, _)| d.eq_ignore_ascii_case(c))) {
            Some((d, l)) => {
                out.push_str(l);
                rest = &rest[d.len()..];
            }
            None => {
                out.push('#');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply in the Edit dialog with the colours it showed leaves them as they were: contour3
    /// levels keep their colours from the colormap; a changed colour is set.
    #[test]
    fn colour_limits_in_the_dialog() {
        let mut it = numera_core::Interpreter::new();
        it.eval("imagesc(magic(4))").unwrap();
        let mut f = it.figures.last().unwrap().clone();
        let args = props(&f);
        assert_eq!(args["panels"][0]["colour"], json!(true));
        assert_eq!(args["panels"][0]["clim"], Json::Null);
        edit(&mut f, &json!({"panels": [{"path": "", "clim": [0.0, 20.0]}]})).unwrap();
        assert_eq!(f.clim, Some((0.0, 20.0)));
        assert!(edit(&mut f, &json!({"panels": [{"path": "", "clim": [3.0, 1.0]}]})).unwrap_err().contains("colour limits"));
        // a plain line plot has no colour scale
        it.eval("plot(1:3)").unwrap();
        assert_eq!(props(it.figures.last().unwrap())["panels"][0]["colour"], json!(false));
    }

    #[test]
    fn edit_keeps_colours_that_were_not_changed() {
        let mut it = numera_core::Interpreter::new();
        it.eval("[X, Y] = meshgrid(linspace(-1, 1, 20)); contour3(X, Y, X.^2 + Y.^2, [0.5 1])").unwrap();
        let mut f = it.figures.last().unwrap().clone();
        let mut args = props(&f);
        let shown: Vec<String> = f.curves().iter().enumerate().map(|(k, _)| f.curve_color(k)).collect();
        assert_ne!(shown[0], shown[1], "two levels, two colours");
        let panel = &mut args["panels"][0];
        panel["zlim"] = json!([0.0, 1.0]);
        panel["series"][1]["color"] = json!("#ff0000");
        edit(&mut f, &json!({"panels": args["panels"]})).unwrap();
        let curves = f.curves();
        assert_eq!(curves[0].style.color, None);
        assert_eq!(curves[1].style.color.as_deref(), Some("#ff0000"));
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
