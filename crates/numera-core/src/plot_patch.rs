//! `patch`: filled polygons, in 2-D as `fill` draws them, or as faces in 3-D: corners in the
//! columns of X, Y, Z, or `"Faces"` (rows of vertex numbers) and `"Vertices"` (n×2 or n×3).

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Figure, Layer, Polygons, Style, Surface};
use crate::plot_cmds::{color_arg, face_alpha, fill_figure, str_of};
use crate::value::Value;

/// How the faces are coloured.
enum Colour {
    /// One colour, `#rrggbb` (shaded by how each face turns to the viewer in 3-D).
    One(String),
    /// One value per face, through the colormap.
    PerFace(Vec<f64>),
    /// One value per vertex.
    PerVertex(Vec<f64>),
}

/// Faces as lists of 0-based vertex numbers.
struct Patch {
    verts: Vec<[f64; 3]>,
    flat: bool,
    faces: Vec<Vec<usize>>,
    colour: Colour,
    alpha: f64,
    /// Outlines of the faces ("none": none).
    edge: Option<String>,
}

const GREY: &str = "#b8c2cc";

fn colour_of(c: &Value, faces: usize, verts: usize) -> Result<Colour> {
    if c.text().is_some() {
        return Ok(Colour::One(color_arg(c, "the patch")?));
    }
    let m = c.to_matrix()?;
    if m.numel() == 3 && faces != 3 && verts != 3 {
        return Ok(Colour::One(color_arg(c, "the patch")?));
    }
    match m.numel() {
        n if n == faces => Ok(Colour::PerFace(m.data.to_vec())),
        n if n == verts => Ok(Colour::PerVertex(m.data.to_vec())),
        1 => Ok(Colour::PerFace(vec![m.data[0]; faces])),
        n => Err(Error::msg(format!("the patch's colour values: give one per face ({faces}) or per vertex ({verts}), got {n}"))),
    }
}

/// Points, and faces as lists of point numbers.
type Mesh = (Vec<[f64; 3]>, Vec<Vec<usize>>);

/// The columns of X, Y (and Z) as polygons; NaN corners are left out.
fn from_columns(x: &Matrix, y: &Matrix, z: Option<&Matrix>) -> Result<Mesh> {
    if x.rows != y.rows || x.cols != y.cols || z.is_some_and(|z| z.rows != x.rows || z.cols != x.cols) {
        return Err(Error::msg("patch: X, Y (and Z) must have the same size"));
    }
    let (rows, cols) = if x.rows == 1 { (x.cols, 1) } else { (x.rows, x.cols) };
    let mut verts = Vec::with_capacity(rows * cols);
    let mut faces = Vec::with_capacity(cols);
    for c in 0..cols {
        let mut f = Vec::with_capacity(rows);
        for r in 0..rows {
            let k = c * rows + r;
            let p = [x.data[k], y.data[k], z.map_or(0.0, |z| z.data[k])];
            if p.iter().all(|v| v.is_finite()) {
                f.push(verts.len());
                verts.push(p);
            }
        }
        faces.push(f);
    }
    Ok((verts, faces))
}

