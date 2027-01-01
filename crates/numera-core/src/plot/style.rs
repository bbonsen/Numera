//! Line styles, markers and colours: MATLAB-style line specs such as `"r--o"`.

use std::fmt::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
    /// No line (markers only).
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Circle,
    Square,
    Diamond,
    Plus,
    Cross,
    Star,
    TriUp,
    TriDown,
    Point,
}

impl Marker {
    pub fn parse(s: &str) -> Option<Marker> {
        Some(match s.to_lowercase().as_str() {
            "o" | "circle" => Marker::Circle,
            "s" | "square" => Marker::Square,
            "d" | "diamond" => Marker::Diamond,
            "+" | "plus" => Marker::Plus,
            "x" | "cross" => Marker::Cross,
            "*" | "star" => Marker::Star,
            "^" | "triangle" => Marker::TriUp,
            "v" => Marker::TriDown,
            "." | "point" => Marker::Point,
            _ => return None,
        })
    }
}

/// How one series is drawn. `None` fields use the plot type's default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// `#rrggbb`.
    pub color: Option<String>,
    pub dash: Option<Dash>,
    pub marker: Option<Marker>,
    pub width: Option<f64>,
    /// `"MarkerSize"` in points, as in MATLAB (default 6): about the marker's width.
    pub marker_size: Option<f64>,
    /// 0 (invisible) to 1 (opaque), from a fourth colour component: `[r g b a]`.
    pub opacity: Option<f64>,
    /// `"EdgeColor"` of bars and histogram bins: "#rrggbb" or `"none"`.
    pub edge: Option<String>,
}

/// MATLAB's default `MarkerSize`.
pub const MARKER_SIZE: f64 = 6.0;

impl Style {
    /// The radius in pixels of a marker drawn with this style; `default` when no size is set.
    pub(crate) fn marker_r(&self, default: f64) -> f64 {
        self.marker_size.map_or(default, |m| default * m / MARKER_SIZE)
    }

    /// `<g opacity="…">` around a series drawn with this style, if it is see-through.
    pub(crate) fn open_group(&self, s: &mut String) -> bool {
        match self.opacity {
            Some(a) if a < 1.0 => {
                let _ = write!(s, r#"<g opacity="{:.3}">"#, a.max(0.0));
                true
            }
            _ => false,
        }
    }
}

/// A colour name (`"red"`), MATLAB letter (`"r"`) or hex code (`"#1f77b4"`) as `#rrggbb`.
pub fn parse_color(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if (hex.len() == 6 || hex.len() == 3) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(format!("#{}", hex.to_lowercase()));
        }
        return None;
    }
    Some(
        match s.to_lowercase().as_str() {
            "r" | "red" => "#dc2626",
            "g" | "green" => "#16a34a",
            "b" | "blue" => "#2563eb",
            "c" | "cyan" => "#0891b2",
            "m" | "magenta" => "#c026d3",
            "y" | "yellow" => "#ca8a04",
            "k" | "black" => "#111827",
            "w" | "white" => "#ffffff",
            "orange" => "#ea580c",
            "purple" => "#9333ea",
            "gray" | "grey" => "#6b7280",
            _ => return None,
        }
        .to_string(),
    )
}

/// Parse a MATLAB line spec: colour letter, line (`-`, `--`, `:`, `-.`) and marker
/// (`o s d + x * ^ v .`) in any order, e.g. `"r--"`, `"ko"`, `"b-s"`. A marker
/// without a line draws markers only. Returns `None` if `s` is not a line spec.
pub fn parse_linespec(s: &str) -> Option<Style> {
    if s.is_empty() || s.len() > 6 {
        return None;
    }
    let c: Vec<char> = s.chars().collect();
    let mut st = Style::default();
    let mut i = 0;
    while i < c.len() {
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        if two == "--" || two == "-." {
            st.dash = Some(if two == "--" { Dash::Dashed } else { Dash::DashDot });
            i += 2;
            continue;
        }
        match c[i] {
            '-' => st.dash = Some(Dash::Solid),
            ':' => st.dash = Some(Dash::Dotted),
            ch if "rgbcmykw".contains(ch) && st.color.is_none() => st.color = parse_color(&ch.to_string()),
            ch => st.marker = Some(Marker::parse(&ch.to_string())?),
        }
        i += 1;
    }
    if st.marker.is_some() && st.dash.is_none() {
        st.dash = Some(Dash::None);
    }
    Some(st)
}

