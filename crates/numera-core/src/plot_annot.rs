//! Annotation builtins: `xline`, `yline`, `xregion`, `yregion`, `text`, `subtitle`, `sgtitle`.
//! They add to the current plot whether or not `hold` is on, as in MATLAB, and start an
//! empty plot when there is none.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::plot::annot::{Align, AnnotKind, Annotation, Note, RefLine, Region};
use crate::plot::{parse_linespec, Dash, Figure};
use crate::plot_cmds::{color_arg, str_of};
use crate::units::Unit;
use crate::value::Value;

/// The current plot, or a new empty one.
fn target(it: &mut Interpreter) -> Result<&mut Figure> {
    if it.current_axes().is_err() {
        it.push_figure(Figure { grid: false, ..Default::default() });
    }
    it.current_axes()
}

/// Positions on an axis: numbers, datetimes or durations (seconds on a time axis), or
/// quantities (in the axis's unit).
fn positions(v: &Value, unit: &Option<Unit>, axis: &str) -> Result<Vec<f64>> {
    Ok(match (v, unit) {
        (Value::Time(t), _) => t.local().data.to_vec(),
        (Value::Quantity(q), Some(u)) => q.in_unit(u)?.data.to_vec(),
        (Value::Quantity(q), None) => {
            return Err(Error::msg(format!("the {axis} axis has no unit; give the positions as plain numbers, not {}", crate::units::what(&q.unit))));
        }
        (v, _) => v.to_matrix()?.data.into_vec(),
    })
}

/// Labels for `n` lines: one each, or one for all.
fn labels_for(v: &Value, n: usize) -> Result<Vec<String>> {
    let (_, _, l) = crate::strings::to_strings(v)?;
    match l.len() {
        1 => Ok(vec![l[0].clone(); n]),
        k if k == n => Ok(l),
        k => Err(Error::msg(format!("{k} labels for {n} lines")).hint("give one label, or one per line")),
    }
}

fn is_text(v: &Value) -> bool {
    matches!(v, Value::Str(_) | Value::Char(_) | Value::Strs(_)) || matches!(v, Value::Cell(c) if c.data.iter().all(|x| x.text().is_some()))
}

fn align_of(v: &Value, key: &str) -> Result<Align> {
    let s = str_of(v, key)?;
    Align::parse(&s).ok_or_else(|| Error::msg(format!("unknown {key} \"{s}\"")).hint("use left, center or right; top, middle or bottom"))
}

fn alpha_of(v: &Value, key: &str) -> Result<f64> {
    let a = v.as_scalar()?;
    if !(0.0..=1.0).contains(&a) {
        return Err(Error::msg(format!("{key} is between 0 and 1, got {}", crate::value::fmt_num(a))));
    }
    Ok(a)
}

