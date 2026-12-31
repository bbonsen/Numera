//! Support for interactive figures in the app: hover readout, zoom, pan and reset.
//!
//! Every cartesian plot area ends with an invisible marker,
//! `<rect class="nm-axes" data-path="…" data-time="xkind ykind" data-axes="x0 x1 y0 y1 xlog ylog yrev" …/>`
//! (a kind is `datetime`, `duration` or `-`),
//! covering the plot area. From it the app maps the mouse to data values. To zoom or pan
//! it asks the kernel to draw the figure again with new limits ([`Figure::set_view`]),
//! so ticks, labels and clipping stay right; hovering asks for the nearest data point
//! ([`Figure::pick`]).
//!
//! 3-D plots end with `<rect class="nm-3d" data-path data-view="az el">` over the panel;
//! dragging there turns the view ([`Figure::set_rotation`]).
//!
//! The kernel keeps each figure once, plus a [`ViewState`] of the limits and views it was
//! drawn with, so a reset needs no second copy of the data.
//!
//! A path names one panel: `""` for a single plot, `"k"` for subplot cell or stacked
//! panel `k` (0-based), `"k.i"` for panel `i` of a stacked figure (a Bode diagram) in
//! subplot cell `k`.

use super::{Axes, Figure, Layer, PlotKind};
use std::fmt::Write;

/// `kinds` overrides the axis kinds (maps: `lon`, `lat` or `mercator`).
pub(crate) fn axes_marker(s: &mut String, ax: &Axes, path: &str, xtime: Option<crate::time::TimeKind>, ytime: Option<crate::time::TimeKind>, kinds: Option<(&str, &str)>) {
    let b = |v: bool| if v { 1 } else { 0 };
    let t = |k: Option<crate::time::TimeKind>| k.map_or("-", |k| k.name());
    let (xk, yk) = kinds.unwrap_or((t(xtime), t(ytime)));
    let _ = write!(
        s,
        r#"<rect class="nm-axes" data-path="{path}" data-time="{} {}" data-axes="{} {} {} {} {} {} {}" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="none"/>"#,
        xk,
        yk,
        ax.x0,
        ax.x1,
        ax.y0,
        ax.y1,
        b(ax.xlog),
        b(ax.ylog),
        b(ax.yrev),
        ax.left,
        ax.top,
        ax.pw,
        ax.ph
    );
}

pub(crate) fn view_marker(s: &mut String, az: f64, el: f64, path: &str, top: f64, w: f64, h: f64) {
    let _ = write!(
        s,
        r#"<rect class="nm-3d" data-path="{path}" data-view="{az} {el}" x="0" y="{top:.1}" width="{w:.1}" height="{h:.1}" fill="none" stroke="none"/>"#
    );
}

/// The limits and 3-D views of a figure and its panels, without the data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewState {
    pub xlim: Option<(f64, f64)>,
    pub ylim: Option<(f64, f64)>,
    /// The right y axis after `yyaxis` (then `ylim` is the left one's).
    pub y2lim: Option<(f64, f64)>,
    pub view: Option<(f64, f64)>,
    pub panels: Vec<ViewState>,
}

impl ViewState {
    fn panel(&self, path: &str) -> Option<&ViewState> {
        let mut v = self;
        for k in Figure::path_indices(path)? {
            v = v.panels.get(k)?;
        }
        Some(v)
    }
}

/// The nearest data point to a position, for the hover readout.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub x: f64,
    pub y: f64,
    /// The series' legend label, if it has one.
    pub label: Option<String>,
    /// Index of the series in the panel.
    pub series: usize,
    pub color: String,
    /// A point on the right y axis (`yyaxis`): its height in values of the left axis, which
    /// the app maps to the screen.
    pub at_y: Option<f64>,
    /// The tick label at the point's x (a category, `xticklabels`), shown in place of the number.
    pub xname: Option<String>,
    /// The same for y.
    pub yname: Option<String>,
}

impl Figure {
    fn path_indices(path: &str) -> Option<Vec<usize>> {
        if path.is_empty() {
            return Some(vec![]);
        }
        path.split('.').map(|p| p.parse().ok()).collect()
    }

    /// Limits and views as drawn now, to restore later with [`Figure::restore_view`].
    pub fn view_state(&self) -> ViewState {
        let (ylim, y2lim) = self.side_ylims();
        ViewState {
            xlim: self.xlim,
            ylim,
            y2lim,
            view: self.layers.iter().find_map(|l| if let Layer::Surface(s) = l { Some((s.az, s.el)) } else { None }),
            panels: self.panels.iter().map(Figure::view_state).collect(),
        }
    }

