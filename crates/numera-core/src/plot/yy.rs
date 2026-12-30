//! Two y axes (`yyaxis left` / `yyaxis right`, `plotyy`).
//!
//! The figure's own fields hold the side that is active: its series, layers, y label,
//! limits, unit, scale and ticks. The other side waits in [`YSide::other`], and
//! `yyaxis` swaps the two, so `plot`, `hold`, `ylim`, `ylabel`, `yticks` and units work
//! on the active side with no change of their own. To draw, the figure is split into a
//! left and a right view ([`Figure::side_views`]) that share the x axis.

use super::{Axes, Figure, Style, PALETTE};
use crate::plot::Dash;

/// The y axis of the side that is not active, with its plots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct YSide {
    /// The figure's own fields hold the right side now.
    pub right: bool,
    /// The other side: its series, styles, layers and y axis. None in the one-side views
    /// that drawing makes.
    pub other: Option<Box<Figure>>,
}

/// Default colour of a side: the first two colours of the palette.
pub(crate) fn side_color(right: bool) -> &'static str {
    PALETTE[usize::from(right)]
}

/// Lines on one side share its colour, so they take turns of line style.
const DASHES: [Dash; 4] = [Dash::Solid, Dash::Dashed, Dash::Dotted, Dash::DashDot];

impl Figure {
    /// `yyaxis left` / `yyaxis right`: make that side active. The first call puts the plots
    /// already there on the left.
    pub fn yyaxis(&mut self, right: bool) {
        if self.yy.is_none() {
            self.yy = Some(YSide { right: false, other: Some(Box::default()) });
        }
        if self.yy.as_ref().is_some_and(|y| y.right != right) {
            self.swap_sides();
        }
    }

    /// Is the right side active (after `yyaxis right`)?
    pub fn right_active(&self) -> bool {
        self.yy.as_ref().is_some_and(|y| y.right)
    }

    /// Swap the plots and y axis of the active side with those of the other.
    fn swap_sides(&mut self) {
        let Some(y) = &mut self.yy else { return };
        let Some(o) = y.other.as_deref_mut() else { return };
        y.right = !y.right;
        std::mem::swap(&mut self.series, &mut o.series);
        std::mem::swap(&mut self.styles, &mut o.styles);
        std::mem::swap(&mut self.layers, &mut o.layers);
        std::mem::swap(&mut self.layer_styles, &mut o.layer_styles);
        std::mem::swap(&mut self.layers_first, &mut o.layers_first);
        std::mem::swap(&mut self.ylabel, &mut o.ylabel);
        std::mem::swap(&mut self.yunit, &mut o.yunit);
        std::mem::swap(&mut self.ylim, &mut o.ylim);
        std::mem::swap(&mut self.ylog, &mut o.ylog);
        std::mem::swap(&mut self.ytime, &mut o.ytime);
        std::mem::swap(&mut self.yticklabels, &mut o.yticklabels);
        std::mem::swap(&mut self.yreverse, &mut o.yreverse);
        // lines and bands across the y axis (yline, yregion) belong to a side; those across x to both
        let (shared, mine): (Vec<_>, Vec<_>) = std::mem::take(&mut self.refs).into_iter().partition(|r| r.vertical);
        self.refs = shared.into_iter().chain(std::mem::replace(&mut o.refs, mine)).collect();
        let (shared, mine): (Vec<_>, Vec<_>) = std::mem::take(&mut self.regions).into_iter().partition(|g| g.vertical);
        self.regions = shared.into_iter().chain(std::mem::replace(&mut o.regions, mine)).collect();
    }

    /// A new plot without `hold` replaces the plots of the active side only.
    pub(crate) fn clear_side(&mut self) {
        self.series.clear();
        self.styles.clear();
        self.layers.clear();
        self.layer_styles.clear();
        self.layers_first = false;
        self.ylim = None;
        self.yunit = None;
        self.ytime = None;
        self.yticklabels.clear();
    }

