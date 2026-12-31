//! Colorbar handles: `c = colorbar` gives one, and `c.Ticks = [0 0.5 1]`, `c.TickLabels`,
//! `c.Location`, `c.Label.String = "T (°C)"`, `c.Limits` and `c.Visible` read and change the
//! colorbar of the plot it was made for, as the `colorbar` options do.
//!
//! The handle keeps the figure's number and its subplot cell; reading a property looks at the
//! figure as it is now (the ticks as drawn when none were given), setting one goes through the
//! `colorbar` function, so the checks are the same. The interpreter calls in here where it reads
//! and sets `h.Name` on a handle (the object cannot reach the figures itself).

use crate::containers::{struct_val, CellArray, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{CbarLoc, Figure};
use crate::value::Value;

#[derive(Clone, Debug)]
pub(crate) struct ColorbarHandle {
    fig: usize,
    /// The subplot cell (rows, cols, k) the colorbar belongs to.
    sub: Option<(usize, usize, usize)>,
}

const PROPS: &str = "Location, Ticks, TickLabels, Label (Label.String), Limits, Visible";

impl Object for ColorbarHandle {
    fn class(&self) -> &'static str {
        "ColorBar"
    }
    fn display(&self, name: &str) -> String {
        format!("{name} =\n  {} (properties: {PROPS})\n", self.describe())
    }
    fn describe(&self) -> String {
        match self.sub {
            Some((_, _, k)) => format!("ColorBar of figure {}, subplot {k}", self.fig),
            None => format!("ColorBar of figure {}", self.fig),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Is `v` a colorbar handle?
pub(crate) fn is_colorbar(v: &Value) -> bool {
    object_ref::<ColorbarHandle>(v).is_some()
}

fn location_name(loc: CbarLoc, inside: bool) -> &'static str {
    match (loc, inside) {
        (CbarLoc::East, false) => "eastoutside",
        (CbarLoc::West, false) => "westoutside",
        (CbarLoc::North, false) => "northoutside",
        (CbarLoc::South, false) => "southoutside",
        (CbarLoc::East, true) => "east",
        (CbarLoc::West, true) => "west",
        (CbarLoc::North, true) => "north",
        (CbarLoc::South, true) => "south",
    }
}

fn closed(h: &ColorbarHandle) -> Error {
    Error::msg(format!("figure {} of this colorbar is closed", h.fig)).hint("make the plot again and c = colorbar")
}

impl Interpreter {
    /// A handle to the colorbar of the current plot (`c = colorbar`).
    pub(crate) fn colorbar_handle(&self) -> Result<Value> {
        let n = self.current_figure_number().ok_or_else(|| Error::msg("there is no plot to give a colorbar handle for"))?;
        let fig = self.figures.iter().rev().find(|f| f.number == n && f.math.is_none());
        let sub = match (self.plot_state.subplot, fig.and_then(|f| f.grid_layout)) {
            (Some((m, c, k)), Some(g)) if g == (m, c) => Some((m, c, k)),
            _ => None,
        };
        Ok(object_val(ColorbarHandle { fig: n, sub }))
    }

    /// The axes of a colorbar handle, as they are now.
    fn colorbar_axes(&self, h: &ColorbarHandle) -> Result<&Figure> {
        let fig = self.figures.iter().rev().chain(self.plot_state.shown_figures()).find(|f| f.number == h.fig && f.math.is_none()).ok_or_else(|| closed(h))?;
        Ok(match h.sub {
            Some((m, c, k)) if fig.grid_layout == Some((m, c)) => fig.panels.get(k - 1).ok_or_else(|| closed(h))?,
            Some(_) => return Err(closed(h)),
            None => fig,
        })
    }

    /// `c.Name` of a colorbar handle `v` (None: `v` is not one).
    pub(crate) fn colorbar_property(&self, v: &Value, name: &str) -> Option<Result<Value>> {
        let h = object_ref::<ColorbarHandle>(v)?;
        Some(self.colorbar_axes(&h).and_then(|f| {
            let drawn = f.colorbar_now();
            let ticks = || drawn.as_ref().map(|d| d.2.clone()).unwrap_or_default();
            Ok(match name.to_ascii_lowercase().as_str() {
                "location" => Value::Char(location_name(f.cbar.loc, f.cbar.inside).into()),
                "ticks" => Value::Num(Matrix::row_vec(match &f.cbar.ticks {
                    Some(t) => t.clone(),
                    None => ticks().into_iter().map(|t| t.0).collect(),
                })),
                "ticklabels" => {
                    let labels: Vec<String> = match &f.cbar.labels {
                        Some(l) => l.clone(),
                        None => ticks().into_iter().map(|t| crate::tex::interpreter_of(&t.1).1.to_string()).collect(),
                    };
                    Value::Cell(std::rc::Rc::new(CellArray::column(labels.into_iter().map(Value::Char).collect())))
                }
                "label" => {
                    let text = f.clabel.as_deref().map(|l| crate::tex::interpreter_of(l).1.to_string()).unwrap_or_default();
                    struct_val(StructArray::scalar(vec![("String".into(), Value::Char(text))]))
                }
                "limits" => match &drawn {
                    Some((lo, hi, _)) => Value::Num(Matrix::row_vec(vec![*lo, *hi])),
                    None => Value::Num(Matrix::zeros(1, 0)),
                },
                "visible" => Value::Char(if drawn.is_some() { "on" } else { "off" }.into()),
                "type" => Value::Char("colorbar".into()),
                _ => return Err(Error::msg(format!("a ColorBar has no property `{name}`")).hint(format!("its properties: {PROPS}"))),
            })
        }))
    }

    /// `c.Name = v` of a colorbar handle (None: `c` is not one). The colorbar's figure and
    /// subplot become the current ones, as with `set(h, …)`.
    pub(crate) fn set_colorbar_property(&mut self, c: &Value, name: &str, v: &Value) -> Option<Result<()>> {
        let h = object_ref::<ColorbarHandle>(c)?;
        Some((|| {
            self.colorbar_axes(&h)?;
            if self.current_figure_number() != Some(h.fig) && !self.bring_to_front(h.fig) {
                return Err(closed(&h));
            }
            self.plot_state.selected = Some(h.fig);
            if h.sub.is_some() {
                self.plot_state.subplot = h.sub;
            }
            let word = |s: &str| Value::Str(s.into());
            let args = match name.to_ascii_lowercase().as_str() {
                "location" => vec![word("Location"), v.clone()],
                "ticks" => vec![word("Ticks"), v.clone()],
                "ticklabels" => vec![word("TickLabels"), v.clone()],
                "limits" => vec![word("Limits"), v.clone()],
                "label" => {
                    // c.Label = "text", or the struct c.Label.String = "text" made
                    let text = match v {
                        Value::Struct(st) if st.numel() == 1 => st.field_index("String").map(|i| st.elems[0][i].clone()).unwrap_or(Value::Char(String::new())),
                        v => v.clone(),
                    };
                    vec![word("Label"), text]
                }
                "visible" => {
                    let on = match v.text() {
                        Some(t) => match t.to_ascii_lowercase().as_str() {
                            "on" => true,
                            "off" => false,
                            _ => return Err(Error::msg("Visible is \"on\" or \"off\"")),
                        },
                        None => v.is_true(),
                    };
                    vec![word(if on { "on" } else { "off" })]
                }
                _ => return Err(Error::msg(format!("a ColorBar has no settable property `{name}`")).hint(format!("its properties: {PROPS}"))),
            };
            self.call_named("colorbar", args, 0).map(|_| ())
        })())
    }
}