    /// Put back the limits and views of a [`ViewState`] (the reset button).
    pub fn restore_view(&mut self, v: &ViewState) {
        self.xlim = v.xlim;
        self.set_side_ylims(v.ylim, v.y2lim);
        if let Some((az, el)) = v.view {
            self.set_surface_view(az, el);
        }
        for (p, pv) in self.panels.iter_mut().zip(&v.panels) {
            p.restore_view(pv);
        }
    }

    pub(crate) fn set_surface_view(&mut self, az: f64, el: f64) -> bool {
        let mut found = false;
        for l in &mut self.layers {
            if let Layer::Surface(s) = l {
                (s.az, s.el) = (az, el);
                found = true;
            }
        }
        found
    }

    /// Turn the 3-D plot at `path` to azimuth `az`, elevation `el` (degrees; elevation is
    /// kept within ±90). Returns false if the panel is not a 3-D plot.
    pub fn set_rotation(&mut self, path: &str, az: f64, el: f64) -> bool {
        let az = (az + 180.0).rem_euclid(360.0) - 180.0;
        let el = el.clamp(-90.0, 90.0);
        self.panel_mut(path).is_some_and(|p| p.set_surface_view(az, el))
    }

    /// The panel a path names.
    pub fn panel(&self, path: &str) -> Option<&Figure> {
        let mut f = self;
        for k in Self::path_indices(path)? {
            f = f.panels.get(k)?;
        }
        Some(f)
    }

    /// Change the limits of the panel at `path`: `Some` sets a limit, `None` restores
    /// the one the figure was drawn with (`original`). Stacked panels share their x axis,
    /// so a new x range applies to all of them (zooming the magnitude of a Bode diagram
    /// also zooms the phase). Returns false if the path names no cartesian panel.
    pub fn set_view(&mut self, original: &ViewState, path: &str, xlim: Option<(f64, f64)>, ylim: Option<(f64, f64)>) -> bool {
        if !self.frames.is_empty() {
            return false; // an animation is not zoomed
        }
        let Some(idx) = Self::path_indices(path) else { return false };
        let (Some(target), Some(orig)) = (self.panel(path), original.panel(path)) else { return false };
        if !target.panels.is_empty() || target.math.is_some() || target.polar {
            return false;
        }
        let (orig_y, orig_y2) = (orig.ylim, orig.y2lim);
        // siblings in a stacked figure (not subplot cells, which are independent)
        let parent_path = idx[..idx.len().saturating_sub(1)].iter().map(|k| k.to_string()).collect::<Vec<_>>().join(".");
        let stacked = !idx.is_empty() && self.panel(&parent_path).is_some_and(|p| p.grid_layout.is_none() && p.panels.len() > 1);
        let siblings: Vec<String> = if stacked {
            let n = self.panel(&parent_path).map_or(0, |p| p.panels.len());
            (0..n).map(|i| if parent_path.is_empty() { i.to_string() } else { format!("{parent_path}.{i}") }).collect()
        } else {
            vec![path.to_string()]
        };
        for sp in &siblings {
            let orig_x = original.panel(sp).and_then(|p| p.xlim);
            if let Some(p) = self.panel_mut(sp) {
                p.xlim = xlim.or(orig_x);
            }
        }
        if let Some(p) = self.panel_mut(path) {
            // a map keeps its y limits in latitude; the app sends map units
            let unproject = |(a, b): (f64, f64)| match p.geo {
                Some(g) => (g.projection.lat(a), g.projection.lat(b)),
                None => (a, b),
            };
            let ylim = ylim.map(unproject);
            if p.yy.is_some() {
                // the right axis zooms and pans with the left one: the same part of its range
                let right = match (ylim, p.side_ranges()) {
                    (Some((lo, hi)), Some((l, r))) => {
                        let rlog = p.side_ylog(true);
                        let (llog, ty) = (p.side_ylog(false), |v: f64, log: bool| if log { v.log10() } else { v });
                        let back = |v: f64| if rlog { 10f64.powf(v) } else { v };
                        Some((back(super::yy::to_right(ty(lo, llog), l, r)), back(super::yy::to_right(ty(hi, llog), l, r))))
                    }
                    _ => orig_y2,
                };
                p.set_side_ylims(ylim.or(orig_y), right);
            } else {
                p.ylim = ylim.or(orig_y);
            }
        }
        true
    }

    fn panel_mut(&mut self, path: &str) -> Option<&mut Figure> {
        let mut f = self;
        for k in Self::path_indices(path)? {
            f = f.panels.get_mut(k)?;
        }
        Some(f)
    }

