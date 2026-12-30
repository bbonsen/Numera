//! Line handles: `h = plot(…)` gives one handle per line drawn, and `set(h(2), "Color", "r")`
//! or `get(h, "MarkerSize")` work on that line alone.
//!
//! A handle is a number, as in older MATLAB: the figure's number plus k/10000 (1.0001, 1.0002, …),
//! so `figure(h)` and `saveas(h, …)` still find the figure. The interpreter keeps what each one
//! points at (figure, subplot cell, line) and a fingerprint of the line's data, so that a handle to
//! a line that a later plot replaced is refused instead of changing another line.

use crate::containers::{CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Dash, Figure, Layer, Marker, Style, MARKER_SIZE, PALETTE};
use crate::plot_cmds::{colors_of, marker_size_of, str_of};
use crate::value::Value;
use std::rc::Rc;

/// What a handle points at inside its axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    /// `fig.series[i]` (plot, scatter, stem, …).
    Series(usize),
    /// `fig.layers[i]` (scatter with sizes, errorbar, …).
    Layer(usize),
    /// Curve `j` of the 3-D layer `fig.layers[i]` (plot3, scatter3).
    Curve(usize, usize),
}

#[derive(Clone, Debug)]
pub(crate) struct LineHandle {
    fig: usize,
    /// The subplot cell (0-based) when the figure is a grid of plots.
    cell: Option<usize>,
    target: Target,
    stamp: u64,
    /// The side of a plot with two y axes (`yyaxis`) the line is on: true for the right.
    side: Option<bool>,
}

/// The side of `axes` a line is on: the axes' own fields when that side is active, else the
/// other side that `yyaxis` keeps.
fn side_mut(axes: &mut Figure, side: Option<bool>) -> Option<&mut Figure> {
    match side {
        Some(right) if axes.right_active() != right => axes.yy.as_mut()?.other.as_deref_mut(),
        _ => Some(axes),
    }
}

/// The data a handle points at, as a fingerprint (None if it is not there).
fn stamp(axes: &Figure, t: Target) -> Option<u64> {
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
    let v: Vec<u64> = match t {
        Target::Series(i) => {
            let s = axes.series.get(i)?;
            [bits(&s.x), bits(&s.y)].concat()
        }
        Target::Layer(i) => vec![axes.layers.get(i)?.hash()],
        Target::Curve(i, j) => match axes.layers.get(i)? {
            Layer::Surface(sf) => {
                let c = sf.curves.get(j)?;
                [bits(&c.x), bits(&c.y), bits(&c.z)].concat()
            }
            _ => return None,
        },
    };
    Some(crate::plot::fnv(v.into_iter().chain([i_of(t) as u64])))
}

fn i_of(t: Target) -> usize {
    match t {
        Target::Series(i) => i,
        Target::Layer(i) => 1000 + i,
        Target::Curve(i, j) => 2000 + 100 * i + j,
    }
}

/// The figure number a handle value belongs to, if it looks like one (n + k/10000).
pub(crate) fn handle_figure(v: f64) -> Option<usize> {
    let n = v.floor();
    let k = ((v - n) * 1e4).round();
    (n >= 1.0 && (1.0..=9999.0).contains(&k) && ((v - n) * 1e4 - k).abs() < 1e-6).then_some(n as usize)
}

fn key_of(v: f64) -> Option<(usize, u32)> {
    let n = handle_figure(v)?;
    Some((n, ((v - n as f64) * 1e4).round() as u32))
}

