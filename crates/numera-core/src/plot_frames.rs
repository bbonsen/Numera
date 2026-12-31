//! Animations from the plot functions that exist: `F(k) = getframe` keeps the current figure as a
//! frame (a struct with MATLAB's fields `cdata`, here the frame object, and `colormap`), and
//! `movie(F)` makes the current figure an animation of the frames (drawn by `plot/frames.rs`: an
//! SVG that plays in the app and as a file; PNG and PDF show the last frame).
//!
//! ```text
//! figure(1)
//! for k = 1:40, pdeplot(model, "XYData", u(:, k), "ColorLimits", [0 1]); F(k) = getframe; end
//! movie(F, 0, 10)
//! ```

use crate::containers::{struct_val, StructArray};
use crate::error::{Error, Result};
use crate::handles::{object_ref, object_val, Object};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::Figure;
use crate::value::Value;
use std::rc::Rc;

/// One frame: a copy of a figure as it was drawn.
#[derive(Clone, Debug)]
pub struct Frame(pub Rc<Figure>);

impl Object for Frame {
    fn class(&self) -> &'static str {
        "frame"
    }
    fn display(&self, name: &str) -> String {
        format!("{name} = {}\n", self.describe())
    }
    fn describe(&self) -> String {
        match &self.0.title {
            Some(t) => format!("frame of a figure (\"{t}\")"),
            None => "frame of a figure".into(),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The frames in movie's first argument: a struct array from getframe, frame objects, or a cell
/// array of either.
fn frames_of(v: &Value, out: &mut Vec<Rc<Figure>>) -> Result<()> {
    match v {
        Value::Struct(s) => {
            let f = s.fields.iter().position(|n| n == "cdata").ok_or_else(|| Error::msg("movie: the frames are a struct array from getframe (with a field cdata)"))?;
            for e in &s.elems {
                frames_of(&e[f], out)?;
            }
            Ok(())
        }
        Value::Cell(c) => c.data.iter().try_for_each(|x| frames_of(x, out)),
        v => match object_ref::<Frame>(v) {
            Some(fr) => {
                out.push(fr.0);
                Ok(())
            }
            None => Err(Error::msg(format!("movie: {} is not a frame", v.type_name())).hint("collect frames with F(k) = getframe in the loop that draws them")),
        },
    }
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "getframe",
        "F = getframe / getframe(gcf) — the current figure as a frame of an animation, in a loop that draws it: F(k) = getframe;\n  movie(F) then plays them. The next plot draws into the same figure (as after figure(n)). F.cdata holds the frame (a figure, not pixels), F.colormap is empty.",
        |it, a, _| {
            if a.len() > 1 {
                return Err(Error::msg("getframe takes at most one argument, the figure (gcf)"));
            }
            let fig = it.current_figure().map_err(|_| Error::msg("getframe: there is no figure to keep yet").hint("draw one first, e.g. pdeplot(model, \"XYData\", u)"))?.clone();
            if !fig.frames.is_empty() {
                return Err(Error::msg("getframe: the current figure is an animation already"));
            }
            // as figure(n): the next plot of the loop draws into this figure, not a new one
            if fig.number > 0 {
                it.plot_state.selected = Some(fig.number);
            }
            let s = StructArray {
                rows: 1,
                cols: 1,
                fields: vec!["cdata".into(), "colormap".into()],
                elems: vec![vec![object_val(Frame(Rc::new(fig))), Value::Num(Matrix::zeros(0, 0))]],
                nd: Vec::new(),
                class: None,
            };
            Ok(vec![struct_val(s)])
        },
    );
    it.register(
        "movie",
        "movie(F) / movie(F, n) / movie(F, n, fps) — the frames F (from F(k) = getframe) as an animation in the current figure:\n  n times (0 or no n: over and over), fps frames per second (12). It plays in the app and in an SVG file (saveas(gcf,\n  \"anim.svg\")); PNG, PDF and documents show the last frame. At most 300 frames and 20 MB of SVG: give every k-th, movie(F(1:k:end)).\n  saveas(gcf, \"anim.gif\") writes an animated GIF: with many frames it takes a while and grows large (a few hundred frames:\n  tens of MB); exportgraphics(gcf, \"anim.gif\", \"Resolution\", 48) gives a smaller one.\n  Fix the scales of the frames (pdeplot's \"ColorLimits\", xlim, ylim) so that the axes do not jump.",
        |it, a, _| {
            let first = a.first().ok_or_else(|| Error::msg("movie needs the frames: movie(F)"))?;
            let mut frames = Vec::new();
            frames_of(first, &mut frames)?;
            if frames.is_empty() {
                return Err(Error::msg("movie: there are no frames"));
            }
            let max = crate::plot::frames::MAX_FRAMES;
            if frames.len() > max {
                let k = frames.len().div_ceil(max);
                return Err(Error::msg(format!("movie: {} frames is more than {max}", frames.len())).hint(format!("give every {k}-th: movie(F(1:{k}:end))")));
            }
            // the app gets the figure inline: keep the whole SVG within a budget
            let bytes: usize = frames.iter().map(|f| f.to_svg_export().len()).sum();
            let budget = crate::plot::frames::MAX_BYTES;
            if bytes > budget {
                let k = bytes.div_ceil(budget);
                return Err(Error::msg(format!("movie: the {} frames take {:.0} MB of SVG, more than {} MB", frames.len(), bytes as f64 / 1e6, budget / 1_000_000))
                    .hint(format!("give every {k}-th: movie(F(1:{k}:end)), or draw fewer points per frame (a coarser mesh)")));
            }
            let count = |v: Option<&Value>, what: &str| -> Result<f64> {
                match v {
                    None => Ok(0.0),
                    Some(v) => {
                        let x = v.as_scalar()?;
                        if !(x >= 0.0 && x.is_finite()) {
                            return Err(Error::msg(format!("movie: {what} must be ≥ 0, got {x}")));
                        }
                        Ok(x)
                    }
                }
            };
            let repeat = count(a.get(1), "n")?;
            if repeat.fract() != 0.0 {
                return Err(Error::msg("movie: n is a whole number of times (0 for ever)"));
            }
            let fps = count(a.get(2), "fps")?;
            let anim = Figure { frames: frames.iter().map(|f| Figure { number: 0, ..(**f).clone() }).collect(), fps, repeat: repeat as usize, ..Default::default() };
            match it.current_figure() {
                Ok(cur) => {
                    // in place of the current figure (the last frame a loop left there)
                    *cur = Figure { number: cur.number, name: cur.name.take(), size: cur.size, ..anim };
                }
                Err(_) => it.push_figure(anim),
            }
            Ok(vec![])
        },
    );
}