/// Parse a line style name: `"-"`, `"--"`, `":"`, `"-."`, `"none"`, or a word.
pub(crate) fn parse_dash(s: &str) -> Option<Dash> {
    Some(match s.to_lowercase().as_str() {
        "-" | "solid" => Dash::Solid,
        "--" | "dashed" => Dash::Dashed,
        ":" | "dotted" => Dash::Dotted,
        "-." | "dashdot" => Dash::DashDot,
        "none" | "" => Dash::None,
        _ => return None,
    })
}

/// SVG attributes for a dash pattern (empty for solid lines).
pub(crate) fn dash_attr(d: Dash) -> &'static str {
    match d {
        Dash::Dashed => r#" stroke-dasharray="7 4""#,
        Dash::Dotted => r#" stroke-dasharray="1.5 3" stroke-linecap="round""#,
        Dash::DashDot => r#" stroke-dasharray="7 3 1.5 3""#,
        _ => "",
    }
}

/// Draw one marker of radius `r` centred at (x, y).
pub(crate) fn marker_svg(s: &mut String, m: Marker, x: f64, y: f64, r: f64, col: &str) {
    let _ = match m {
        Marker::Circle => write!(s, r#"<circle cx="{x:.2}" cy="{y:.2}" r="{r}" fill="{col}"/>"#),
        Marker::Point => write!(s, r#"<circle cx="{x:.2}" cy="{y:.2}" r="{:.1}" fill="{col}"/>"#, r * 0.5),
        Marker::Square => write!(s, r#"<rect x="{:.2}" y="{:.2}" width="{:.1}" height="{:.1}" fill="{col}"/>"#, x - r, y - r, 2.0 * r, 2.0 * r),
        Marker::Diamond => {
            let q = r * 1.3;
            write!(s, r#"<path d="M{x:.2},{:.2}L{:.2},{y:.2}L{x:.2},{:.2}L{:.2},{y:.2}Z" fill="{col}"/>"#, y - q, x + q, y + q, x - q)
        }
        Marker::TriUp | Marker::TriDown => {
            let q = r * 1.3;
            let k = if m == Marker::TriUp { 1.0 } else { -1.0 };
            write!(s, r#"<path d="M{x:.2},{:.2}L{:.2},{:.2}L{:.2},{:.2}Z" fill="{col}"/>"#, y - k * q, x + q, y + k * q * 0.7, x - q, y + k * q * 0.7)
        }
        Marker::Plus => write!(s, r#"<path d="M{:.2},{y:.2}H{:.2}M{x:.2},{:.2}V{:.2}" stroke="{col}" stroke-width="1.8"/>"#, x - r, x + r, y - r, y + r),
        Marker::Cross => write!(
            s,
            r#"<path d="M{:.2},{:.2}L{:.2},{:.2}M{:.2},{:.2}L{:.2},{:.2}" stroke="{col}" stroke-width="1.8"/>"#,
            x - r, y - r, x + r, y + r, x - r, y + r, x + r, y - r
        ),
        Marker::Star => {
            let q = r * 0.75;
            write!(
                s,
                r#"<path d="M{:.2},{y:.2}H{:.2}M{x:.2},{:.2}V{:.2}M{:.2},{:.2}L{:.2},{:.2}M{:.2},{:.2}L{:.2},{:.2}" stroke="{col}" stroke-width="1.4"/>"#,
                x - r, x + r, y - r, y + r, x - q, y - q, x + q, y + q, x - q, y + q, x + q, y - q
            )
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linespecs() {
        let s = parse_linespec("r--o").unwrap();
        assert_eq!((s.color.as_deref(), s.dash, s.marker), (Some("#dc2626"), Some(Dash::Dashed), Some(Marker::Circle)));
        let s = parse_linespec("ko").unwrap();
        assert_eq!((s.dash, s.marker), (Some(Dash::None), Some(Marker::Circle)));
        assert_eq!(parse_linespec("-.").unwrap().dash, Some(Dash::DashDot));
        assert!(parse_linespec("title").is_none());
        assert!(parse_linespec("grid").is_none());
        assert_eq!(parse_color("#ABC").as_deref(), Some("#abc"));
        assert!(parse_color("#12\"x").is_none());
    }
}