impl Interpreter {
    /// After a plot command drew `added` (counts of series and layers it brought), give one
    /// handle per new line, as numbers.
    pub(crate) fn line_handles(&mut self, series: usize, layers: &[usize]) -> Value {
        let Some(n) = self.current_figure_number() else { return Value::Num(Matrix::zeros(1, 0)) };
        let Some(fig) = self.figures.iter().rev().find(|f| f.number == n && f.math.is_none()) else {
            return Value::Num(Matrix::zeros(1, 0));
        };
        let cell = match (self.plot_state.subplot, fig.grid_layout) {
            (Some((m, c, k)), Some(g)) if g == (m, c) => Some(k - 1),
            _ => None,
        };
        let axes = match cell {
            Some(k) => &fig.panels[k],
            None => fig,
        };
        let mut targets = Vec::new();
        let s0 = axes.series.len().saturating_sub(series);
        targets.extend((s0..axes.series.len()).map(Target::Series));
        let l0 = axes.layers.len().saturating_sub(layers.len());
        for (li, &curves) in (l0..axes.layers.len()).zip(layers) {
            if matches!(axes.layers[li], Layer::Surface(_)) {
                targets.extend((0..curves).map(|j| Target::Curve(li, j)));
            } else {
                targets.push(Target::Layer(li));
            }
        }
        let side = axes.yy.as_ref().map(|y| y.right);
        let made: Vec<LineHandle> = targets.into_iter().filter_map(|t| Some(LineHandle { fig: n, cell, target: t, stamp: stamp(axes, t)?, side })).collect();
        let st = &mut self.plot_state;
        let mut out = Vec::with_capacity(made.len());
        for h in made {
            st.next_handle = st.next_handle % 9999 + 1;
            st.handles.insert((n, st.next_handle), h);
            out.push(n as f64 + st.next_handle as f64 / 1e4);
        }
        Value::Num(Matrix::row_vec(out))
    }

    /// The line handles in `v`, if every element is one.
    pub(crate) fn handles_in(&self, v: &Value) -> Option<Vec<LineHandle>> {
        let Value::Num(m) = v else { return None };
        if m.data.is_empty() {
            return None;
        }
        m.data.iter().map(|&x| key_of(x).and_then(|k| self.plot_state.handles.get(&k).cloned())).collect()
    }

    /// The axes a handle's line is in, read only: with two y axes a view of the line's side,
    /// with its colours.
    fn axes_of(&self, h: &LineHandle) -> Result<std::borrow::Cow<'_, Figure>> {
        let fig = self
            .figures
            .iter()
            .rev()
            .chain(self.plot_state.shown_figures())
            .find(|f| f.number == h.fig && f.math.is_none())
            .ok_or_else(|| Error::msg(format!("figure {} of this line is closed", h.fig)))?;
        let axes = match h.cell {
            Some(k) => fig.panels.get(k).ok_or_else(gone)?,
            None => fig,
        };
        let axes = match (h.side, axes.side_views()) {
            (Some(right), Some((l, r))) if axes.right_active() != right => std::borrow::Cow::Owned(if right { r } else { l }),
            _ => std::borrow::Cow::Borrowed(axes),
        };
        if stamp(&axes, h.target) != Some(h.stamp) {
            return Err(gone());
        }
        Ok(axes)
    }
}

fn gone() -> Error {
    Error::msg("this line is no longer in its figure (a later plot replaced it)").hint("plot again and use the new handles")
}

const LINE_PROPS: &str = "Color, LineWidth, LineStyle, Marker, MarkerSize, DisplayName";
const LINE_KEYS: &[&str] = &["color", "linewidth", "linestyle", "marker", "markersize", "displayname"];

/// `set(h, "Color", "r", "MarkerSize", 8, …)` on line handles.
pub(crate) fn set(it: &mut Interpreter, hs: Vec<LineHandle>, pairs: &[Value]) -> Result<()> {
    if pairs.is_empty() || pairs.len() % 2 == 1 {
        return Err(Error::msg("set takes the handles, then property/value pairs").hint("e.g. set(h(2), \"MarkerSize\", 8, \"Color\", \"r\")"));
    }
    for h in &hs {
        it.axes_of(h)?;
    }
    for h in hs {
        if it.current_figure_number() != Some(h.fig) && !it.bring_to_front(h.fig) {
            return Err(gone());
        }
        // as set(f, …): the line's figure becomes the current one
        it.plot_state.selected = Some(h.fig);
        let fig = it.figures.iter_mut().rev().find(|f| f.number == h.fig && f.math.is_none()).ok_or_else(gone)?;
        let axes = match h.cell {
            Some(k) => &mut fig.panels[k],
            None => fig,
        };
        for kv in pairs.chunks(2) {
            let key = str_of(&kv[0], "the property name")?.to_lowercase();
            if LINE_KEYS.contains(&key.as_str()) {
                let line_axes = side_mut(axes, h.side).ok_or_else(gone)?;
                let (st, label) = parts_mut(line_axes, h.target).ok_or_else(gone)?;
                set_prop(st, label, &key, &kv[1])?;
            } else if key == "legend" || key == "size" || !crate::plot_cmds::apply_option(axes, &key, &kv[1])? {
                // the plot's own properties (XLim, Title, …) go to the plot the line is in
                return Err(Error::msg(format!("a line has no property \"{key}\"")).hint(format!("line properties: {LINE_PROPS}; plot properties such as XLim and Title change the line's plot")));
            }
        }
    }
    Ok(())
}