/// `xline(x)`, `xline(x, "r--", "label", Name, Value)`; `yline` the same along y.
fn ref_lines(it: &mut Interpreter, a: &[Value], vertical: bool) -> Result<Vec<Value>> {
    let name = if vertical { "xline" } else { "yline" };
    let Some(first) = a.first() else {
        return Err(Error::msg(format!("give {name}(value)")).hint(format!("e.g. {name}(2, \"r--\", \"limit\")")));
    };
    let f = target(it)?;
    let at = positions(first, if vertical { &f.xunit } else { &f.yunit }, if vertical { "x" } else { "y" })?;
    let mut base = RefLine { vertical, at: 0.0, color: None, dash: Dash::Solid, width: 1.2, alpha: 1.0, label: None, along: Align::End, side: Align::End, aligned: vertical };
    let mut labels: Vec<Option<String>> = vec![None; at.len()];
    let mut k = 1;
    if let Some(Value::Str(s) | Value::Char(s)) = a.get(k) {
        if let Some(st) = parse_linespec(s).filter(|st| st.marker.is_none()) {
            base.color = st.color.or(base.color);
            base.dash = st.dash.unwrap_or(Dash::Solid);
            k += 1;
        }
    }
    if let Some(v) = a.get(k).filter(|v| is_text(v) && !is_key(v)) {
        labels = labels_for(v, at.len())?.into_iter().map(Some).collect();
        k += 1;
    }
    while k < a.len() {
        let key = str_of(&a[k], "an option name")?.to_lowercase();
        if !is_key(&a[k]) || key.starts_with("face") || key == "edgecolor" {
            return Err(Error::msg(format!("{name} has no option \"{key}\""))
                .hint("options: Color, LineStyle, LineWidth, Alpha, Label, LabelVerticalAlignment, LabelHorizontalAlignment, LabelOrientation"));
        }
        let val = a.get(k + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "color" => base.color = Some(color_arg(val, "the line")?),
            "linestyle" => base.dash = crate::plot::parse_dash(&str_of(val, "the line style")?).ok_or_else(|| Error::msg("the line style is \"-\", \"--\", \":\", \"-.\" or \"none\""))?,
            "linewidth" => base.width = val.as_scalar()?.max(0.1),
            "alpha" => base.alpha = alpha_of(val, "Alpha")?,
            "label" => labels = labels_for(val, at.len())?.into_iter().map(Some).collect(),
            "labelverticalalignment" => {
                let v = align_of(val, "LabelVerticalAlignment")?;
                if vertical { base.along = v } else { base.side = v }
            }
            "labelhorizontalalignment" => {
                let v = align_of(val, "LabelHorizontalAlignment")?;
                if vertical { base.side = v } else { base.along = v }
            }
            "labelorientation" => {
                base.aligned = match str_of(val, "LabelOrientation")?.to_lowercase().as_str() {
                    "aligned" => vertical,
                    "horizontal" => false,
                    o => return Err(Error::msg(format!("LabelOrientation is \"aligned\" or \"horizontal\", got \"{o}\""))),
                }
            }
            // the name shows as the line's label, unless a label was given
            "displayname" => {
                if labels.iter().all(Option::is_none) {
                    labels = labels_for(val, at.len())?.into_iter().map(Some).collect();
                }
            }
            "fontsize" | "labelcolor" | "interpreter" | "handlevisibility" => {}
            _ => {
                return Err(Error::msg(format!("{name} has no option \"{key}\""))
                    .hint("options: Color, LineStyle, LineWidth, Alpha, Label, LabelVerticalAlignment, LabelHorizontalAlignment, LabelOrientation"))
            }
        }
        k += 2;
    }
    for (x, l) in at.into_iter().zip(labels) {
        f.refs.push(RefLine { at: x, label: l, ..base.clone() });
    }
    Ok(vec![])
}

fn is_key(v: &Value) -> bool {
    v.text().is_some_and(|s| {
        matches!(
            s.to_lowercase().as_str(),
            "color" | "linestyle" | "linewidth" | "alpha" | "label" | "labelverticalalignment" | "labelhorizontalalignment" | "labelorientation" | "displayname" | "fontsize" | "labelcolor" | "interpreter" | "handlevisibility" | "facecolor" | "facealpha" | "edgecolor"
        )
    })
}

/// `xregion(x1, x2)`, `yregion(y1, y2)`: bands between pairs of values.
fn regions(it: &mut Interpreter, a: &[Value], vertical: bool) -> Result<Vec<Value>> {
    let name = if vertical { "xregion" } else { "yregion" };
    let (Some(lo), Some(hi)) = (a.first(), a.get(1)) else {
        return Err(Error::msg(format!("give {name}(lo, hi)")).hint(format!("e.g. {name}(2, 4); several bands as {name}([1 5], [2 6])")));
    };
    let f = target(it)?;
    let (unit, axis) = if vertical { (&f.xunit, "x") } else { (&f.yunit, "y") };
    let (lo, hi) = (positions(lo, unit, axis)?, positions(hi, unit, axis)?);
    if lo.len() != hi.len() {
        return Err(Error::msg(format!("{} band starts but {} ends", lo.len(), hi.len())));
    }
    let mut base = Region { vertical, lo: 0.0, hi: 0.0, color: None, alpha: 0.25, edge: None };
    let mut k = 2;
    while k < a.len() {
        let key = str_of(&a[k], "an option name")?.to_lowercase();
        let val = a.get(k + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "facecolor" | "color" => base.color = Some(color_arg(val, "the band")?),
            "facealpha" | "alpha" => base.alpha = alpha_of(val, "FaceAlpha")?,
            "edgecolor" => base.edge = Some(color_arg(val, "the band's edge")?),
            "handlevisibility" => {}
            "displayname" => return Err(Error::msg(format!("{name} has no \"DisplayName\": a band is not in the legend")).hint("name it with text(x, y, \"name\")")),
            _ => return Err(Error::msg(format!("{name} has no option \"{key}\"")).hint("options: FaceColor, FaceAlpha, EdgeColor")),
        }
        k += 2;
    }
    for (l, h) in lo.into_iter().zip(hi) {
        f.regions.push(Region { lo: l, hi: h, ..base.clone() });
    }
    Ok(vec![])
}