fn patch_figure(a: &[Value]) -> Result<Figure> {
    let opts_at = a.iter().position(|v| v.text().is_some() && !is_colour_text(v)).unwrap_or(a.len());
    let (lead, rest) = a.split_at(opts_at);
    let mut p = match lead.len() {
        0 => Patch { verts: vec![], flat: false, faces: vec![], colour: Colour::One(GREY.into()), alpha: 1.0, edge: None },
        // a colour (or none): as fill draws it
        2 => return fill_figure(a),
        3 if is_colour_text(&lead[2]) || is_colour_value(&lead[2]) => return fill_figure(a),
        3 => {
            // patch(X, Y, C): values through the colormap
            let (x, y) = (lead[0].to_matrix()?, lead[1].to_matrix()?);
            let (verts, faces) = from_columns(&x, &y, None)?;
            let colour = colour_of(&lead[2], faces.len(), verts.len())?;
            Patch { verts, flat: true, faces, colour, alpha: 1.0, edge: None }
        }
        4 => {
            let (x, y, z) = (lead[0].to_matrix()?, lead[1].to_matrix()?, lead[2].to_matrix()?);
            let (verts, faces) = from_columns(&x, &y, Some(&z))?;
            let colour = colour_of(&lead[3], faces.len(), verts.len())?;
            Patch { verts, flat: false, faces, colour, alpha: 1.0, edge: None }
        }
        _ => return Err(usage()),
    };
    // "Faces", "Vertices" and the other options
    let mut fv: (Option<Matrix>, Option<Matrix>) = (None, None);
    let (mut face_color, mut cdata) = (None::<Value>, None::<Value>);
    let mut view = None;
    let mut others = Vec::new();
    let mut k = 0;
    while k < rest.len() {
        let key = str_of(&rest[k], "an option name")?.to_lowercase();
        let val = rest.get(k + 1).ok_or_else(|| Error::msg(format!("option \"{key}\" needs a value")))?;
        match key.as_str() {
            "faces" => fv.0 = Some(val.to_matrix()?),
            "vertices" => fv.1 = Some(val.to_matrix()?),
            "facecolor" => face_color = Some(val.clone()),
            "facevertexcdata" | "cdata" => cdata = Some(val.clone()),
            "facealpha" => p.alpha = face_alpha(val)?,
            "edgecolor" => p.edge = Some(color_arg(val, "the outlines")?),
            "view" => view = Some(val.to_matrix()?),
            "linewidth" | "linestyle" | "edgealpha" | "facelighting" | "handlevisibility" => {}
            _ => {
                others.push(rest[k].clone());
                others.push(val.clone());
            }
        }
        k += 2;
    }
    match fv {
        (Some(f), Some(v)) => {
            if v.cols != 2 && v.cols != 3 {
                return Err(Error::msg(format!("Vertices are n×2 or n×3 points, got {}×{}", v.rows, v.cols)));
            }
            let n = v.rows;
            p.flat = v.cols == 2;
            p.verts = (0..n).map(|r| [v.get(r, 0), v.get(r, 1), if v.cols == 3 { v.get(r, 2) } else { 0.0 }]).collect();
            p.faces = (0..f.rows)
                .map(|r| {
                    (0..f.cols)
                        .map(|c| f.get(r, c))
                        .filter(|x| x.is_finite())
                        .map(|x| {
                            if x.fract() != 0.0 || x < 1.0 || x > n as f64 {
                                Err(Error::msg(format!("face {} names vertex {}, but there are {n} vertices", r + 1, crate::value::fmt_num(x))))
                            } else {
                                Ok(x as usize - 1)
                            }
                        })
                        .collect::<Result<Vec<usize>>>()
                })
                .collect::<Result<_>>()?;
        }
        (None, None) if !lead.is_empty() => {}
        _ => return Err(Error::msg("patch needs both \"Faces\" and \"Vertices\"").hint("e.g. patch(\"Faces\", [1 2 3 4], \"Vertices\", [0 0; 1 0; 1 1; 0 1], \"FaceColor\", \"g\")")),
    }
    let (nf, nv) = (p.faces.len(), p.verts.len());
    if let Some(c) = &cdata {
        p.colour = colour_of(c, nf, nv)?;
    }
    match face_color.as_ref().and_then(|v| v.text().map(str::to_lowercase)).as_deref() {
        Some("flat") | Some("interp") if cdata.is_none() => return Err(Error::msg("FaceColor \"flat\" or \"interp\" colours by \"FaceVertexCData\": give it too")),
        Some("flat") | Some("interp") => {}
        Some("none") => p.alpha = 0.0,
        _ => {
            if let Some(c) = &face_color {
                p.colour = Colour::One(color_arg(c, "the patch")?);
            }
        }
    }
    let mut fig = Figure { grid: true, ..Default::default() };
    if p.flat {
        // 2-D polygons
        let shapes = p.faces.iter().map(|f| (f.iter().map(|&k| p.verts[k][0]).collect(), f.iter().map(|&k| p.verts[k][1]).collect())).collect();
        let (values, color) = match &p.colour {
            Colour::One(c) => (None, Some(c.clone())),
            Colour::PerFace(v) => (Some(v.clone()), None),
            Colour::PerVertex(v) => (Some(p.faces.iter().map(|f| f.iter().map(|&k| v[k]).sum::<f64>() / f.len().max(1) as f64).collect()), None),
        };
        let edge = p.edge.clone().or_else(|| Some("nm:ink".into()));
        fig.layers.push(Layer::Polygons(Polygons { shapes, values, face_alpha: p.alpha, edge, label: None, colorbar: false }));
        fig.layer_styles.push(Style { color, ..Default::default() });
    } else {
        fig.layers.push(Layer::Surface(surface_of(&p)));
    }
    if let Some(v) = view {
        if let (Some(Layer::Surface(s)), [az, el]) = (fig.layers.last_mut(), v.data.as_slice()) {
            (s.az, s.el) = (*az, *el);
        }
    }
    crate::plot_cmds::apply_image_options(&mut fig, &others)?;
    Ok(fig)
}

