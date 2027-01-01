//! Plot model and SVG renderer.
//!
//! The [`Figure`] struct is the seed of the plot specification described in
//! ARCHITECTURE.md §6; the GUI will render the same struct interactively.
//!
//! Cartesian axes (lines, scatter, bars, …) are drawn here. Plot types that need
//! more than x/y series are [`Layer`]s, drawn by the submodules: `field` (contour,
//! contourf, imagesc/heatmap and the colorbar), `marks` (histogram, errorbar, boxplot,
//! quiver), `pie`, `polar` and `surface` (surf/mesh).

pub mod annot;
mod colormap;
mod cross;
mod decimate;
pub mod export;
pub(crate) mod frames;
pub mod geo;
pub mod interact;
mod field;
mod layer;
mod marks;
mod pie;
mod polar;
pub mod raster;
mod style;
mod surface;
pub mod yy;
pub mod tets;

pub use colormap::{viridis, viridis_rgb, Colormap, Rgb};

/// The colormap names `colormap` accepts.
pub fn colormap_names() -> &'static [&'static str] {
    colormap::NAMES
}
pub use marks::{box_stats, quantile};
pub use layer::{BubbleColors, Bubbles, Curve3, Polygons, Boxes, ErrorBar, Field, FieldKind, Hist, Layer, Pie, Pixels, Quiver, Raster, Surface};
pub use style::{parse_color, parse_linespec, Dash, Marker, Style, MARKER_SIZE};
pub(crate) use style::parse_dash;
pub(crate) use field::level_lines;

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
    /// Line with the area down to y = 0 filled.
    Area,
    /// Vertical stems from y = 0 with a marker at each point.
    Stem,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub label: Option<String>,
    pub kind: PlotKind,
}

/// Where the legend goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegendLoc {
    #[default]
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
    /// To the right of the plot area.
    Outside,
    Hidden,
}

impl LegendLoc {
    pub fn parse(s: &str) -> Option<LegendLoc> {
        Some(match s.to_lowercase().replace([' ', '_', '-'], "").as_str() {
            "northeast" | "ne" | "best" | "topright" => LegendLoc::NorthEast,
            "northwest" | "nw" | "topleft" => LegendLoc::NorthWest,
            "southeast" | "se" | "bottomright" => LegendLoc::SouthEast,
            "southwest" | "sw" | "bottomleft" => LegendLoc::SouthWest,
            "outside" | "eastoutside" | "northeastoutside" | "right" => LegendLoc::Outside,
            "none" | "off" | "hide" | "hidden" => LegendLoc::Hidden,
            _ => return None,
        })
    }
}

/// Which side of the plot the colorbar goes on (`colorbar("southoutside")`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CbarLoc {
    #[default]
    East,
    West,
    North,
    South,
}

/// The ticks of a colorbar: value and label.
pub(crate) type ColorbarTicks = Vec<(f64, String)>;

impl CbarLoc {
    /// The side across the plot.
    pub fn opposite(self) -> CbarLoc {
        match self {
            CbarLoc::East => CbarLoc::West,
            CbarLoc::West => CbarLoc::East,
            CbarLoc::North => CbarLoc::South,
            CbarLoc::South => CbarLoc::North,
        }
    }
}

/// The colorbar's place and ticks; the default is beside the plot on the right, round numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CbarStyle {
    pub loc: CbarLoc,
    /// Inside the axes, against the side `loc` (MATLAB's "east", "north", …), its ticks
    /// facing in; no room is kept for it beside the plot.
    pub inside: bool,
    /// `Ticks`: the values marked on the colorbar.
    pub ticks: Option<Vec<f64>>,
    /// `TickLabels`: what the ticks say, in order.
    pub labels: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Figure {
    /// The number the interpreter gave it (1, 2, …); 0 for panels and other loose figures.
    pub number: usize,
    /// `figure("Name", "Results")`: shown in the window title ("Figure 2: Results"), not in the plot.
    pub name: Option<String>,
    pub title: Option<String>,
    pub xlabel: Option<String>,
    pub ylabel: Option<String>,
    /// The unit of the x (y) values, from plotting quantities (`plot(t, v)` with `v` in km/h):
    /// shown after the axis label, "Speed (km/h)"; later data under `hold on` is converted to it.
    pub xunit: Option<crate::units::Unit>,
    pub yunit: Option<crate::units::Unit>,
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
    /// Line style, marker and colour of `series[i]`; missing entries use the defaults.
    pub styles: Vec<Style>,
    /// Colour and opacity of `layers[i]` (the `"Color"` option); missing entries use the
    /// palette.
    pub layer_styles: Vec<Style>,
    /// Plot elements other than x/y series (contours, surfaces, pies, …).
    pub layers: Vec<Layer>,
    /// Fixed x range in data units (overrides the automatic range).
    pub xlim: Option<(f64, f64)>,
    /// Fixed y range in data units.
    pub ylim: Option<(f64, f64)>,
    /// Fixed z range of a 3-D plot (`zlim`).
    pub zlim: Option<(f64, f64)>,
    /// The z axis label of a 3-D plot (`zlabel`).
    pub zlabel: Option<String>,
    /// Colour limits (`clim`, `caxis`): values below and above take the ends of the colormap.
    pub clim: Option<(f64, f64)>,
    /// An animation (`movie`): the frames, drawn in turn (`plot/frames.rs`); the figure's own
    /// content is not drawn.
    pub frames: Vec<Figure>,
    /// Frames per second of an animation (0: the default, 12), and how often it plays (0: for ever).
    pub fps: f64,
    pub repeat: usize,
    /// The colorbar's label (`colorbar("label")`, `"ColorbarLabel"`).
    pub clabel: Option<String>,
    /// `colorbar off` on a 3-D plot.
    pub colorbar_off: bool,
    /// Where the colorbar goes and what its ticks say (`colorbar("Location", …, "Ticks", …)`).
    pub cbar: CbarStyle,
    /// Equal scaling: one unit is as long on the x axis as on the y axis.
    pub axis_equal: bool,
    pub legend_loc: LegendLoc,
    /// Width and height in pixels (default 640 × 400).
    pub size: Option<(f64, f64)>,
    /// Polar axes: series x is the angle in radians, y the radius.
    pub polar: bool,
    /// `subplot(m, n, k)`: `panels` form an m × n grid, row by row.
    pub grid_layout: Option<(usize, usize)>,
    /// y grows downwards (images and heatmaps: row 1 at the top).
    pub yreverse: bool,
    /// Text tick labels at fixed positions (categories, boxplot groups).
    pub xticklabels: Vec<(f64, String)>,
    pub yticklabels: Vec<(f64, String)>,
    /// The x (y) values are datetimes or durations in seconds: calendar ticks and labels.
    pub xtime: Option<crate::time::TimeKind>,
    pub ytime: Option<crate::time::TimeKind>,
    /// The same for z on 3-D axes (`plot3`, `scatter3`, `surf` of datetimes).
    pub ztime: Option<crate::time::TimeKind>,
    /// Colours of fields, surfaces and colorbars (`colormap("plasma")`, default viridis).
    pub colormap: Colormap,
    /// The layers were drawn before the series (`histogram`, `hold on`, `plot`): they come
    /// first in the legend and in the colour order.
    pub layers_first: bool,
    /// No ticks, grid, frame or axis labels (`imshow`, `axis off`).
    pub axes_off: bool,
    /// Light or dark axes, text and background, when the figure chose one
    /// (`theme("dark")`); None follows the display theme on screen and is light in files.
    pub theme: Option<Theme>,
    /// Geographic axes (`geoplot`, `geoscatter`, `geodensityplot`): series hold
    /// longitude (x) and latitude (y) in degrees, drawn in a map projection.
    pub geo: Option<geo::GeoAxes>,
    /// Text labels at points in data units (`pdegplot`'s edge labels, `pdemesh`'s numbers).
    pub texts: Vec<(f64, f64, String)>,
    /// A second line under the title (`subtitle`).
    pub subtitle: Option<String>,
    /// Lines across the axes at one x or y (`xline`, `yline`).
    pub refs: Vec<annot::RefLine>,
    /// Shaded bands across the axes (`xregion`, `yregion`).
    pub regions: Vec<annot::Region>,
    /// Text placed with `text(x, y, "…")`.
    pub notes: Vec<annot::Note>,
    /// Arrows, lines, text boxes and shapes in figure units (`annotation`), over everything.
    pub annotations: Vec<annot::Annotation>,
    /// Two y axes (`yyaxis`): the side that is not active, with its plots.
    pub yy: Option<yy::YSide>,
}