/// `text(x, y, "…")`, `text(x, y, z, "…")`, then options.
fn text(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let at = a.iter().position(is_text).ok_or_else(|| Error::msg("give text(x, y, \"text\")").hint("e.g. text(2, 0.5, \"peak\")"))?;
    if !(2..=3).contains(&at) {
        return Err(Error::msg("give text(x, y, \"text\") or text(x, y, z, \"text\")"));
    }
    let f = target(it)?;
    let xs = positions(&a[0], &f.xunit, "x")?;
    let ys = positions(&a[1], &f.yunit, "y")?;
    let zs = if at == 3 { Some(a[2].to_matrix()?.data) } else { None };
    if xs.len() != ys.len() || zs.as_ref().is_some_and(|z| z.len() != xs.len()) {
        return Err(Error::msg("x, y (and z) of text must have as many values"));
    }
    // one string for all points, or one per point; a string array of several rows is lines of one text
    let (_, _, strs) = crate::strings::to_strings(&a[at])?;
    let texts: Vec<String> = if strs.len() == xs.len() { strs } else { vec![strs.join("\n"); xs.len()] };
    let mut base = Note::default();
    let mut k = at + 1;
    while k < a.len() {
        let key = str_of(&a[k], "an option name")?.to_lowercase();
        let val = a.get(k + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "color" => base.color = Some(color_arg(val, "the text")?),
            "fontsize" => {
                let s = val.as_scalar()?;
                if !(s > 0.0 && s <= 200.0) {
                    return Err(Error::msg("FontSize is in points, e.g. 12"));
                }
                // MATLAB's points are a little larger than the plot's pixels
                base.size = s * 11.0 / 10.0;
            }
            "horizontalalignment" => base.halign = align_of(val, "HorizontalAlignment")?,
            "verticalalignment" => base.valign = align_of(val, "VerticalAlignment")?,
            "rotation" => base.rotation = val.as_scalar()?,
            "fontweight" => base.bold = str_of(val, "FontWeight")?.eq_ignore_ascii_case("bold"),
            "interpreter" => base.text = crate::plot_cmds::marked(String::new(), Some(crate::plot_cmds::interpreter_of_value(val)?)),
            "fontname" | "units" | "clipping" | "handlevisibility" | "edgecolor" | "backgroundcolor" | "margin" => {}
            _ => {
                return Err(Error::msg(format!("text has no option \"{key}\""))
                    .hint("options: Color, FontSize, FontWeight, HorizontalAlignment, VerticalAlignment, Rotation"))
            }
        }
        k += 2;
    }
    for (i, t) in texts.into_iter().enumerate() {
        let text = format!("{}{t}", base.text);
        f.notes.push(Note { x: xs[i], y: ys[i], z: zs.as_ref().map(|z| z[i]), text, ..base.clone() });
    }
    Ok(vec![])
}