/// 3-D faces as a layer of triangles (each polygon cut into a fan), outlined around each face.
fn surface_of(p: &Patch) -> Surface {
    let (mut x, mut y, mut z, mut c) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut tri, mut regions) = (Vec::new(), Vec::new());
    let per_face = matches!(p.colour, Colour::PerFace(_));
    let mut index = std::collections::HashMap::new();
    for (fi, f) in p.faces.iter().enumerate() {
        if f.len() < 3 {
            continue;
        }
        // one point per vertex, or per face corner when each face has its own colour
        let ids: Vec<usize> = f
            .iter()
            .map(|&k| {
                let key = if per_face { (fi, k) } else { (0, k) };
                *index.entry(key).or_insert_with(|| {
                    let q = p.verts[k];
                    x.push(q[0]);
                    y.push(q[1]);
                    z.push(q[2]);
                    c.push(match &p.colour {
                        Colour::PerFace(v) => v.get(fi).copied().unwrap_or(f64::NAN),
                        Colour::PerVertex(v) => v.get(k).copied().unwrap_or(f64::NAN),
                        Colour::One(_) => 0.0,
                    });
                    x.len() - 1
                })
            })
            .collect();
        for j in 1..ids.len() - 1 {
            tri.push([ids[0], ids[j], ids[j + 1]]);
            regions.push(fi + 1);
        }
    }
    let fill = if let Colour::One(col) = &p.colour { Some(col.clone()) } else { None };
    let cdata = if fill.is_some() { vec![] } else { c };
    let outlined = p.edge.as_deref() != Some("none");
    Surface {
        x,
        y,
        z,
        tri,
        cdata,
        fill,
        smooth: true,
        regions: if outlined { regions } else { vec![] },
        alpha: (p.alpha < 1.0).then_some(p.alpha),
        az: -37.5,
        el: 30.0,
        ..Default::default()
    }
}

fn usage() -> Error {
    Error::msg("give patch(X, Y, C), patch(X, Y, Z, C) or patch(\"Faces\", F, \"Vertices\", V, …)")
        .hint("each column of X, Y, Z is one polygon; F has one face per row (vertex numbers), V one point per row")
}

/// A colour name or letter given as the colour argument (`patch(x, y, "r")`), not an option name.
fn is_colour_text(v: &Value) -> bool {
    v.text().is_some_and(|s| crate::plot::parse_color(s).is_some() && !matches!(s.to_lowercase().as_str(), "faces" | "vertices"))
}

/// `[r g b]`.
fn is_colour_value(v: &Value) -> bool {
    v.to_matrix().is_ok_and(|m| m.numel() == 3 && m.rows == 1 && m.data.iter().all(|x| (0.0..=1.0).contains(x)))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "patch",
        "patch(X, Y, C) — filled polygons, one per column of X and Y, as fill draws them; C is a colour, or one value per polygon\n  (or per corner) through the colormap. patch(X, Y, Z, C) — faces in 3-D. patch(\"Faces\", F, \"Vertices\", V, …) — faces as rows\n  of vertex numbers in F (NaN pads shorter ones), points as rows of V (n×2 or n×3). Options \"FaceColor\" (a colour, \"flat\" or\n  \"interp\" with \"FaceVertexCData\": one value per face or per vertex), \"FaceAlpha\" (0–1; faces behind show through),\n  \"EdgeColor\" (\"none\" hides the outlines), \"view\", [az el]",
        |it, a, _| {
            let fig = patch_figure(&a)?;
            it.check_hold_units(&fig)?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
}