    /// The left and the right side as figures of their own, for drawing; None without
    /// `yyaxis`. Both have the shared x axis; the left one also has everything drawn once
    /// (title, notes, lines across the axes).
    pub(crate) fn side_views(&self) -> Option<(Figure, Figure)> {
        let y = self.yy.as_ref()?;
        let other = y.other.as_deref()?;
        let mut active = self.clone();
        active.yy = None;
        let mut rest = Figure {
            series: other.series.clone(),
            styles: other.styles.clone(),
            layers: other.layers.clone(),
            layer_styles: other.layer_styles.clone(),
            layers_first: other.layers_first,
            ylabel: other.ylabel.clone(),
            yunit: other.yunit.clone(),
            ylim: other.ylim,
            ylog: other.ylog,
            ytime: other.ytime,
            yticklabels: other.yticklabels.clone(),
            yreverse: other.yreverse,
            refs: other.refs.clone(),
            regions: other.regions.clone(),
            ..Figure::default()
        };
        // the x axis is shared
        rest.xlim = self.xlim;
        rest.xlog = self.xlog;
        rest.xtime = self.xtime;
        rest.xunit = self.xunit.clone();
        rest.xticklabels = self.xticklabels.clone();
        rest.colormap = self.colormap.clone();
        rest.legend_loc = self.legend_loc;
        let (mut left, mut right) = if y.right { (rest, active) } else { (active, rest) };
        if y.right {
            // what is drawn once goes with the left view
            left.title = right.title.take();
            left.subtitle = right.subtitle.take();
            left.xlabel = right.xlabel.take();
            left.grid = std::mem::take(&mut right.grid);
            left.notes = std::mem::take(&mut right.notes);
            // lines across x go with the left view; the right's lines across y stay with it
            let (shared, own): (Vec<_>, Vec<_>) = std::mem::take(&mut right.refs).into_iter().partition(|r| r.vertical);
            left.refs.extend(shared);
            right.refs = own;
            let (shared, own): (Vec<_>, Vec<_>) = std::mem::take(&mut right.regions).into_iter().partition(|g| g.vertical);
            left.regions.extend(shared);
            right.regions = own;
            left.texts = std::mem::take(&mut right.texts);
            left.theme = right.theme;
            left.size = right.size;
            left.axes_off = right.axes_off;
        } else {
            right.grid = false;
        }
        left.yy = Some(YSide { right: false, other: None });
        right.yy = Some(YSide { right: true, other: None });
        Some((left, right))
    }

    /// Does this side have data for the x range?
    pub(crate) fn has_data(&self) -> bool {
        !self.series.is_empty() || self.layers.iter().any(|l| l.bounds().is_some())
    }

    /// The default colour of series and layers on this side, when it is one (a view of
    /// [`Figure::side_views`] or a figure after `yyaxis`).
    pub(crate) fn side_default_color(&self) -> Option<&'static str> {
        self.yy.as_ref().map(|y| side_color(y.right))
    }

    /// The style of series `i` on a side: lines in the side's colour take turns of line style.
    pub(crate) fn side_style(&self, i: usize, mut st: Style) -> Style {
        if self.yy.is_some() && st.color.is_none() && st.dash.is_none() {
            let k = self.series[..i.min(self.series.len())].iter().filter(|s| s.kind == super::PlotKind::Line).count();
            if k > 0 && self.series.get(i).is_some_and(|s| s.kind == super::PlotKind::Line) {
                st.dash = Some(DASHES[k % DASHES.len()]);
            }
        }
        st
    }

    /// The y ranges (axis units) the left and right sides are drawn with, for zooming both
    /// alike.
    pub(crate) fn side_ranges(&self) -> Option<((f64, f64), (f64, f64))> {
        let (l, r) = self.side_views()?;
        let (a, b) = (l.make_axes(0.0, 0.0, 100.0, 100.0), r.make_axes(0.0, 0.0, 100.0, 100.0));
        Some(((a.y0, a.y1), (b.y0, b.y1)))
    }
}

/// Limits of an axis; None: from the data.
type Lim = Option<(f64, f64)>;

impl Figure {
    /// The y limits of the left and the right side (None: from the data); `ylim` and None
    /// without `yyaxis`.
    pub(crate) fn side_ylims(&self) -> (Lim, Lim) {
        match &self.yy {
            Some(YSide { right, other: Some(o) }) => {
                if *right {
                    (o.ylim, self.ylim)
                } else {
                    (self.ylim, o.ylim)
                }
            }
            _ => (self.ylim, None),
        }
    }

    pub(crate) fn set_side_ylims(&mut self, left: Lim, right: Lim) {
        match &mut self.yy {
            Some(YSide { right: r, other: Some(o) }) => {
                if *r {
                    (o.ylim, self.ylim) = (left, right);
                } else {
                    (self.ylim, o.ylim) = (left, right);
                }
            }
            _ => self.ylim = left,
        }
    }

    /// Is that side's y axis logarithmic?
    pub fn side_ylog(&self, right: bool) -> bool {
        match &self.yy {
            Some(YSide { right: r, other: Some(o) }) if *r != right => o.ylog,
            _ => self.ylog,
        }
    }
}

/// A y value (axis units) of the left axis as the same height on the right axis.
pub(crate) fn to_right(v: f64, (a, b): (f64, f64), (c, d): (f64, f64)) -> f64 {
    c + (v - a) / (b - a) * (d - c)
}

/// The right axis of a view: the x range of the left one, its own y range.
/// `has` says which sides have data: an empty side's range (0 to 1) does not count.
pub(crate) fn share_x(left: &mut Axes, right: &mut Axes, fixed_x: bool, has: (bool, bool)) {
    if !has.0 && has.1 {
        (left.x0, left.x1) = (right.x0, right.x1);
    } else if !fixed_x && has.1 {
        left.x0 = left.x0.min(right.x0);
        left.x1 = left.x1.max(right.x1);
    }
    right.x0 = left.x0;
    right.x1 = left.x1;
}
