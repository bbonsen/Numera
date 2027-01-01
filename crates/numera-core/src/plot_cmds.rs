//! Plot builtins and the figure state they share (`hold`, `subplot`, figure size).
//!
//! Every plot command builds a [`Figure`] and hands it to [`Interpreter::push_figure`],
//! which starts a new figure, adds to the current one (`hold on`), or fills a cell of
//! a `subplot` grid. Commands such as `title`, `xlim` or `legend` change the current
//! figure afterwards.

use crate::data::{Column, Table};
use crate::time::TimeKind;
use crate::units::Unit;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{
    parse_color, parse_linespec, Boxes, Curve3, ErrorBar, Field, FieldKind, Figure, Hist, Layer, LegendLoc, Marker, Pie, PlotKind, Quiver, Series,
    Style, Surface,
};
use crate::plot::export::{self, ImageFormat};
use crate::value::Value;

/// How many shown figures can still be changed or saved by later code.
const KEEP_SHOWN: usize = 20;

#[derive(Debug, Default)]
pub struct PlotState {
    pub hold: bool,
    /// `subplot(m, n, k)`: the grid and the active cell (1-based).
    pub subplot: Option<(usize, usize, usize)>,
    /// Size for new figures, from `figure(w, h)`.
    pub size: Option<(f64, f64)>,
    /// `figures.len()` right after the last plot command; the last figure is "current"
    /// (and `hold on` adds to it) only while this still matches.
    live: usize,
    /// The highest figure number given out; new figures count on from it (`close all` starts again at 1).
    last_number: usize,
    /// How many plots were made; tells whether a command plotted something.
    pub(crate) plots: usize,
    /// Plots already taken away for display, oldest first, and the number of the current
    /// one: `title`, `xlim`… in a later cell or console line change it and show it again.
    shown: std::collections::VecDeque<Figure>,
    current: Option<usize>,
    /// The figure chosen with `figure(n)` / `figure` / `clf`, as in MATLAB: plots draw into it,
    /// replacing what it shows (or adding to it under `hold on`), until another `figure` or
    /// `close`. Without it every plot makes a figure of its own.
    pub(crate) selected: Option<usize>,
    /// The last formula made by `show()` and already taken for display: with no plot,
    /// `saveas(gcf, …)` in a later cell or console line saves it.
    last_formula: Option<Figure>,
    /// Line handles given out by `h = plot(…)`, by (figure, k) of the value n + k/10000.
    pub(crate) handles: std::collections::HashMap<(usize, u32), crate::plot_handles::LineHandle>,
    pub(crate) next_handle: u32,
}

impl PlotState {
    /// The figures already shown that later code can still change, newest first.
    pub(crate) fn shown_figures(&self) -> impl Iterator<Item = &Figure> {
        self.shown.iter().rev()
    }
}

/// Is this a figure nothing was drawn into yet (`figure(2)` alone)? It is kept, but not shown.
fn untouched(f: &Figure) -> bool {
    f.is_blank() && f.xlabel.is_none() && f.ylabel.is_none()
}

impl Interpreter {
    fn figure_is_live(&self) -> bool {
        self.plot_state.live > 0 && self.plot_state.live == self.figures.len()
    }

    /// Under `hold on`, data with a unit must be of the kind its axis already shows (a speed
    /// on a speed axis, in any unit); `merge` converts it.
    pub(crate) fn check_hold_units(&self, fig: &Figure) -> Result<()> {
        if !self.plot_state.hold || !self.figure_is_live() {
            return Ok(());
        }
        let Some(mut target) = self.figures.last() else { return Ok(()) };
        if let Some((m, n, k)) = self.plot_state.subplot {
            match target.panels.get(k - 1).filter(|_| target.grid_layout == Some((m, n))) {
                Some(cell) => target = cell,
                None => return Ok(()),
            }
        }
        for (have, new, axis) in [(&target.xunit, &fig.xunit, "x"), (&target.yunit, &fig.yunit, "y")] {
            if let (Some(a), Some(b)) = (have, new) {
                if a.dims() != b.dims() {
                    return Err(Error::msg(format!("the {axis} axis shows {}; cannot add {} to it under hold on", crate::units::what(a), crate::units::what(b)))
                        .hint("plot them in another figure or subplot, or hold off first"));
                }
            }
        }
        Ok(())
    }

    /// Add a figure made by a plot command, honouring `figure(n)`, `hold` and `subplot`.
    pub fn push_figure(&mut self, mut fig: Figure) {
        self.plot_state.plots += 1;
        if let Some(n) = self.plot_state.selected {
            if self.bring_to_front(n) {
                self.draw_into_current(fig);
                return;
            }
            self.plot_state.selected = None;
        }
        if self.interactive && self.figures.is_empty() {
            // typed line by line, `hold` and `subplot` go on with the plot shown before
            let goes_on = self.shown_figure().is_some_and(|f| match self.plot_state.subplot {
                Some((m, n, _)) => f.grid_layout == Some((m, n)),
                None => self.plot_state.hold && f.can_merge(&fig),
            });
            if goes_on {
                self.reopen_shown();
            }
        }
        let live = self.figure_is_live();
        let hold = self.plot_state.hold;
        // after yyaxis, plots go to the active side of the figure (in its place without hold)
        if live && self.plot_state.subplot.is_none() && self.figures.last().is_some_and(|f| f.yy.is_some() && f.can_merge(&fig)) {
            let target = self.figures.last_mut().expect("live figure");
            if !hold {
                target.clear_side();
            }
            target.merge(fig);
            self.plot_state.live = self.figures.len();
            return;
        }
        if let Some((m, n, _)) = self.plot_state.subplot {
            let reuse = live && self.figures.last().is_some_and(|f| f.grid_layout == Some((m, n)));
            if !reuse {
                let cont = Figure { grid_layout: Some((m, n)), panels: vec![Figure::default(); m * n], size: self.plot_state.size, ..Default::default() };
                self.add_numbered(cont);
            }
            self.plot_state.live = self.figures.len();
            self.draw_into_current(fig);
            return;
        } else if hold && live && self.figures.last().is_some_and(|f| f.can_merge(&fig)) {
            self.figures.last_mut().expect("live figure").merge(fig);
        } else {
            if fig.size.is_none() {
                fig.size = self.plot_state.size;
            }
            self.add_numbered(fig);
        }
        self.plot_state.live = self.figures.len();
    }

    /// Draw `fig` into the current figure (the last of `figures`): into the active
    /// `subplot` cell, on top of what is there under `hold on`, or in its place.
    fn draw_into_current(&mut self, mut fig: Figure) {
        let hold = self.plot_state.hold;
        let subplot = self.plot_state.subplot;
        let size = self.plot_state.size;
        let target = self.figures.last_mut().expect("a current figure");
        if let Some((m, n, k)) = subplot {
            if target.grid_layout != Some((m, n)) {
                *target = Figure {
                    number: target.number,
                    name: target.name.take(),
                    annotations: std::mem::take(&mut target.annotations),
                    size: target.size.or(size),
                    grid_layout: Some((m, n)),
                    panels: vec![Figure::default(); m * n],
                    ..Default::default()
                };
            }
            let cell = &mut target.panels[k - 1];
            fig.size = None;
            if cell.yy.is_some() && cell.can_merge(&fig) {
                if !hold {
                    cell.clear_side();
                }
                cell.merge(fig);
            } else if hold && !cell.is_blank() && cell.can_merge(&fig) {
                cell.merge(fig);
            } else {
                *cell = fig;
            }
        } else if target.yy.is_some() && target.can_merge(&fig) {
            if !hold {
                target.clear_side();
            }
            target.merge(fig);
        } else if hold && !untouched(target) && target.can_merge(&fig) {
            target.merge(fig);
        } else {
            // a new plot replaces what the figure showed; the window (number, name, size) and its annotations stay
            fig.annotations = std::mem::take(&mut target.annotations);
            fig.number = target.number;
            fig.name = target.name.take();
            fig.size = fig.size.or(target.size).or(size);
            *target = fig;
        }
        self.plot_state.live = self.figures.len();
        self.plot_state.current = self.figures.last().map(|f| f.number);
    }

    /// Show a typeset formula (LaTeX math, or text with `$…$`).
    pub(crate) fn push_formula(&mut self, src: String) {
        self.add_numbered(Figure { math: Some(src), ..Default::default() });
    }

    fn add_numbered(&mut self, mut fig: Figure) {
        fig.number = self.next_figure_number();
        self.plot_state.last_number = fig.number;
        self.figures.push(fig);
    }

    /// The number a new figure gets: one past the highest given out, skipping any in use.
    fn next_figure_number(&self) -> usize {
        let mut n = self.plot_state.last_number + 1;
        while self.has_figure(n) {
            n += 1;
        }
        n
    }

    fn has_figure(&self, n: usize) -> bool {
        self.figures.iter().chain(&self.plot_state.shown).any(|f| f.number == n && f.math.is_none())
    }

    /// Start afresh: the next plot makes a new figure.
    fn reset_current_figure(&mut self) {
        self.plot_state.live = 0;
        self.plot_state.current = None;
    }

    /// Take the figures made or changed since the last call, for display. A figure that was
    /// shown before and then changed comes back with the same `number`. Figures nothing was
    /// drawn into yet (`figure(2)` alone) are kept for later but not shown.
    pub fn take_figures(&mut self) -> Vec<Figure> {
        let mut figs = std::mem::take(&mut self.figures);
        let st = &mut self.plot_state;
        if st.selected.is_some() {
            st.current = st.selected;
        } else if let Some(last) = figs.iter().rev().find(|f| f.math.is_none()) {
            // `live` is 0 if `figure()` came after the last plot
            st.current = (st.live > 0).then_some(last.number);
        }
        st.live = 0;
        figs.sort_by_key(|f| f.number);
        st.shown.extend(figs.iter().filter(|f| f.math.is_none()).cloned());
        if let Some(f) = figs.iter().rev().find(|f| f.math.is_some()) {
            st.last_formula = Some(f.clone());
        }
        while st.shown.len() > KEEP_SHOWN {
            // the selected figure stays, however old
            let Some(i) = st.shown.iter().position(|f| Some(f.number) != st.selected) else { break };
            st.shown.remove(i);
        }
        figs.retain(|f| !untouched(f));
        figs
    }

    /// The current figure, if it was already taken away for display.
    fn shown_figure(&self) -> Option<&Figure> {
        let n = self.plot_state.current?;
        self.plot_state.shown.iter().find(|f| f.number == n)
    }

    /// Bring the shown current figure back, to change it and show it again.
    fn reopen_shown(&mut self) -> bool {
        match self.plot_state.current {
            Some(n) => self.bring_to_front(n),
            None => false,
        }
    }

    /// Make figure `n` the last of `figures` (taking it back from the shown ones if need be),
    /// so that changes go to it. False if there is no figure `n`.
    pub(crate) fn bring_to_front(&mut self, n: usize) -> bool {
        let st = &mut self.plot_state;
        let f = if let Some(i) = self.figures.iter().position(|f| f.number == n && f.math.is_none()) {
            self.figures.remove(i)
        } else if let Some(f) = st.shown.iter().position(|f| f.number == n).and_then(|i| st.shown.remove(i)) {
            f
        } else {
            return false;
        };
        self.figures.push(f);
        st.live = self.figures.len();
        st.current = Some(n);
        true
    }

    /// The number of the current figure (`gcf`), if there is one.
    pub(crate) fn current_figure_number(&self) -> Option<usize> {
        if let Some(n) = self.plot_state.selected {
            return Some(n);
        }
        self.figures.iter().rev().find(|f| f.math.is_none()).or_else(|| self.shown_figure()).map(|f| f.number)
    }

    /// The figure `gcf` and `saveas` mean: the current plot, or with no plot the last formula
    /// made by `show()`, so that `show(…); saveas(gcf, "f.png")` saves the formula.
    fn current_figure_or_formula(&self) -> Option<usize> {
        self.current_figure_number()
            .or_else(|| self.figures.iter().rev().find(|f| f.math.is_some()).or(self.plot_state.last_formula.as_ref()).map(|f| f.number))
    }

    /// `figure(n)`: make figure `n` current, creating it (empty) if there is none; `figure`
    /// (`n` None) creates the next free number. Later plots draw into it. Returns its number.
    fn select_figure(&mut self, n: Option<usize>) -> usize {
        let st = &mut self.plot_state;
        st.subplot = None;
        let n = match n {
            Some(n) if self.bring_to_front(n) => n,
            n => {
                let n = n.unwrap_or_else(|| self.next_figure_number());
                let st = &mut self.plot_state;
                st.hold = false; // a new figure has new axes
                st.last_number = st.last_number.max(n);
                self.figures.push(Figure { number: n, size: st.size, ..Default::default() });
                st.live = self.figures.len();
                st.current = Some(n);
                n
            }
        };
        self.plot_state.selected = Some(n);
        n
    }

    /// `gcf`: the current figure, made (empty) if there is none yet, as in MATLAB.
    fn current_or_new_figure(&mut self) -> usize {
        match self.current_figure_number() {
            Some(n) => n,
            None => self.select_figure(None),
        }
    }

    /// `close(n)`; false if there is no figure `n`.
    fn close_figure(&mut self, n: usize) -> bool {
        let before = self.figures.len() + self.plot_state.shown.len();
        self.figures.retain(|f| f.number != n || f.math.is_some());
        self.plot_state.shown.retain(|f| f.number != n);
        let st = &mut self.plot_state;
        if st.selected == Some(n) {
            st.selected = None;
            st.hold = false;
            st.subplot = None;
        }
        if st.current == Some(n) {
            st.current = None;
            st.live = 0;
        }
        if st.live > self.figures.len() {
            st.live = 0;
        }
        self.renumber_after_close();
        before != self.figures.len() + self.plot_state.shown.len()
    }

    /// `close all`.
    fn close_all_figures(&mut self) {
        self.figures.retain(|f| f.math.is_some());
        let st = &mut self.plot_state;
        st.shown.clear();
        st.last_formula = None;
        st.selected = None;
        st.current = None;
        st.live = 0;
        st.hold = false;
        st.subplot = None;
        self.renumber_after_close();
    }

    /// After a close the numbering goes on from the highest figure left, so that
    /// `close all; figure` is figure 1 again, as in MATLAB.
    fn renumber_after_close(&mut self) {
        let max = self.figures.iter().chain(&self.plot_state.shown).map(|f| f.number).max();
        self.plot_state.last_number = max.unwrap_or(0);
    }

    /// The whole current figure, not its subplot cell (`sgtitle`).
    pub(crate) fn current_figure(&mut self) -> Result<&mut Figure> {
        self.current_axes()?;
        let i = self.figures.iter().rposition(|f| f.math.is_none()).expect("a figure");
        Ok(&mut self.figures[i])
    }

    /// The figure (or subplot cell) that `title`, `xlim`, `legend`… change.
    pub(crate) fn current_axes(&mut self) -> Result<&mut Figure> {
        if let Some(n) = self.plot_state.selected {
            if !self.bring_to_front(n) {
                self.plot_state.selected = None;
            }
        }
        if self.figures.iter().all(|f| f.math.is_some()) && !self.reopen_shown() {
            return Err(Error::msg("there is no figure to change yet").hint("make a plot first, e.g. plot(x, y), or figure(n)"));
        }
        let cell = self.plot_state.subplot.filter(|_| self.figure_is_live());
        let i = self.figures.iter().rposition(|f| f.math.is_none()).expect("a figure");
        let f = &mut self.figures[i];
        match cell {
            Some((m, n, k)) if f.grid_layout == Some((m, n)) => Ok(&mut f.panels[k - 1]),
            _ => Ok(f),
        }
    }
}

// ---------------------------------------------------------------- argument helpers

/// A `"MarkerSize"` value: points, above 0 and at most 100.
pub(crate) fn marker_size_of(val: &Value) -> Result<f64> {
    let m = val.as_scalar().map_err(|_| Error::msg("the marker size is a number of points, e.g. 10 (the default is 6)"))?;
    if !(m > 0.0 && m <= 100.0) {
        return Err(Error::msg(format!("the marker size must be between 0 and 100 points, got {}", crate::value::fmt_num(m))));
    }
    Ok(m)
}

/// Add the figure of a plot command; with an output, give one handle per line it drew.
fn push_lines(it: &mut Interpreter, fig: Figure, nargout: usize) -> Result<Vec<Value>> {
    let series = fig.series.len();
    let layers: Vec<usize> = fig.layers.iter().map(|l| if let Layer::Surface(s) = l { s.curves.len() } else { 1 }).collect();
    it.check_hold_units(&fig)?;
    it.push_figure(fig);
    Ok(if nargout > 0 { vec![it.line_handles(series, &layers)] } else { vec![] })
}

pub(crate) fn str_of(v: &Value, what: &str) -> Result<String> {
    match v {
        Value::Str(s) => Ok(s.clone()),
        other => Err(Error::msg(format!("{what} must be a string, got a {}", other.type_name()))),
    }
}

/// Limits given as a quantity, in the unit of the axis (`xlim([0 2] * unit("h"))` on an axis
/// in minutes).
fn in_axis_unit(v: &Value, unit: &Option<Unit>, axis: &str) -> Result<Value> {
    match (v, unit) {
        (Value::Quantity(q), Some(u)) => Ok(Value::Num(q.in_unit(u)?)),
        (Value::Quantity(q), None) => Err(Error::msg(format!("the {axis} axis has no unit; give its limits as plain numbers, not {}", crate::units::what(&q.unit)))),
        (v, _) => Ok(v.clone()),
    }
}

/// Limits `[lo hi]` for `xlim`, `ylim`, `zlim` (and their options); `"auto"` gives None.
fn limits_of(v: &Value, name: &str) -> Result<Option<(f64, f64)>> {
    if let Value::Str(s) | Value::Char(s) = v {
        return match s.to_lowercase().as_str() {
            "auto" | "tight" => Ok(None),
            _ => Err(Error::msg(format!("{name} takes [lo hi] or \"auto\", got \"{s}\""))),
        };
    }
    let (lo, hi) = pair(v, name)?;
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
        return Err(Error::msg(format!("{name} needs finite lo < hi, got [{} {}]", crate::value::fmt_num(lo), crate::value::fmt_num(hi))));
    }
    Ok(Some((lo, hi)))
}

fn pair(v: &Value, what: &str) -> Result<(f64, f64)> {
    let m = v.to_matrix()?;
    if m.numel() != 2 {
        return Err(Error::msg(format!("{what} needs two numbers, e.g. [0 10]")));
    }
    Ok((m.data[0], m.data[1]))
}

/// Split a comma-separated label list, keeping commas inside `$…$` math.
fn labels(s: &str) -> Vec<String> {
    crate::tex::split_outside_math(s, ',').into_iter().map(|l| l.trim().to_string()).collect()
}

const OPTION_KEYS: &[&str] = &[
    "title", "xlabel", "ylabel", "zlabel", "legend", "grid", "location", "legendlocation", "xlim", "ylim", "zlim", "axis", "size", "color", "linestyle", "marker", "markersize",
    "linewidth", "xscale", "yscale", "bins", "normalization", "labels", "levels", "view", "scale", "colormap", "bandwidth", "displayname", "theme", "clim",
    "colorbarlabel",
];

fn parse_theme(v: &Value) -> Result<crate::plot::Theme> {
    let s = str_of(v, "the theme")?;
    crate::plot::Theme::parse(&s).ok_or_else(|| Error::msg(format!("unknown theme \"{s}\"")).hint("use \"light\" or \"dark\""))
}

/// Colours from a `"Color"` value: a name, letter or hex code, a string array (one per
/// series), or an `[r g b]` / `[r g b a]` row or an N×3 / N×4 matrix with components in
/// 0–1 (or 0–255). Each comes with its opacity, if given.
pub(crate) fn colors_of(val: &Value) -> Result<Vec<(String, Option<f64>)>> {
    let hint = "use a name such as \"red\", a letter such as \"r\", a hex code such as \"#1f77b4\", or [r g b] with values from 0 to 1";
    let named = |s: &str| parse_color(s).map(|c| (c, None)).ok_or_else(|| Error::msg(format!("unknown color \"{s}\"")).hint(hint));
    match val {
        Value::Str(s) | Value::Char(s) => Ok(vec![named(s)?]),
        Value::Strs(a) => a.data.iter().map(|s| named(s)).collect(),
        v => {
            let m = v.to_matrix().map_err(|_| Error::msg(format!("a color cannot be a {}", v.type_name())).hint(hint))?;
            let (rows, cols) = if m.rows == 1 || m.cols == 1 { (1, m.numel()) } else { (m.rows, m.cols) };
            if !matches!(cols, 3 | 4) || rows == 0 {
                return Err(Error::msg(format!("a color needs 3 numbers [r g b] (or 4 with opacity), got {}×{}", m.rows, m.cols)).hint(hint));
            }
            let get = |r: usize, c: usize| if m.rows == 1 || m.cols == 1 { m.data[c] } else { m.get(r, c) };
            let scale = if (0..rows).any(|r| (0..3).any(|c| get(r, c) > 1.0)) { 255.0 } else { 1.0 };
            (0..rows)
                .map(|r| {
                    let comp: Vec<f64> = (0..3).map(|c| get(r, c) / scale).collect();
                    if comp.iter().any(|x| !(0.0..=1.0).contains(x)) {
                        return Err(Error::msg("color components must be between 0 and 1 (or 0 and 255)").hint(hint));
                    }
                    let hex = format!("#{:02x}{:02x}{:02x}", (comp[0] * 255.0).round() as u8, (comp[1] * 255.0).round() as u8, (comp[2] * 255.0).round() as u8);
                    let alpha = (cols == 4).then(|| get(r, 3).clamp(0.0, 1.0));
                    Ok((hex, alpha))
                })
                .collect()
        }
    }
}

/// Give the series, then the layers, of a plot call their colours, cycling through the list.
fn set_colors(fig: &mut Figure, colors: &[(String, Option<f64>)]) {
    if colors.is_empty() {
        return;
    }
    let n = fig.series.len();
    fig.styles.resize(n, Style::default());
    fig.layer_styles.resize(fig.layers.len(), Style::default());
    let curves = fig.layers.iter_mut().flat_map(|l| match l {
        Layer::Surface(sf) => sf.curves.iter_mut().map(|c| &mut c.style).collect(),
        _ => vec![],
    });
    for (k, st) in fig.styles.iter_mut().chain(fig.layer_styles.iter_mut()).chain(curves).enumerate() {
        let (c, a) = &colors[k % colors.len()];
        st.color = Some(c.clone());
        if a.is_some() {
            st.opacity = *a;
        }
    }
}

pub(crate) fn is_option_key(s: &str) -> bool {
    OPTION_KEYS.contains(&s.to_lowercase().as_str())
}

fn parse_colormap(v: &Value) -> Result<crate::plot::Colormap> {
    if let Value::Num(m) = v {
        return crate::imaging::colormap_of(m);
    }
    let s = str_of(v, "the colormap")?;
    crate::plot::Colormap::parse(&s).ok_or_else(|| {
        Error::msg(format!("unknown colormap \"{s}\"")).hint(format!("use one of {}; add _r to reverse it, e.g. \"gray_r\"", crate::plot::colormap_names().join(", ")))
    })
}