fn parts_mut(axes: &mut Figure, t: Target) -> Option<(&mut Style, &mut Option<String>)> {
    match t {
        Target::Series(i) => {
            axes.styles.resize(axes.series.len(), Style::default());
            Some((&mut axes.styles[i], &mut axes.series.get_mut(i)?.label))
        }
        Target::Layer(i) => {
            axes.layer_styles.resize(axes.layers.len(), Style::default());
            let label = match axes.layers.get_mut(i)? {
                Layer::Hist(h) => &mut h.label,
                Layer::ErrorBar(e) => &mut e.label,
                Layer::Quiver(q) => &mut q.label,
                Layer::Bubbles(b) => &mut b.label,
                Layer::Polygons(p) => &mut p.label,
                _ => return None,
            };
            Some((&mut axes.layer_styles[i], label))
        }
        Target::Curve(i, j) => match axes.layers.get_mut(i)? {
            Layer::Surface(sf) => {
                let c = sf.curves.get_mut(j)?;
                Some((&mut c.style, &mut c.label))
            }
            _ => None,
        },
    }
}

fn set_prop(st: &mut Style, label: &mut Option<String>, key: &str, val: &Value) -> Result<()> {
    match key {
        "color" => {
            let (c, a) = colors_of(val)?.into_iter().next().ok_or_else(|| Error::msg("give a colour"))?;
            st.color = Some(c);
            if a.is_some() {
                st.opacity = a;
            }
        }
        "linewidth" => {
            let w = val.as_scalar()?;
            if w.is_nan() || w <= 0.0 {
                return Err(Error::msg("the line width must be above 0"));
            }
            st.width = Some(w.clamp(0.1, 20.0));
        }
        "linestyle" => {
            let s = str_of(val, "the line style")?;
            st.dash = Some(crate::plot::parse_dash(&s).ok_or_else(|| Error::msg(format!("unknown line style \"{s}\"")).hint("use \"-\", \"--\", \":\", \"-.\" or \"none\""))?);
        }
        "marker" => {
            let s = str_of(val, "the marker")?;
            st.marker = if s.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(Marker::parse(&s).ok_or_else(|| Error::msg(format!("unknown marker \"{s}\"")).hint("use o, s, d, +, x, *, ^, v or ."))?)
            };
        }
        "markersize" => st.marker_size = Some(marker_size_of(val)?),
        "displayname" => *label = Some(str_of(val, "the display name")?),
        _ => return Err(Error::msg(format!("a line has no property \"{key}\"")).hint(format!("line properties: {LINE_PROPS}"))),
    }
    Ok(())
}

/// `get(h)` (all properties as a struct) or `get(h, "Color")`; several handles give a cell
/// column, one value per line.
pub(crate) fn get(it: &Interpreter, hs: &[LineHandle], prop: Option<&str>) -> Result<Value> {
    let mut out = Vec::with_capacity(hs.len());
    for h in hs {
        let axes = it.axes_of(h)?;
        let fields = props(&axes, h.target);
        out.push(match prop {
            None => Value::Struct(Rc::new(StructArray::scalar(fields))),
            Some(p) => fields
                .into_iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(p))
                .map(|(_, v)| v)
                .ok_or_else(|| Error::msg(format!("a line has no property \"{p}\"")).hint(format!("line properties: {LINE_PROPS}, XData, YData, ZData, Type")))?,
        });
    }
    Ok(if out.len() == 1 { out.pop().expect("one value") } else { Value::Cell(Rc::new(CellArray::new(out.len(), 1, out))) })
}