/// Colours of the axes, grid, text and background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// The theme of figures shown on screen that did not choose one (0 light, 1 dark).
static DISPLAY_THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Set the theme figures are shown in (the app's light or dark mode). Files stay light.
pub fn set_display_theme(t: Theme) {
    DISPLAY_THEME.store(t as u8, std::sync::atomic::Ordering::Relaxed);
}

pub fn display_theme() -> Theme {
    if DISPLAY_THEME.load(std::sync::atomic::Ordering::Relaxed) == 1 { Theme::Dark } else { Theme::Light }
}

impl Theme {
    pub fn parse(s: &str) -> Option<Theme> {
        match s.to_lowercase().as_str() {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// The renderer writes chrome colours as `nm:` tokens; put this theme's colours in.
    /// In the dark theme the black and gray data colours turn light so they stay visible.
    fn apply(self, svg: String) -> String {
        // token, light, dark
        const CHROME: &[(&str, &str, &str)] = &[
            ("nm:ink", "#111827", "#e5e7eb"),
            ("nm:sub", "#374151", "#d1d5db"),
            ("nm:faint", "#6b7280", "#9ca3af"),
            ("nm:frame", "#9ca3af", "#6b7280"),
            ("nm:grid", "#e5e7eb", "#374151"),
            ("nm:minor", "#f3f4f6", "#1f2937"),
            ("nm:bg", "#ffffff", "#111827"),
            ("nm:paneline", "#d1d5db", "#4b5563"),
            ("nm:pane", "#f9fafb", "#1f2937"),
            ("nm:sea", "#eef4fa", "#0f1a2a"),
            ("nm:land", "#f4f2ec", "#232a35"),
            ("nm:coast", "#9aa5b1", "#5b6878"),
            ("nm:border", "#c3c7cd", "#465263"),
        ];
        let mut s = svg;
        if self == Theme::Dark {
            s = s.replace("\"#111827\"", "\"#e5e7eb\"").replace("\"#4b5563\"", "\"#9ca3af\"");
        }
        if !s.contains("nm:") {
            return s;
        }
        for (tok, light, dark) in CHROME {
            s = s.replace(&format!("\"{tok}\""), &format!("\"{}\"", if self == Theme::Dark { dark } else { light }));
        }
        s
    }
}

/// Major ticks, minor ticks and the labels of one axis.
type Ticks = (Vec<f64>, Vec<f64>, Vec<String>);

pub(crate) const PALETTE: &[&str] = &["#2563eb", "#dc2626", "#16a34a", "#9333ea", "#ea580c", "#0891b2", "#4b5563"];

/// "Nice" tick positions covering [lo, hi].
pub(crate) fn ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    let span = (hi - lo).max(1e-300);
    let raw = span / target as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| span / s <= target as f64).unwrap_or(10.0 * mag);
    // a span below the precision of its numbers has one tick (adding the step would not move)
    if !step.is_finite() || step <= lo.abs().max(hi.abs()) * 1e-13 {
        return vec![(lo + hi) / 2.0];
    }
    let start = (lo / step).ceil() * step;
    let mut v = Vec::new();
    for k in 0..=4 * target.max(1) {
        let t = start + k as f64 * step;
        if t > hi + step * 1e-9 {
            break;
        }
        v.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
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
    let mut major = major;
    let mut minor = Vec::new();
    if hi - lo <= 7.0 {
        // with few decades in view (a zoomed Bode plot), label 2× and 5× too
        let label_more = major.len() < 3;
        for e in (lo.floor() as i32)..=(hi.ceil() as i32) {
            for k in 2..10 {
                let v = e as f64 + (k as f64).log10();
                if v > lo && v < hi {
                    if label_more && (k == 2 || k == 5) { major.push(v) } else { minor.push(v) }
                }
            }
        }
        major.sort_by(f64::total_cmp);
    }
    (major, minor)
}

pub(crate) fn fmt_tick(v: f64) -> String {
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
pub(crate) fn fnv(data: impl Iterator<Item = u64>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in data {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The data-to-pixel mapping of one set of cartesian axes. Ranges are in axis units
/// (log10 of the data on a log axis).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Axes {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    pub left: f64,
    pub top: f64,
    pub pw: f64,
    pub ph: f64,
    pub xlog: bool,
    pub ylog: bool,
    pub yrev: bool,
}

impl Axes {
    /// Axis units to pixels.
    pub fn fx(&self, t: f64) -> f64 {
        self.left + (t - self.x0) / (self.x1 - self.x0) * self.pw
    }
    pub fn fy(&self, t: f64) -> f64 {
        let f = (t - self.y0) / (self.y1 - self.y0);
        if self.yrev { self.top + f * self.ph } else { self.top + self.ph - f * self.ph }
    }
    /// Data values to pixels.
    pub fn sx(&self, x: f64) -> f64 {
        self.fx(if self.xlog { x.log10() } else { x })
    }
    pub fn sy(&self, y: f64) -> f64 {
        self.fy(if self.ylog { y.log10() } else { y })
    }
    /// Pixel y of the baseline y = 0 (or the bottom of a log axis).
    pub fn base(&self) -> f64 {
        if self.ylog { self.fy(self.y0) } else { self.fy(0f64.clamp(self.y0.min(self.y1), self.y0.max(self.y1))) }
    }
}

/// One legend row: label, colour and how to draw its symbol.
pub(crate) struct LegendEntry {
    pub label: String,
    pub color: String,
    pub glyph: Glyph,
}

pub(crate) enum Glyph {
    Line(Style),
    /// A marker and its radius as drawn in the plot (kept small enough for a legend row).
    Marker(Marker, f64),
    Cross,
    Patch,
}

impl Figure {
    /// True when there is nothing to draw (an unused `subplot` cell).
    pub fn is_blank(&self) -> bool {
        self.series.is_empty() && self.frames.is_empty() && self.layers.is_empty() && self.math.is_none() && self.panels.is_empty() && self.title.is_none() && self.refs.is_empty() && self.regions.is_empty() && self.notes.is_empty() && self.annotations.is_empty() && self.yy.is_none()
    }

    /// The style of series `i` (defaults if none was set).
    pub fn style(&self, i: usize) -> Style {
        self.side_style(i, self.styles.get(i).cloned().unwrap_or_default())
    }

    pub fn series_color(&self, i: usize) -> String {
        let k = if self.layers_first { self.layers.len() + i } else { i };
        self.styles.get(i).and_then(|s| s.color.clone()).unwrap_or_else(|| self.side_default_color().unwrap_or(PALETTE[k % PALETTE.len()]).to_string())
    }

    /// The lines and points of the 3-D layers (`plot3`, `scatter3`), in drawing order.
    /// Does the plot show values through the colormap (so `clim` means something)?
    pub fn has_colour_scale(&self) -> bool {
        self.layers.iter().any(|l| match l {
            Layer::Surface(s) => (s.has_grid() || !s.tri.is_empty()) && !s.mesh && s.fill.is_none() || s.curves.iter().any(|c| !c.values.is_empty()),
            l => l.colorbar(&self.colormap).is_some(),
        })
    }

    pub fn curves(&self) -> Vec<&Curve3> {
        self.layers.iter().flat_map(|l| if let Layer::Surface(s) = l { s.curves.iter().collect() } else { vec![] }).collect()
    }

    pub fn curves_mut(&mut self) -> Vec<&mut Curve3> {
        self.layers.iter_mut().flat_map(|l| if let Layer::Surface(s) = l { s.curves.iter_mut().collect() } else { vec![] }).collect()
    }

    /// Colour of 3-D curve `k` (counted as by [`Figure::curves`]).
    pub fn curve_color(&self, k: usize) -> String {
        let curves = self.curves();
        match curves.get(k) {
            Some(c) if c.style.color.is_some() => c.style.color.clone().unwrap_or_default(),
            // a contour3 level: its colour on the scale
            Some(c) if c.line && c.values.len() == 1 => {
                let layers: Vec<&Surface> = self.layers.iter().filter_map(|l| if let Layer::Surface(s) = l { Some(s) } else { None }).collect();
                let (lo, hi) = surface::colour_range(self, &layers);
                self.colormap.hex(((c.values[0] - lo) / (hi - lo)).clamp(0.0, 1.0))
            }
            _ => PALETTE[k % PALETTE.len()].to_string(),
        }
    }

    /// Colour of layer `i`: continues the palette after the series (or before them).
    pub fn layer_color(&self, i: usize) -> String {
        let k = if self.layers_first { i } else { self.series.len() + i };
        self.layer_styles.get(i).and_then(|s| s.color.clone()).unwrap_or_else(|| self.side_default_color().unwrap_or(PALETTE[k % PALETTE.len()]).to_string())
    }

    /// True when `other` can be drawn on top of this figure: both plain axes, or both
    /// stacked panels of the same count (two Bode diagrams).
    /// The x (or y) axis label as drawn: the label with the axis's unit after it,
    /// "Speed (km/h)", or the unit alone. A label that already names the unit is left as it is.
    pub fn axis_label(&self, x: bool) -> Option<String> {
        self.axis_text(x).map(|l| crate::tex::typed(&l).to_string())
    }

    /// [`Figure::axis_label`] as stored, with the mark of its interpreter, for drawing.
    fn axis_text(&self, x: bool) -> Option<String> {
        let (label, unit) = if x { (&self.xlabel, &self.xunit) } else { (&self.ylabel, &self.yunit) };
        let unit = unit.as_ref().map(|u| u.text());
        match (label, unit) {
            (Some(l), Some(u)) if !l.contains(&format!("({u})")) && !l.contains(&format!("[{u}]")) => Some(format!("{l} ({u})")),
            (Some(l), _) => Some(l.clone()),
            (None, Some(u)) => Some(format!("({u})")),
            (None, None) => None,
        }
    }

    /// The colorbar of these axes as it is drawn: its range and its ticks with their labels
    /// (`c.Ticks`, `c.Limits`); None when it shows none.
    pub(crate) fn colorbar_now(&self) -> Option<(f64, f64, ColorbarTicks)> {
        let surfaces: Vec<&Surface> = self.layers.iter().filter_map(|l| if let Layer::Surface(s) = l { Some(s) } else { None }).collect();
        let bar = match self.layers.iter().find_map(|l| l.colorbar(&self.colormap)) {
            Some(mut c) => {
                if let Some((lo, hi)) = self.clim {
                    (c.lo, c.hi) = (lo, hi);
                }
                c
            }
            None if !surfaces.is_empty() && !self.colorbar_off => {
                let (lo, hi) = surface::colour_range(self, &surfaces);
                field::Colorbar { lo, hi, bands: None }
            }
            None => return None,
        };
        Some((bar.lo, bar.hi, field::colorbar_ticks(&bar, &self.cbar)))
    }

    pub fn can_merge(&self, other: &Figure) -> bool {
        self.frames.is_empty() && other.frames.is_empty() && self.math.is_none() && other.math.is_none() && self.grid_layout.is_none() && other.grid_layout.is_none() && self.panels.len() == other.panels.len()
    }

    /// Add another figure's content on top of this one (`hold on`). Stacked panels are
    /// merged panel by panel.
    pub fn merge(&mut self, mut other: Figure) {
        // data in another unit of the same kind is converted to this figure's (km/h → m/s)
        for (mine, theirs, is_x) in [(&self.xunit, &mut other.xunit, true), (&self.yunit, &mut other.yunit, false)] {
            let (Some(to), Some(from)) = (mine, theirs.as_ref()) else { continue };
            if to == from {
                continue;
            }
            let q = crate::units::Quantity { value: crate::Matrix::row_vec(vec![0.0, 1.0]), unit: from.clone() };
            let Ok(m) = q.in_unit(to) else { continue }; // another kind: refused before (`check_hold_units`)
            let (a, b) = (m.data[0], m.data[1] - m.data[0]);
            for s in &mut other.series {
                for v in if is_x { &mut s.x } else { &mut s.y } {
                    *v = a + b * *v;
                }
            }
            *theirs = Some(to.clone());
        }
        if !other.panels.is_empty() && self.panels.len() == other.panels.len() {
            for (a, b) in self.panels.iter_mut().zip(other.panels) {
                a.merge(b);
            }
            self.title = self.title.take().or(other.title);
            return;
        }
        if self.series.is_empty() && !self.layers.is_empty() {
            self.layers_first = true;
        }
        let n = self.series.len();
        self.styles.resize(n, Style::default());
        let mut styles = other.styles;
        styles.resize(other.series.len(), Style::default());
        self.series.extend(other.series);
        self.styles.extend(styles);
        self.layer_styles.resize(self.layers.len(), Style::default());
        let mut lstyles = other.layer_styles;
        lstyles.resize(other.layers.len(), Style::default());
        self.layer_styles.extend(lstyles);
        // a 3-D plot added under hold on is seen from the angle the figure shows
        let view = self.layers.iter().find_map(|l| if let Layer::Surface(s) = l { Some((s.az, s.el)) } else { None });
        self.layers.extend(other.layers);
        if let Some((az, el)) = view {
            self.set_surface_view(az, el);
        }
        self.texts.extend(other.texts);
        self.refs.extend(other.refs);
        self.regions.extend(other.regions);
        self.notes.extend(other.notes);
        self.annotations.extend(other.annotations);
        self.subtitle = self.subtitle.take().or(other.subtitle);
        self.title = self.title.take().or(other.title);
        self.xunit = self.xunit.take().or(other.xunit);
        self.yunit = self.yunit.take().or(other.yunit);
        self.xlabel = self.xlabel.take().or(other.xlabel);
        self.ylabel = self.ylabel.take().or(other.ylabel);
        self.xlog |= other.xlog;
        self.ylog |= other.ylog;
        self.polar |= other.polar;
        self.yreverse |= other.yreverse;
        self.axis_equal |= other.axis_equal;
        self.xlim = self.xlim.or(other.xlim);
        self.ylim = self.ylim.or(other.ylim);
        self.zlim = self.zlim.or(other.zlim);
        self.clim = self.clim.or(other.clim);
        self.clabel = self.clabel.take().or(other.clabel);
        if self.cbar == CbarStyle::default() {
            self.cbar = other.cbar;
        }
        self.zlabel = self.zlabel.take().or(other.zlabel);
        self.xtime = self.xtime.or(other.xtime);
        if self.colormap == Colormap::default() {
            self.colormap = other.colormap;
        }
        self.ytime = self.ytime.or(other.ytime);
        self.ztime = self.ztime.or(other.ztime);
        self.theme = self.theme.or(other.theme);
        self.geo = self.geo.or(other.geo);
        self.axes_off |= other.axes_off;
        if self.xticklabels.is_empty() {
            self.xticklabels = other.xticklabels;
        }
        if self.yticklabels.is_empty() {
            self.yticklabels = other.yticklabels;
        }
    }

    /// The figure as SVG for the screen: in its own theme (`theme("dark")`), else in the
    /// display theme the app set with [`set_display_theme`].
    pub fn to_svg(&self) -> String {
        self.to_svg_in(self.theme.unwrap_or_else(display_theme))
    }

    /// The figure as SVG for a file (PNG, PDF, SVG, documents): light unless the figure
    /// asked for a theme itself.
    pub fn to_svg_export(&self) -> String {
        // a <title>: the alternative text that documents and other programs read
        let mut svg = theme_svg(self, self.theme.unwrap_or_default());
        if let Some(name) = self.accessible_name() {
            let open = svg.find('>').map(|i| i + 1);
            if let Some(i) = open.filter(|&i| !svg[..i].contains("aria-label")) {
                svg.insert_str(i, &format!("<title>{}</title>", esc(&name)));
            }
        }
        svg
    }

    /// The figure as SVG in a given theme, for the screen: named for screen readers with
    /// `aria-label` (a `<title>` would show as a tooltip over the whole plot).
    pub fn to_svg_in(&self, theme: Theme) -> String {
        let mut svg = theme_svg(self, theme);
        if let Some(name) = self.accessible_name() {
            // at the end of the root tag: the SVG still begins with its xmlns
            if let Some(i) = svg.find('>').filter(|&i| svg.starts_with("<svg ") && !svg[..i].contains("aria-label")) {
                svg.insert_str(i, &format!(" role=\"img\" aria-label=\"{}\"", esc(&name)));
            }
        }
        svg
    }

    /// What the figure shows, in words: its title, a panel's title, or its axes.
    pub fn accessible_name(&self) -> Option<String> {
        if let Some(last) = self.frames.last() {
            let n = self.frames.len();
            return Some(match last.accessible_name() {
                Some(name) => format!("Animation of {n} frames, ending with: {name}"),
                None => format!("Animation of {n} frames"),
            });
        }
        // without TeX markup, or the marks of text typed with 'Interpreter', 'none'
        let plain = |s: &str| s.replace(['$', '\\', '{', '}', '\u{E000}', '\u{E001}'], "").split_whitespace().collect::<Vec<_>>().join(" ");
        let title = self.title.as_deref().or_else(|| self.panels.iter().find_map(|p| p.title.as_deref())).map(plain).filter(|t| !t.is_empty());
        title.or_else(|| match (self.xlabel.as_deref().map(plain), self.ylabel.as_deref().map(plain)) {
            (Some(x), Some(y)) if !x.is_empty() && !y.is_empty() => Some(format!("{y} against {x}")),
            _ => None,
        })
    }

    fn render_svg(&self) -> String {
        if !self.frames.is_empty() {
            return frames::render(self);
        }
        if let Some(m) = &self.math {
            return crate::tex::display_svg(m);
        }
        let mut s = String::new();
        let dims;
        let head = if self.has_heading() { 30.0 + self.subtitle_room() } else { 0.0 };
        if let Some((m, n)) = self.grid_layout {
            let (m, n) = (m.max(1), n.max(1));
            // a row with stacked panels in a cell (a Bode diagram) gets 220 px per panel
            let weight: Vec<f64> = (0..m)
                .map(|r| (0..n).filter_map(|c| self.panels.get(r * n + c)).map(|p| if p.panels.len() > 1 { p.panels.len() as f64 * 220.0 / 280.0 } else { 1.0 }).fold(1.0, f64::max))
                .collect();
            let total: f64 = weight.iter().sum();
            let (w, h) = self.size.unwrap_or(((340.0 * n as f64).max(640.0), head + 280.0 * total));
            let cw = w / n as f64;
            let row_h: Vec<f64> = weight.iter().map(|k| (h - head) * k / total).collect();
            header(&mut s, w, h);
            dims = (w, h);
            for (k, p) in self.panels.iter().enumerate().take(m * n) {
                let (r, c) = (k / n, k % n);
                let y = head + row_h[..r].iter().sum::<f64>();
                let _ = write!(s, r#"<g transform="translate({:.1} {y:.1})">"#, c as f64 * cw);
                p.draw_panel(&mut s, 0.0, cw, row_h[r], k, &k.to_string());
                s.push_str("</g>");
            }
            self.draw_title(&mut s, w);
        } else if self.panels.is_empty() {
            let (w, h) = self.size.unwrap_or((640.0, 400.0));
            header(&mut s, w, h);
            dims = (w, h);
            self.draw_panel(&mut s, 0.0, w, h, 0, "");
        } else {
            let (w, ph) = match self.size {
                Some((w, h)) => (w, (h - head) / self.panels.len() as f64),
                None => (640.0, 280.0),
            };
            let h = head + ph * self.panels.len() as f64;
            header(&mut s, w, h);
            dims = (w, h);
            for (i, p) in self.panels.iter().enumerate() {
                p.draw_panel(&mut s, head + ph * i as f64, w, ph, i, &i.to_string());
            }
            self.draw_title(&mut s, w);
        }
        annot::draw_annotations(self, &mut s, dims.0, dims.1);
        s.push_str("</svg>\n");
        s
    }

    /// Is there a title or subtitle above the plot?
    pub(crate) fn has_heading(&self) -> bool {
        self.title.is_some() || self.subtitle.is_some()
    }

    /// The extra height a subtitle takes under the title.
    pub(crate) fn subtitle_room(&self) -> f64 {
        if self.subtitle.is_some() { 17.0 } else { 0.0 }
    }

    /// The title, with its baseline at y, and the subtitle under it.
    pub(crate) fn draw_heading(&self, s: &mut String, cx: f64, y: f64) {
        if let Some(t) = &self.title {
            s.push_str(&svg_label(t, &format!("translate({cx:.1} {y:.1})"), 15.0, Anchor::Middle, "nm:ink", r#" font-weight="600""#));
        }
        self.draw_subtitle(s, cx, y);
    }

    /// The subtitle, under a title with its baseline at y.
    fn draw_subtitle(&self, s: &mut String, cx: f64, y: f64) {
        if let Some(t) = &self.subtitle {
            let y = if self.title.is_some() { y + 17.0 } else { y };
            s.push_str(&svg_label(t, &format!("translate({cx:.1} {y:.1})"), 12.0, Anchor::Middle, "nm:sub", ""));
        }
    }

    fn draw_title(&self, s: &mut String, w: f64) {
        if let Some(t) = &self.title {
            s.push_str(&svg_label(t, &format!("translate({:.1} 22)", w / 2.0), 15.0, Anchor::Middle, "nm:ink", r#" font-weight="600""#));
        }
        self.draw_subtitle(s, w / 2.0, 22.0);
    }

    /// Draw one plot (of whatever kind) into the box [0, w] × [top, top + h]. `path` names
    /// the panel for interaction (see `plot::interact`).
    fn draw_panel(&self, s: &mut String, top: f64, w: f64, h: f64, index: usize, path: &str) {
        if self.is_blank() {
            return;
        }
        if let Some(m) = &self.math {
            // a formula inside a subplot cell
            s.push_str(&svg_label(&format!("${m}$"), &format!("translate({:.1} {:.1})", w / 2.0, top + h / 2.0), 18.0, Anchor::Middle, "nm:ink", ""));
            return;
        }
        if !self.panels.is_empty() {
            // stacked panels inside a subplot cell (e.g. a Bode diagram), under their title
            let head = if self.title.is_some() { 26.0 } else { 0.0 };
            let ph = (h - head) / self.panels.len() as f64;
            for (i, p) in self.panels.iter().enumerate() {
                p.draw_panel(s, top + head + ph * i as f64, w, ph, index * 16 + i, &format!("{path}.{i}"));
            }
            if let Some(t) = &self.title {
                s.push_str(&svg_label(t, &format!("translate({:.1} {:.1})", w / 2.0, top + 20.0), 14.0, Anchor::Middle, "nm:ink", r#" font-weight="600""#));
            }
            return;
        }
        for l in &self.layers {
            match l {
                Layer::Pie(p) => return pie::draw(self, p, s, top, w, h),
                Layer::Surface(sf) => {
                    let all: Vec<&Surface> = self.layers.iter().filter_map(|l| if let Layer::Surface(s) = l { Some(s) } else { None }).collect();
                    surface::draw(self, &all, s, top, w, h, index);
                    interact::view_marker(s, sf.az, sf.el, path, top, w, h);
                    return;
                }
                _ => {}
            }
        }
        if self.polar {
            return polar::draw(self, s, top, w, h);
        }
        if let Some((left, right)) = self.side_views() {
            return left.draw_axes_with(s, top, w, h, index, path, Some(&right));
        }
        self.draw_axes(s, top, w, h, index, path);
    }

    /// Data range in axis units: (x0, x1, y0, y1), before padding.
    fn data_range(&self) -> (f64, f64, f64, f64) {
        let tx = |v: f64| if self.xlog { v.log10() } else { v };
        let ty = |v: f64| if self.ylog { v.log10() } else { v };
        let mut xs: Vec<f64> = self.series.iter().flat_map(|s| s.x.iter()).map(|&v| tx(v)).collect();
        let mut ys: Vec<f64> = self.series.iter().flat_map(|s| s.y.iter()).map(|&v| ty(v)).collect();
        for l in &self.layers {
            if let Some([a, b, c, d]) = l.bounds() {
                xs.extend([tx(a), tx(b)]);
                ys.extend([ty(c), ty(d)]);
            }
        }
        let (rx, ry) = annot::extents(self);
        xs.extend(rx.into_iter().map(tx));
        ys.extend(ry.into_iter().map(ty));
        let fold = |v: &[f64]| {
            v.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)))
        };
        let (mut x0, mut x1) = fold(&xs);
        let (mut y0, mut y1) = fold(&ys);
        if !x0.is_finite() {
            (x0, x1) = (0.0, 1.0);
        }
        if !y0.is_finite() {
            (y0, y1) = (0.0, 1.0);
        }
        (x0, x1, y0, y1)
    }

    /// The axes mapping for a plot area, with padding, limits and equal scaling applied.
    fn make_axes(&self, left: f64, top: f64, pw: f64, ph: f64) -> Axes {
        let (mut x0, mut x1, mut y0, mut y1) = self.data_range();
        let has = |k: PlotKind| self.series.iter().any(|s| s.kind == k);
        let tight = self.layers.iter().any(Layer::tight);
        if has(PlotKind::Bar) {
            let gap = bar_gap(&self.series);
            y0 = y0.min(0.0);
            x0 -= 0.5 * gap;
            x1 += 0.5 * gap;
        }
        if !self.ylog && (has(PlotKind::Area) || has(PlotKind::Stem) || self.layers.iter().any(Layer::baseline)) {
            y0 = y0.min(0.0);
            y1 = y1.max(0.0);
        }
        if x1 - x0 < 1e-12 {
            x0 -= 1.0;
            x1 += 1.0;
        } else if !self.xlog
            && !tight
            && (self.series.iter().any(|s| matches!(s.kind, PlotKind::Scatter | PlotKind::Cross | PlotKind::Stem)) || self.layers.iter().any(|l| matches!(l, Layer::Bubbles(_))))
        {
            // keep point markers off the frame
            let pad = (x1 - x0) * 0.05;
            x0 -= pad;
            x1 += pad;
        }
        if y1 - y0 < 1e-12 {
            y0 -= 1.0;
            y1 += 1.0;
        } else if !tight {
            let pad = (y1 - y0) * 0.05;
            y0 -= pad;
            y1 += pad;
        }
        let tx = |v: f64| if self.xlog { v.log10() } else { v };
        let ty = |v: f64| if self.ylog { v.log10() } else { v };
        if let Some((a, b)) = self.xlim {
            (x0, x1) = (tx(a), tx(b));
        }
        if let Some((a, b)) = self.ylim {
            (y0, y1) = (ty(a), ty(b));
        }
        if self.axis_equal && !self.xlog && !self.ylog {
            let scale = (pw / (x1 - x0)).min(ph / (y1 - y0));
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (hx, hy) = (pw / scale / 2.0, ph / scale / 2.0);
            (x0, x1, y0, y1) = (cx - hx, cx + hx, cy - hy, cy + hy);
        }
        Axes { x0, x1, y0, y1, left, top, pw, ph, xlog: self.xlog, ylog: self.ylog, yrev: self.yreverse }
    }

    pub(crate) fn legend_entries(&self) -> Vec<LegendEntry> {
        let mut v = self.series_legend_entries();
        let layers = self.layer_legend_entries();
        if self.layers_first {
            v.splice(0..0, layers);
        } else {
            v.extend(layers);
        }
        v
    }

    fn layer_legend_entries(&self) -> Vec<LegendEntry> {
        let mut v = Vec::new();
        for (i, l) in self.layers.iter().enumerate() {
            if let Some(lbl) = l.label() {
                let glyph = match l {
                    Layer::Hist(_) | Layer::Polygons(_) => Glyph::Patch,
                    Layer::Bubbles(b) => {
                        let scale = self.layer_styles.get(i).and_then(|st| st.marker_size).map_or(1.0, |m| m / MARKER_SIZE);
                        Glyph::Marker(b.marker, b.sizes.first().copied().filter(|a| *a > 0.0).unwrap_or(36.0).sqrt() / 2.0 * scale)
                    }
                    _ => Glyph::Line(Style::default()),
                };
                // markers coloured per point show their first colour
                let color = match l {
                    Layer::Bubbles(b) => match &b.colors {
                        BubbleColors::Rgb(c) => c.first().cloned(),
                        BubbleColors::Values(c) => c.iter().find(|v| v.is_finite()).map(|&t| {
                            let (lo, hi) = b.crange();
                            let (r, g, bl) = self.colormap.rgb((t - lo) / (hi - lo));
                            format!("#{r:02x}{g:02x}{bl:02x}")
                        }),
                        BubbleColors::One => None,
                    },
                    _ => None,
                };
                v.push(LegendEntry { label: lbl.to_string(), color: color.unwrap_or_else(|| self.layer_color(i)), glyph });
            }
        }
        v
    }

    fn series_legend_entries(&self) -> Vec<LegendEntry> {
        let mut v = Vec::new();
        for (i, ser) in self.series.iter().enumerate() {
            let Some(l) = &ser.label else { continue };
            let st = self.style(i);
            let glyph = match ser.kind {
                PlotKind::Cross => Glyph::Cross,
                PlotKind::Scatter => Glyph::Marker(st.marker.unwrap_or(Marker::Circle), st.marker_r(3.0)),
                PlotKind::Stem => Glyph::Marker(st.marker.unwrap_or(Marker::Circle), st.marker_r(3.5)),
                PlotKind::Bar | PlotKind::Area => Glyph::Patch,
                _ => Glyph::Line(st),
            };
            v.push(LegendEntry { label: l.clone(), color: self.series_color(i), glyph });
        }
        v
    }

    /// Draw the legend inside (or beside) the plot area [left, left + pw] × [top, top + ph].
    pub(crate) fn draw_legend(&self, s: &mut String, left: f64, top: f64, pw: f64, ph: f64) {
        self.draw_legend_of(s, &self.legend_entries(), left, top, pw, ph);
    }

    fn draw_legend_of(&self, s: &mut String, entries: &[LegendEntry], left: f64, top: f64, pw: f64, ph: f64) {
        if entries.is_empty() || self.legend_loc == LegendLoc::Hidden {
            return;
        }
        let lw = legend_width(entries);
        let lh = entries.len() as f64 * 16.0 + 6.0;
        let (x, y) = match self.legend_loc {
            LegendLoc::NorthWest => (left + 8.0, top + 6.0),
            LegendLoc::SouthEast => (left + pw - lw - 8.0, top + ph - lh - 6.0),
            LegendLoc::SouthWest => (left + 8.0, top + ph - lh - 6.0),
            LegendLoc::Outside => (left + pw + 10.0, top),
            _ => (left + pw - lw - 8.0, top + 6.0),
        };
        let _ = write!(s, r##"<rect x="{x:.1}" y="{y:.1}" width="{lw:.1}" height="{lh:.1}" fill="nm:bg" fill-opacity="0.85" stroke="nm:grid" rx="3"/>"##);
        for (k, e) in entries.iter().enumerate() {
            let ly = y + 15.0 + k as f64 * 16.0;
            let (gx, cy) = (x + 6.0, ly - 4.0);
            let col = &e.color;
            match &e.glyph {
                Glyph::Cross => {
                    let _ = write!(
                        s,
                        r#"<path d="M{:.1},{:.1}L{:.1},{:.1}M{:.1},{:.1}L{:.1},{:.1}" stroke="{col}" stroke-width="2"/>"#,
                        gx + 3.5, cy - 4.5, gx + 12.5, cy + 4.5, gx + 3.5, cy + 4.5, gx + 12.5, cy - 4.5
                    );
                }
                Glyph::Marker(m, r) => style::marker_svg(s, *m, gx + 8.0, cy, r.clamp(1.0, 7.0), col),
                Glyph::Patch => {
                    let _ = write!(s, r#"<rect x="{gx:.1}" y="{:.1}" width="16" height="9" fill="{col}" fill-opacity="0.8"/>"#, cy - 4.5);
                }
                Glyph::Line(st) => {
                    if st.dash != Some(Dash::None) {
                        let _ = write!(
                            s,
                            r#"<line x1="{gx:.1}" y1="{cy:.1}" x2="{:.1}" y2="{cy:.1}" stroke="{col}" stroke-width="2.5"{}/>"#,
                            gx + 16.0,
                            style::dash_attr(st.dash.unwrap_or_default())
                        );
                    }
                    if let Some(m) = st.marker {
                        // at the size the line's markers have, up to what fits in a legend row
                        style::marker_svg(s, m, gx + 8.0, cy, st.marker_r(3.5).clamp(1.0, 7.0), col);
                    }
                }
            }
            s.push_str(&svg_label(&e.label, &format!("translate({:.1} {ly:.1})", gx + 22.0), 12.0, Anchor::Start, "nm:ink", ""));
        }
    }

    /// Draw this figure's axes, series and labels into the box [0, w] × [top, top + h].
    fn draw_axes(&self, s: &mut String, top: f64, w: f64, h: f64, index: usize, path: &str) {
        self.draw_axes_with(s, top, w, h, index, path, None);
    }

    /// Draw the axes, with a second y axis on the right for the plots of `right` (`yyaxis`).
    #[allow(clippy::too_many_arguments)]
    fn draw_axes_with(&self, s: &mut String, top: f64, w: f64, h: f64, index: usize, path: &str, right: Option<&Figure>) {
        if self.geo.is_some_and(|g| !g.projected) {
            return self.projected().draw_axes(s, top, w, h, index, path);
        }
        let cbar = self.layers.iter().find_map(|l| l.colorbar(&self.colormap)).map(|mut c| {
            if let Some((lo, hi)) = self.clim {
                (c.lo, c.hi) = (lo, hi);
            }
            c
        });
        let mut entries = self.legend_entries();
        if let Some(r) = right {
            entries.extend(r.legend_entries());
        }
        let outside = self.legend_loc == LegendLoc::Outside && !entries.is_empty();
        // left margin: room for the widest y tick label and the y-axis label
        let probe = self.make_axes(64.0, top, 100.0, 100.0);
        let ylab_chars = self.axis_ticks(false, probe.y0, probe.y1).2.iter().map(|l| crate::tex::visible_len(l)).max().unwrap_or(0);
        // the colorbar's side and the room it takes there (more with a label)
        let cloc = cbar.as_ref().filter(|_| !self.cbar.inside).map(|_| self.cbar.loc);
        let croom = |side: CbarLoc, deep: f64| if cloc == Some(side) { deep + if self.clabel.is_some() { 18.0 } else { 0.0 } } else { 0.0 };
        let ml = if self.axes_off { 12.0 } else { 64f64.max(36.0 + 6.8 * ylab_chars as f64) } + croom(CbarLoc::West, 70.0);
        // the right y axis: its tick labels, and its label beside them
        let rprobe = right.map(|r| r.make_axes(64.0, top, 100.0, 100.0));
        let rr = match (right, &rprobe) {
            (Some(r), Some(p)) if !self.axes_off => {
                let chars = r.axis_ticks(false, p.y0, p.y1).2.iter().map(|l| crate::tex::visible_len(l)).max().unwrap_or(0);
                12.0 + 6.8 * chars as f64 + if r.axis_text(false).is_some() { 22.0 } else { 0.0 }
            }
            _ => 0.0,
        };
        let mr = rr + if self.axes_off { 12.0 } else { 20.0 } + croom(CbarLoc::East, 70.0) + if outside { legend_width(&entries) + 14.0 } else { 0.0 };
        let (mt, mb) = (
            top + if self.has_heading() { 40.0 + self.subtitle_room() } else if self.axes_off { 12.0 } else { 20.0 } + croom(CbarLoc::North, 40.0),
            if self.axes_off { 12.0 } else { 52.0 } + croom(CbarLoc::South, 40.0),
        );
        let pw = (w - ml - mr).max(10.0);
        let ph = (h - (mt - top) - mb).max(10.0);
        let mut ax = self.make_axes(ml, mt, pw, ph);
        let mut rax = right.map(|r| r.make_axes(ml, mt, pw, ph));
        if let Some(ra) = &mut rax {
            yy::share_x(&mut ax, ra, self.xlim.is_some(), (self.has_data(), right.is_some_and(Figure::has_data)));
        }
        let ax = ax;
        let (lcol, rcol) = if right.is_some() { (yy::side_color(false), yy::side_color(true)) } else { ("nm:sub", "nm:sub") };
        let id = fnv(
            self.series
                .iter()
                .flat_map(|s| s.x.iter().chain(&s.y))
                .map(|v| v.to_bits())
                .chain(self.layers.iter().map(|l| l.hash()))
                .chain([index as u64, top.to_bits()]),
        );
        // a map's sea, land and borders go under the grid
        if let Some(g) = &self.geo {
            let _ = write!(s, r#"<clipPath id="m{id:x}"><rect x="{ml}" y="{mt}" width="{pw}" height="{ph}"/></clipPath><g clip-path="url(#m{id:x})">"#);
            geo::draw_basemap(g, &ax, s);
            s.push_str("</g>");
        }

        // grid & ticks
        let (xt, xminor, xlabels) = if self.axes_off { Default::default() } else { self.axis_ticks(true, ax.x0, ax.x1) };
        let (yt, yminor, ylabels) = if self.axes_off { Default::default() } else { self.axis_ticks(false, ax.y0, ax.y1) };
        if self.grid && !self.axes_off {
            for t in xminor {
                let x = ax.fx(t);
                let _ = write!(s, r##"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="nm:minor"/>"##, mt + ph);
            }
            for t in yminor {
                let y = ax.fy(t);
                let _ = write!(s, r##"<line x1="{ml}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="nm:minor"/>"##, ml + pw);
            }
        }
        for (t, l) in xt.iter().zip(&xlabels) {
            let x = ax.fx(*t);
            if self.grid && !self.axes_off {
                let _ = write!(s, r##"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="nm:grid"/>"##, mt + ph);
            }
            tick_label(s, x, mt + ph + 16.0, Anchor::Middle, l, "nm:sub");
        }
        for (t, l) in yt.iter().zip(&ylabels) {
            let y = ax.fy(*t);
            if self.grid {
                let _ = write!(s, r##"<line x1="{ml}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="nm:grid"/>"##, ml + pw);
            }
            tick_label(s, ml - 6.0, y + 4.0, Anchor::End, l, lcol);
        }
        let _ = write!(s, r#"<clipPath id="c{id:x}"><rect x="{ml}" y="{mt}" width="{pw}" height="{ph}"/></clipPath><g clip-path="url(#c{id:x})">"#);
        // filled fields, images and polygons sit under everything else
        for (i, l) in self.layers.iter().enumerate() {
            match l {
                Layer::Field(f) => field::draw(f, &ax, s, &self.colormap, self.clim, &self.layer_styles.get(i).cloned().unwrap_or_default()),
                Layer::Polygons(_) => {
                    let g = self.layer_styles.get(i).is_some_and(|st| st.open_group(s));
                    marks::draw(l, &ax, s, &self.layer_color(i), &self.colormap, &self.layer_styles.get(i).cloned().unwrap_or_default(), self.clim);
                    if g {
                        s.push_str("</g>");
                    }
                }
                Layer::Raster(r) => {
                    // a see-through raster (a map's density) shows the land under it
                    let g = self.layer_styles.get(i).is_some_and(|st| st.open_group(s));
                    raster::draw(r, &ax, s, &self.colormap, self.clim);
                    if g {
                        s.push_str("</g>");
                    }
                }
                _ => {}
            }
        }
        annot::draw_regions(self, &ax, s);
        if let (Some(r), Some(ra)) = (right, &rax) {
            annot::draw_regions(r, ra, s);
        }
        for (i, ser) in self.series.iter().enumerate() {
            let g = self.style(i).open_group(s);
            self.draw_series(s, &ax, i, ser);
            if g {
                s.push_str("</g>");
            }
        }
        for (i, l) in self.layers.iter().enumerate().filter(|(_, l)| !matches!(l, Layer::Polygons(_))) {
            let g = self.layer_styles.get(i).is_some_and(|st| st.open_group(s));
            marks::draw(l, &ax, s, &self.layer_color(i), &self.colormap, &self.layer_styles.get(i).cloned().unwrap_or_default(), self.clim);
            if g {
                s.push_str("</g>");
            }
        }
        for (x, y, t) in &self.texts {
            let (px, py) = (ax.sx(*x), ax.sy(*y));
            if px.is_finite() && py.is_finite() {
                let _ = write!(s, r##"<text x="{px:.1}" y="{:.1}" text-anchor="middle" fill="nm:ink" font-size="11">{}</text>"##, py + 4.0, esc(t));
            }
        }
        if let (Some(r), Some(ra)) = (right, &rax) {
            for (i, l) in r.layers.iter().enumerate() {
                let g = r.layer_styles.get(i).is_some_and(|st| st.open_group(s));
                marks::draw(l, ra, s, &r.layer_color(i), &r.colormap, &r.layer_styles.get(i).cloned().unwrap_or_default(), r.clim);
                if g {
                    s.push_str("</g>");
                }
            }
            for (i, ser) in r.series.iter().enumerate() {
                let g = r.style(i).open_group(s);
                r.draw_series(s, ra, i, ser);
                if g {
                    s.push_str("</g>");
                }
            }
        }
        annot::draw_lines(self, &ax, s);
        if let (Some(r), Some(ra)) = (right, &rax) {
            annot::draw_lines(r, ra, s);
        }
        s.push_str("</g>");
        annot::draw_notes(self, &ax, s);
        if !self.axes_off {
            let _ = write!(s, r##"<rect x="{ml}" y="{mt}" width="{pw}" height="{ph}" fill="none" stroke="nm:frame"/>"##);
        }
        if let (Some(r), Some(ra)) = (right, &rax) {
            if !self.axes_off {
                let (rt, _, rl) = r.axis_ticks(false, ra.y0, ra.y1);
                for (t, l) in rt.iter().zip(&rl) {
                    let y = ra.fy(*t);
                    let _ = write!(s, r#"<line x1="{:.1}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="{rcol}"/>"#, ml + pw, ml + pw + 4.0);
                    tick_label(s, ml + pw + 7.0, y + 4.0, Anchor::Start, l, rcol);
                }
                let _ = write!(s, r#"<line x1="{x:.1}" y1="{mt}" x2="{x:.1}" y2="{:.1}" stroke="{rcol}"/>"#, mt + ph, x = ml + pw);
                let _ = write!(s, r#"<line x1="{ml}" y1="{mt}" x2="{ml}" y2="{:.1}" stroke="{lcol}"/>"#, mt + ph);
                if let Some(t) = r.axis_text(false) {
                    s.push_str(&svg_label(&t, &format!("translate({:.1} {:.1}) rotate(-90)", ml + pw + rr + 4.0, mt + ph / 2.0), 12.0, Anchor::Middle, rcol, ""));
                }
            }
        }
        if let Some(cb) = &cbar {
            let lab = if self.clabel.is_some() { 18.0 } else { 0.0 };
            // east: right of the plot (and of a right y axis); west: left of the y labels;
            // south: under the x label; north: between the title and the plot
            // the widest tick label; an inside lying bar starts half of it in from the plot's edge
            let tw = field::colorbar_ticks(cb, &self.cbar).iter().map(|t| crate::tex::visible_len(&t.1)).max().unwrap_or(0) as f64 * 6.8;
            let inset = (tw / 2.0 + 6.0).max(10.0);
            let (x, y, len) = match (self.cbar.loc, self.cbar.inside) {
                (CbarLoc::East, false) => (ml + pw + rr + 16.0, mt, ph),
                (CbarLoc::West, false) => (lab + 52.0, mt, ph),
                (CbarLoc::South, false) => (ml, mt + ph + 50.0, pw),
                (CbarLoc::North, false) => (ml, mt - 26.0, pw),
                // inside: 10 px from the edges of the plot area
                (CbarLoc::East, true) => (ml + pw - 24.0, mt + 10.0, ph - 20.0),
                (CbarLoc::West, true) => (ml + 10.0, mt + 10.0, ph - 20.0),
                (CbarLoc::South, true) => (ml + inset, mt + ph - 24.0, pw - 2.0 * inset),
                (CbarLoc::North, true) => (ml + inset, mt + 10.0, pw - 2.0 * inset),
            };
            // an inside bar has its ticks and label toward the middle: drawn as the opposite side
            let side = if self.cbar.inside { self.cbar.loc.opposite() } else { self.cbar.loc };
            let style = CbarStyle { loc: side, ..self.cbar.clone() };
            if self.cbar.inside {
                // a light panel under the bar and its text, as under an inside legend
                let labelled = self.clabel.is_some();
                let (x0, y0, x1, y1) = match self.cbar.loc {
                    CbarLoc::East => ((x - 10.0 - tw).min(if labelled { x - 58.0 } else { f64::MAX }), y - 6.0, x + 20.0, y + len + 6.0),
                    CbarLoc::West => (x - 6.0, y - 6.0, (x + 24.0 + tw).max(if labelled { x + 72.0 } else { 0.0 }), y + len + 6.0),
                    // the labels at the ends stand half out past the bar
                    CbarLoc::North => (x - inset + 4.0, y - 6.0, x + len + inset - 4.0, y + if labelled { 54.0 } else { 36.0 }),
                    CbarLoc::South => (x - inset + 4.0, y - if labelled { 38.0 } else { 22.0 }, x + len + inset - 4.0, y + 20.0),
                };
                let _ = write!(s, r##"<rect x="{x0:.1}" y="{y0:.1}" width="{:.1}" height="{:.1}" fill="nm:bg" fill-opacity="0.85" stroke="nm:grid" rx="3"/>"##, x1 - x0, y1 - y0);
            }
            field::colorbar(s, cb, x, y, len, id, &self.colormap, &style);
            if let Some(l) = &self.clabel {
                field::colorbar_label(s, l, x, y, len, side);
            }
        }
        // an outside legend goes to the right of a colorbar on the right
        let lpw = rr + if outside && cloc == Some(CbarLoc::East) { pw + croom(CbarLoc::East, 70.0) } else { pw };
        self.draw_legend_of(s, &entries, ml, mt, if outside { lpw } else { pw }, ph);
        self.draw_heading(s, ml + pw / 2.0, top + 24.0);
        if let Some(t) = self.axis_text(true).filter(|_| !self.axes_off) {
            s.push_str(&svg_label(&t, &format!("translate({:.1} {:.1})", ml + pw / 2.0, top + h - 12.0), 12.0, Anchor::Middle, "nm:ink", ""));
        }
        if let Some(t) = self.axis_text(false).filter(|_| !self.axes_off) {
            let col = if right.is_some() { lcol } else { "nm:ink" };
            s.push_str(&svg_label(&t, &format!("translate(16 {:.1}) rotate(-90)", mt + ph / 2.0), 12.0, Anchor::Middle, col, ""));
        }
        let kinds = self.geo.as_ref().map(geo::axis_kinds);
        interact::axes_marker(s, &ax, path, self.xtime, self.ytime, kinds);
    }

    /// The ticks of the x (or y) axis as drawn now: (value, label).
    pub fn tick_values(&self, is_x: bool) -> Vec<(f64, String)> {
        let ax = self.make_axes(0.0, 0.0, 100.0, 100.0);
        let (lo, hi, log) = if is_x { (ax.x0, ax.x1, self.xlog) } else { (ax.y0, ax.y1, self.ylog) };
        let (t, _, l) = self.axis_ticks(is_x, lo, hi);
        t.into_iter().map(|v| if log { 10f64.powf(v) } else { v }).zip(l).collect()
    }

    /// Tick positions (axis units), minor ticks and labels for the x (`is_x`) or y axis.
    fn axis_ticks(&self, is_x: bool, lo: f64, hi: f64) -> Ticks {
        let (custom, log) = if is_x { (&self.xticklabels, self.xlog) } else { (&self.yticklabels, self.ylog) };
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        if let Some(g) = &self.geo {
            let (t, l) = geo::ticks(g, is_x, lo, hi);
            return (t, Vec::new(), l);
        }
        if !custom.is_empty() {
            let inside: Vec<&(f64, String)> = custom.iter().filter(|(p, _)| *p >= lo - 1e-9 && *p <= hi + 1e-9).collect();
            let every = inside.len() / if is_x { 14 } else { 24 } + 1;
            let pick: Vec<&&(f64, String)> = inside.iter().step_by(every).collect();
            return (pick.iter().map(|p| p.0).collect(), Vec::new(), pick.iter().map(|p| p.1.clone()).collect());
        }
        if let Some(k) = if is_x { self.xtime } else { self.ytime } {
            let target = if is_x { 7 } else { 6 };
            let (t, l) = match k {
                crate::time::TimeKind::Datetime => crate::time::date_ticks(lo, hi, target),
                crate::time::TimeKind::Duration => crate::time::duration_ticks(lo, hi, target),
            };
            return (t, Vec::new(), l);
        }
        if log {
            let (a, b) = log_ticks(lo, hi);
            let l = a.iter().map(|&v| fmt_log_tick(v)).collect();
            (a, b, l)
        } else {
            let t = ticks(lo, hi, if is_x { 8 } else { 6 });
            let l = t.iter().map(|&v| fmt_tick(v)).collect();
            (t, Vec::new(), l)
        }
    }

    fn draw_series(&self, s: &mut String, ax: &Axes, i: usize, ser: &Series) {
        let col = self.series_color(i);
        let st = self.style(i);
        let width = st.width.unwrap_or(1.8);
        let pts: Vec<(f64, f64)> = ser
            .x
            .iter()
            .zip(&ser.y)
            .map(|(&a, &b)| (ax.sx(a), ax.sy(b)))
            .filter(|(a, b)| a.is_finite() && b.is_finite())
            .collect();
        let area = (ax.left, ax.top, ax.left + ax.pw, ax.top + ax.ph);
        if matches!(ser.kind, PlotKind::Line | PlotKind::Stairs | PlotKind::Area) {
            // long series are decimated to what the pixels can show (plot/decimate.rs)
            let marks = st.marker.map(|m| (m, decimate::markers(pts.clone(), area)));
            // a NaN breaks a line into pieces, as in MATLAB (an area stays one piece)
            let mut runs: Vec<Vec<(f64, f64)>> = vec![Vec::new()];
            for (&a, &b) in ser.x.iter().zip(&ser.y) {
                let (x, y) = (ax.sx(a), ax.sy(b));
                if x.is_finite() && y.is_finite() {
                    runs.last_mut().expect("a run").push((x, y));
                } else if ser.kind != PlotKind::Area && runs.last().is_some_and(|r| !r.is_empty()) {
                    runs.push(Vec::new());
                }
            }
            let runs: Vec<Vec<(f64, f64)>> = runs.into_iter().filter(|r| !r.is_empty()).map(|r| decimate::line(r, ax.left, ax.left + ax.pw)).collect();
            let mut d = String::new();
            for run in &runs {
                for (k, (x, y)) in run.iter().enumerate() {
                    if k == 0 {
                        let _ = write!(d, "M{x:.2},{y:.2}");
                    } else if ser.kind == PlotKind::Stairs {
                        let _ = write!(d, "H{x:.2}V{y:.2}");
                    } else {
                        let _ = write!(d, "L{x:.2},{y:.2}");
                    }
                }
            }
            let pts: Vec<(f64, f64)> = runs.concat();
            if ser.kind == PlotKind::Area && pts.len() > 1 {
                let base = ax.base();
                let _ = write!(
                    s,
                    r#"<path d="{d}L{:.2},{base:.2}L{:.2},{base:.2}Z" fill="{col}" fill-opacity="0.35" stroke="none"/>"#,
                    pts[pts.len() - 1].0,
                    pts[0].0
                );
            }
            let dash = st.dash.unwrap_or_default();
            if dash != Dash::None && !d.is_empty() {
                let _ = write!(
                    s,
                    r#"<path d="{d}" fill="none" stroke="{col}" stroke-width="{width}" stroke-linejoin="round"{}/>"#,
                    style::dash_attr(dash)
                );
            }
            if let Some((m, marks)) = marks {
                let r = st.marker_r(3.5);
                for (x, y) in marks {
                    style::marker_svg(s, m, x, y, r, &col);
                }
            }
            return;
        }
        let pts = if ser.kind == PlotKind::Bar { pts } else { decimate::markers(pts, area) };
        match ser.kind {
            PlotKind::Line | PlotKind::Stairs | PlotKind::Area => unreachable!("drawn above"),
            PlotKind::Scatter => match st.marker {
                None | Some(Marker::Circle) => {
                    let _ = write!(s, r#"<g fill="{col}" fill-opacity="0.75">"#);
                    let r = st.marker_r(3.0);
                    for (x, y) in pts {
                        let _ = write!(s, r#"<circle cx="{x:.1}" cy="{y:.1}" r="{r:.2}"/>"#);
                    }
                    s.push_str("</g>");
                }
                Some(m) => {
                    let r = st.marker_r(3.5);
                    for (x, y) in pts {
                        style::marker_svg(s, m, x, y, r, &col);
                    }
                }
            },
            PlotKind::Cross => {
                let r = st.marker_r(4.5);
                for (x, y) in pts {
                    let _ = write!(
                        s,
                        r#"<path d="M{:.2},{:.2}L{:.2},{:.2}M{:.2},{:.2}L{:.2},{:.2}" stroke="{col}" stroke-width="2"/>"#,
                        x - r, y - r, x + r, y + r, x - r, y + r, x + r, y - r
                    );
                }
            }
            PlotKind::Stem => {
                let base = ax.base();
                let _ = write!(s, r##"<line x1="{:.1}" y1="{base:.2}" x2="{:.1}" y2="{base:.2}" stroke="nm:faint"/>"##, ax.left, ax.left + ax.pw);
                let m = st.marker.unwrap_or(Marker::Circle);
                let r = st.marker_r(3.5);
                let stem_dash = match st.dash {
                    Some(Dash::None) => r#" stroke-opacity="0""#,
                    d => d.map_or("", style::dash_attr),
                };
                for (x, y) in pts {
                    let _ = write!(s, r#"<line x1="{x:.2}" y1="{base:.2}" x2="{x:.2}" y2="{y:.2}" stroke="{col}" stroke-width="{:.1}"{}/>"#, width * 0.8, stem_dash);
                    if m == Marker::Circle {
                        let _ = write!(s, r##"<circle cx="{x:.2}" cy="{y:.2}" r="{r:.2}" fill="nm:bg" stroke="{col}" stroke-width="1.6"/>"##);
                    } else {
                        style::marker_svg(s, m, x, y, r, &col);
                    }
                }
            }
            PlotKind::Bar => {
                // as wide as the spacing of the bars allows (one unit for bar(y); hours on a date axis)
                let bw = (ax.pw / (ax.x1 - ax.x0)) * 0.7 * bar_gap(std::slice::from_ref(ser));
                let base = ax.base();
                // "EdgeColor", "LineWidth" and "LineStyle" outline the bars
                let edge = match (st.edge.as_deref(), st.width) {
                    (Some("none"), _) => String::new(),
                    (None, None) if st.dash.is_none_or(|d| d == Dash::None) => String::new(),
                    (e, w) => format!(r#" stroke="{}" stroke-width="{}"{}"#, e.unwrap_or("nm:ink"), w.unwrap_or(1.0), st.dash.map_or("", style::dash_attr)),
                };
                let fill = if st.color.as_deref() == Some("none") { "none".to_string() } else { col.clone() };
                for (x, y) in pts {
                    let (top, hgt) = if y < base { (y, base - y) } else { (base, y - base) };
                    let _ = write!(s, r#"<rect x="{:.2}" y="{top:.2}" width="{bw:.2}" height="{hgt:.2}" fill="{fill}"{edge}/>"#, x - bw / 2.0);
                }
            }
        }
    }
}

/// The smallest step between neighbouring bars (x values) of the bar series in `series`; 1 when
/// there is none.
fn bar_gap(series: &[Series]) -> f64 {
    let mut xs: Vec<f64> = series.iter().filter(|s| s.kind == PlotKind::Bar).flat_map(|s| s.x.iter().copied()).filter(|v| v.is_finite()).collect();
    xs.sort_by(f64::total_cmp);
    let gap = xs.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.0).fold(f64::INFINITY, f64::min);
    if gap.is_finite() { gap } else { 1.0 }
}

/// A tick label with its baseline at (x, y): plain text as one element, TeX and math typeset.
pub(crate) fn tick_label(s: &mut String, x: f64, y: f64, anchor: Anchor, l: &str, fill: &str) {
    let (mode, typed) = crate::tex::interpreter_of(l);
    let l = if mode == crate::tex::Interp::None { typed } else { l };
    if mode == crate::tex::Interp::None || crate::tex::is_plain(l) {
        let a = match anchor {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        };
        let _ = write!(s, r##"<text x="{x:.1}" y="{y:.1}" text-anchor="{a}" fill="{fill}">{}</text>"##, esc(l));
    } else {
        s.push_str(&svg_label(l, &format!("translate({x:.1} {y:.1})"), 12.0, anchor, fill, ""));
    }
}

fn legend_width(entries: &[LegendEntry]) -> f64 {
    let chars = entries.iter().map(|e| crate::tex::visible_len(&e.label)).max().unwrap_or(0);
    34.0 + 6.8 * chars as f64
}

/// Escape text for SVG.
/// The figure drawn in a theme, not yet named.
fn theme_svg(f: &Figure, theme: Theme) -> String {
    theme.apply(f.render_svg())
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn header(s: &mut String, w: f64, h: f64) {
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="system-ui, sans-serif" font-size="12">"#
    );
    let _ = write!(s, r##"<rect width="100%" height="100%" fill="nm:bg"/>"##);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_of_a_span_below_rounding_end() {
        // 0.5 give or take one ulp: a step this small does not move 0.5, so counting must stop
        assert_eq!(ticks(0.49999999999999994, 0.5000000000000001, 5).len(), 1);
        assert_eq!(ticks(0.0, 1.0, 5), vec![0.0, 0.2, 0.4, 0.6000000000000001, 0.8, 1.0]);
    }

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