/// Make sure every series has a style entry, then change them all.
fn style_all(fig: &mut Figure, f: impl Fn(&mut Style)) {
    fig.styles.resize(fig.series.len(), Style::default());
    fig.styles.iter_mut().for_each(&f);
    // the other marks (arrows, error bars, …) keep theirs per layer
    fig.layer_styles.resize(fig.layers.len(), Style::default());
    fig.layer_styles.iter_mut().for_each(&f);
    // and the lines and points of 3-D plots
    for l in &mut fig.layers {
        if let Layer::Surface(sf) = l {
            sf.curves.iter_mut().for_each(|c| f(&mut c.style));
        }
    }
}

/// The `"Interpreter"` (`tex`, `latex` or `none`) among name/value options, if given.
pub(crate) fn interpreter_in(opts: &[Value]) -> Result<Option<crate::tex::Interp>> {
    for k in 0..opts.len().saturating_sub(1) {
        if opts[k].text().is_some_and(|t| t.eq_ignore_ascii_case("interpreter")) {
            return interpreter_of_value(&opts[k + 1]).map(Some);
        }
    }
    Ok(None)
}

pub(crate) fn interpreter_of_value(v: &Value) -> Result<crate::tex::Interp> {
    let s = str_of(v, "the interpreter")?;
    crate::tex::Interp::parse(&s).ok_or_else(|| Error::msg(format!("the interpreter is \"tex\", \"latex\" or \"none\", not \"{s}\"")))
}

/// The options `colorbar` takes as name–value pairs (some only for MATLAB's sake).
const CBAR_OPTIONS: &[&str] = &["location", "ticks", "ticklabels", "label", "interpreter", "direction", "limits", "fontsize", "color", "ticklabelinterpreter", "box"];

/// A colorbar location word: the side, and whether it is inside the axes.
pub(crate) fn cbar_loc(w: &str) -> Option<(crate::plot::CbarLoc, bool)> {
    use crate::plot::CbarLoc::*;
    Some(match w {
        "eastoutside" => (East, false),
        "westoutside" => (West, false),
        "northoutside" => (North, false),
        "southoutside" => (South, false),
        "east" => (East, true),
        "west" => (West, true),
        "north" => (North, true),
        "south" => (South, true),
        _ => return None,
    })
}

/// Plot text marked with its interpreter (unmarked text is read as TeX).
pub(crate) fn marked(s: String, mode: Option<crate::tex::Interp>) -> String {
    match mode {
        Some(m) => crate::tex::with_interpreter(&s, m),
        None => s,
    }
}

/// Options every plot accepts. Returns false for an unknown key.
pub(crate) fn apply_option(fig: &mut Figure, key: &str, val: &Value) -> Result<bool> {
    match key {
        "title" => fig.title = Some(str_of(val, "the title")?),
        "xlabel" => fig.xlabel = Some(str_of(val, "the x label")?),
        "ylabel" => fig.ylabel = Some(str_of(val, "the y label")?),
        "zlabel" => fig.zlabel = Some(str_of(val, "the z label")?),
        "grid" => fig.grid = str_of(val, "grid")? != "off",
        "legend" => set_legend(fig, &crate::strings::label_list(val)?),
        "location" | "legendlocation" => {
            let s = str_of(val, "the legend location")?;
            fig.legend_loc = LegendLoc::parse(&s)
                .ok_or_else(|| Error::msg(format!("unknown legend location \"{s}\"")).hint("use northeast, northwest, southeast, southwest, outside or none"))?;
        }
        "xlim" => fig.xlim = limits_of(&in_axis_unit(val, &fig.xunit, "x")?, "xlim")?,
        "ylim" => fig.ylim = limits_of(&in_axis_unit(val, &fig.yunit, "y")?, "ylim")?,
        "zlim" => fig.zlim = limits_of(val, "zlim")?,
        "clim" => fig.clim = limits_of(val, "clim")?,
        "colorbarlabel" => fig.clabel = Some(str_of(val, "the colorbar label")?),
        "markersize" => {
            let m = marker_size_of(val)?;
            style_all(fig, |st| st.marker_size = Some(m));
            fig.layer_styles.resize(fig.layers.len(), Style::default());
            fig.layer_styles.iter_mut().for_each(|st| st.marker_size = Some(m));
        }
        "axis" => apply_axis(fig, val)?,
        "colormap" => fig.colormap = parse_colormap(val)?,
        "theme" => fig.theme = Some(parse_theme(val)?),
        "size" => {
            let (w, h) = pair(val, "size")?;
            if !(w >= 100.0 && h >= 80.0 && w <= 4000.0 && h <= 4000.0) {
                return Err(Error::msg("the figure size must be between 100×80 and 4000×4000 pixels"));
            }
            fig.size = Some((w, h));
        }
        "color" => set_colors(fig, &colors_of(val)?),
        // one name labels the first series of the call (one legend entry for a group of
        // lines); a string array labels them one by one
        "displayname" => match val {
            Value::Strs(a) => set_legend(fig, &a.data),
            v => set_legend(fig, &[str_of(v, "the display name")?]),
        },
        "linestyle" => {
            let s = str_of(val, "the line style")?;
            let d = crate::plot::parse_dash(&s).ok_or_else(|| Error::msg(format!("unknown line style \"{s}\"")).hint("use \"-\", \"--\", \":\", \"-.\" or \"none\""))?;
            style_all(fig, |st| st.dash = Some(d));
        }
        "marker" => {
            let s = str_of(val, "the marker")?;
            let m = if s.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(Marker::parse(&s).ok_or_else(|| Error::msg(format!("unknown marker \"{s}\"")).hint("use o, s, d, +, x, *, ^, v or ."))?)
            };
            style_all(fig, |st| st.marker = m);
        }
        "linewidth" => {
            let w = val.as_scalar()?;
            style_all(fig, |st| st.width = Some(w.clamp(0.1, 20.0)));
        }
        "xscale" => fig.xlog = str_of(val, "xscale")?.eq_ignore_ascii_case("log"),
        "yscale" => fig.ylog = str_of(val, "yscale")?.eq_ignore_ascii_case("log"),
        _ => return Ok(false),
    }
    Ok(true)
}

/// Label the series and labelled layers in legend order; with `yyaxis` those of the left side
/// first, then the right side's, whichever side is active.
fn set_legend(fig: &mut Figure, names: &[String]) {
    let right_active = fig.right_active();
    let mut other = fig.yy.as_mut().and_then(|y| y.other.take());
    let mut slots = legend_slots(fig);
    if let Some(o) = other.as_deref_mut() {
        let o = legend_slots(o);
        if right_active {
            slots.splice(0..0, o);
        } else {
            slots.extend(o);
        }
    }
    for (slot, n) in slots.into_iter().zip(names) {
        *slot = Some(n.clone());
    }
    if let Some(y) = fig.yy.as_mut() {
        y.other = other;
    }
}

/// The labels of a figure's series and labelled layers (one side of `yyaxis`), in legend order.
fn legend_slots(fig: &mut Figure) -> Vec<&mut Option<String>> {
    let mut slots: Vec<&mut Option<String>> = fig.series.iter_mut().map(|s| &mut s.label).collect();
    let layer_slots = fig.layers.iter_mut().flat_map(|l| match l {
        Layer::Hist(h) => vec![&mut h.label],
        Layer::ErrorBar(e) => vec![&mut e.label],
        Layer::Quiver(q) => vec![&mut q.label],
        Layer::Bubbles(b) => vec![&mut b.label],
        Layer::Polygons(p) => vec![&mut p.label],
        Layer::Surface(sf) => sf.curves.iter_mut().map(|c| &mut c.label).collect(),
        _ => vec![],
    });
    if fig.layers_first {
        let mut v: Vec<&mut Option<String>> = layer_slots.collect();
        v.extend(slots);
        slots = v;
    } else {
        slots.extend(layer_slots);
    }
    slots
}

fn apply_axis(fig: &mut Figure, val: &Value) -> Result<()> {
    match val {
        Value::Str(s) => {
            for w in s.split_whitespace() {
                match w.to_lowercase().as_str() {
                    "equal" | "image" => fig.axis_equal = true,
                    "normal" => fig.axis_equal = false,
                    "tight" | "auto" => {
                        fig.xlim = None;
                        fig.ylim = None;
                        fig.zlim = None;
                    }
                    "ij" => fig.yreverse = true,
                    "off" => fig.axes_off = true,
                    "on" => fig.axes_off = false,
                    "xy" => fig.yreverse = false,
                    other => return Err(Error::msg(format!("unknown axis mode \"{other}\"")).hint("use equal, normal, tight, ij, xy, off, on, or limits [x0 x1 y0 y1]")),
                }
            }
        }
        v => {
            let m = v.to_matrix()?;
            if m.numel() != 4 && m.numel() != 6 {
                return Err(Error::msg("axis limits need four or six numbers: axis([x0 x1 y0 y1]) or axis([x0 x1 y0 y1 z0 z1])"));
            }
            let lim = |k: usize, name: &str| limits_of(&Value::Num(crate::Matrix::row_vec(m.data[k..k + 2].to_vec())), name);
            fig.xlim = lim(0, "the x limits")?;
            fig.ylim = lim(2, "the y limits")?;
            if m.numel() == 6 {
                fig.zlim = lim(4, "the z limits")?;
            }
        }
    }
    Ok(())
}