fn rgb(hex: &str) -> Value {
    let h = hex.trim_start_matches('#');
    let c = |k: usize| u8::from_str_radix(h.get(k..k + 2).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0;
    Value::Num(Matrix::row_vec(vec![c(0), c(2), c(4)]))
}

fn marker_name(m: Option<Marker>) -> &'static str {
    match m {
        None => "none",
        Some(Marker::Circle) => "o",
        Some(Marker::Square) => "s",
        Some(Marker::Diamond) => "d",
        Some(Marker::Plus) => "+",
        Some(Marker::Cross) => "x",
        Some(Marker::Star) => "*",
        Some(Marker::TriUp) => "^",
        Some(Marker::TriDown) => "v",
        Some(Marker::Point) => ".",
    }
}

fn dash_name(d: Option<Dash>, line: bool) -> &'static str {
    match d.unwrap_or(if line { Dash::Solid } else { Dash::None }) {
        Dash::Solid => "-",
        Dash::Dashed => "--",
        Dash::Dotted => ":",
        Dash::DashDot => "-.",
        Dash::None => "none",
    }
}

fn props(axes: &Figure, t: Target) -> Vec<(String, Value)> {
    let row = |v: &[f64]| Value::Num(Matrix::row_vec(v.to_vec()));
    let (kind, color, st, label, x, y, z, line) = match t {
        Target::Series(i) => {
            let s = &axes.series[i];
            let line = !matches!(s.kind, crate::plot::PlotKind::Scatter);
            ("line", axes.series_color(i), axes.style(i), s.label.clone(), row(&s.x), row(&s.y), None, line)
        }
        Target::Layer(i) => {
            let (x, y, label) = match &axes.layers[i] {
                Layer::Bubbles(b) => (row(&b.x), row(&b.y), b.label.clone()),
                Layer::ErrorBar(e) => (row(&e.x), row(&e.y), e.label.clone()),
                Layer::Quiver(q) => (row(&q.x), row(&q.y), q.label.clone()),
                _ => (row(&[]), row(&[]), None),
            };
            let kind = if matches!(axes.layers[i], Layer::Bubbles(_)) { "scatter" } else { "line" };
            (kind, axes.layer_color(i), axes.layer_styles.get(i).cloned().unwrap_or_default(), label, x, y, None, kind == "line")
        }
        Target::Curve(i, j) => {
            let Layer::Surface(sf) = &axes.layers[i] else { return vec![] };
            let c = &sf.curves[j];
            let color = c.style.color.clone().unwrap_or_else(|| PALETTE[j % PALETTE.len()].to_string());
            (if c.line { "line" } else { "scatter" }, color, c.style.clone(), c.label.clone(), row(&c.x), row(&c.y), Some(row(&c.z)), c.line)
        }
    };
    let color = if color.starts_with('#') { rgb(&color) } else { Value::Str(color) };
    let mut f = vec![
        ("Type".to_string(), Value::Str(kind.into())),
        ("Color".to_string(), color),
        ("LineWidth".to_string(), Value::scalar(st.width.unwrap_or(1.8))),
        ("LineStyle".to_string(), Value::Str(dash_name(st.dash, line).into())),
        ("Marker".to_string(), Value::Str(marker_name(st.marker.or(if line { None } else { Some(Marker::Circle) })).into())),
        ("MarkerSize".to_string(), Value::scalar(st.marker_size.unwrap_or(MARKER_SIZE))),
        ("DisplayName".to_string(), Value::Str(label.unwrap_or_default())),
        ("XData".to_string(), x),
        ("YData".to_string(), y),
    ];
    if let Some(z) = z {
        f.push(("ZData".to_string(), z));
    }
    f
}