/// `annotation(type, x, y, …)` for lines and arrows, `annotation(type, [x y w h], …)` for
/// text boxes, rectangles and ellipses; positions in figure units (0–1 from the bottom left).
fn annotation(it: &mut Interpreter, a: &[Value]) -> Result<Vec<Value>> {
    let mut a = a;
    // annotation(f, …): on figure f
    if let (Some(Value::Num(_)), Some(t)) = (a.first(), a.get(1)) {
        if t.text().is_some() {
            let n = crate::plot_cmds::figure_number(&a[0])?;
            if it.current_figure_number() != Some(n) && !it.bring_to_front(n) {
                return Err(Error::msg(format!("there is no figure {n}")));
            }
            it.plot_state.selected = Some(n);
            a = &a[1..];
        }
    }
    let usage = || Error::msg("give annotation(\"arrow\", [x1 x2], [y1 y2]) or annotation(\"textbox\", [x y w h], \"String\", \"…\")")
        .hint("types: line, arrow, doublearrow, textarrow, textbox, rectangle, ellipse; positions are 0–1 across the figure");
    let kind_name = a.first().and_then(Value::text).ok_or_else(usage)?;
    let kind = AnnotKind::parse(kind_name).ok_or_else(|| {
        Error::msg(format!("unknown annotation type \"{kind_name}\"")).hint("types: line, arrow, doublearrow, textarrow, textbox, rectangle, ellipse")
    })?;
    let nums = |v: &Value, n: usize, what: &str| -> Result<Vec<f64>> {
        let m = v.to_matrix()?;
        if m.numel() != n || m.data.iter().any(|x| !x.is_finite()) {
            return Err(Error::msg(format!("{what} needs {n} finite numbers, got {}", m.numel())));
        }
        Ok(m.data.to_vec())
    };
    let mut k = 1;
    let at = if kind.is_line() {
        match (a.get(1), a.get(2)) {
            (Some(x), Some(y)) if x.text().is_none() => {
                k = 3;
                let (x, y) = (nums(x, 2, "x")?, nums(y, 2, "y")?);
                [x[0], y[0], x[1], y[1]]
            }
            _ => [0.3, 0.3, 0.4, 0.4],
        }
    } else {
        match a.get(1) {
            Some(p) if p.text().is_none() => {
                k = 2;
                let p = nums(p, 4, "the position [x y w h]")?;
                [p[0], p[1], p[2], p[3]]
            }
            _ => [0.3, 0.3, 0.1, 0.1],
        }
    };
    let mut an = Annotation::new(kind, at);
    let mut mode = None;
    while k < a.len() {
        let key = str_of(&a[k], "an option name")?.to_lowercase();
        let val = a.get(k + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "color" => an.color = Some(color_arg(val, "the annotation")?),
            "linewidth" => an.width = val.as_scalar()?.max(0.1),
            "linestyle" => an.dash = crate::plot::parse_dash(&str_of(val, "the line style")?).ok_or_else(|| Error::msg("the line style is \"-\", \"--\", \":\", \"-.\" or \"none\""))?,
            "string" => an.text = crate::strings::to_strings(val)?.2.iter().flat_map(|l| l.split('\n').map(String::from).collect::<Vec<_>>()).collect(),
            "fontsize" => an.font_size = val.as_scalar()?.clamp(1.0, 200.0) * 11.0 / 10.0,
            "fontweight" => an.bold = str_of(val, "FontWeight")?.eq_ignore_ascii_case("bold"),
            "textcolor" => an.text_color = Some(color_arg(val, "the text")?),
            "facecolor" | "backgroundcolor" => an.face = Some(color_arg(val, "the inside")?),
            "facealpha" => an.face_alpha = alpha_of(val, "FaceAlpha")?,
            "edgecolor" => an.edge = Some(color_arg(val, "the frame")?),
            "horizontalalignment" => an.halign = align_of(val, "HorizontalAlignment")?,
            "verticalalignment" => an.valign = align_of(val, "VerticalAlignment")?,
            "headlength" => an.head.0 = val.as_scalar()?.max(0.0),
            "headwidth" => an.head.1 = val.as_scalar()?.max(0.0),
            "units" => {
                let u = str_of(val, "Units")?;
                if !u.eq_ignore_ascii_case("normalized") {
                    return Err(Error::msg(format!("annotation positions are in figure units (\"normalized\"), not \"{u}\"")));
                }
            }
            "interpreter" => mode = Some(crate::plot_cmds::interpreter_of_value(val)?),
            "headstyle" | "head1style" | "head2style" | "fitboxtotext" | "fontname" | "margin" | "handlevisibility" => {}
            _ => {
                return Err(Error::msg(format!("annotation has no option \"{key}\"")).hint(
                    "options: Color, LineWidth, LineStyle, String, FontSize, FontWeight, TextColor, FaceColor, FaceAlpha, EdgeColor, HorizontalAlignment, VerticalAlignment, HeadLength, HeadWidth",
                ))
            }
        }
        k += 2;
    }
    an.text = an.text.into_iter().map(|t| crate::plot_cmds::marked(t, mode)).collect();
    target(it)?;
    it.current_figure()?.annotations.push(an);
    Ok(vec![])
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "xline",
        "xline(x) — a vertical line across the current plot at x (a vector draws one per value). xline(x, \"r--\") sets colour\n  and line; xline(x, \"label\") labels it (one label, or one per line). Options \"Color\", \"LineStyle\", \"LineWidth\",\n  \"Alpha\", \"Label\", \"LabelVerticalAlignment\" (top, middle, bottom), \"LabelHorizontalAlignment\" (right, left),\n  \"LabelOrientation\" (aligned, horizontal). Adds to the plot without hold on; datetimes and quantities are taken on the axis",
        |it, a, _| ref_lines(it, &a, true),
    );
    it.register(
        "yline",
        "yline(y) — a horizontal line across the current plot at y (a vector draws one per value). yline(y, \"k:\") sets colour\n  and line; yline(y, \"label\") labels it. Options \"Color\", \"LineStyle\", \"LineWidth\", \"Alpha\", \"Label\",\n  \"LabelHorizontalAlignment\" (right, center, left), \"LabelVerticalAlignment\" (top: above the line, bottom: below)",
        |it, a, _| ref_lines(it, &a, false),
    );
    it.register(
        "xregion",
        "xregion(x1, x2) — shade the band x1 ≤ x ≤ x2 across the current plot; vectors shade several bands.\n  Options \"FaceColor\", \"FaceAlpha\" (0–1, default 0.25), \"EdgeColor\"",
        |it, a, _| regions(it, &a, true),
    );
    it.register(
        "yregion",
        "yregion(y1, y2) — shade the band y1 ≤ y ≤ y2 across the current plot; vectors shade several bands.\n  Options \"FaceColor\", \"FaceAlpha\" (0–1, default 0.25), \"EdgeColor\"",
        |it, a, _| regions(it, &a, false),
    );
    it.register(
        "text",
        "text(x, y, \"text\") — write text at the point (x, y) of the current plot, starting just right of it; x and y may be vectors\n  (one string for all, or a string array with one per point). text(x, y, z, \"text\") in a 3-D plot. $…$ is typeset as math.\n  Options \"Color\", \"FontSize\", \"FontWeight\" (\"bold\"), \"HorizontalAlignment\" (left, center, right),\n  \"VerticalAlignment\" (middle, top, bottom), \"Rotation\" (degrees)",
        |it, a, _| text(it, &a),
    );
    it.register(
        "annotation",
        "annotation(\"arrow\", [x1 x2], [y1 y2]) — an arrow over the figure, from (x1, y1) to (x2, y2) in figure units (0–1 across the\n  whole figure, from its bottom left); also \"line\", \"doublearrow\" and \"textarrow\" (with \"String\" at the tail).\n  annotation(\"textbox\", [x y w h], \"String\", \"text\") — a framed text box; \"rectangle\" and \"ellipse\" take [x y w h] too.\n  Options \"Color\", \"LineWidth\", \"LineStyle\", \"String\" (string array: one line each), \"FontSize\", \"FontWeight\",\n  \"TextColor\", \"FaceColor\", \"FaceAlpha\", \"EdgeColor\" (\"none\" for no frame), \"HorizontalAlignment\", \"VerticalAlignment\",\n  \"HeadLength\", \"HeadWidth\". annotation(f, …) puts it on figure f; it stays when the figure's plot is replaced",
        |it, a, _| annotation(it, &a),
    );
    it.register("subtitle", "subtitle(\"text\") — a second, smaller line under the title of the current plot", |it, a, _| {
        let s = str_of(a.first().ok_or_else(|| Error::msg("missing the text"))?, "the subtitle")?;
        let s = crate::plot_cmds::marked(s, crate::plot_cmds::interpreter_in(&a[1..])?);
        it.current_axes()?.subtitle = Some(s);
        Ok(vec![])
    });
    it.register("sgtitle", "sgtitle(\"text\") — a title over all the subplots of the current figure (title() titles one subplot)", |it, a, _| {
        let s = str_of(a.first().ok_or_else(|| Error::msg("missing the text"))?, "the title")?;
        let s = crate::plot_cmds::marked(s, crate::plot_cmds::interpreter_in(&a[1..])?);
        it.current_figure()?.title = Some(s);
        Ok(vec![])
    });
}