    /// The data point of the panel at `path` nearest to (x, y), measuring distance in
    /// units of `(xspan, yspan)` (the visible ranges, in axis units: log10 on a log axis)
    /// so that both axes count alike. Points farther than `max` (a fraction of the span)
    /// are ignored.
    pub fn pick(&self, path: &str, x: f64, y: f64, xspan: f64, yspan: f64, max: f64) -> Option<Pick> {
        let mut pk = self.pick_point(path, x, y, xspan, yspan, max)?;
        // a point on a labelled tick (a category of bar(C, y), plot(C, y)) reads by its name
        let p = self.panel(path)?;
        let name = |ticks: &[(f64, String)], v: f64| ticks.iter().find(|t| (t.0 - v).abs() <= 1e-9 * v.abs().max(1.0)).map(|t| crate::tex::plain_text(&t.1));
        pk.xname = name(&p.xticklabels, pk.x);
        pk.yname = name(&p.yticklabels, pk.y);
        Some(pk)
    }

    fn pick_point(&self, path: &str, x: f64, y: f64, xspan: f64, yspan: f64, max: f64) -> Option<Pick> {
        let p = self.panel(path)?;
        if let (Some((left, right)), Some((l, r))) = (p.side_views(), p.side_ranges()) {
            // two y axes: (x, y) and the span are in values of the left one
            let ty = |v: f64| if left.ylog { v.log10() } else { v };
            let yr = super::yy::to_right(ty(y), l, r);
            let yr = if right.ylog { 10f64.powf(yr) } else { yr };
            let a = left.pick_scored(x, y, xspan, yspan, max);
            let b = right.pick_scored(x, yr, xspan, yspan * (r.1 - r.0) / (l.1 - l.0), max).map(|(d, mut pk)| {
                pk.series += left.series.len();
                let ya = super::yy::to_right(if right.ylog { pk.y.log10() } else { pk.y }, r, l);
                pk.at_y = Some(if left.ylog { 10f64.powf(ya) } else { ya });
                (d, pk)
            });
            return match (a, b) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a.1 } else { b.1 }),
                (a, b) => a.or(b).map(|v| v.1),
            };
        }
        p.pick_scored(x, y, xspan, yspan, max).map(|v| v.1)
    }

    /// [`Figure::pick`] in one panel, with the distance of the point found.
    fn pick_scored(&self, x: f64, y: f64, xspan: f64, yspan: f64, max: f64) -> Option<(f64, Pick)> {
        let p = self;
        // a map is picked in map units, as drawn
        let projected;
        let p = if p.geo.is_some() {
            projected = p.projected();
            &projected
        } else {
            p
        };
        let tx = |v: f64| if p.xlog { v.log10() } else { v };
        let ty = |v: f64| if p.ylog { v.log10() } else { v };
        let (cx, cy) = (tx(x), ty(y));
        let (sx, sy) = (xspan.abs().max(1e-300), yspan.abs().max(1e-300));
        // samples, and points read off a line between samples; a sample close by wins
        let mut sample: Option<(f64, Pick)> = None;
        let mut between: Option<(f64, Pick)> = None;
        for (i, ser) in p.series.iter().enumerate() {
            let line = matches!(ser.kind, PlotKind::Line | PlotKind::Area | PlotKind::Stairs);
            let consider = |best: &mut Option<(f64, Pick)>, px: f64, py: f64, d: f64| {
                if d.is_finite() && d <= max && best.as_ref().is_none_or(|b| d < b.0) {
                    *best = Some((d, Pick { x: px, y: py, label: ser.label.as_deref().map(crate::tex::plain_text), series: i, color: p.series_color(i), at_y: None, xname: None, yname: None }));
                }
            };
            for (k, (&px, &py)) in ser.x.iter().zip(&ser.y).enumerate() {
                let (dx, dy) = ((tx(px) - cx) / sx, (ty(py) - cy) / sy);
                consider(&mut sample, px, py, (dx * dx + dy * dy).sqrt());
                // on a line, a point between samples reads the interpolated value
                if line && k + 1 < ser.x.len() {
                    let (qx, qy) = (ser.x[k + 1], ser.y[k + 1]);
                    let (ax, bx) = (tx(px), tx(qx));
                    if (ax - cx) * (bx - cx) < 0.0 {
                        let f = (cx - ax) / (bx - ax);
                        let iy_axis = ty(py) + f * (ty(qy) - ty(py));
                        let d = ((iy_axis - cy) / sy).abs();
                        let iy = if p.ylog { 10f64.powf(iy_axis) } else { iy_axis };
                        consider(&mut between, x, iy, d);
                    }
                }
            }
        }
        const SNAP: f64 = 0.03;
        match (sample, between) {
            (Some(s), _) if s.0 <= SNAP => Some(s),
            (Some(s), Some(b)) => Some(if s.0 <= b.0 { s } else { b }),
            (s, b) => s.or(b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::Series;

    fn line(x: Vec<f64>, y: Vec<f64>) -> Series {
        Series { x, y, kind: PlotKind::Line, label: Some("a".into()) }
    }

    #[test]
    fn markers_and_view() {
        let mut f = Figure { series: vec![line(vec![0.0, 1.0, 2.0], vec![0.0, 1.0, 4.0])], ..Default::default() };
        let svg = f.to_svg();
        assert!(svg.contains(r#"class="nm-axes" data-path="""#), "{svg}");
        let orig = f.view_state();
        assert!(f.set_view(&orig, "", Some((0.5, 1.5)), None));
        assert_eq!(f.xlim, Some((0.5, 1.5)));
        let svg = f.to_svg();
        assert!(svg.contains("data-axes=\"0.5 1.5 "), "{svg}");
        assert!(f.set_view(&orig, "", None, None));
        assert_eq!(f.xlim, None);
    }

    #[test]
    fn stacked_panels_share_x() {
        let bode = Figure {
            panels: vec![
                Figure { series: vec![line(vec![0.1, 1.0, 10.0], vec![0.0, -3.0, -20.0])], xlog: true, ..Default::default() },
                Figure { series: vec![line(vec![0.1, 1.0, 10.0], vec![0.0, -45.0, -90.0])], xlog: true, ..Default::default() },
            ],
            ..Default::default()
        };
        let mut f = Figure { grid_layout: Some((1, 2)), panels: vec![bode, Figure::default()], ..Default::default() };
        let svg = f.to_svg();
        assert!(svg.contains(r#"data-path="0.0""#) && svg.contains(r#"data-path="0.1""#));
        let orig = f.view_state();
        assert!(f.set_view(&orig, "0.1", Some((0.5, 5.0)), Some((-60.0, 0.0))));
        assert_eq!(f.panel("0.0").unwrap().xlim, Some((0.5, 5.0)));
        assert_eq!(f.panel("0.0").unwrap().ylim, None, "y stays per panel");
        assert_eq!(f.panel("0.1").unwrap().ylim, Some((-60.0, 0.0)));
        assert!(!f.set_view(&orig, "0", None, None), "a stacked container is not one axes");
        assert!(!f.set_view(&orig, "7", None, None));
        f.restore_view(&orig);
        assert_eq!(f.view_state(), orig);
    }

    #[test]
    fn rotate_and_reset_a_surface() {
        let sf = super::super::layer::Surface { x: vec![0.0, 1.0], y: vec![0.0, 1.0], z: vec![0.0, 1.0, 1.0, 2.0], mesh: false, az: -37.5, el: 30.0, ..Default::default() };
        let mut f = Figure { layers: vec![Layer::Surface(sf)], ..Default::default() };
        let svg = f.to_svg();
        assert!(svg.contains(r#"class="nm-3d" data-path="" data-view="-37.5 30""#), "{svg}");
        let orig = f.view_state();
        assert!(f.set_rotation("", 200.0, 120.0));
        assert_eq!(f.view_state().view, Some((-160.0, 90.0)));
        assert!(f.to_svg().contains(r#"data-view="-160 90""#));
        f.restore_view(&orig);
        assert_eq!(f.view_state().view, Some((-37.5, 30.0)));
        assert!(!Figure::default().set_rotation("", 0.0, 0.0));
    }

    #[test]
    fn pick_nearest_and_interpolated() {
        let f = Figure { series: vec![line(vec![0.0, 1.0, 2.0], vec![0.0, 1.0, 4.0])], ..Default::default() };
        let p = f.pick("", 1.02, 1.1, 2.0, 4.0, 0.1).unwrap();
        assert_eq!((p.x, p.y, p.label.as_deref()), (1.0, 1.0, Some("a")));
        // between samples on a line: the interpolated value
        let p = f.pick("", 1.5, 2.5, 2.0, 4.0, 0.1).unwrap();
        assert_eq!((p.x, p.y), (1.5, 2.5));
        assert!(f.pick("", 0.0, 3.5, 2.0, 4.0, 0.1).is_none(), "too far away");
    }
}
