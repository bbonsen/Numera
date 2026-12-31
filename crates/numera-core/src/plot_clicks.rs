//! Clicks in a figure while code runs: `ginput` and `gtext`; and `drawnow`, which shows the
//! current figure while the code goes on (a figure sink, [`Interpreter::set_figure_sink`];
//! `pause` does the same, as in MATLAB). Without a sink `drawnow` does nothing.
//!
//! The interpreter cannot show a window itself. A front end with figure windows (the app)
//! sets a click source ([`Interpreter::set_click_source`]): given the current figure, it
//! shows it, waits for the clicks and returns them in data units. Where there is none (the
//! command line, scripts run from a terminal, the MCP server) both functions fail at once
//! instead of waiting for a click that cannot come.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::Figure;
use crate::time::TimeKind;
use crate::value::Value;

/// What running code asks for: clicks in this figure.
pub struct ClickAsk {
    /// The whole current figure, as drawn so far.
    pub figure: Figure,
    /// How many clicks; None: until Enter.
    pub count: Option<usize>,
    /// What the window says, e.g. "Click 3 points".
    pub prompt: String,
}

/// One click, in the data units of the axes it fell in (seconds on a time axis).
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    pub x: f64,
    pub y: f64,
    /// 1 left, 2 middle, 3 right; a key pressed over the axes gives its character code.
    pub button: u32,
    /// The panel of the figure ("" the figure itself, "2" its third subplot), as the
    /// figure's interactive marks name it.
    pub path: String,
}

pub type ClickSource = Box<dyn FnMut(&ClickAsk) -> std::result::Result<Vec<Click>, String>>;

/// Shows the current figure while code runs (`drawnow`).
pub type FigureSink = Box<dyn FnMut(&Figure)>;

impl Interpreter {
    /// `drawnow`: hand the current figure, as drawn so far, to the figure sink, if there is one
    /// and a figure. An animation (`movie`) is shown as well; it plays by itself.
    pub fn draw_now(&mut self) {
        let Some(mut sink) = self.figure_sink.take() else { return };
        // the selected figure, else the newest plot (never one shown before: drawnow reopens nothing)
        let plots = || self.figures.iter().filter(|f| f.math.is_none());
        let f = self.plot_state.selected.and_then(|n| plots().find(|f| f.number == n)).or_else(|| plots().next_back());
        if let Some(f) = f {
            sink(f);
        }
        self.figure_sink = Some(sink);
    }
}

/// The most clicks one `ginput` without a count takes.
const MOST: usize = 1000;

fn no_window() -> Error {
    Error::msg("there is no figure window to click in here")
        .hint("ginput and gtext wait for clicks in the Numera app; the command line, scripts run from a terminal and the MCP server cannot show a figure to click in")
}

impl Interpreter {
    /// Ask for clicks in the current figure and wait for them.
    fn ask_clicks(&mut self, count: Option<usize>, prompt: String) -> Result<(Vec<Click>, Figure)> {
        if self.clicks.is_none() {
            return Err(no_window());
        }
        let figure = self
            .current_figure()
            .map_err(|_| Error::msg("there is no figure to click in").hint("make a plot first, e.g. plot(x, y), then ginput(1)"))?
            .clone();
        if !figure.frames.is_empty() {
            return Err(Error::msg("the current figure is an animation, which has no axes to click in")
                .hint("draw the plot to click in first (figure(n) and a plot), then ginput or gtext"));
        }
        let ask = ClickAsk { figure, count, prompt };
        let source = self.clicks.as_mut().expect("a click source");
        let got = source(&ask);
        // Stop (or Esc) while waiting ends the run like any other
        self.check_interrupt()?;
        let clicks = got.map_err(Error::msg)?;
        Ok((clicks, ask.figure))
    }
}

/// The time kind of an axis for every click, if all clicks fell in panels with that kind.
fn time_kind(fig: &Figure, clicks: &[Click], y: bool) -> Option<TimeKind> {
    let mut kind = None;
    for c in clicks {
        let p = fig.panel(&c.path)?;
        let k = if y { p.ytime } else { p.xtime }?;
        if kind.is_some_and(|k0| k0 != k) {
            return None;
        }
        kind = Some(k);
    }
    kind
}

fn column(fig: &Figure, clicks: &[Click], y: bool) -> Value {
    let v: Vec<f64> = clicks.iter().map(|c| if y { c.y } else { c.x }).collect();
    let m = Matrix::new(v.len(), 1, v);
    match time_kind(fig, clicks, y) {
        Some(k) => crate::time::value(k, m),
        None => Value::Num(m),
    }
}