/// Apply name/value options; `extra` handles plot-specific keys first.
fn apply_options(fig: &mut Figure, opts: &[Value], mut extra: impl FnMut(&mut Figure, &str, &Value) -> Result<bool>) -> Result<()> {
    let mut i = 0;
    while i < opts.len() {
        let key = match &opts[i] {
            Value::Str(s) => s.to_lowercase(),
            v => {
                return Err(Error::msg(format!("expected an option name (a string) but got a {}", v.type_name()))
                    .hint("options come after the data as name/value pairs, e.g. \"title\", \"My plot\""))
            }
        };
        let val = opts.get(i + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        if !extra(fig, &key, val)? && !apply_option(fig, &key, val)? {
            return Err(Error::msg(format!("unknown plot option \"{key}\"")).hint(
                "options: title, xlabel, ylabel, legend, location, grid, xlim, ylim, axis, size, color, displayname, linestyle, marker, linewidth, xscale, yscale, colormap",
            ));
        }
        i += 2;
    }
    Ok(())
}

/// Options of `imshow` and `image` (the common plot options).
pub(crate) fn apply_image_options(fig: &mut Figure, opts: &[Value]) -> Result<()> {
    apply_options(fig, opts, no_extra)
}

fn no_extra(_: &mut Figure, _: &str, _: &Value) -> Result<bool> {
    Ok(false)
}

/// An error for an option among `opts` that `what` has no use for (`keys`, lower case), rather
/// than drawing as if it were not there.
fn refuse_options(opts: &[Value], what: &str, keys: &[&str], hint: &str) -> Result<()> {
    for w in opts.windows(2) {
        if let Some(t) = w[0].text().filter(|t| keys.iter().any(|k| t.eq_ignore_ascii_case(k))) {
            return Err(Error::msg(format!("{what} has no \"{t}\" option")).hint(hint.to_string()));
        }
    }
    Ok(())
}

/// The nine options every plot function is checked against (see the option table in
/// ARCHITECTURE.md), for `refuse_options`.
const MARKER_KEYS: [&str; 2] = ["marker", "markersize"];
const FACE_KEYS: [&str; 3] = ["facecolor", "facealpha", "edgecolor"];

/// `"FaceColor"`, `"FaceAlpha"` and `"EdgeColor"` of bars, bins and boxes (an `extra` of
/// `apply_options`).
fn face_option(fig: &mut Figure, key: &str, val: &Value) -> Result<bool> {
    match key {
        "facecolor" => {
            let c = color_arg(val, "FaceColor")?;
            style_all(fig, |st| st.color = Some(c.clone()));
        }
        "facealpha" => {
            let a = face_alpha(val)?;
            style_all(fig, |st| st.opacity = Some(a));
        }
        "edgecolor" => {
            let e = color_arg(val, "EdgeColor")?;
            style_all(fig, |st| st.edge = Some(e.clone()));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

// ---------------------------------------------------------------- tables as plot input

/// Plot arguments with table columns resolved.
struct Expanded {
    args: Vec<Value>,
    /// Names of the columns used, in order.
    names: Vec<String>,
    /// Category tick labels when the first column was text.
    xcats: Vec<(f64, String)>,
    /// The text columns used, by position in `names`.
    text: Vec<Option<Vec<String>>>,
}

/// `plot(T, "x", "y", …)`: replace the table and the column names after it by the columns.
/// A text column becomes the codes 1, 2, … (in order of appearance) with category labels.
fn expand_table(a: Vec<Value>) -> Result<Expanded> {
    let Some(Value::Table(t)) = a.first() else {
        return Ok(Expanded { args: a, names: vec![], xcats: vec![], text: vec![] });
    };
    let t = t.clone();
    let mut k = 1;
    let mut names = Vec::new();
    while let Some(Value::Str(s)) = a.get(k) {
        if !t.names.contains(s) {
            break;
        }
        names.push(s.clone());
        k += 1;
    }
    if names.is_empty() {
        let hint = format!("name the columns to plot, e.g. plot(T, \"{}\", \"{}\"); the columns are: {}", t.names.first().map_or("x", |s| s), t.names.get(1).map_or("y", |s| s), t.names.join(", "));
        return Err(match a.get(1) {
            Some(Value::Str(s)) => Error::msg(format!("the table has no column `{s}`")).hint(hint),
            _ => Error::msg("which columns should be plotted?").hint(hint),
        });
    }
    let mut args = Vec::new();
    let mut xcats = Vec::new();
    let mut text = Vec::new();
    for (pos, n) in names.iter().enumerate() {
        match t.column(n)? {
            // a column with a unit plots as a quantity: the unit goes on the axis
            Column::Num(v) => {
                args.push(match t.units.get(n) {
                    Some(u) => crate::units::quantity(Matrix::col_vec(v.clone()), u.clone()),
                    None => Value::Num(Matrix::col_vec(v.clone())),
                });
                text.push(None);
            }
            Column::Time(k, v) => {
                args.push(crate::time::value(*k, Matrix::col_vec(v.clone())));
                text.push(None);
            }
            Column::Complex(..) => {
                return Err(Error::msg(format!("column `{n}` holds complex numbers, which cannot be plotted directly"))
                    .hint(format!("plot a part, e.g. T.mag = abs(T.{n}), or real and imaginary parts against each other")))
            }
            Column::Str(v) => {
                let mut cats: Vec<String> = Vec::new();
                let codes: Vec<f64> = v
                    .iter()
                    .map(|s| match cats.iter().position(|c| c == s) {
                        Some(i) => i as f64 + 1.0,
                        None => {
                            cats.push(s.clone());
                            cats.len() as f64
                        }
                    })
                    .collect();
                if pos == 0 {
                    xcats = cats.iter().enumerate().map(|(i, c)| (i as f64 + 1.0, c.clone())).collect();
                }
                args.push(Value::Num(Matrix::col_vec(codes)));
                text.push(Some(v.clone()));
            }
        }
    }
    args.extend(a[k..].iter().cloned());
    Ok(Expanded { args, names, xcats, text })
}

/// A name from the data (a table column, a category) as plot text: shown as typed, not as TeX.
pub(crate) fn as_typed(s: &str) -> String {
    crate::tex::with_interpreter(s, crate::tex::Interp::None)
}

/// Default axis labels from table column names: x and y for two columns, y for one.
fn label_from_names(fig: &mut Figure, names: &[String], one_is_x: bool) {
    match names {
        [a] if one_is_x => fig.xlabel = Some(as_typed(a)),
        [a] => fig.ylabel = Some(as_typed(a)),
        [a, b, ..] => {
            fig.xlabel = Some(as_typed(a));
            fig.ylabel = Some(as_typed(b));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- x/y plots

fn push_series(fig: &mut Figure, x: &Matrix, y: &Matrix, kind: PlotKind) -> Result<()> {
    let n = x.numel();
    if y.numel() == n {
        fig.series.push(Series { x: x.data.to_vec(), y: y.data.to_vec(), label: None, kind });
    } else if y.cols == n {
        for r in 0..y.rows {
            fig.series.push(Series { x: x.data.to_vec(), y: (0..n).map(|c| y.get(r, c)).collect(), label: None, kind });
        }
    } else if y.rows == n {
        for c in 0..y.cols {
            fig.series.push(Series { x: x.data.to_vec(), y: (0..n).map(|r| y.get(r, c)).collect(), label: None, kind });
        }
    } else {
        return Err(Error::msg(format!("x has {n} elements but y is {}×{}", y.rows, y.cols)).hint("x and y must have matching lengths"));
    }
    Ok(())
}

fn set_time(slot: &mut Option<TimeKind>, k: Option<TimeKind>, axis: &str) -> Result<()> {
    match (*slot, k) {
        (Some(a), Some(b)) if a != b => Err(Error::msg(format!("the {axis} axis already shows {}s; cannot plot {}s on it too", a.name(), b.name()))),
        (_, Some(b)) => {
            *slot = Some(b);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Data for an axis with a unit: the first quantity sets the axis's unit, later ones of the
/// same kind are converted to it, plain numbers are taken as they are.
fn on_axis(slot: &mut Option<Unit>, m: &Matrix, u: &Option<Unit>, axis: &str) -> Result<Matrix> {
    let Some(u) = u else { return Ok(m.clone()) };
    match slot {
        None => {
            *slot = Some(u.clone());
            Ok(m.clone())
        }
        Some(s) if s.dims() != u.dims() => Err(Error::msg(format!(
            "the {axis} axis shows {}; cannot plot {} on it too",
            crate::units::what(s),
            crate::units::what(u)
        ))
        .hint("plot them in separate figures or subplots")),
        Some(s) => crate::units::Quantity { value: m.clone(), unit: u.clone() }.in_unit(s),
    }
}

/// Pending data: numbers, the time kind of datetimes and durations, the unit of quantities.
type Pending = (Matrix, Option<TimeKind>, Option<Unit>);

/// Turn pending data arguments into series; returns how many series were added.
fn flush(fig: &mut Figure, pending: &mut Vec<Pending>, kind: PlotKind) -> Result<usize> {
    let before = fig.series.len();
    // datetimes and durations are plotted as seconds on a time axis; one axis holds one kind
    match pending.len() {
        0 => {}
        1 => {
            set_time(&mut fig.ytime, pending[0].1, "y")?;
            let y = &on_axis(&mut fig.yunit, &pending[0].0, &pending[0].2, "y")?;
            let n = if y.is_vector() { y.numel() } else { y.rows };
            let x = Matrix::row_vec((1..=n).map(|i| i as f64).collect());
            push_series(fig, &x, y, kind)?;
        }
        n if n % 2 == 0 => {
            for c in pending.chunks(2) {
                set_time(&mut fig.xtime, c[0].1, "x")?;
                set_time(&mut fig.ytime, c[1].1, "y")?;
                let x = on_axis(&mut fig.xunit, &c[0].0, &c[0].2, "x")?;
                let y = on_axis(&mut fig.yunit, &c[1].0, &c[1].2, "y")?;
                push_series(fig, &x, &y, kind)?;
            }
        }
        _ => return Err(Error::msg("give x and y data in pairs: plot(x1, y1, x2, y2, ...)")),
    }
    pending.clear();
    Ok(fig.series.len() - before)
}

/// `plot`-style arguments: data groups, optional line specs such as `"r--"` after each
/// group, then name/value options.
/// The face and edge options of filled shapes (`fill`, `geoplot(S)`).
pub(crate) struct PolygonOpts {
    pub face: Option<String>,
    pub face_alpha: Option<f64>,
    pub edge: Option<String>,
    pub label: Option<String>,
    /// `ColorData`: values, or the name of a property (`geoplot(S)`).
    pub color_data: Option<Value>,
    /// The options left for the figure (title, …).
    pub rest: Vec<Value>,
}

/// A colour given as a name, a letter, `#rrggbb`, an RGB triplet or `"none"`.
pub(crate) fn color_arg(v: &Value, what: &str) -> Result<String> {
    if let Value::Str(s) | Value::Char(s) = v {
        if s.eq_ignore_ascii_case("none") {
            return Ok("none".into());
        }
        return crate::plot::parse_color(s).ok_or_else(|| Error::msg(format!("unknown colour \"{s}\" for {what}")).hint("use a name (\"red\"), a letter (\"r\"), \"#1f77b4\" or [r g b]"));
    }
    let m = v.to_matrix()?;
    match m.data.as_slice() {
        [r, g, b] if [r, g, b].iter().all(|v| (0.0..=1.0).contains(*v)) => {
            let q = |v: f64| (v * 255.0).round() as u8;
            Ok(format!("#{:02x}{:02x}{:02x}", q(*r), q(*g), q(*b)))
        }
        _ => Err(Error::msg(format!("{what} must be a colour name or [r g b] between 0 and 1"))),
    }
}

pub(crate) fn polygon_options(a: &[Value]) -> Result<PolygonOpts> {
    let mut o = PolygonOpts { face: None, face_alpha: None, edge: None, label: None, color_data: None, rest: Vec::new() };
    let mut k = 0;
    while k < a.len() {
        let key = match &a[k] {
            Value::Str(s) | Value::Char(s) => s.to_lowercase(),
            _ => return Err(Error::msg("expected an option name such as \"FaceColor\"")),
        };
        let val = a.get(k + 1);
        let need = || Error::msg(format!("option \"{}\" needs a value", key));
        match key.as_str() {
            "facecolor" => o.face = Some(color_arg(val.ok_or_else(need)?, "FaceColor")?),
            "edgecolor" => o.edge = Some(color_arg(val.ok_or_else(need)?, "EdgeColor")?),
            "facealpha" => {
                let v = val.ok_or_else(need)?.as_scalar()?;
                if !(0.0..=1.0).contains(&v) {
                    return Err(Error::msg("FaceAlpha is between 0 (clear) and 1 (solid)"));
                }
                o.face_alpha = Some(v);
            }
            "displayname" => o.label = Some(str_of(val.ok_or_else(need)?, "the display name")?),
            "colordata" => o.color_data = Some(val.ok_or_else(need)?.clone()),
            _ => {
                o.rest.extend(a[k..k + 2.min(a.len() - k)].iter().cloned());
            }
        }
        k += 2;
    }
    Ok(o)
}

/// `scatter(x, y, s, …)`: a third numeric argument (sizes) after two numeric ones.
pub(crate) fn is_bubble_call(a: &[Value]) -> bool {
    a.len() >= 3 && a[..3].iter().all(|v| !matches!(v, Value::Str(_) | Value::Char(_) | Value::Table(_)))
}

/// `scatter(x, y, "filled")`: plain scatter markers are solid already.
pub(crate) fn strip_filled(a: Vec<Value>, kind: PlotKind) -> Vec<Value> {
    if kind != PlotKind::Scatter {
        return a;
    }
    a.into_iter().filter(|v| !matches!(v, Value::Str(s) | Value::Char(s) if s.eq_ignore_ascii_case("filled"))).collect()
}

/// `scatter(x, y, s, c, marker, "filled", options…)`: one [`Bubbles`] layer.
pub(crate) fn bubbles_figure(a: Vec<Value>) -> Result<Figure> {
    use crate::plot::{BubbleColors, Bubbles, Marker};
    let (x, y) = (a[0].to_matrix()?, a[1].to_matrix()?);
    let n = x.numel();
    if y.numel() != n {
        return Err(Error::msg(format!("{n} x values but {} y values", y.numel())));
    }
    let s = a[2].to_matrix()?;
    let sizes = match s.numel() {
        0 => vec![36.0],
        1 => vec![s.data[0]],
        k if k == n => s.data.to_vec(),
        k => return Err(Error::msg(format!("{k} marker sizes for {n} points")).hint("give one size, or one per point (areas in points², 36 is the usual size)")),
    };
    if sizes.iter().any(|v| *v < 0.0) {
        return Err(Error::msg("marker sizes are areas and cannot be negative"));
    }
    let hex = |r: f64, g: f64, b: f64| -> Result<String> {
        if [r, g, b].iter().any(|v| !(0.0..=1.0).contains(v)) {
            return Err(Error::msg("RGB colours are between 0 and 1"));
        }
        let q = |v: f64| (v * 255.0).round() as u8;
        Ok(format!("#{:02x}{:02x}{:02x}", q(r), q(g), q(b)))
    };
    let mut rest = &a[3..];
    let mut layer_color: Option<String> = None;
    let mut colors = BubbleColors::One;
    match rest.first() {
        Some(Value::Str(c) | Value::Char(c)) if !is_option_key(c) && parse_linespec(c).is_none() && crate::plot::parse_color(c).is_some() => {
            layer_color = crate::plot::parse_color(c);
            rest = &rest[1..];
        }
        Some(v) if !matches!(v, Value::Str(_) | Value::Char(_)) => {
            let c = v.to_matrix()?;
            colors = if c.numel() == 0 {
                BubbleColors::One
            } else if c.rows == n && c.cols == 3 && n != 1 {
                BubbleColors::Rgb((0..n).map(|k| hex(c.data[k], c.data[n + k], c.data[2 * n + k])).collect::<Result<_>>()?)
            } else if c.numel() == 3 && n != 3 {
                layer_color = Some(hex(c.data[0], c.data[1], c.data[2])?);
                BubbleColors::One
            } else if c.numel() == n {
                BubbleColors::Values(c.data.to_vec())
            } else {
                return Err(Error::msg(format!("{} colours for {n} points", c.numel())).hint("give one colour, one value per point, or an N×3 matrix of RGB rows"));
            };
            rest = &rest[1..];
        }
        _ => {}
    }
    let (mut filled, mut marker, mut label) = (false, Marker::Circle, None);
    let mut opts = Vec::new();
    let mut k = 0;
    while k < rest.len() {
        let word = match &rest[k] {
            Value::Str(s) | Value::Char(s) => Some(s.clone()),
            _ => None,
        };
        match word {
            Some(w) if w.eq_ignore_ascii_case("filled") => filled = true,
            Some(w) if w.eq_ignore_ascii_case("displayname") => {
                label = Some(str_of(rest.get(k + 1).ok_or_else(|| Error::msg("\"DisplayName\" needs a name"))?, "the display name")?);
                k += 1;
            }
            Some(w) if !is_option_key(&w) && parse_linespec(&w).is_some() => {
                let st = parse_linespec(&w).expect("checked");
                marker = st.marker.unwrap_or(marker);
                layer_color = st.color.or(layer_color);
            }
            _ => {
                opts.extend(rest[k..].iter().cloned());
                break;
            }
        }
        k += 1;
    }
    let mut fig = Figure { grid: true, ..Default::default() };
    fig.layers.push(Layer::Bubbles(Bubbles { x: x.data.to_vec(), y: y.data.to_vec(), sizes, colors, filled, marker, label, colorbar: false }));
    fig.layer_styles.push(Style { color: layer_color, ..Default::default() });
    apply_image_options(&mut fig, &opts)?;
    Ok(fig)
}

pub(crate) fn xy_figure(a: Vec<Value>, kind: PlotKind) -> Result<Figure> {
    let ex = expand_table(a)?;
    let a = ex.args;
    let mut fig = Figure { grid: true, ..Default::default() };
    label_from_names(&mut fig, &ex.names, false);
    fig.xticklabels = ex.xcats.into_iter().map(|(p, n)| (p, as_typed(&n))).collect();
    if ex.text.iter().skip(1).any(Option::is_some) {
        return Err(Error::msg(format!("column `{}` holds text and cannot be plotted as y values", ex.names[1])).hint("count text values with groupsummary(T, \"col\") and plot GroupCount"));
    }
    let mut pending: Vec<Pending> = Vec::new();
    let mut i = 0;
    while i < a.len() {
        match &a[i] {
            Value::Str(s) if !is_option_key(s) => {
                let Some(st) = parse_linespec(s) else { break };
                // a spec styles only the pair just before it: plot(x, y1, x, y2, "k--")
                if pending.len() >= 4 && pending.len().is_multiple_of(2) {
                    let last = pending.split_off(pending.len() - 2);
                    flush(&mut fig, &mut pending, kind)?;
                    pending = last;
                }
                let added = flush(&mut fig, &mut pending, kind)?;
                if added == 0 {
                    return Err(Error::msg(format!("line style \"{s}\" must follow the data it styles")).hint("e.g. plot(x, y, \"r--\")"));
                }
                let n = fig.series.len();
                fig.styles.resize(n, Style::default());
                for s2 in &mut fig.styles[n - added..] {
                    *s2 = st.clone();
                }
            }
            Value::Str(_) => break,
            // zoned datetimes are drawn at their clock times
            Value::Time(t) => pending.push((t.local(), Some(t.kind), None)),
            // quantities are plotted in their unit, which goes on the axis
            Value::Quantity(q) => pending.push((q.value.clone(), None, Some(q.unit.clone()))),
            v => pending.push((v.to_matrix()?, None, None)),
        }
        i += 1;
    }
    flush(&mut fig, &mut pending, kind)?;
    if fig.series.is_empty() {
        return Err(Error::msg("no data to plot").hint("e.g. plot(x, y) or plot(T, \"x\", \"y\")"));
    }
    match kind {
        PlotKind::Bar => {
            refuse_options(&a[i..], "bar", &MARKER_KEYS, "bars have no markers; outline them with \"EdgeColor\" and \"LineWidth\"")?;
            apply_options(&mut fig, &a[i..], face_option)?;
        }
        PlotKind::Scatter => {
            refuse_options(&a[i..], "scatter", &["linewidth", "linestyle"], "scatter draws filled points, without lines or outlines; size them with \"MarkerSize\"")?;
            apply_options(&mut fig, &a[i..], no_extra)?;
        }
        _ => apply_options(&mut fig, &a[i..], no_extra)?,
    }
    Ok(fig)
}

// ---------------------------------------------------------------- statistics plots

/// Bin edges: a count of bins, or automatic (Freedman–Diaconis with nice widths).
pub fn bin_edges(data: &[f64], bins: Option<usize>) -> Vec<f64> {
    let mut v: Vec<f64> = data.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return vec![0.0, 1.0];
    }
    v.sort_by(f64::total_cmp);
    let (lo, hi) = (v[0], v[v.len() - 1]);
    if hi - lo < 1e-12 {
        return vec![lo - 0.5, lo + 0.5];
    }
    if let Some(n) = bins {
        let n = crate::alloc::numel_or_panic(&[n.max(1)]);
        return (0..=n).map(|k| lo + (hi - lo) * k as f64 / n as f64).collect();
    }
    let n = v.len() as f64;
    let iqr = crate::plot::quantile(&v, 0.75) - crate::plot::quantile(&v, 0.25);
    let mut w = if iqr > 0.0 { 2.0 * iqr / n.cbrt() } else { (hi - lo) / (n.log2().ceil() + 1.0) };
    w = w.max((hi - lo) / 100.0);
    // round the width to 1, 2, 2.5 or 5 × 10^k
    let mag = 10f64.powf(w.log10().floor());
    w = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= w * 0.999).unwrap_or(10.0 * mag);
    let start = (lo / w).floor() * w;
    let mut e = vec![start];
    while *e.last().unwrap() <= hi {
        e.push(start + w * e.len() as f64);
    }
    e
}

/// Counts of `data` in the bins (the last bin includes its right edge).
pub fn bin_counts(data: &[f64], edges: &[f64]) -> Vec<f64> {
    let nb = edges.len().saturating_sub(1);
    let mut c = vec![0.0; nb];
    for &x in data.iter().filter(|x| x.is_finite()) {
        if nb == 0 || x < edges[0] || x > edges[nb] {
            continue;
        }
        let k = edges.partition_point(|e| *e <= x).saturating_sub(1).min(nb - 1);
        c[k] += 1.0;
    }
    c
}

/// Bins from an optional argument: a bin count, or a vector of edges.
fn bins_from(data: &[f64], v: Option<&Value>) -> Result<Vec<f64>> {
    match v {
        None => Ok(bin_edges(data, None)),
        Some(v) => {
            let m = v.to_matrix()?;
            if m.is_scalar() {
                let n = m.data[0];
                if n < 1.0 || n.fract() != 0.0 {
                    return Err(Error::msg("the number of bins must be a positive whole number"));
                }
                Ok(bin_edges(data, Some(n as usize)))
            } else if m.data.windows(2).all(|w| w[1] > w[0]) && m.numel() >= 2 {
                Ok(m.data.to_vec())
            } else {
                Err(Error::msg("bin edges must be increasing").hint("give a bin count, or edges such as 0:0.5:10"))
            }
        }
    }
}

/// `histogram(C)` of a categorical array: a bar per category, in category order (or only
/// the categories given), with the names on the x axis. Undefined values are not counted.
fn categorical_histogram(c: crate::data::categorical::Categorical, rest: &[Value]) -> Result<Figure> {
    let names = &c.cats.names;
    let mut k = 0;
    // which categories, in which order: all of them, or those given
    let mut shown: Vec<usize> = (0..names.len()).collect();
    let pick = |v: &Value| -> Result<Vec<usize>> {
        let (_, _, want) = crate::strings::to_strings(v).map_err(|_| Error::msg("the categories to show are texts, e.g. [\"red\" \"blue\"]"))?;
        want.iter()
            .map(|w| names.iter().position(|n| n == w).ok_or_else(|| Error::msg(format!("\"{w}\" is not a category")).hint(format!("the categories are {}", names.join(", ")))))
            .collect()
    };
    if let Some(v) = rest.first().filter(|v| !is_text(v) || !matches!(v.text().map(str::to_lowercase).as_deref(), Some("normalization" | "categories" | "displayorder" | "facecolor" | "displayname" | "title" | "xlabel" | "ylabel" | "color"))) {
        shown = pick(v)?;
        k = 1;
    }
    let mut norm = "count".to_string();
    let mut order = "data".to_string();
    let mut opts = Vec::new();
    while k < rest.len() {
        let key = rest[k].text().map(str::to_lowercase);
        let val = rest.get(k + 1);
        match (key.as_deref(), val) {
            (Some("categories"), Some(v)) => shown = pick(v)?,
            (Some("normalization"), Some(v)) => norm = str_of(v, "normalization")?.to_lowercase(),
            (Some("displayorder"), Some(v)) => order = str_of(v, "DisplayOrder")?.to_lowercase(),
            _ => {
                opts.extend(rest[k..(k + 2).min(rest.len())].iter().cloned());
            }
        }
        k += 2;
    }
    let mut count = vec![0.0; names.len()];
    for &code in &c.codes.data {
        if code > 0.0 {
            count[code as usize - 1] += 1.0;
        }
    }
    let mut bars: Vec<(String, f64)> = shown.iter().map(|&i| (names[i].clone(), count[i])).collect();
    match order.as_str() {
        "data" => {}
        "descend" => bars.sort_by(|a, b| b.1.total_cmp(&a.1)),
        "ascend" => bars.sort_by(|a, b| a.1.total_cmp(&b.1)),
        o => return Err(Error::msg(format!("unknown DisplayOrder \"{o}\"")).hint("use \"data\" (category order), \"ascend\" or \"descend\"")),
    }
    let total: f64 = bars.iter().map(|b| b.1).sum::<f64>().max(1.0);
    let ylabel = match norm.as_str() {
        "count" => "count",
        "probability" => {
            bars.iter_mut().for_each(|b| b.1 /= total);
            "probability"
        }
        "percentage" => {
            bars.iter_mut().for_each(|b| b.1 *= 100.0 / total);
            "percent"
        }
        o => return Err(Error::msg(format!("unknown normalization \"{o}\" for categories")).hint("use count, probability or percentage")),
    };
    let x = Matrix::row_vec((1..=bars.len()).map(|i| i as f64).collect());
    let y = Matrix::row_vec(bars.iter().map(|b| b.1).collect());
    let mut args = vec![Value::Num(x), Value::Num(y)];
    args.extend(opts);
    let mut fig = xy_figure(args, PlotKind::Bar)?;
    fig.ylabel = fig.ylabel.or(Some(ylabel.into()));
    fig.xticklabels = bars.iter().enumerate().map(|(i, b)| (i as f64 + 1.0, as_typed(&b.0))).collect();
    Ok(fig)
}

/// Tick labels at their positions.
type TickLabels = Vec<(f64, String)>;

/// `bar(C, y)` with a categorical C: the bars go in category order (the categories that
/// occur), named on the x axis. Returns the arguments with C as positions 1, 2, … and the labels.
fn categorical_bar(mut a: Vec<Value>) -> Result<(Vec<Value>, TickLabels)> {
    let Some(c) = a.first().and_then(crate::data::categorical::of) else { return Ok((a, vec![])) };
    if a.len() < 2 || is_text(&a[1]) {
        return Err(Error::msg("give bar(C, y): a categorical C names the bars of the values y").hint("histogram(C) counts the categories"));
    }
    let mut seen = vec![false; c.cats.names.len()];
    for &code in &c.codes.data {
        if code == 0.0 {
            return Err(Error::msg("bar(C, y): C has undefined values, which name no bar"));
        }
        let k = code as usize - 1;
        if seen[k] {
            return Err(Error::msg(format!("bar(C, y): the category \"{}\" comes twice", c.cats.names[k])).hint("give each category once"));
        }
        seen[k] = true;
    }
    // positions in category order, among the categories that occur
    let pos: Vec<usize> = seen.iter().scan(0, |n, &s| {
        *n += s as usize;
        Some(*n)
    }).collect();
    let x = c.codes.map(|code| pos[code as usize - 1] as f64);
    let labels = (0..seen.len()).filter(|&k| seen[k]).map(|k| (pos[k] as f64, as_typed(&c.cats.names[k]))).collect();
    a[0] = Value::Num(x);
    Ok((a, labels))
}

/// `plot(C, y)`, `plot(x, C)`, `scatter(C, y)`, `plot(C)`: a categorical x or y becomes its
/// category numbers 1…n (undefined: a gap), with all the category names on that axis, in
/// category order, and half a step of room at the ends.
struct CategoricalAxes {
    args: Vec<Value>,
    x: TickLabels,
    y: TickLabels,
    xlim: Option<(f64, f64)>,
    ylim: Option<(f64, f64)>,
}

fn categorical_xy(mut a: Vec<Value>, what: &str) -> Result<CategoricalAxes> {
    let positional = a.iter().take_while(|v| !is_text(v)).count();
    let mut out = CategoricalAxes { args: vec![], x: vec![], y: vec![], xlim: None, ylim: None };
    for (k, v) in a.iter_mut().enumerate().take(positional) {
        let Some(c) = crate::data::categorical::of(v) else { continue };
        // plot(C) alone: the values are y; else the first is x and the second y
        let is_y = positional == 1 || k == 1;
        if k > 1 {
            return Err(Error::msg(format!("{what}: a categorical goes first (x) or second (y)")).hint(format!("{what}(C, y) or {what}(x, C)")));
        }
        let n = c.cats.names.len();
        let labels: TickLabels = c.cats.names.iter().enumerate().map(|(i, name)| ((i + 1) as f64, as_typed(name))).collect();
        *v = Value::Num(c.codes.map(|code| if code == 0.0 { f64::NAN } else { code }));
        let lim = Some((0.5, n.max(1) as f64 + 0.5));
        if is_y {
            (out.y, out.ylim) = (labels, lim);
        } else {
            (out.x, out.xlim) = (labels, lim);
        }
    }
    out.args = a;
    Ok(out)
}

fn histogram(a: Vec<Value>) -> Result<Figure> {
    if let Some(c) = a.first().and_then(crate::data::categorical::of) {
        return categorical_histogram(c, &a[1..]);
    }
    let ex = expand_table(a)?;
    let a = ex.args;
    if ex.text.first().is_some_and(Option::is_some) {
        return Err(Error::msg(format!("column `{}` holds text", ex.names[0])).hint("count text values with groupsummary(T, \"col\") and bar(G, \"col\", \"GroupCount\")"));
    }
    let data = a.first().ok_or_else(|| Error::msg("no data to plot"))?.to_matrix()?.data;
    let mut k = 1;
    let mut bins_arg = None;
    if let Some(v) = a.get(1).filter(|v| !matches!(v, Value::Str(_))) {
        bins_arg = Some(v.clone());
        k = 2;
    }
    let mut fig = Figure { grid: true, ylabel: Some("count".into()), ..Default::default() };
    label_from_names(&mut fig, &ex.names, true);
    let mut norm = "count".to_string();
    let mut opt_bins = None;
    refuse_options(&a[k..], "histogram", &["linestyle", "marker", "markersize"], "bins are drawn with \"FaceColor\", \"FaceAlpha\", \"EdgeColor\" and \"LineWidth\"")?;
    // the bins first (counted below), so that Color, DisplayName, … apply to them
    fig.layers.push(Layer::Hist(Hist { edges: vec![], counts: vec![], label: None }));
    apply_options(&mut fig, &a[k..], |fig, key, val| {
        match key {
            "bins" => opt_bins = Some(val.clone()),
            "normalization" => norm = str_of(val, "normalization")?.to_lowercase(),
            _ => return face_option(fig, key, val),
        }
        Ok(true)
    })?;
    let edges = bins_from(&data, opt_bins.as_ref().or(bins_arg.as_ref()))?;
    let mut counts = bin_counts(&data, &edges);
    let total: f64 = counts.iter().sum();
    match norm.as_str() {
        "count" => {}
        "probability" => {
            counts.iter_mut().for_each(|c| *c /= total.max(1.0));
            fig.ylabel = Some("probability".into());
        }
        "pdf" => {
            for (k, c) in counts.iter_mut().enumerate() {
                *c /= total.max(1.0) * (edges[k + 1] - edges[k]);
            }
            fig.ylabel = Some("density".into());
        }
        other => return Err(Error::msg(format!("unknown normalization \"{other}\"")).hint("use count, probability or pdf")),
    }
    if let Some(Layer::Hist(h)) = fig.layers.first_mut() {
        (h.edges, h.counts) = (edges, counts);
    }
    Ok(fig)
}

fn errorbar(a: Vec<Value>) -> Result<Figure> {
    let split = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let data: Vec<Matrix> = a[..split].iter().map(Value::to_matrix).collect::<Result<_>>()?;
    let (x, y, e) = match data.as_slice() {
        [y, e] => (Matrix::row_vec((1..=y.numel()).map(|i| i as f64).collect()), y.clone(), e.clone()),
        [x, y, e] => (x.clone(), y.clone(), e.clone()),
        _ => return Err(Error::msg("give errorbar(y, err) or errorbar(x, y, err)")),
    };
    if x.numel() != y.numel() {
        return Err(Error::msg(format!("x has {} elements but y has {}", x.numel(), y.numel())));
    }
    let err = if e.is_scalar() { vec![e.data[0]; y.numel()] } else if e.numel() == y.numel() { e.data.to_vec() } else {
        return Err(Error::msg(format!("err has {} elements but y has {}", e.numel(), y.numel())).hint("give one error per point, or one for all"));
    }.to_vec().to_vec();
    let mut fig = Figure { grid: true, ..Default::default() };
    fig.layers.push(Layer::ErrorBar(ErrorBar { x: x.data.to_vec(), y: y.data.to_vec(), err, label: None }));
    apply_options(&mut fig, &a[split..], no_extra)?;
    Ok(fig)
}

fn pie(a: Vec<Value>) -> Result<Figure> {
    let mut lbls: Vec<String> = Vec::new();
    let mut a = a;
    if let Some(Value::Table(t)) = a.first() {
        let t = t.clone();
        let vname = match a.get(1) {
            Some(Value::Str(s)) => s.clone(),
            _ => return Err(Error::msg("name the value column: pie(T, \"values\", \"labels\")")),
        };
        let vals = t.numeric(&vname)?.to_vec();
        let mut rest = 2;
        if let Some(Value::Str(l)) = a.get(2) {
            if let Ok(c) = t.column(l) {
                lbls = match c {
                    Column::Str(v) => v.clone(),
                    Column::Num(v) => v.iter().map(|x| crate::value::fmt_num(*x)).collect(),
                    c @ (Column::Time(..) | Column::Complex(..)) => (0..c.len()).map(|r| c.cell(r)).collect(),
                };
                rest = 3;
            }
        }
        let mut na = vec![Value::Num(Matrix::row_vec(vals))];
        na.extend(a[rest..].iter().cloned());
        a = na;
    }
    let values = a.first().ok_or_else(|| Error::msg("no data to plot"))?.to_matrix()?.data;
    if values.iter().any(|v| *v < 0.0) {
        return Err(Error::msg("pie values cannot be negative"));
    }
    let mut fig = Figure::default();
    let mut k = 1;
    let mut every = vec!["color", "linewidth", "linestyle", "displayname"];
    every.extend(MARKER_KEYS);
    every.extend(FACE_KEYS);
    refuse_options(&a[1..], "pie", &every, "the slices take the colours of the colormap: pie(x), colormap(\"parula\"); name them with pie(x, labels)")?;
    if let Some(Value::Str(s)) = a.get(1) {
        if !is_option_key(s) {
            lbls = labels(s);
            k = 2;
        }
    }
    apply_options(&mut fig, &a[k..], |_, key, val| {
        if key == "labels" {
            lbls = crate::strings::label_list(val)?;
            return Ok(true);
        }
        Ok(false)
    })?;
    fig.layers.push(Layer::Pie(Pie { values: values.to_vec(), labels: lbls }));
    Ok(fig)
}

fn boxplot(a: Vec<Value>, violin: bool) -> Result<Figure> {
    let ex = expand_table(a)?;
    let a = ex.args;
    let split = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let mut fig = Figure { grid: true, ..Default::default() };
    let mut names: Vec<String> = Vec::new();
    let groups: Vec<Vec<f64>> = match &a[..split] {
        [x] => {
            let m = x.to_matrix()?;
            if m.is_vector() {
                vec![m.data.to_vec()]
            } else {
                (0..m.cols).map(|c| m.data[c * m.rows..(c + 1) * m.rows].to_vec()).collect()
            }
        }
        [x, g] => {
            let (x, g) = (x.to_matrix()?, g.to_matrix()?);
            if x.numel() != g.numel() {
                return Err(Error::msg(format!("the data have {} values but the groups {}", x.numel(), g.numel())));
            }
            let mut keys: Vec<f64> = g.data.iter().copied().filter(|v| !v.is_nan()).collect();
            keys.sort_by(f64::total_cmp);
            keys.dedup();
            let text = ex.text.get(1).cloned().flatten();
            names = keys
                .iter()
                .map(|k| match &text {
                    // codes come from expand_table in order of first appearance
                    Some(t) => {
                        let mut seen: Vec<&String> = Vec::new();
                        for s in t {
                            if !seen.contains(&s) {
                                seen.push(s);
                            }
                        }
                        seen.get(*k as usize - 1).map_or(String::new(), |s| (*s).clone())
                    }
                    None => crate::value::fmt_num(*k),
                })
                .collect();
            keys.iter().map(|k| x.data.iter().zip(&g.data).filter(|(_, gv)| *gv == k).map(|(v, _)| *v).collect()).collect()
        }
        _ => return Err(Error::msg("give boxplot(X), boxplot(x, groups) or boxplot(T, \"col\", \"groupcol\")")),
    };
    match ex.names.as_slice() {
        [y] => fig.ylabel = Some(as_typed(y)),
        [y, g, ..] => {
            fig.ylabel = Some(as_typed(y));
            fig.xlabel = Some(as_typed(g));
        }
        _ => {}
    }
    let mut bandwidth = None;
    let mut no = vec!["linestyle", "displayname"];
    no.extend(MARKER_KEYS);
    no.extend(FACE_KEYS);
    refuse_options(&a[split..], if violin { "violin" } else { "boxplot" }, &no, "give the boxes one colour with \"Color\" and thicker lines with \"LineWidth\"")?;
    fig.layers.push(Layer::Boxes(Boxes { groups: vec![], violin, bandwidth: None }));
    apply_options(&mut fig, &a[split..], |_, key, val| {
        if key == "labels" {
            names = crate::strings::label_list(val)?;
            return Ok(true);
        }
        if violin && key == "bandwidth" {
            let b = val.as_scalar()?;
            if b.is_nan() || b <= 0.0 {
                return Err(Error::msg("the bandwidth must be positive"));
            }
            bandwidth = Some(b);
            return Ok(true);
        }
        Ok(false)
    })?;
    if names.is_empty() && groups.len() > 1 {
        names = (1..=groups.len()).map(|k| k.to_string()).collect();
    }
    fig.xticklabels = names.into_iter().enumerate().map(|(i, n)| (i as f64 + 1.0, as_typed(&n))).collect();
    fig.layers[0] = Layer::Boxes(Boxes { groups, violin, bandwidth });
    Ok(fig)
}

// ---------------------------------------------------------------- fields and surfaces

/// `(x, y, z)` from `f(Z)` or `f(X, Y, Z)` (vectors or meshgrid matrices); `z` is row-major.
fn grid_args(data: &[Matrix]) -> Result<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    let (x, y, z) = match data {
        [z] => ((1..=z.cols).map(|i| i as f64).collect::<Vec<_>>(), (1..=z.rows).map(|i| i as f64).collect::<Vec<_>>(), z),
        [x, y, z] => {
            let xv = if x.is_vector() { x.data.to_vec() } else if x.rows == z.rows && x.cols == z.cols { (0..x.cols).map(|c| x.get(0, c)).collect() } else { vec![] };
            let yv = if y.is_vector() { y.data.to_vec() } else if y.rows == z.rows && y.cols == z.cols { (0..y.rows).map(|r| y.get(r, 0)).collect() } else { vec![] };
            (xv, yv, z)
        }
        _ => return Err(Error::msg("give Z, or X, Y and Z").hint("e.g. [X, Y] = meshgrid(-2:0.1:2); contour(X, Y, X.^2 - Y.^2)")),
    };
    if z.rows < 2 || z.cols < 2 {
        return Err(Error::msg(format!("Z must be a matrix with at least 2 rows and 2 columns, got {}×{}", z.rows, z.cols)));
    }
    if x.len() != z.cols || y.len() != z.rows {
        return Err(Error::msg(format!("Z is {}×{}, so x needs {} values and y {} (got {} and {})", z.rows, z.cols, z.cols, z.rows, x.len(), y.len()))
            .hint("x runs along the columns of Z and y along the rows, as from meshgrid(x, y)"));
    }
    let mut zr = Vec::with_capacity(z.numel());
    for r in 0..z.rows {
        for c in 0..z.cols {
            zr.push(z.get(r, c));
        }
    }
    Ok((x, y, zr))
}

fn field_figure(a: Vec<Value>, kind: FieldKind) -> Result<Figure> {
    let split = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let mut data: Vec<Matrix> = a[..split].iter().map(Value::to_matrix).collect::<Result<_>>()?;
    // contour(Z, n) / contour(X, Y, Z, levels)
    let mut levels = Vec::new();
    let mut nlev: Option<usize> = None;
    if kind != FieldKind::Image && (data.len() == 2 || data.len() == 4) {
        let l = data.pop().expect("len checked");
        if l.is_scalar() {
            let n = l.data[0];
            if n.is_nan() || n > 10_000.0 {
                return Err(Error::msg(format!("the number of levels must be at most 10000, got {}", crate::value::fmt_num(n))).hint("give the levels themselves for finer control, e.g. contour(Z, [0 0.5 1])"));
            }
            nlev = Some(n.max(1.0) as usize);
        } else {
            levels = l.data.to_vec();
        }
    }
    let (x, y, z) = grid_args(&data)?;
    let mut f = Field { x, y, z, kind, levels, annotate: false, colorbar: true };
    if let Some(n) = nlev {
        let (lo, hi) = f.zrange();
        f.levels = (1..=n).map(|k| lo + (hi - lo) * k as f64 / (n + 1) as f64).collect();
    }
    let mut fig = Figure { yreverse: kind == FieldKind::Image, ..Default::default() };
    let mut no = vec!["displayname"];
    no.extend(MARKER_KEYS);
    no.extend(FACE_KEYS);
    if kind == FieldKind::Image {
        no.extend(["color", "linewidth", "linestyle"]);
        refuse_options(&a[split..], "imagesc", &no, "an image is coloured by its colormap: colormap(\"gray\"), clim([lo hi])")?;
    } else {
        refuse_options(&a[split..], if kind == FieldKind::Contour { "contour" } else { "contourf" }, &no, "its level lines take \"Color\", \"LineWidth\" and \"LineStyle\"; the colours of the levels come from the colormap")?;
    }
    let mut levels = None;
    // the field first, so that Color, LineWidth and LineStyle style its level lines
    fig.layers.push(Layer::Field(Field { x: vec![], y: vec![], z: vec![], kind, levels: vec![], annotate: false, colorbar: true }));
    apply_options(&mut fig, &a[split..], |_, key, val| {
        if key == "levels" {
            levels = Some(val.to_matrix()?);
            return Ok(true);
        }
        Ok(false)
    })?;
    if let Some(m) = levels {
        f.levels = if m.is_scalar() {
            let (lo, hi) = f.zrange();
            let n = m.data[0].max(1.0) as usize;
            (1..=n).map(|k| lo + (hi - lo) * k as f64 / (n + 1) as f64).collect()
        } else {
            m.data.to_vec()
        };
    }
    fig.layers[0] = Layer::Field(f);
    Ok(fig)
}

fn heatmap(a: Vec<Value>) -> Result<Figure> {
    let mut xl: Vec<String> = Vec::new();
    let mut yl: Vec<String> = Vec::new();
    let mut fig = Figure { yreverse: true, ..Default::default() };
    let (z, rest): (Matrix, usize) = match a.as_slice() {
        // heatmap(T, "xcol", "ycol"): counts of each combination
        [Value::Table(t), Value::Str(xc), Value::Str(yc), ..] => {
            let (xs, ys) = (category_strings(t, xc)?, category_strings(t, yc)?);
            xl = uniq_sorted(&xs);
            yl = uniq_sorted(&ys);
            let mut z = Matrix::zeros(yl.len(), xl.len());
            for (a, b) in xs.iter().zip(&ys) {
                let (i, j) = (xl.iter().position(|s| s == a).unwrap_or(0), yl.iter().position(|s| s == b).unwrap_or(0));
                z.set(j, i, z.get(j, i) + 1.0);
            }
            fig.xlabel = Some(as_typed(xc));
            fig.ylabel = Some(as_typed(yc));
            fig.title = Some("count".into());
            (z, 3)
        }
        [Value::Str(x), Value::Str(y), zv, ..] => {
            xl = labels(x);
            yl = labels(y);
            (zv.to_matrix()?, 3)
        }
        [zv, ..] => (zv.to_matrix()?, 1),
        [] => return Err(Error::msg("no data to plot")),
    };
    if xl.is_empty() {
        xl = (1..=z.cols).map(|k| k.to_string()).collect();
    }
    if yl.is_empty() {
        yl = (1..=z.rows).map(|k| k.to_string()).collect();
    }
    if xl.len() != z.cols || yl.len() != z.rows {
        return Err(Error::msg(format!("the data are {}×{} but there are {} x labels and {} y labels", z.rows, z.cols, xl.len(), yl.len())));
    }
    let mut zr = Vec::with_capacity(z.numel());
    for r in 0..z.rows {
        for c in 0..z.cols {
            zr.push(z.get(r, c));
        }
    }
    let annotate = z.numel() <= 400;
    fig.layers.push(Layer::Field(Field {
        x: (1..=z.cols).map(|k| k as f64).collect(),
        y: (1..=z.rows).map(|k| k as f64).collect(),
        z: zr,
        kind: FieldKind::Image,
        levels: vec![],
        annotate,
        colorbar: true,
    }));
    fig.xticklabels = xl.into_iter().enumerate().map(|(i, s)| (i as f64 + 1.0, as_typed(&s))).collect();
    fig.yticklabels = yl.into_iter().enumerate().map(|(i, s)| (i as f64 + 1.0, as_typed(&s))).collect();
    let mut no = vec!["color", "linewidth", "linestyle", "displayname"];
    no.extend(MARKER_KEYS);
    no.extend(FACE_KEYS);
    refuse_options(&a[rest.min(a.len())..], "heatmap", &no, "the cells are coloured by the colormap: colormap(\"hot\"), clim([lo hi])")?;
    apply_options(&mut fig, &a[rest.min(a.len())..], no_extra)?;
    Ok(fig)
}

fn category_strings(t: &Table, col: &str) -> Result<Vec<String>> {
    Ok(match t.column(col)? {
        Column::Str(v) => v.clone(),
        Column::Num(v) => v.iter().map(|x| crate::value::fmt_num(*x)).collect(),
        c @ (Column::Time(..) | Column::Complex(..)) => (0..c.len()).map(|r| c.cell(r)).collect(),
    })
}

fn uniq_sorted(v: &[String]) -> Vec<String> {
    let mut u: Vec<String> = v.to_vec();
    // numbers in numeric order, text alphabetically
    u.sort_by(|a, b| match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => a.cmp(b),
    });
    u.dedup();
    u
}

/// `plot3(x, y, z, spec, x2, y2, z2, …, options)`: lines in space, one per triple (or per
/// column of matrices), each styled by the line spec after it.
fn plot3_figure(a: Vec<Value>) -> Result<Figure> {
    let mut fig = Figure { grid: true, ..Default::default() };
    let mut zs: Vec<Vec<f64>> = Vec::new();
    let mut nums: Vec<Matrix> = Vec::new();
    let mut i = 0;
    let flush = |fig: &mut Figure, zs: &mut Vec<Vec<f64>>, nums: &mut Vec<Matrix>| -> Result<usize> {
        if nums.is_empty() {
            return Ok(0);
        }
        let [x, y, z] = <[Matrix; 3]>::try_from(std::mem::take(nums)).map_err(|v| Error::msg(format!("plot3 takes x, y and z together; got {} data argument(s) here", v.len())).hint("e.g. plot3(x, y, z) or plot3(x, y, z, \"r--\")"))?;
        let cols = |m: &Matrix| -> Vec<Vec<f64>> {
            if m.rows == 1 || m.cols == 1 { vec![m.data.to_vec()] } else { (0..m.cols).map(|c| m.data[c * m.rows..(c + 1) * m.rows].to_vec()).collect() }
        };
        let (cx, cy, cz) = (cols(&x), cols(&y), cols(&z));
        let n = cx.len().max(cy.len()).max(cz.len());
        for k in 0..n {
            let (xk, yk, zk) = (&cx[k.min(cx.len() - 1)], &cy[k.min(cy.len() - 1)], &cz[k.min(cz.len() - 1)]);
            if xk.len() != yk.len() || xk.len() != zk.len() {
                return Err(Error::msg(format!("x, y and z must have the same number of points ({}, {} and {})", xk.len(), yk.len(), zk.len())));
            }
            fig.series.push(Series { x: xk.clone(), y: yk.clone(), label: None, kind: PlotKind::Line });
            zs.push(zk.clone());
        }
        fig.styles.resize(fig.series.len(), Style::default());
        Ok(n)
    };
    while i < a.len() {
        match &a[i] {
            Value::Str(s) | Value::Char(s) if !is_option_key(s) && !s.eq_ignore_ascii_case("view") => {
                let Some(st) = parse_linespec(s) else { break };
                let added = flush(&mut fig, &mut zs, &mut nums)?;
                if added == 0 {
                    return Err(Error::msg(format!("line style \"{s}\" must follow the data it styles")).hint("e.g. plot3(x, y, z, \"r--\")"));
                }
                let n = fig.styles.len();
                fig.styles[n - added..].iter_mut().for_each(|s2| *s2 = st.clone());
            }
            Value::Str(_) | Value::Char(_) => break,
            v => {
                if nums.len() == 3 {
                    flush(&mut fig, &mut zs, &mut nums)?;
                }
                let m = axis3_data(&mut fig, nums.len(), v)?;
                nums.push(m);
            }
        }
        i += 1;
    }
    flush(&mut fig, &mut zs, &mut nums)?;
    if fig.series.is_empty() {
        return Err(Error::msg("no data to plot").hint("e.g. t = linspace(0, 10, 200); plot3(sin(t), cos(t), t)"));
    }
    curves_from_series(fig, zs, &a[i..], true)
}

/// Turn the x/y series of a figure built by `plot3`/`scatter3` (styled by the usual
/// options) into 3-D curves with heights `zs`.
fn curves_from_series(mut fig: Figure, zs: Vec<Vec<f64>>, opts: &[Value], line: bool) -> Result<Figure> {
    let mut sf = Surface { az: -37.5, el: 30.0, ..Default::default() };
    apply_options(&mut fig, opts, |_, key, val| {
        if key == "view" {
            (sf.az, sf.el) = pair(val, "view")?;
            return Ok(true);
        }
        Ok(false)
    })?;
    fig.styles.resize(fig.series.len(), Style::default());
    for ((s, st), z) in std::mem::take(&mut fig.series).into_iter().zip(std::mem::take(&mut fig.styles)).zip(zs) {
        sf.curves.push(Curve3 { x: s.x, y: s.y, z, style: st, line, label: s.label, ..Default::default() });
    }
    fig.layers.push(Layer::Surface(sf));
    fig.layer_styles.push(Style::default());
    Ok(fig)
}

/// `scatter3(x, y, z, s, c, marker, "filled", options)`: points in space. `s` is the marker
/// area in points² (one or one per point), `c` one colour or one value per point (colormap).
fn scatter3_figure(a: Vec<Value>) -> Result<Figure> {
    refuse_options(&a, "scatter3", &["linewidth", "linestyle"], "scatter3 draws points, without lines; size them with \"MarkerSize\"")?;
    let mut nums: Vec<&Value> = Vec::new();
    let mut i = 0;
    let mut spec = Style::default();
    let mut filled = false;
    let mut color: Option<String> = None;
    while i < a.len() {
        match &a[i] {
            Value::Str(s) | Value::Char(s) if s.eq_ignore_ascii_case("filled") => filled = true,
            Value::Str(s) | Value::Char(s) if !is_option_key(s) && !s.eq_ignore_ascii_case("view") => {
                if nums.len() == 4 && color.is_none() && parse_color(s).is_some() && s.len() > 1 {
                    color = parse_color(s);
                } else {
                    spec = parse_linespec(s).ok_or_else(|| Error::msg(format!("unknown marker or colour \"{s}\"")).hint("e.g. scatter3(x, y, z, 36, \"r\", \"^\", \"filled\")"))?;
                }
            }
            Value::Str(_) | Value::Char(_) => break,
            v => nums.push(v),
        }
        i += 1;
    }
    if nums.len() < 3 {
        return Err(Error::msg("scatter3 needs x, y and z").hint("e.g. scatter3(randn(50, 1), randn(50, 1), randn(50, 1))"));
    }
    let mut times = Figure::default();
    let (x, y, z) = (axis3_data(&mut times, 0, nums[0])?.data, axis3_data(&mut times, 1, nums[1])?.data, axis3_data(&mut times, 2, nums[2])?.data);
    if x.len() != y.len() || x.len() != z.len() {
        return Err(Error::msg(format!("x, y and z must have the same number of points ({}, {} and {})", x.len(), y.len(), z.len())));
    }
    let n = x.len();
    let sizes = match nums.get(3) {
        Some(v) => {
            let m = v.to_matrix()?;
            if !(m.numel() == 1 || m.numel() == n || m.numel() == 0) {
                return Err(Error::msg(format!("give one marker size or one per point ({n}), got {}", m.numel())));
            }
            m.data.into_vec()
        }
        None => vec![],
    };
    let mut values = vec![];
    let mut rgb = vec![];
    if let Some(c) = nums.get(4) {
        let m = c.to_matrix()?;
        if m.rows == n && m.cols == 3 && n > 1 && !is_text(c) {
            // one RGB row per point, 0–1
            rgb = (0..n)
                .map(|r| {
                    let ch = |k: usize| (m.get(r, k).clamp(0.0, 1.0) * 255.0).round() as u8;
                    format!("#{:02x}{:02x}{:02x}", ch(0), ch(1), ch(2))
                })
                .collect();
        } else if m.numel() == n && !(m.rows == 1 && m.cols == 3 && n != 3) {
            values = m.data.to_vec();
        } else {
            color = Some(colors_of(c)?.into_iter().next().map(|c| c.0).ok_or_else(|| Error::msg("give one colour or one value per point"))?);
        }
    }
    if nums.len() > 5 {
        return Err(Error::msg("scatter3 takes x, y, z, sizes and colours, then options"));
    }
    if spec.color.is_none() {
        spec.color = color;
    }
    spec.dash = None;
    let mut fig = Figure { grid: true, xtime: times.xtime, ytime: times.ytime, ztime: times.ztime, ..Default::default() };
    fig.series.push(Series { x: x.to_vec(), y: y.to_vec(), label: None, kind: PlotKind::Scatter });
    fig.styles.push(spec);
    let mut out = curves_from_series(fig, vec![z.to_vec()], &a[i..], false)?;
    if let Some(Layer::Surface(sf)) = out.layers.last_mut() {
        let c = &mut sf.curves[0];
        (c.sizes, c.values, c.rgb, c.filled) = (sizes, values, rgb, filled);
    }
    Ok(out)
}

/// X, Y and Z of the same size where X and Y are not a meshgrid (rows of X alike, columns of
/// Y alike): the points of a parametric surface, row by row.
fn parametric(data: &[Matrix]) -> Option<Surface> {
    let [x, y, z] = data else { return None };
    let (r, c) = (z.rows, z.cols);
    if r < 2 || c < 2 || (x.rows, x.cols) != (r, c) || (y.rows, y.cols) != (r, c) {
        return None;
    }
    let rows_alike = (1..r).all(|i| (0..c).all(|j| x.get(i, j) == x.get(0, j)));
    let cols_alike = (1..c).all(|j| (0..r).all(|i| y.get(i, j) == y.get(i, 0)));
    if rows_alike && cols_alike {
        return None;
    }
    let flat = |m: &Matrix| (0..r).flat_map(|i| (0..c).map(move |j| m.get(i, j))).collect::<Vec<f64>>();
    Some(Surface { x: flat(x), y: flat(y), z: flat(z), pgrid: Some((r, c)), ..Default::default() })
}

/// `surf(X, Y, Z, options)` as a figure.
pub(crate) fn surf_figure(a: Vec<Value>) -> Result<Figure> {
    surface(a, false)
}

/// Data argument `k` (0: x, 1: y, 2: z) of a 3-D plot as numbers; datetimes and durations
/// become seconds and make that axis a time axis.
fn axis3_data(fig: &mut Figure, k: usize, v: &Value) -> Result<Matrix> {
    match v {
        Value::Time(t) => {
            let slot = match k % 3 {
                0 => &mut fig.xtime,
                1 => &mut fig.ytime,
                _ => &mut fig.ztime,
            };
            set_time(slot, Some(t.kind), ["x", "y", "z"][k % 3])?;
            Ok(t.local())
        }
        v => v.to_matrix(),
    }
}

fn surface(a: Vec<Value>, mesh: bool) -> Result<Figure> {
    let split = a.iter().position(|v| matches!(v, Value::Str(_))).unwrap_or(a.len());
    let mut fig = Figure::default();
    // surf(Z) has its heights as the only data argument
    let z_only = split == 1;
    let mut data: Vec<Matrix> = a[..split].iter().enumerate().map(|(k, v)| axis3_data(&mut fig, if z_only { 2 } else { k }, v)).collect::<Result<_>>()?;
    // surf(Z, C) / surf(X, Y, Z, C): the faces coloured by C instead of by height
    let c = if data.len() == 2 || data.len() == 4 { data.pop() } else { None };
    let mut sf = match parametric(&data) {
        Some(sf) => sf,
        None => {
            let (x, y, z) = grid_args(&data)?;
            Surface { x, y, z, ..Default::default() }
        }
    };
    if let (Some(c), Some(z)) = (c, data.last()) {
        if (c.rows, c.cols) != (z.rows, z.cols) {
            return Err(Error::msg(format!("C is {}×{} but Z is {}×{}", c.rows, c.cols, z.rows, z.cols)).hint("give one colour value per point of Z"));
        }
        sf.cdata = (0..c.rows).flat_map(|r| (0..c.cols).map(move |k| (r, k))).map(|(r, k)| c.get(r, k)).collect();
    }
    (sf.mesh, sf.az, sf.el) = (mesh, -37.5, 30.0);
    refuse_surface_options(&a[split..], if mesh { "mesh" } else { "surf" })?;
    apply_options(&mut fig, &a[split..], |_, key, val| surface_option(&mut sf, key, val))?;
    fig.layers.push(Layer::Surface(sf));
    Ok(fig)
}

/// Options a surface has no use for (`surf`, `mesh`, `trisurf`, `trimesh`).
fn refuse_surface_options(opts: &[Value], what: &str) -> Result<()> {
    refuse_options(opts, what, &["color", "linestyle", "marker", "markersize", "displayname"], "a surface takes \"FaceColor\", \"FaceAlpha\", \"EdgeColor\" and \"LineWidth\"")
}

/// `"View"`, `"FaceColor"`, `"FaceAlpha"`, `"EdgeColor"` and `"LineWidth"` of a surface.
fn surface_option(sf: &mut Surface, key: &str, val: &Value) -> Result<bool> {
    let word = val.text().map(str::to_lowercase);
    match key {
        "view" => (sf.az, sf.el) = pair(val, "view")?,
        "facealpha" => sf.alpha = Some(face_alpha(val)?),
        // "flat" and "interp": coloured by the colour scale, as without the option
        "facecolor" => match word.as_deref() {
            Some("flat" | "interp") => sf.fill = None,
            Some("none") => sf.mesh = true,
            _ => sf.fill = Some(color_arg(val, "FaceColor")?),
        },
        "edgecolor" => {
            sf.edge = match word.as_deref() {
                Some("flat" | "interp") => None,
                _ => Some(color_arg(val, "EdgeColor")?),
            }
        }
        "linewidth" => sf.edge_width = Some(val.as_scalar()?.clamp(0.1, 20.0)),
        _ => return Ok(false),
    }
    Ok(true)
}

/// `fill(x, y, c, options)` (and `patch` in 2-D): filled polygons.
pub(crate) fn fill_figure(a: &[Value]) -> Result<Figure> {
    let (Some(x), Some(y)) = (a.first(), a.get(1)) else {
        return Err(Error::msg("give fill(x, y) or fill(x, y, c)").hint("e.g. fill([0 1 0.5], [0 0 1], \"r\")"));
    };
    let (x, y) = (x.to_matrix()?, y.to_matrix()?);
    if x.rows != y.rows || x.cols != y.cols {
        return Err(Error::msg(format!("x is {}×{} but y is {}×{}", x.rows, x.cols, y.rows, y.cols)));
    }
    let mut rest = &a[2..];
    let mut face = None;
    if let Some(c) = rest.first() {
        let is_key = matches!(c, Value::Str(s) | Value::Char(s) if is_option_key(s) || s.eq_ignore_ascii_case("facealpha") || s.eq_ignore_ascii_case("edgecolor") || s.eq_ignore_ascii_case("facecolor"));
        if !is_key {
            face = Some(color_arg(c, "fill's colour")?);
            rest = &rest[1..];
        }
    }
    refuse_options(rest, "a filled shape", &MARKER_KEYS, "a filled shape has no markers; its outline takes \"EdgeColor\", \"LineWidth\" and \"LineStyle\"")?;
    let o = polygon_options(rest)?;
    let shapes = if x.rows == 1 || x.cols == 1 {
        vec![(x.data.into_vec(), y.data.into_vec())]
    } else {
        (0..x.cols).map(|c| (x.data[c * x.rows..(c + 1) * x.rows].to_vec(), y.data[c * y.rows..(c + 1) * y.rows].to_vec())).collect()
    };
    let face = o.face.or(face);
    let mut fig = Figure { grid: true, ..Default::default() };
    let alpha = if face.as_deref() == Some("none") { 0.0 } else { o.face_alpha.unwrap_or(1.0) };
    let edge = o.edge.or_else(|| Some("nm:ink".into()));
    fig.layers.push(Layer::Polygons(crate::plot::Polygons { shapes, values: None, face_alpha: alpha, edge, label: o.label, colorbar: false }));
    fig.layer_styles.push(Style { color: face.filter(|c| c != "none"), ..Default::default() });
    apply_image_options(&mut fig, &o.rest)?;
    Ok(fig)
}

/// A `"FaceAlpha"` value: 0 (clear) to 1 (opaque).
pub(crate) fn face_alpha(v: &Value) -> Result<f64> {
    let a = v.as_scalar().map_err(|_| Error::msg("FaceAlpha is a number from 0 (clear) to 1 (opaque)"))?;
    if !(0.0..=1.0).contains(&a) {
        return Err(Error::msg(format!("FaceAlpha is between 0 and 1, got {}", crate::value::fmt_num(a))));
    }
    Ok(a)
}

/// Triangles `T` (m×3, rows of 1-based point numbers, as `delaunay` gives them) for `n` points.
fn triangles_of(v: &Value, n: usize) -> Result<Vec<[usize; 3]>> {
    let t = v.to_matrix()?;
    if t.cols != 3 {
        return Err(Error::msg(format!("the triangles must be an m×3 matrix of point numbers, got {}×{}", t.rows, t.cols)).hint("T = delaunay(x, y) gives them"));
    }
    (0..t.rows)
        .map(|r| {
            let k = |c: usize| -> Result<usize> {
                let v = t.get(r, c);
                if v.fract() != 0.0 || v < 1.0 || v > n as f64 {
                    return Err(Error::msg(format!("triangle {} names point {}, but there are {n} points", r + 1, crate::value::fmt_num(v))));
                }
                Ok(v as usize - 1)
            };
            Ok([k(0)?, k(1)?, k(2)?])
        })
        .collect()
}

/// The numbers before the first text argument, and where the text starts.
fn leading_numbers(a: &[Value]) -> Result<(Vec<Matrix>, usize)> {
    let split = a.iter().position(is_text).unwrap_or(a.len());
    Ok((a[..split].iter().map(Value::to_matrix).collect::<Result<_>>()?, split))
}

/// A line spec right after the data (`triplot(T, x, y, "r-")`), then options.
fn spec_then_options(a: &[Value], at: usize) -> (Option<Style>, usize) {
    match a.get(at) {
        Some(Value::Str(s) | Value::Char(s)) if !is_option_key(s) && !s.eq_ignore_ascii_case("view") => match parse_linespec(s) {
            Some(st) => (Some(st), at + 1),
            None => (None, at),
        },
        _ => (None, at),
    }
}

/// The points (n×2 or n×3) and triangles of a triangulation object (`delaunayTriangulation`,
/// `triangulation`), if `v` is one.
fn triangulation_parts(v: &Value) -> Option<(Matrix, Matrix)> {
    let Value::Handle(h) = v else { return None };
    let h = h.borrow();
    let crate::handles::Handle::Object(o) = &*h else { return None };
    if !matches!(o.0.class(), "delaunayTriangulation" | "triangulation") {
        return None;
    }
    Some((o.0.property("Points")?.to_matrix().ok()?, o.0.property("ConnectivityList")?.to_matrix().ok()?))
}

/// `f(TR, …)` as `f(T, x, y[, z], …)`: a triangulation object first is replaced by its
/// triangles and the columns of its points.
fn expand_triangulation(mut a: Vec<Value>) -> Vec<Value> {
    if let Some((p, t)) = a.first().and_then(triangulation_parts) {
        let cols: Vec<Value> = (0..p.cols).map(|c| Value::Num(Matrix::col_vec(p.data[c * p.rows..(c + 1) * p.rows].to_vec()))).collect();
        a.splice(0..1, std::iter::once(Value::Num(t)).chain(cols));
    }
    a
}

/// `triangulation(T, P)` / `triangulation(T, x, y[, z])`: triangles over points in the plane or in space.
#[derive(Clone, Debug)]
struct Triangulation {
    points: Matrix,
    tri: Matrix,
}

impl crate::handles::Object for Triangulation {
    fn class(&self) -> &'static str {
        "triangulation"
    }
    fn display(&self, name: &str) -> String {
        format!("{name} =\n  triangulation with properties:\n\n              Points: [{}×{} double]\n    ConnectivityList: [{}×3 double]\n", self.points.rows, self.points.cols, self.tri.rows)
    }
    fn describe(&self) -> String {
        format!("triangulation, {} points, {} triangles", self.points.rows, self.tri.rows)
    }
    fn property(&self, name: &str) -> Option<Value> {
        match name {
            "Points" => Some(Value::Num(self.points.clone())),
            "ConnectivityList" => Some(Value::Num(self.tri.clone())),
            _ => None,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn triangulation(a: Vec<Value>) -> Result<Value> {
    let d: Vec<Matrix> = a.iter().map(Value::to_matrix).collect::<Result<_>>()?;
    let (t, points) = match d.as_slice() {
        [t, p] if p.cols == 2 || p.cols == 3 => (t, p.clone()),
        [t, cols @ ..] if (2..=3).contains(&cols.len()) => {
            let n = cols[0].numel();
            if cols.iter().any(|c| c.numel() != n) {
                return Err(Error::msg("x, y and z must have the same number of points"));
            }
            (t, Matrix::new(n, cols.len(), cols.iter().flat_map(|c| c.data.iter().copied()).collect()))
        }
        _ => return Err(Error::msg("give triangulation(T, P) with P an n×2 or n×3 matrix of points, or triangulation(T, x, y, z)").hint("TR = triangulation([1 2 3], [0 0; 1 0; 0 1])")),
    };
    triangles_of(&Value::Num(t.clone()), points.rows)?;
    Ok(crate::handles::object_val(Triangulation { points, tri: t.clone() }))
}

/// `triplot(T, x, y, spec, options)`: the edges of the triangles, as one line.
fn triplot(a: Vec<Value>) -> Result<Figure> {
    let from_object = a.first().and_then(triangulation_parts).is_some_and(|(p, _)| p.cols == 3);
    let a = expand_triangulation(a);
    let (d, split) = leading_numbers(&a)?;
    // a triangulation in space: its x and y
    let d = if from_object { d[..3].to_vec() } else { d };
    let [t, x, y] = d.as_slice() else {
        return Err(Error::msg("give triplot(T, x, y)").hint("x = rand(20, 1); y = rand(20, 1); triplot(delaunay(x, y), x, y)"));
    };
    if x.numel() != y.numel() {
        return Err(Error::msg(format!("x and y must have the same number of points ({} and {})", x.numel(), y.numel())));
    }
    let tri = triangles_of(&Value::Num(t.clone()), x.numel())?;
    // each edge once, pieces apart (NaN breaks the line)
    let mut edges: Vec<(usize, usize)> = tri.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
    edges.sort_unstable();
    edges.dedup();
    let (mut ex, mut ey) = (Vec::with_capacity(3 * edges.len()), Vec::with_capacity(3 * edges.len()));
    for (p, q) in edges {
        ex.extend([x.data[p], x.data[q], f64::NAN]);
        ey.extend([y.data[p], y.data[q], f64::NAN]);
    }
    let (spec, at) = spec_then_options(&a, split);
    let mut fig = Figure { axis_equal: true, ..Default::default() };
    fig.series.push(Series { x: ex, y: ey, label: None, kind: PlotKind::Line });
    fig.styles.push(spec.unwrap_or_default());
    apply_options(&mut fig, &a[at..], no_extra)?;
    Ok(fig)
}

/// `trisurf(T, x, y, z)` / `trimesh(T, x, y[, z])`: a surface of triangles.
fn trisurf(a: Vec<Value>, mesh: bool) -> Result<Figure> {
    let name = if mesh { "trimesh" } else { "trisurf" };
    let a = expand_triangulation(a);
    let (d, split) = leading_numbers(&a)?;
    let (t, x, y, z) = match d.as_slice() {
        [t, x, y, z] => (t, x, y, z.data.to_vec()),
        [t, x, y] if mesh => (t, x, y, vec![0.0; x.numel()]),
        _ => return Err(Error::msg(format!("give {name}(T, x, y, z)")).hint(format!("x = rand(30, 1); y = rand(30, 1); {name}(delaunay(x, y), x, y, x .* y)"))),
    };
    let n = x.numel();
    if y.numel() != n || z.len() != n {
        return Err(Error::msg(format!("x, y and z must have the same number of points ({n}, {} and {})", y.numel(), z.len())));
    }
    let tri = triangles_of(&Value::Num(t.clone()), n)?;
    let mut sf = Surface { x: x.data.to_vec(), y: y.data.to_vec(), z, mesh, az: -37.5, el: 30.0, tri, ..Default::default() };
    let mut fig = Figure::default();
    refuse_surface_options(&a[split..], name)?;
    apply_options(&mut fig, &a[split..], |_, key, val| surface_option(&mut sf, key, val))?;
    fig.layers.push(Layer::Surface(sf));
    Ok(fig)
}

/// `tetramesh(T, X[, c], options)`: the outside of a mesh of tetrahedra (T m×4 point numbers,
/// X n×3 points) coloured by `c`, one value per point (or per tetrahedron, averaged onto the
/// points); with "SliceX", "SliceY" or "SliceZ" the cuts at those planes instead.
fn tetramesh(a: Vec<Value>) -> Result<Figure> {
    let (d, split) = leading_numbers(&a)?;
    let (t, x, c) = match d.as_slice() {
        [t, x] => (t, x, None),
        [t, x, c] => (t, x, Some(c)),
        _ => return Err(Error::msg("give tetramesh(T, X) or tetramesh(T, X, c)").hint("T: m×4 point numbers, X: n×3 points, c: one value per point")),
    };
    if x.cols != 3 || (t.cols != 4 && t.cols != 10) {
        return Err(Error::msg(format!("tetramesh needs T as m×4 (or m×10) point numbers and X as n×3 points, got {}×{} and {}×{}", t.rows, t.cols, x.rows, x.cols)));
    }
    let n = x.rows;
    let p: Vec<[f64; 3]> = (0..n).map(|r| [x.get(r, 0), x.get(r, 1), x.get(r, 2)]).collect();
    let rows: Vec<Vec<f64>> = (0..t.rows).map(|r| (0..t.cols).map(|c| t.get(r, c)).collect()).collect();
    let (tets, per) = tets_of(&rows, n, "tetrahedron")?;
    // one value per point, or per tetrahedron (each drawn flat in its value); a point count wins a tie
    let (c, flat): (Vec<f64>, bool) = match c {
        None => (vec![], false),
        Some(c) if c.numel() == n => (c.data.to_vec(), false),
        Some(c) if c.numel() == t.rows => ((0..tets.len()).map(|k| c.data[k / per]).collect(), true),
        Some(c) => return Err(Error::msg(format!("give one value per point ({n}) or per tetrahedron ({}), got {}", t.rows, c.numel()))),
    };
    let mut fig = Figure { grid: true, ..Default::default() };
    let mut parts = SolidParts::default();
    apply_options(&mut fig, &a[split..], |_, key, val| parts.option(key, val))?;
    if !parts.slices.is_empty() && c.is_empty() {
        return Err(Error::msg("slices show values: give tetramesh(T, X, c, \"SliceX\", x0)"));
    }
    parts.flat = flat;
    parts.draw(&mut fig, &p, &tets, &c, None);
    Ok(fig)
}

type P3 = [f64; 3];
/// A point and a normal.
type PointNormal = (P3, P3);
/// Points, and elements as rows of 1-based point numbers.
type MeshRows = (Vec<P3>, Vec<Vec<f64>>);

/// Elements as rows of 1-based point numbers, 4 (linear) or 10 (quadratic) per element, as
/// linear tetrahedra (0-based) and how many of those each element became.
fn tets_of(rows: &[Vec<f64>], n: usize, what: &str) -> Result<(Vec<[usize; 4]>, usize)> {
    let mut lin = Vec::new();
    let mut quad = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let k = |v: f64| -> Result<usize> {
            if v.fract() != 0.0 || v < 1.0 || v > n as f64 {
                return Err(Error::msg(format!("{what} {} names point {}, but there are {n} points", r + 1, crate::value::fmt_num(v))));
            }
            Ok(v as usize - 1)
        };
        let ks: Vec<usize> = row.iter().map(|&v| k(v)).collect::<Result<_>>()?;
        match ks.len() {
            4 => lin.push([ks[0], ks[1], ks[2], ks[3]]),
            10 => quad.push(std::array::from_fn::<usize, 10, _>(|i| ks[i])),
            m => return Err(Error::msg(format!("a tetrahedron has 4 (or 10) points, not {m}"))),
        }
    }
    if quad.is_empty() {
        Ok((lin, 1))
    } else {
        Ok((crate::plot::tets::split_quadratic(&quad), 8))
    }
}

/// The options of the plots of solids (`tetramesh`, `pdeplot3D`, `pdegplot`, `pdemesh`): slice
/// planes, the view, outlines of the mesh and labels of the faces.
#[derive(Default)]
struct SolidParts {
    slices: Vec<(usize, f64)>,
    view: Option<(f64, f64)>,
    mesh: Option<bool>,
    face_labels: bool,
    data: Option<Value>,
    /// `c` holds one value per tetrahedron, each drawn flat.
    flat: bool,
    /// `"FaceAlpha"`.
    alpha: Option<f64>,
}

impl SolidParts {
    fn option(&mut self, key: &str, val: &Value) -> Result<bool> {
        let on = |v: &Value| -> Result<bool> {
            match v.text().map(|t| t.to_lowercase()) {
                Some(t) if t == "on" => Ok(true),
                Some(t) if t == "off" => Ok(false),
                _ => v.as_scalar().map(|x| x != 0.0).map_err(|_| Error::msg(format!("\"{key}\" is \"on\" or \"off\""))),
            }
        };
        match key {
            "slicex" | "slicey" | "slicez" => {
                let axis = (key.as_bytes()[5] - b'x') as usize;
                self.slices.extend(val.to_matrix()?.data.iter().map(|&v| (axis, v)));
            }
            "view" => self.view = Some(pair(val, "view")?),
            "mesh" => self.mesh = Some(on(val)?),
            "facelabels" => self.face_labels = on(val)?,
            "colormapdata" => self.data = Some(val.clone()),
            "facealpha" => self.alpha = Some(face_alpha(val)?),
            // accepted as in MATLAB, not drawn
            "edgelabels" | "celllabels" | "vertexlabels" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The outside coloured by `c` (or slices through the mesh), or with no values one shaded
    /// grey with the faces' `regions` outlined.
    fn draw(&self, fig: &mut Figure, p: &[[f64; 3]], tets: &[[usize; 4]], c: &[f64], outside: Option<(&[[usize; 3]], &[usize])>) {
        let mut layers: Vec<Surface> = if self.slices.is_empty() {
            let mut sf = if self.flat { crate::plot::tets::surface_by_element(p, tets, c) } else { crate::plot::tets::surface(p, tets, c) };
            if let Some((tri, regions)) = outside {
                sf.tri = tri.to_vec();
                sf.regions = regions.to_vec();
            }
            if c.is_empty() {
                sf.fill = Some("#b8c2cc".into());
                if sf.regions.is_empty() {
                    sf.regions = vec![0; sf.tri.len()];
                }
            }
            sf.smooth = self.mesh == Some(false) || (self.mesh.is_none() && !c.is_empty());
            vec![sf]
        } else {
            let cut = if self.flat { crate::plot::tets::slice_by_element } else { crate::plot::tets::slice };
            self.slices.iter().map(|&(axis, at)| cut(p, tets, c, axis, at)).collect()
        };
        if self.face_labels {
            if let (Some((tri, regions)), Some(first)) = (outside, layers.first_mut()) {
                // each face's label at the middle of its triangle nearest the face's centre (on a
                // curved face the centre itself lies inside the solid)
                // per face: area, area-weighted centre, and each triangle's middle and normal
                let mut acc: std::collections::BTreeMap<usize, (f64, P3, Vec<PointNormal>)> = std::collections::BTreeMap::new();
                for (t, &f) in tri.iter().zip(regions) {
                    let (a, b, cc) = (p[t[0]], p[t[1]], p[t[2]]);
                    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let v = [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]];
                    let area = ((u[1] * v[2] - u[2] * v[1]).powi(2) + (u[2] * v[0] - u[0] * v[2]).powi(2) + (u[0] * v[1] - u[1] * v[0]).powi(2)).sqrt();
                    let mid = [(a[0] + b[0] + cc[0]) / 3.0, (a[1] + b[1] + cc[1]) / 3.0, (a[2] + b[2] + cc[2]) / 3.0];
                    let e = acc.entry(f).or_insert((0.0, [0.0; 3], vec![]));
                    e.0 += area;
                    (0..3).for_each(|k| e.1[k] += area * mid[k]);
                    e.2.push((mid, [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]));
                }
                let faces: Vec<(usize, PointNormal)> = acc
                    .into_iter()
                    .filter(|(f, e)| *f > 0 && e.0 > 0.0)
                    .map(|(f, (w, sum, mids))| {
                        let centre = sum.map(|v| v / w);
                        let d = |q: &[f64; 3]| (0..3).map(|k| (q[k] - centre[k]).powi(2)).sum::<f64>();
                        let at = mids.into_iter().min_by(|a, b| d(&a.0).total_cmp(&d(&b.0))).unwrap_or((centre, [0.0; 3]));
                        (f, at)
                    })
                    .collect();
                first.labels = faces.into_iter().map(|(f, (at, normal))| (at, normal, format!("F{f}"))).collect();
            }
        }
        for sf in &mut layers {
            (sf.az, sf.el) = self.view.unwrap_or((-37.5, 30.0));
            sf.alpha = self.alpha;
        }
        fig.layers.extend(layers.into_iter().map(Layer::Surface));
    }
}

/// The mesh of a 3-D PDE model, of its results, or a mesh struct (Nodes 3×Np, Elements 4×Ne
/// or 10×Ne): points and element rows. None when the value holds no 3-D mesh.
fn solid_mesh(v: &Value) -> Option<Result<MeshRows>> {
    let mesh = match v {
        Value::Struct(s) => s.get(0, "Mesh").cloned().unwrap_or_else(|| v.clone()),
        Value::Handle(h) => match &*h.borrow() {
            crate::handles::Handle::Object(o) => o.0.property("Mesh")?,
            _ => return None,
        },
        _ => return None,
    };
    let Value::Struct(ms) = &mesh else { return None };
    let nodes = ms.get(0, "Nodes")?.to_matrix().ok()?;
    if nodes.rows != 3 {
        return None;
    }
    Some((|| {
        let el = ms.get(0, "Elements").ok_or_else(|| Error::msg("the mesh has no Elements"))?.to_matrix()?;
        let p = (0..nodes.cols).map(|c| [nodes.get(0, c), nodes.get(1, c), nodes.get(2, c)]).collect();
        let rows = (0..el.cols).map(|c| (0..el.rows).map(|r| el.get(r, c)).collect()).collect();
        Ok((p, rows))
    })())
}

/// `pdeplot3D(model or results or mesh, "ColorMapData", u)` and `pdeplot3D(nodes, elements, …)`;
/// also `pdegplot` and `pdemesh` of a 3-D model (`which`). None when the first argument is no
/// 3-D model, results or mesh, so the 2-D functions go on.
pub(crate) fn solid_plot(a: &[Value], which: &str) -> Option<Result<Figure>> {
    let first = a.first()?;
    let (p, rows, start) = match solid_mesh(first) {
        Some(Ok((p, rows))) => (p, rows, 1),
        Some(Err(e)) => return Some(Err(e)),
        None => {
            // a model with 3-D geometry but no mesh yet: pdegplot draws the geometry's faces
            if which == "pdegplot" {
                if let Some(g) = crate::pde::geometry_surface(first) {
                    return Some(g.and_then(|g| {
                        let mut fig = Figure { grid: true, axis_equal: true, ..Default::default() };
                        let mut parts = SolidParts { mesh: Some(false), ..Default::default() };
                        apply_options(&mut fig, &a[1..], |_, key, val| parts.option(key, val))?;
                        if parts.data.is_some() || !parts.slices.is_empty() {
                            return Err(Error::msg("pdegplot draws the geometry; values and slices go to pdeplot3D"));
                        }
                        parts.draw(&mut fig, &g.nodes, &[], &[], Some((g.tris.as_slice(), g.face.as_slice())));
                        Ok(fig)
                    }));
                }
            }
            if let Some(Err(e)) = crate::pde::boundary_surface(first) {
                return Some(Err(e));
            }
            if which != "pdeplot3D" {
                return None;
            }
            // pdeplot3D(nodes, elements, …), 3×Np and 4×Ne or 10×Ne as in MATLAB
            let (Some(Ok(nodes)), Some(Ok(el))) = (a.first().map(|v| v.to_matrix()), a.get(1).map(|v| v.to_matrix())) else {
                return Some(Err(Error::msg("give pdeplot3D(model, …), pdeplot3D(results.Mesh, …) or pdeplot3D(nodes, elements, …)")));
            };
            if nodes.rows != 3 {
                return Some(Err(Error::msg(format!("pdeplot3D(nodes, elements): nodes are 3×Np, got {}×{}", nodes.rows, nodes.cols))));
            }
            let p = (0..nodes.cols).map(|c| [nodes.get(0, c), nodes.get(1, c), nodes.get(2, c)]).collect();
            let rows = (0..el.cols).map(|c| (0..el.rows).map(|r| el.get(r, c)).collect()).collect();
            (p, rows, 2)
        }
    };
    Some((|| {
        let n = p.len();
        let (tets, per) = tets_of(&rows, n, "element")?;
        let mut fig = Figure { grid: true, axis_equal: true, ..Default::default() };
        let mut parts = SolidParts::default();
        apply_options(&mut fig, &a[start..], |_, key, val| parts.option(key, val))?;
        if which != "pdeplot3D" && parts.data.is_some() {
            return Err(Error::msg(format!("{which} draws the geometry or mesh; values go to pdeplot3D(…, \"ColorMapData\", u)")));
        }
        let c: Vec<f64> = match &parts.data {
            None => vec![],
            Some(u) => {
                let u = u.to_matrix()?;
                if u.numel() == n {
                    u.data.to_vec()
                } else if u.numel() == rows.len() {
                    // one value per element (a material, an error estimate), each drawn flat
                    parts.flat = true;
                    (0..tets.len()).map(|k| u.data[k / per]).collect()
                } else {
                    return Err(Error::msg(format!("ColorMapData needs one value per node ({n}) or per element ({}), got {}", rows.len(), u.numel()))
                        .hint("results.NodalSolution(:, i) for equation i of a system"));
                }
            }
        };
        if !parts.slices.is_empty() && c.is_empty() {
            return Err(Error::msg(format!("slices show values: give {which}(…, \"ColorMapData\", u, \"SliceZ\", z0)")));
        }
        // the faces of the geometry, from the model (pdegplot's labels, outlines between faces)
        let surf = crate::pde::boundary_surface(first).and_then(|s| s.ok());
        let geometry = surf.as_ref().filter(|s| s.face.iter().any(|&f| f > 0));
        if which == "pdemesh" {
            parts.mesh = Some(true);
        } else if which == "pdegplot" {
            parts.mesh = Some(false);
        }
        if parts.face_labels && geometry.is_none() {
            return Err(Error::msg("FaceLabels need the model (its geometry numbers the faces)"));
        }
        let outside = geometry.filter(|_| which != "pdemesh" && c.is_empty()).map(|s| (s.tris.as_slice(), s.face.as_slice()));
        parts.draw(&mut fig, &p, &tets, &c, outside);
        Ok(fig)
    })())
}

/// `quiver3(x, y, z, u, v, w[, scale], spec, options)`: arrows in space, as one line of
/// pieces (shaft and two barbs each).
fn quiver3(a: Vec<Value>) -> Result<Figure> {
    let (d, split) = leading_numbers(&a)?;
    let (m, scale) = match d.len() {
        6 => (&d[..], 1.0),
        7 => (&d[..6], d[6].as_scalar().ok_or_else(|| Error::msg("the scale must be a number"))?),
        _ => return Err(Error::msg("give quiver3(x, y, z, u, v, w) or quiver3(x, y, z, u, v, w, scale)").hint("[X, Y] = meshgrid(-1:0.5:1); quiver3(X, Y, 0*X, -Y, X, 0.5 + 0*X)")),
    };
    let n = m[0].numel();
    if m.iter().any(|v| v.numel() != n) {
        let sizes: Vec<String> = m.iter().map(|v| v.numel().to_string()).collect();
        return Err(Error::msg(format!("x, y, z, u, v and w must have the same number of elements (got {})", sizes.join(", "))));
    }
    let at = |k: usize, i: usize| m[k].data[i];
    // automatic scale: the longest arrow about as long as the spacing between points
    let span = |k: usize| {
        let (lo, hi) = m[k].data.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        if hi > lo { hi - lo } else { 0.0 }
    };
    let diag = (span(0).powi(2) + span(1).powi(2) + span(2).powi(2)).sqrt();
    let longest = (0..n).map(|i| (at(3, i).powi(2) + at(4, i).powi(2) + at(5, i).powi(2)).sqrt()).filter(|v| v.is_finite()).fold(0.0, f64::max);
    let factor = if scale <= 0.0 || longest == 0.0 || diag == 0.0 {
        1.0
    } else {
        scale * 0.9 * diag / (n as f64).cbrt().max(1.0) / longest
    };
    let (mut xs, mut ys, mut zs) = (Vec::with_capacity(8 * n), Vec::with_capacity(8 * n), Vec::with_capacity(8 * n));
    for i in 0..n {
        let p = [at(0, i), at(1, i), at(2, i)];
        let d = [at(3, i) * factor, at(4, i) * factor, at(5, i) * factor];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if !(len.is_finite() && p.iter().all(|v| v.is_finite())) || len == 0.0 {
            continue;
        }
        let tip = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
        // barbs in the plane of the arrow and the vertical (or the x axis for an upright arrow)
        let u = [d[0] / len, d[1] / len, d[2] / len];
        let up = if u[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let c = [u[1] * up[2] - u[2] * up[1], u[2] * up[0] - u[0] * up[2], u[0] * up[1] - u[1] * up[0]];
        let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let side = [c[0] / cl, c[1] / cl, c[2] / cl];
        let (h, wd) = (0.25 * len, 0.1 * len);
        let barb = |s: f64| [0, 1, 2].map(|k| tip[k] - h * u[k] + s * wd * side[k]);
        let (l, r) = (barb(1.0), barb(-1.0));
        for q in [p, tip, [f64::NAN; 3], l, tip, r, [f64::NAN; 3]] {
            xs.push(q[0]);
            ys.push(q[1]);
            zs.push(q[2]);
        }
    }
    let (spec, at) = spec_then_options(&a, split);
    let mut fig = Figure { grid: true, ..Default::default() };
    fig.series.push(Series { x: xs, y: ys, label: None, kind: PlotKind::Line });
    fig.styles.push(spec.unwrap_or_default());
    curves_from_series(fig, vec![zs], &a[at..], true)
}

/// `contour3(Z)` / `contour3(X, Y, Z[, n or levels])`: the level lines drawn at their heights,
/// each coloured by its level.
fn contour3(a: Vec<Value>) -> Result<Figure> {
    let view = a.iter().position(|v| v.text().is_some_and(|s| s.eq_ignore_ascii_case("view")));
    let (rest, view) = match view {
        Some(k) if k + 1 < a.len() => {
            let v = pair(&a[k + 1], "view")?;
            ([&a[..k], &a[k + 2..]].concat(), Some(v))
        }
        _ => (a, None),
    };
    let mut fig = field_figure(rest, FieldKind::Contour)?;
    fig.yreverse = false;
    let Some(pos) = fig.layers.iter().position(|l| matches!(l, Layer::Field(_))) else { return Err(Error::msg("no data to plot")) };
    let Layer::Field(f) = fig.layers.remove(pos) else { unreachable!() };
    let (az, el) = view.unwrap_or((-37.5, 30.0));
    let mut sf = Surface { az, el, ..Default::default() };
    // Color, LineWidth and LineStyle, given to the field, style the lines in space
    let st = fig.layer_styles.get(pos).cloned().unwrap_or_default();
    for (level, segs) in crate::plot::level_lines(&f) {
        if segs.is_empty() {
            continue;
        }
        // one colour for all lines replaces the colour of each level
        let mut c = Curve3 { line: true, values: if st.color.is_some() { vec![] } else { vec![level] }, ..Default::default() };
        for (p, q) in segs {
            c.x.extend([p.0, q.0, f64::NAN]);
            c.y.extend([p.1, q.1, f64::NAN]);
            c.z.extend([p.2, q.2, f64::NAN]);
        }
        c.style = Style { width: Some(st.width.unwrap_or(1.4)), color: st.color.clone(), dash: st.dash, ..Default::default() };
        sf.curves.push(c);
    }
    fig.grid = true;
    fig.layers.insert(pos, Layer::Surface(sf));
    fig.layer_styles.resize(fig.layers.len(), Style::default());
    fig.layer_styles[pos] = Style::default();
    Ok(fig)
}

fn quiver(a: Vec<Value>) -> Result<Figure> {
    let split = a.iter().position(is_text).unwrap_or(a.len());
    let data: Vec<Matrix> = a[..split].iter().map(Value::to_matrix).collect::<Result<_>>()?;
    let (x, y, u, v, scale) = match data.as_slice() {
        [x, y, u, v] => (x, y, u, v, 0.0),
        [x, y, u, v, s] => (x, y, u, v, s.as_scalar().ok_or_else(|| Error::msg("the scale must be a number"))?),
        _ => return Err(Error::msg("give quiver(x, y, u, v) or quiver(x, y, u, v, scale)").hint("[X, Y] = meshgrid(-2:0.5:2); quiver(X, Y, -Y, X)")),
    };
    let n = u.numel();
    if v.numel() != n || x.numel() != n || y.numel() != n {
        return Err(Error::msg(format!("x, y, u and v must have the same number of elements (got {}, {}, {}, {})", x.numel(), y.numel(), n, v.numel())));
    }
    let mut fig = Figure { grid: true, axis_equal: true, ..Default::default() };
    // the arrows first, so that Color, LineWidth, … apply to them
    fig.layers.push(Layer::Quiver(Quiver { x: x.data.to_vec(), y: y.data.to_vec(), u: u.data.to_vec(), v: v.data.to_vec(), scale: scale.max(0.0), label: None }));
    fig.layer_styles.push(Style::default());
    // a line spec after the data: quiver(x, y, u, v, "r--")
    let (spec, at) = spec_then_options(&a, split);
    if let Some(st) = spec {
        if st.marker.is_some() {
            return Err(Error::msg("quiver draws arrows, without markers").hint("give a colour and line style, e.g. quiver(x, y, u, v, \"r--\")"));
        }
        fig.layer_styles[0] = st;
    }
    refuse_options(&a[at..], "quiver", &MARKER_KEYS, "quiver draws arrows, without markers; style them with \"Color\", \"LineWidth\" and \"LineStyle\"")?;
    let mut scale = scale;
    apply_options(&mut fig, &a[at..], |_, key, val| {
        if key == "scale" {
            scale = val.as_scalar()?;
            return Ok(true);
        }
        // MATLAB's autoscale switch: off draws the arrows at their own length
        if key == "autoscale" {
            if !on_off(std::slice::from_ref(val), true)? {
                scale = 1.0;
            }
            return Ok(true);
        }
        Ok(false)
    })?;
    if let Layer::Quiver(q) = &mut fig.layers[0] {
        q.scale = scale.max(0.0);
    }
    Ok(fig)
}

// ---------------------------------------------------------------- registration

fn none() -> Result<Vec<Value>> {
    Ok(vec![])
}

fn on_off(a: &[Value], current: bool) -> Result<bool> {
    match a.first() {
        None => Ok(!current),
        Some(Value::Str(s)) => match s.to_lowercase().as_str() {
            "on" => Ok(true),
            "off" => Ok(false),
            other => Err(Error::msg(format!("expected \"on\" or \"off\", got \"{other}\""))),
        },
        Some(v) => Ok(v.is_true()),
    }
}

fn no_figure(n: usize) -> Error {
    Error::msg(format!("there is no figure {n}")).hint(format!("figure({n}) makes it; gcf is the current figure; the last {KEEP_SHOWN} plots are kept"))
}

fn is_text(v: &Value) -> bool {
    matches!(v, Value::Str(_) | Value::Char(_) | Value::Strs(_))
}

fn check_size(w: f64, h: f64) -> Result<()> {
    if !(100.0..=4000.0).contains(&w) || !(80.0..=4000.0).contains(&h) {
        return Err(Error::msg("the figure size must be between 100×80 and 4000×4000 pixels"));
    }
    Ok(())
}

/// `saveas(fig, file)` / `print -dpng file` / `exportgraphics(fig, file)`: write figure
/// `number`, or the current one.
/// `exportgraphics(…, "Append", true)`: the figure as a frame at the end of the GIF at `path`.
fn append_gif_file(it: &mut Interpreter, number: usize, path: &str, dpi: Option<f64>) -> Result<()> {
    let fig = it.figures.iter().chain(&it.plot_state.shown).find(|f| f.number == number).ok_or_else(|| no_figure(number))?;
    let scale = dpi.map_or(1.0, |d| d / 96.0);
    if !(0.25..=10.0).contains(&scale) {
        return Err(Error::msg("the resolution must be between 24 and 960 dpi"));
    }
    let new = export::animated_gif(fig, scale).map_err(Error::msg)?;
    let bytes = match std::fs::read(path) {
        Ok(old) if !old.is_empty() => export::append_gif(&old, &new).map_err(|e| Error::msg(e).hint("append to a GIF this loop made, or delete the file first"))?,
        _ => new,
    };
    std::fs::write(path, bytes).map_err(|e| Error::msg(format!("cannot write \"{path}\": {e}")))
}

fn save_figure(it: &mut Interpreter, number: Option<usize>, path: &str, format: Option<ImageFormat>, dpi: Option<f64>) -> Result<()> {
    let n = number
        .or_else(|| it.current_figure_or_formula())
        .ok_or_else(|| Error::msg("there is no figure to save yet").hint("make a plot first, e.g. plot(x, y)"))?;
    let fig = it.figures.iter().chain(&it.plot_state.shown).chain(&it.plot_state.last_formula).find(|f| f.number == n).ok_or_else(|| no_figure(n))?;
    let ext_text = std::path::Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if format.is_none() && ext_text.as_deref() == Some("gif") {
        // an animation (movie) frame by frame; a still figure as one frame
        let scale = dpi.map_or(1.0, |d| d / 96.0);
        if !(0.25..=10.0).contains(&scale) {
            return Err(Error::msg("the resolution must be between 24 and 960 dpi"));
        }
        let bytes = export::animated_gif(fig, scale).map_err(Error::msg)?;
        std::fs::write(path, bytes).map_err(|e| Error::msg(format!("cannot write \"{path}\": {e}")))?;
        return Ok(());
    }
    let ext = ext_text.as_deref().and_then(ImageFormat::parse);
    let format = format.or(ext).unwrap_or(ImageFormat::Png);
    // a file name without an extension gets the format's
    let path = if ext.is_none() { format!("{path}.{}", format.extension()) } else { path.to_string() };
    let scale = dpi.map_or(2.0, |d| d / 96.0);
    if !(0.25..=10.0).contains(&scale) {
        return Err(Error::msg("the resolution must be between 24 and 960 dpi"));
    }
    let bytes = export::export(&fig.to_svg_export(), format, scale).map_err(Error::msg)?;
    std::fs::write(&path, bytes).map_err(|e| Error::msg(format!("cannot write \"{path}\": {e}")))?;
    Ok(())
}

/// A figure number argument (from `gcf` or `f = plot(…)`).
pub(crate) fn figure_number(v: &Value) -> Result<usize> {
    // line handles (h = plot(…)) stand for their figure
    if let Value::Num(m) = v {
        if let Some(n) = m.data.first().and_then(|&h| crate::plot_handles::handle_figure(h)) {
            if m.data.iter().all(|&h| crate::plot_handles::handle_figure(h) == Some(n)) {
                return Ok(n);
            }
        }
    }
    let n = v.as_scalar().map_err(|_| Error::msg("the first argument must be a figure number, e.g. gcf"))?;
    if n < 1.0 || n.fract() != 0.0 {
        return Err(Error::msg("figure numbers are 1, 2, …").hint("use gcf for the current figure"));
    }
    Ok(n as usize)
}

fn register_export(it: &mut Interpreter) {
    it.register("gca", "gca — the current axes; in Numera the number of the current figure, so set(gca, \"XLim\", [0 1]) changes its current plot", |it, _, _| {
        let n = match it.current_figure_number() {
            Some(n) => n,
            None => it.current_or_new_figure(),
        };
        Ok(vec![Value::scalar(n as f64)])
    });
    it.register("gcf", "gcf — the number of the current figure, for figure(n), saveas and exportgraphics (made, empty, if there is none);\n  f = plot(...) and f = figure(...) give it too", |it, _, _| {
        let n = match it.current_figure_or_formula() {
            Some(n) => n,
            None => it.current_or_new_figure(),
        };
        Ok(vec![Value::scalar(n as f64)])
    });
    it.register(
        "saveas",
        "saveas(gcf, \"plot.png\") — save a figure as PNG, PDF or SVG (by extension, or saveas(gcf, \"name\", \"pdf\"));\n  saveas(\"plot.svg\") saves the current figure",
        |it, a, _| {
            let (index, rest) = match a.first() {
                Some(Value::Str(_)) => (None, &a[..]),
                Some(v) => (Some(figure_number(v)?), &a[1..]),
                None => return Err(Error::msg("give a file name: saveas(gcf, \"plot.png\")")),
            };
            crate::arity::at_most("saveas without a figure number", 2, rest.len())?;
            let path = str_of(rest.first().ok_or_else(|| Error::msg("missing the file name"))?, "the file name")?;
            let format = match rest.get(1) {
                Some(v) => {
                    let f = str_of(v, "the format")?;
                    Some(ImageFormat::parse(&f).ok_or_else(|| Error::msg(format!("unknown format \"{f}\"")).hint("use png, pdf or svg"))?)
                }
                None => None,
            };
            save_figure(it, index, &path, format, None)?;
            none()
        },
    );
    it.register(
        "print",
        "print -dpng plot.png — save the current figure; devices -dpng, -dpdf, -dsvg; -r300 sets the PNG resolution in dpi.\n  Function form: print(\"-dpdf\", \"plot.pdf\")",
        |it, a, _| {
            let (mut path, mut format, mut dpi) = (None, None, None);
            for v in &a {
                let s = str_of(v, "a print option")?;
                if let Some(d) = s.strip_prefix("-r") {
                    dpi = Some(d.parse::<f64>().map_err(|_| Error::msg(format!("bad resolution \"{s}\"")).hint("e.g. -r300"))?);
                } else if s.starts_with("-d") {
                    format = Some(ImageFormat::parse(&s).ok_or_else(|| Error::msg(format!("unknown device \"{s}\"")).hint("use -dpng, -dpdf or -dsvg"))?);
                } else if s.starts_with('-') {
                    return Err(Error::msg(format!("unknown print option \"{s}\"")).hint("options are -dpng, -dpdf, -dsvg and -r<dpi>"));
                } else if let Some(first) = &path {
                    return Err(Error::msg(format!("two file names: \"{first}\" and \"{s}\"")));
                } else {
                    path = Some(s);
                }
            }
            let path = path.ok_or_else(|| Error::msg("give a file name: print -dpng plot.png"))?;
            save_figure(it, None, &path, format, dpi)?;
            none()
        },
    );
    it.register(
        "exportgraphics",
        "exportgraphics(gcf, \"plot.png\") — save a figure (PNG, PDF, SVG or GIF by extension); option \"Resolution\", 300 (dpi, PNG and GIF).\n  exportgraphics(gcf, \"anim.gif\", \"Append\", true) adds the figure as a frame to an animated GIF (made if there is none), in a\n  loop that draws: for k = 1:n, plot(...); exportgraphics(gcf, \"anim.gif\", \"Append\", true); end (12 frames a second)",
        |it, a, _| {
            let index = figure_number(a.first().ok_or_else(|| Error::msg("give exportgraphics(gcf, \"plot.png\")"))?)?;
            let path = str_of(a.get(1).ok_or_else(|| Error::msg("missing the file name"))?, "the file name")?;
            let (mut dpi, mut append) = (None, false);
            for pair in a[2..].chunks(2) {
                let [k, v] = pair else { return Err(Error::msg("options come in name/value pairs: \"Resolution\", 300 or \"Append\", true")) };
                match str_of(k, "an option")?.to_ascii_lowercase().as_str() {
                    "resolution" => dpi = Some(v.as_scalar()?),
                    "append" => append = on_off(std::slice::from_ref(v), false)?,
                    // MATLAB's, with no effect on Numera's output
                    "contenttype" | "backgroundcolor" | "colorspace" => {}
                    other => return Err(Error::msg(format!("unknown exportgraphics option \"{other}\"")).hint("the options are \"Resolution\" and \"Append\"")),
                }
            }
            if append {
                if !path.to_ascii_lowercase().ends_with(".gif") {
                    return Err(Error::msg("\"Append\" adds frames to a GIF file").hint("give a file name ending in .gif"));
                }
                return append_gif_file(it, index, &path, dpi).and_then(|_| none());
            }
            save_figure(it, Some(index), &path, None, dpi)?;
            none()
        },
    );
}

pub fn register(it: &mut Interpreter) {
    register_export(it);
    crate::plot_annot::register(it);
    crate::plot_patch::register(it);
    crate::plot_shapes::register(it);
    crate::plot_clicks::register(it);
    crate::plot_frames::register(it);
    for (name, kind, help) in [
        ("plot", PlotKind::Line, "plot(x, y, ...) — line plot. Several series: plot(x, [y1; y2]) or plot(x1, y1, \"r--\", x2, y2, \"bo\").\n  From a table: plot(T, \"xcol\", \"ycol\"). Line specs: colour r g b c m y k, line - -- : -., marker o s d + x * ^ v .\n  Options as name/value pairs: \"title\", \"xlabel\", \"ylabel\", \"legend\" (comma-separated), \"location\", \"grid\" (\"on\"/\"off\"),\n  \"xlim\", \"ylim\", \"axis\" (\"equal\"), \"size\" ([w h] pixels), \"color\", \"linestyle\", \"marker\", \"linewidth\", \"xscale\"/\"yscale\" (\"log\").\n  f = plot(...) also gives the figure's number, for figure(f) or saveas(f, \"plot.png\")."),
        ("scatter", PlotKind::Scatter, "scatter(x, y, ...) — scatter plot; scatter(T, \"x\", \"y\"); same options as plot.\n  scatter(x, y, s, c) sizes each marker (area in points², 36 is the usual size; one or one per point) and colours it:\n  c is one colour (\"r\", [1 0 0]), one value per point (through the colormap; colorbar shows the scale) or N×3 RGB rows.\n  Then a marker (\"^\", \"s\", \"d\") and \"filled\" for solid markers (outlines otherwise)"),
        ("bar", PlotKind::Bar, "bar(y) / bar(x, y, ...) — bar chart; bar(T, \"category\", \"value\") labels the bars; bar(C, y) with a categorical C puts\n  the bars in category order with their names; same options as plot"),
        ("stairs", PlotKind::Stairs, "stairs(x, y, ...) — staircase plot (for discrete-time signals); same options as plot"),
        ("area", PlotKind::Area, "area(x, y, ...) — line plot with the area down to zero filled; same options as plot"),
        ("stem", PlotKind::Stem, "stem(x, y, ...) — stems from zero with a marker at each value (discrete signals); same options as plot"),
    ] {
        it.register(name, help, move |it, a, nargout| {
            let fig = if kind == PlotKind::Scatter && is_bubble_call(&a) {
                bubbles_figure(a)?
            } else if kind == PlotKind::Bar && a.first().and_then(crate::data::categorical::of).is_some() {
                let (a, labels) = categorical_bar(a)?;
                Figure { xticklabels: labels, ..xy_figure(a, kind)? }
            } else if matches!(kind, PlotKind::Line | PlotKind::Scatter) && a.iter().take_while(|v| !is_text(v)).any(|v| crate::data::categorical::of(v).is_some()) {
                let c = categorical_xy(strip_filled(a, kind), name)?;
                let f = xy_figure(c.args, kind)?;
                // limits given as options win
                Figure { xticklabels: c.x, yticklabels: c.y, xlim: f.xlim.or(c.xlim), ylim: f.ylim.or(c.ylim), ..f }
            } else {
                xy_figure(strip_filled(a, kind), kind)?
            };
            push_lines(it, fig, nargout)
        });
    }
    for (name, xlog, ylog, help) in [
        ("semilogx", true, false, "semilogx(x, y, ...) — line plot with a logarithmic x axis; same options as plot"),
        ("semilogy", false, true, "semilogy(x, y, ...) — line plot with a logarithmic y axis; same options as plot"),
        ("loglog", true, true, "loglog(x, y, ...) — line plot with logarithmic x and y axes; same options as plot"),
    ] {
        it.register(name, help, move |it, a, nargout| {
            let fig = Figure { xlog, ylog, ..xy_figure(a, PlotKind::Line)? };
            push_lines(it, fig, nargout)
        });
    }
    it.register(
        "fill",
        "fill(x, y, c) — a filled polygon with corners (x, y), in colour c (a name, \"r\", [r g b]); x and y matrices fill one\n  polygon per column; NaN separates rings (inner rings are holes). Options \"FaceAlpha\" (0–1), \"EdgeColor\" (\"none\" for no outline),\n  \"DisplayName\"",
        |it, a, _| {
            let fig = fill_figure(&a)?;
            it.push_figure(fig);
            none()
        },
    );
    it.register("polarplot", "polarplot(theta, rho, ...) — line in polar axes; theta in radians. Same line specs and options as plot", |it, a, nargout| {
        let mut fig = xy_figure(a, PlotKind::Line)?;
        fig.polar = true;
        fig.grid = false;
        push_lines(it, fig, nargout)
    });
    it.register(
        "plot3",
        "plot3(x, y, z, ...) — lines in 3-D: plot3(x, y, z, \"r--o\"), several as plot3(x1, y1, z1, \"b\", x2, y2, z2, \"r\"), or one per column\n  of matrices. Same options as plot (\"Color\", \"LineWidth\", \"MarkerSize\", \"DisplayName\", …) and \"view\", [az el]; zlim and zlabel\n  set the z axis; hold on adds to a surf or mesh plot. Drag the plot in the app to turn it. h = plot3(...) gives one handle per line",
        |it, a, nargout| push_lines(it, plot3_figure(a)?, nargout),
    );
    it.register(
        "scatter3",
        "scatter3(x, y, z) / scatter3(x, y, z, s, c) — points in 3-D: s is the marker area in points² (36 by default; one or one per\n  point), c one colour (\"r\", [1 0 0]) or one value per point (coloured through the colormap, with a colour scale). Then a marker\n  (\"^\", \"s\") and \"filled\" for solid markers; options as plot. \"MarkerSize\" scales the sizes (6 is 1×)",
        |it, a, nargout| push_lines(it, scatter3_figure(a)?, nargout),
    );
    it.register(
        "triplot",
        "triplot(T, x, y) / triplot(T, x, y, \"r-\") — the edges of triangles: T is m×3, rows of point numbers (T = delaunay(x, y)).\n  Options as plot; h = triplot(...) gives a line handle",
        |it, a, nargout| push_lines(it, triplot(a)?, nargout),
    );
    for (name, mesh, help) in [
        ("trisurf", false, "trisurf(T, x, y, z) — a 3-D surface of triangles (T = delaunay(x, y), m×3 point numbers), coloured by height; option \"view\", [az el]"),
        ("trimesh", true, "trimesh(T, x, y, z) / trimesh(T, x, y) — the triangles as a 3-D wire frame (z = 0 when left out); option \"view\", [az el]"),
    ] {
        it.register(name, help, move |it, a, _| {
            let fig = trisurf(a, mesh)?;
            it.check_hold_units(&fig)?;
            it.push_figure(fig);
            none()
        });
    }
    it.register(
        "tetramesh",
        "tetramesh(T, X) / tetramesh(T, X, c) — the outside of a mesh of tetrahedra (T: m×4 point numbers, or m×10 for quadratic ones; X: n×3 points), coloured\n  by c through the colormap (one value per point, or one per tetrahedron, each drawn flat), else by height. \"SliceX\", x0 (also \"SliceY\", \"SliceZ\",\n  one value or several) draws the cuts through the mesh at those planes instead, with c on them; \"view\", [az el]",
        |it, a, _| {
            let fig = tetramesh(a)?;
            it.check_hold_units(&fig)?;
            it.push_figure(fig);
            none()
        },
    );
    it.register(
        "pdeplot3D",
        "pdeplot3D(model) / pdeplot3D(results.Mesh) — the outside of a 3-D PDE mesh; pdeplot3D(model, \"ColorMapData\", u) colours it by a\n  value per node (u = results.NodalSolution, or a column of it) or one per element (each drawn flat). Also pdeplot3D(nodes, elements, …) with Nodes 3×Np and Elements\n  4×Ne or 10×Ne. \"Mesh\", \"on\" outlines the triangles; \"SliceX\", x0 (\"SliceY\", \"SliceZ\", one value or several) draws cuts through\n  the solid with u on them instead; \"view\", [az el]. pdegplot(model) and pdemesh(model) draw a 3-D model's faces and mesh.",
        |it, a, _| {
            let fig = solid_plot(&a, "pdeplot3D").unwrap_or_else(|| Err(Error::msg("pdeplot3D needs a model, results or mesh, or nodes and elements")))?;
            it.push_figure(fig);
            none()
        },
    );
    it.register(
        "triangulation",
        "TR = triangulation(T, P) / triangulation(T, x, y) / triangulation(T, x, y, z) — triangles T (m×3 point numbers) over points in the\n  plane or in space; TR.Points and TR.ConnectivityList read them back, and triplot(TR), trimesh(TR) and trisurf(TR) draw them\n  (as they draw a delaunayTriangulation)",
        |_, a, _| Ok(vec![triangulation(a)?]),
    );
    it.register(
        "quiver3",
        "quiver3(x, y, z, u, v, w) / quiver3(x, y, z, u, v, w, scale) — arrows (u, v, w) at (x, y, z), scaled so the longest is\n  about the spacing of the points (scale multiplies that; 0 draws them as given). A line spec (\"r\") and the plot options follow",
        |it, a, nargout| push_lines(it, quiver3(a)?, nargout),
    );
    it.register(
        "contour3",
        "contour3(Z) / contour3(X, Y, Z) / contour3(X, Y, Z, n or levels) — level lines drawn at their heights in 3-D, coloured by level,\n  with a colour scale; option \"view\", [az el]",
        |it, a, nargout| push_lines(it, contour3(a)?, nargout),
    );
    it.register(
        "histogram",
        "histogram(x) / histogram(x, nbins) / histogram(x, edges) — histogram with automatic bins; histogram(T, \"col\").\n  Options: \"bins\", \"normalization\" (\"count\", \"probability\", \"pdf\"), and the plot options.\n  histogram(C) of a categorical array counts each category, in category order, with the names on the axis;\n  histogram(C, [\"a\" \"b\"]) or \"Categories\" shows only those; \"DisplayOrder\", \"descend\" sorts by count;\n  \"Normalization\", \"probability\" or \"percentage\"",
        |it, a, _| {
            let fig = histogram(a)?;
            it.push_figure(fig);
            none()
        },
    );
    it.register("histcounts", "[counts, edges] = histcounts(x) / histcounts(x, nbins) / histcounts(x, edges) — histogram counts without plotting", |_, a, _| {
        let data = a.first().ok_or_else(|| Error::msg("missing the data"))?.to_matrix()?.data;
        let edges = bins_from(&data, a.get(1))?;
        let counts = bin_counts(&data, &edges);
        Ok(vec![Value::Num(Matrix::row_vec(counts)), Value::Num(Matrix::row_vec(edges))])
    });
    it.register("errorbar", "errorbar(x, y, err) / errorbar(y, err) — points with symmetric error bars; same options as plot", |it, a, nargout| {
        let fig = errorbar(a)?;
        push_lines(it, fig, nargout)
    });
    it.register("pie", "pie(values) / pie(values, \"a, b, c\") — pie chart with percentages; pie(T, \"valuecol\", \"labelcol\")", |it, a, _| {
        let fig = pie(a)?;
        it.push_figure(fig);
        none()
    });
    it.register(
        "boxplot",
        "boxplot(X) — one box per column (median, quartiles, whiskers to 1.5 IQR, outliers as circles).\n  boxplot(x, g) groups x by the values of g; boxplot(T, \"col\", \"groupcol\"). Option \"labels\", \"a, b, c\".",
        |it, a, _| {
            let fig = boxplot(a, false)?;
            it.push_figure(fig);
            none()
        },
    );
    it.register(
        "violin",
        "violin(X) — one violin per column: the distribution's density (Gaussian kernel, Silverman bandwidth), mirrored,\n  with the quartiles as a bar and the median as a dot. violin(x, g) groups x by g; violin(T, \"col\", \"groupcol\").\n  Options \"labels\", \"a, b, c\" and \"bandwidth\", h.",
        |it, a, _| {
            let fig = boxplot(a, true)?;
            it.push_figure(fig);
            none()
        },
    );
    it.register(
        "colormap",
        "colormap(name) — colours of the current figure's fields, surfaces and colorbar: viridis (default), plasma, inferno,\n  magma, cividis, RdBu, BrBG (diverging), gray, hot, cool, jet; add _r to reverse (\"gray_r\"). colormap() returns the name.\n  colormap(M) uses the rows of an N×3 matrix (0–1) as N colours, e.g. colormap(jet(8)) or colormap([0 0 1; 1 1 1; 1 0 0]);\n  M = colormap() then returns that matrix. Also an option of every plot: surf(X, Y, Z, \"colormap\", \"plasma\").",
        |it, a, nargout| {
            match a.as_slice() {
                [] => {
                    let map = it.current_axes().map(|f| f.colormap.clone()).unwrap_or_default();
                    if let (Some(c), true) = (map.colors(), nargout > 0) {
                        let n = c.len();
                        let data = (0..3).flat_map(|k| c.iter().map(move |rgb| [rgb.0, rgb.1, rgb.2][k] as f64 / 255.0)).collect();
                        return Ok(vec![Value::Num(Matrix::new(n, 3, data))]);
                    }
                    let name = map.name();
                    if nargout > 0 { Ok(vec![Value::Str(name)]) } else { it.print(&format!("{name}\n")); none() }
                }
                [v] => {
                    let m = parse_colormap(v)?;
                    it.current_axes()?.colormap = m;
                    none()
                }
                _ => Err(Error::msg("give colormap(name), e.g. colormap(\"plasma\")")),
            }
        },
    );
    for (name, kind, help) in [
        ("contour", FieldKind::Contour, "contour(Z) / contour(X, Y, Z) / contour(X, Y, Z, n or levels) — contour lines coloured by level (viridis) with a colorbar"),
        ("contourf", FieldKind::Filled, "contourf(Z) / contourf(X, Y, Z) / contourf(X, Y, Z, n or levels) — filled contours with a colorbar"),
        ("imagesc", FieldKind::Image, "imagesc(Z) / imagesc(x, y, Z) — matrix as an image of coloured cells (row 1 at the top) with a colorbar"),
    ] {
        it.register(name, help, move |it, a, _| {
            let fig = field_figure(a, kind)?;
            it.push_figure(fig);
            none()
        });
    }
    it.register(
        "heatmap",
        "heatmap(Z) / heatmap(\"x1, x2\", \"y1, y2\", Z) — labelled grid of coloured cells with their values.\n  heatmap(T, \"xcol\", \"ycol\") counts the rows of each combination.",
        |it, a, _| {
            let fig = heatmap(a)?;
            it.push_figure(fig);
            none()
        },
    );
    for (name, mesh, help) in [
        ("surf", false, "surf(Z) / surf(X, Y, Z) — 3-D surface coloured by height; X and Y from meshgrid, or matrices of any shape for a\n  parametric surface ([X, Y, Z] = sphere). Options \"view\", [az el] (default [-37.5 30]), \"FaceAlpha\""),
        ("mesh", true, "mesh(Z) / mesh(X, Y, Z) — 3-D wire-frame surface, also of parametric X, Y, Z (sphere, cylinder); option \"view\", [az el]"),
    ] {
        it.register(name, help, move |it, a, _| {
            let fig = surface(a, mesh)?;
            it.check_hold_units(&fig)?;
            it.push_figure(fig);
            none()
        });
    }
    it.register(
        "quiver",
        "quiver(x, y, u, v) / quiver(x, y, u, v, scale) — arrows (u, v) at (x, y), scaled automatically. A line spec (\"r--\") and\n  \"Color\", \"LineWidth\", \"LineStyle\", \"DisplayName\", \"AutoScale\" (\"off\": as long as given) follow; h = quiver(…) gives a\n  handle: h.Color = \"r\", h.LineWidth = 2",
        |it, a, nargout| push_lines(it, quiver(a)?, nargout),
    );
    it.register("meshgrid", "[X, Y] = meshgrid(x, y) — grid matrices: X repeats x along rows, Y repeats y down columns (y defaults to x)\n  [X, Y, Z] = meshgrid(x, y, z) — 3-D grid arrays of size numel(y)×numel(x)×numel(z) (z defaults to x)", |_, a, nargout| {
        let x = a.first().ok_or_else(|| Error::msg("missing x"))?.to_matrix()?;
        let y = match a.get(1) {
            Some(v) => v.to_matrix()?,
            None => x.clone(),
        };
        if a.len() == 3 || nargout == 3 {
            let z = match a.get(2) {
                Some(v) => v.to_matrix()?,
                None => x.clone(),
            };
            let dims = [y.numel(), x.numel(), z.numel()];
            let total = crate::alloc::numel(&dims)?;
            let make = |g: &Matrix, k: usize, stride: usize| Value::Num(Matrix::nd(&dims, (0..total).map(|p| g.data[(p / stride) % dims[k]]).collect()));
            return Ok(vec![make(&x, 1, dims[0]), make(&y, 0, 1), make(&z, 2, dims[0] * dims[1])]);
        }
        let (nx, ny) = (x.numel(), y.numel());
        let mut xm = Matrix::zeros(ny, nx);
        let mut ym = Matrix::zeros(ny, nx);
        for (r, &yv) in y.data.iter().enumerate() {
            for (c, &xv) in x.data.iter().enumerate() {
                xm.set(r, c, xv);
                ym.set(r, c, yv);
            }
        }
        Ok(vec![Value::Num(xm), Value::Num(ym)])
    });

    // ---- figure state ----
    it.register("hold", "hold on / hold off — add the next plots to the current figure (within one cell or script, or line by line in the console)", |it, a, _| {
        it.plot_state.hold = on_off(&a, it.plot_state.hold)?;
        none()
    });
    it.register(
        "subplot",
        "subplot(m, n, k) — the next plots go into cell k of an m × n grid (numbered row by row); figure() ends the grid",
        |it, a, _| {
            let get = |i: usize| -> Result<usize> {
                let v = a.get(i).ok_or_else(|| Error::msg("give subplot(m, n, k)"))?.as_scalar()?;
                if v < 1.0 || v.fract() != 0.0 || v > 64.0 {
                    return Err(Error::msg("subplot arguments must be whole numbers from 1 to 64"));
                }
                Ok(v as usize)
            };
            let (m, n, k) = (get(0)?, get(1)?, get(2)?);
            if k > m * n {
                return Err(Error::msg(format!("cell {k} does not exist in a {m}×{n} grid")).hint(format!("cells are numbered 1 to {}", m * n)));
            }
            if let Some((pm, pn, _)) = it.plot_state.subplot {
                if (pm, pn) != (m, n) {
                    it.reset_current_figure();
                }
            }
            it.plot_state.subplot = Some((m, n, k));
            none()
        },
    );
    it.register(
        "figure",
        "figure(n) — make figure n current, creating it if there is none; later plot, title, hold, subplot… draw into it\n  (a plot replaces what it shows, or adds to it under hold on). figure() makes a new figure with the next free number;\n  f = figure(...) gives its number, and figure(f) goes back to it. Options: figure(\"Name\", \"Results\"),\n  figure(n, \"Name\", \"…\"), \"Position\", [x y w h]; figure(w, h) sets the size in pixels of this and later figures.\n  Without figure, each plot makes a figure of its own. See also clf, close, gcf.",
        |it, a, nargout| {
            let (number, opts) = match a.first() {
                Some(v) if is_text(v) => (None, &a[..]),
                None => (None, &a[..]),
                Some(v) if a.len() == 2 && !is_text(&a[1]) => {
                    // figure(w, h): a new figure of that size
                    let (w, h) = (v.as_scalar()?, a[1].as_scalar()?);
                    check_size(w, h)?;
                    it.plot_state.size = Some((w, h));
                    (None, &a[2..])
                }
                Some(v) => (Some(figure_number(v)?), &a[1..]),
            };
            let mut name = None;
            let mut size = None;
            if opts.len() % 2 != 0 {
                return Err(Error::msg("figure options come in pairs, e.g. figure(2, \"Name\", \"Results\")"));
            }
            for kv in opts.chunks(2) {
                let key = str_of(&kv[0], "an option name")?;
                match key.to_lowercase().as_str() {
                    "name" => name = Some(str_of(&kv[1], "the name")?),
                    "position" => {
                        let p = kv[1].as_matrix().map_err(|_| Error::msg("\"Position\" is [x y width height]"))?;
                        if p.data.len() != 4 {
                            return Err(Error::msg("\"Position\" is [x y width height]"));
                        }
                        let (w, h) = (p.data[2], p.data[3]);
                        check_size(w, h)?;
                        size = Some((w, h));
                    }
                    // window settings with no meaning here
                    "numbertitle" | "visible" | "color" | "units" | "windowstyle" | "menubar" | "toolbar" | "resize" | "windowstate" | "papersize" | "paperposition" | "paperunits" => {}
                    _ => return Err(Error::msg(format!("unknown figure option \"{key}\"")).hint("figure takes \"Name\" and \"Position\"")),
                }
            }
            let n = it.select_figure(number);
            if name.is_some() || size.is_some() {
                let f = it.figures.last_mut().expect("the selected figure");
                if name.is_some() {
                    f.name = name;
                }
                if size.is_some() {
                    f.size = size;
                }
            }
            Ok(if nargout > 0 { vec![Value::scalar(n as f64)] } else { Vec::new() })
        },
    );
    it.register(
        "clf",
        "clf — clear the current figure (clf(n) for figure n), keeping its number and name; hold goes off. Makes a figure if there is none.",
        |it, a, _| {
            let n = match a.first() {
                Some(v) if is_text(v) => None, // clf reset
                Some(v) => Some(figure_number(v)?),
                None => None,
            };
            let n = match n {
                Some(n) => it.select_figure(Some(n)),
                None => {
                    let n = it.current_or_new_figure();
                    it.select_figure(Some(n))
                }
            };
            let f = it.figures.last_mut().expect("the selected figure");
            *f = Figure { number: n, name: f.name.take(), size: f.size, ..Default::default() };
            it.plot_state.hold = false;
            it.plot_state.subplot = None;
            none()
        },
    );
    it.register(
        "close",
        "close — close the current figure; close(n) closes figure n (or several: close([1 3])); close all closes them all.\n  Shown plots stay where they are; the number is free again and later plots make new figures.",
        |it, a, _| {
            match a.first() {
                None => {
                    if let Some(n) = it.current_figure_number() {
                        it.close_figure(n);
                    }
                }
                Some(v) if is_text(v) => {
                    // close all, close all force, close("all", "hidden")
                    if !str_of(v, "the argument")?.eq_ignore_ascii_case("all") {
                        return Err(Error::msg("give close, close(n) or close all"));
                    }
                    it.close_all_figures();
                }
                Some(v) => {
                    let m = v.as_matrix().map_err(|_| Error::msg("give close, close(n) or close all"))?;
                    for &x in &m.data {
                        let n = figure_number(&Value::scalar(x))?;
                        if !it.close_figure(n) {
                            return Err(no_figure(n));
                        }
                    }
                }
            }
            none()
        },
    );
    for (name, help) in [
        ("title", "title(\"text\") — title of the current plot. Text in plots is read as TeX: x^2, v_{max}, \\alpha, \\bf, \\color{red};\n  $…$ is typeset as LaTeX math. title(\"text\", \"Interpreter\", \"none\") shows it as typed (\"latex\": only $…$)"),
        ("xlabel", "xlabel(\"text\") — x-axis label of the current plot (TeX: t_1, v^2, \\mu; \"Interpreter\", \"none\" for text as typed)"),
        ("ylabel", "ylabel(\"text\") — y-axis label of the current plot (of the active side after yyaxis); TeX as in title"),
        ("zlabel", "zlabel(\"text\") — z-axis label of the current 3-D plot (surf, mesh, plot3, scatter3); TeX as in title"),
    ] {
        it.register(name, help, move |it, a, _| {
            let s = str_of(a.first().ok_or_else(|| Error::msg("missing the text"))?, "the text")?;
            let s = marked(s, interpreter_in(&a[1..])?);
            let f = it.current_axes()?;
            match name {
                "title" => f.title = Some(s),
                "xlabel" => f.xlabel = Some(s),
                "zlabel" => f.zlabel = Some(s),
                _ => f.ylabel = Some(s),
            }
            none()
        });
    }
    it.register(
        "legend",
        "legend(\"a\", \"b\") or legend(\"a, b\") (one string: split at its commas) — label the series of the current plot; legend(..., \"location\", \"northwest\"); legend off",
        |it, a, _| {
            let mode = interpreter_in(&a)?;
            let f = it.current_axes()?;
            let mut names = Vec::new();
            // one string "a, b" holds several labels; with several strings each is one label, as in MATLAB
            let loc_at = a.iter().position(|v| v.text().is_some_and(|t| t.eq_ignore_ascii_case("location"))).unwrap_or(a.len());
            let loc_at = loc_at.min(a.iter().position(|v| v.text().is_some_and(|t| t.eq_ignore_ascii_case("interpreter"))).unwrap_or(a.len()));
            let one_string = loc_at == 1 && matches!(a.first(), Some(Value::Str(_)));
            let mut i = 0;
            while i < a.len() {
                if let Value::Strs(arr) = &a[i] {
                    names.extend(arr.data.iter().cloned());
                    i += 1;
                    continue;
                }
                let s = str_of(&a[i], "a legend entry")?;
                if s.eq_ignore_ascii_case("interpreter") && i + 1 < a.len() {
                    i += 2;
                    continue;
                }
                if s.eq_ignore_ascii_case("location") {
                    let loc = str_of(a.get(i + 1).ok_or_else(|| Error::msg("\"location\" needs a value"))?, "the location")?;
                    f.legend_loc = LegendLoc::parse(&loc).ok_or_else(|| Error::msg(format!("unknown legend location \"{loc}\"")).hint("use northeast, northwest, southeast, southwest, outside or none"))?;
                    i += 2;
                    continue;
                }
                if a.len() == 1 && matches!(s.to_lowercase().as_str(), "off" | "hide") {
                    f.legend_loc = LegendLoc::Hidden;
                    return none();
                }
                if a.len() == 1 && s.eq_ignore_ascii_case("show") {
                    f.legend_loc = LegendLoc::NorthEast;
                    return none();
                }
                if one_string {
                    names.extend(labels(&s));
                } else {
                    names.push(s);
                }
                i += 1;
            }
            if names.is_empty() && mode.is_some() {
                // legend("Interpreter", "none"): the labels there are
                for ser in &mut f.series {
                    if let Some(l) = &mut ser.label {
                        *l = marked(std::mem::take(l), mode);
                    }
                }
            }
            let names: Vec<String> = names.into_iter().map(|n| marked(n, mode)).collect();
            if !names.is_empty() {
                set_legend(f, &names);
                if f.legend_loc == LegendLoc::Hidden {
                    f.legend_loc = LegendLoc::NorthEast;
                }
            }
            none()
        },
    );
    it.register(
        "yyaxis",
        "yyaxis left / yyaxis right — two y axes: later plots, ylabel, ylim, yticks and axis go to that side of the current plot.\n  Each side has its own limits, label, ticks and colour, and its lines take the side's colour; the legend lists both.\n  The first yyaxis puts the plots already there on the left. A plot without hold on replaces that side's plots only",
        |it, a, _| {
            let side = match a.first() {
                Some(v) => str_of(v, "the side")?.to_lowercase(),
                None => return Err(Error::msg("give yyaxis left or yyaxis right")),
            };
            let right = match side.as_str() {
                "left" => false,
                "right" => true,
                s => return Err(Error::msg(format!("yyaxis takes left or right, not \"{s}\""))),
            };
            if it.figures.iter().all(|f| f.math.is_some()) && !it.reopen_shown() {
                it.push_figure(Figure::default());
            }
            it.current_axes()?.yyaxis(right);
            it.plot_state.live = it.figures.len();
            none()
        },
    );
    it.register(
        "plotyy",
        "plotyy(x1, y1, x2, y2) — y1 against x1 on the left y axis and y2 against x2 on the right one (older code; see yyaxis).\n  plotyy(x1, y1, x2, y2, \"semilogy\") or another plot function name for both, or two names for the left and right",
        |it, a, nargout| {
            if a.len() < 4 {
                return Err(Error::msg("give plotyy(x1, y1, x2, y2)"));
            }
            let fun = |v: Option<&Value>| -> Result<String> { v.map(|v| str_of(v, "the plot function")).transpose().map(|f| f.unwrap_or_else(|| "plot".into())) };
            let f1 = fun(a.get(4))?;
            let f2 = match a.get(5) {
                Some(v) => fun(Some(v))?,
                None => f1.clone(),
            };
            let make = |x: &Value, y: &Value, f: &str| -> Result<Figure> {
                let (kind, xlog, ylog) = match f.to_lowercase().as_str() {
                    "plot" => (PlotKind::Line, false, false),
                    "semilogy" => (PlotKind::Line, false, true),
                    "semilogx" => (PlotKind::Line, true, false),
                    "loglog" => (PlotKind::Line, true, true),
                    "stairs" => (PlotKind::Stairs, false, false),
                    "stem" => (PlotKind::Stem, false, false),
                    "bar" => (PlotKind::Bar, false, false),
                    "area" => (PlotKind::Area, false, false),
                    "scatter" => (PlotKind::Scatter, false, false),
                    other => return Err(Error::msg(format!("plotyy draws with plot, semilogy, semilogx, loglog, stairs, stem, bar, area or scatter, not \"{other}\""))),
                };
                Ok(Figure { xlog, ylog, ..xy_figure(vec![x.clone(), y.clone()], kind)? })
            };
            let left = make(&a[0], &a[1], &f1)?;
            let right = make(&a[2], &a[3], &f2)?;
            let mut fig = left;
            fig.yyaxis(true);
            fig.merge(right);
            fig.yyaxis(false);
            it.check_hold_units(&fig)?;
            it.push_figure(fig);
            Ok(if nargout > 0 { vec![Value::Num(crate::Matrix::scalar(it.current_figure_number().unwrap_or(0) as f64))] } else { vec![] })
        },
    );
    for (name, is_x, labels) in [("xticks", true, false), ("yticks", false, false), ("xticklabels", true, true), ("yticklabels", false, true)] {
        let help = match (is_x, labels) {
            (true, false) => "xticks([t1 t2 …]) — ticks of the x axis of the current plot at these values; xticks([]) for none, xticks(\"auto\") goes back;\n  t = xticks gives them. xticklabels([\"a\", \"b\"]) names them",
            (false, false) => "yticks([t1 t2 …]) — ticks of the y axis (of the active side after yyaxis); yticks([]) for none, yticks(\"auto\") goes back",
            (true, true) => "xticklabels([\"a\", \"b\", …]) — text for the x ticks of the current plot (TeX as in title; \"Interpreter\", \"none\" shows it as typed);\n  xticklabels(\"auto\") goes back to numbers",
            (false, true) => "yticklabels([\"a\", \"b\", …]) — text for the y ticks (of the active side after yyaxis); yticklabels(\"auto\") goes back",
        };
        it.register(name, help, move |it, a, nargout| {
            let f = it.current_axes()?;
            let Some(v) = a.first() else {
                if nargout == 0 && !labels {
                    return Err(Error::msg(format!("give {name}([t1 t2 …]) or {name}(\"auto\")")));
                }
                let t = f.tick_values(is_x);
                return Ok(vec![if labels {
                    Value::Strs(std::rc::Rc::new(crate::strings::StrArray { rows: 1, cols: t.len(), data: t.iter().map(|p| crate::tex::plain_text(&p.1)).collect() }))
                } else {
                    Value::Num(crate::Matrix::row_vec(t.iter().map(|p| p.0).collect()))
                }]);
            };
            let auto = v.text().is_some_and(|t| t.eq_ignore_ascii_case("auto"));
            let ticks: Vec<(f64, String)> = if auto {
                Vec::new()
            } else if labels {
                let mode = interpreter_in(&a[1..])?;
                let names = crate::strings::to_strings(v)?.2;
                let at: Vec<f64> = f.tick_values(is_x).into_iter().map(|p| p.0).collect();
                // labels go on the ticks shown now, or on 1, 2, … where there are more
                names.into_iter().enumerate().map(|(i, n)| (at.get(i).copied().unwrap_or(i as f64 + 1.0), marked(n, mode))).collect()
            } else {
                let unit = if is_x { &f.xunit } else { &f.yunit };
                let m = in_axis_unit(v, unit, if is_x { "x" } else { "y" })?.to_matrix()?;
                if m.data.is_empty() {
                    vec![(f64::NAN, String::new())]
                } else {
                    let mut t = m.data.clone();
                    t.sort_by(f64::total_cmp);
                    // the labels there were stay with their ticks
                    let old: Vec<(f64, String)> = if is_x { f.xticklabels.clone() } else { f.yticklabels.clone() };
                    let named = !old.is_empty() && old.iter().any(|(p, l)| p.is_finite() && *l != crate::plot::fmt_tick(*p));
                    t.into_iter().enumerate().map(|(i, p)| (p, if named { old.get(i).map_or_else(|| crate::plot::fmt_tick(p), |o| o.1.clone()) } else { crate::plot::fmt_tick(p) })).collect()
                }
            };
            if is_x {
                f.xticklabels = ticks;
            } else {
                f.yticklabels = ticks;
            }
            none()
        });
    }
    it.register(
        "theme",
        "theme(\"dark\") / theme(\"light\") — axes, text and background of the current figure, on screen and in files;\n  theme(\"auto\") follows the app again (files are then light); theme() gives the current one",
        |it, a, nargout| {
            let f = it.current_axes()?;
            match a.first() {
                None => {
                    let name = f.theme.map_or("auto", |t| t.name()).to_string();
                    if nargout > 0 {
                        return Ok(vec![Value::Str(name)]);
                    }
                    it.print(&format!("{name}\n"));
                    none()
                }
                Some(v) => {
                    let s = str_of(v, "the theme")?;
                    f.theme = if matches!(s.to_lowercase().as_str(), "auto" | "none" | "default") { None } else { Some(parse_theme(v)?) };
                    none()
                }
            }
        },
    );
    it.register("grid", "grid on / grid off — grid lines of the current plot", |it, a, _| {
        let f = it.current_axes()?;
        f.grid = on_off(&a, f.grid)?;
        none()
    });
    for (name, help) in [
        ("xlim", "xlim([x0 x1]) — x range of the current plot; xlim(\"auto\") goes back to the range of the data; L = xlim gives the fixed range ([] when automatic)"),
        ("ylim", "ylim([y0 y1]) — y range of the current plot; ylim(\"auto\") goes back to the range of the data; L = ylim gives the fixed range ([] when automatic)"),
        ("zlim", "zlim([z0 z1]) — z range of the current 3-D plot (surf, mesh, plot3); faces and lines are cut at it; zlim(\"auto\") goes back"),
        ("clim", "clim([c0 c1]) — colour limits of the current plot: c0 takes the first colour of the colormap, c1 the last, and the colour\n  scale shows that range (images, contours, surfaces, points coloured by value); clim(\"auto\") goes back; L = clim gives them"),
        ("caxis", "caxis([c0 c1]) — the same as clim([c0 c1]): colour limits of the current plot; caxis(\"auto\") goes back"),
    ] {
        it.register(name, help, move |it, a, nargout| {
            let Some(v) = a.first().cloned() else {
                let f = it.current_axes()?;
                let l = match name {
                    "xlim" => f.xlim,
                    "ylim" => f.ylim,
                    "clim" | "caxis" => f.clim,
                    _ => f.zlim,
                };
                if nargout == 0 && l.is_none() {
                    return Err(Error::msg(format!("give {name}([lo hi]) or {name}(\"auto\")")));
                }
                return Ok(vec![Value::Num(l.map_or_else(|| crate::Matrix::zeros(0, 0), |(a, b)| crate::Matrix::row_vec(vec![a, b])))]);
            };
            let f = it.current_axes()?;
            match name {
                "xlim" => f.xlim = limits_of(&in_axis_unit(&v, &f.xunit, "x")?, name)?,
                "ylim" => f.ylim = limits_of(&in_axis_unit(&v, &f.yunit, "y")?, name)?,
                "clim" | "caxis" => f.clim = limits_of(&v, name)?,
                _ => f.zlim = limits_of(&v, name)?,
            }
            none()
        });
    }
    it.register(
        "set",
        "set(h, \"Color\", \"r\", \"LineWidth\", 2, …) — change the lines h = plot(…) gave (h(2) for the second line): Color, LineWidth, LineStyle, Marker,\n  MarkerSize, DisplayName. set(gcf, \"MarkerSize\", 10, \"XLim\", [0 5], …) or set(gca, …) — change the current plot of a figure,\n  which becomes the current figure: the line properties then apply to all its lines; XLim, YLim, ZLim ([lo hi] or \"auto\"),\n  Title, XLabel, YLabel, ZLabel, XScale, YScale, Colormap",
        |it, a, _| {
            if let Some(hs) = a.first().and_then(|h| it.handles_in(h)) {
                crate::plot_handles::set(it, hs, &a[1..])?;
                return none();
            }
            if let Some(c) = a.first().filter(|c| crate::plot_cbar::is_colorbar(c)) {
                if a.len() < 3 || a.len() % 2 == 0 {
                    return Err(Error::msg("set takes the colorbar, then property/value pairs").hint("e.g. set(c, \"Ticks\", [0 1])"));
                }
                for kv in a[1..].chunks(2) {
                    let key = str_of(&kv[0], "the property name")?;
                    it.set_colorbar_property(c, &key, &kv[1]).unwrap_or(Ok(()))?;
                }
                return none();
            }
            let n = figure_number(a.first().ok_or_else(|| Error::msg("give set(gcf, \"MarkerSize\", 10)"))?)?;
            if a.len() < 3 || a.len() % 2 == 0 {
                return Err(Error::msg("set takes a figure, then property/value pairs").hint("e.g. set(gcf, \"MarkerSize\", 10, \"YLim\", [0 1])"));
            }
            if it.current_figure_number() != Some(n) && !it.bring_to_front(n) {
                return Err(no_figure(n));
            }
            it.plot_state.selected = Some(n);
            let f = it.current_axes()?;
            for kv in a[1..].chunks(2) {
                let key = str_of(&kv[0], "the property name")?.to_lowercase();
                if key == "legend" || key == "size" || !apply_option(f, &key, &kv[1])? {
                    return Err(Error::msg(format!("set cannot change \"{key}\"")).hint("properties: MarkerSize, LineWidth, Color, LineStyle, Marker, XLim, YLim, ZLim, Title, XLabel, YLabel, XScale, YScale, Colormap"));
                }
            }
            none()
        },
    );
    it.register(
        "get",
        "get(h, \"Color\") — a property of the line h = plot(…) gave: Color ([r g b]), LineWidth, LineStyle, Marker, MarkerSize,\n  DisplayName, XData, YData, ZData (plot3, scatter3), Type; get(h) gives them all as a struct. Several handles give a cell, one per line",
        |it, a, _| {
            let Some(h) = a.first() else { return Err(Error::msg("give get(h) or get(h, \"Color\")")) };
            if crate::plot_cbar::is_colorbar(h) {
                let key = str_of(a.get(1).ok_or_else(|| Error::msg("give get(c, \"Ticks\")"))?, "the property name")?;
                return Ok(vec![it.colorbar_property(h, &key).unwrap_or_else(|| Err(Error::msg("not a colorbar")))?]);
            }
            let hs = it.handles_in(h).ok_or_else(|| Error::msg("get works on line handles").hint("h = plot(x, y); get(h, \"Color\"); for the plot itself use xlim, ylim, …"))?;
            let prop = a.get(1).map(|p| str_of(p, "the property name")).transpose()?;
            Ok(vec![crate::plot_handles::get(it, &hs, prop.as_deref())?])
        },
    );
    it.register("axis", "axis equal / axis normal / axis tight / axis ij / axis([x0 x1 y0 y1]) — scaling and limits of the current plot", |it, a, _| {
        let v = match a.as_slice() {
            [v] => v.clone(),
            [] => return Err(Error::msg("give a mode such as axis equal, or limits axis([x0 x1 y0 y1])")),
            many => Value::Str(many.iter().map(|v| str_of(v, "the axis mode")).collect::<Result<Vec<_>>>()?.join(" ")),
        };
        apply_axis(it.current_axes()?, &v)
            .map(|_| vec![])
    });
    it.register(
        "colorbar",
        "colorbar / colorbar off — show or hide the colour scale of the current plot's image (imshow, image, imagesc, geodensity),\n  contours, surfaces, or markers coloured by value (scatter(x, y, s, c), scatter3). colorbar(\"southoutside\") puts it under the\n  plot (also \"westoutside\", \"northoutside\", \"eastoutside\", the default; \"east\", \"west\", \"north\", \"south\" put it inside\n  the plot against that side; a 3-D plot keeps it on the right). Options:\n  \"Location\", side; \"Ticks\", [0 0.5 1] (the values marked); \"TickLabels\", [\"low\" \"mid\" \"high\"] (what they say, in order);\n  \"Label\", \"T (°C)\" (beside or under it; \"Interpreter\", \"latex\" for its label); \"Limits\", [lo hi] (as clim).\n  c = colorbar gives a handle: c.Ticks, c.TickLabels, c.Location, c.Label.String, c.Limits, c.Visible read and change it",
        |it, a, nargout| {
            let mut on = true;
            let mut k = 0;
            // one word first: on, off or a side
            if let Some(w) = a.first().and_then(Value::text) {
                let w = w.to_lowercase();
                match w.as_str() {
                    "on" | "show" => k = 1,
                    "off" | "hide" => {
                        on = false;
                        k = 1;
                    }
                    _ => {
                        if let Some((loc, inside)) = cbar_loc(&w) {
                            let f = it.current_axes()?;
                            (f.cbar.loc, f.cbar.inside) = (loc, inside);
                            k = 1;
                        } else if !CBAR_OPTIONS.contains(&w.as_str()) {
                            return Err(Error::msg(format!("unknown colorbar mode \"{w}\""))
                                .hint("use colorbar, colorbar off, a side such as colorbar(\"southoutside\"), or options such as \"Ticks\""));
                        }
                    }
                }
            }
            let mode = interpreter_in(&a[k..])?;
            while k < a.len() {
                let key = str_of(&a[k], "a colorbar option")?.to_lowercase();
                let val = a.get(k + 1).ok_or_else(|| Error::msg(format!("colorbar option \"{key}\" needs a value")))?;
                match key.as_str() {
                    "location" => {
                        let w = str_of(val, "the colorbar location")?;
                        let (loc, inside) = cbar_loc(&w.to_lowercase()).ok_or_else(|| {
                            Error::msg(format!("unknown colorbar location \"{w}\"")).hint("use \"eastoutside\" (the default), \"westoutside\", \"northoutside\", \"southoutside\", or inside the plot \"east\", \"west\", \"north\", \"south\"")
                        })?;
                        let f = it.current_axes()?;
                        (f.cbar.loc, f.cbar.inside) = (loc, inside);
                    }
                    "ticks" => {
                        let t = val.to_matrix()?.data;
                        if t.iter().any(|v| !v.is_finite()) {
                            return Err(Error::msg("the colorbar ticks must be finite numbers"));
                        }
                        if t.windows(2).any(|w| w[1] <= w[0]) {
                            return Err(Error::msg("the colorbar ticks must rise, e.g. [0 0.5 1]"));
                        }
                        it.current_axes()?.cbar.ticks = Some(t.into_vec());
                    }
                    "ticklabels" => {
                        let (_, _, l) = crate::strings::to_strings(val).map_err(|_| Error::msg("TickLabels are texts, e.g. [\"low\" \"high\"]"))?;
                        it.current_axes()?.cbar.labels = Some(l);
                    }
                    "label" => {
                        let l = str_of(val, "the colorbar label")?;
                        it.current_axes()?.clabel = Some(marked(l, mode));
                    }
                    "limits" => {
                        apply_option(it.current_axes()?, "clim", val)?;
                    }
                    m if CBAR_OPTIONS.contains(&m) => {}
                    m => {
                        return Err(Error::msg(format!("unknown colorbar option \"{m}\"")).hint("options: Location, Ticks, TickLabels, Label (and colorbar off)"));
                    }
                }
                k += 2;
            }
            let f = it.current_axes()?;
            if let (Some(t), Some(l)) = (&f.cbar.ticks, &f.cbar.labels) {
                if l.len() > t.len() {
                    return Err(Error::msg(format!("{} tick labels for {} colorbar ticks", l.len(), t.len())).hint("give one label per tick"));
                }
            }
        let f = it.current_axes()?;
        let mut found = false;
        for l in f.layers.iter_mut() {
            match l {
                Layer::Field(fl) => {
                    fl.colorbar = on;
                    found = true;
                }
                Layer::Raster(r) if !matches!(r.pixels, crate::plot::Pixels::Rgba(_)) => {
                    r.colorbar = on;
                    found = true;
                }
                Layer::Bubbles(b) if matches!(b.colors, crate::plot::BubbleColors::Values(_)) => {
                    b.colorbar = on;
                    found = true;
                }
                Layer::Polygons(p) if p.values.is_some() => {
                    p.colorbar = on;
                    found = true;
                }
                Layer::Surface(sf) if sf.has_grid() || !sf.tri.is_empty() || sf.curves.iter().any(|c| !c.values.is_empty()) => found = true,
                _ => {}
            }
        }
        f.colorbar_off = !on;
        if !found && on {
            return Err(Error::msg("the current plot has nothing to show a colour scale for").hint("colorbar goes with grey or indexed images (imshow, image), imagesc, contour and geodensity; a true-colour image has no colour scale"));
        }
        // c = colorbar: a handle, c.Ticks, c.Label.String, … (plot_cbar.rs)
        if nargout > 0 {
            return Ok(vec![it.colorbar_handle()?]);
        }
        none()
    },
    );
    it.register("view", "view(az, el) — viewing angles in degrees of the current surf/mesh plot (default -37.5, 30); view(2) looks from above", |it, a, _| {
        let (az, el) = match a.as_slice() {
            [v] if v.as_scalar().ok() == Some(2.0) => (0.0, 90.0),
            [v] if v.as_scalar().ok() == Some(3.0) => (-37.5, 30.0),
            [v] => pair(v, "view")?,
            [a1, e1] => (a1.as_scalar()?, e1.as_scalar()?),
            _ => return Err(Error::msg("give view(az, el)")),
        };
        let f = it.current_axes()?;
        let mut found = false;
        for l in f.layers.iter_mut() {
            if let Layer::Surface(s) = l {
                (s.az, s.el) = (az, el);
                found = true;
            }
        }
        if !found {
            return Err(Error::msg("the current plot has no surface").hint("view() changes surf and mesh plots"));
        }
        none()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bins() {
        let e = bin_edges(&[1.0, 2.0, 3.0, 4.0], Some(3));
        assert_eq!(e, vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(bin_counts(&[1.0, 2.0, 3.0, 4.0], &e), vec![1.0, 1.0, 2.0]);
        let auto = bin_edges(&(0..100).map(|i| i as f64).collect::<Vec<_>>(), None);
        assert!(auto[0] <= 0.0 && *auto.last().unwrap() > 99.0);
        let w = auto[1] - auto[0];
        assert!([1.0, 2.0, 2.5, 5.0, 10.0, 20.0, 25.0, 50.0].contains(&w), "nice width {w}");
    }
}