/// `ginput(n)`'s count: a whole number from 1 to 1000.
fn count_of(v: &Value) -> Result<usize> {
    let n = v.as_scalar()?;
    if !(1.0..=MOST as f64).contains(&n) || n.fract() != 0.0 {
        return Err(Error::msg(format!("ginput(n) takes a whole number of points from 1 to {MOST}")));
    }
    Ok(n as usize)
}

/// Make the panel a click fell in the current axes (as clicking does in MATLAB), when it is
/// a cell of the current figure's subplot grid.
fn select_panel(it: &mut Interpreter, path: &str) {
    let Ok(k) = path.parse::<usize>() else { return };
    let Ok(f) = it.current_figure() else { return };
    if let Some((m, n)) = f.grid_layout {
        if k < m * n {
            it.plot_state.subplot = Some((m, n, k + 1));
        }
    }
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "drawnow",
        "drawnow — show the current figure now, while the code goes on: in a loop that changes a plot, the app\n  shows each step (an animation as it is computed). drawnow limitrate (and MATLAB's other options) does the\n  same. pause(t) also shows it. On the command line and in scripts run from a terminal it does nothing.",
        |it, a, _| {
            if let Some(v) = a.first() {
                let o = v.as_str().map_err(|_| Error::msg("drawnow takes an option word, e.g. drawnow limitrate"))?;
                if !matches!(o.to_ascii_lowercase().as_str(), "limitrate" | "nocallbacks" | "update" | "expose") {
                    return Err(Error::msg(format!("unknown drawnow option \"{o}\"")).hint("drawnow, drawnow limitrate or drawnow nocallbacks"));
                }
            }
            it.draw_now();
            it.check_interrupt()?;
            Ok(vec![])
        },
    );
    it.register(
        "ginput",
        "[x, y] = ginput(n) — wait for n clicks in the current figure and give their positions in data units (a column each;\n  dates and durations on a time axis). [x, y, button] = ginput(n) also gives the mouse button (1 left, 2 middle,\n  3 right) or the character of a key pressed over the axes. ginput alone takes points until Enter; Enter also ends\n  ginput(n) early with fewer points. P = ginput(n) gives an n×2 matrix. Stop or Esc ends the run. It needs the\n  Numera app: the command line and the MCP server have no figure window to click in",
        |it, a, nargout| {
            let count = a.first().map(count_of).transpose()?;
            let prompt = match count {
                Some(1) => "Click a point".to_string(),
                Some(n) => format!("Click {n} points (Enter ends early)"),
                None => "Click points, then press Enter".to_string(),
            };
            let (clicks, fig) = it.ask_clicks(count, prompt)?;
            if let Some(p) = clicks.last() {
                let path = p.path.clone();
                select_panel(it, &path);
            }
            let (x, y) = (column(&fig, &clicks, false), column(&fig, &clicks, true));
            Ok(match nargout {
                0 | 1 => {
                    let n = clicks.len();
                    let mut m = Matrix::zeros(n, 2);
                    for (i, c) in clicks.iter().enumerate() {
                        m.set(i, 0, c.x);
                        m.set(i, 1, c.y);
                    }
                    vec![Value::Num(m)]
                }
                2 => vec![x, y],
                _ => {
                    let b: Vec<f64> = clicks.iter().map(|c| c.button as f64).collect();
                    vec![x, y, Value::Num(Matrix::new(b.len(), 1, b))]
                }
            })
        },
    );
    it.register(
        "gtext",
        "gtext(\"text\") — wait for a click in the current figure and put the text there; gtext(\"text\", Name, Value…) takes\n  text's options (Color, FontSize, FontWeight, HorizontalAlignment, Rotation…). A string array of several texts places\n  one per click. It needs the Numera app: the command line and the MCP server have no figure window to click in",
        |it, a, _| {
            let Some(first) = a.first() else {
                return Err(Error::msg("give gtext(\"text\")").hint("e.g. gtext(\"peak\")"));
            };
            let (_, _, texts) = crate::strings::to_strings(first).map_err(|_| Error::msg("gtext places text: give gtext(\"text\")"))?;
            if texts.is_empty() {
                return Err(Error::msg("gtext needs a text to place"));
            }
            let opts = &a[1..];
            for t in texts {
                let (clicks, fig) = it.ask_clicks(Some(1), format!("Click where “{t}” goes"))?;
                let Some(c) = clicks.first() else {
                    // Enter without a click places nothing
                    return Ok(vec![]);
                };
                select_panel(it, &c.path.clone());
                let mut args = vec![column(&fig, &clicks[..1], false), column(&fig, &clicks[..1], true), Value::Str(t)];
                args.extend(opts.iter().cloned());
                it.call_named("text", args, 0)?;
            }
            Ok(vec![])
        },
    );
}
